//! The menu of one session, the same below its title and on its row and its card.

use super::popup::{At, Item, Row, Take};
use super::{Shared, folder};
use agentmind_desktop::app::{hide, shown_path};
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::kept::stays;
use agentmind_desktop::task::{can_fork, forks};
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ElementExt as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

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
    /// Goes on with it as another account of the same agent. `Asked::at` has the id, or nothing for the usual one.
    OtherAccount,
    /// Archives it, or brings it back.
    Archive,
    /// Brings the work of its worktree into the main checkout.
    BringBack,
    /// Removes its worktree.
    Remove,
    /// Brings its removed worktree back.
    Restore,
    /// Shows what AgentMind did for it.
    Happened,
    /// Sends the last message again that got no answer. On its card only.
    SendAgain,
    /// Takes it out of AgentMind.
    Delete,
}

/// What the person chose for a session. The shell does it.
#[derive(Clone)]
pub struct Asked {
    pub id: String,
    pub what: What,
    /// The message up to and with which `What::Fork` copies it, by the agent's own id. None: all of it.
    /// Of `What::OtherAccount` the account.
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
        What::OtherAccount => ("Continue with another account", IconName::User),
        What::Archive if kept.archived.contains_key(id) => ("Unarchive", IconName::ArchiveRestore),
        What::Archive => ("Archive", IconName::Archive),
        What::BringBack => ("Bring work back", IconName::FolderDown),
        What::Remove => ("Remove worktree", IconName::Trash),
        What::Restore => ("Restore worktree", IconName::FolderDown),
        What::Happened => ("What happened here", IconName::Activity),
        What::SendAgain => ("Send again", IconName::RefreshCw),
        What::Delete => ("Delete", IconName::Trash),
    };
    (name, Icon::new(icon))
}

fn ask<T: EventEmitter<Asked>>(from: &Entity<T>, id: &str, what: What, cx: &mut App) {
    from.update(cx, |_, cx| cx.emit(Asked { id: id.into(), what, at: None }));
}

/// Whether a folder is still there. That is read in the background, so until then it is taken to be, and `from` is told when
/// it is not so.
fn is_there<T: 'static>(from: &Entity<T>, path: &Path, shared: &Shared, cx: &mut App) -> bool {
    let gone = shared.gone.clone();
    let from = from.downgrade();
    let path = path.to_path_buf();
    let known = !gone.borrow().contains(&path);
    cx.spawn(async move |cx| {
        let asked = path.clone();
        let there = cx.background_spawn(async move { folder::is_there(&asked) }).await;
        let changed = if there { gone.borrow_mut().remove(&path) } else { gone.borrow_mut().insert(path) };
        if changed {
            let _ = from.update(cx, |_, cx| cx.notify());
        }
    })
    .detach();
    known
}

