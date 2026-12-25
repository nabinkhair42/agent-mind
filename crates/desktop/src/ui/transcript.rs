//! The conversation of one session, newest message at the bottom.

use super::{Shared, secret};
use crate::theme;
use agentmind_desktop::app::shown_path;
use agentmind_desktop::drafts::{Pending, plain};
use agentmind_desktop::graph::{Page, Place};
use agentmind_desktop::marks::Seen;
use agentmind_desktop::words;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Older messages are read when this many are left above the view.
const AHEAD: usize = 12;
/// An opened line of work names this many files; the rest are a number.
const NAMED: usize = 20;
/// The space above the first message and below the last.
const ENDS: Pixels = px(28.);
/// The question being read is the last one that starts in this first part of the view.
const READ_AT: f32 = 0.25;

/// Someone wants to see what became of a file the agent edited.
pub struct OpenFile(pub String);

/// Another question came into view.
pub struct Moved;

struct Row {
    key: i64,
    you: bool,
    time: String,
    body: SharedString,
    /// The agent's message as it was read, so after the secret filter. This is what Copy gives.
    copy: Option<SharedString>,
    /// What the agent did before this message.
    work: Option<Work>,
    /// The words that the person sent, to know them again.
    plain: Option<Arc<str>>,
}

/// What stands below the last message. It has the same height with and without a line, so nothing jumps.
#[derive(Default)]
struct Tail {
    /// The messages that the agent's own record does not show yet, and what is said about each.
    sent: Vec<(Row, String)>,
    /// "Working · 12 s".
    working: Option<String>,
}

struct Work {
    label: SharedString,
    /// Paths as the graph has them, and hashes with their messages.
    files: Vec<String>,
    commits: Vec<(String, String)>,
}

/// Where the conversation starts on the screen, and where each row on it does.
#[derive(Default)]
struct Drawn {
    start: Pixels,
    rows: Vec<(usize, Pixels)>,
    /// The question someone jumped to, and where it came to stand. It counts as the one in view until it moves,
    /// because the last ones cannot be scrolled to the top.
    jumped: Option<(i64, Option<Pixels>)>,
    seen: Seen,
}

impl Drawn {
    fn look(&mut self, rows: &[Row], end: Pixels, at_end: bool) -> Seen {
        let line = self.start + (end - self.start) * READ_AT;
        let first = if at_end { rows.len() } else { self.rows.iter().rfind(|(_, y)| *y <= line).map_or(0, |(ix, _)| ix + 1) };
        let place = |key: i64| self.rows.iter().find(|(ix, _)| rows.get(*ix).is_some_and(|row| row.key == key)).map(|(_, y)| *y - self.start);
        let mut now = rows[..first.min(rows.len())].iter().rfind(|row| row.you).map(|row| row.key);
        if let Some((key, stood)) = self.jumped {
            let stands = place(key);
            let moved = stood.is_some_and(|stood| stands.is_none_or(|stands| (stands - stood).abs() > px(1.)));
            self.jumped = (!moved).then_some((key, stood.or(stands)));
            now = if moved { now } else { Some(key) };
        }
        let next = rows[first.min(rows.len())..].iter().find(|row| row.you).map(|row| row.key);
        Seen { now, next, passed: now.is_some_and(|key| place(key).is_none_or(|y| y < px(0.))), end: at_end }
    }
}

pub struct Transcript {
    shared: Shared,
    session: Option<String>,
    agent: &'static str,
    /// Who wrote the prompts of a sub-agent. None for a session, where the person did.
    lead: Option<&'static str>,
    rows: Rc<Vec<Row>>,
    /// In the list it is one row more, behind the messages.
    tail: Rc<Tail>,
    pending: Vec<Pending>,
    /// The messages whose line of work is open.
    opened: Rc<HashSet<i64>>,
    older: bool,
    newer: bool,
    /// None until the first page of this session arrives.
    answer: Option<Result<(), String>>,
    scroller: Entity<MessageScrollerState>,
    drawn: Rc<RefCell<Drawn>>,
    task: Option<Task<()>>,
    /// New messages were announced while a page was being read.
    again: bool,
    _watch: Subscription,
}

impl EventEmitter<OpenFile> for Transcript {}
impl EventEmitter<Moved> for Transcript {}

