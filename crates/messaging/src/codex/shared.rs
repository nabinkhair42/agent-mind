//! One session of Codex with the login of another account (ADR 0034). Codex finds a session by its state, and a lock lets
//! only one program write in it. Both belong to a home, so here every home has the locks of the usual one, and a
//! session that goes on elsewhere is found by the state of the home where it lies.

use super::{first_row, is_locked};
use crate::accounts::{codex, link};
use crate::agents::{QUICK, ask_codex};
use crate::{Agent, Homes, Res, accounts};
use agentmind::ingest;
use agentmind::store::held;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const LOCKS: &str = "thread-writer-locks";
/// Nobody lists what lies there as a session, but Codex looks there for the beginning of a branch.
const ASIDE: &str = "archived_sessions";

/// The two are the same until the person lets a session go on with another account (ADR 0033).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Where the session lies.
    pub home: PathBuf,
    /// The folder of the account that works on it.
    pub login: PathBuf,
}

impl Place {
    pub fn of(home: &Path) -> Self {
        Self { home: home.into(), login: home.into() }
    }

    pub fn moved(&self) -> bool {
        self.home != self.login
    }

    /// Makes `session` ready for a program with the other login, and returns the options of that program. Can take ten
    /// seconds.
    pub(super) fn lend(&self, session: &str) -> Res<Vec<String>> {
        if !self.moved() {
            return Ok(Vec::new());
        }
        // Somebody may have removed the link since, and then two programs could write.
        if !same(&self.home.join(LOCKS), &self.login.join(LOCKS)) {
            return Err(
                "The two accounts no longer share their locks, so nothing was sent. Switch the account again.".into()
            );
        }
        // Without its own Codex asked first, the state there could miss the session, and the other one would fill it
        // with what lies in its own home. No login is needed for that.
        let asks = json!({ "threadId": session, "includeTurns": false });
        let read = ask_codex(codex(&self.home), "thread/read", Some(asks), QUICK)?;
        let path = read["result"]["thread"]["path"].as_str().map(Path::new).filter(|path| path.is_file());
        let path = path.ok_or("Codex no longer finds this session in the account where it began.")?;
        self.lend_beginnings(path)?;
        // shortcut: not a `sqlite_home` of the person's own settings there, read it with `config/read` once somebody has one.
        let state = std::env::var_os("CODEX_SQLITE_HOME").filter(|folder| !folder.is_empty()).map(PathBuf::from);
        let state = json!(state.unwrap_or_else(|| self.home.clone()));
        // Memories are made from every session in that state, and those stay with their own account.
        Ok(["-c".into(), format!("sqlite_home={state}"), "-c".into(), "features.memories=false".into()].into())
    }

    /// A branch only names the transcript that has its beginning, and Codex takes that from no other home. It is the
    /// same file in both, not a copy.
    fn lend_beginnings(&self, transcript: &Path) -> Res<()> {
        let mut all: Vec<PathBuf> =
            ingest::transcripts(&[(Agent::Codex, &self.home)]).into_iter().map(|(_, path)| path).collect();
        all.extend(fs::read_dir(self.home.join(ASIDE)).into_iter().flatten().flatten().map(|entry| entry.path()));
        let mut at = transcript.to_path_buf();
        // Each comes before the one that names it, so this ends. The limit is for a file that somebody changed.
        for _ in 0..1000 {
            let row = first_row(&at).unwrap_or_default();
            let Some(id) = row["payload"]["history_base"]["thread_id"].as_str().filter(|id| crate::is_id(id)) else {
                return Ok(());
            };
            let has = |path: &&PathBuf| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = name.trim_end_matches(".zst").trim_end_matches(".jsonl");
                name.ends_with(&format!("-{id}")) || name.ends_with(&format!("_{id}"))
            };
            at = all
                .iter()
                .find(has)
                .ok_or("The beginning of this branch is gone, so another account cannot go on.")?
                .clone();
            let aside = self.login.join(ASIDE);
            let lent = aside.join(at.file_name().unwrap_or_default());
            if !lent.exists() {
                fs::create_dir_all(&aside)?;
                fs::hard_link(&at, &lent).map_err(
                    |_| "The two accounts lie on different drives, so this branch cannot go on with the other.",
                )?;
            }
        }
        Ok(())
    }
}

fn same(one: &Path, other: &Path) -> bool {
    one.canonicalize().is_ok_and(|one| other.canonicalize().is_ok_and(|other| one == other))
}

