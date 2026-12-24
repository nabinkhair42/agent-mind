//! What a search found. Without a query, the latest sessions.

use super::{OpenSession, Shared, now, secret};
use crate::theme;
use agentmind_desktop::graph::{Hit, Session};
use agentmind_desktop::words;
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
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
}

pub struct Results {
    shared: Shared,
    query: String,
    rows: Vec<Row>,
    sizes: Rc<Vec<Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    selected: usize,
    searching: bool,
    error: Option<String>,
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
            error: None,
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
        (self.query, self.searching, self.error) = (query.clone(), !words.is_empty(), None);
        self.scroll = VirtualListScrollHandle::new();
        self.selected = 0;
        self.arrange(cx);
        if words.is_empty() {
            self.task = Task::ready(());
            return;
        }
        let backend = self.shared.backend.clone();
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
                    Err(e) => this.error = Some(e),
                }
                this.arrange(cx);
            });
        });
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let height = |row: &Row| if matches!(row, Row::Heading(_)) { theme::PANEL_HEADER } else { theme::HIT_ROW };
        self.sizes = Rc::new(self.rows.iter().map(|row| size(px(0.), height(row))).collect());
        // Row 0 is a heading, so it stands for nothing selected.
        if self.selected == 0 && self.rows.len() > 1 {
            self.selected = 1;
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
            _ => {}
        }
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (first, facts) = match &self.rows[ix] {
            Row::Heading(name) => {
                return h_flex()
                    .w_full()
                    .h(theme::PANEL_HEADER)
                    .px(theme::NEAR)
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground)
                    .child(*name)
                    .into_any_element();
            }
            Row::Session(s) => (
                secret::line("title", &s.title, cx),
                [words::project(&s.project), words::state(s), &words::facts(s), &words::ago(s.at, now())].join(" · "),
            ),
            Row::Hit(hit) => {
                let kind = match hit.kind.as_str() {
                    "user" => "You",
                    "assistant" => "Agent",
                    "commit" => "Commit",
                    _ => "File",
                };
                (marked(&hit.text, cx), [kind, &hit.title, words::project(&hit.project), &words::ago(hit.at, now())].join(" · "))
            }
        };
        v_flex()
            .id(("result", ix))
            .test_support()
            .role(Role::Button)
            .aria_label(facts.clone())
            .w_full()
            .h(theme::HIT_ROW)
            .px(theme::NEAR)
            .justify_center()
            .gap(theme::TIGHT)
            .rounded(theme::RADIUS)
            .cursor_pointer()
            .hover(|d| d.bg(theme.list_hover))
            .when(ix == self.selected, |d| d.bg(theme.sidebar_accent))
            .child(div().text_size(theme::BODY).child(first))
            .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).truncate().child(facts))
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
        if self.rows.is_empty() && !self.searching {
            let (title, text) = match &self.error {
                Some(e) => ("The search did not work".to_string(), e.clone()),
                None => (format!("Nothing found for “{}”", self.query), "Try fewer or shorter words.".into()),
            };
            let header = EmptyHeader::new()
                .title(EmptyTitle::new().child(title))
                .description(EmptyDescription::new().child(text));
            return div().size_full().child(Empty::new().header(header)).into_any_element();
        }
        div()
            .relative()
            .size_full()
            .child(
                v_virtual_list(cx.entity(), "results", self.sizes.clone(), |this, range, _, cx| {
                    range.map(|ix| this.row(ix, cx)).collect()
                })
                .track_scroll(&self.scroll),
            )
            .child(Scrollbar::vertical(&self.scroll))
            .into_any_element()
    }
}