impl Transcript {
    /// `side` is where a short conversation stands: at the bottom beside the composer, or at the top.
    pub fn new(shared: Shared, side: ListAlignment, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx).with_alignment(side));
        let watch = cx.observe(&scroller, |this, _, cx| {
            this.fill(cx);
            cx.notify();
        });
        Self {
            shared,
            session: None,
            agent: "Agent",
            lead: None,
            rows: Rc::default(),
            tail: Rc::default(),
            pending: Vec::new(),
            opened: Rc::default(),
            older: false,
            newer: false,
            answer: None,
            scroller,
            drawn: Rc::default(),
            task: None,
            again: false,
            _watch: watch,
        }
    }

    pub fn open(&mut self, session: String, agent: &'static str, message: Option<i64>, cx: &mut Context<Self>) {
        (self.session, self.agent) = (Some(session), agent);
        (self.rows, self.opened, self.answer, self.again) = (Rc::default(), Rc::default(), None, false);
        (self.older, self.newer) = (false, false);
        (self.tail, self.pending) = (Rc::default(), Vec::new());
        *self.drawn.borrow_mut() = Drawn::default();
        self.scroller.update(cx, |scroller, cx| scroller.reset(0, cx));
        self.read(message.map_or(Place::Latest, Place::Around), cx);
        cx.notify();
    }

    /// The conversation of an agent that `lead` started.
    pub fn open_agent(&mut self, id: String, agent: &'static str, lead: &'static str, cx: &mut Context<Self>) {
        self.open(id, agent, None, cx);
        self.lead = Some(lead);
    }

    /// Adds what was said since. A reader who is further up is not moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() {
            self.again = true;
        } else if !self.newer {
            self.read(self.rows.last().map_or(Place::Latest, |row| Place::After(row.key)), cx);
        }
    }

    /// The person's messages with their words. None while the end of the conversation is not loaded.
    pub fn asked(&self) -> Option<Vec<(i64, Arc<str>)>> {
        let whole = matches!(self.answer, Some(Ok(()))) && !self.newer;
        whole.then(|| self.rows.iter().filter_map(|row| Some((row.key, row.plain.clone()?))).collect())
    }

    /// What stands below the last message now.
    pub fn follow(&mut self, pending: Vec<Pending>, working: Option<String>, cx: &mut Context<Self>) {
        if self.pending == pending && self.tail.working == working {
            return;
        }
        let row = |p: &Pending| Row { key: p.key, you: true, time: "Now".into(), body: shown(&p.text), copy: None, work: None, plain: None };
        self.tail = Rc::new(Tail { sent: pending.iter().map(|p| (row(p), p.says.clone())).collect(), working });
        self.pending = pending;
        let last = self.rows.len();
        self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(last..last + 1, cx));
        cx.notify();
    }

    /// Goes to the last message, as after Enter.
    pub fn show_end(&mut self, cx: &mut Context<Self>) {
        self.drawn.borrow_mut().jumped = None;
        if self.newer {
            self.latest(cx);
        } else {
            self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        }
    }

    pub fn seen(&self) -> Seen {
        self.drawn.borrow().seen
    }

    /// Shows one message of this session, and reads around it only when it is not loaded.
    pub fn jump(&mut self, key: i64, cx: &mut Context<Self>) {
        self.drawn.borrow_mut().jumped = Some((key, None));
        match self.rows.iter().position(|row| row.key == key) {
            Some(ix) => self.scroller.update(cx, |scroller, cx| land(scroller, ix, cx)),
            None => self.read(Place::Around(key), cx),
        }
        cx.notify();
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
                    Err(e) => {
                        this.answer = Some(Err(e));
                        this.drawn.borrow_mut().jumped = None;
                    }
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
                scroller.reset(count + 1, cx);
                if let Place::Around(key) = place
                    && let Some(ix) = new.iter().position(|row| row.key == key)
                {
                    land(scroller, ix, cx);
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
                let end = new.len();
                new.extend(added);
                if count > 0 {
                    scroller.splice(end..end, count, cx);
                }
            }
        });
        self.rows = Rc::new(new);
    }

    fn unfold(&mut self, key: i64, cx: &mut Context<Self>) {
        let opened = Rc::make_mut(&mut self.opened);
        if !opened.remove(&key) {
            opened.insert(key);
        }
        if let Some(ix) = self.rows.iter().position(|row| row.key == key) {
            // At its end the list grows upward, which would take the line away from under the pointer.
            let drawn = self.drawn.borrow();
            let top = drawn.start + ENDS;
            let first = drawn.rows.iter().rfind(|(_, y)| *y <= top).map(|&(item_ix, y)| ListOffset { item_ix, offset_in_item: top - y });
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(ix..ix + 1, cx);
                first.map(|first| scroller.scroll_to_offset(first, cx));
            });
        }
        cx.notify();
    }

    fn latest(&mut self, cx: &mut Context<Self>) {
        self.read(Place::Latest, cx);
    }
}

