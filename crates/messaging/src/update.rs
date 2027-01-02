//! The newest version of each agent, from where its maker publishes it (docs/providers/README.md#updates).

use crate::Agent;
use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The owner's limit: the registry is asked at most this often.
const ASKED: Duration = Duration::from_secs(6 * 60 * 60);

/// Its package in npm's registry, where each of these makers publishes every release.
fn package(agent: Agent) -> Option<&'static str> {
    match agent {
        Agent::Claude => Some("@anthropic-ai/claude-code"),
        Agent::Codex => Some("@openai/codex"),
        Agent::OpenCode => Some("opencode-ai"),
        Agent::Copilot => Some("@github/copilot"),
        _ => None,
    }
}

/// None when its maker publishes nowhere that can be asked, or the registry did not answer. Can take ten seconds.
pub fn newest(agent: Agent) -> Option<String> {
    static LAST: Mutex<BTreeMap<&str, (Instant, Option<String>)>> = Mutex::new(BTreeMap::new());
    let package = package(agent)?;
    let known = LAST.lock().unwrap_or_else(|e| e.into_inner()).get(package).cloned();
    if let Some((_, newest)) = known.filter(|(at, _)| at.elapsed() < ASKED) {
        return newest;
    }
    let newest = ask(package);
    LAST.lock().unwrap_or_else(|e| e.into_inner()).insert(package, (Instant::now(), newest.clone()));
    newest
}

/// Whether `newest` is a later version than `installed`.
pub fn behind(installed: &str, newest: &str) -> bool {
    crate::agents::older(installed, newest)
}

/// With the system's own `curl`, as the updates of AgentMind do. It sends nothing but the address: no cookie, no
/// settings of the person's, and curl's own name as its agent.
fn ask(package: &str) -> Option<String> {
    let url = format!("https://registry.npmjs.org/{package}/latest");
    let mut curl = Command::new(curl());
    curl.args(["--disable", "--fail", "--silent", "--location", "--proto", "=https", "--proto-redir", "=https"]);
    curl.args(["--max-time", "10", "--max-filesize", "1000000", "--", &url]);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut curl, 0x0800_0000); // CREATE_NO_WINDOW
    let out = curl.stdin(Stdio::null()).stderr(Stdio::null()).output().ok().filter(|out| out.status.success())?;
    version_in(&out.stdout)
}

fn version_in(answer: &[u8]) -> Option<String> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let version = answer["version"].as_str()?;
    version.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)).then(|| version.into())
}

fn curl() -> std::path::PathBuf {
    match std::env::consts::OS {
        "windows" => std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()))
            .join(r"System32\curl.exe"),
        "macos" => "/usr/bin/curl".into(),
        _ => "curl".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_comes_from_the_registry_answer() {
        assert_eq!(version_in(br#"{"name":"@openai/codex","version":"0.180.0"}"#).as_deref(), Some("0.180.0"));
        assert_eq!(version_in(br#"{"version":"1.0.0; rm -rf"}"#), None);
        assert_eq!(version_in(b"<html>"), None);
    }

    #[test]
    fn only_a_later_version_is_newer() {
        assert!(behind("0.146.1", "0.180.0"));
        assert!(!behind("0.180.0", "0.180.0"));
        assert!(!behind("0.181.0", "0.180.0"));
        assert!(!behind("", "0.180.0"));
    }

    #[test]
    fn agents_without_a_registry_are_not_asked() {
        assert_eq!(newest(Agent::Cline), None);
        assert_eq!(newest(Agent::Kiro), None);
    }
}
