//! The conversation of one session, newest message at the bottom.

use super::{Shared, secret};
use crate::theme;
use agentmind_desktop::graph::{Page, Place};
use agentmind_desktop::words;
use gpui_kit::component::button::Button;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;
use std::time::Duration;

/// Older messages are read when this many are left above the view.
const AHEAD: usize = 12;

struct Row {
    key: i64,
    you: bool,
    time: String,
    body: SharedString,
}

pub struct Transcript {
    shared: Shared,
    session: Option<String>,
    agent: &'static str,
    rows: Rc<Vec<Row>>,
    older: bool,
    newer: bool,
    /// None until the first page of this session arrives.
    answer: Option<Result<(), String>>,
    scroller: Entity<MessageScrollerState>,
    task: Option<Task<()>>,
    /// New messages were announced while a page was being read.
    again: bool,
    _watch: Subscription,
}

impl Transcript {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(ListAlignment::Bottom));
        let watch = cx.observe(&scroller, |this, _, cx| {
            this.fill(cx);
            cx.notify();
        });
        Self {
            shared,
            session: None,
            agent: "Agent",
            rows: Rc::default(),
            older: false,
            newer: false,
            answer: None,
            scroller,
            task: None,
            again: false,
            _watch: watch,
        }
    }

    pub fn open(&mut self, session: String, agent: &'static str, message: Option<i64>, cx: &mut Context<Self>) {
        (self.session, self.agent) = (Some(session), agent);
        (self.rows, self.answer, self.again) = (Rc::default(), None, false);
        (self.older, self.newer) = (false, false);
        self.scroller.update(cx, |scroller, cx| scroller.reset(0, cx));
        self.read(message.map_or(Place::Latest, Place::Around), cx);
        cx.notify();
    }

    /// Adds what was said since. A reader who is further up is not moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            self.again = true;
        } else if !self.newer {
            self.read(self.rows.last().map_or(Place::Latest, |row| Place::After(row.key)), cx);
        }
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() || self.rows.is_empty() {
            return;
        }
        let scroller = self.scroller.read(cx);
        let (top, up) = (scroller.logical_scroll_top().item_ix, scroller.is_scrolled_up());
        if self.older && top < AHEAD {
            self.read(Place::Before(self.rows[0].key), cx);
        } else if self.newer && !up {
            self.read(Place::After(self.rows[self.rows.len() - 1].key), cx);
        }
    }

    /// The task is dropped when another session opens, so a late page never lands in the wrong conversation.
    fn read(&mut self, place: Place, cx: &mut Context<Self>) {
        let (Some(session), backend) = (self.session.clone(), self.shared.backend.clone()) else { return };
        self.task = Some(cx.spawn(async move |this, cx| {
            let page = cx.background_spawn(async move { backend.messages(&session, place).map(rows) }).await;
            let _ = this.update(cx, |this, cx| {
                this.task = None;
                match page {
                    Ok((rows, older, newer)) => this.add(place, rows, older, newer, cx),
                    Err(e) => this.answer = Some(Err(e)),
                }
                if std::mem::take(&mut this.again) {
                    this.refresh(cx);
                }
                cx.notify();
            });
        }));
    }

    fn add(&mut self, place: Place, mut new: Vec<Row>, older: bool, newer: bool, cx: &mut Context<Self>) {
        self.answer = Some(Ok(()));
        let count = new.len();
        // The list may still be drawing with the old rows, so they are copied when they are shared.
        let mut old = std::mem::take(&mut self.rows);
        let kept = Rc::get_mut(&mut old).map(std::mem::take).unwrap_or_default();
        self.scroller.update(cx, |scroller, cx| match place {
            Place::Latest | Place::Around(_) => {
                (self.older, self.newer) = (older, newer);
                scroller.reset(count, cx);
                if let Place::Around(key) = place
                    && let Some(ix) = new.iter().position(|row| row.key == key)
                {
                    scroller.scroll_to_item(ix, cx);
                }
            }
            Place::Before(_) => {
                self.older = older;
                new.extend(kept);
                scroller.prepend(count, cx);
            }
            Place::After(_) => {
                self.newer = newer;
                let added = std::mem::replace(&mut new, kept);
                new.extend(added);
                if count > 0 {
                    scroller.append(count, cx);
                }
            }
        });
        self.rows = Rc::new(new);
    }

    fn latest(&mut self, cx: &mut Context<Self>) {
        self.read(Place::Latest, cx);
    }
}

