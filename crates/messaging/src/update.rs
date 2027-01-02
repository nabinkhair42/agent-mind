//! The newest version of each agent, from where its maker publishes it, and its update
//! (docs/providers/README.md#updates).
//!
//! Only `update` changes something on the computer, and only with a command of `Step`. Nothing of a transcript, a
//! project or another device goes into it: the path of the program only decides which of them.

use crate::Agent;
use crate::agents::run_set;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The owner's limit: the registry is asked at most this often.
const ASKED: Duration = Duration::from_secs(6 * 60 * 60);

/// Its package in npm's registry, where each of these makers publishes every release. OpenCode 2 has another one.
fn package(agent: Agent, version: &str) -> Option<&'static str> {
    match agent {
        Agent::Claude => Some("@anthropic-ai/claude-code"),
        Agent::Codex => Some("@openai/codex"),
        Agent::OpenCode if crate::agents::older(version, "2") => Some("opencode-ai"),
        Agent::OpenCode => Some("@opencode/cli"),
        Agent::Copilot => Some("@github/copilot"),
        Agent::Cline => Some("cline"),
        _ => None,
    }
}

/// None when its maker publishes nowhere that can be asked, or the registry did not answer. Can take ten seconds.
pub fn newest(agent: Agent) -> Option<String> {
    static LAST: Mutex<BTreeMap<&str, (Instant, Option<String>)>> = Mutex::new(BTreeMap::new());
    let version = if agent == Agent::OpenCode { version(agent).unwrap_or_default() } else { String::new() };
    let package = package(agent, &version)?;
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

/// How the program of an agent is updated, by the place where it lies.
#[derive(Clone, Debug, PartialEq)]
pub enum How {
    Runs(Step),
    /// Runs, and leaves the program that runs alone, because each version has a folder of its own: nothing waits.
    Beside(Step),
    /// Only in a terminal, with this command: it needs an administrator, or it is not sure that it works.
    ByHand(String),
    /// AgentMind does not know how: what its maker offers, in one sentence.
    Unknown(&'static str),
}

impl How {
    pub fn step(&self) -> Option<Step> {
        match self {
            Self::Runs(step) | Self::Beside(step) => Some(*step),
            _ => None,
        }
    }
}

/// Every command with which AgentMind changes a program, each as its maker documents it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// The agent's own update command.
    Own(Agent),
    /// Its installer again, for a standalone Codex before `codex update`, as that Codex itself proposes.
    CodexInstaller,
    Npm(&'static str),
    Pnpm(&'static str),
    Bun(&'static str),
    /// A Homebrew cask, by the name in its folder.
    Cask(&'static str),
}

impl Step {
    fn command(self) -> (&'static str, Vec<String>) {
        let latest = |package: &str| format!("{package}@latest");
        match self {
            Self::Own(agent) => (program(agent), own(agent).iter().map(|arg| arg.to_string()).collect()),
            Self::CodexInstaller if cfg!(windows) => (
                "powershell",
                ["-NoProfile", "-ExecutionPolicy", "Bypass", "-c", CODEX_INSTALLER].map(Into::into).into(),
            ),
            Self::CodexInstaller => ("/bin/sh", vec!["-c".into(), CODEX_INSTALLER.into()]),
            Self::Npm(package) => ("npm", vec!["install".into(), "-g".into(), latest(package)]),
            Self::Pnpm(package) => ("pnpm", vec!["add".into(), "-g".into(), latest(package)]),
            Self::Bun(package) => ("bun", vec!["install".into(), "-g".into(), latest(package)]),
            Self::Cask(name) => ("brew", vec!["upgrade".into(), "--cask".into(), name.into()]),
        }
    }

    /// As the person would type it.
    pub fn shown(self) -> String {
        match self {
            Self::CodexInstaller if cfg!(windows) => {
                return format!("powershell -ExecutionPolicy Bypass -c '{CODEX_INSTALLER}'");
            }
            Self::CodexInstaller => return CODEX_INSTALLER.into(),
            _ => {}
        }
        let (program, args) = self.command();
        [program.to_string()].into_iter().chain(args).collect::<Vec<_>>().join(" ")
    }
}

/// The name of its program, which for some is not that of the agent.
fn program(agent: Agent) -> &'static str {
    crate::acp::program(agent).unwrap_or(agent.name())
}

/// Its own update command, from its maker's page or its own `--help` (docs/providers/README.md#updates). Empty for
/// one that has none.
fn own(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::OpenCode => &["upgrade"],
        Agent::Cline => &[],
        _ => &["update"],
    }
}

/// Reads the disk and may ask the person's shell.
pub fn how(agent: Agent) -> How {
    let Some(found) = place(program(agent)) else { return How::Unknown(NOT_HERE) };
    let real = std::fs::canonicalize(&found).unwrap_or(found.clone());
    how_at(agent, &found, &real, &version(agent).unwrap_or_default())
}

/// `found` is where the program was found, `real` the file that it leads to, and `version` what it says it is.
fn how_at(agent: Agent, found: &Path, real: &Path, version: &str) -> How {
    let paths = [found, real].map(|path| path.to_string_lossy().replace('\\', "/").to_lowercase());
    let has = |part: &str| paths.iter().any(|path| path.contains(part));
    // Where its own command updates only what its own installer put there, and which Homebrew casks and WinGet
    // packages its maker names. None: its own command updates it wherever it lies.
    let (own_place, casks, winget): (Option<&[&str]>, &[&str], _) = match agent {
        Agent::Claude => (
            Some(&["/.local/share/claude/", "/claude/versions/", "/.local/bin/claude.exe"]),
            &["claude-code", "claude-code@latest"],
            Some("Anthropic.ClaudeCode"),
        ),
        Agent::Codex => (Some(&["/packages/standalone/"]), &["codex"], None),
        // Where its script installs without root.
        Agent::Copilot => (Some(&["/.local/bin/copilot"]), &["copilot-cli"], Some("GitHub.Copilot")),
        // Its curl installer's folder. `opencode upgrade` also finds npm and the others, but names no version first.
        Agent::OpenCode => (Some(&["/.opencode/bin/"]), &[], None),
        Agent::Cline => (Some(&[]), &[], None),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => (None, &[], None),
    };
    if let Some(package) = package(agent, version) {
        // A shim of pnpm is a script, and bun links into its own folder: their folders say it.
        let npm = has(&format!("/node_modules/{package}/"));
        let pnpm = ["/library/pnpm/", "/.local/share/pnpm/", "/appdata/local/pnpm/", "/pnpm/global/"].map(has);
        // Installed for one project, where a global install would change nothing.
        if has("/node_modules/.bin/") {
            return How::Unknown(OTHER);
        }
        if has("/.bun/") && (npm || has("/.bun/bin/")) {
            return How::Runs(Step::Bun(package));
        }
        if pnpm.contains(&true) {
            return How::Runs(Step::Pnpm(package));
        }
        // npm's own `.cmd` on Windows lies beside the package that it starts.
        let shim = found.extension().is_some_and(|end| end == "cmd")
            && found.with_file_name("node_modules").join(package).join("package.json").is_file();
        if npm || shim {
            return How::Runs(Step::Npm(package));
        }
    }
    if let Some(cask) = casks.iter().copied().find(|cask| has(&format!("/caskroom/{cask}/"))) {
        return How::Runs(Step::Cask(cask));
    }
    if let Some(id) = winget.filter(|_| has("/winget/")) {
        // Its maker's command. WinGet may ask for an administrator, so only the person runs it.
        return How::ByHand(format!("winget upgrade {id}"));
    }
    let own_here = own_place.is_none_or(|places| places.iter().any(|part| has(part)));
    if own_here && !own(agent).is_empty() && !has("/caskroom/") && !has("/cellar/") && !has("/winget/") {
        let before = agent == Agent::Codex && crate::agents::older(version, CODEX_UPDATES);
        let step = if before { Step::CodexInstaller } else { Step::Own(agent) };
        return if apart(real, version) { How::Beside(step) } else { How::Runs(step) };
    }
    How::Unknown(OTHER)
}

/// Whether the real file lies in a folder of its own version, as the installers of Claude Code, Codex and Cursor keep
/// them: then the new version goes beside it. Windows cannot rename or replace the links to a program that runs, so
/// never there.
fn apart(real: &Path, version: &str) -> bool {
    let path = real.to_string_lossy().replace('\\', "/");
    let kept = ["/claude/versions/", "/standalone/releases/", "/cursor-agent/versions/"]
        .iter()
        .any(|part| path.contains(part));
    let own = real.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        !version.is_empty() && (part == version || part.starts_with(&format!("{version}-")))
    });
    cfg!(unix) && kept && own
}

const OTHER: &str = "It was installed in a way that AgentMind does not know. Update it as you installed it.";
const NOT_HERE: &str = "Its program is not on this device.";

/// The version after a run that ended well, and what the command printed.
#[derive(Clone, Debug, PartialEq)]
pub struct Ran {
    pub version: String,
    pub said: String,
}

/// What went wrong, in one sentence, and what the command printed.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub why: String,
    pub said: String,
    /// What the person can run in a terminal instead.
    pub command: Option<String>,
}

