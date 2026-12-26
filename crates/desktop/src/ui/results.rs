//! The search, as Tallwatch's command palette: a field and a list on one tray. Without a query, the latest sessions.

use super::command::Says;
use super::settings::Page;
use super::sidebar::Go;
use super::{OpenSession, Shared, command, icons, now, panel, parts};
use crate::theme;
use agentmind_desktop::graph::{Found, Hit, Session};
use agentmind_desktop::layout::Look;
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
    /// Something found in the session above it.
    Hit(Hit, Arc<Session>),
    /// The rest of what was found in that session, and how much it is when that is known.
    More(Option<usize>, Arc<Session>),
    Command(&'static Command),
    /// Messages, commits and files could not be searched. Choosing this row tries again.
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Does {
    NewTask,
    Settings(Page),
    Look(Look),
}

struct Command {
    name: &'static str,
    /// What else people may type for it.
    also: &'static str,
    does: Does,
}

static COMMANDS: [Command; 10] = [
    Command { name: "New task", also: "start", does: Does::NewTask },
    Command {
        name: "Settings: General",
        also: "preferences version updates awake sleep continue credit limit reset",
        does: Does::Settings(Page::General),
    },
    Command { name: "Settings: Usage", also: "preferences tokens", does: Does::Settings(Page::Usage) },
    // Looking for computers shows this one to the network, so that is left to the button on the page.
    Command { name: "Settings: Devices", also: "preferences connect look for", does: Does::Settings(Page::Computers) },
    Command { name: "Settings: Providers", also: "preferences agents add-on", does: Does::Settings(Page::Agents) },
    Command { name: "Settings: Import", also: "preferences data folder", does: Does::Settings(Page::Import) },
    Command { name: "Settings: Archived sessions", also: "preferences", does: Does::Settings(Page::Archived) },
    Command { name: "Light look", also: "theme", does: Does::Look(Look::Light) },
    Command { name: "Dark look", also: "theme", does: Does::Look(Look::Dark) },
    Command { name: "System look", also: "theme", does: Does::Look(Look::System) },
];

/// The commands with a word that starts as each typed one does.
fn commands(query: &str) -> impl Iterator<Item = &'static Command> {
    let query = query.trim().to_lowercase();
    let fits = move |c: &&Command| {
        let known = format!("{} {}", c.name, c.also).to_lowercase();
        query.len() > 1 && query.split_whitespace().all(|typed| known.split(' ').any(|word| word.starts_with(typed)))
    };
    COMMANDS.iter().filter(fits)
}

