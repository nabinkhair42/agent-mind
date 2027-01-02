use super::command::Says;
use super::files::ShowFile;
use super::settings::Page;
use super::sidebar::Go;
use super::{OpenSession, Shared, command, icons, now, panel, parts};
use crate::theme;
use agentmind_desktop::files::Root;
use agentmind_desktop::graph::{Found, Hit, Session};
use agentmind_desktop::layout::Look;
use agentmind_desktop::mention::{File, Files};
use agentmind_desktop::{mention, words};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, VirtualListScrollHandle, WindowExt as _, h_flex, v_flex,
    v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Typing goes on without searching the graph for every letter.
const PAUSE: Duration = Duration::from_millis(120);

enum Row {
    Heading(&'static str),
    Session(Arc<Session>),
    Hit(Hit, Arc<Session>),
    /// How much more was found in that session, when that is known.
    More(Option<usize>, Arc<Session>),
    Command(&'static Command),
    File(File),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Does {
    NewTask,
    Board,
    NeedsYou,
    Settings(Page),
    Look(Look),
}

struct Command {
    name: &'static str,
    /// What else people may type for it.
    also: &'static str,
    does: Does,
}

static COMMANDS: [Command; 15] = [
    Command { name: "New task", also: "start", does: Does::NewTask },
    Command { name: "Board", also: "kanban cards overview", does: Does::Board },
    Command { name: "Needs you", also: "waiting questions approvals inbox", does: Does::NeedsYou },
    Command {
        name: "Settings: General",
        also: "preferences version updates awake sleep continue credit limit reset archive icon badge run",
        does: Does::Settings(Page::General),
    },
    Command {
        name: "Settings: Appearance",
        also: "preferences theme dark light accent color status bar",
        does: Does::Settings(Page::Appearance),
    },
    Command { name: "Settings: Keyboard shortcuts", also: "preferences keys", does: Does::Settings(Page::Shortcuts) },
    Command { name: "Settings: Usage", also: "preferences tokens limits", does: Does::Settings(Page::Usage) },
    // Looking for computers shows this one to the network, so that is left to the button on the page.
    Command {
        name: "Settings: Devices",
        also: "preferences connect look for computers",
        does: Does::Settings(Page::Computers),
    },
    Command {
        name: "Settings: Providers",
        also: "preferences agents accounts add-on",
        does: Does::Settings(Page::Agents),
    },
    Command { name: "Settings: Import", also: "preferences data folder", does: Does::Settings(Page::Import) },
    Command { name: "Settings: Archived sessions", also: "preferences", does: Does::Settings(Page::Archived) },
    Command {
        name: "Settings: Diagnostics",
        also: "preferences log events problems errors report",
        does: Does::Settings(Page::Diagnostics),
    },
    Command { name: "Light look", also: "theme", does: Does::Look(Look::Light) },
    Command { name: "Dark look", also: "theme", does: Does::Look(Look::Dark) },
    Command { name: "System look", also: "theme", does: Does::Look(Look::System) },
];

/// At most so many stand above the sessions.
const ON_TOP: usize = 3;

/// Those where each typed word begins a word of the name or of `also`, the best fit first: a typed word that begins a
/// word of the name counts more.
fn commands(query: &str) -> impl Iterator<Item = &'static Command> {
    let query = query.trim().to_lowercase();
    let begins = |words: &str, typed: &str| words.to_lowercase().split([' ', ':']).any(|word| word.starts_with(typed));
    let fit = |c: &Command| {
        let each = query
            .split_whitespace()
            .map(|typed| if begins(c.name, typed) { Some(2) } else { begins(c.also, typed).then_some(1) });
        each.sum::<Option<usize>>().filter(|_| query.len() > 1)
    };
    let mut fitting: Vec<_> = COMMANDS.iter().filter_map(|c| Some((fit(c)?, c))).collect();
    fitting.sort_by_key(|(fit, _)| std::cmp::Reverse(*fit));
    fitting.into_iter().map(|(_, c)| c)
}

/// First the best commands, then the sessions whose title matches, the other commands, and those sessions in which
/// only something was found.
fn arranged(query: &str, titled: &[Arc<Session>], sessions: &[Arc<Session>], found: Vec<Found>) -> Vec<Row> {
    let below = |s: &Arc<Session>, found: Found| {
        let more = (found.more != Some(0)).then(|| Row::More(found.more, s.clone()));
        found.hits.into_iter().map(|hit| Row::Hit(hit, s.clone())).chain(more).collect::<Vec<_>>()
    };
    let order: Vec<String> = found.iter().map(|f| f.session.clone()).collect();
    let mut found: HashMap<String, Found> = found.into_iter().map(|f| (f.session.clone(), f)).collect();
    let mut rows = Vec::new();
    let mut commands: Vec<Row> = commands(query).map(Row::Command).collect();
    let rest = commands.split_off(commands.len().min(ON_TOP));
    if !commands.is_empty() {
        rows.push(Row::Heading("Commands"));
        rows.extend(commands);
    }
    if !titled.is_empty() {
        rows.push(Row::Heading(if query.trim().is_empty() { "Latest sessions" } else { "Sessions" }));
    }
    for s in titled {
        rows.push(Row::Session(s.clone()));
        rows.extend(found.remove(&s.id).into_iter().flat_map(|found| below(s, found)));
    }
    let heading = match (titled.is_empty(), rest.is_empty()) {
        (true, _) => Some("Sessions"),
        (false, false) => Some("More sessions"),
        (false, true) => None,
    };
    if !rest.is_empty() {
        rows.push(Row::Heading("More commands"));
        rows.extend(rest);
    }
    let others = order.iter().filter_map(|id| Some((sessions.iter().find(|s| s.id == *id)?, found.remove(id)?)));
    for (ix, (s, found)) in others.enumerate() {
        rows.extend(heading.filter(|_| ix == 0).map(Row::Heading));
        rows.push(Row::Session(s.clone()));
        rows.extend(below(s, found));
    }
    rows
}

pub struct Results {
    shared: Shared,
    /// Only the files of this folder are searched then. The inner None until they were read.
    among: Option<(Root, Option<Result<Files, String>>)>,
    query: String,
    sessions: Vec<Arc<Session>>,
    titled: Vec<Arc<Session>>,
    rows: Vec<Row>,
    sizes: Rc<Vec<Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    selected: usize,
    searching: bool,
    task: Task<()>,
}

impl EventEmitter<OpenSession> for Results {}
impl EventEmitter<Go> for Results {}
impl EventEmitter<ShowFile> for Results {}

impl Results {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            among: None,
            query: String::new(),
            sessions: Vec::new(),
            titled: Vec::new(),
            rows: Vec::new(),
            sizes: Rc::default(),
            scroll: VirtualListScrollHandle::new(),
            selected: 0,
            searching: false,
            task: Task::ready(()),
        }
    }

