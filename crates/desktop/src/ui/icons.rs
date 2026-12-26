//! The kit's icons, and the marks of the agents.

use crate::theme;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::words;
use gpui_kit::assets::Assets;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, IconNamed as _, Sizable as _, tooltip::Tooltip};
use gpui_kit::*;
use std::borrow::Cow;
use std::f32::consts::PI;
use std::time::Duration;

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/icons"]
#[include = "agents/*.svg"]
#[include = "agentmind.svg"]
#[include = "stop.svg"]
struct Marks;

// Icons of the kit's own set that it does not put into a program by itself.
gpui_kit::assets::icon_assets!(More, [
    Archive, ArchiveRestore, ArrowUpRight, BookOpen, Bot, Brain, ChartColumn, CircleArrowDown, CircleDashed, CircleDot, Code, Columns2, Cpu, CornerDownLeft, CornerDownRight, Download, Eye, File, FileDiff, FileBraces, FileCode, FileText, FolderDown, FolderGit2, Forward, Gauge, GitBranch, GripVertical, Hand, Infinity, Keyboard, ListChecks, MessageSquare, FoldVertical, GitCommitHorizontal, GitMerge, GitPullRequest, GitPullRequestClosed, GitPullRequestDraft, Image, Laptop, ListEnd, ListTree, LogIn, Monitor, Paperclip, Pencil, Pin, PinOff, Plug, ScrollText, ShieldCheck, ShieldOff, Split, SquareArrowRight, SquareDot, SquareKanban,
    SquareMinus, SquarePlus, SquareSlash, TextWrap, Trash, UnfoldVertical, Unplug, Wrench,
]);

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(mark) = Marks::get(path) {
            return Ok(Some(mark.data));
        }
        More.load(path)?.map_or_else(|| Assets.load(path), |icon| Ok(Some(icon)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Assets.list(path)
    }
}

/// The mark of AgentMind itself, in the color of the text around it.
pub fn agentmind() -> Icon {
    Icon::empty().path("agentmind.svg")
}

/// Turns while something runs. The graphics card moves the picture that is there, so nothing is drawn again. It stands
/// still for somebody who wants less motion, and in a window that nobody sees.
pub fn runs(cx: &App) -> impl IntoElement + use<> {
    let turns = TimedTransformation::rotation(Duration::from_millis(1200), Transformation::default());
    svg().path(IconName::LoaderCircle.path()).size(theme::SMALL_ICON).flex_none().text_color(cx.theme().foreground).with_timed_transformation(turns)
}

/// The sign of an agent that works: the mark of AgentMind, which makes half a turn, rests and goes on. It looks the same after
/// each. `moves` is false while it waits. See `runs` for what the motion costs.
pub fn works(moves: bool, cx: &App) -> impl IntoElement + use<> {
    let turn = |by: f32| Transformation::rotate(radians(by));
    let turns = TimedTransformation::new(Duration::from_millis(1800)).from(turn(0.)).to(turn(PI)).with_easing(Easing::EaseInOut);
    let mark = svg().path("agentmind.svg").size(theme::SMALL_ICON).flex_none();
    if moves { mark.text_color(cx.theme().link).with_timed_transformation(turns) } else { mark.text_color(cx.theme().muted_foreground) }
}

/// This computer, or another one.
pub fn computer(here: bool) -> Icon {
    Icon::new(if here { assets::IconName::Laptop } else { assets::IconName::Monitor })
}

pub fn agent(agent: Option<Agent>) -> Icon {
    match agent {
        Some(Agent::Claude) => Icon::empty().path("agents/claude.svg"),
        Some(Agent::Codex) => Icon::empty().path("agents/codex.svg"),
        Some(Agent::OpenCode) => Icon::empty().path("agents/opencode.svg"),
        Some(Agent::Copilot) => Icon::empty().path("agents/githubcopilot.svg"),
        Some(Agent::Antigravity) => Icon::empty().path("agents/antigravity.svg"),
        Some(Agent::Kiro) => Icon::empty().path("agents/kiro.svg"),
        Some(Agent::Cursor) => Icon::empty().path("agents/cursor.svg"),
        None => Icon::new(IconName::SquareTerminal),
    }
}

/// How an agent works, by the id of its mode. One that a person made has the sign of an agent.
pub fn mode(id: Option<&str>) -> Icon {
    use assets::IconName::*;
    Icon::new(match id {
        None => CircleDashed,
        Some("default" | "interactive") => Hand,
        Some("acceptEdits" | "workspace" | "build") => Pencil,
        Some("plan") => ListChecks,
        Some("read-only") => Eye,
        Some("auto" | "approve-for-me" | "dontAsk") => ShieldCheck,
        Some("autopilot") => Infinity,
        Some("bypassPermissions" | "full-access") => ShieldOff,
        Some(_) => Bot,
    })
}

/// An agent's mark in quiet grey, with its name.
pub fn mark(of: Option<Agent>, cx: &App) -> impl IntoElement + use<> {
    named(of, agent(of).with_size(theme::MARK).text_color(cx.theme().muted_foreground))
}

/// The small mark of a session that works in a worktree, which names the branch when the pointer rests on it.
pub fn worktree(session: &Session, cx: &App) -> Option<impl IntoElement + use<>> {
    let words = SharedString::from(words::worktree(session)?);
    let icon = Icon::new(assets::IconName::FolderGit2).with_size(theme::MARK).text_color(cx.theme().muted_foreground);
    let mark = div().id("worktree").flex_none().role(Role::Image).aria_label(words.clone());
    Some(mark.tooltip(move |window, cx| Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx)).child(icon))
}

/// The icon of an agent, which says the agent's name when the pointer rests on it.
pub fn named(of: Option<Agent>, icon: Icon) -> impl IntoElement + use<> {
    let name = SharedString::from(words::agent(of).unwrap_or("Unknown agent"));
    div()
        .id("mark")
        .flex_none()
        .role(Role::Image)
        .aria_label(name.clone())
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .child(icon)
}
