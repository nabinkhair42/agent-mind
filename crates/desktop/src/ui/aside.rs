//! The tab "Side chat": questions beside a session, which a copy of it answers. They stay in memory only.

use super::composer::chooser::{
    Before, Chooser, Target, add_button, boxed, page, paste_tile, pictures_row, quote_row, with_before, with_list,
};
use super::composer::{field, problem, send_button, tipped, writing};
use super::links::Rich;
use super::small::Small;
use super::transcript::{Transcript, prose};
use super::{OpenSkill, PAGE, PageDown, PageUp, Shared, StopEditing, icons, parts, scroll, secret};
use crate::changes_view::note;
use crate::theme;
use agentmind_desktop::app::{Reply, from_computer};
use agentmind_desktop::drafts::{ASIDE, Mentioned, whole};
use agentmind_desktop::graph::Session;
use agentmind_desktop::{aside, pictures, words};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How far from its end a page still counts as being there.
const NEAR_END: Pixels = px(2.);

enum Answer {
    /// With the local time, as `2026-01-31 14:05`.
    Said(String, String),
    Failed(String),
    Stopped,
}

struct Exchange {
    /// With the lines that name its pictures.
    asked: String,
    /// The answer of the session that it is about.
    quote: Option<String>,
    named: Vec<Mentioned>,
    /// None while it is being answered.
    answer: Option<Answer>,
}

/// It ends the copy when it is dropped.
struct Running {
    stop: Arc<AtomicBool>,
    since: Instant,
    _tasks: [Task<()>; 2],
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What was asked beside one session. Its draft is among the drafts, under the id of the session and `ASIDE`.
#[derive(Default)]
struct Thread {
    all: Vec<Exchange>,
    running: Option<Running>,
}

/// By session, for every page and window.
#[derive(Default)]
struct Threads(HashMap<String, Entity<Thread>>);

impl Global for Threads {}

/// Nothing is kept for sessions that the person deleted.
pub fn forget(ids: &[String], cx: &mut App) {
    cx.default_global::<Threads>().0.retain(|id, _| !ids.contains(id));
}

impl Exchange {
    /// As it goes to the copy.
    fn whole(&self) -> String {
        self.quote.as_ref().map_or_else(|| self.asked.clone(), |quote| aside::about(quote, &self.asked))
    }
}

impl Thread {
    /// The question goes out with those that were answered before it. `ask` can take minutes.
    fn ask(
        &mut self,
        question: &str,
        quote: Option<String>,
        named: Vec<Mentioned>,
        ask: impl FnOnce(String, &AtomicBool) -> Reply<(String, String)> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let now = Exchange { asked: pictures::cleaned(question), quote, named, answer: None };
        let earlier: Vec<_> = self
            .all
            .iter()
            .filter_map(|one| match &one.answer {
                Some(Answer::Said(said, _)) => Some((one.whole(), said.as_str())),
                _ => None,
            })
            .collect();
        let whole = aside::with_earlier(earlier.iter().map(|(asked, said)| (asked.as_str(), *said)), &now.whole());
        self.all.push(now);
        let stop = Arc::new(AtomicBool::new(false));
        let (tell, told) = async_channel::bounded(1);
        let stopped = stop.clone();
        // A thread of its own, because the few of the app are for what is over soon.
        std::thread::spawn(move || drop(tell.try_send(ask(whole, &stopped))));
        let hears = cx.spawn(async move |this, cx| {
            let Ok(answer) = told.recv().await else { return };
            let _ = this.update(cx, |this, cx| {
                this.end(answer.map_or_else(Answer::Failed, |(said, at)| Answer::Said(said, at)), cx);
            });
        });
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        self.running = Some(Running { stop, since: Instant::now(), _tasks: [hears, clock] });
        cx.notify();
    }

