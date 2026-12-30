use super::popup::{At, Item, Row, Take};
use super::{Shared, folder};
use agentmind_desktop::app::{Other, hide};
use agentmind_desktop::graph::{Agent, Session, State};
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::kept::{project_pin, stays};
use agentmind_desktop::task::{NO_PROJECT, forks};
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
    Pin,
    Rename,
    /// Shows it in another project on this computer. `Asked::at` has that project.
    Move,
    Mark,
    Fork,
    /// Goes on with it in AgentMind once the program that has it open lets go of it, and the way back.
    Come,
    LetGo,
    /// Goes on with its work in a new task of another agent.
    HandOver,
    /// Goes on with it as another account of the same agent. `Asked::at` has the id, or nothing for the usual one.
    OtherAccount,
    /// Chooses that account for the next message, and sends nothing. `Asked::at` is the same.
    SwitchAccount,
    Archive,
    /// Brings the work of its worktree into the main checkout.
    BringBack,
    Remove,
    Restore,
    Happened,
    /// Gives the session the role of the control room after a question, or takes it back.
    Lead,
    /// Takes back that its agent may start others without a question.
    AskStarts,
    /// Sends the last message again that got no answer. On its card only.
    SendAgain,
    Delete,
    /// On a project only, as all that follow.
    NewTask,
    ExpandAll,
    CollapseAll,
    ArchiveAll,
    DeleteAll,
}

#[derive(Clone)]
pub struct Asked {
    pub id: String,
    pub what: What,
    /// The message up to and with which `What::Fork` copies it, by the agent's own id. None: all of it.
    /// Of `What::OtherAccount` and `What::SwitchAccount` the account.
    pub at: Option<String>,
}

