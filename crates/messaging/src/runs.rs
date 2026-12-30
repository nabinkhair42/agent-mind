//! Which program really speaks for a session (ADR 0038). Every command can say the id of a control room, so that is not
//! enough for its role. A program that AgentMind runs has a key in its environment, and the commands of its agent bring it
//! back. Only a hash of it lies in the data folder. For a program that somebody else started the person says yes once.

use crate::approval::{What, approval};
use crate::line::has;
use crate::{Res, data_folder, is_id, local};
use agentmind::store::{Store, clip};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Codex keeps back a variable whose name has KEY, TOKEN or SECRET in it.
pub const RUN: &str = "AGENTMIND_RUN";

/// How long a yes holds when nobody can see when the program ends.
const UNSEEN: Duration = Duration::from_secs(3600);

/// Who runs a command, or calls a tool of our MCP server.
#[derive(Clone, Copy)]
pub struct Caller<'a> {
    /// The agent's own id of the session, when its agent tells that to what it runs.
    pub session: Option<&'a str>,
    /// Names the ones without an id.
    pub folder: &'a str,
    /// From `RUN`. Our MCP server makes one of its own when it got none.
    pub key: Option<&'a str>,
    /// For the person, when they have to be asked.
    pub waits: Duration,
}

impl<'a> Caller<'a> {
    /// One that cannot show who it is, and waits for nobody.
    pub fn plain(session: Option<&'a str>, folder: &'a str) -> Self {
        Self { session, folder, key: None, waits: Duration::ZERO }
    }
}

pub fn fresh() -> Res<String> {
    Ok(local::uuid()? + &local::uuid()?)
}

fn hash(key: &str) -> String {
    Sha256::digest(key).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `run`: of our own program. `yes`: the one for which the person said yes, and since when it runs.
fn file(data: &Path, session: &str, what: &str) -> PathBuf {
    data.join("runs").join(format!("{session}.{what}"))
}

fn put(file: &Path, text: &str) -> Res<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut open = std::fs::File::options();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    Ok(open.open(file)?.write_all(text.as_bytes())?)
}

pub(crate) fn begins(data: &Path, session: &str, key: &str) -> Res<()> {
    if is_id(session) { put(&file(data, session, "run"), &hash(key)) } else { Ok(()) }
}

pub(crate) fn ends(data: &Path, session: &str) {
    let _ = std::fs::remove_file(file(data, session, "run"));
}

/// Whether the caller is a program that may use the role of its session, without asking anybody.
pub(crate) fn is_known(store: &Store, caller: &Caller) -> bool {
    let (Some(data), Some(session)) = (data_folder(store), caller.session.filter(|id| is_id(id))) else { return false };
    let own = program(caller);
    let says = |what| std::fs::read_to_string(file(data, session, what)).unwrap_or_default();
    caller.key.is_some() && says("run") == own || says("yes").lines().next() == Some(&own)
}

/// Stands for the program of a caller. All without a key are the same one.
pub(crate) fn program(caller: &Caller) -> String {
    hash(caller.key.unwrap_or_default())
}

/// Asks the person when nobody knows the program. The error is a sentence for its agent, and then nothing was done.
pub(crate) fn may_lead(store: &Store, caller: &Caller, student: &str) -> Res<()> {
    if is_known(store, caller) {
        return Ok(());
    }
    let (Some(_), Some(session)) = (data_folder(store), caller.session.filter(|id| is_id(id))) else {
        return Err(NOT_ASKED.into());
    };
    let student = store.about(student)?.map_or(String::new(), |(_, title, _)| clip(&title, 80));
    match approval(store, session, &What::Lead { student }, caller, false)? {
        Some(Ok(_)) if is_known(store, caller) => Ok(()),
        Some(Err(why)) => Err(why.into()),
        _ => Err(NOT_ASKED.into()),
    }
}

const NOT_ASKED: &str = "AgentMind cannot tell that this command comes from the control room, so it asks your person in its window. They have not \
said yes yet, and nothing was sent. Go on with something else, and try it again when they have.";

/// The person said yes in the window to `Approval::program`. `started_at` is when the program of the session began, if known.
pub fn allow(data: &Path, session: &str, program: &str, started_at: Option<i64>) -> Res<()> {
    put(&file(data, session, "yes"), &format!("{program}\n{}", since(started_at)))
}

fn since(started_at: Option<i64>) -> String {
    started_at.map_or(String::new(), |at| at.to_string())
}

/// Forgets each yes whose program has ended. `runs` says of an open session when its program began, if that is known.
/// Not every agent tells that, and then the yes ends after `UNSEEN`.
pub fn tidy(data: &Path, runs: impl Fn(&str) -> Option<Option<i64>>) {
    for file in std::fs::read_dir(data.join("runs")).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let Some(session) = name.strip_suffix(".yes") else { continue };
        let said = std::fs::read_to_string(file.path()).unwrap_or_default();
        let began = said.lines().nth(1).unwrap_or_default();
        let holds = if began.is_empty() {
            // The file itself, see `signs`: a yes that was just given again would end.
            let written = file.path().symlink_metadata().and_then(|file| file.modified());
            let age = written.ok().and_then(|at| at.elapsed().ok());
            age.is_none_or(|age| age < UNSEEN)
        } else {
            runs(session).is_some_and(|now| began == since(now))
        };
        if !holds || has(session) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_program_itself_or_one_with_a_yes_speaks_for_a_session() {
        let dir = std::env::temp_dir().join(format!("agentmind-runs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("graph.db")).unwrap();
        let known = |key: Option<&str>| is_known(&store, &Caller { key, ..Caller::plain(Some("a"), "") });
        assert!(!known(None) && !known(Some("k1")));
        begins(&dir, "a", "k1").unwrap();
        assert!(known(Some("k1")) && !known(Some("k2")) && !known(None), "the id alone is not enough");
        assert!(!std::fs::read_to_string(file(&dir, "a", "run")).unwrap().contains("k1"));
        begins(&dir, "a", "k2").unwrap();
        assert!(!known(Some("k1")) && known(Some("k2")), "each start has its own");
        ends(&dir, "a");
        assert!(!known(Some("k2")));

        // The person says yes to one program of somebody else, until that ends.
        let ask = |key: &str| {
            may_lead(&store, &Caller { key: Some(key), ..Caller::plain(Some("a"), "") }, "session:b").unwrap_err()
        };
        assert!(ask("theirs").to_string().contains("nothing was sent"));
        let approval = crate::approvals(&store).unwrap().remove(0);
        ask("other"); // While the question to the person is open.
        assert_eq!(crate::approvals(&store).unwrap().len(), 2, "that one needs a yes of its own");
        allow(&dir, "a", &approval.program, Some(5)).unwrap();
        assert!(known(Some("theirs")) && !known(Some("other")) && !known(None));
        tidy(&dir, |id| (id == "a").then_some(Some(5)));
        assert!(known(Some("theirs")));
        tidy(&dir, |_| Some(Some(6)));
        assert!(!known(Some("theirs")), "it was opened again");
        allow(&dir, "a", &approval.program, None).unwrap();
        tidy(&dir, |_| None);
        assert!(known(Some("theirs")), "nobody sees whether it runs");
        let yes = std::fs::File::options().write(true).open(file(&dir, "a", "yes")).unwrap();
        yes.set_modified(std::time::SystemTime::now() - UNSEEN).unwrap();
        drop(yes); // Windows can keep a file that is deleted until it is closed.
        tidy(&dir, |_| None);
        assert!(!known(Some("theirs")));
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