/// Puts a message at the top of the view, with the space above it that the first one has.
fn land(scroller: &mut MessageScrollerState, item_ix: usize, cx: &mut Context<MessageScrollerState>) {
    // Less than nothing of the row is scrolled away. What shows above it is the space below the row before.
    let offset_in_item = if item_ix == 0 { px(0.) } else { -ENDS };
    scroller.scroll_to_offset(ListOffset { item_ix, offset_in_item }, cx);
}

type Rows = (Vec<Row>, bool, bool);

/// Runs in the background.
fn rows(page: Page) -> Rows {
    let row = |m: agentmind_desktop::graph::Message| {
        let you = m.who == "user";
        let copy = (!you).then(|| m.body.clone().into());
        let plain = you.then(|| plain(&m.body));
        let body = if you { shown(&m.body) } else { secret::markdown(&m.body).into() };
        let work = words::worked(m.after.filter(|_| !you), m.files.len(), m.commits.len()).map(|label| Work {
            label: label.into(),
            files: m.files,
            commits: m.commits.into_iter().map(|c| (c.hash, shown_path(&c.message))).collect(),
        });
        Row { key: m.key, you, time: words::clock(&m.at, &page.today), body, copy, work, plain }
    };
    (page.messages.into_iter().map(row).collect(), page.older, page.newer)
}

/// What a person wrote. They expect their own line breaks to stay; Markdown would join the lines.
fn shown(text: &str) -> SharedString {
    secret::markdown(&text.replace('\n', "  \n")).into()
}

/// What Copy gives below a message: only below an answer, which is the last thing the agent said before the person did.
fn copied(rows: &[Row], ix: usize) -> Option<&SharedString> {
    rows[ix].copy.as_ref().filter(|_| rows.get(ix + 1).is_none_or(|next| next.you))
}

/// The name of a file, and its folder.
fn in_folder(path: &str) -> (String, String) {
    path.rsplit_once('/').map_or((path.into(), String::new()), |(folder, name)| (name.into(), folder.into()))
}

/// "Worked for 4 min", which opens to the files and commits of that time.
fn work(key: i64, work: &Work, open: bool, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let (quiet, view, files_view) = (cx.theme().muted_foreground, view.clone(), view.clone());
    let line = v_flex().w_full().pb(theme::CLOSE).text_size(theme::BODY).text_color(quiet);
    if work.files.is_empty() && work.commits.is_empty() {
        return line.child(work.label.clone()).into_any_element();
    }
    let icon = if open { IconName::ChevronDown } else { IconName::ChevronRight };
    let button = Button::new(("work", key as u64))
        .ghost()
        .small()
        .ml(-theme::CLOSE)
        .px(theme::CLOSE)
        .accessibility_label(work.label.clone())
        .aria_expanded(open)
        .child(h_flex().gap(theme::TIGHT).text_size(theme::BODY).text_color(quiet).child(work.label.clone()).child(Icon::new(icon).with_size(theme::BODY)))
        .on_click(move |_, _, cx| view.update(cx, |this, cx| this.unfold(key, cx)));
    let row = |icon: Icon, first: AnyElement, second: AnyElement| {
        h_flex().w_full().min_w_0().gap(theme::CLOSE).child(icon.with_size(theme::SMALL_ICON).flex_none()).child(first).child(second)
    };
    let files = work.files.iter().take(NAMED).enumerate().map(|(ix, path)| {
        let ((name, folder), path, view) = (in_folder(&shown_path(path)), path.clone(), files_view.clone());
        let label = format!("Show the changes of {name}");
        let name = div().flex_none().max_w(relative(0.7)).text_color(cx.theme().foreground).child(secret::line("name", &name, cx));
        let folder = div().min_w_0().truncate().text_size(theme::SMALL).child(folder);
        Button::new(("file", ix))
            .ghost()
            .small()
            .max_w_full()
            .ml(-theme::CLOSE)
            .px(theme::CLOSE)
            .accessibility_label(label)
            .child(row(Icon::new(IconName::File), name.into_any_element(), folder.into_any_element()).text_size(theme::BODY).text_color(quiet))
            .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(OpenFile(path.clone()))))
    });
    let more = work.files.len().saturating_sub(NAMED);
    let commits = work.commits.iter().map(|(hash, message)| {
        let hash = div().flex_none().text_size(theme::SMALL).font_family(cx.theme().mono_font_family.clone()).child(hash.clone());
        let message = div().min_w_0().text_color(cx.theme().foreground).child(secret::line("commit", message, cx));
        row(Icon::new(assets::IconName::GitCommitHorizontal), message.into_any_element(), hash.into_any_element()).h(theme::WIDE)
    });
    line.items_start()
        .child(button)
        .when(open, |d| {
            let more = (more > 0).then(|| h_flex().pl(theme::SMALL_ICON + theme::CLOSE).child(format!("{} more", words::count(more, "file"))));
            d.child(v_flex().id(("done", key as u64)).w_full().items_start().pt(theme::TIGHT).children(files).children(more).children(commits))
        })
        .into_any_element()
}