    pub fn look_among(&mut self, files: Option<Root>, cx: &mut Context<Self>) {
        self.among = files.clone().map(|root| (root, None));
        let Some(root) = files else { return };
        let backend = self.shared.backend.clone();
        self.task = cx.spawn(async move |this, cx| {
            let asked = root.clone();
            let read = cx.background_spawn(async move { asked.list(&backend).map(Files::new) }).await;
            let _ = this.update(cx, |this, cx| {
                this.among = Some((root, Some(read)));
                this.name_files(cx);
            });
        });
    }

    fn name_files(&mut self, cx: &mut Context<Self>) {
        let read = self.among.as_ref().and_then(|(_, read)| read.as_ref());
        self.searching = read.is_none();
        let files = read.and_then(|read| read.as_ref().ok()).map(|files| files.find(&self.query)).unwrap_or_default();
        self.rows = files.into_iter().filter(|file| !file.folder()).cloned().map(Row::File).collect();
        (self.scroll, self.selected) = (VirtualListScrollHandle::new(), 0);
        self.arrange(cx);
    }

    /// Titles, projects, computers and agents are matched at once from memory; messages, commits and files follow.
    pub fn search(&mut self, query: String, sessions: &[Arc<Session>], cx: &mut Context<Self>) {
        if self.among.is_some() {
            self.query = query;
            return self.name_files(cx);
        }
        let all = query.trim().is_empty();
        self.titled = mention::sessions(&query, sessions);
        self.sessions = sessions.to_vec();
        self.rows = arranged(&query, &self.titled, sessions, Vec::new());
        (self.query, self.searching) = (query, !all);
        self.scroll = VirtualListScrollHandle::new();
        self.selected = 0;
        self.arrange(cx);
        if all {
            self.task = Task::ready(());
            return;
        }
        self.look(cx);
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let (backend, query) = (self.shared.backend.clone(), self.query.clone());
        self.task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let found = cx.background_spawn(async move { backend.search(&query) }).await;
            let _ = this.update(cx, |this, cx| {
                this.searching = false;
                match found {
                    Ok(found) => this.place(found),
                    Err(e) => this.rows.push(Row::Failed(e)),
                }
                this.arrange(cx);
            });
        });
    }

    fn place(&mut self, found: Vec<Found>) {
        let rows = arranged(&self.query, &self.titled, &self.sessions, found);
        let same = |row: &Row| match (row, self.rows.get(self.selected)) {
            (Row::Session(a), Some(Row::Session(b))) => Arc::ptr_eq(a, b),
            (Row::Command(a), Some(Row::Command(b))) => a.does == b.does,
            _ => false,
        };
        self.selected = rows.iter().position(same).unwrap_or(0);
        self.rows = rows;
        self.reveal();
    }

    fn reveal(&self) {
        self.scroll.scroll_to_item(if self.selected == 1 { 0 } else { self.selected }, ScrollStrategy::Nearest);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let height =
            |row: &Row| if matches!(row, Row::Heading(_)) { theme::PALETTE_HEADING } else { theme::PALETTE_ROW };
        self.sizes = Rc::new(self.rows.iter().map(|row| size(px(0.), height(row))).collect());
        if matches!(self.rows.get(self.selected), Some(Row::Heading(_))) {
            self.selected += 1;
        }
        cx.notify();
    }

    pub fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let mut row = self.selected;
        while let Some(next) = row.checked_add_signed(step).filter(|r| *r < self.rows.len()) {
            row = next;
            if !matches!(self.rows[row], Row::Heading(_)) {
                self.selected = row;
                self.reveal();
                return cx.notify();
            }
        }
    }

    pub fn open(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        match self.rows.get(row.unwrap_or(self.selected)) {
            Some(Row::Session(s) | Row::More(_, s)) => cx.emit(OpenSession { id: s.id.clone(), hit: None }),
            Some(Row::Hit(hit, s)) => cx.emit(OpenSession { id: s.id.clone(), hit: Some(hit.clone()) }),
            Some(Row::File(file)) => cx.emit(ShowFile { path: file.path.clone(), line: None }),
            Some(Row::Command(command)) => match command.does {
                Does::NewTask => cx.emit(Go::NewTask),
                Does::Board => cx.emit(Go::Board),
                Does::NeedsYou => cx.emit(Go::NeedsYou),
                Does::Settings(page) => cx.emit(Go::Settings(page)),
                Does::Look(look) => {
                    self.shared.look(look, window, cx);
                    window.close_dialog(cx);
                }
            },
            Some(Row::Failed(_)) => {
                self.rows.pop();
                self.searching = true;
                self.look(cx);
                self.arrange(cx);
            }
            Some(Row::Heading(_)) | None => {}
        }
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let kept = self.shared.kept();
        let mut chosen = false;
        let Says { icon, name, beside, label } = match &self.rows[ix] {
            Row::Heading(name) => return command::heading(*name, cx).into_any_element(),
            Row::Session(s) => {
                let (place, ago) = command::about(s, &kept);
                let label = [&s.title, words::state(s), &words::facts(s), &place, &ago].join(", ");
                Says {
                    icon: icons::agent(s.agent),
                    name: command::name(&s.title, mention::marks(&s.title, &self.query), cx),
                    beside: Some((place.into_any_element(), ago)),
                    label,
                }
            }
            Row::Hit(hit, s) => {
                let from = command::from(hit, s);
                let ago = words::ago(hit.at, now());
                let label =
                    [from, &hit.text.replace(['\u{2}', '\u{3}'], ""), &s.title, words::project(&s.project), &ago]
                        .join(", ");
                // No icon: the one of the session above counts for it.
                Says {
                    icon: Icon::empty(),
                    name: command::found(&hit.text, cx),
                    beside: Some((from.to_string().into_any_element(), ago)),
                    label,
                }
            }
            Row::More(count, s) => {
                let text = count.map_or("More in this session".into(), |n| format!("{n} more in this session"));
                let label = format!("{text}, {}", s.title);
                Says {
                    icon: Icon::empty(),
                    name: div().truncate().text_size(theme::SMALL).child(text).into_any_element(),
                    beside: None,
                    label,
                }
            }
            Row::Command(command) => {
                let icon = match command.does {
                    Does::NewTask => Icon::new(IconName::Plus),
                    Does::Board => Icon::new(Lucide::SquareKanban),
                    Does::NeedsYou => Icon::new(IconName::Inbox),
                    Does::Settings(page) => page.icon(),
                    Does::Look(Look::Light) => Icon::new(IconName::Sun),
                    Does::Look(Look::Dark) => Icon::new(IconName::Moon),
                    Does::Look(Look::System) => Icon::new(Lucide::Monitor),
                };
                chosen = command.does == Does::Look(self.shared.layout.get().look);
                let label = format!("{}{}", command.name, if chosen { ", chosen" } else { "" });
                Says { icon, name: div().truncate().child(command.name).into_any_element(), beside: None, label }
            }
            Row::File(file) => command::file(file, &self.query, cx),
            Row::Failed(why) => {
                let text = "Messages, commits and files could not be searched. Select to try again.";
                Says {
                    icon: Icon::new(IconName::CircleAlert),
                    name: div().truncate().child(text).into_any_element(),
                    beside: None,
                    label: format!("{text} {why}"),
                }
            }
        };
        let icon = command::icon(icon, cx);
        let icon = match &self.rows[ix] {
            Row::Session(s) => icons::named(s.agent, icon).into_any_element(),
            _ => icon.into_any_element(),
        };
        command::row(("result", ix), ix == self.selected, icon, name, beside, cx)
            .test_support()
            .role(Role::Button)
            .aria_label(label)
            .when(matches!(self.rows[ix], Row::Hit(..) | Row::More(..)), |d| d.text_color(theme.muted_foreground))
            .when(chosen, |d| d.child(command::icon(Icon::new(IconName::Check), cx)))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != ix {
                    this.selected = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.open(Some(ix), window, cx)))
            .into_any_element()
    }
}