/// Only after a click of the person, one at a time, and never as an administrator. Returns the version that runs now,
/// which is the same as before when it was the newest.
/// Can take ten minutes.
pub fn update(agent: Agent) -> Result<Ran, Failed> {
    static ONE: Mutex<()> = Mutex::new(());
    let failed = |why: &str| Failed { why: why.into(), said: String::new(), command: None };
    let Ok(_one) = ONE.try_lock() else { return Err(failed("Another update runs. Try again when it is done.")) };
    let step = match how(agent) {
        How::Runs(step) | How::Beside(step) => step,
        How::ByHand(command) => {
            return Err(Failed { command: Some(command), ..failed("It can only be updated in a terminal.") });
        }
        How::Unknown(why) => return Err(failed(why)),
    };
    let said = run(step)?;
    let version =
        version(agent).ok_or_else(|| failed("It ran, but the program does not start now. Install it again."))?;
    Ok(Ran { version, said })
}

fn run(step: Step) -> Result<String, Failed> {
    let (program, args) = step.command();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let set = |command: &mut Command| {
        // Without a terminal and a helper for passwords, sudo refuses at once instead of asking.
        command.env_remove("SUDO_ASKPASS");
    };
    let done = run_set(program, &args, &set, Duration::from_secs(10 * 60)).map_err(|e| Failed {
        why: e.to_string(),
        said: String::new(),
        command: Some(step.shown()),
    })?;
    let said = agentmind::secrets::clean(format!("{}\n{}", done.out, done.err).trim());
    if done.ok {
        return Ok(said);
    }
    let low = said.to_lowercase();
    let why = if ["eacces", "eperm", "permission denied", "access is denied", "not permitted", "sudo"]
        .iter()
        .any(|word| low.contains(word))
    {
        "It needs an administrator, which AgentMind never is. Run this in a terminal."
    } else {
        "The update did not work."
    };
    let command = if step == Step::Own(Agent::Codex) { Step::CodexInstaller.shown() } else { step.shown() };
    Err(Failed { why: why.into(), said, command: Some(command) })
}

