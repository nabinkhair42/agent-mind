//! Where Claude Code keeps what it knows, and whether its person trusts a folder.

use crate::accounts::Own;
use crate::{Blocked, Res};
use agentmind::store::clip;
use agentmind::worktree;
use serde_json::{Map, Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};

fn config() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from)
}

/// Claude Code asks once whether a folder is to be trusted, because a project can hold hooks and servers that it
/// starts. Without a window it does not ask and starts them all, so AgentMind looks first. The file and the name in it
/// are documented: <https://code.claude.com/docs/en/permissions#project-allow-rules-and-workspace-trust>. A person
/// trusts a folder and not an account, so what they said in the usual one counts for those that they added too.
pub fn trusted(data: &Path, own: Own, folder: &Path) -> Res<()> {
    let in_claude = |own: Own| trusts(&known(own), folder);
    if own.is_some() && in_claude(own) || in_claude(None) || ours(data, folder, home().as_deref()) {
        Ok(())
    } else {
        Err(Blocked::FolderNotTrusted.into())
    }
}

/// The folders that AgentMind made for tasks without a project, and those that the person trusted in the window, one in
/// a line.
fn list(data: &Path) -> PathBuf {
    data.join("own-folders")
}

/// Only for one that AgentMind has just made: it was empty, so nothing in it could start by itself, and Claude Code
/// need not be asked. Nothing is written to its settings.
pub fn note_made(data: &Path, folder: &Path) -> Res<()> {
    let folder = folder.canonicalize()?.to_string_lossy().into_owned();
    // A name with a line break would trust a second folder that nobody saw.
    if folder.contains(['\n', '\r']) {
        return Err(Blocked::FolderNotTrusted.into());
    }
    let mut list = std::fs::OpenOptions::new().create(true).append(true).open(list(data))?;
    Ok(list.write_all(format!("{folder}\n").as_bytes())?)
}

/// Only for the click of the person in the window, after they saw the folder: no agent, command or other device may
/// call it. It counts as much as a yes in Claude Code, and nothing is written to Claude Code's files.
pub fn trust(data: &Path, folder: &Path) -> Res<()> {
    trust_below(data, folder, home().as_deref())
}

/// Claude Code never notes a yes for the home folder, so one there counts for that folder alone, and so does one for a
/// folder whose repository is the home folder.
fn trust_below(data: &Path, folder: &Path, home: Option<&Path>) -> Res<()> {
    let folder = real(folder);
    match wanted(&folder).swap_remove(0) {
        root if Some(root.as_path()) == home => note_made(data, &folder),
        root => note_made(data, &root),
    }
}

/// A yes for the home folder only for itself. `home` is real.
fn ours(data: &Path, folder: &Path, home: Option<&Path>) -> bool {
    let text = std::fs::read_to_string(list(data)).unwrap_or_default();
    let list: Vec<&Path> = text.lines().map(Path::new).collect();
    let yes = |folder: &&Path| (folder.to_string_lossy().into(), json!({ "hasTrustDialogAccepted": true }));
    let below: Map<_, _> = list.iter().filter(|folder| Some(**folder) != home).map(yes).collect();
    list.contains(&real(folder).as_path()) || trusts(&json!({ "projects": below }), folder)
}

fn home() -> Option<PathBuf> {
    std::env::home_dir().map(|home| real(&home))
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or(path.into())
}

