//! Everything the engine can be asked for. All calls but `open` and `start` touch the disk or wait for a program,
//! so never make them on the window's thread.

use crate::agents::{Agents, Folders};
use crate::graph::{self, Agent, Commit, Folder, Graph, Hit, Page, Place, Session};
use agentmind::secrets::clean as hide;
use agentmind::store::Store;
use agentmind_changes as changes;
pub use agentmind_changes::{FileChange, Kind};
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub type Reply<T> = Result<T, String>;

pub struct App {
    folders: Folders,
    graph: OnceLock<Graph>,
    agents: Agents,
    /// The system frees it when the program ends, also after a crash.
    _lock: File,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Overview {
    /// Latest activity first.
    pub sessions: Vec<Arc<Session>>,
    pub projects: Vec<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Followup {
    pub id: i64,
    /// As it may be shown. The agent gets it as it was written.
    pub text: String,
    /// Why it was not delivered; none while it waits.
    pub failed: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detail {
    pub commits: Vec<Commit>,
    /// Paths relative to the session's folder.
    pub files: Vec<String>,
    pub queue: Vec<Followup>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// A computer that can run a task.
#[derive(Clone, PartialEq, Debug)]
pub struct Computer {
    pub id: String,
    pub name: String,
}

const HERE: &str = "here";

pub const THIS_COMPUTER: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else if cfg!(windows) {
    "This PC"
} else {
    "This computer"
};

/// Which changes to show.
#[derive(Clone, PartialEq, Debug)]
pub enum Compare {
    /// The files this session edited, since the branch began.
    Session,
    Uncommitted,
    Branch,
    Commit(String),
}

impl Compare {
    fn scope(&self) -> changes::Scope {
        match self {
            Self::Session | Self::Branch => changes::Scope::Branch,
            Self::Uncommitted => changes::Scope::Uncommitted,
            Self::Commit(hash) => changes::Scope::Commit(hash.clone()),
        }
    }
}

/// One file's changes as text the diff view can read.
#[derive(Clone, PartialEq, Debug)]
pub struct Diff {
    pub text: String,
    /// The file was too large to show completely.
    pub cut: bool,
}

impl App {
    /// Only one engine can have a data folder.
    pub fn open(folders: Folders) -> Reply<Self> {
        // Not emptied, in case Windows refuses that while another process holds the lock.
        let lock = File::options().write(true).create(true).truncate(false).open(folders.data.join("engine.lock")).map_err(text)?;
        lock.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => "AgentMind is already running on this computer.".into(),
            TryLockError::Error(e) => text(e),
        })?;
        Ok(Self { folders, graph: OnceLock::new(), agents: Agents::default(), _lock: lock })
    }

    /// Starts the background work. `changed` is called from its threads whenever a new `overview` is worth reading.
    pub fn start(&self, changed: impl Fn() + Clone + Send + 'static) {
        self.agents.start(&self.folders, changed);
    }

    /// Finishes what is being read or sent, and starts nothing new.
    pub fn stop(&self) {
        self.agents.stop();
    }

    /// Opened by the first call that works rather than at launch, so a locked file cannot freeze the window.
    fn graph(&self) -> Reply<&Graph> {
        if self.graph.get().is_none() {
            let _ = self.graph.set(Graph::open(&self.folders.graph()).map_err(text)?);
        }
        Ok(self.graph.get().unwrap())
    }

    /// The folder of a session on this computer. Every question about a session's files comes through here.
    fn folder(&self, session: &str) -> Reply<PathBuf> {
        let folder = graph::folder(&self.graph()?.store().conn, session).map_err(text)?;
        folder.ok_or("The folder of this session is not known on this computer.".into())
    }

    pub fn overview(&self) -> Reply<Overview> {
        let graph = self.graph()?;
        let mut sessions = graph.sessions(&self.agents.live()).map_err(text)?;
        let store = graph.store();
        // shortcut: one small query per session, ask messaging for all of them at once past a few thousand sessions.
        for session in &mut sessions {
            let queue = self.agents.queue(&store, &session.id).map_err(text)?;
            session.queued = queue.iter().filter(|q| q.failed.is_none()).count();
            session.failed = queue.last().is_some_and(|q| q.failed.is_some());
            let shown = if session.failed { queue.last() } else { queue.iter().find(|q| q.failed.is_none()) };
            session.followup = shown.map(|q| q.text.clone());
        }
        let projects = graph::projects(&store.conn).map_err(text)?;
        Ok(Overview { sessions: sessions.into_iter().map(Arc::new).collect(), projects })
    }

    pub fn detail(&self, session: &str) -> Reply<Detail> {
        let store = self.graph()?.store();
        Ok(Detail {
            commits: graph::commits(&store.conn, session).map_err(text)?,
            files: graph::files(&store.conn, session).map_err(text)?,
            queue: self.agents.queue(&store, session).map_err(text)?,
        })
    }

    /// How much a session changed. None when its folder has nothing to compare.
    pub fn size(&self, session: &str) -> Option<Size> {
        let files = self.changed_files(session, &Compare::Session).ok().filter(|f| !f.is_empty())?;
        let sum = |count: fn(&FileChange) -> u32| files.iter().map(|f| count(f) as usize).sum();
        Some(Size { files: files.len(), added: sum(|f| f.added), removed: sum(|f| f.removed) })
    }

    pub fn changed_files(&self, session: &str, compare: &Compare) -> Reply<Vec<FileChange>> {
        let folder = self.folder(session)?;
        let files = changes::changed_files(&folder, &compare.scope()).map_err(text)?;
        if *compare != Compare::Session {
            return Ok(files);
        }
        let edited = graph::files(&self.graph()?.store().conn, session).map_err(text)?;
        changes::session_files(&folder, files, &edited).map_err(text)
    }

    pub fn diff(&self, session: &str, compare: &Compare, file: &FileChange) -> Reply<Diff> {
        let diff = changes::diff(&self.folder(session)?, &compare.scope(), file).map_err(text)?;
        Ok(Diff { text: as_text(&file.path, &diff), cut: diff.cut })
    }

    pub fn messages(&self, session: &str, place: Place) -> Reply<Page> {
        graph::messages(&self.graph()?.store().conn, session, place).map_err(text)
    }

    pub fn search(&self, query: &str) -> Reply<Vec<Hit>> {
        self.graph()?.search(query).map_err(text)
    }

    pub fn folders(&self) -> Reply<Vec<Folder>> {
        graph::folders(&self.graph()?.store().conn).map_err(text)
    }

    pub fn send(&self, session: &str, message: &str) -> Reply<()> {
        self.agents.send(&self.graph()?.store(), session, message).map_err(text)
    }

    pub fn send_again(&self, session: &str, id: i64) -> Reply<()> {
        self.agents.send_again(&self.graph()?.store(), session, id).map_err(text)
    }

    pub fn computers() -> Vec<Computer> {
        vec![Computer { id: HERE.into(), name: THIS_COMPUTER.into() }]
    }

    /// Can take half a minute: the agent has to start before it says which session it is.
    pub fn start_task(&self, computer: &str, agent: Agent, folder: &str, task: &str) -> Reply<String> {
        if computer != HERE {
            return Err("Tasks can only be started on this computer for now.".into());
        }
        // Its own connection, because the agent can take half a minute.
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        self.agents.start_task(&store, agent, folder, task).map_err(text)
    }
}

/// A file's name as it may be drawn.
pub fn shown_path(path: &str) -> String {
    hide(&changes::visible(path))
}

fn as_text(path: &str, diff: &changes::Diff) -> String {
    use changes::LineKind::{Added, Removed, Same};
    let path = shown_path(path);
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    for hunk in &diff.hunks {
        // A sentence about the file's mode has no lines. The backslash makes it a note, as Git does with its own.
        out += if hunk.heading.starts_with("@@") { "" } else { "\\ " };
        out += &hide(&hunk.heading);
        out.push('\n');
        let lines: Vec<&str> = hunk.lines.iter().map(|l| l.text.as_str()).collect();
        for (line, text) in hunk.lines.iter().zip(hide_lines(&lines)) {
            out += match line.kind {
                _ if line.old.is_none() && line.new.is_none() => "",
                Same => " ",
                Added => "+",
                Removed => "-",
            };
            out += &text;
            out.push('\n');
        }
    }
    out
}

/// Like `hide`, but keeps the number of lines, which a diff needs. A secret can span several lines.
fn hide_lines(lines: &[&str]) -> Vec<String> {
    // A hunk can start inside a private key. Then only the key's last line says what the lines above it are.
    let edge = |line: &&str, word: &str| line.contains(word) && line.contains("PRIVATE KEY-----");
    let begin = lines.iter().position(|l| edge(l, "-----BEGIN")).unwrap_or(lines.len());
    if let Some(end) = lines[..begin].iter().rposition(|l| edge(l, "-----END")) {
        let covered = std::iter::repeat_n("[secret removed]".to_string(), end + 1);
        return covered.chain(hide_lines(&lines[end + 1..])).collect();
    }
    let clean = hide(&lines.join("\n"));
    let clean: Vec<&str> = clean.split('\n').collect();
    if clean.len() == lines.len() {
        return clean.into_iter().map(String::from).collect();
    }
    // Lines that match from the top and from the bottom were not touched; everything between them is covered.
    let same = lines.iter().zip(&clean).take_while(|(a, b)| a == b).count();
    let rest = lines.len().min(clean.len()) - same;
    let end = lines.iter().rev().zip(clean.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let covered = |ix| if (same..lines.len() - end).contains(&ix) { "[secret removed]" } else { lines[ix] };
    (0..lines.len()).map(|ix| covered(ix).to_string()).collect()
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use changes::{Hunk, Line, LineKind};

    #[test]
    fn a_diff_keeps_line_numbers_on_both_sides_and_hides_secrets() {
        let line = |kind, old, new, text: &str| Line { kind, old, new, text: text.into() };
        let lines = vec![
            line(LineKind::Same, Some(4), Some(4), "fn total() {"),
            line(LineKind::Removed, Some(5), None, "    0.0"),
            line(LineKind::Added, None, Some(5), "    let cents = 0;"),
            line(LineKind::Added, None, Some(6), "    token = \"abcdefgh\""),
            line(LineKind::Added, None, None, "\\ No newline at end of file"),
        ];
        let diff = changes::Diff { hunks: vec![Hunk { heading: "@@ -4,2 +4,3 @@ impl Cart".into(), lines }], cut: false };
        let want = "--- a/a.rs\n+++ b/a.rs\n@@ -4,2 +4,3 @@ impl Cart\n fn total() {\n-    0.0\n+    let cents = 0;\n+    token = \"[secret removed: token]\"\n\\ No newline at end of file\n";
        assert_eq!(as_text("a.rs", &diff), want);
    }

    #[test]
    fn a_secret_over_several_lines_keeps_every_other_line_in_place() {
        let key = ["let a = 1;", "-----BEGIN PRIVATE KEY-----", "MIIEabc", "def", "-----END PRIVATE KEY-----", "let b = 2;"];
        let clean = hide_lines(&key);
        assert_eq!(clean.len(), key.len());
        assert_eq!((clean[0].as_str(), clean[5].as_str()), (key[0], key[5]));
        assert!(clean[1..5].iter().all(|l| l == "[secret removed]"), "{clean:?}");
        assert_eq!(hide_lines(&["password = abcdefgh", "x"]), ["password = [secret removed: password]", "x"]);
        // The hunk begins or ends inside the key.
        let covered = |lines: &[&str]| hide_lines(lines).iter().map(|l| l == "[secret removed]").collect::<Vec<_>>();
        assert_eq!(covered(&key[2..]), [true, true, true, false]);
        assert_eq!(covered(&key[..4]), [false, true, true, true]);
    }
}
