//! Starts the server of OpenCode, and asks Claude Code who is signed in.

use super::run::{Output, run};
use super::{OPENCODE_OFF, QUICK};
use crate::accounts::{Own, run_as};
use crate::{Agent, Res};
use agentmind::models::Choice;
use serde_json::Value;
use std::time::Duration;

/// In the reason for a missing session id when the task runs all the same, so nobody starts it twice.
pub const RUNNING: &str = "The task is running, so do not start it again.";

/// The options with which Claude Code starts a session, new or not, with a chosen model.
pub(crate) fn claude_choice(choice: &Choice) -> Vec<String> {
    [("model", &choice.model), ("effort", &choice.effort)]
        .iter()
        .filter_map(|(option, id)| Some(format!("--{option}={}", id.as_ref()?)))
        .collect()
}

/// OpenCode's window starts the same server, and uses this one when it is opened later.
pub fn start_opencode() -> Res<()> {
    if run("opencode", &["service", "start"], None, QUICK)?.ok { Ok(()) } else { Err(OPENCODE_OFF.into()) }
}

/// Runs a command of Claude Code that is over soon.
pub(crate) fn claude(own: Own, args: &[&str], limit: Duration) -> Res<Output> {
    run_as(Agent::Claude, own, args, limit)
}

/// What a person gets when nobody is signed in to one of the accounts that they added.
pub(crate) const SIGNED_OUT: &str = "This account is not signed in. Sign in to it in Settings > Providers.";

/// An error when nobody is signed in to Claude Code. Else the organization of the account, when it has one.
pub(crate) fn signed_in(own: Own) -> Res<Option<String>> {
    let said = claude(own, &["auth", "status", "--json"], QUICK)?;
    if !said.ok && own.is_some() {
        return Err(SIGNED_OUT.into());
    }
    if !said.ok {
        return Err("Claude Code is not signed in on this computer. Run claude there and sign in.".into());
    }
    let said: Value = serde_json::from_str(&said.out).unwrap_or_default();
    Ok(said["orgId"].as_str().map(String::from))
}
