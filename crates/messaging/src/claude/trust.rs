//! Where Claude Code keeps what it knows, and whether its person trusts a folder.

use crate::accounts::Own;
use crate::{Blocked, Res};
use agentmind::worktree;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The folder in which Claude Code keeps its sessions, its settings and its login, where the person set another one than the
/// usual.
fn config() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from)
}

/// Claude Code asks once whether a folder is to be trusted, because a project can hold hooks and servers that it starts. Without
/// a window it does not ask and starts them all, so AgentMind looks first. The file and the name in it are documented:
/// <https://code.claude.com/docs/en/permissions#project-allow-rules-and-workspace-trust>.
///
/// A person trusts a folder and not an account, so what they said in the usual one counts for those that they added too.
pub fn trusted(own: Own, folder: &Path) -> Res<()> {
    let usual = config().or_else(std::env::home_dir).unwrap_or_default();
    let trusts = |home: &Path| {
        let text = std::fs::read(home.join(".claude.json")).ok();
        let known: Value = text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        trusts(&known, folder)
    };
    if own.is_some_and(trusts) || trusts(&usual) { Ok(()) } else { Err(Blocked::FolderNotTrusted.into()) }
}

/// A repository counts as a whole, and a worktree by its main checkout. Any other folder also counts with one above it.
fn trusts(known: &Value, folder: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or(path.into());
    let folder = real(folder);
    let root = folder.ancestors().find(|above| above.join(".git").exists());
    let wanted = match worktree::of(&folder).and_then(|tree| tree.main) {
        Some(main) => vec![real(&main)],
        None => root.map_or_else(|| folder.ancestors().map(PathBuf::from).collect(), |root| vec![root.into()]),
    };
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
    use serde_json::json;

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
        std::fs::remove_dir_all(dir).unwrap();
    }
}
