//! The sessions that AgentMind put into a mode without checks after their person said yes (ADR 0016). Such a session goes on
//! in it with the words of that person. What a teammate or another agent writes never runs there, and a copy asks again.

use crate::delivery::{Claimed, source};
use crate::{Agent, Error, Homes, Res, acp, claude, codex, data_folder, vscode};
use agentmind::live::seconds;
use agentmind::models::Choice;
use agentmind::modes::unchecked;
use agentmind::store::Store;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub use agentmind::store::KEPT;

/// Claude Code names a session first by the beginning of its id, and can fail to say the rest.
fn marks(data: &Path, session: &str) -> [PathBuf; 2] {
    [session, session.split('-').next().unwrap_or(session)].map(|name| data.join("free").join(name))
}

pub(crate) fn note(data: &Path, session: &str, free: bool) -> Res<()> {
    let marks = marks(data, session);
    if free {
        std::fs::create_dir_all(data.join("free"))?;
        return Ok(std::fs::write(&marks[0], "")?);
    }
    marks.iter().for_each(|mark| drop(std::fs::remove_file(mark)));
    Ok(())
}

/// In seconds since 1970.
pub(crate) fn since(data: &Path, session: &str) -> Option<i64> {
    let at = marks(data, session).iter().find_map(|mark| mark.metadata().ok()?.modified().ok())?;
    Some(at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64)
}

pub(crate) fn frees(choice: &Choice) -> bool {
    choice.mode.as_deref().is_some_and(unchecked)
}

/// A mode without checks is noted before the session gets it.
pub(crate) fn around<T>(data: &Path, session: &str, choice: &Choice, give: impl FnOnce() -> Res<T>) -> Res<T> {
    let before = since(data, session).is_some();
    if frees(choice) {
        note(data, session, true)?;
    }
    let done = give();
    // Only then is it certain that the session does not work in it.
    if !before && matches!(done, Err(Error::Blocked(_))) {
        note(data, session, false)?;
    }
    let done = done?;
    if choice.mode.is_some() && !frees(choice) {
        note(data, session, false)?;
    }
    Ok(done)
}

/// The person can have changed it in the agent.
pub(crate) fn runs(data: &Path, agent: Agent, session: &str, transcript: &Path) -> bool {
    let Some(since) = since(data, session) else { return false };
    match agent {
        Agent::Claude => claude::present(transcript).is_none_or(|mode| unchecked(&mode)),
        // Its server can have the new mode while the transcript still ends with a turn in the old one.
        Agent::Codex => {
            codex::present(transcript).is_none_or(unchecked)
                || codex::last_turn(transcript).and_then(|at| seconds(&at)).is_none_or(|at| at <= since)
        }
        _ => true,
    }
}

pub(crate) fn check(store: &Store, homes: &Homes, agent: Agent, session: &str, followup: &Claimed) -> Res<()> {
    if !followup.by_person() && !followup.pushed && is_free(store, homes, agent, session)? {
        Err(KEPT.into())
    } else {
        Ok(())
    }
}

/// The same for whoever cannot wait: VS Code is not asked, and what it would refuse fails when it goes.
pub(crate) fn known_free(store: &Store, session: &str) -> Res<bool> {
    let path = source(store, session)?.unwrap_or_default().0;
    let agent = Agent::of_source(&path);
    Ok(!path.is_empty()
        && !matches!(agent, Agent::OpenCode)
        && (acp::is_free(session)
            || claude::is_free(session)
            || data_folder(store).is_some_and(|data| runs(data, agent, session, Path::new(&path)))))
}

/// As far as this process can know. Can take ten seconds for VS Code.
pub(crate) fn is_free(store: &Store, homes: &Homes, agent: Agent, session: &str) -> Res<bool> {
    if agent == Agent::OpenCode {
        return Ok(false);
    }
    let path = source(store, session)?.unwrap_or_default().0;
    // An editor can keep such a session open for which it never told the id, so there it counts whoever chose it.
    Ok(if agent == Agent::Copilot && vscode::wrote(Path::new(&path)) {
        vscode::modes(&homes.vscode, session)?.now.is_some_and(|mode| mode.is_unchecked())
    } else {
        acp::is_free(session) || claude::is_free(session) || runs(&homes.data, agent, session, Path::new(&path))
    })
}

/// Codex would give a copy the rights of the first one.
pub(crate) fn copied(data: &Path, agent: Agent, session: &str, transcript: &Path, choice: &Choice) -> Choice {
    let again = agent == Agent::Codex && choice.mode.is_none() && runs(data, agent, session, transcript);
    Choice { mode: if again { Some("workspace".into()) } else { choice.mode.clone() }, ..choice.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Blocked;

    #[test]
    fn a_mode_that_a_session_surely_did_not_get_is_not_remembered() {
        let data = std::env::temp_dir().join(format!("agentmind-free-{}", std::process::id()));
        let freed = Choice { mode: Some("bypassPermissions".into()), ..Choice::default() };
        let after = |session: &str, done: Res<()>| {
            around(&data, session, &freed, || done).unwrap_err();
            since(&data, session).is_some()
        };
        assert!(!after("a", Err(Blocked::OpenElsewhere.into())), "it was refused");
        assert!(after("b", Err("no answer".into())), "it may work in it");
        std::fs::remove_dir_all(data).unwrap();
    }
}