/// Each session stands once, with what was found in it below: first those whose title matches, then the commands, then
/// the sessions in which only something was found.
fn arranged(query: &str, titled: &[Arc<Session>], sessions: &[Arc<Session>], found: Vec<Found>) -> Vec<Row> {
    let below = |s: &Arc<Session>, found: Found| {
        let more = (found.more != Some(0)).then(|| Row::More(found.more, s.clone()));
        found.hits.into_iter().map(|hit| Row::Hit(hit, s.clone())).chain(more).collect::<Vec<_>>()
    };
    let order: Vec<String> = found.iter().map(|f| f.session.clone()).collect();
    let mut found: HashMap<String, Found> = found.into_iter().map(|f| (f.session.clone(), f)).collect();
    let mut rows = Vec::new();
    if !titled.is_empty() {
        rows.push(Row::Heading(if query.trim().is_empty() { "Latest sessions" } else { "Sessions" }));
    }
    for s in titled {
        rows.push(Row::Session(s.clone()));
        rows.extend(found.remove(&s.id).into_iter().flat_map(|found| below(s, found)));
    }
    let commands: Vec<Row> = commands(query).map(Row::Command).collect();
    let heading = match (titled.is_empty(), commands.is_empty()) {
        (true, _) => Some("Sessions"),
        (false, false) => Some("More sessions"),
        (false, true) => None,
    };
    if !commands.is_empty() {
        rows.push(Row::Heading("Commands"));
        rows.extend(commands);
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
    query: String,
    sessions: Vec<Arc<Session>>,
    /// Those whose title, project, computer or agent matches.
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

impl Results {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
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

    /// Titles, projects, computers and agents are matched at once from memory; messages, commits and files follow.
    pub fn search(&mut self, query: String, sessions: &[Arc<Session>], cx: &mut Context<Self>) {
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

    /// The chosen row stays chosen, also when others come above it.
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

    /// With the heading above the first row.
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
            Some(Row::Command(command)) => match command.does {
                Does::NewTask => cx.emit(Go::NewTask),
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
                    Does::Settings(page) => page.icon(),
                    Does::Look(Look::Light) => Icon::new(IconName::Sun),
                    Does::Look(Look::Dark) => Icon::new(IconName::Moon),
                    Does::Look(Look::System) => Icon::new(Lucide::Monitor),
                };
                chosen = command.does == Does::Look(self.shared.layout.get().look);
                let label = format!("{}{}", command.name, if chosen { ", chosen" } else { "" });
                Says { icon, name: div().truncate().child(command.name).into_any_element(), beside: None, label }
            }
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
            // There is one lit row for the pointer and the arrow keys together.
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
            let text = "No matches. Try a different search.";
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
        rows.track_scroll(&self.scroll).into_any_element()
    }
}

/// The field, what was found, and the keys that work here.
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
    // In place of an empty list it is said there.
    let searching = results.read(cx).searching && !results.read(cx).rows.is_empty();
    let keys = command::keys(searching.then_some("Searching…"), cx);
    v_flex().w_full().p(theme::TIGHT).gap(theme::TIGHT).child(field).child(list).child(keys)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use agentmind_desktop::graph::State;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    pub fn session(id: &str, title: &str) -> Arc<Session> {
        Arc::new(Session {
            id: id.into(),
            title: title.into(),
            project: String::new(),
            at: 0,
            agent: None,
            computer: None,
            state: State::Finished,
            needs_you: None,
            blocked: None,
            folder: None,
            worktree: None,
            resumes: false,
            latest: Default::default(),
            agents_working: 0,
            queued: 0,
            failed: None,
            followup: None,
            model: None,
            effort: None,
            was_open: false,
            goes_on: false,
            needs_app: false,
            copies: false,
            joinable: false,
            paused: None,
            rights: None,
            earlier: Vec::new(),
            speaks: None,
        })
    }

    #[test]
    fn a_session_stands_once_with_what_was_found_below_it() {
        let sessions = [session("a", "Dark cart"), session("b", "Cart"), session("c", "Other")];
        let hit = |text: &str| Hit { kind: "user".into(), at: 0, message: Some(1), text: text.into() };
        let found = |id: &str, more| Found { session: id.into(), hits: vec![hit(id)], more };
        let shown = |query: &str, titled: &[Arc<Session>], found| -> Vec<String> {
            let name = |row: Row| match row {
                Row::Heading(name) => format!("# {name}"),
                Row::Session(s) => s.title.clone(),
                Row::Hit(hit, s) => format!("- {} in {}", hit.text, s.id),
                Row::More(count, s) => format!("+ {count:?} in {}", s.id),
                Row::Command(command) => command.name.into(),
                Row::Failed(why) => why,
            };
            arranged(query, titled, &sessions, found).into_iter().map(name).collect()
        };
        // One of a session that the window does not know is left out.
        let all = vec![found("c", None), found("gone", None), found("a", Some(12))];
        assert_eq!(
            shown("dark", &sessions[..1], all),
            [
                "# Sessions",
                "Dark cart",
                "- a in a",
                "+ Some(12) in a",
                "# Commands",
                "Dark look",
                "# More sessions",
                "Other",
                "- c in c",
                "+ None in c"
            ]
        );
        assert_eq!(
            shown("cart", &sessions[..2], vec![found("c", Some(0))]),
            ["# Sessions", "Dark cart", "Cart", "Other", "- c in c"]
        );
        assert_eq!(shown("zebra", &[], vec![found("c", Some(0))]), ["# Sessions", "Other", "- c in c"]);
        assert_eq!(shown("", &sessions[2..], vec![]), ["# Latest sessions", "Other"]);
    }

    #[test]
    fn commands_appear_when_their_words_are_typed() {
        let named = |query: &str| commands(query).map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(named("New ta"), ["New task"]);
        assert_eq!(named("look"), ["Settings: Devices", "Light look", "Dark look", "System look"]);
        assert_eq!(named("theme d"), ["Dark look"]);
        assert_eq!(named("settings").len(), Page::ALL.len());
        assert_eq!(named("archived"), ["Settings: Archived sessions"]);
        for nothing in ["", "s", "ook", "new cart"] {
            assert!(named(nothing).is_empty(), "{nothing}");
        }
    }
}