pub fn rows<T: EventEmitter<Asked>>(from: &Entity<T>, session: &Session, shared: &Shared, cx: &mut App) -> Vec<Row> {
    let there = session.folder.as_ref().is_none_or(|path| is_there(from, path, shared, cx));
    let (archived, next) = (shared.kept().archived.contains_key(&session.id), shared.next_agent(session));
    let item = |what: What, letter: Option<&'static str>, why: Option<&'static str>| {
        let from = from.clone();
        let id = session.id.clone();
        let (name, icon) = face(what, &session.id, shared);
        Row::Item(Item {
            letter,
            note: why.map(Into::into),
            off: why.is_some(),
            loses: matches!(what, What::Remove | What::Delete),
            ..Item::new(name, icon, move |_, cx| ask(&from, &id, what, cx))
        })
    };
    let texts = [
        ("Title", Some(hide(&session.title))),
        ("Folder", session.folder.as_ref().map(|f| shown_path(&f.to_string_lossy()))),
        ("Session ID", Some(hide(&session.id))),
    ];
    let copy = texts.into_iter().filter_map(|(name, text)| {
        let text = text?;
        let take: Take = Rc::new(move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
        Some(Row::Item(Item { name: name.into(), take: Some(take), ..Item::default() }))
    });
    let beside = |name: &'static str, icon: IconName, beside: Vec<Row>| {
        Row::Item(Item { name: name.into(), icon: Some(Box::new(icon.into())), beside, ..Item::default() })
    };

    let mut rows = vec![
        item(What::Pin, Some("P"), None),
        item(What::Rename, Some("R"), None),
        beside("Copy", IconName::Copy, copy.collect()),
    ];
    rows.extend([Row::Rule, item(What::Mark, Some("U"), stays(session))]);
    match session.folder.as_ref().filter(|_| there) {
        // They stay in the menu, so nobody looks for them on the other computer.
        None => {
            let why = if session.computer.is_some() { "On another device" } else { "No folder" };
            if can_fork(session) {
                rows.extend([Row::Rule, item(What::Fork, None, Some(why))]);
            }
            rows.extend([
                Row::Rule,
                Row::Item(Item {
                    name: "Open in".into(),
                    icon: Some(Box::new(IconName::ArrowUpRight.into())),
                    note: Some(why.into()),
                    off: true,
                    ..Item::default()
                }),
            ]);
        }
        Some(path) => {
            let fork = forks(session).then(|| item(What::Fork, None, None));
            let works = session.state == State::Working || session.needs_you.is_some();
            let accounts = shared.other_accounts(session).into_iter().map(|login| {
                let (from, id) = (from.clone(), session.id.clone());
                let asked = Asked { id, what: What::OtherAccount, at: login.id.clone() };
                let take = move |_: &mut Window, cx: &mut App| from.update(cx, |_, cx| cx.emit(asked.clone()));
                Row::Item(Item {
                    note: works.then(|| "While it works".into()),
                    off: works,
                    ..Item::new(words::go_on_as(&login), IconName::User, take)
                })
            });
            let next = next.map(|_| item(What::HandOver, None, None));
            let on: Vec<Row> = fork.into_iter().chain(accounts).chain(next).collect();
            if !on.is_empty() {
                rows.push(Row::Rule);
                rows.extend(on);
            }
            rows.extend([Row::Rule, beside("Open in", IconName::ArrowUpRight, places(path))]);
        }
    }
    if let Some(tree) = session.worktree.as_ref().filter(|tree| there && tree.main.is_some()) {
        let open = !matches!(session.state, State::Finished | State::Unknown);
        rows.push(item(What::BringBack, None, None));
        rows.extend(tree.ours.then(|| item(What::Remove, None, open.then_some("It is open"))));
    }
    rows.extend([Row::Rule, item(What::Archive, Some("A"), stays(session).filter(|_| !archived))]);
    // A teammate's session is theirs to delete, and what happened there only their device knows.
    if session.computer.is_none() {
        rows.push(item(What::Happened, None, None));
        let works = |session: &Session| {
            session.state == State::Working || session.needs_you.is_some() || session.agents_working > 0
        };
        let works = works(session) || session.earlier_one().is_some_and(|earlier| works(&earlier));
        rows.extend([Row::Rule, item(What::Delete, None, works.then_some("Stop it first"))]);
    }
    rows
}

/// Where a folder can be opened.
pub fn places(path: &Path) -> Vec<Row> {
    let (files, code) = (path.to_path_buf(), path.to_path_buf());
    let files =
        Item::new(folder::FILES, IconName::FolderOpen, move |window, cx| folder::show(files.clone(), window, cx));
    let code = folder::has_code().then(|| {
        Item::new("VS Code", IconName::Code, move |window, cx| folder::open_in_code(code.clone(), window, cx))
    });
    std::iter::once(files).chain(code).map(Row::Item).collect()
}

/// The menu in a list of sessions: on a right click, and by the keyboard on the chosen one.
pub struct Menus {
    pub at: Entity<At>,
    /// The chosen one, and where the menu begins on it. None while it is out of sight.
    chosen: Rc<RefCell<Option<Chosen>>>,
}

type Chosen = (Session, Point<Pixels>);

impl Menus {
    pub fn new(cx: &mut App) -> Self {
        Self { at: cx.new(|_| At::default()), chosen: Rc::default() }
    }

    /// Before the list is drawn.
    pub fn forget(&self) {
        self.chosen.take();
    }

    /// Gives a row or a card its menu.
    pub fn of<T: EventEmitter<Asked>>(
        &self,
        row: Stateful<Div>,
        from: &Entity<T>,
        session: &Session,
        chosen: bool,
        shared: &Shared,
    ) -> Stateful<Div> {
        let row = row.when(chosen, |row| {
            let (chosen, session) = (self.chosen.clone(), session.clone());
            row.on_prepaint(move |bounds, _, _| drop(chosen.replace(Some((session, bounds.bottom_left())))))
        });
        let at = self.at.clone();
        let from = from.clone();
        let session = session.clone();
        let shared = shared.clone();
        row.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            // The list behind would take the keyboard back.
            window.prevent_default();
            cx.stop_propagation();
            show(&at, event.position, &from, session.clone(), shared.clone(), window, cx);
        })
    }

    pub fn show<T: EventEmitter<Asked>>(&self, from: &Entity<T>, shared: &Shared, window: &mut Window, cx: &mut App) {
        let chosen = self.chosen.borrow().clone();
        if let Some((session, at)) = chosen {
            show(&self.at, at, from, session, shared.clone(), window, cx);
        }
    }
}

fn show<T: EventEmitter<Asked>>(
    at: &Entity<At>,
    place: Point<Pixels>,
    from: &Entity<T>,
    session: Session,
    shared: Shared,
    window: &mut Window,
    cx: &mut App,
) {
    At::show(at, place, "Session", from, move |from, cx| rows(from, &session, &shared, cx), window, cx);
}
