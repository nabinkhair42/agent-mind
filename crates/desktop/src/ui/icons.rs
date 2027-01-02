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
#[include = "apps/*.svg"]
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
        ArrowLeftRight,
        ArrowUpRight,
        AtSign,
        BookOpen,
        Bot,
        Brain,
        ChartColumn,
        ChevronsDownUp,
        ChevronsUpDown,
        CircleArrowDown,
        CircleDashed,
        CircleDot,
        Code,
        Coffee,
        Columns2,
        Cpu,
        ClipboardPaste,
        CopyPlus,
        CornerDownLeft,
        CornerDownRight,
        Download,
        Eraser,
        Eye,
        File,
        FileDiff,
        FileBraces,
        FileCode,
        FileMusic,
        FilePlay,
        FilePlus,
        FileText,
        FolderDown,
        FolderGit2,
        FolderInput,
        FolderPlus,
        FolderX,
        Gauge,
        Layers,
        GitBranch,
        GripVertical,
        Hand,
        Infinity,
        Keyboard,
        ListChecks,
        MessageSquare,
        MessagesSquare,
        FoldVertical,
        GitCommitHorizontal,
        GitMerge,
        GitPullRequest,
        GitPullRequestClosed,
        GitPullRequestDraft,
        Image,
        Laptop,
        Lightbulb,
        List,
        ListEnd,
        ListTree,
        LogIn,
        Monitor,
        Palette,
        Paperclip,
        Pause,
        PenLine,
        Pencil,
        Pin,
        PinOff,
        Play,
        Plug,
        Reply,
        Scissors,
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
        Volume2,
        VolumeX,
    ]
);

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

pub fn agentmind() -> Icon {
    Icon::empty().path("agentmind.svg")
}

/// From one strength to another and back. Only the picture that is there gets another strength, so no view is drawn
/// again, and few frames are enough. It stands at `from` for somebody who wants less motion, and in a window that
/// nobody sees.
fn fades(from: f32, to: f32) -> TimedTransformation {
    let of = Transformation::alpha;
    TimedTransformation::new(Duration::from_millis(1800))
        .from(of(from))
        .to(of(to))
        .with_easing(Easing::EaseInOut)
        .alternate()
        .with_max_fps(20.)
}

pub fn runs(cx: &App) -> impl IntoElement + use<> {
    svg()
        .path("works/step.svg")
        .size(theme::SMALL_ICON)
        .flex_none()
        .text_color(cx.theme().foreground)
        .with_timed_transformation(fades(1., DIM))
}

pub fn works(size: Pixels, color: Hsla) -> impl IntoElement + use<> {
    let part = |name: &'static str| svg().path(name).absolute().inset_0().size(size).text_color(color);
    let tiles = [
        part("works/first.svg").with_timed_transformation(fades(1., DIM)),
        part("works/second.svg").with_timed_transformation(fades(DIM, 1.)),
    ];
    div().relative().flex_none().size(size).children(tiles).child(part("works/dot.svg"))
}

/// `works` standing still, where it names the sessions rather than tells that one works.
pub fn still_works(size: Pixels, color: Hsla) -> Div {
    let part = |name: &'static str, color| svg().path(name).absolute().inset_0().size(size).text_color(color);
    div().relative().flex_none().size(size).children([
        part("works/first.svg", color),
        part("works/second.svg", color.opacity(DIM)),
        part("works/dot.svg", color),
    ])
}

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

pub fn vscode() -> Icon {
    Icon::empty().path("apps/vscode.svg")
}

/// By the id of the mode. One that a person made has the sign of an agent.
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

pub fn mark(of: Option<Agent>, cx: &App) -> impl IntoElement + use<> {
    named(of, agent(of).with_size(theme::MARK).text_color(cx.theme().muted_foreground))
}

pub fn worktree(session: &Session, cx: &App) -> Option<impl IntoElement + use<>> {
    let words = SharedString::from(words::worktree(session)?);
    let icon = Icon::new(assets::IconName::FolderGit2).with_size(theme::MARK).text_color(cx.theme().muted_foreground);
    let mark = div().id("worktree").flex_none().role(Role::Image).aria_label(words.clone());
    Some(
        mark.tooltip(move |window, cx| Tooltip::new(words.clone()).max_w(theme::DIALOG_WIDTH).build(window, cx))
            .child(icon),
    )
}

pub fn control_room(session: &Session, cx: &App) -> Option<impl IntoElement + use<>> {
    let words = words::control_room(session)?;
    let icon = Icon::new(assets::IconName::Network).with_size(theme::MARK).text_color(cx.theme().muted_foreground);
    let mark = div().id("control-room").flex_none().role(Role::Image).aria_label(words);
    Some(mark.tooltip(move |window, cx| Tooltip::new(words).build(window, cx)).child(icon))
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::path::Path;

    fn sources(folder: &Path, all: &mut String) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            match entry.path() {
                path if path.is_dir() => sources(&path, all),
                path if path.extension().is_some_and(|kind| kind == "rs") => {
                    *all += &std::fs::read_to_string(path).unwrap();
                }
                _ => {}
            }
        }
    }

    #[test]
    fn every_icon_that_the_window_names_is_in_the_program() {
        let mut all = String::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        // A file names the set under another word: `use gpui_kit::assets::IconName as Lucide;`.
        let mut words = vec!["IconName::".to_string()];
        for after in all.split("IconName as ").skip(1) {
            let word: String = after.chars().take_while(char::is_ascii_alphanumeric).collect();
            if !word.is_empty() {
                words.push(format!("{word}::"));
            }
        }
        let mut missing = Vec::new();
        for after in words.iter().flat_map(|word| all.split(word.as_str()).skip(1)) {
            let name: String = after.chars().take_while(char::is_ascii_alphanumeric).collect();
            if name.is_empty() {
                continue; // The line above.
            }
            // `FolderGit2` is `folder-git-2.svg`.
            let mut file = String::new();
            for letter in name.chars() {
                if !file.is_empty() && !letter.is_ascii_lowercase() {
                    file.push('-');
                }
                file.push(letter.to_ascii_lowercase());
            }
            if !matches!(Icons.load(&format!("icons/{file}.svg")), Ok(Some(icon)) if !icon.is_empty()) {
                missing.push(name);
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "add them to `More`: {missing:?}");
    }

    #[test]
    fn every_mark_that_is_named_by_its_file_is_in_the_program() {
        let named = include_str!("icons.rs").split(".path(\"").skip(1).filter_map(|after| after.split('"').next());
        let missing: Vec<_> = named.filter(|file| Marks::get(file).is_none()).collect();
        assert!(missing.is_empty(), "add them to `Marks`: {missing:?}");
    }
}