/// The space between two messages, by whether the person wrote them.
fn between(first: bool, second: bool) -> Pixels {
    match (first, second) {
        (false, true) => theme::BEFORE_YOU,
        (true, false) => theme::AFTER_YOU,
        (false, false) => theme::WIDE,
        (true, true) => theme::CLOSE,
    }
}

/// The messages that are on their way, and one quiet line. When the record has them they stand where they stood, because
/// the line has its place also when it is empty.
fn tail(tail: &Tail, last: Option<bool>, agent: &'static str, view: &Entity<Transcript>, window: &Window, cx: &App) -> AnyElement {
    let quiet = cx.theme().muted_foreground;
    let line = |words: String, right: bool| {
        let line = div().id("said-now").role(Role::Status).max_w(theme::MEASURE).w_full().truncate().text_size(theme::SMALL).line_height(ENDS).text_color(quiet);
        h_flex().w_full().h(ENDS).justify_center().child(line.when(right, |d| d.text_right()).child(words))
    };
    // The last answer already has the room for its Copy button below it.
    let above = last.filter(|_| !tail.sent.is_empty()).map_or(px(0.), |you| between(you, true) - if you { px(0.) } else { theme::COPY });
    let count = tail.sent.len();
    let sent = tail.sent.iter().enumerate().map(|(ix, (row, says))| {
        let next = tail.sent.get(ix + 1).map(|(_, next)| next);
        // One line is enough for those that wait for the same.
        let says = says.clone();
        let own = (ix + 1 < count && !says.is_empty() && next != Some(&says)).then(|| line(says, true));
        let space = if ix + 1 < count { between(true, true) } else { px(0.) };
        let text = message(std::slice::from_ref(row), 0, (agent, None), &HashSet::new(), view, window, cx);
        v_flex().w_full().pb(space).child(div().w_full().opacity(0.65).child(text)).children(own)
    });
    let says = tail.sent.last().map(|(_, says)| says.clone()).filter(|says| !says.is_empty());
    let below = line(says.clone().or_else(|| tail.working.clone()).unwrap_or_default(), says.is_some());
    v_flex().w_full().pt(above).children(sent.collect::<Vec<_>>()).child(below).into_any_element()
}

