//! The end of an open conversation while its agent works: one quiet line with what it does, and the words it is writing.
//! The page of a session and that of a sub-agent have the same. Nothing moves by itself but the time.

use super::transcript::Transcript;
use super::{Shared, now, secret};
use crate::theme;
use agentmind_desktop::app::shown_path;
use agentmind_desktop::graph::Doing;
use agentmind_desktop::live::Live;
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::*;
use std::time::{Duration, Instant};

/// The least time between two pictures.
const PACE: Duration = Duration::from_millis(100);
/// How long the line stays after the turn, for the finished message to take its place.
const STAY: Duration = Duration::from_secs(3);
/// A message that came less than this before the end of the turn is the one the line would wait for.
const JUST: Duration = Duration::from_secs(2);

/// What is drawn, prepared in the background.
#[derive(Clone, Default, PartialEq)]
pub struct Picture {
    pub line: Option<SharedString>,
    asks: bool,
    thought: SharedString,
    /// As the bodies of messages are.
    pub words: Vec<SharedString>,
    since: Option<i64>,
    waited: i64,
}

impl Picture {
    pub fn of(live: Live) -> Self {
        Self {
            line: live.doing.as_ref().map(|doing| shown_path(&words::doing(doing)).into()),
            asks: live.doing == Some(Doing::Asks),
            thought: secret::markdown(&live.thought).into(),
            words: live.words.iter().map(|text| secret::markdown(text).into()).collect(),
            since: live.since,
            waited: live.waited,
        }
    }
}

/// The live part of one page. Dropping it ends the work for it.
pub struct Following {
    pub picture: Picture,
    /// The turn is over, and the line waits for its message since then.
    over: Option<(Instant, i64)>,
    /// When the conversation got its last message.
    came: Option<Instant>,
    /// Tells the words of the picture apart, also when some before them are gone. No message has such a key, not even one
    /// that is on its way.
    keys: Vec<i64>,
    last_key: i64,
    open: bool,
    scroll: ScrollHandle,
    _tasks: [Task<()>; 2],
}

impl Following {
    pub fn new(shared: &Shared, id: String, cx: &mut Context<Transcript>) -> Self {
        let backend = shared.backend.clone();
        let pictures = cx.spawn(async move |this, cx| {
            let (tell, told) = async_channel::unbounded();
            let _following = backend.follow(&id, move |live| drop(tell.try_send(live)));
            while let Ok(mut live) = told.recv().await {
                while let Ok(newer) = told.try_recv() {
                    live = newer;
                }
                let picture = cx.background_spawn(async move { Picture::of(live) }).await;
                if this.update(cx, |this, cx| this.live(picture, cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(PACE).await;
            }
        });
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.second(cx)).is_err() {
                    return;
                }
            }
        });
        Self { picture: Picture::default(), over: None, came: None, keys: Vec::new(), last_key: i64::MIN, open: false, scroll: ScrollHandle::new(), _tasks: [pictures, clock] }
    }

    /// One that nothing feeds.
    #[cfg(test)]
    pub fn fixed(live: Live) -> Self {
        let mut following = Self { picture: Picture::default(), over: None, came: None, keys: Vec::new(), last_key: i64::MIN, open: false, scroll: ScrollHandle::new(), _tasks: [Task::ready(()), Task::ready(())] };
        following.show(Picture::of(live));
        following
    }

    pub fn show(&mut self, mut new: Picture) {
        let (was, at_end) = (std::mem::take(&mut self.picture), (self.scroll.max_offset().y + self.scroll.offset().y).abs() < px(2.));
        let mut old: Vec<_> = was.words.iter().zip(std::mem::take(&mut self.keys)).collect();
        for words in &new.words {
            let key = old.iter().position(|(old, _)| has(words, old)).map(|ix| old.remove(ix).1);
            self.keys.push(key.unwrap_or_else(|| {
                self.last_key += 1;
                self.last_key
            }));
        }
        // Some agents write the last message a moment before their turn ends.
        let waits = was.line.is_some() && self.came.is_none_or(|came| came.elapsed() >= JUST);
        self.over = if new.line.is_some() { None } else { self.over.or_else(|| waits.then(|| (Instant::now(), now()))) };
        if self.over.is_some() {
            // The words may still change, and the line only waits.
            new = Picture { words: new.words, ..was };
        }
        self.picture = new;
        // The box goes on with the thought only for somebody who reads its end.
        if self.open && at_end {
            self.scroll.scroll_to_bottom();
        }
    }

    /// The message is here, so the line has nothing left to wait for.
    pub fn arrived(&mut self) {
        self.came = Some(Instant::now());
        self.settled();
    }

    fn settled(&mut self) {
        if self.over.take().is_some() {
            self.picture = Picture { words: std::mem::take(&mut self.picture.words), ..Picture::default() };
        }
    }

    /// Whether something is new after another second.
    pub fn second(&mut self) -> bool {
        if self.over.is_some_and(|(since, _)| since.elapsed() >= STAY) {
            self.settled();
            return true;
        }
        self.picture.line.is_some() && self.over.is_none() && !self.picture.asks
    }

    /// Whether there is anything to show, when the conversation ends with these messages of the agent.
    pub fn there(&self, said: &[&str]) -> bool {
        self.picture.line.is_some() || self.new_words(said).next().is_some()
    }

    /// The words that the conversation does not have yet, each with its key.
    pub fn new_words(&self, said: &[&str]) -> impl Iterator<Item = (i64, &SharedString)> {
        self.keys.iter().copied().zip(&self.picture.words).filter(|(_, words)| !said.iter().any(|body| has(body, words)))
    }

    /// The time it worked, without waiting for the person.
    fn time(&self) -> Option<String> {
        let end = self.over.map_or_else(now, |(_, at)| at);
        let seconds = end - self.picture.since? - self.picture.waited;
        (seconds > 0 && !self.picture.asks).then(|| words::lasts(seconds))
    }

    pub fn line(&self, view: &Entity<Transcript>, cx: &App) -> Option<Div> {
        let (line, quiet) = (self.picture.line.clone()?, cx.theme().muted_foreground);
        let opens = !self.picture.thought.is_empty();
        let chevron = opens.then(|| Icon::new(if self.open { IconName::ChevronDown } else { IconName::ChevronRight }).with_size(theme::BODY).flex_none());
        let time = self.time().map(|time| div().flex_none().font_features(theme::numbers()).child(format!("· {time}")));
        let words = h_flex().min_w_0().gap(theme::TIGHT).text_size(theme::BODY).text_color(quiet).child(secret::line("doing", &line, cx)).children(time).children(chevron);
        let row = div().w_full().flex().pb(theme::CLOSE);
        // Screen readers get it without the time, which would be read again each second.
        let row = if opens {
            let view = view.clone();
            let button = Button::new("doing").ghost().small().max_w_full().ml(-theme::CLOSE).px(theme::CLOSE).accessibility_label(line).aria_expanded(self.open);
            row.child(button.child(words).on_click(move |_, _, cx| view.update(cx, |this, cx| this.unfold_live(cx))))
        } else {
            row.child(div().id("doing").role(Role::Status).aria_label(line).min_w_0().child(words.h_6()))
        };
        let thought = (opens && self.open).then(|| {
            div().relative().w_full().h(theme::THOUGHT).mb(theme::CLOSE).rounded(theme::SURFACE_RADIUS).bg(cx.theme().muted).child(
                div()
                    .id("thought")
                    .size_full()
                    .px(theme::NEAR)
                    .py(theme::CLOSE)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .text_size(theme::BODY)
                    .text_color(quiet)
                    .line_height(relative(theme::READING_LINES))
                    .child(super::transcript::prose(TextView::markdown("thinking", self.picture.thought.clone()), None, view, cx)),
            )
            .child(Scrollbar::vertical(&self.scroll))
        });
        Some(div().w_full().child(row).children(thought))
    }

    pub fn unfold(&mut self) {
        self.open = !self.open;
        self.scroll.scroll_to_bottom();
    }
}

