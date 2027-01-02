use crate::CLAUDE_NEEDED;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blocked {
    InstallPlugin,
    ModOff,
    UpdateClaude,
    /// With an older Claude Code the person has to load the mod by a command.
    RestartSession,
    Starting,
    NoAnswer,
    UpdateCodex,
    /// The Codex that AgentMind runs has no `queue`, so a session open in a terminal takes nothing from here.
    OldCodex,
    /// The others are about a finished session that cannot go on: its folder does not exist any more.
    FolderGone,
    /// Claude Code deletes its transcripts after some weeks.
    TranscriptGone,
    FolderNotTrusted,
    OpenElsewhere,
    /// The person or their company switched off the list by which one sees what is open.
    BackgroundOff,
    /// It ran in the background before, and would lose what forbids it things.
    OtherRights,
    /// Its account changed, and the server keeps what the model thought for the organization from before.
    OtherThoughts,
}

/// What `Blocked` says where the mod is what is missing. A follow-up can be written all the same, and waits.
pub const ADD_ON_MISSING: &str = "Claude Code needs the AgentMind add-on to take what you write here.";
pub const ADD_ON_OFF: &str = "The AgentMind add-on is switched off in Claude Code.";
pub const ADD_ON_RELOAD: &str =
    "Type /reload-plugins in this session once, or restart it, to start the AgentMind add-on.";
pub const ADD_ON_STARTING: &str =
    "This session has not started the AgentMind add-on. It does that when its turn ends, or when you open it again.";
/// How `Blocked::OldCodex` ends, whatever the version before it.
pub const OLD_CODEX: &str =
    "on this computer cannot take a message while it is open in a terminal. Update Codex, or close the session there.";
pub const CLAUDE_SILENT: &str = "Claude Code did not say whether it has the AgentMind add-on.";

impl std::error::Error for Blocked {}

impl Blocked {
    const ALL: [Self; 15] = [
        Self::InstallPlugin,
        Self::UpdateClaude,
        Self::RestartSession,
        Self::ModOff,
        Self::Starting,
        Self::NoAnswer,
        Self::UpdateCodex,
        Self::OldCodex,
        Self::FolderGone,
        Self::TranscriptGone,
        Self::FolderNotTrusted,
        Self::OpenElsewhere,
        Self::BackgroundOff,
        Self::OtherRights,
        Self::OtherThoughts,
    ];

    /// Also when it is the reason of a failed follow-up. Then the window can offer what helps.
    pub fn named(sentence: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|why| why.to_string() == sentence)
    }
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::UpdateClaude => return write!(f, "Update Claude Code to version {CLAUDE_NEEDED} or later and restart this session to send follow-ups here."),
            Self::InstallPlugin => ADD_ON_MISSING,
            Self::ModOff => ADD_ON_OFF,
            Self::RestartSession => ADD_ON_RELOAD,
            Self::Starting => ADD_ON_STARTING,
            Self::NoAnswer => CLAUDE_SILENT,
            Self::TranscriptGone => "Claude Code no longer has this session, so nothing can go on from it.",
            Self::OldCodex => {
                let version = crate::agents::known_version(crate::Agent::Codex).map(|v| format!(" {v}"));
                return write!(f, "Codex{} {OLD_CODEX}", version.unwrap_or_default());
            }
            Self::UpdateCodex => "Update Codex to continue finished sessions here.",
            Self::FolderGone => "The folder of this session is gone, so it cannot go on.",
            Self::FolderNotTrusted => "Claude Code does not trust this folder yet, so it would run the hooks and servers of the project without asking.",
            Self::OpenElsewhere => "This session is open somewhere else, so your message was not added to it. Write there, or close it and send this again.",
            Self::BackgroundOff => "Claude Code's list of sessions is switched off, so AgentMind cannot see whether this one is open. Go on with it in Claude Code.",
            Self::OtherThoughts => "This account cannot read what the model thought under the one from before. Nothing is lost: switch back, or start a new session with a quote of this one.",
            Self::OtherRights => "Claude Code would give this session more rights than it had. Open it in Claude Code to go on.",
        })
    }
}