/// `names` are the agent's, and that of who leads a sub-agent.
fn message(rows: &[Row], ix: usize, names: (&'static str, Option<&'static str>), opened: &HashSet<i64>, view: &Entity<Transcript>, window: &Window, cx: &App) -> AnyElement {
    let (row, theme, (agent, lead)) = (&rows[ix], cx.theme(), names);
    let last = ix + 1 == rows.len();
    // Room for Copy, which stands in the free space below every other answer.
    let below = rows.get(ix + 1).map_or(if row.you { px(0.) } else { theme::COPY }, |next| between(row.you, next.you));
    let name = if row.you { lead.unwrap_or("You") } else { agent };
    let text = TextView::markdown(("message", row.key as u64), row.body.clone())
        .plugin(secret::InMarkdown::Sentence)
        .plugin(secret::InMarkdown::InlineCode)
        .plugin(secret::InMarkdown::Block)
        .selectable(true)
        .style(
            TextViewStyle::default()
                .code_block(StyleRefinement::default().border_0().rounded(theme::SURFACE_RADIUS))
                // A table is its rows, with one hardly visible line between them.
                .table(StyleRefinement::default().border_0().rounded(px(0.)).bg(transparent_black()))
                .table_head(StyleRefinement::default().bg(transparent_black()).text_color(theme.foreground).font_weight(FontWeight::MEDIUM))
                .table_cell(StyleRefinement::default().border_color(transparent_black()).pl(px(0.)).pr(theme::APART).py(theme::CLOSE)),
        )
        .inline_code_style(
            StyleRefinement::default()
                .bg(theme.sidebar_accent)
                .rounded(px(5.))
                .px(theme::TIGHT)
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size),
        )
        // The language and Copy lie over the corner of the code under the pointer, and take no line of their own.
        .code_block_actions(|block, window, cx| {
            let keyboard = window.last_input_was_keyboard();
            // Out of the layout, because the kit paints a ground as large as this, also while nothing of it is seen.
            h_flex()
                .absolute()
                .top_0()
                .right_0()
                .whitespace_nowrap()
                .bg(cx.theme().muted)
                .pt(px(6.))
                .pl(theme::CLOSE)
                .gap(theme::TIGHT)
                .font_family(cx.theme().font_family.clone())
                .text_size(theme::SMALL)
                .line_height(theme::CODE_LINE)
                .text_color(cx.theme().muted_foreground)
                .when(!keyboard, |d| d.opacity(0.).group_hover("message", |d| d.opacity(1.)))
                .children(block.lang())
                .child(Clipboard::new("copy").value(block.code()).accessibility_label("Copy the code"))
        })
        // What an agent wrote must not make this computer fetch anything.
        .image_source(|_| ImageSource::Resource(Resource::Embedded("".into())))
        .on_link_click(|url, event, _, cx| {
            if !event.is_right_click() && (url.starts_with("https://") || url.starts_with("http://")) {
                cx.open_url(url);
            }
        });
    let text = div().min_w_0().text_size(theme::READING).line_height(relative(theme::READING_LINES)).child(text);
    let text = match row.you {
        // No person wrote this, so it is no blue bubble.
        true if lead.is_some() => v_flex()
            .w_full()
            .px(theme::APART)
            .py(theme::NEAR)
            .gap(theme::TIGHT)
            .rounded(theme::TRAY_RADIUS)
            .bg(theme.muted)
            .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(name))
            .child(text),
        true => text.ml_auto().max_w(relative(0.82)).px(theme::APART).py(px(10.)).rounded(theme::BUBBLE_RADIUS).bg(theme::bubble(theme)),
        false => text.w_full(),
    };
    let copy = copied(rows, ix).map(|text| {
        let button = Clipboard::new(("copy", row.key as u64)).value(text.clone()).tooltip("Copy").accessibility_label("Copy the answer");
        let button = div().child(button).when(!last && !window.last_input_was_keyboard(), |d| d.opacity(0.).group_hover("answer", |d| d.opacity(1.)));
        // One quiet line in the free space below the answer. The icon stands below the first letter of the text.
        h_flex().absolute().left(-theme::COPY_SIDE).bottom(below - theme::COPY).gap(theme::TIGHT).child(button)
    });
    // Who speaks shows in the shape. Screen readers get it in words, with the time.
    let said = div().id("said").group("message").role(Role::Group).aria_label(format!("{name}, {}", row.time));
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            v_flex()
                .group("answer")
                .relative()
                .w_full()
                .max_w(theme::MEASURE)
                .pb(below)
                .children(row.work.as_ref().map(|done| work(row.key, done, opened.contains(&row.key), view, cx)))
                .child(said.w_full().flex().child(text))
                .children(copy),
        )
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
            Some(Ok(())) if empty && self.tail.sent.is_empty() => return note(if self.lead.is_some() { "This agent has said nothing yet." } else { "Nothing was said in this session yet." }.into()),
            _ => {}
        }
        let (rows, opened, view, agent, partial) = (self.rows.clone(), self.opened.clone(), cx.entity(), self.agent, self.newer);
        // With only a part of the conversation, this is not its end.
        let (lead, end) = (self.lead, if partial { Rc::default() } else { self.tail.clone() });
        // The composer lies over the end of a session's conversation.
        let over = if lead.is_some() { px(0.) } else { theme::OVERLAP };
        self.drawn.borrow_mut().rows.clear();
        let (drawn, place, all) = (self.drawn.clone(), self.drawn.clone(), self.drawn.clone());
        let (seen_rows, scroller, this) = (self.rows.clone(), self.scroller.clone(), cx.entity());
        div()
            .relative()
            .size_full()
            .on_prepaint(move |bounds, _, _| place.borrow_mut().start = bounds.top())
            .child(
                MessageScroller::new("conversation", self.scroller.clone(), move |ix, window, cx| match rows.get(ix) {
                    Some(_) => {
                        let drawn = drawn.clone();
                        let row = div().child(message(&rows, ix, (agent, lead), &opened, &view, window, cx));
                        row.on_prepaint(move |bounds, _, _| drawn.borrow_mut().rows.push((ix, bounds.top()))).into_any_element()
                    }
                    None => tail(&end, rows.last().map(|row| row.you), agent, &view, window, cx),
                })
                .jump_button(!partial)
                .with_jump_button_label("Go to the latest message")
                .with_jump_button_transition(Duration::ZERO)
                .with_list_style(StyleRefinement::default().px(theme::BESIDE).pt(ENDS).pb(over))
                .with_row_style(StyleRefinement::default().pb(px(0.)))
                .with_jump_button_style(StyleRefinement::default().mb(over).border_0().bg(theme::composer(cx.theme())))
                .size_full(),
            )
            // After the rows, so it knows where they are now.
            .on_prepaint(move |bounds, _, cx| {
                let at_end = !partial && !scroller.read(cx).is_scrolled_up();
                let mut drawn = all.borrow_mut();
                let seen = drawn.look(&seen_rows, bounds.bottom(), at_end);
                if std::mem::replace(&mut drawn.seen, seen) != seen {
                    cx.defer(move |cx| this.update(cx, |_, cx| cx.emit(Moved)));
                }
            })
            // Someone jumped here: the end of the conversation is not loaded, so the kit's own button cannot reach it.
            .when(partial, |d| {
                let look = theme::composer(cx.theme());
                d.child(
                    div().absolute().bottom(theme::OVERLAP + theme::APART).left_0().right_0().flex().justify_center().child(
                        Button::new("latest")
                            .secondary()
                            .icon(IconName::ArrowDown)
                            .tooltip("Go to the latest message")
                            .accessibility_label("Go to the latest message")
                            .rounded_full()
                            .bg(look)
                            .on_click(cx.listener(|this, _, _, cx| this.latest(cx))),
                    ),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn the_question_in_view_is_known_from_where_the_rows_are() {
        // Two questions with two answers each.
        let row = |key: i64| Row { key, you: key % 3 == 0, time: String::new(), body: "".into(), copy: None, work: None, plain: None };
        let rows: Vec<Row> = (0..6).map(row).collect();
        let at = |ix: usize, y: f32| (ix, px(100. + y));
        let mut drawn = Drawn { start: px(100.), rows: vec![at(1, -50.), at(2, 200.), at(3, 300.), at(4, 380.)], ..Drawn::default() };
        let seen = |now, next, passed, end| Seen { now, next, passed, end };
        assert_eq!(drawn.look(&rows, px(500.), false), seen(Some(0), Some(3), true, false));
        // At its end the last question counts, wherever it is.
        assert_eq!(drawn.look(&rows, px(500.), true), seen(Some(3), None, false, true));

        // The one a person jumped to counts until it moves.
        drawn.jumped = Some((3, None));
        assert_eq!(drawn.look(&rows, px(500.), false).now, Some(3));
        assert_eq!(drawn.look(&rows, px(500.), false).now, Some(3));
        drawn.rows[2] = at(3, 290.);
        assert_eq!((drawn.look(&rows, px(500.), false).now, drawn.jumped), (Some(0), None));

        // Its page is still being read.
        drawn.jumped = Some((90, None));
        assert_eq!(drawn.look(&rows, px(500.), false).now, Some(90));
        assert_eq!(drawn.look(&[], px(500.), false).now, Some(90));
    }

    #[test]
    fn copy_gives_an_answer_as_it_is_shown() {
        use agentmind_desktop::graph::Message;
        let say = |(key, body): (usize, &str)| {
            let (who, at) = (if body.starts_with('Q') { "user" } else { "assistant" }, "2026-01-31 14:05".into());
            Message { key: key as i64, who: who.into(), body: body.into(), at, after: None, files: vec![], commits: vec![] }
        };
        let answer = "It costs **$5**.\n\nThe key is `[secret removed: Slack token]`.";
        let messages = ["Q1", "Let me look.", answer, "Q2", "Done."].into_iter().enumerate().map(say).collect();
        let (rows, ..) = rows(Page { messages, older: false, newer: false, today: "2026-01-31".into() });
        let copied: Vec<_> = (0..rows.len()).map(|ix| copied(&rows, ix).map(|text| text.as_str())).collect();
        assert_eq!(copied, [None, None, Some(answer), None, Some("Done.")]);
        // What is drawn has marks for the kit in it, which nobody wants to paste.
        assert_ne!(rows[2].body, answer);
    }
}
