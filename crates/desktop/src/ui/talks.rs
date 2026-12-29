//! The tab "Talks": the exchanges of a session with other agent sessions, and one of them as a small conversation.

use super::links::Rich;
use super::parts::{self, Lit, Tone, sign};
use super::preview::here;
use super::transcript::{Transcript, prose};
use super::{Back, Down, Open, OpenSession, PAGE, PageDown, PageUp, Shared, Up, icons, now, scroll, secret};
use crate::changes_view::note;
use crate::theme;
use agentmind_desktop::app::{Done, Exchange, Party, Reply, Said, Talk, shown_path};
use agentmind_desktop::graph::Session;
use agentmind_desktop::{exchanges, talk, words};
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

/// How often one that goes on is read while somebody looks.
const LOOK: Duration = Duration::from_secs(2);
/// Of the commits and files of finished work.
const MOST: usize = 20;
const NEAR_END: Pixels = px(2.);

/// The page of the session shows this exchange, by its key.
pub struct ShowTalk(pub String);

pub struct Talks {
    shared: Shared,
    transcript: Entity<Transcript>,
    rich: Rich,
    session: Arc<Session>,
    /// None until they were read once.
    all: Option<Reply<Vec<Exchange>>>,
    /// By its key.
    open: Option<String>,
    talk: Option<Talk>,
    /// Something can be new.
    stale: bool,
    reading: Option<Task<()>>,
    /// What the person asked for did not work.
    failed: Option<String>,
    selected: usize,
    pointed: bool,
    focus: FocusHandle,
    list: UniformListScrollHandle,
    scroll: ScrollHandle,
}

impl EventEmitter<OpenSession> for Talks {}

impl Focusable for Talks {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Such as "Working". Its color means the same as everywhere.
fn tone(state: &str) -> Tone {
    match state {
        exchanges::WORKING => Tone::Busy,
        exchanges::ASKS => Tone::You,
        exchanges::ANSWERED | exchanges::DONE => Tone::Good,
        exchanges::FAILED => Tone::Bad,
        _ => Tone::Calm,
    }
}

impl Talks {
    pub fn new(shared: Shared, transcript: Entity<Transcript>, rich: Rich, cx: &mut Context<Self>) -> Self {
        Self {
            shared,
            transcript,
            rich,
            session: Arc::default(),
            all: None,
            open: None,
            talk: None,
            stale: false,
            reading: None,
            failed: None,
            selected: 0,
            pointed: false,
            focus: cx.focus_handle().tab_stop(true),
            list: UniformListScrollHandle::new(),
            scroll: ScrollHandle::new(),
        }
    }

    /// The page of the session is open. Only when the session did something is all of it read again without a look.
    pub fn show(&mut self, session: &Arc<Session>, cx: &mut Context<Self>) {
        let same = self.session == *session;
        if self.session.id != session.id {
            (self.all, self.open, self.talk, self.failed, self.selected) = (None, None, None, None, 0);
            (self.reading, self.list, self.scroll) = (None, UniformListScrollHandle::new(), ScrollHandle::new());
        }
        self.session = session.clone();
        if !same {
            self.stale = true;
            self.read(Duration::ZERO, cx);
        }
    }

