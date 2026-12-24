//! The search, as Tallwatch's command palette: a field and a list on one tray. Without a query, the latest sessions.

use super::{OpenSession, Shared, icons, now, panel, secret};
use crate::theme;
use agentmind_desktop::graph::{Hit, Session};
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Typing goes on without searching the graph for every letter.
const PAUSE: Duration = Duration::from_millis(120);

enum Row {
    Heading(&'static str),
    Session(Arc<Session>),
    Hit(Hit),
    /// Messages, commits and files could not be searched. Choosing this row tries again.
    Failed(String),
}

pub struct Results {
    shared: Shared,
    query: String,
    rows: Vec<Row>,
    sizes: Rc<Vec<Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    selected: usize,
    searching: bool,
    task: Task<()>,
}

impl EventEmitter<OpenSession> for Results {}

impl Results {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            query: String::new(),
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
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let wanted = |s: &&Arc<Session>| {
            let text = format!("{} {}", s.title, s.project).to_lowercase();
            words.iter().all(|w| text.contains(w))
        };
        self.rows = sessions.iter().filter(wanted).cloned().map(Row::Session).collect();
        if !self.rows.is_empty() {
            self.rows.insert(0, Row::Heading(if words.is_empty() { "Latest sessions" } else { "Sessions" }));
        }
        (self.query, self.searching) = (query, !words.is_empty());
        self.scroll = VirtualListScrollHandle::new();
        self.selected = 0;
        self.arrange(cx);
        if words.is_empty() {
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
                    Ok(hits) => {
                        if !hits.is_empty() {
                            this.rows.push(Row::Heading("Messages, commits and files"));
                        }
                        this.rows.extend(hits.into_iter().map(Row::Hit));
                    }
                    Err(e) => this.rows.push(Row::Failed(e)),
                }
                this.arrange(cx);
            });
        });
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
                self.scroll.scroll_to_item(if row == 1 { 0 } else { row }, ScrollStrategy::Nearest);
                return cx.notify();
            }
        }
    }

    pub fn open(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        match self.rows.get(row.unwrap_or(self.selected)) {
            Some(Row::Session(s)) => cx.emit(OpenSession { id: s.id.clone(), message: None }),
            Some(Row::Hit(hit)) => cx.emit(OpenSession { id: hit.session.clone(), message: hit.message }),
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
        let (icon, text, beside, label) = match &self.rows[ix] {
            Row::Heading(name) => {
                let heading = h_flex().w_full().h(theme::PALETTE_HEADING).px(theme::CLOSE).pt(theme::CLOSE).pb(theme::TIGHT);
                return heading.text_size(theme::SMALL).text_color(theme.muted_foreground).child(*name).into_any_element();
            }
            Row::Session(s) => {
                let (project, ago) = (words::project(&s.project), words::ago(s.at, now()));
                let beside = format!("{}{project} · {ago}", archived(&s.id));
                let label = [&s.title, words::state(s), &words::facts(s), &beside].join(", ");
                (icons::agent(s.agent), secret::line("title", &s.title, cx), beside, label)
            }
            Row::Hit(hit) => {
                let (icon, kind) = match hit.kind.as_str() {
                    "user" => (Lucide::MessageSquare, "You"),
                    "assistant" => (Lucide::MessageSquare, "Agent"),
                    "commit" => (Lucide::GitCommitHorizontal, "Commit"),
                    _ => (Lucide::File, "File"),
                };
                let ago = words::ago(hit.at, now());
                let title = kept.names.get(&hit.session).unwrap_or(&hit.title);
                let beside = format!("{}{title} · {ago}", archived(&hit.session));
                let label = [kind, &hit.text.replace(['\u{2}', '\u{3}'], ""), words::project(&hit.project), &beside].join(", ");
                (Icon::new(icon), marked(&hit.text, cx), beside, label)
            }
            Row::Failed(why) => {
                let text = "Messages, commits and files could not be searched. Select to try again.";
                (Icon::new(IconName::CircleAlert), div().truncate().child(text).into_any_element(), String::new(), format!("{text} {why}"))
            }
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
            .child(icon.with_size(theme::ICON).flex_none().text_color(theme.muted_foreground))
            .child(div().flex_1().min_w_0().child(text))
            .when(!beside.is_empty(), |d| {
                d.child(div().flex_none().max_w(relative(0.4)).truncate().text_size(theme::SMALL).text_color(theme.muted_foreground).child(beside))
            })
            // There is one lit row for the pointer and the arrow keys together.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != ix {
                    this.selected = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.open(Some(ix), cx)))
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
    let bold = HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() };
    div().truncate().child(StyledText::new(plain).with_highlights(marks.into_iter().map(|m| (m, bold)))).into_any_element()
}

impl Render for Results {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            let text = if self.searching { "Searching…" } else { "No matches. Try a different search." };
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
        key.border_1().border_color(edge).bg(theme.popover).font_weight(FontWeight::MEDIUM).child(face)
    };
    let arrow = |icon: Icon| key(icon.with_size(theme::MARK).into_any_element());
    let hint = |keys: Vec<Div>, does: &'static str| h_flex().gap(theme::TIGHT).children(keys).child(does);
    let keys = h_flex()
        .flex_none()
        .h(theme::PALETTE_KEYS)
        .px(theme::PALETTE_ICON_GAP)
        .gap(theme::APART)
        .text_size(theme::SMALL)
        .text_color(theme.muted_foreground)
        .child(hint(vec![key("Esc".into_any_element())], "Close"))
        .child(div().flex_1())
        .child(hint(vec![arrow(Icon::new(IconName::ArrowUp)), arrow(Icon::new(IconName::ArrowDown))], "Navigate"))
        .child(hint(vec![arrow(Icon::new(Lucide::CornerDownLeft))], "Select"));
    v_flex().w_full().p(theme::TIGHT).gap(theme::TIGHT).child(field).child(list).child(keys)
}
