//! The menu of one session, the same below its title and on its row and its card.

use super::{Archive, Mark, Pin, Rename, Shared, folder};
use crate::theme;
use agentmind_desktop::app::{hide, shown_path};
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::kept::stays;
use agentmind_desktop::task::{can_fork, forks};
use gpui_kit::assets::IconName;
use gpui_kit::base::actions::Cancel;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    /// Pins it, or takes the pin away.
    Pin,
    Rename,
    /// Marks it as unread, or as read.
    Mark,
    /// Goes on from it in a new session.
    Fork,
    /// Goes on with its work in a new task of another agent.
    HandOver,
    /// Archives it, or brings it back.
    Archive,
    /// Brings the work of its worktree into the main checkout.
    BringBack,
    /// Removes its worktree.
    Remove,
}

/// What the person chose for a session. The shell does it.
#[derive(Clone)]
pub struct Asked {
    pub id: String,
    pub what: What,
    /// The message up to and with which `What::Fork` copies it, by the agent's own id. None: all of it.
    pub at: Option<String>,
}

/// The name and the icon, which say what a click does now.
pub fn face(what: What, id: &str, shared: &Shared) -> (&'static str, Icon) {
    let kept = shared.kept();
    let (name, icon) = match what {
        What::Pin if kept.pinned.iter().any(|pinned| pinned == id) => ("Unpin", IconName::PinOff),
        What::Pin => ("Pin", IconName::Pin),
        What::Rename => ("Rename", IconName::Pencil),
        What::Mark if kept.unread.contains(id) => ("Mark as read", IconName::Eye),
        What::Mark => ("Mark as unread", IconName::Eye),
        // The kit's one points up.
        What::Fork => return ("Fork", Icon::new(IconName::Split).rotate(percentage(0.25))),
        What::HandOver => ("Continue in another agent", IconName::Forward),
        What::Archive if kept.archived.contains_key(id) => ("Unarchive", IconName::ArchiveRestore),
        What::Archive => ("Archive", IconName::Archive),
        What::BringBack => ("Bring work back", IconName::FolderDown),
        What::Remove => ("Remove worktree", IconName::Trash),
    };
    (name, Icon::new(icon))
}

fn ask<T: EventEmitter<Asked>>(from: &Entity<T>, id: &str, what: What, cx: &mut App) {
    from.update(cx, |_, cx| cx.emit(Asked { id: id.into(), what, at: None }));
}

pub fn menu<T: EventEmitter<Asked>>(menu: PopupMenu, from: &Entity<T>, session: &Session, shared: &Shared, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    // Whether the folder is still there is read in the background. Until then it is taken to be.
    if let Some(path) = session.folder.clone() {
        let (from, session, shared) = (from.clone(), session.clone(), shared.clone());
        cx.spawn_in(window, async move |menu, cx| {
            if !cx.background_spawn(async move { folder::is_there(&path) }).await {
                let _ = menu.update_in(cx, |menu, window, cx| menu.rebuild(window, cx, |menu, window, cx| fill(menu, &from, &session, false, &shared, window, cx)));
            }
        })
        .detach();
    }
    fill(menu.accessibility_label("Session").min_w(theme::SESSION_MENU), from, session, true, shared, window, cx)
}

/// `there` says that the folder of the session exists.
fn fill<T: EventEmitter<Asked>>(menu: PopupMenu, from: &Entity<T>, session: &Session, there: bool, shared: &Shared, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let (archived, next) = (shared.kept().archived.contains_key(&session.id), shared.next_agent(session));
    let red = theme::danger(cx.theme());
    let item = |what: What, letter: &'static str, why: Option<&'static str>| {
        let (from, id) = (from.clone(), session.id.clone());
        row(face(what, &id, shared), letter, why, (what == What::Remove).then_some(red)).on_click(move |_, _, cx| ask(&from, &id, what, cx))
    };
    let icon = |icon| Some(roomy(Icon::new(icon)));

    let texts = [("Title", Some(hide(&session.title))), ("Folder", session.folder.as_ref().map(|f| shown_path(&f.to_string_lossy()))), ("Session ID", Some(hide(&session.id)))];
    let menu = menu.item(item(What::Pin, "P", None)).item(item(What::Rename, "R", None)).submenu_with_icon(icon(IconName::Copy), "Copy", window, cx, move |menu, _, _| {
        texts.iter().fold(menu, |menu, (name, text)| match text.clone() {
            Some(text) => menu.item(plain(name).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))),
            None => menu,
        })
    });
    let menu = menu.separator().item(item(What::Mark, "U", stays(session)));
    let menu = match session.folder.clone().filter(|_| there) {
        // They stay in the menu, so nobody looks for them on the other computer.
        None => {
            let why = if session.computer.is_some() { "On another device" } else { "No folder" };
            let open = row(("Open in", Icon::new(IconName::ArrowUpRight)), "", Some(why), None);
            let menu = if can_fork(session) { menu.separator().item(item(What::Fork, "", Some(why))) } else { menu };
            menu.separator().item(open)
        }
        Some(path) => menu
            .when(forks(session) || next.is_some(), |menu| menu.separator())
            .when(forks(session), |menu| menu.item(item(What::Fork, "", None)))
            .when(next.is_some(), |menu| menu.item(item(What::HandOver, "", None)))
            .separator()
            .submenu_with_icon(icon(IconName::ArrowUpRight), "Open in", window, cx, move |menu, _, _| places(menu, &path)),
    };
    let menu = match session.worktree.as_ref().filter(|tree| there && tree.main.is_some()) {
        None => menu,
        Some(tree) => {
            let open = !matches!(session.state, State::Finished | State::Unknown);
            menu.item(item(What::BringBack, "", None)).when(tree.ours, |menu| menu.item(item(What::Remove, "", open.then_some("It is open"))))
        }
    };
    menu.separator().item(item(What::Archive, "A", stays(session).filter(|_| !archived)))
}

