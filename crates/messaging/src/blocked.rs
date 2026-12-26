//! Why a session takes no follow-up, and the sentence for it.

use crate::CLAUDE_NEEDED;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blocked {
    InstallPlugin,
    /// The mod is there but switched off.
    ModOff,
    UpdateClaude,
    /// The mod is on, but this session has not loaded it: with an older Claude Code the person has to say so.
    RestartSession,
    /// The same with one that loads it by itself.
    Starting,
    /// Claude Code did not say whether it has the mod.
    NoAnswer,
    UpdateCodex,
    /// The others are about a finished session that cannot go on: its folder does not exist any more.
    FolderGone,
    /// Claude Code deletes its transcripts after some weeks.
    TranscriptGone,
    FolderNotTrusted,
    OpenElsewhere,
    /// The person or their company switched background sessions off.
    BackgroundOff,
    /// It ran in the background before, and would go on with more rights than it had last.
    OtherRights,
    /// Claude Code starts its mode without checks only after the person accepted its own warning once.
    WarningFirst,
}

/// What `Blocked` says where the mod is what is missing. A follow-up can be written all the same, and waits.
pub const ADD_ON_MISSING: &str = "Claude Code needs the AgentMind add-on to take what you write here.";
pub const ADD_ON_OFF: &str = "The AgentMind add-on is switched off in Claude Code.";
pub const ADD_ON_RELOAD: &str =
    "Type /reload-plugins in this session once, or restart it, to start the AgentMind add-on.";
pub const ADD_ON_STARTING: &str =
    "This session has not started the AgentMind add-on. It does that when its turn ends, or when you open it again.";
pub const CLAUDE_SILENT: &str = "Claude Code did not say whether it has the AgentMind add-on.";

impl std::error::Error for Blocked {}

impl Blocked {
    const ALL: [Self; 14] = [
        Self::InstallPlugin,
        Self::UpdateClaude,
        Self::RestartSession,
        Self::ModOff,
        Self::Starting,
        Self::NoAnswer,
        Self::UpdateCodex,
        Self::FolderGone,
        Self::TranscriptGone,
        Self::FolderNotTrusted,
        Self::OpenElsewhere,
        Self::BackgroundOff,
        Self::OtherRights,
        Self::WarningFirst,
    ];

    /// The one that a sentence stands for, also when it is the reason of a failed follow-up. Then the window can offer
    /// what helps.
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
            Self::UpdateCodex => "Update Codex to continue finished sessions here.",
            Self::FolderGone => "The folder of this session is gone, so it cannot go on.",
            Self::FolderNotTrusted => "Claude Code does not trust the folder of this session yet. Run claude there once and say yes, then send this again.",
            Self::OpenElsewhere => "This session is open somewhere else, so your message was not added to it. Write there, or close it and send this again.",
            Self::BackgroundOff => "Background sessions are switched off in Claude Code, so AgentMind cannot go on with a finished session.",
            Self::OtherRights => "Claude Code would give this session more rights than it had. Open it in Claude Code to go on.",
            Self::WarningFirst => "Claude Code wants you to accept its warning about this mode first. Run claude --dangerously-skip-permissions once in a terminal and say yes, then send this again.",
        })
    }
}