pub fn face(what: What, id: &str, shared: &Shared) -> (&'static str, Icon) {
    let kept = shared.kept();
    let (name, icon) = match what {
        What::Pin if kept.pinned.iter().any(|pinned| pinned == id) => ("Unpin", IconName::PinOff),
        What::Pin => ("Pin", IconName::Pin),
        What::Rename => ("Rename", IconName::Pencil),
        What::Move => ("Move to project", IconName::FolderInput),
        What::Mark if kept.unread.contains(id) => ("Mark as read", IconName::Eye),
        What::Mark => ("Mark as unread", IconName::Eye),
        // The kit's one points up.
        What::Fork => return ("Fork", Icon::new(IconName::Split).rotate(percentage(0.25))),
        What::Come => ("Continue here", IconName::LogIn),
        What::LetGo => ("Let go", IconName::Unplug),
        What::HandOver => ("Continue in another agent", IconName::Forward),
        What::OtherAccount => ("Continue with another account", IconName::User),
        What::SwitchAccount => ("Switch account", IconName::User),
        What::Archive if kept.archived.contains_key(id) => ("Unarchive", IconName::ArchiveRestore),
        What::Archive => ("Archive", IconName::Archive),
        What::BringBack => ("Bring work back", IconName::FolderDown),
        What::Remove => ("Remove worktree", IconName::Trash),
        What::Restore => ("Restore worktree", IconName::FolderDown),
        What::Happened => ("What happened here", IconName::Activity),
        What::Lead => (words::LEADS, IconName::Network),
        What::AskStarts => ("Ask before it starts sessions", IconName::ListChecks),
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

/// Read in the background: until then the folder is taken to be there, and `from` is told when it is not so.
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
        ("Session ID", Some(hide(&session.id))),
        ("Session title", Some(hide(&session.title))),
        ("Project ID", Some(session.own_project()).filter(|project| *project != NO_PROJECT).map(hide)),
    ];
    let copy = texts.into_iter().filter_map(|(name, text)| {
        let text = text?;
        let take: Take = Rc::new(move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
        Some(Row::Item(Item { name: name.into(), take: Some(take), ..Item::default() }))
    });
    let beside = |name: &'static str, icon: IconName, beside: Vec<Row>| {
        Row::Item(Item { name: name.into(), icon: Some(Box::new(icon.into())), beside, ..Item::default() })
    };
    let (name, icon) = face(What::Move, &session.id, shared);
    let moving = Item {
        name: name.into(),
        icon: Some(Box::new(icon)),
        beside: move_to(from, session, shared),
        ..Item::default()
    };

    let mut rows = vec![
        item(What::Rename, Some("R"), None),
        item(What::Pin, Some("P"), None),
        Row::Item(Item { find: Some("Find a project"), ..moving }),
        beside("Copy", IconName::Copy, copy.collect()),
    ];
    rows.extend([Row::Rule, item(What::Mark, Some("U"), stays(session))]);
    let can = keeper::can(session, Turn::Open);
    let own = [
        (can.come.yes() || session.comes()).then(|| item(What::Come, None, session.comes().then_some("Waits"))),
        can.let_go.yes().then(|| item(What::LetGo, None, None)),
    ];
    if own.iter().any(Option::is_some) {
        rows.push(Row::Rule);
        rows.extend(own.into_iter().flatten());
    }
    match session.folder.as_ref().filter(|_| there) {
        // They stay in the menu, so nobody looks for them on the other computer.
        None => {
            let why = if session.computer.is_some() { "On another device" } else { "No folder" };
            if session.copies {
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
            let accounts: Vec<Row> = shared
                .other_accounts(session)
                .into_iter()
                .map(|Other { login, full }| {
                    let (from, id) = (from.clone(), session.id.clone());
                    let asked = Asked { id, what: What::SwitchAccount, at: login.id.clone() };
                    let take = move |_: &mut Window, cx: &mut App| from.update(cx, |_, cx| cx.emit(asked.clone()));
                    let note = full.map(|until| words::full_until(&until).into());
                    Row::Item(Item { note, ..Item::new(login.full(), IconName::User, take) })
                })
                .collect();
            let accounts = (!accounts.is_empty()).then(|| {
                let (name, icon) = face(What::SwitchAccount, &session.id, shared);
                Row::Item(Item { name: name.into(), icon: Some(Box::new(icon)), beside: accounts, ..Item::default() })
            });
            let one = session.agent.is_some_and(|agent| words::one_account(agent).is_some());
            let accounts = accounts.or_else(|| {
                let (name, icon) = ("Switch account".into(), Some(Box::new(IconName::User.into())));
                let note = Some(words::ONE_ACCOUNT.into());
                one.then(|| Row::Item(Item { name, icon, note, off: true, ..Item::default() }))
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
        // Cline runs none of our commands and takes no messages.
        if session.agent.is_some_and(|agent| agent != Agent::Cline) {
            let row = item(What::Lead, None, None);
            rows.push(match row {
                Row::Item(item) if session.lead.is_some() => {
                    Row::Item(Item { name: words::LEADS_NO_MORE.into(), ..item })
                }
                row => row,
            });
        }
        rows.extend(session.starts.then(|| item(What::AskStarts, None, None)));
        rows.push(item(What::Happened, None, None));
        rows.extend([Row::Rule, item(What::Delete, None, busy(session).then_some("Stop it first"))]);
    }
    rows
}

/// The projects that the sidebar shows, by their names there, and "No project" last. A moved one can go back first.
fn move_to<T: EventEmitter<Asked>>(from: &Entity<T>, session: &Session, shared: &Shared) -> Vec<Row> {
    let pick = |project: &str, name: String| {
        let asked = Asked { id: session.id.clone(), what: What::Move, at: Some(project.into()) };
        let from = from.clone();
        let take: Take = Rc::new(move |_, cx| from.update(cx, |_, cx| cx.emit(asked.clone())));
        Row::Item(Item { name: name.into(), now: project == session.project, take: Some(take), ..Item::default() })
    };
    let mut projects: Vec<String> = shared.sessions.borrow().iter().map(|s| s.own_project().to_string()).collect();
    projects.retain(|project| project != NO_PROJECT);
    projects.sort_by(|a, b| (words::project(a), a).cmp(&(words::project(b), b)));
    projects.dedup();
    let back = session.moved_from.as_deref().map(|own| pick(own, format!("Back to {}", words::project(own))));
    let all = projects.iter().map(|project| pick(project, words::project(project).into()));
    let end = [
        pick(NO_PROJECT, words::project(NO_PROJECT).into()),
        Row::Rule,
        Row::Line("Its folder stays where it is.".into()),
    ];
    back.into_iter().chain(all).chain(end).collect()
}

/// What `What::ArchiveAll` or `What::DeleteAll` takes: of the sessions in the lists, those for which `rows` offers it.
pub fn all_of(what: What, project: &str, shared: &Shared) -> Vec<Arc<Session>> {
    let (kept, sessions) = (shared.kept(), shared.sessions.borrow());
    let of = sessions.iter().filter(|s| s.project == project && !kept.archived.contains_key(&s.id));
    let takes = |s: &&Arc<Session>| match what {
        What::ArchiveAll => stays(s).is_none(),
        _ => s.computer.is_none() && !busy(s),
    };
    of.filter(takes).cloned().collect()
}

fn busy(session: &Session) -> bool {
    let works = |session: &Session| session.works() || session.agents_working > 0;
    works(session) || session.earlier_one().is_some_and(|earlier| works(&earlier))
}

/// `key` is as `project_pin` names it.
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

pub fn places(path: &Path) -> Vec<Row> {
    let (files, code) = (path.to_path_buf(), path.to_path_buf());
    let files =
        Item::new(folder::FILES, IconName::FolderOpen, move |window, cx| folder::show(files.clone(), window, cx));
    let code = folder::has_code().then(|| {
        Item::new("VS Code", IconName::Code, move |window, cx| folder::open_in_code(code.clone(), window, cx))
    });
    std::iter::once(files).chain(code).map(Row::Item).collect()
}

pub struct Menus {
    pub at: Entity<At>,
    /// The chosen one, and where the menu begins on it. None while it is out of sight.
    chosen: Rc<RefCell<Option<Chosen>>>,
}

type Chosen = (Of, Point<Pixels>);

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
