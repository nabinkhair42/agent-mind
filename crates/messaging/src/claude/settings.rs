//! What Claude Code is started with: the add-on, the command for asking others, and what it may read.

use crate::Res;
use agentmind::{attached, pictures};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The options that give a new session the mod, also where it is not installed.
pub(crate) fn with_mod(data: &Path, sender: Option<&str>) -> Res<[String; 4]> {
    Ok(["--plugin-dir".into(), mod_copy(data)?, "--settings".into(), settings(data, sender)])
}

/// The same after an update, for sessions that run with the one from before.
pub(crate) fn renew_copy(data: &Path) -> Res<()> {
    if data.join("claude-mod").exists() { mod_copy(data).map(drop) } else { Ok(()) }
}

/// A copy of the mod for sessions that AgentMind starts. Claude Code writes files of its own beside a mod that is given
/// this way, so it cannot be the one inside the app.
fn mod_copy(data: &Path) -> Res<String> {
    let folder = data.join("claude-mod");
    for (name, text) in [
        (".claude-plugin/plugin.json", include_str!("../../claude-mod/.claude-plugin/plugin.json")),
        ("hooks/hooks.json", include_str!("../../claude-mod/hooks/hooks.json")),
        ("hooks/register.js", include_str!("../../claude-mod/hooks/register.js")),
        ("skills/sessions/SKILL.md", include_str!("../../claude-mod/skills/sessions/SKILL.md")),
    ] {
        let file = folder.join(name);
        if std::fs::read(&file).is_ok_and(|there| there == text.as_bytes()) {
            continue;
        }
        std::fs::create_dir_all(file.with_file_name(""))?;
        std::fs::write(file, text)?;
    }
    Ok(folder.to_str().ok_or("AgentMind's folder has a name that Claude Code cannot read.")?.into())
}

/// Where the `agentmind` command is: beside this program, in an app that is installed.
fn program() -> PathBuf {
    let beside =
        std::env::current_exe().map(|me| me.with_file_name(format!("agentmind{}", std::env::consts::EXE_SUFFIX)));
    beside.ok().filter(|program| program.is_file()).unwrap_or("agentmind".into())
}

/// The same for an agent that starts it as its MCP server. None when it is not installed beside this program, because such a
/// server needs a full path.
pub(crate) fn server() -> Option<String> {
    Some(program()).filter(|program| program.is_absolute())?.into_os_string().into_string().ok()
}

/// The same as an agent on this computer writes it, in sh and in PowerShell alike. Git Bash on Windows would take each
/// `\` away. In quotes PowerShell needs an `&` before it.
pub fn in_shell() -> String {
    let path = program().to_string_lossy().into_owned();
    quoted(if cfg!(windows) { path.replace('\\', "/") } else { path })
}

pub(super) fn quoted(path: String) -> String {
    match () {
        _ if path.chars().all(|c| c.is_alphanumeric() || "/._-:".contains(c)) => path,
        // The two shells do not agree on how to write one.
        _ if path.contains(|c: char| c == '\'' || c.is_control()) => "agentmind".into(),
        _ => format!("'{path}'"),
    }
}

/// Tells the copy of the mod where the `agentmind` command is. The session may also read the pictures and files that go with
/// messages, which are outside of its folder. One that a teammate starts reads only what the same one sent.
pub(super) fn settings(data: &Path, sender: Option<&str>) -> String {
    let mut settings =
        json!({ "pluginConfigs": { "agentmind@inline": { "options": { "program": program().to_string_lossy() } } } });
    let folders = [pictures::folder(data), attached::folder(data)]
        .map(|folder| sender.map_or(folder.clone(), |sender| attached::theirs(&folder, sender)));
    settings["permissions"] = json!({ "allow": folders.map(|folder| reads(&folder.to_string_lossy())) });
    settings.to_string()
}

/// The rule that lets Claude Code read a folder without a question. Two slashes begin a path from the root, and a drive of
/// Windows is written like a folder.
pub(super) fn reads(folder: &str) -> String {
    let folder = folder.replace('\\', "/");
    let folder = match folder.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => format!("{}/{rest}", drive.to_lowercase()),
        _ => folder.trim_start_matches('/').into(),
    };
    format!("Read(//{folder}/**)")
}
