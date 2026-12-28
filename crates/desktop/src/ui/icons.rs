//! The kit's icons, and the marks of the agents.

use crate::theme;
use agentmind_desktop::graph::{Agent, Session};
use agentmind_desktop::words;
use gpui_kit::assets::Assets;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, tooltip::Tooltip};
use gpui_kit::*;
use std::borrow::Cow;
use std::time::Duration;

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/icons"]
#[include = "agents/*.svg"]
#[include = "agentmind.svg"]
#[include = "stop.svg"]
#[include = "works/*.svg"]
struct Marks;

// Icons of the kit's own set that it does not put into a program by itself.
gpui_kit::assets::icon_assets!(
    More,
    [
        Activity,
        Archive,
        ArchiveRestore,
        ArrowUpRight,
        BookOpen,
        Bot,
        Brain,
        ChartColumn,
        ChevronsDownUp,
        CircleArrowDown,
        CircleDashed,
        CircleDot,
        Code,
        Columns2,
        Cpu,
        ClipboardPaste,
        CornerDownLeft,
        CornerDownRight,
        Download,
        Eraser,
        Eye,
        File,
        FileDiff,
        FileBraces,
        FileCode,
        FileText,
        FolderDown,
        FolderGit2,
        FolderX,
        Forward,
        Gauge,
        Layers,
        GitBranch,
        GripVertical,
        Hand,
        Infinity,
        Keyboard,
        ListChecks,
        MessageSquare,
        FoldVertical,
        GitCommitHorizontal,
        GitMerge,
        GitPullRequest,
        GitPullRequestClosed,
        GitPullRequestDraft,
        Image,
        Laptop,
        ListEnd,
        ListTree,
        LogIn,
        Monitor,
        Paperclip,
        Pencil,
        Pin,
        PinOff,
        Plug,
        ScrollText,
        ShieldCheck,
        ShieldOff,
        Split,
        SquareArrowRight,
        SquareDot,
        SquareKanban,
        SquareMinus,
        SquarePlus,
        SquareSlash,
        TextWrap,
        Trash,
        UnfoldVertical,
        Unplug,
        Wrench,
    ]
);

/// How strong the part of a sign is that has no light.
const DIM: f32 = 0.25;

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

/// From one strength to another and back. Only the picture that is there gets another strength, so no view is drawn again,
/// and few frames are enough. It stands at `from` for somebody who wants less motion, and in a window that nobody sees.
fn fades(from: f32, to: f32) -> TimedTransformation {
    let of = Transformation::alpha;
    TimedTransformation::new(Duration::from_millis(1800))
        .from(of(from))
        .to(of(to))
        .with_easing(Easing::EaseInOut)
        .alternate()
        .with_max_fps(20.)
}

/// The sign of one step that runs: a dot that fades and comes back.
pub fn runs(cx: &App) -> impl IntoElement + use<> {
    svg()
        .path("works/step.svg")
        .size(theme::SMALL_ICON)
        .flex_none()
        .text_color(cx.theme().foreground)
        .with_timed_transformation(fades(1., DIM))
}

/// The sign of an agent that works: the mark of AgentMind, in which a light goes from one tile to the other and back.
pub fn works(size: Pixels, color: Hsla) -> impl IntoElement + use<> {
    let part = |name: &'static str| svg().path(name).absolute().inset_0().size(size).text_color(color);
    let tiles = [
        part("works/first.svg").with_timed_transformation(fades(1., DIM)),
        part("works/second.svg").with_timed_transformation(fades(DIM, 1.)),
    ];
    div().relative().flex_none().size(size).children(tiles).child(part("works/dot.svg"))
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
        Some(Agent::Grok) => Icon::empty().path("agents/grok.svg"),
        Some(Agent::Cline) => Icon::empty().path("agents/cline.svg"),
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
    Some(
        mark.tooltip(move |window, cx| Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx))
            .child(icon),
    )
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