    fn end(&mut self, answer: Answer, cx: &mut Context<Self>) {
        if self.running.take().is_some()
            && let Some(last) = self.all.last_mut()
        {
            last.answer = Some(answer);
            cx.notify();
        }
    }
}

pub enum Does {
    /// The person wants this answer in the prompt box.
    Add(String),
    /// Back to the prompt box.
    Leaves,
}

pub struct Aside {
    shared: Shared,
    /// Opens the sessions that an answer names.
    transcript: Entity<Transcript>,
    rich: Rich,
    session: Arc<Session>,
    thread: Entity<Thread>,
    input: Entity<TextareaState>,
    chooser: Entity<Chooser>,
    /// Of what was asked.
    small: Entity<Small>,
    /// While there is no box.
    focus: FocusHandle,
    ringed: bool,
    scroll: ScrollHandle,
    /// How many questions there were, and whether the last one was answered.
    seen: (usize, bool),
    /// The answer of the session that the next question is about.
    quote: Option<String>,
    _watch: [Subscription; 4],
    _thread: Subscription,
}

impl EventEmitter<Does> for Aside {}
impl EventEmitter<OpenSkill> for Aside {}

impl Aside {
    pub fn new(
        shared: Shared,
        transcript: Entity<Transcript>,
        rich: Rich,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Ask on the side").submit_on_enter(true)
        });
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &input, window, cx));
        chooser.update(cx, |chooser, _| chooser.aside = true);
        let small = cx.new(|_| Small::new(shared.backend.clone()));
        let watch = [
            cx.subscribe(&chooser, |_, _, open: &OpenSkill, cx| cx.emit(open.clone())),
            cx.observe(&small, |_, _, cx| cx.notify()),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    // None while an earlier question stands there unchanged.
                    if let Some(draft) = this.chooser.update(cx, |chooser, cx| chooser.typed(cx)) {
                        this.shared.drafts().write(&this.key(), draft);
                        this.shared.save_drafts(cx);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                _ => {}
            }),
            cx.on_focus(&input.focus_handle(cx), window, |this, window, cx| {
                this.ringed = window.last_input_was_keyboard();
                cx.notify();
            }),
        ];
        let thread = cx.new(|_| Thread::default());
        Self {
            shared,
            transcript,
            rich,
            session: Arc::default(),
            _thread: cx.observe(&thread, Self::follow),
            thread,
            input,
            chooser,
            small,
            focus: cx.focus_handle(),
            ringed: false,
            scroll: ScrollHandle::new(),
            seen: (0, false),
            quote: None,
            _watch: watch,
        }
    }

    pub fn show(&mut self, session: &Arc<Session>, window: &mut Window, cx: &mut Context<Self>) {
        let other = self.session.id != session.id;
        self.session = session.clone();
        self.chooser.update(cx, |chooser, cx| {
            chooser.wish = Some(session.id.clone() + ASIDE);
            chooser.aim(Some(Target::session(session)), window, cx);
        });
        if other {
            let known = cx.default_global::<Threads>().0.get(&session.id).cloned();
            let thread = known.unwrap_or_else(|| cx.new(|_| Thread::default()));
            cx.default_global::<Threads>().0.insert(session.id.clone(), thread.clone());
            self._thread = cx.observe(&thread, Self::follow);
            self.seen = seen(thread.read(cx));
            // Also what was still being copied when the person left the session.
            let draft = self.shared.drafts().text(&self.key()).to_string();
            self.write(&draft, window, cx);
            self.thread = thread;
            self.quote = None;
            self.show_small(cx);
            self.scroll = ScrollHandle::new();
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Another session goes on with the work, and what was asked beside this one goes along.
    pub fn go_on(&self, session: &str, cx: &mut Context<Self>) {
        let threads = &mut cx.default_global::<Threads>().0;
        threads.remove(&self.session.id);
        threads.entry(session.into()).or_insert(self.thread.clone());
        let mut drafts = self.shared.drafts();
        let draft = drafts.text(&self.key()).to_string();
        drafts.write(&self.key(), String::new());
        drafts.write(&(session.to_string() + ASIDE), draft);
    }

    fn key(&self) -> String {
        self.session.id.clone() + ASIDE
    }

    fn follow(&mut self, thread: Entity<Thread>, cx: &mut Context<Self>) {
        let now = seen(thread.read(cx));
        if now != self.seen {
            let at_end = self.scroll.offset().y - NEAR_END <= -self.scroll.max_offset().y;
            match now {
                (_, false) => self.scroll.scroll_to_bottom(),
                // A long answer is read from its question on. Somebody who reads further up stays there.
                (count, true) if at_end => self.scroll.scroll_to_top_of_item(count.saturating_sub(1)),
                _ => {}
            }
            self.seen = now;
            self.show_small(cx);
        }
        cx.notify();
    }

    fn show_small(&self, cx: &mut Context<Self>) {
        let asked: Vec<_> = self.thread.read(cx).all.iter().map(|one| one.asked.clone()).collect();
        self.small.update(cx, |small, cx| small.show(asked.iter().map(String::as_str), cx));
    }

    /// Its pictures stand above the words.
    fn write(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (words, end) = self.chooser.update(cx, |chooser, cx| chooser.show(text, cx));
        self.input.update(cx, |input, cx| {
            input.set_value(words, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    /// Above the box, in place of the one before. What was typed stays.
    pub fn quote(&mut self, answer: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.quote = Some(answer.to_string());
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn take_quote_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quote = None;
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chooser = self.chooser.read(cx);
        let (text, named) = (chooser.whole(cx).trim().to_string(), chooser.named(cx));
        if !text.is_empty() && !chooser.adding() && self.thread.read(cx).running.is_none() {
            self.chooser.update(cx, |chooser, cx| chooser.settle(cx));
            self.write("", window, cx);
            self.shared.drafts().write(&self.key(), String::new());
            self.shared.save_drafts(cx);
            let quote = self.quote.take();
            self.ask(&text, quote, named, window, cx);
        }
    }

    /// While another one is being answered, it waits in the box.
    pub fn ask(
        &mut self,
        question: &str,
        quote: Option<String>,
        named: Vec<Mentioned>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if question.is_empty() || !aside::answers(&self.session) {
            return;
        }
        if self.thread.read(cx).running.is_some() {
            self.quote = quote.or(self.quote.take());
            let draft = [self.shared.drafts().text(&self.key()).trim_end(), question].join("\n");
            let draft = draft.trim_start().to_string();
            self.write(&draft, window, cx);
            self.shared.drafts().write(&self.key(), draft);
            return self.shared.save_drafts(cx);
        }
        let (backend, session) = (self.shared.backend.clone(), self.session.id.clone());
        let known = named.clone();
        let ask = move |asked: String, stop: &AtomicBool| {
            let asked = whole(&asked, &known, |id| backend.mention(id, from_computer(&session).is_none()))?;
            backend.ask_aside(&session, &asked, stop)
        };
        self.thread.update(cx, |thread, cx| thread.ask(question, quote, named, ask, cx));
    }

    fn ask_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.thread.update(cx, |thread, _| thread.all.pop());
        last.into_iter().for_each(|last| self.ask(&last.asked, last.quote, last.named, window, cx));
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.thread.update(cx, |thread, cx| {
            (thread.running, thread.all) = (None, Vec::new());
            cx.notify();
        });
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn text(&self, id: (&'static str, usize), text: &str, cx: &App) -> Div {
        let body = SharedString::from(secret::markdown(text));
        let view = TextView::markdown(id, body.clone());
        div().min_w_0().text_size(theme::BODY).line_height(relative(theme::READING_LINES)).child(prose(
            view,
            (&body, None),
            &self.transcript,
            &self.rich,
            None,
            cx,
        ))
    }

    fn exchange(&self, ix: usize, last: bool, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().muted_foreground;
        let thread = self.thread.read(cx);
        let one = &thread.all[ix];
        let (said, pasted) = pictures::pastes(&pictures::taken(&one.asked).0);
        let pasted = pasted.iter().enumerate().map(|(nr, paste)| {
            let this = cx.entity();
            let tile = paste_tile(paste, cx, move |open, cx| this.update(cx, |_, cx| cx.emit(open.clone())));
            h_flex().id(ElementId::from(format!("pasted-{ix}-{nr}"))).w_full().justify_end().child(tile)
        });
        let pasted: Vec<_> = pasted.collect();
        let small = self.small.read(cx).row(&one.asked, cx).map(|small| h_flex().w_full().justify_end().child(small));
        let quote = one.quote.as_deref().map(|quote| {
            h_flex().w_full().justify_end().child(div().w(relative(0.82)).child(quote_row(
                ("quoted", ix),
                quote,
                None,
                cx,
            )))
        });
        let question = self
            .text(("aside-asked", ix), &said, cx)
            .ml_auto()
            .max_w(relative(0.82))
            .px(theme::NEAR)
            .py(theme::CLOSE)
            .rounded(theme::BUBBLE_RADIUS)
            .bg(theme::bubble(cx.theme()));
        let failed = |why: String, color: Hsla, cx: &Context<Self>| {
            let again = last.then(|| {
                parts::small(parts::normal("ask-again", "Ask again"))
                    .on_click(cx.listener(|this, _, window, cx| this.ask_again(window, cx)))
            });
            let why = div().id("not-answered").role(Role::Status).text_size(theme::BODY).text_color(color).child(why);
            v_flex().items_start().gap(theme::CLOSE).child(why).children(again)
        };
        let answer = match &one.answer {
            None => {
                let since = thread.running.as_ref().map_or(0, |running| running.since.elapsed().as_secs() as i64);
                let time = (since > 0).then(|| format!("· {}", words::took(Some(since * 1000))));
                let mark = div().flex_none().pr(theme::TIGHT).child(icons::works(theme::SMALL_ICON, cx.theme().link));
                h_flex().child(
                    h_flex()
                        .id("answering")
                        .role(Role::Status)
                        .aria_label("Answering")
                        .gap(theme::TIGHT)
                        .text_size(theme::BODY)
                        .text_color(quiet)
                        .child(mark)
                        .child("Answering")
                        .children(time.map(|time| div().font_features(theme::numbers()).child(time))),
                )
            }
            Some(Answer::Failed(why)) => failed(words::plainly(why), theme::danger(cx.theme()), cx),
            Some(Answer::Stopped) => failed("You stopped it.".into(), quiet, cx),
            Some(Answer::Said(said, at)) => {
                let (moment, words) = (SharedString::from(words::moment(at)), said.clone());
                let time = div()
                    .id(("aside-at", ix))
                    .ml_auto()
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .font_features(theme::numbers())
                    .child(at.split_once(' ').map_or(String::new(), |(_, time)| time.into()))
                    .tooltip(move |window, cx| Tooltip::new(moment.clone()).build(window, cx));
                let copy = Clipboard::new(("aside-copy", ix)).value(said.clone());
                let add = parts::small(parts::quiet(("aside-add", ix), "Add to message"))
                    .text_color(quiet)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Does::Add(words.clone()))));
                let below = h_flex()
                    .w_full()
                    .gap(theme::TIGHT)
                    .child(
                        div().ml(-theme::COPY_SIDE).child(copy.tooltip("Copy").accessibility_label("Copy the answer")),
                    )
                    .child(add)
                    .child(time);
                let said = self.text(("aside-said", ix), said, cx).id(("aside-answer", ix)).test_support();
                v_flex().gap(theme::TIGHT).child(said.group("message").w_full()).child(below)
            }
        };
        v_flex()
            .flex_none()
            .w_full()
            .max_w(theme::MEASURE)
            .mx_auto()
            .gap(theme::NEAR)
            .children(quote)
            .children(small)
            .children(pasted)
            .children((!said.trim().is_empty()).then(|| h_flex().w_full().child(question)))
            .child(answer.w_full())
    }

    fn write_box(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let thread = self.thread.read(cx);
        let runs = thread.running.is_some();
        let chooser = self.chooser.read(cx);
        let (ready, note) = (!chooser.whole(cx).trim().is_empty() && !chooser.adding(), chooser.note(cx));
        let label = if runs { "Stop the answer" } else { "Ask on the side" };
        let send = send_button(label, runs || ready, cx)
            .when(runs, |b| b.icon(Icon::empty().path("stop.svg")))
            .on_click(cx.listener(move |this, _, window, cx| {
                if runs {
                    this.thread.update(cx, |thread, cx| thread.end(Answer::Stopped, cx));
                } else {
                    this.send(window, cx);
                }
            }));
        let text = writing(&self.input, &self.chooser, true).aria_label("Ask on the side");
        let ringed = self.ringed && self.input.focus_handle(cx).is_focused(window);
        let add = add_button(&self.chooser, true, cx);
        // The same as in the prompt box, without the model, the mode and the ring.
        let below = h_flex()
            .w_full()
            .pt(theme::ROW_SIDE)
            .min_h(theme::SEND + theme::ROW_SIDE)
            .gap(theme::CLOSE)
            .child(add)
            .child(div().flex_1())
            .child(tipped(label, send));
        let quote = self.quote.as_deref().map(|quote| {
            let out = Button::new("take-quote-out")
                .ghost()
                .xsmall()
                .icon(IconName::Close)
                .tooltip("Remove the answer")
                .accessibility_label("Remove the answer")
                .on_click(cx.listener(|this, _, window, cx| this.take_quote_out(window, cx)));
            div().w_full().px(theme::ROW_SIDE).pt(theme::TIGHT).pb(theme::CLOSE).child(quote_row(
                "quote",
                quote,
                Some(out),
                cx,
            ))
        });
        let field = boxed(&self.chooser, true, field(ringed, cx).mx_auto(), cx)
            .children(quote)
            .children(pictures_row(&self.chooser, true, window, cx))
            .child(text)
            .child(below);
        let asked = thread.all.iter().map(|one| one.asked.clone()).collect();
        let field = with_before(&self.chooser, Some((Before::Asked(asked), self.key())), field);
        // Why something was not added.
        let note = note.map(|why| problem(why.to_string(), cx));
        let whole = div().flex_none().w_full().p(theme::NEAR).pt(theme::TIGHT);
        whole.children(note).child(with_list(&self.chooser, field))
    }
}

fn seen(thread: &Thread) -> (usize, bool) {
    (thread.all.len(), thread.all.last().is_some_and(|last| last.answer.is_some()))
}

impl Focusable for Aside {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if aside::answers(&self.session) { self.input.focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Render for Aside {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let refused = aside::refused(&self.session);
        let page = page(&self.chooser, refused.is_none(), v_flex())
            .size_full()
            // Escape is the key of that context.
            .key_context("Editing")
            .on_action(cx.listener(|_, _: &StopEditing, _, cx| cx.emit(Does::Leaves)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                scroll(&this.scroll, -PAGE);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                scroll(&this.scroll, PAGE);
                cx.notify();
            }));
        if let Some(why) = refused {
            let instead = format!("{why}. {}", aside::instead(&self.session));
            return page.track_focus(&self.focus).child(note(None, instead, cx));
        }
        let count = self.thread.read(cx).all.len();
        let above = if count == 0 {
            let there = words::computer(&self.session)
                .map_or(String::new(), |name| format!(" on {name}, and the skills are those of {name}"));
            let about = format!(
                "A copy of the session answers and changes nothing, also with a skill. The session hears nothing. Each question costs credit{there}."
            );
            note(Some("Ask on the side"), about, cx)
        } else {
            let mut all = (0..count).map(|ix| self.exchange(ix, ix + 1 == count, cx)).collect::<Vec<_>>();
            // Not in the box, which has only the `+` and send, as the prompt box.
            let clear = parts::small(parts::danger("clear-aside", "Clear", cx))
                .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx)));
            all.push(h_flex().flex_none().w_full().max_w(theme::MEASURE).mx_auto().justify_end().child(clear));
            let list = v_flex().id("aside").size_full().overflow_y_scroll().track_scroll(&self.scroll);
            div()
                .relative()
                .size_full()
                .child(list.p(theme::APART).gap(theme::WIDE).children(all))
                .child(parts::fades(&self.scroll, cx.theme().title_bar, px(0.)))
                .child(Scrollbar::vertical(&self.scroll))
        };
        page.child(div().flex_1().min_h_0().child(above)).child(self.write_box(window, cx))
    }
}

#[cfg(test)]
mod tests;