fn known(own: Own) -> Value {
    let usual = || config().or_else(std::env::home_dir).unwrap_or_default();
    let text = std::fs::read(own.map_or_else(usual, PathBuf::from).join(".claude.json")).ok();
    text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// In characters.
const MAX_NAME: usize = 30;

/// Claude Code notes it when somebody signs in, and has no command that says it.
pub fn person(own: Own, email: &str) -> String {
    let login = &known(own)["oauthAccount"];
    let same = !email.is_empty() && login["emailAddress"] == email;
    let names = ["fullName", "displayName"].into_iter().filter_map(|key| login[key].as_str()).map(str::trim);
    clip(names.into_iter().find(|name| same && !name.is_empty()).unwrap_or_default(), MAX_NAME)
}

/// A repository counts as a whole, and a worktree by its main checkout. Any other folder also counts with one above it.
/// The first is the folder that a yes is for. `folder` is real.
fn wanted(folder: &Path) -> Vec<PathBuf> {
    let root = folder.ancestors().find(|above| above.join(".git").exists());
    match worktree::of(folder).and_then(|tree| tree.main) {
        Some(main) => vec![real(&main)],
        None => root.map_or_else(|| folder.ancestors().map(PathBuf::from).collect(), |root| vec![root.into()]),
    }
}

fn trusts(known: &Value, folder: &Path) -> bool {
    let wanted = wanted(&real(folder));
    known["projects"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, about)| about["hasTrustDialogAccepted"] == true)
        .any(|(path, _)| wanted.contains(&real(Path::new(path))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_counts_with_the_one_that_its_person_trusts() {
        let dir = std::env::temp_dir().join(format!("agentmind-trust-{}", std::process::id()));
        for folder in ["plain/deep", "shop/.git/worktrees/one", "shop/src", "tree", "plain/other/.git"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let own = dir.join("shop/.git/worktrees/one");
        std::fs::write(dir.join("tree/.git"), format!("gitdir: {}", own.display())).unwrap();
        let trusts = |known: &str, folder: &str| {
            let known = json!({ "projects": { dir.join(known).to_str().unwrap(): { "hasTrustDialogAccepted": true }, "/none": {} } });
            super::trusts(&known, &dir.join(folder))
        };
        assert!(trusts("plain", "plain/deep") && trusts("shop", "shop/src") && trusts("shop", "tree"));
        assert!(!trusts("plain/deep", "plain") && !trusts("shop/src", "shop") && !trusts("plain", "shop"));
        assert!(!trusts("plain", "plain/other"), "another repository inside is asked for on its own");
        assert!(!super::trusts(&Value::Null, &dir));
        note_made(&dir, &dir.join("plain")).unwrap();
        let ours = |folder: &str| super::ours(&dir, &dir.join(folder), None);
        assert!(ours("plain") && ours("plain/deep") && !ours("plain/other") && !ours("shop"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_yes_in_the_window_counts_as_one_in_claude_code_and_for_the_home_folder_alone() {
        let dir = std::env::temp_dir().join(format!("agentmind-yes-{}", std::process::id()));
        for folder in
            ["data", "plain/deep", "shop/.git/worktrees/one", "shop/src", "tree", "home/deep", "dots/.git", "dots/a"]
        {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        std::fs::write(dir.join("tree/.git"), format!("gitdir: {}", dir.join("shop/.git/worktrees/one").display()))
            .unwrap();
        let data = dir.join("data");
        let yes = |folder: &str, home: &str| trust_below(&data, &dir.join(folder), Some(&dir.join(home))).unwrap();
        let ours = |folder: &str, home: &str| super::ours(&data, &dir.join(folder), Some(&dir.join(home)));
        yes("plain", "home");
        assert!(ours("plain", "home") && ours("plain/deep", "home") && !ours("shop", "home"));
        yes("tree", "home");
        assert!(ours("shop", "home") && ours("shop/src", "home"), "a worktree is trusted by its main checkout");
        yes("home", "home");
        assert!(ours("home", "home") && !ours("home/deep", "home"), "Claude Code never notes a yes for it");
        yes("dots/a", "dots");
        assert!(ours("dots/a", "dots") && !ours("dots", "dots"), "the home folder as a repository is not trusted");
        // Windows allows no line break in a name.
        if cfg!(unix) {
            let broken = dir.join("one\nhome");
            std::fs::create_dir_all(&broken).unwrap();
            assert!(trust(&data, &broken).is_err());
            assert!(!std::fs::read_to_string(list(&data)).unwrap().contains("one"));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