    pub fn open(&mut self, key: String, cx: &mut Context<Self>) {
        let place = self.known().iter().position(|one| one.key == key);
        self.selected = place.unwrap_or(self.selected);
        (self.open, self.talk, self.failed) = (Some(key), None, None);
        self.scroll = ScrollHandle::new();
        self.scroll.scroll_to_bottom();
        // The one that runs reads the list alone.
        self.reading = None;
        self.read(Duration::ZERO, cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            (self.talk, self.failed) = (None, None);
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// None when there are none, so the session has no such tab.
    pub fn count(&self) -> Option<usize> {
        match self.all.as_ref()? {
            Ok(all) => Some(all.len()).filter(|count| *count > 0),
            Err(_) => Some(0),
        }
    }

    pub fn known(&self) -> &[Exchange] {
        self.all.as_ref().and_then(|all| all.as_deref().ok()).unwrap_or_default()
    }

    fn read(&mut self, wait: Duration, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return;
        }
        self.stale = false;
        let (backend, open) = (self.shared.backend.clone(), self.open.clone());
        let chat: Vec<_> = [&self.session.id].into_iter().chain(&self.session.earlier).cloned().collect();
        self.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let read = cx.background_spawn(async move {
                let talk = open.map(|key| backend.talk(&key)).transpose();
                let all = chat.iter().map(|id| backend.exchanges(id)).collect::<Reply<Vec<_>>>();
                (all.map(|all| exchanges::arrange(all.into_iter().flatten().collect())), talk)
            });
            let (all, talk) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                this.take(all, talk);
                if this.stale {
                    this.read(Duration::ZERO, cx);
                }
                cx.notify();
            });
        }));
    }

    fn take(&mut self, all: Reply<Vec<Exchange>>, talk: Reply<Option<Option<Talk>>>) {
        let chosen = self.known().get(self.selected).map(|one| one.key.clone());
        // What was read before stays when a later look fails.
        if all.is_ok() || self.known().is_empty() {
            self.all = Some(all);
        }
        let place = self.known().iter().position(|one| Some(&one.key) == chosen.as_ref());
        self.selected = place.unwrap_or(self.selected.min(self.known().len().saturating_sub(1)));
        match talk {
            Ok(Some(None)) => (self.open, self.talk) = (None, None),
            Ok(Some(Some(talk))) => {
                let at_end = self.scroll.offset().y - NEAR_END <= -self.scroll.max_offset().y;
                let long = |talk: &Talk| talk.one.said.len() + usize::from(talk.one.done.is_some());
                // Somebody who reads further up stays there.
                if at_end && self.talk.as_ref().is_none_or(|old| long(old) < long(&talk)) {
                    self.scroll.scroll_to_bottom();
                }
                if self.talk.replace(talk).is_none() {
                    self.failed = None;
                }
            }
            Ok(None) => {}
            Err(why) if self.talk.is_none() => self.failed = Some(why),
            Err(why) => eprintln!("agentmind: an exchange could not be read again: {why}"),
        }
    }

    fn act(
        &mut self,
        does: impl FnOnce(&agentmind_desktop::app::App) -> Reply<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let (backend, id) = (self.shared.backend.clone(), self.session.id.clone());
        self.failed = None;
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { does(&backend) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.session.id == id {
                    (this.failed, this.reading) = (done.err(), None);
                    this.read(Duration::ZERO, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ask_to_remove(&self, one: &Exchange, said: &Said, window: &mut Window, cx: &mut Context<Self>) {
        let (this, to, id) = (cx.weak_entity(), one.to(said).session.clone(), said.id);
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, to) = (this.clone(), to.clone());
            let about = "Its text is gone for good, and the other session never reads it.";
            parts::asking_to_lose(alert, "Remove this message?", about, "Remove", cx).on_ok(move |_, _, cx| {
                let to = to.clone();
                let _ = this.update(cx, |this, cx| this.act(move |backend| backend.remove_followup(&to, id), cx));
                true
            })
        });
    }

    fn ask_to_end(&self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (this, key) = (cx.weak_entity(), key.to_string());
        window.open_alert_dialog(cx, move |alert, _, cx| {
            let (this, key) = (this.clone(), key.clone());
            let about = "Neither session can write in it any more, and what still waits in it is removed. Work that runs goes on.";
            parts::asking_to_lose(alert, "End this exchange?", about, "End", cx).on_ok(move |_, _, cx| {
                let key = key.clone();
                let _ = this.update(cx, |this, cx| this.act(move |backend| backend.end_exchange(&key), cx));
                true
            })
        });
    }

    /// Its name here, its sign, and its device where the two sessions have different ones.
    fn face(
        &self,
        one: &Exchange,
        party: &Party,
    ) -> (SharedString, Option<agentmind_desktop::graph::Agent>, Option<Div>) {
        let session = exchanges::known(&self.shared.sessions.borrow(), party);
        let title = session.as_ref().map_or(&party.title, |session| &session.title).clone().into();
        let device = (one.began.computer != one.other.computer).then(|| {
            let name = party.computer.clone().unwrap_or_else(|| here(&self.shared));
            let icon = icons::computer(party.computer.is_none()).with_size(px(13.)).flex_none();
            h_flex().min_w_0().gap(theme::TIGHT).child(icon).child(div().min_w_0().truncate().child(name))
        });
        (title, session.and_then(|session| session.agent).or(party.agent), device)
    }

    fn row(&self, ix: usize, lit: Lit, cx: &mut Context<Self>) -> Option<AnyElement> {
        let one = self.known().get(ix)?;
        let (title, agent, device) = self.face(one, exchanges::other(one, &self.session));
        let theme = cx.theme();
        let (quiet, state) = (theme.muted_foreground, exchanges::state(one).to_string());
        let (began, last, ago) =
            (exchanges::began(one, &self.session), exchanges::last(one), words::ago(one.last_at, now()));
        let last = shown_path(&last);
        let label = format!("{began} {title}, {state}, {ago}, {last}");
        let chosen = ix == self.selected;
        let ring = if chosen && lit == Lit::Ringed { theme.ring } else { transparent_black() };
        let small = |text: String| div().flex_none().text_size(theme::SMALL).text_color(quiet).child(text);
        let above = h_flex()
            .gap(theme::TIGHT)
            .child(div().flex_none().text_color(quiet).child(began))
            .child(div().min_w_0().child(secret::line("title", &title, cx)))
            .child(div().flex_1())
            .children(
                device.map(|device| device.flex_none().max_w(relative(0.4)).text_size(theme::SMALL).text_color(quiet)),
            )
            .child(small(ago).pl(theme::TIGHT).font_features(theme::numbers()));
        let below = h_flex()
            .gap(theme::CLOSE)
            .text_size(theme::SMALL)
            .text_color(quiet)
            .child(sign(tone(&state), cx))
            .child(div().flex_none().text_color(tone(&state).color(theme)).child(state))
            .child(div().min_w_0().child(secret::line("last", &last, cx)));
        let row = h_flex()
            .id(("talk", ix))
            .test_support()
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(chosen)
            .when(chosen, |d| d.aria_active_descendant())
            .w_full()
            .h_full()
            .px(px(10.))
            .gap(theme::PALETTE_ICON_GAP)
            .rounded(theme::ROW_RADIUS)
            .border_1()
            .border_color(ring)
            .when(chosen && lit != Lit::No, |d| d.bg(theme.sidebar_accent))
            .text_size(theme::BODY)
            .line_height(theme::CODE_LINE)
            .cursor_pointer()
            .child(icons::mark(agent, cx))
            .child(v_flex().flex_1().min_w_0().child(above).child(below));
        let row = row
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != ix || !this.pointed {
                    (this.selected, this.pointed) = (ix, true);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.press(ix, window, cx)));
        Some(div().w_full().h(theme::FINISHED_ROW).px(theme::ROW_SIDE).child(row).into_any_element())
    }

    fn press(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.known().get(ix).map(|one| one.key.clone()) {
            self.selected = ix;
            self.open(key, cx);
            self.focus.focus(window, cx);
        }
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected.checked_add_signed(step).filter(|ix| *ix < self.known().len()) {
            self.selected = ix;
            self.list.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn text(&self, id: String, text: &str, cx: &App) -> Div {
        let body = SharedString::from(secret::markdown(text));
        let view = TextView::markdown(ElementId::from(id), body.clone());
        let text = prose(view, (&body, None), &self.transcript, &self.rich, None, cx);
        div().min_w_0().w_full().text_size(theme::BODY).line_height(relative(theme::READING_LINES)).child(text)
    }

    /// `ix` is the place of its time, and `more` stands at the end of the line above the words.
    fn said(&self, talk: &Talk, party: &Party, ix: usize, more: Div, words: Div, cx: &App) -> Div {
        let at = talk.times.get(ix).map_or("", String::as_str);
        let own = self.session.is(&party.session);
        let (title, agent, _) = self.face(&talk.one, party);
        let quiet = cx.theme().muted_foreground;
        let moment = SharedString::from(words::moment(at));
        let time = div()
            .id("at")
            .flex_none()
            .font_features(theme::numbers())
            .child(words::clock(at, &talk.today))
            .tooltip(move |window, cx| Tooltip::new(moment.clone()).build(window, cx));
        let name = if own { "This session".into() } else { title };
        let head = h_flex()
            .gap(theme::CLOSE)
            .text_size(theme::SMALL)
            .text_color(quiet)
            .child(icons::mark(agent, cx))
            .child(div().min_w_0().child(secret::line("who", &name, cx)))
            .child(time)
            .child(more.flex_none());
        let body = v_flex().w_full().gap(theme::TIGHT).child(head).child(words);
        // No person wrote it, so it is no blue bubble.
        let body = body.when(own, |d| {
            d.max_w(relative(0.88))
                .ml_auto()
                .px(theme::NEAR)
                .py(theme::CLOSE)
                .rounded(theme::TRAY_RADIUS)
                .bg(cx.theme().muted)
        });
        div().flex().w_full().child(body)
    }

    fn message(&self, talk: &Talk, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let (one, said) = (&talk.one, &talk.one.said[ix]);
        let how = exchanges::how(said);
        let remove = said.queued.then(|| {
            let (one, said) = (one.clone(), said.clone());
            let button = parts::small(parts::quiet("remove", "Remove")).text_color(cx.theme().muted_foreground);
            button.on_click(cx.listener(move |this, _, window, cx| this.ask_to_remove(&one, &said, window, cx)))
        });
        let color =
            if said.state == exchanges::FAILED { theme::danger(cx.theme()) } else { cx.theme().muted_foreground };
        let more = h_flex().gap(theme::CLOSE).text_color(color).children(how).children(remove);
        let words = if said.words.is_empty() {
            let none = "Its words are not here yet, or the conversation that has them is gone.";
            div().text_size(theme::BODY).text_color(cx.theme().muted_foreground).child(none)
        } else {
            self.text(format!("said-{}", said.id), &said.words, cx)
        };
        let party = if said.first { &one.began } else { &one.other };
        div().id(("message", said.id as u64)).w_full().child(self.said(talk, party, ix, more, words, cx))
    }

    fn done(&self, talk: &Talk, done: &Done, cx: &App) -> Stateful<Div> {
        let quiet = cx.theme().muted_foreground;
        let list = |name: &str, icon: assets::IconName, all: &[String]| {
            let rows = all.iter().take(MOST).map(|what| {
                h_flex()
                    .gap(theme::CLOSE)
                    .child(Icon::new(icon).with_size(theme::SMALL_ICON).flex_none().text_color(quiet))
                    .child(div().min_w_0().child(secret::line("what", &shown_path(what), cx)))
            });
            let more = all.len().saturating_sub(MOST);
            let more = (more > 0).then(|| div().text_color(quiet).child(format!("and {} more", words::number(more))));
            let head = div().text_size(theme::SMALL).text_color(quiet).child(words::count(all.len(), name));
            (!all.is_empty()).then(|| {
                v_flex().pt(theme::CLOSE).gap(px(2.)).text_size(theme::BODY).child(head).children(rows).children(more)
            })
        };
        let said = (!done.said.is_empty()).then(|| self.text(format!("done-{}", talk.one.key), &done.said, cx));
        let words = v_flex()
            .w_full()
            .children(said)
            .children(list("commit", assets::IconName::GitCommitHorizontal, &done.commits))
            .children(list("file", assets::IconName::File, &done.files));
        let more = div().child("Its last answer");
        let ix = talk.one.said.len();
        div().id("done").w_full().child(self.said(talk, &talk.one.other, ix, more, words, cx))
    }

    fn one(&self, key: &str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let found = self.talk.as_ref();
        let Some(one) = found.map(|talk| &talk.one).or(self.known().iter().find(|one| one.key == key)) else {
            return note(None, "This exchange is being read.", cx).into_any_element();
        };
        let quiet = cx.theme().muted_foreground;
        let (state, why) = (exchanges::state(one).to_string(), exchanges::why(one));
        let party = exchanges::other(one, &self.session);
        let (title, _, _) = self.face(one, party);
        let there = exchanges::known(&self.shared.sessions.borrow(), party).map(|session| session.id.clone());
        let go = there.map(|id| {
            let icon = Icon::new(assets::IconName::ArrowUpRight);
            parts::icon("to-other", icon, "Open the other session")
                .size(theme::SMALL_BUTTON)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenSession { id: id.clone(), hit: None })))
        });
        let mark = |cx: &App| h_flex().gap(theme::CLOSE).child(sign(tone(&state), cx)).child(state.clone());
        let end = h_flex().gap(theme::CLOSE).text_size(theme::SMALL).text_color(quiet).child(mark(cx)).children(go);
        let back = parts::back("Back to the talks", cx.listener(|this, _, window, cx| this.close(window, cx)));
        let name = format!("{} {title}", exchanges::began(one, &self.session));
        let head = parts::opened(back, &name, one.id.clone(), None, end, cx);
        let messages = found.map(|talk| {
            // What AgentMind tells the other agent of the end stands below as what it is.
            let said = (0..one.said.len()).filter(|ix| !one.said[*ix].end).collect::<Vec<_>>();
            let said = said.into_iter().map(|ix| self.message(talk, ix, cx)).collect::<Vec<_>>();
            let done = talk.one.done.as_ref().map(|done| self.done(talk, done, cx));
            said.into_iter().chain(done).collect::<Vec<_>>()
        });
        let line = |words: String, color: Hsla| {
            div().text_size(theme::SMALL).text_color(color).child(secret::whole("why", &shown_path(&words), cx))
        };
        let says = (!why.is_empty()).then(|| line(why, tone(&state).color(cx.theme())));
        let state = v_flex().id("state").role(Role::Status).gap(theme::TIGHT).children(says);
        let state = state.children(found.and_then(exchanges::older).map(|words| line(words, quiet)));
        let failed = self
            .failed
            .clone()
            .map(|why| div().id("not-done").role(Role::Alert).child(line(why, theme::danger(cx.theme()))));
        let list = v_flex().id("said").size_full().overflow_y_scroll().track_scroll(&self.scroll);
        let list = list
            .p(theme::APART)
            .gap(theme::APART)
            .children(messages.into_iter().flatten())
            .child(state)
            .children(failed);
        let foot = one.open.then(|| {
            let key = one.key.clone();
            let end = parts::small(parts::normal("end", "End"))
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_end(&key, window, cx)));
            h_flex()
                .flex_none()
                .w_full()
                .min_h(theme::PANEL_HEADER)
                .px(theme::APART)
                .gap(theme::CLOSE)
                .border_t_1()
                .border_color(cx.theme().border)
                .text_size(theme::SMALL)
                .text_color(quiet)
                .child(div().flex_1().min_w_0().child("Only the two sessions write here."))
                .child(end)
        });
        v_flex()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Back, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                scroll(&this.scroll, -PAGE);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                scroll(&this.scroll, PAGE);
                cx.notify();
            }))
            .child(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(parts::fades(&self.scroll, cx.theme().title_bar, px(0.)))
                    .child(Scrollbar::vertical(&self.scroll)),
            )
            .children(foot)
            .children(parts::ringed(&self.focus, window, cx))
            .into_any_element()
    }
}

