use super::project::{join, main_folder, tidy};
use super::rows::calls;
use super::{Ingester, Pass, Res};
use crate::cursor;
use crate::error::Error;
use crate::grok;
use crate::store::put_node;
use regex::Regex;
use rusqlite::Transaction;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Read};
use std::process::{Command, Output, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Commit {
    /// In seconds since 1970.
    at: i64,
    hash: String,
    subject: String,
}

struct Made {
    root: String,
    hash: String,
    subject: String,
}

pub(super) struct Log {
    since: i64,
    asked: i64,
    commits: Vec<Commit>,
}

/// Then its project counts as silent until `GIT_RETRY`.
const GIT_LIMIT: Duration = Duration::from_secs(20);

const GIT_RETRY: Duration = Duration::from_secs(10 * 60);

/// How long a transcript waits for git before it is left for a later round. Git answers in milliseconds where it works.
const GIT_SOON: Duration = Duration::from_secs(2);

/// The folder and the arguments.
type Question = (String, Vec<String>);

/// None when git was cut off, as from `git`. With when it was asked, in seconds since 1970.
type Answer = (Question, i64, Option<Option<String>>);

/// Git runs on threads of its own, because nobody else can write to the graph while a transcript is read (issue 92).
// shortcut: the databases of OpenCode and Cursor are still read in the transaction, and can hold the others for their busy
// timeout, 5 s and 1 s. Read them before it if that is ever seen.
pub(super) struct Asked {
    pub(super) answers: HashMap<Question, (i64, Option<String>)>,
    pub(super) open: HashMap<Question, Instant>,
    /// When the question went out that the last read stopped at.
    waits: Option<Instant>,
    tell: Sender<Answer>,
    heard: Receiver<Answer>,
    /// For a test of what is done with the answer.
    #[cfg(test)]
    pub(super) at_once: bool,
}

impl Default for Asked {
    fn default() -> Self {
        let (tell, heard) = channel();
        Self {
            answers: HashMap::new(),
            open: HashMap::new(),
            waits: None,
            tell,
            heard,
            #[cfg(test)]
            at_once: false,
        }
    }
}

/// It began at `from`, in seconds since 1970.
pub(crate) struct Run<'a> {
    pub command: &'a str,
    pub cwd: &'a str,
    pub from: i64,
    pub output: &'a str,
}

impl Ingester {
    /// Agents often commit with -q, which prints nothing, so git is asked too. Another agent can commit in the same
    /// seconds, so a commit counts only when git printed it for this command, or when its first line is in the command.
    pub(super) fn commits(
        &mut self,
        tx: &Transaction,
        pass: &mut Pass,
        row: &[u8],
        id: &str,
        output: &str,
        at: &str,
    ) -> Res<()> {
        let mut row: Value = serde_json::from_str(&String::from_utf8_lossy(row)).unwrap_or_default();
        grok::complete(tx, &mut row)?; // It changes only its own rows and those of Cursor.
        let Some(command) = calls(&row).find(|(call, _)| *call == id).map(|(_, command)| command) else {
            return Ok(());
        };
        let cwd = match row["payload"]["args"]["cwd"].as_str().or(cursor::folder(&row, id)) {
            Some(folder) => join(&pass.src.cwd, folder), // Kiro's and Cursor's.
            None => row["cwd"].as_str().unwrap_or(&pass.src.cwd).to_string(),
        };
        // Kiro writes this row when the command has ended, or without a time. It began after the last message.
        let began = pass.beside.as_ref().map(|beside| beside.said.as_str()).filter(|said| !said.is_empty());
        let from = seconds(tx, began.or(row["timestamp"].as_str()).unwrap_or_default())?;
        self.commits_of(tx, pass, Run { command: &command, cwd: &cwd, from, output }, at)
    }

    /// `at` is when the command ended.
    pub(crate) fn commits_of(&mut self, tx: &Transaction, pass: &mut Pass, run: Run, at: &str) -> Res<()> {
        let Run { command, cwd, from, output } = run;
        static PRINTED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?m)^\[[^\[\]\n]+ ([0-9a-f]{7,40})\] (.+)$").expect("a valid pattern"));
        if !can_commit(command) {
            return Ok(());
        }
        let cwd = tidy(cwd);
        let to = seconds(tx, pass.beside.as_ref().and_then(|beside| beside.until.as_deref()).unwrap_or(at))? + 1;