type Rows = (Vec<Row>, bool, bool);

/// Runs in the background.
fn rows(page: Page) -> Rows {
    let row = |m: agentmind_desktop::graph::Message| {
        let you = m.who == "user";
        // People expect their own line breaks to stay; Markdown would join the lines.
        let body = if you { m.body.replace('\n', "  \n") } else { m.body };
        Row { key: m.key, you, time: words::clock(&m.at, &page.today), body: secret::markdown(&body).into() }
    };
    (page.messages.into_iter().map(row).collect(), page.older, page.newer)
}

fn message(rows: &[Row], ix: usize, agent: &'static str, cx: &App) -> AnyElement {
    let (row, theme) = (&rows[ix], cx.theme());
    let last = rows.get(ix + 1).is_none_or(|next| next.you != row.you);
    let name = if row.you { "You" } else { agent };
    let text = TextView::markdown(("message", row.key as u64), row.body.clone())
        .plugin(secret::InMarkdown::Sentence)
        .plugin(secret::InMarkdown::InlineCode)
        .plugin(secret::InMarkdown::Block)
        .selectable(true)
        // What an agent wrote must not make this computer fetch anything.
        .image_source(|_| ImageSource::Resource(Resource::Embedded("".into())))
        .on_link_click(|url, event, _, cx| {
            if !event.is_right_click() && (url.starts_with("https://") || url.starts_with("http://")) {
                cx.open_url(url);
            }
        });
    let text = div().min_w_0().text_size(theme::READING).line_height(relative(theme::READING_LINES)).child(text);
    let text = match row.you {
        true => text.ml_auto().max_w(relative(0.82)).px(theme::BUBBLE_RADIUS).py(px(10.)).rounded(theme::BUBBLE_RADIUS).bg(theme.muted),
        false => text.w_full(),
    };
    // Who speaks shows in the shape. Screen readers get it in words, with the time.
    let said = div().id("said").role(Role::Group).aria_label(format!("{name}, {}", row.time));
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(said.w_full().max_w(theme::MEASURE).flex().pb(if last { px(6.) } else { px(0.) }).child(text))
        .into_any_element()
}

impl Render for Transcript {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = |text: String| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(theme::WIDE)
                .text_size(theme::BODY)
                .text_color(cx.theme().muted_foreground)
                .child(div().max_w(theme::NOTE_WIDTH).text_center().child(text))
                .into_any_element()
        };
        let empty = self.rows.is_empty();
        match &self.answer {
            None => return div().into_any_element(),
            Some(Err(e)) if empty => return note(format!("The conversation could not be read: {e}")),
            Some(Ok(())) if empty => return note("Nothing was said in this session yet.".into()),
            _ => {}
        }
        let (rows, agent, partial) = (self.rows.clone(), self.agent, self.newer);
        div()
            .relative()
            .size_full()
            .child(
                MessageScroller::new("conversation", self.scroller.clone(), move |ix, _, cx| match rows.get(ix) {
                    Some(_) => message(&rows, ix, agent, cx),
                    None => div().into_any_element(),
                })
                .jump_button(!partial)
                .with_jump_button_label("Go to the latest message")
                .with_jump_button_transition(Duration::ZERO)
                .with_list_style(StyleRefinement::default().px(px(28.)).py(px(28.)))
                .with_row_style(StyleRefinement::default().pb(theme::APART))
                .size_full(),
            )
            // Opened from a search: the end of the conversation is not loaded, so the kit's own button cannot reach it.
            .when(partial, |d| {
                d.child(
                    div().absolute().bottom(theme::NEAR).left_0().right_0().flex().justify_center().child(
                        Button::new("latest")
                            .outline()
                            .small()
                            .icon(IconName::ArrowDown)
                            .label("Go to the latest message")
                            .on_click(cx.listener(|this, _, _, cx| this.latest(cx))),
                    ),
                )
            })
            .into_any_element()
    }
}