impl Render for Talks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only a page that is seen is drawn, so it looks only then.
        if self.known().iter().any(exchanges::goes_on) || self.talk.as_ref().is_some_and(|talk| talk.one.open) {
            self.read(LOOK, cx);
        }
        if let Some(key) = self.open.clone() {
            return self.one(&key, window, cx);
        }
        let page = v_flex().id("talks").key_context("Cards").track_focus(&self.focus).size_full();
        let empty = match &self.all {
            None => Some(note(None, "What it says to other sessions is being read.", cx)),
            Some(Err(why)) => Some(note(Some("This cannot be read"), shown_path(why), cx)),
            Some(Ok(all)) if all.is_empty() => {
                Some(note(Some("No talks"), "Questions and work between this session and others stand here.", cx))
            }
            Some(Ok(_)) => None,
        };
        if let Some(empty) = empty {
            return page.child(empty).into_any_element();
        }
        let lit = Lit::of(&self.focus, self.pointed, window);
        let rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|ix| this.row(ix, lit, cx)).collect::<Vec<_>>()
        });
        let list =
            uniform_list("rows", self.known().len(), rows).track_scroll(&self.list).size_full().py(theme::ROW_SIDE);
        page.role(Role::List)
            .aria_label("Talks")
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.press(this.selected, window, cx)))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.pointed = false;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(parts::fades(&self.list, cx.theme().title_bar, px(0.)))
                    .child(Scrollbar::vertical(&self.list)),
            )
            .into_any_element()
    }
}