        let mut printed: Vec<(String, String)> =
            PRINTED.captures_iter(output).map(|c| (c[1].to_string(), c[2].trim().to_string())).collect();
        let mut found = Vec::new();
        let squeezed = squeeze(command);
        let mut roots = Vec::new();
        for folder in std::iter::once(cwd.clone()).chain(folders(command).map(|folder| join(&cwd, folder))) {
            if let Some(root) = self.root(&folder)
                && !roots.contains(&root)
            {
                roots.push(root);
            }
        }
        for root in &roots {
            for Commit { hash, subject, .. } in
                self.log(root, from, to)?.iter().filter(|commit| (from..=to).contains(&commit.at))
            {
                let known = printed.iter().position(|(short, _)| hash.starts_with(short));
                let words = squeeze(subject);
                if known.is_some() || (words.len() >= 8 && squeezed.contains(&words)) {
                    known.map(|i| printed.remove(i));
                    found.push(Made { root: root.clone(), hash: hash.clone(), subject: subject.clone() });
                }
            }
        }
        let home = roots.last().unwrap_or(&cwd).clone();
        found.extend(printed.into_iter().map(|(hash, subject)| Made { root: home.clone(), hash, subject })); // Gone from the repository.
        for Made { root, hash, subject } in found {
            let id = format!("commit:{}:{hash}", self.project(tx, &root)?.id);
            put_node(tx, &id, "commit", &format!("{} {subject}", &hash[..7]), "", at)?;
            pass.did(tx, "committed", &id, at)?;
        }
        Ok(())
    }

    /// Also amended ones and those of removed branches.
    fn log(&mut self, root: &str, from: i64, to: i64) -> Res<&[Commit]> {
        let repository = main_folder(root);
        let known = self.logs.get(&repository);
        if known.is_none_or(|log| from < log.since || to > log.asked) {
            let since = known.map_or(from, |log| log.since.min(from)) - 30 * 86400;
            // Git takes a smaller number for another kind of date, and then shows no commits.
            let since_arg = format!("--since=@{}", since.max(100_000_000));
            let args = ["log", "--all", "--reflog", "--no-show-signature", "--format=%ct %H %s", &since_arg];
            // An agent's clock can be ahead.
            let (asked, out) = self.git(root, &args, to.min(now()))?;
            // `logs` has it from now on, also after a rollback, and each commit asks with another `--since`.
            self.asked.answers.remove(&(root.to_string(), args.map(String::from).to_vec()));
            let commit = |line: &str| {
                let mut parts = line.splitn(3, ' ');
                Some(Commit {
                    at: parts.next()?.parse().ok()?,
                    hash: parts.next()?.to_string(),
                    subject: parts.next()?.to_string(),
                })
            };
            let commits = out.unwrap_or_default().lines().filter_map(commit).collect();
            self.logs.insert(repository.clone(), Log { since, asked, commits });
        }
        Ok(&self.logs[&repository].commits)
    }

    /// None when git refuses, with when it was asked, not before `since` in seconds since 1970. An error when it was cut
    /// off, because "no commits" would be recorded for good, and `GitLater` until it answered.
    pub(super) fn git(&mut self, root: &str, args: &[&str], since: i64) -> Res<(i64, Option<String>)> {
        while let Ok(answer) = self.asked.heard.try_recv() {
            self.heard(answer);
        }
        if self.stuck.get(root).is_some_and(|at| at.elapsed() <= GIT_RETRY) {
            return Err(Error::GitSilent);
        }
        let question = (root.to_string(), args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
        if let Some(answer) = self.asked.answers.get(&question).filter(|(at, _)| *at >= since) {
            return Ok(answer.clone());
        }
        let tell = self.asked.tell.clone();
        let asked = *self.asked.open.entry(question.clone()).or_insert_with(|| {
            std::thread::spawn(move || {
                let at = now();
                let args: Vec<&str> = question.1.iter().map(String::as_str).collect();
                let answer = git(&question.0, &args, GIT_LIMIT);
                let _ = tell.send((question, at, answer));
            });
            Instant::now()
        });
        self.asked.waits = Some(asked);
        #[cfg(test)]
        if self.asked.at_once {
            let answer = self.asked.heard.recv().expect("an answer");
            self.heard(answer);
            return self.git(root, args, since);
        }
        Err(Error::GitLater)
    }

    /// Whether the question that the last read stopped at went out longer than `GIT_SOON` ago.
    pub(super) fn waited(&self) -> bool {
        self.asked.waits.is_some_and(|asked| asked.elapsed() >= GIT_SOON)
    }

    fn heard(&mut self, (question, at, answer): Answer) {
        self.asked.open.remove(&question);
        match answer {
            Some(answer) => drop(self.asked.answers.insert(question, (at, answer))),
            None => drop(self.stuck.insert(question.0, Instant::now())),
        }
    }

    /// Runs `read` again as long as git answers soon, and once more after `GIT_SOON`, when a session waits for it no
    /// longer. What still needs git is read in a later round, with the default.
    pub(crate) fn when_git_answers<T: Default>(&mut self, mut read: impl FnMut(&mut Self) -> Res<T>) -> Res<T> {
        let mut waited = false;
        loop {
            let done = read(self);
            if done.is_err() {
                self.projects.clear(); // It can hold ids that were rolled back.
            }
            let Err(Error::GitLater) = done else { return done };
            let left = self.asked.waits.and_then(|asked| GIT_SOON.checked_sub(asked.elapsed()));
            match left.filter(|_| !waited).map(|left| self.asked.heard.recv_timeout(left)) {
                Some(Ok(answer)) => self.heard(answer),
                Some(Err(_)) => waited = true,
                None => return Ok(T::default()),
            }
        }
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Runs a command that must not hold anything up for good. What it writes to standard error is left out.
pub fn output(command: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut pipe = child.stdout.take().expect("a pipe");
    let (done, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = done.send(pipe.read_to_end(&mut out).map(|_| out));
    });
    let read = read.recv_timeout(limit);
    if read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let stdout = read.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "it did not answer in time"))??;
    Ok(Output { status, stdout, stderr: Vec::new() })
}

