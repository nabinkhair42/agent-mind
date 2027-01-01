use super::create_private;
use crate::error::Res;
use crate::graph::Agent;
use crate::import;
use agentmind::accounts;
use agentmind::ingest::{Ingester, transcripts};
use agentmind_messaging as messaging;
use std::path::{Path, PathBuf};

#[derive(Clone, Default)]
pub struct Folders {
    pub data: PathBuf,
    /// Where skills of every agent can be, in `.agents/skills` and others.
    pub home: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    /// The data folder, with its database.
    pub opencode: PathBuf,
    /// The state folder, where its background server leaves its address.
    pub opencode_state: PathBuf,
    pub copilot: PathBuf,
    /// Where Antigravity keeps its conversations.
    pub gemini: PathBuf,
    pub kiro: PathBuf,
    pub cursor: PathBuf,
    pub grok: PathBuf,
    pub cline: PathBuf,
    /// The database of its editor.
    pub cursor_editor: PathBuf,
    /// The user data folder.
    pub vscode: PathBuf,
    /// For tasks without a project.
    pub documents: PathBuf,
}

/// Else the home folder. Linux can name it otherwise, in `user-dirs.dirs` of its folder for settings.
// shortcut: Windows can keep it anywhere, and only the usual places are looked at. Ask its registry if people miss theirs.
fn documents(home: &Path, settings: &Path) -> PathBuf {
    let named = || {
        let list = std::fs::read_to_string(settings.join("user-dirs.dirs")).ok()?;
        let named = list.lines().find_map(|line| line.trim().strip_prefix("XDG_DOCUMENTS_DIR="))?.trim_matches('"');
        Some(named.strip_prefix("$HOME").map_or_else(|| named.into(), |rest| home.join(rest.trim_start_matches('/'))))
    };
    let usual = ["Documents", "OneDrive/Documents"].map(|name| home.join(name));
    named().into_iter().chain(usual).find(|folder| folder.is_absolute() && folder.is_dir()).unwrap_or(home.into())
}

impl Folders {
    /// Creates the data folder.
    pub fn find() -> Res<Self> {
        let home = std::env::home_dir().ok_or("cannot find your home folder")?;
        let set = |var: &str| match std::env::var_os(var).filter(|path| !path.is_empty()).map(PathBuf::from) {
            // It would become a folder inside the one AgentMind was started from.
            Some(path) if !path.is_absolute() => {
                Err(format!("{var} is set to {}, which is not a full path on this computer.", path.display()))
            }
            path => Ok(path),
        };
        let folder = |var: &str, default: &str| set(var).map(|path| path.unwrap_or_else(|| home.join(default)));
        // shortcut: OpenCode on Windows is assumed to use the same folders as on Linux, check on a Windows PC.
        let xdg = |var: &str, default: &str| folder(var, default).map(|path| path.join("opencode"));
        let editors = match std::env::consts::OS {
            "macos" => home.join("Library").join("Application Support"),
            "windows" => folder("APPDATA", r"AppData\Roaming")?,
            _ => folder("XDG_CONFIG_HOME", ".config")?,
        };
        let cline = match (set("CLINE_SESSION_DATA_DIR")?, set("CLINE_DATA_DIR")?) {
            (Some(sessions), _) => sessions,
            (None, Some(data)) => data.join("sessions"),
            (None, None) => folder("CLINE_DIR", ".cline")?.join("data").join("sessions"),
        };
        let found = Self {
            home: home.clone(),
            data: folder("AGENTMIND_HOME", ".agentmind")?,
            claude: folder("CLAUDE_CONFIG_DIR", ".claude")?,
            codex: folder("CODEX_HOME", ".codex")?,
            opencode: xdg("XDG_DATA_HOME", ".local/share")?,
            opencode_state: xdg("XDG_STATE_HOME", ".local/state")?,
            copilot: folder("COPILOT_HOME", ".copilot")?,
            gemini: home.join(".gemini"),
            kiro: folder("KIRO_HOME", ".kiro")?,
            cursor: home.join(".cursor"),
            grok: folder("GROK_HOME", ".grok")?,
            cline,
            cursor_editor: editors.join("Cursor").join("User").join("globalStorage").join("state.vscdb"),
            documents: documents(&home, &editors),
            vscode: editors.join("Code"),
        };
        create_private(&found.data)?;
        std::fs::create_dir_all(found.data.join("claude"))?; // The Claude Code mod writes here before the first follow-up.
        Ok(found)
    }

    /// Where each agent with transcripts in files keeps them, without the accounts added in AgentMind.
    pub fn agent_homes(&self) -> [(Agent, &Path); 8] {
        [
            (Agent::Claude, &self.claude),
            (Agent::Codex, &self.codex),
            (Agent::Copilot, &self.copilot),
            (Agent::Antigravity, &self.gemini),
            (Agent::Kiro, &self.kiro),
            (Agent::Cursor, &self.cursor),
            (Agent::Grok, &self.grok),
            (Agent::Cline, &self.cline),
        ]
    }

    pub fn transcripts(&self) -> Vec<(Agent, PathBuf)> {
        let added = accounts::all(&self.data);
        let mut folders = self.agent_homes().to_vec();
        folders.extend(added.iter().map(|account| (account.agent, account.folder.as_path())));
        let mut all = transcripts(&folders);
        // AgentMind writes one down only because Cursor does not. If it ever does, that one counts.
        let mut ours = transcripts(&[(Agent::Cursor, &self.data.join("cursor"))]);
        ours.retain(|(_, file)| {
            !all.iter().any(|(agent, own)| *agent == Agent::Cursor && own.file_name() == file.file_name())
        });
        all.append(&mut ours);
        all
    }

    /// What would be read of each agent here, from the names of the files.
    pub fn found(&self, files: &[(Agent, PathBuf)]) -> Vec<(Agent, import::Found)> {
        import::found(files, &self.agent_homes(), &self.opencode)
    }

    pub fn reader(&self) -> Ingester {
        let mut reader = Ingester::new();
        reader.cursor = self.cursor_editor.clone();
        reader
    }

    pub fn homes(&self) -> messaging::Homes {
        messaging::Homes {
            data: self.data.clone(),
            codex: self.codex.clone(),
            opencode: self.opencode_state.clone(),
            vscode: self.vscode.clone(),
        }
    }

    pub fn places(&self) -> messaging::skills::Places {
        messaging::skills::Places {
            home: self.home.clone(),
            claude: self.claude.clone(),
            codex: self.codex.clone(),
            copilot: self.copilot.clone(),
            kiro: self.kiro.clone(),
            grok: self.grok.clone(),
        }
    }

    pub fn graph(&self) -> PathBuf {
        self.data.join("graph.db")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_are_found_where_the_person_has_them() {
        let home = std::env::temp_dir().join(format!("agentmind-documents-{}", std::process::id()));
        let settings = home.join(".config");
        std::fs::create_dir_all(&settings).unwrap();
        assert_eq!(documents(&home, &settings), home, "there are none");
        for folder in ["Documents", "Dokumente"] {
            std::fs::create_dir(home.join(folder)).unwrap();
        }
        assert_eq!(documents(&home, &settings), home.join("Documents"));
        let named = "XDG_MUSIC_DIR=\"$HOME/Musik\"\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n";
        std::fs::write(settings.join("user-dirs.dirs"), named).unwrap();
        assert_eq!(documents(&home, &settings), home.join("Dokumente"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
