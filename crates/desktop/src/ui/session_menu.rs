use super::popup::{At, Item, Row, Take};
use super::{Shared, folder, icons};
use agentmind_desktop::app::{Other, hide};
use agentmind_desktop::graph::{Agent, Change, Session, State, only_here};
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::kept::{project_pin, stays};
use agentmind_desktop::task::NO_PROJECT;
use agentmind_desktop::words;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ElementExt as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Pin,
    Rename,
    /// Shows it in another project on this computer. `Asked::at` has that project.
    Move,
    /// Saves its conversation as a file.
    Export,
    Mark,
    Fork,
    /// Goes on with it in AgentMind once the program that has it open lets go of it, and the way back.
    Come,
    LetGo,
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
    /// Below a control room: the finished sessions that it began.
    ArchiveDone,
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
        What::Export => ("Export", IconName::Download),
        What::Mark if kept.unread.contains(id) => ("Mark as read", IconName::Eye),
        What::Mark => ("Mark as unread", IconName::Eye),
        // The kit's one points up.
        What::Fork => return ("Fork", Icon::new(IconName::Split).rotate(percentage(0.25))),
        What::Come => ("Continue here", IconName::LogIn),
        What::LetGo => ("Let go", IconName::Unplug),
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
        What::ArchiveDone => ("Archive the done ones", IconName::Archive),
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
    let folder = session.folder.as_ref().filter(|path| session.computer.is_none() && is_there(from, path, shared, cx));
    let archived = shared.kept().archived.contains_key(&session.id);
    let item = |what: What, letter: Option<&'static str>, why: Option<&'static str>| {
        let from = from.clone();
        let id = session.id.clone();
        let (name, icon) = face(what, &session.id, shared);
        let change = match what {
            What::Rename => Some(Change::Rename),
            What::Archive => Some(Change::Archive),
            _ => None,
        };
        let tip = session.agent.zip(change).and_then(|(agent, change)| only_here(agent, change));
        Row::Item(Item {
            tip: tip.map(|why| Box::new(format!("Only in AgentMind: {why}").into())),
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
        item(What::Export, None, None),
        item(What::Mark, Some("U"), stays(session)),
    ];
    let can = keeper::can(session, Turn::Open);
    let own = [
        (can.come.yes() || session.comes()).then(|| item(What::Come, None, session.comes().then_some("Waits"))),
        can.let_go.yes().then(|| item(What::LetGo, None, None)),
    ];
    if own.iter().any(Option::is_some) {
        rows.push(Row::Rule);
        rows.extend(own.into_iter().flatten());
    }
    // What goes on begins on the device of the session, so only one of this device needs its folder here.
    let no_folder = (session.computer.is_none() && folder.is_none()).then_some("No folder");
    rows.push(Row::Rule);
    rows.extend(session.copies.then(|| item(What::Fork, None, no_folder)));
    rows.push(match folder {
        Some(path) => beside("Open in", IconName::ArrowUpRight, places(path)),
        None => Row::Item(Item {
            name: "Open in".into(),
            icon: Some(Box::new(IconName::ArrowUpRight.into())),
            note: Some(no_folder.unwrap_or("On another device").into()),
            off: true,
            ..Item::default()
        }),
    });
    if let Some(tree) = session.worktree.as_ref().filter(|tree| folder.is_some() && tree.main.is_some()) {
        let open = !session.is_closed() && session.state != State::Unknown;
        rows.push(item(What::BringBack, None, None));
        rows.extend(tree.ours.then(|| item(What::Remove, None, open.then_some("It is open"))));
    }
    // Cline runs none of our commands and takes no messages.
    if session.agent.is_some_and(|agent| agent != Agent::Cline) {
        let why = match shared.in_vscode(session, cx) {
            _ if session.lead.is_some() => None,
            Ok(true) => Some("VS Code does not say which session calls"),
            Err(why) => Some(why),
            Ok(false) => None,
        };
        rows.push(match item(What::Lead, None, why) {
            Row::Item(item) if session.lead.is_some() => Row::Item(Item { name: words::LEADS_NO_MORE.into(), ..item }),
            row => row,
        });
    }
    rows.extend(session.starts.then(|| item(What::AskStarts, None, None)));
    rows.extend([
        item(What::Archive, Some("A"), stays(session).filter(|_| !archived)),
        Row::Rule,
        item(What::Delete, None, busy(session).then_some("Stop it first")),
    ]);
    rows
}

/// Every other account that can go on with it.
pub fn accounts<T: EventEmitter<Asked>>(from: &Entity<T>, session: &Session, shared: &Shared) -> Vec<Row> {
    let account = |Other { login, full }: Other| {
        let (from, id) = (from.clone(), session.id.clone());
        let asked = Asked { id, what: What::SwitchAccount, at: login.id.clone() };
        let take = move |_: &mut Window, cx: &mut App| from.update(cx, |_, cx| cx.emit(asked.clone()));
        let note = full.map(|until| words::full_until(&until).into());
        Row::Item(Item { note, ..Item::new(login.full(), IconName::User, take) })
    };
    shared.other_accounts(session).into_iter().map(account).collect()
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

/// What `What::ArchiveDone` takes.
pub fn done_of(lead: &str, shared: &Shared) -> Vec<Arc<Session>> {
    let (kept, sessions) = (shared.kept(), shared.sessions.borrow());
    agentmind_desktop::sidebar::done_below(&sessions, lead, |id| kept.archived.contains_key(id))
}

/// What `What::ArchiveAll` or `What::DeleteAll` takes: of the sessions in the lists, those for which `rows` offers it.
pub fn all_of(what: What, project: &str, shared: &Shared) -> Vec<Arc<Session>> {
    let (kept, sessions) = (shared.kept(), shared.sessions.borrow());
    let of = sessions.iter().filter(|s| s.project == project && !kept.archived.contains_key(&s.id));
    let takes = |s: &&Arc<Session>| match what {
        What::ArchiveAll => stays(s).is_none(),
        _ => !busy(s),
    };
    of.filter(takes).cloned().collect()
}

fn busy(session: &Session) -> bool {
    let works = |session: &Session| session.works() || session.agents_working > 0;
    works(session) || session.earlier_one().is_some_and(|earlier| works(&earlier))
}

/// `key` is as `project_pin` names it.
fn of_project<T: EventEmitter<Asked>>(from: &Entity<T>, key: &str, shared: &Shared, cx: &mut App) -> Vec<Row> {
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
    let folder = folder_of(project, &shared.sessions.borrow(), &shared.gone.borrow());
    let folder = folder.filter(|folder| is_there(from, folder, shared, cx));
    let there = folder.is_some();
    let show = move |window: &mut Window, cx: &mut App| {
        folder.iter().for_each(|folder| folder::show(folder.clone(), window, cx));
    };
    let reveal = Row::Item(Item {
        note: (!there).then(|| if project == NO_PROJECT { "No folder" } else { "Not on this device" }.into()),
        off: !there,
        ..Item::new(format!("Reveal in {}", folder::FILES), IconName::FolderOpen, show)
    });
    vec![new, pin, reveal, Row::Rule, expand, collapse, Row::Rule, archive, Row::Rule, delete]
}

/// The main folder of a project on this device: of a worktree its checkout, and of folders inside each other the outer
/// one. Each task without a project has a folder of its own.
fn folder_of(project: &str, sessions: &[Arc<Session>], gone: &HashSet<PathBuf>) -> Option<PathBuf> {
    let here = sessions.iter().filter(|s| project != NO_PROJECT && s.own_project() == project && s.computer.is_none());
    let main = |s: &Arc<Session>| s.worktree.as_ref().map_or_else(|| s.folder.clone(), |tree| tree.main.clone());
    here.filter_map(main).min_by_key(|folder| (gone.contains(folder), folder.components().count()))
}

pub fn places(path: &Path) -> Vec<Row> {
    let (files, code) = (path.to_path_buf(), path.to_path_buf());
    let files =
        Item::new(folder::FILES, IconName::FolderOpen, move |window, cx| folder::show(files.clone(), window, cx));
    let code = folder::has_code().then(|| {
        Item::new("VS Code", icons::vscode(), move |window, cx| folder::open_in_code(code.clone(), window, cx))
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
        Of::Project(key) => of_project(from, key, &shared, cx),
    };
    At::show(at, place, name, from, rows, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Copilot, Copilots};
    use agentmind_desktop::graph::Worktree;
    use core::prelude::v1::test;

    struct Owner;
    impl EventEmitter<Asked> for Owner {}

    #[gpui_kit::test]
    fn the_menu_is_the_same_for_a_session_of_every_device(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-menu-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        let from = cx.new(|_| Owner);
        let here = Session {
            id: "session:a".into(),
            project: "shop".into(),
            agent: Some(Agent::Cursor),
            folder: Some(data.clone()),
            copies: true,
            state: State::Closed,
            ..Session::default()
        };
        let there = Session { computer: Some("Studio".into()), folder: None, ..here.clone() };
        let names = |session: &Session, cx: &mut TestAppContext| {
            let line = |row: Row| match row {
                Row::Item(item) if item.off => format!("({})", item.name),
                Row::Item(item) => item.name.to_string(),
                _ => "-".into(),
            };
            cx.update(|cx| rows(&from, session, &shared, cx)).into_iter().map(line).collect::<Vec<_>>().join(", ")
        };
        let (lead, open) = (words::LEADS, "Open in");
        let menu = |open: &str| {
            format!(
                "Rename, Pin, Move to project, Copy, Export, Mark as unread, -, Fork, {open}, {lead}, Archive, -, Delete"
            )
        };
        assert_eq!(names(&here, cx), menu(open));
        assert_eq!(names(&there, cx), menu("(Open in)"));
        let editor = Session { agent: Some(Agent::Copilot), in_vscode: true, ..here };
        assert!(names(&editor, cx).contains(&format!("({lead})")));
        let remote = Session { agent: Some(Agent::Copilot), ..there };
        for editor in [false, true] {
            cx.update(|cx| cx.default_global::<Copilots>().0.insert(remote.id.clone(), Copilot::InEditor(editor)));
            assert_eq!(names(&remote, cx).contains(&format!("({lead})")), editor);
        }
        cx.run_until_parked();
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_project_is_shown_by_its_main_folder_on_this_device() {
        let of = |folder: &str, main: Option<&str>, computer: Option<&str>| {
            let tree =
                main.map(|main| Worktree { root: folder.into(), main: Some(main.into()), branch: None, ours: true });
            Arc::new(Session {
                project: "shop".into(),
                folder: Some(folder.into()),
                worktree: tree,
                computer: computer.map(Into::into),
                ..Session::default()
            })
        };
        let tree = of("/data/trees/1/shop", Some("/work/shop"), None);
        let there = of("/shop", None, Some("Studio"));
        let main = Some(PathBuf::from("/work/shop"));
        let folder_of =
            |sessions: &[_], gone: &[&str]| folder_of("shop", sessions, &gone.iter().map(PathBuf::from).collect());
        assert_eq!(folder_of(&[tree.clone(), there.clone()], &[]), main);
        let inside = of("/work/shop/web", None, None);
        assert_eq!(folder_of(&[inside.clone(), tree.clone()], &[]), main);
        assert_eq!(folder_of(&[inside.clone(), tree], &["/work/shop"]), inside.folder, "the main one is gone");
        assert_eq!(folder_of(&[there], &[]), None);
    }
}