/// The first Codex with `codex update`: rust-v0.126.0 has openai/codex#19933, and 0.125.0 not.
const CODEX_UPDATES: &str = "0.126.0";

/// From the maker's page, developers.openai.com/codex/cli, without its questions, as Codex itself runs it
/// (codex-rs/tui/src/update_action.rs). Both addresses lead to releases.openai.com, and only over https.
const CODEX_INSTALLER: &str = if cfg!(windows) {
    "$env:CODEX_NON_INTERACTIVE=1; irm https://chatgpt.com/codex/install.ps1 | iex"
} else {
    "curl -fsSL --proto =https https://chatgpt.com/codex/install.sh | CODEX_NON_INTERACTIVE=1 sh"
};

fn version(agent: Agent) -> Option<String> {
    let said =
        crate::agents::run(program(agent), &["--version"], None, Duration::from_secs(10)).ok()?.checked().ok()?;
    let word = said
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))?;
    Some(word.trim_end_matches(['.', ',']).into())
}

/// The first of that name in the PATH, else in the one of the person's shell, as `agents::run` finds it.
fn place(program: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd"].iter().map(|end| format!("{program}.{end}")).collect()
    } else {
        vec![program.into()]
    };
    let first = |paths: &std::ffi::OsStr| {
        std::env::split_paths(paths)
            .filter(|folder| folder.is_absolute())
            .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
            .find(|file| file.is_file())
    };
    let found = first(&std::env::var_os("PATH").unwrap_or_default());
    #[cfg(unix)]
    let found = found.or_else(|| first(crate::agents::shell_path().ok()?.as_ref()));
    found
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

    fn how_here(agent: Agent, found: &str, real: &str) -> How {
        how_at(agent, Path::new(found), Path::new(real), "0.180.0")
    }

    #[test]
    fn the_place_of_the_program_says_how_it_is_updated() {
        let home = "/home/ann";
        let npm = format!("{home}/.npm-global/lib/node_modules/@openai/codex/bin/codex.js");
        assert_eq!(
            how_here(Agent::Codex, &format!("{home}/.npm-global/bin/codex"), &npm),
            How::Runs(Step::Npm("@openai/codex"))
        );
        let pnpm = format!("{home}/.local/share/pnpm/global/5/node_modules/@openai/codex/bin/codex.js");
        assert_eq!(
            how_here(Agent::Codex, &format!("{home}/.local/share/pnpm/codex"), &pnpm),
            How::Runs(Step::Pnpm("@openai/codex"))
        );
        let bun = format!("{home}/.bun/install/global/node_modules/@anthropic-ai/claude-code/cli.js");
        assert_eq!(
            how_here(Agent::Claude, &format!("{home}/.bun/bin/claude"), &bun),
            How::Runs(Step::Bun("@anthropic-ai/claude-code"))
        );
        let cask = "/opt/homebrew/Caskroom/codex/0.146.1/codex-aarch64-apple-darwin";
        assert_eq!(how_here(Agent::Codex, "/opt/homebrew/bin/codex", cask), How::Runs(Step::Cask("codex")));
        let cask = "/opt/homebrew/Caskroom/claude-code@latest/2.1.0/claude";
        assert_eq!(
            how_here(Agent::Claude, "/opt/homebrew/bin/claude", cask),
            How::Runs(Step::Cask("claude-code@latest"))
        );
        let native = format!("{home}/.local/share/claude/versions/2.1.0");
        assert_eq!(
            how_here(Agent::Claude, &format!("{home}/.local/bin/claude"), &native),
            How::Runs(Step::Own(Agent::Claude))
        );
        let windows = r"C:\Users\ann\.local\bin\claude.exe";
        assert_eq!(how_here(Agent::Claude, windows, windows), How::Runs(Step::Own(Agent::Claude)));
        let standalone = format!("{home}/.codex/packages/standalone/releases/0.180.0/bin/codex");
        assert_eq!(
            how_here(Agent::Codex, &format!("{home}/.local/bin/codex"), &standalone),
            if cfg!(unix) { How::Beside(Step::Own(Agent::Codex)) } else { How::Runs(Step::Own(Agent::Codex)) }
        );
        let old = format!("{home}/.codex/packages/standalone/releases/0.125.0/bin/codex");
        let old = how_at(Agent::Codex, Path::new(&format!("{home}/.local/bin/codex")), Path::new(&old), "0.125.0");
        assert_eq!(old, if cfg!(unix) { How::Beside(Step::CodexInstaller) } else { How::Runs(Step::CodexInstaller) });
        let copilot = format!("{home}/.local/bin/copilot");
        assert_eq!(how_here(Agent::Copilot, &copilot, &copilot), How::Runs(Step::Own(Agent::Copilot)));
        let cask = "/opt/homebrew/Caskroom/copilot-cli/1.0.0/copilot";
        assert_eq!(how_here(Agent::Copilot, "/opt/homebrew/bin/copilot", cask), How::Runs(Step::Cask("copilot-cli")));
        let shim = format!("{home}/Library/pnpm/bin/codex");
        assert_eq!(how_here(Agent::Codex, &shim, &shim), How::Runs(Step::Pnpm("@openai/codex")));
        let opencode = format!("{home}/.opencode/bin/opencode");
        assert_eq!(how_here(Agent::OpenCode, &opencode, &opencode), How::Runs(Step::Own(Agent::OpenCode)));
        let npm = format!("{home}/.npm-global/lib/node_modules/@opencode/cli/bin/opencode");
        let two = how_at(Agent::OpenCode, Path::new(&npm), Path::new(&npm), "2.7.0");
        assert_eq!(two, How::Runs(Step::Npm("@opencode/cli")));
        let npm = format!("{home}/.npm-global/lib/node_modules/cline/bin/cline");
        assert_eq!(how_here(Agent::Cline, &npm, &npm), How::Runs(Step::Npm("cline")));
        for (agent, program) in [
            (Agent::Cursor, "cursor-agent"),
            (Agent::Antigravity, "agy"),
            (Agent::Kiro, "kiro-cli"),
            (Agent::Grok, "grok"),
        ] {
            let found = format!("{home}/.local/bin/{program}");
            assert_eq!(how_here(agent, &found, &found), How::Runs(Step::Own(agent)));
        }
        let winget = r"C:\Users\ann\AppData\Local\Microsoft\WinGet\Links\claude.exe";
        assert_eq!(how_here(Agent::Claude, winget, winget), How::ByHand("winget upgrade Anthropic.ClaudeCode".into()));
    }

    #[test]
    fn a_version_in_a_folder_of_its_own_is_updated_beside_the_one_that_runs() {
        let home = "/home/ann";
        let native = format!("{home}/.local/share/claude/versions/2.1.0");
        let claude =
            how_at(Agent::Claude, Path::new(&format!("{home}/.local/bin/claude")), Path::new(&native), "2.1.0");
        let release = format!("{home}/.codex/packages/standalone/releases/0.180.0-aarch64-apple-darwin/bin/codex");
        let codex =
            how_at(Agent::Codex, Path::new(&format!("{home}/.local/bin/codex")), Path::new(&release), "0.180.0");
        let cursor = format!("{home}/.local/share/cursor-agent/versions/2026.11.22-e9042b2/cursor-agent");
        let cursor = how_at(Agent::Cursor, Path::new(&cursor), Path::new(&cursor), "2026.11.22-e9042b2");
        for (how, agent) in [(claude, Agent::Claude), (codex, Agent::Codex), (cursor, Agent::Cursor)] {
            let step = Step::Own(agent);
            assert_eq!(how, if cfg!(unix) { How::Beside(step) } else { How::Runs(step) });
        }
        // Another version than the folder says, and a place without folders of versions.
        assert_eq!(
            how_at(Agent::Claude, Path::new(&native), Path::new(&native), "2.1.9"),
            How::Runs(Step::Own(Agent::Claude))
        );
        let grok = format!("{home}/.grok/bin/grok");
        assert_eq!(
            how_at(Agent::Grok, Path::new(&grok), Path::new(&grok), "2.0.25"),
            How::Runs(Step::Own(Agent::Grok))
        );
    }

    #[test]
    fn an_unknown_place_gets_no_command() {
        assert_eq!(how_here(Agent::Codex, "/usr/local/bin/codex", "/usr/local/bin/codex"), How::Unknown(OTHER));
        // A copy of one project, and a formula that its maker does not name.
        let project = "/home/ann/work/node_modules/.bin/codex";
        assert_eq!(how_here(Agent::Codex, project, project), How::Unknown(OTHER));
        let formula = "/opt/homebrew/Cellar/codex/0.146.1/bin/codex";
        assert_eq!(how_here(Agent::Codex, "/opt/homebrew/bin/codex", formula), How::Unknown(OTHER));
        assert_eq!(how_here(Agent::Claude, "", ""), How::Unknown(OTHER));
        assert_eq!(how_here(Agent::Copilot, "/usr/local/bin/copilot", "/usr/local/bin/copilot"), How::Unknown(OTHER));
        assert_eq!(how_here(Agent::Cline, "/usr/local/bin/cline", "/usr/local/bin/cline"), How::Unknown(OTHER));
        let cask = "/opt/homebrew/Caskroom/grok/1.0.0/grok";
        assert_eq!(how_here(Agent::Grok, "/opt/homebrew/bin/grok", cask), How::Unknown(OTHER));
    }

    #[test]
    fn each_step_is_the_command_of_its_maker() {
        assert_eq!(Step::Own(Agent::Claude).shown(), "claude update");
        assert_eq!(Step::Own(Agent::Codex).shown(), "codex update");
        assert_eq!(Step::Own(Agent::OpenCode).shown(), "opencode upgrade");
        assert_eq!(Step::Own(Agent::Cursor).shown(), "cursor-agent update");
        assert_eq!(Step::Own(Agent::Antigravity).shown(), "agy update");
        assert_eq!(Step::Own(Agent::Kiro).shown(), "kiro-cli update");
        assert_eq!(Step::Own(Agent::Grok).shown(), "grok update");
        assert_eq!(Step::Npm("@openai/codex").shown(), "npm install -g @openai/codex@latest");
        assert_eq!(Step::Pnpm("@openai/codex").shown(), "pnpm add -g @openai/codex@latest");
        assert_eq!(Step::Bun("@openai/codex").shown(), "bun install -g @openai/codex@latest");
        assert_eq!(Step::Cask("codex").shown(), "brew upgrade --cask codex");
        assert_eq!(Step::Own(Agent::Copilot).shown(), "copilot update");
        assert!(Step::CodexInstaller.shown().contains("CODEX_NON_INTERACTIVE=1"));
        assert!(Step::CodexInstaller.shown().contains("https://chatgpt.com/codex/install."));
    }

    #[test]
    fn agents_without_a_registry_are_not_asked() {
        for agent in [Agent::Antigravity, Agent::Kiro, Agent::Cursor, Agent::Grok] {
            assert_eq!(newest(agent), None);
        }
    }
}