impl Render for Results {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() && self.searching {
            return parts::shape("found", window, cx, |cx| {
                let row = |width: f32| {
                    h_flex()
                        .h(theme::PALETTE_ROW)
                        .px(theme::CLOSE)
                        .justify_between()
                        .child(parts::bar(relative(width), cx))
                        .child(parts::bar(relative(0.15), cx))
                };
                v_flex().pt(theme::PALETTE_HEADING).children([0.5, 0.35, 0.6, 0.4].map(row)).into_any_element()
            });
        }
        if self.rows.is_empty() {
            let failed = self.among.as_ref().and_then(|(_, read)| read.as_ref()?.as_ref().err());
            let text = failed.cloned().unwrap_or_else(|| "No matches. Try a different search.".into());
            let empty = div().id("empty").role(Role::Status).w_full().py(theme::WIDE).text_center();
            return empty
                .text_size(theme::READING)
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element();
        }
        let rows = v_virtual_list(cx.entity(), "results", self.sizes.clone(), |this, range, _, cx| {
            range.map(|ix| this.row(ix, cx)).collect()
        });
        let fades = parts::fades(&self.scroll, cx.theme().popover, px(0.));
        div().relative().size_full().child(rows.track_scroll(&self.scroll)).child(fades).into_any_element()
    }
}

pub fn palette(search: &Entity<InputState>, results: &Entity<Results>, window: &Window, cx: &App) -> Div {
    let theme = cx.theme();
    let field = panel::card(cx).flex_none().h(theme::PALETTE_FIELD).child(
        h_flex()
            .size_full()
            .px(theme::NEAR)
            .gap(theme::PALETTE_ICON_GAP)
            .child(Icon::new(IconName::Search).with_size(theme::ICON).flex_none().text_color(theme.muted_foreground))
            .child(
                Input::new(search)
                    .appearance(false)
                    .aria_label("Search")
                    .text_size(theme::READING)
                    .flex_1()
                    .min_w_0()
                    .px_0(),
            ),
    );
    let height = theme::PALETTE_LIST.min(window.viewport_size().height * theme::PALETTE_SHARE);
    let list = panel::card(cx).h(height).p(theme::TIGHT).child(results.clone());
    let searching = results.read(cx).searching && !results.read(cx).rows.is_empty();
    let keys = command::keys(searching.then_some("Searching…"), cx);
    v_flex().w_full().p(theme::TIGHT).gap(theme::TIGHT).child(field).child(list).child(keys)
}

#[cfg(test)]
pub mod tests;