/// Whether a message holds these words, or an earlier piece of them: some agents write a message bit by bit.
fn has(body: &str, words: &str) -> bool {
    let start = words.char_indices().nth(20).map_or(words, |(end, _)| &words[..end]);
    body.contains(words) || body.rfind(start).is_some_and(|at| words.starts_with(&body[at..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn words_go_when_the_conversation_has_them() {
        let live = Following::fixed(Live { words: vec!["I look at the cart and the coupon.".into()], ..Live::default() });
        let new = |said: &[&str]| live.new_words(said).count();
        assert_eq!(new(&[]), 1);
        assert_eq!(new(&["I look at the shop."]), 1);
        assert_eq!(new(&["First.\n\nI look at the cart and the coupon."]), 0);
        assert_eq!(new(&["First.\n\nI look at the cart and"]), 0, "it is written bit by bit");
        assert!(live.there(&[]) && !live.there(&["I look at the cart and the coupon."]));
    }

    #[test]
    fn the_line_waits_for_the_message_and_its_time_stands_still() {
        let works = Live { doing: Some(Doing::Works), since: Some(now() - 100), waited: 40, ..Live::default() };
        let mut live = Following::fixed(works.clone());
        assert!(live.time() == Some("1 min".into()) && live.second());
        live.show(Picture::of(Live { doing: Some(Doing::Asks), ..works.clone() }));
        assert!(live.time().is_none() && !live.second(), "the person's time does not count");
        live.show(Picture::of(works));
        live.show(Picture::of(Live { words: vec!["Done.".into()], ..Live::default() }));
        assert!(live.there(&["Done."]) && !live.second());
        live.arrived();
        assert!(!live.there(&["Done."]) && live.there(&[]));
        live.show(Picture::default());
        assert!(!live.there(&[]));

        // Here the message comes first, and then the end of the turn.
        let mut live = Following::fixed(Live { doing: Some(Doing::Works), ..Live::default() });
        live.arrived();
        assert!(live.there(&[]));
        live.show(Picture::default());
        assert!(!live.there(&[]));
    }

    #[test]
    fn words_keep_their_key_while_they_grow_and_others_go() {
        let live = |words: &[&str]| Picture::of(Live { words: words.iter().map(|text| text.to_string()).collect(), ..Live::default() });
        let mut following = Following::fixed(Live { words: vec!["One.".into(), "Two".into()], ..Live::default() });
        let key = |n: i64| i64::MIN + n;
        assert_eq!(following.keys, [key(1), key(2)]);
        following.show(live(&["Two and more"]));
        assert_eq!(following.keys, [key(2)]);
        following.show(live(&["Two and more", "Three"]));
        assert_eq!(following.keys, [key(2), key(3)]);
        following.show(live(&[]));
        following.show(live(&["Two", "Two"]));
        assert_eq!(following.keys, [key(4), key(5)], "a message may still have the ones before");
    }
}