/// Runs git in a folder that may belong to anyone: nothing it is configured to start may run.
/// None when it was cut off, and Some(None) when it is missing or refuses.
fn git(folder: &str, args: &[&str], limit: Duration) -> Option<Option<String>> {
    let mut command = Command::new("git");
    // Ctrl+C must not stop git halfway: its commits would then be missing for good.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // No console, and no window for one.
    command
        .args(["--no-optional-locks", "--no-pager", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"])
        .args(["-c", "log.showSignature=false", "-C", folder])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    match output(&mut command, limit) {
        Err(e) if e.kind() == io::ErrorKind::TimedOut => None,
        // Without a code, something stopped it.
        Ok(out) if out.status.code().is_none() => None,
        out => Some(out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())),
    }
}

/// So that a commit's first line can be found in its command.
fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !"\"'`\\".contains(*c)).collect()
}

pub(crate) fn can_commit(command: &str) -> bool {
    static COMMITS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\bgit\b[^\n;&|]*\b(?:commit|cherry-pick|revert|merge|am)\b").expect("a valid pattern")
    });
    COMMITS.is_match(command)
}

/// Only in quotes can one have a space.
// shortcut: `my\ shop` is not read, add it when an agent writes paths like that.
pub(super) fn folders(command: &str) -> impl Iterator<Item = &str> {
    static FOLDER: LazyLock<Regex> = LazyLock::new(|| {
        let quoted = r#"\\?"([^"\n]+)"|'([^'\n]+)'"#;
        let plain = r#"\\?["']?((?:[A-Za-z]:(?:\\+[^\s"'\\;&|)$`]+)+|[^\s"'\\;&|)$`]+))"#;
        // A quote right behind `cd` is the end of a text.
        let (goes, workdir) = (r"\b(?:cd|git\s+-C)", r#"\bworkdir\\?["']?\s*:"#);
        Regex::new(&format!(r"(?:{goes}\s+|{workdir}\s*)(?:{quoted})|(?:{goes}|{workdir})\s*{plain}"))
            .expect("a valid pattern")
    });
    // In JSON the quote at the end has a backslash before it.
    FOLDER
        .captures_iter(command)
        .filter_map(|c| c.iter().skip(1).flatten().next())
        .map(|folder| folder.as_str().trim_end_matches('\\'))
}

pub(super) fn seconds(tx: &Transaction, at: &str) -> rusqlite::Result<i64> {
    tx.query_row("SELECT coalesce(unixepoch(?1), 0)", [at], |r| r.get(0))
}
