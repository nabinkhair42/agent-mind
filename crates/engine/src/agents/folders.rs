//! Where the agents and AgentMind keep their files.

use super::create_private;
use crate::error::Res;
use crate::graph::Agent;
use agentmind::ingest::{Ingester, transcripts};
use agentmind_messaging as messaging;
use std::path::PathBuf;

/// Where AgentMind keeps its data, and where the agents keep theirs.
#[derive(Clone, Default)]
pub struct Folders {
    pub data: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    /// OpenCode's data folder, which holds its database.
    pub opencode: PathBuf,
    /// OpenCode's state folder, where its background server leaves its address.
    pub opencode_state: PathBuf,
    pub copilot: PathBuf,
    /// Google's folder, where Antigravity keeps its conversations.
    pub gemini: PathBuf,
    pub kiro: PathBuf,
    pub cursor: PathBuf,
    pub grok: PathBuf,
    /// The database of Cursor's editor.
    pub cursor_editor: PathBuf,
    /// VS Code's user data folder.
    pub vscode: PathBuf,
}

impl Folders {
    /// This person's own. Creates the data folder.
    pub fn find() -> Res<Self> {
        let home = std::env::home_dir().ok_or("cannot find your home folder")?;
        let folder =
            |var: &str, default: &str| match std::env::var_os(var).filter(|path| !path.is_empty()).map(PathBuf::from) {
                None => Ok(home.join(default)),
                Some(path) if path.is_absolute() => Ok(path),
                // It would become a folder inside the one AgentMind was started from.
                Some(path) => {
                    Err(format!("{var} is set to {}, which is not a full path on this computer.", path.display()))
                }
            };
        // shortcut: OpenCode on Windows is assumed to use the same folders as on Linux, check on a Windows PC.
        let xdg = |var: &str, default: &str| folder(var, default).map(|path| path.join("opencode"));
        let editors = match std::env::consts::OS {
            "macos" => home.join("Library").join("Application Support"),
            "windows" => folder("APPDATA", r"AppData\Roaming")?,
            _ => folder("XDG_CONFIG_HOME", ".config")?,
        };
        let found = Self {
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
            cursor_editor: editors.join("Cursor").join("User").join("globalStorage").join("state.vscdb"),
            vscode: editors.join("Code"),
        };
        create_private(&found.data)?;
        std::fs::create_dir_all(found.data.join("claude"))?; // The Claude Code mod writes here before the first follow-up.
        Ok(found)
    }

    /// Every transcript file the agents keep here.
    pub fn transcripts(&self) -> Vec<(Agent, PathBuf)> {
        let mut all = transcripts(&[
            (Agent::Claude, &self.claude),
            (Agent::Codex, &self.codex),
            (Agent::Copilot, &self.copilot),
            (Agent::Antigravity, &self.gemini),
            (Agent::Kiro, &self.kiro),
            (Agent::Cursor, &self.cursor),
            (Agent::Grok, &self.grok),
        ]);
        // AgentMind writes one down only because Cursor does not. If it ever does, that one counts.
        let mut ours = transcripts(&[(Agent::Cursor, &self.data.join("cursor"))]);
        ours.retain(|(_, file)| {
            !all.iter().any(|(agent, own)| *agent == Agent::Cursor && own.file_name() == file.file_name())
        });
        all.append(&mut ours);
        all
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

    pub fn graph(&self) -> PathBuf {
        self.data.join("graph.db")
    }
}