/// Lets an added account take its locks in the usual home, so no two programs write in one session, whichever home they
/// have. Only then is it safe to go on with a session elsewhere.
pub fn share_locks(homes: &Homes, home: &Path) -> Res<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = held(&ONE);
    if home == homes.codex {
        return Ok(());
    }
    let (all, own) = (homes.codex.join(LOCKS), home.join(LOCKS));
    fs::create_dir_all(&all)?;
    if same(&all, &own) {
        return Ok(());
    }
    let Ok(about) = own.symlink_metadata() else { return link(&all, &own) };
    if !about.is_dir() {
        // It leads to a usual home that is not there any more. A junction of Windows is removed as a folder.
        fs::remove_file(&own).or_else(|_| fs::remove_dir(&own))?;
        return link(&all, &own);
    }
    // Codex made it before AgentMind shared them.
    if fs::read_dir(&own)?.flatten().any(|lock| is_locked(&lock.path())) {
        return Err("A session of this account is open somewhere. Close it, then try again.".into());
    }
    let old = home.join(format!("{LOCKS}.old"));
    fs::rename(&own, &old)?;
    link(&all, &own).inspect_err(|_| drop(fs::rename(&old, &own)))?;
    // Locks without a holder say nothing.
    Ok(fs::remove_dir_all(old)?)
}

impl Homes {
    pub(crate) fn codex_of(&self, transcript: &str) -> Res<Place> {
        let transcript = Path::new(transcript);
        let or_usual = |folder: Option<PathBuf>| folder.unwrap_or_else(|| self.codex.clone());
        let login = or_usual(accounts::own(&self.data, transcript)?);
        Ok(Place { home: or_usual(accounts::home(&self.data, transcript)), login })
    }

    /// The usual one first.
    pub(crate) fn codexes(&self) -> Vec<PathBuf> {
        let all = accounts::owns(&self.data, Agent::Codex).into_iter();
        all.map(|own| own.unwrap_or_else(|| self.codex.clone())).collect()
    }
}

/// What the server says when it cannot open the encrypted reasoning of another organization. It never took the turn, so
/// the transcript stays as good as it was.
pub(super) fn is_sealed(error: &Value) -> bool {
    error["message"].as_str().is_some_and(|words| words.contains("invalid_encrypted_content"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn a_session_is_locked_for_every_account_at_once() {
        let root = std::env::temp_dir().join(format!("agentmind-codex-shared-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let homes = Homes { codex: root.join("usual home"), ..Homes::default() };
        let (own, name) = (root.join("added"), "00000000-0000-7000-8000-000000000001.lock");
        fs::create_dir_all(own.join(LOCKS)).unwrap();
        let before = File::create(own.join(LOCKS).join(name)).unwrap();
        before.lock().unwrap();
        assert!(share_locks(&homes, &own).is_err(), "somebody writes there");
        drop(before);
        share_locks(&homes, &own).unwrap();
        share_locks(&homes, &own).unwrap();
        let taken = File::create(own.join(LOCKS).join(name)).unwrap();
        taken.lock().unwrap();
        assert!(is_locked(&homes.codex.join(LOCKS).join(name)), "the other way in finds it too");
        drop(taken);

        let place = Place { home: homes.codex.clone(), login: root.join("another") };
        assert!(place.lend("a").unwrap_err().to_string().contains("no longer share"));

        // The person moved the usual one.
        fs::rename(&homes.codex, root.join("gone")).unwrap();
        share_locks(&homes, &own).unwrap();
        assert_eq!(own.join(LOCKS).canonicalize().unwrap(), homes.codex.join(LOCKS).canonicalize().unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_branch_finds_its_beginning_with_the_other_account() {
        let root = std::env::temp_dir().join(format!("agentmind-codex-branch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let place = Place { home: root.join("a"), login: root.join("b") };
        let day = place.home.join("sessions/2026/01/02");
        fs::create_dir_all(&day).unwrap();
        let id = |n: u8| format!("00000000-0000-7000-8000-00000000000{n}");
        let write = |n: u8, base: Option<u8>| {
            let path = day.join(format!("rollout-2026-01-02T03-04-0{n}-{}.jsonl", id(n)));
            let base = base.map(|base| json!({ "thread_id": id(base) }));
            fs::write(&path, format!("{}\n", json!({ "type": "session_meta", "payload": { "history_base": base } })))
                .unwrap();
            path
        };
        let (_, _, last) = (write(1, None), write(2, Some(1)), write(3, Some(2)));
        place.lend_beginnings(&last).unwrap();
        place.lend_beginnings(&last).unwrap();
        let mut lent: Vec<_> =
            fs::read_dir(place.login.join(ASIDE)).unwrap().flatten().map(|f| f.file_name()).collect();
        lent.sort();
        assert_eq!(lent.len(), 2, "all but itself: {lent:?}");
        assert!(ingest::transcripts(&[(Agent::Codex, &place.login)]).is_empty(), "nothing of it is a session there");
        assert!(place.lend_beginnings(&write(4, Some(9))).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