/// Where a folder can be opened.
pub fn places(menu: PopupMenu, path: &Path) -> PopupMenu {
    let (files, code) = (path.to_path_buf(), path.to_path_buf());
    let menu = menu.item(row((folder::FILES, IconName::FolderOpen.into()), "", None, None).on_click(move |_, window, cx| folder::show(files.clone(), window, cx)));
    if !folder::has_code() {
        return menu;
    }
    menu.item(row(("VS Code", IconName::Code.into()), "", None, None).on_click(move |_, window, cx| folder::open_in_code(code.clone(), window, cx)))
}

/// Something of the chosen row or card that the keyboard's way to its menu can name. It has no size, so no click reaches it.
pub fn chosen(focus: &FocusHandle) -> Div {
    div().absolute().track_focus(focus)
}

/// The kit has one height for the rows of a menu. The space around the icon makes them higher, and sets the words apart.
pub fn roomy(icon: Icon) -> Icon {
    icon.with_size(theme::ICON).my((theme::NAV_ROW - theme::ICON) / 2.).mr(theme::TIGHT)
}

/// A row with its letter at the right, or why it is not possible now.
pub fn row((name, icon): (&'static str, Icon), letter: &'static str, why: Option<&'static str>, color: Option<Hsla>) -> PopupMenuItem {
    let color = color.filter(|_| why.is_none());
    let icon = color.map_or(icon.clone(), |color| icon.text_color(color));
    let words = move |_: &mut Window, cx: &mut App| {
        let quiet = div().text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(why.unwrap_or(letter));
        h_flex().flex_1().gap(theme::WIDE).justify_between().when_some(color, |d, color| d.text_color(color)).child(name).child(quiet)
    };
    let label = why.map_or(name.to_string(), |why| format!("{name}, not possible: {why}"));
    PopupMenuItem::element(words).icon(roomy(icon)).accessibility_label(label).disabled(why.is_some())
}

/// A row for what takes something away for good, in red.
pub fn loses(name: &'static str, icon: impl Into<Icon>, cx: &App) -> PopupMenuItem {
    let red = theme::danger(cx.theme());
    PopupMenuItem::element(move |_, _| div().flex_1().text_color(red).child(name)).icon(roomy(icon.into()).text_color(red)).accessibility_label(name)
}

/// A row without an icon, as high as those with one.
fn plain(name: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| h_flex().h(theme::NAV_ROW).child(name)).accessibility_label(name)
}

/// The letters of the menu, for the element that it opens from. They work while the menu is open.
pub fn letters<T: EventEmitter<Asked>, E: InteractiveElement>(element: E, from: &Entity<T>, session: &Session) -> E {
    let act = |what: What| {
        let (from, id, stays) = (from.clone(), session.id.clone(), stays(session).is_some());
        move |window: &mut Window, cx: &mut App| {
            if matches!(what, What::Archive | What::Mark) && stays {
                return;
            }
            // First, because closing gives the focus back to where it was.
            window.dispatch_action(Box::new(Cancel), cx);
            let (from, id) = (from.clone(), id.clone());
            window.defer(cx, move |_, cx| ask(&from, &id, what, cx));
        }
    };
    let (pin, rename, mark, archive) = (act(What::Pin), act(What::Rename), act(What::Mark), act(What::Archive));
    element
        .on_action(move |_: &Pin, window, cx| pin(window, cx))
        .on_action(move |_: &Rename, window, cx| rename(window, cx))
        .on_action(move |_: &Mark, window, cx| mark(window, cx))
        .on_action(move |_: &Archive, window, cx| archive(window, cx))
}
