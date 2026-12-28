//! The menu of one session, the same below its title and on its row and its card, and that of a project in the sidebar.

use super::popup::{At, Item, Row, Take};
use super::{Shared, folder};
use agentmind_desktop::app::{hide, shown_path};
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::kept::{project_pin, stays};
use agentmind_desktop::task::{can_fork, forks};
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ElementExt as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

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
    /// Begins a new task in it. On a project only, as all that follow.
    NewTask,
    /// Shows the sessions of every project in the sidebar, or hides them.
    ExpandAll,
    CollapseAll,
    ArchiveAll,
    DeleteAll,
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
        What::NewTask => ("New task here", IconName::Plus),
        What::ExpandAll => ("Expand all", IconName::ChevronsUpDown),
        What::CollapseAll => ("Collapse all", IconName::ChevronsDownUp),
        What::ArchiveAll => ("Archive all", IconName::Archive),
        What::DeleteAll => ("Delete all sessions", IconName::Trash),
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
            let works = session.works();
            let accounts: Vec<Row> = shared
                .other_accounts(session)
                .into_iter()
                .map(|login| {
                    let (from, id) = (from.clone(), session.id.clone());
                    let asked = Asked { id, what: What::OtherAccount, at: login.id.clone() };
                    let take = move |_: &mut Window, cx: &mut App| from.update(cx, |_, cx| cx.emit(asked.clone()));
                    Row::Item(Item::new(login.full(), IconName::User, take))
                })
                .collect();
            let accounts = (!accounts.is_empty()).then(|| {
                let (name, icon) = ("Switch account", Some(Box::new(IconName::User.into())));
                Row::Item(if works {
                    Item { name: name.into(), icon, note: Some("While it works".into()), off: true, ..Item::default() }
                } else {
                    Item { name: name.into(), icon, beside: accounts, ..Item::default() }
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
        let open = !session.is_closed() && session.state != State::Unknown;
        rows.push(item(What::BringBack, None, None));
        rows.extend(tree.ours.then(|| item(What::Remove, None, open.then_some("It is open"))));
    }
    rows.extend([Row::Rule, item(What::Archive, Some("A"), stays(session).filter(|_| !archived))]);
    // A teammate's session is theirs to delete, and what happened there only their device knows.
    if session.computer.is_none() {
        rows.push(item(What::Happened, None, None));
        rows.extend([Row::Rule, item(What::Delete, None, busy(session).then_some("Stop it first"))]);
    }
    rows
}

/// The sessions of a project that `What::ArchiveAll` or `What::DeleteAll` takes: of those in the lists, what `rows` offers for each.
pub fn all_of(what: What, project: &str, shared: &Shared) -> Vec<Arc<Session>> {
    let (kept, sessions) = (shared.kept(), shared.sessions.borrow());
    let of = sessions.iter().filter(|s| s.project == project && !kept.archived.contains_key(&s.id));
    let takes = |s: &&Arc<Session>| match what {
        What::ArchiveAll => stays(s).is_none(),
        _ => s.computer.is_none() && !busy(s),
    };
    of.filter(takes).cloned().collect()
}

/// It or its agents work, so it cannot be deleted.
fn busy(session: &Session) -> bool {
    let works = |session: &Session| session.works() || session.agents_working > 0;
    works(session) || session.earlier_one().is_some_and(|earlier| works(&earlier))
}

/// The menu of a project in the sidebar. `key` is as `project_pin` names it.
fn of_project<T: EventEmitter<Asked>>(from: &Entity<T>, key: &str, shared: &Shared) -> Vec<Row> {
    let project = key.strip_prefix(&project_pin("")).unwrap_or(key);
    let item = |what: What| {
        let (from, id) = (from.clone(), key.to_string());
        let (name, icon) = face(what, key, shared);
        let count = matches!(what, What::ArchiveAll | What::DeleteAll).then(|| all_of(what, project, shared).len());
        Row::Item(Item {
            letter: (what == What::Pin).then_some("P"),
            note: count.map(|n| words::number(n).into()),
            off: count == Some(0),
            loses: what == What::DeleteAll,
            ..Item::new(name, icon, move |_, cx| ask(&from, &id, what, cx))
        })
    };
    let [new, pin, expand, collapse, archive, delete] =
        [What::NewTask, What::Pin, What::ExpandAll, What::CollapseAll, What::ArchiveAll, What::DeleteAll].map(item);
    vec![new, pin, Row::Rule, expand, collapse, Row::Rule, archive, Row::Rule, delete]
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

type Chosen = (Of, Point<Pixels>);

/// Whose menu it is.
#[derive(Clone)]
pub enum Of {
    Session(Arc<Session>),
    /// As `project_pin` names it.
    Project(String),
}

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
        whose: Of,
        chosen: bool,
        shared: &Shared,
    ) -> Stateful<Div> {
        let row = row.when(chosen, |row| {
            let (chosen, whose) = (self.chosen.clone(), whose.clone());
            row.on_prepaint(move |bounds, _, _| drop(chosen.replace(Some((whose, bounds.bottom_left())))))
        });
        let at = self.at.clone();
        let from = from.clone();
        let shared = shared.clone();
        row.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            // The list behind would take the keyboard back.
            window.prevent_default();
            cx.stop_propagation();
            show(&at, event.position, &from, whose.clone(), shared.clone(), window, cx);
        })
    }

    pub fn show<T: EventEmitter<Asked>>(&self, from: &Entity<T>, shared: &Shared, window: &mut Window, cx: &mut App) {
        let chosen = self.chosen.borrow().clone();
        if let Some((whose, at)) = chosen {
            show(&self.at, at, from, whose, shared.clone(), window, cx);
        }
    }
}

fn show<T: EventEmitter<Asked>>(
    at: &Entity<At>,
    place: Point<Pixels>,
    from: &Entity<T>,
    whose: Of,
    shared: Shared,
    window: &mut Window,
    cx: &mut App,
) {
    let name = if matches!(whose, Of::Session(_)) { "Session" } else { "Project" };
    let rows = move |from: &Entity<T>, cx: &mut App| match &whose {
        Of::Session(session) => rows(from, session, &shared, cx),
        Of::Project(key) => of_project(from, key, &shared),
    };
    At::show(at, place, name, from, rows, window, cx);
}
