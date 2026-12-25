//! The search, as Tallwatch's command palette: a field and a list on one tray. Without a query, the latest sessions.

use super::settings::Page;
use super::sidebar::Go;
use super::{OpenSession, Shared, icons, now, panel, parts, secret};
use crate::theme;
use agentmind_desktop::graph::{Found, Hit, Session};
use agentmind_desktop::layout::Look;
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, VirtualListScrollHandle, WindowExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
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
    Settings,
    Computers,
    Look(Look),
}

struct Command {
    name: &'static str,
    /// What else people may type for it.
    also: &'static str,
    does: Does,
}

static COMMANDS: [Command; 6] = [
    Command { name: "New task", also: "start", does: Does::NewTask },
    Command { name: "Settings", also: "preferences", does: Does::Settings },
    Command { name: "Look for computers", also: "connect", does: Does::Computers },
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

/// The sessions whose title or project matches, each once, also when it is in two projects.
fn titled(query: &str, sessions: &[Arc<Session>]) -> Vec<Arc<Session>> {
    let (wanted, mut seen) = (words::matches(query), HashSet::new());
    sessions.iter().filter(|&s| wanted(s) && seen.insert(&s.id)).cloned().collect()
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
    /// Those whose title or project matches.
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

    /// Titles and projects are matched at once from memory; messages, commits and files follow.
    pub fn search(&mut self, query: String, sessions: &[Arc<Session>], cx: &mut Context<Self>) {
        let all = query.trim().is_empty();
        self.titled = titled(&query, sessions);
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
        let height = |row: &Row| if matches!(row, Row::Heading(_)) { theme::PALETTE_HEADING } else { theme::PALETTE_ROW };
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
            Some(Row::Session(s) | Row::More(_, s)) => cx.emit(OpenSession { id: s.id.clone(), message: None }),
            Some(Row::Hit(hit, s)) => cx.emit(OpenSession { id: s.id.clone(), message: hit.message }),
            Some(Row::Command(command)) => match command.does {
                Does::NewTask => cx.emit(Go::NewTask),
                // Looking shows this computer to the network, so that is left to the button on the page.
                Does::Settings | Does::Computers => cx.emit(Go::Settings(Page::Computers)),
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
        let archived = |id: &str| if kept.archived.contains_key(id) { "Archived · " } else { "" };
        let mut chosen = false;
        let (icon, text, beside, label) = match &self.rows[ix] {
            Row::Heading(name) => {
                let heading = h_flex().w_full().h(theme::PALETTE_HEADING).px(theme::CLOSE).pt(theme::CLOSE).pb(theme::TIGHT);
                return heading.text_size(theme::SMALL).text_color(theme.muted_foreground).child(*name).into_any_element();
            }
            Row::Session(s) => {
                let (project, ago) = (words::project(&s.project), words::ago(s.at, now()));
                let place = format!("{}{project}", archived(&s.id));
                let label = [&s.title, words::state(s), &words::facts(s), &place, &ago].join(", ");
                (icons::agent(s.agent), secret::line("title", &s.title, cx), Some((place, ago)), label)
            }
            Row::Hit(hit, s) => {
                let from = match hit.kind.as_str() {
                    "user" => words::computer(s).unwrap_or("You"),
                    "assistant" => words::speaker(s.agent),
                    "commit" => "Commit",
                    _ => "File",
                };
                let ago = words::ago(hit.at, now());
                let label = [from, &hit.text.replace(['\u{2}', '\u{3}'], ""), &s.title, words::project(&s.project), &ago].join(", ");
                // No icon: the one of the session above counts for it.
                (Icon::empty(), marked(&hit.text, cx), Some((from.to_string(), ago)), label)
            }
            Row::More(count, s) => {
                let text = count.map_or("More in this session".into(), |n| format!("{n} more in this session"));
                let label = format!("{text}, {}", s.title);
                (Icon::empty(), div().truncate().text_size(theme::SMALL).child(text).into_any_element(), None, label)
            }
            Row::Command(command) => {
                let icon = match command.does {
                    Does::NewTask => Icon::new(IconName::Plus),
                    Does::Settings => Icon::new(IconName::Settings),
                    Does::Computers => Page::Computers.icon(),
                    Does::Look(Look::Light) => Icon::new(IconName::Sun),
                    Does::Look(Look::Dark) => Icon::new(IconName::Moon),
                    Does::Look(Look::System) => Icon::new(Lucide::Monitor),
                };
                chosen = command.does == Does::Look(self.shared.layout.get().look);
                let label = format!("{}{}", command.name, if chosen { ", chosen" } else { "" });
                (icon, div().truncate().child(command.name).into_any_element(), None, label)
            }
            Row::Failed(why) => {
                let text = "Messages, commits and files could not be searched. Select to try again.";
                (Icon::new(IconName::CircleAlert), div().truncate().child(text).into_any_element(), None, format!("{text} {why}"))
            }
        };
        let icon = icon.with_size(theme::ICON).flex_none().text_color(theme.muted_foreground);
        let icon = match &self.rows[ix] {
            Row::Session(s) => icons::named(s.agent, icon).into_any_element(),
            _ => icon.into_any_element(),
        };
        h_flex()
            .id(("result", ix))
            .test_support()
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(ix == self.selected)
            .w_full()
            .h(theme::PALETTE_ROW)
            .px(theme::CLOSE)
            .gap(theme::PALETTE_ICON_GAP)
            .rounded(theme::SURFACE_RADIUS - theme::TIGHT)
            .text_size(theme::READING)
            .when(ix == self.selected, |d| d.bg(theme.sidebar_accent))
            .child(icon)
            .child(div().flex_1().min_w_0().when(matches!(self.rows[ix], Row::Hit(..) | Row::More(..)), |d| d.text_color(theme.muted_foreground)).child(text))
            .when_some(beside, |d, (place, ago)| {
                let beside = h_flex().flex_none().max_w(relative(0.4)).text_size(theme::SMALL).text_color(theme.muted_foreground);
                // A long place is cut, never the time. It ends at a whole letter, and what is left of its room belongs before it.
                d.child(beside.child(div().min_w_0().truncate().text_right().child(place)).child(div().flex_none().child(format!(" · {ago}"))))
            })
            .when(chosen, |d| d.child(Icon::new(IconName::Check).with_size(theme::ICON).flex_none().text_color(theme.muted_foreground)))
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

/// The words that matched arrive between \u{2} and \u{3}.
fn marked(text: &str, cx: &App) -> AnyElement {
    let (mut plain, mut marks, mut start) = (String::new(), Vec::new(), 0);
    for c in text.chars() {
        match c {
            '\u{2}' => start = plain.len(),
            '\u{3}' => marks.push(start..plain.len()),
            '\n' | '\r' | '\t' => plain.push(' '),
            _ => plain.push(c),
        }
    }
    if plain.contains("[secret") {
        return secret::line("text", &plain, cx);
    }
    let bold = HighlightStyle { font_weight: Some(FontWeight::BOLD), color: Some(cx.theme().foreground), ..Default::default() };
    div().truncate().child(StyledText::new(plain).with_highlights(marks.into_iter().map(|m| (m, bold)))).into_any_element()
}

impl Render for Results {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() && self.searching {
            return parts::shape("found", window, cx, |cx| {
                let row = |width: f32| h_flex().h(theme::PALETTE_ROW).px(theme::CLOSE).justify_between().child(parts::bar(relative(width), cx)).child(parts::bar(relative(0.15), cx));
                v_flex().pt(theme::PALETTE_HEADING).children([0.5, 0.35, 0.6, 0.4].map(row)).into_any_element()
            });
        }
        if self.rows.is_empty() {
            let text = "No matches. Try a different search.";
            let empty = div().id("empty").role(Role::Status).w_full().py(theme::WIDE).text_center();
            return empty.text_size(theme::READING).text_color(cx.theme().muted_foreground).child(text).into_any_element();
        }
        let rows = v_virtual_list(cx.entity(), "results", self.sizes.clone(), |this, range, _, cx| range.map(|ix| this.row(ix, cx)).collect());
        rows.track_scroll(&self.scroll).into_any_element()
    }
}

/// The field, what was found, and the keys that work here.
pub fn palette(search: &Entity<InputState>, results: &Entity<Results>, window: &Window, cx: &App) -> Div {
    let theme = cx.theme();
    // See-through, as in Tallwatch, so the edge also shows on the raised grey of the dark look.
    let edge = theme.sidebar_accent;
    let field = panel::surface(cx).flex_none().h(theme::PALETTE_FIELD).border_1().border_color(edge).child(
        h_flex()
            .size_full()
            .px(theme::NEAR)
            .gap(theme::PALETTE_ICON_GAP)
            .child(Icon::new(IconName::Search).with_size(theme::ICON).flex_none().text_color(theme.muted_foreground))
            .child(Input::new(search).appearance(false).aria_label("Search").text_size(theme::READING).flex_1().min_w_0().px_0()),
    );
    let height = theme::PALETTE_LIST.min(window.viewport_size().height * theme::PALETTE_SHARE);
    let list = panel::surface(cx).h(height).p(theme::TIGHT).border_1().border_color(edge).child(results.clone());
    let key = |face: AnyElement| {
        let key = h_flex().flex_none().h(theme::KEY).min_w(theme::KEY).px(theme::TIGHT).justify_center().rounded(theme::SMALL_RADIUS);
        key.border_1().border_color(edge).bg(theme.popover).font_weight(FontWeight::MEDIUM).when(!theme.is_dark(), |d| d.shadow_xs()).child(face)
    };
    let arrow = |icon: Icon| key(icon.with_size(theme::MARK).into_any_element());
    let hint = |keys: Vec<Div>, does: &'static str| h_flex().gap(theme::TIGHT).children(keys).child(does);
    // In place of an empty list it is said there.
    let searching = results.read(cx).searching && !results.read(cx).rows.is_empty();
    let keys = h_flex()
        .flex_none()
        .h(theme::PALETTE_KEYS)
        .px(theme::PALETTE_ICON_GAP)
        .gap(theme::APART)
        .text_size(theme::SMALL)
        .text_color(theme.muted_foreground)
        .child(hint(vec![key("Esc".into_any_element())], "Close"))
        .child(div().id("searching").role(Role::Status).flex_1().text_center().children(searching.then_some("Searching…")))
        .child(hint(vec![arrow(Icon::new(IconName::ArrowUp)), arrow(Icon::new(IconName::ArrowDown))], "Navigate"))
        .child(hint(vec![arrow(Icon::new(Lucide::CornerDownLeft))], "Select"));
    v_flex().w_full().p(theme::TIGHT).gap(theme::TIGHT).child(field).child(list).child(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind_desktop::graph::State;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    fn session(id: &str, title: &str) -> Arc<Session> {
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
            joinable: false,
            paused: None,
            rights: None,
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
            ["# Sessions", "Dark cart", "- a in a", "+ Some(12) in a", "# Commands", "Dark look", "# More sessions", "Other", "- c in c", "+ None in c"]
        );
        assert_eq!(shown("cart", &sessions[..2], vec![found("c", Some(0))]), ["# Sessions", "Dark cart", "Cart", "Other", "- c in c"]);
        assert_eq!(shown("zebra", &[], vec![found("c", Some(0))]), ["# Sessions", "Other", "- c in c"]);
        assert_eq!(shown("", &sessions[2..], vec![]), ["# Latest sessions", "Other"]);
        let twice = [sessions[0].clone(), sessions[1].clone(), sessions[0].clone()];
        assert_eq!(titled("dark", &twice).len(), 1);
        assert_eq!(titled("", &twice).len(), 2);
    }

    #[test]
    fn commands_appear_when_their_words_are_typed() {
        let named = |query: &str| commands(query).map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(named("New ta"), ["New task"]);
        assert_eq!(named("look"), ["Look for computers", "Light look", "Dark look", "System look"]);
        assert_eq!(named("theme d"), ["Dark look"]);
        for nothing in ["", "s", "ook", "new cart"] {
            assert!(named(nothing).is_empty(), "{nothing}");
        }
    }
}