/// The exchange that a step in a conversation is about: its key, and the other session.
pub fn of_step(view: &Entity<Transcript>, step: &talk::Talk, cx: &App) -> Option<(String, Party)> {
    let talks = view.read(cx).talks.as_ref()?.read(cx);
    let one = exchanges::of_step(talks.known(), &talks.session, step)?;
    Some((one.key.clone(), exchanges::other(one, &talks.session).clone()))
}

/// The same for a message of another session. `at` is the key of the message.
pub fn of_message(
    view: &Entity<Transcript>,
    number: Option<&str>,
    by: Option<&str>,
    at: i64,
    cx: &App,
) -> Option<Button> {
    let talks = view.read(cx).talks.as_ref()?.read(cx);
    let one = exchanges::numbered(talks.known(), number?, by.filter(|by| !by.is_empty()))?;
    Some(button(view, one.key.clone(), format!("talk-{at}"), cx))
}

/// `id` is the only one of its kind in the conversation.
pub fn button(view: &Entity<Transcript>, key: String, id: String, cx: &App) -> Button {
    let view = view.clone();
    let icon = Icon::new(assets::IconName::ArrowLeftRight)
        .with_size(theme::SMALL_ICON)
        .text_color(cx.theme().muted_foreground);
    parts::untold(ElementId::from(id), icon.clone(), "Show in Talks")
        .size(theme::WIDE)
        .icon(icon)
        .tooltip("Show in Talks")
        .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(ShowTalk(key.clone()))))
}

#[cfg(test)]
mod tests;
