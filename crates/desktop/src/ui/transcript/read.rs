//! Asks for the messages in the background, and gets them ready to draw.

use super::rows::{Row, Rows, What, renewed, rows, said};
use super::{AHEAD, Transcript, land};
use crate::ui::live::Following;
use agentmind_desktop::files::pictures;
use agentmind_desktop::graph::{Page, Place};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use std::collections::HashSet;
use std::rc::Rc;

/// The question being read is the last one that starts in this first part of the view.
pub(super) const READ_AT: f32 = 0.25;

/// The text of a row near the view, which the kit has read already when it comes on screen. A long one is read in the
/// background and has no height until then, which would throw the page to another place.
pub(super) struct Ready {
    pub(super) body: SharedString,
    pub(super) text: Entity<TextViewState>,
    /// Until it was read for the first time.
    _wait: Option<Subscription>,
}

impl Transcript {
    /// The task is dropped when another session opens, so a late page never lands in the wrong conversation.
    pub(super) fn read(&mut self, place: Place, cx: &mut Context<Self>) {
        let (Some(session), backend) = (self.session.clone(), self.shared.backend.clone()) else { return };
        self.task = Some(cx.spawn(async move |this, cx| {
            let (engine, id) = (backend.clone(), session.clone());
            let ((page, early), fixed) = cx
                .background_spawn(async move {
                    let (page, fixed) = (engine.messages(&id, place), engine.keeps_messages(&id));
                    let opened = matches!(place, Place::Latest | Place::Around(_));
                    let early = page.as_ref().ok().filter(|_| opened || id.contains(":@")).cloned();
                    ((page.map(|page| rows(page, &engine.skills())), early), fixed)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                (this.task, this.fixed) = (None, fixed);
                if let Some(page) = early {
                    this.add_work(session, page, cx);
                }
                match page {
                    Ok(rows) => this.add(place, rows, cx),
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

    /// Finds out which of these messages have steps to open, where that takes longer: on a teammate's computer, and in a
    /// transcript that an older AgentMind read. The conversation is there meanwhile.
    fn add_work(&self, session: String, page: Page, cx: &mut Context<Self>) {
        let (backend, id) = (self.shared.backend.clone(), session.clone());
        cx.spawn(async move |this, cx| {
            // A problem is told when somebody opens a line, and by the live part.
            let found = cx
                .background_spawn(async move {
                    let page = backend.late_work(&id, page).ok().flatten()?;
                    Some(rows(page, &backend.skills()).rows)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(rows) = found.filter(|_| this.session == Some(session)) {
                    this.renew(rows, cx);
                }
            });
        })
        .detach();
    }

    fn renew(&mut self, new: Vec<Row>, cx: &mut Context<Self>) {
        for new in new.chunk_by(|a, b| a.key == b.key) {
            let Some(from) = self.rows.iter().position(|row| row.key == new[0].key) else { continue };
            let end = from + self.rows[from..].iter().take_while(|row| row.key == new[0].key).count();
            let new = renewed(&self.rows[from..end], new.to_vec());
            // The text can be a newer one meanwhile.
            if self.rows[from..end] != new[..] && self.rows[end - 1].body == new[new.len() - 1].body {
                let count = new.len();
                let up = self.scroller.read(cx).is_scrolled_up();
                Rc::make_mut(&mut self.rows).splice(from..end, new);
                self.resize(from..end, count, up, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn add(&mut self, place: Place, Rows { rows: mut new, older, newer }: Rows, cx: &mut Context<Self>) {
        self.answer = Some(Ok(()));
        let words: Vec<(i64, SharedString)> = self
            .live
            .iter()
            .flat_map(|live| {
                live.new_words(&said(&self.rows)).map(|(key, words)| (key, words.clone())).collect::<Vec<_>>()
            })
            .collect();
        let held = self.held(cx);
        // The list may still be drawing with the old rows, so they are copied when they are shared.
        let mut kept = Rc::unwrap_or_clone(std::mem::take(&mut self.rows));
        if let Place::From(key) = place {
            let end = new.iter().take_while(|row| row.key == key).count();
            if end == 0 {
                // It is gone, because its transcript was rewritten.
                self.rows = Rc::new(kept);
                return self.read(Place::Latest, cx);
            }
            let from = kept.iter().position(|row| row.key == key).unwrap_or(kept.len());
            let last = renewed(&kept[from..], new.drain(..end).collect());
            if kept[from..] != last[..] {
                let (range, count) = (from..kept.len(), last.len());
                kept.splice(range.clone(), last);
                let up = self.scroller.read(cx).is_scrolled_up();
                self.resize(range, count, up, cx);
                self.live.iter_mut().for_each(Following::arrived);
            }
        }
        let count = new.len();
        if count > 0 && !matches!(place, Place::Before(_)) {
            self.live.iter_mut().for_each(Following::arrived);
        }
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
            Place::After(_) | Place::From(_) => {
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
        self.settle(cx);
        for (n, (key, words)) in words.iter().enumerate() {
            let waits = self
                .live
                .as_ref()
                .is_some_and(|live| live.new_words(&said(&self.rows)).any(|(still, _)| still == *key));
            // shortcut: words that became the end of a longer message move up by the height of the line above them, hold
            // them by their end when the list can do that.
            let Some(ix) = self
                .rows
                .iter()
                .rposition(|row| row.done.is_none() && !row.you && row.body.starts_with(&**words))
                .filter(|_| !waits)
            else {
                continue;
            };
            if let Some(text) = self.texts.remove(&(*key, 0)) {
                self.texts.entry(self.rows[ix].id()).or_insert(text);
            }
            // The message goes where its words were: the line and the thought above them are gone.
            if let Some(y) = held.filter(|_| n == 0) {
                let place = self.drawn.borrow().at(ix, y);
                self.scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(place, cx));
            }
        }
    }

    /// Where the live words stand, when somebody further up reads them: they begin in the view, or nothing else does. The
    /// list itself holds what stands at the top, or its end, but the steps above the words fold into one line.
    fn held(&self, cx: &App) -> Option<Pixels> {
        let drawn = self.drawn.borrow();
        let only = !drawn.rows.iter().any(|(_, y)| *y > drawn.start);
        drawn.words.filter(|y| self.lives && (only || *y >= drawn.start) && self.scroller.read(cx).is_scrolled_up())
    }

    /// Keeps the texts ready that are near the view, and lets go of all others.
    // shortcut: a jump of more than `AHEAD` rows can still meet a long text that was not read, prepare its place when that
    // is seen to matter.
    pub(super) fn prepare(&mut self, cx: &mut Context<Self>) {
        let (rows, top) = (self.rows.clone(), self.scroller.read(cx).logical_scroll_top().item_ix);
        let (first, last) =
            self.drawn.borrow().rows.iter().fold((top, top), |(first, last), (ix, _)| (first.min(*ix), last.max(*ix)));
        let near = first.saturating_sub(AHEAD).min(rows.len())..(last + 1 + AHEAD).min(rows.len());
        for row in rows[near.clone()].iter().filter(|row| row.pictures > 0) {
            self.rich.files.update(cx, |files, cx| files.prepare_sent(row.key, &self.shared.backend, cx));
        }
        let steps = self.live.as_ref().map(|live| live.steps(&said(&rows))).unwrap_or_default();
        for row in rows[near.clone()].iter().chain(&steps) {
            if let Some(What::Printed { pictures: Some((step, _)), .. }) = row.done.as_ref().map(|done| &done.what) {
                self.rich.files.update(cx, |files, cx| files.prepare_step(step, &self.shared.backend, cx));
            }
        }
        let mut wanted: Vec<_> =
            rows[near].iter().filter(|row| !row.body.is_empty()).map(|row| (row.id(), row.body.clone())).collect();
        wanted.extend(self.live.iter().flat_map(|live| {
            live.new_words(&said(&rows)).map(|(key, words)| ((key, 0), words.clone())).collect::<Vec<_>>()
        }));
        wanted.extend(steps.into_iter().filter(|row| !row.body.is_empty()).map(|row| (row.id(), row.body)));
        let ids: HashSet<_> = wanted.iter().map(|(id, _)| *id).collect();
        self.texts.retain(|id, _| ids.contains(id));
        for (id, body) in wanted {
            match self.texts.get_mut(&id) {
                Some(ready) if ready.body == body => {}
                Some(ready) => {
                    ready.text.update(cx, |text, cx| text.set_text(&body, cx));
                    ready.body = body;
                }
                None => {
                    for url in pictures(&body) {
                        self.rich.files.update(cx, |files, cx| files.prepare(url, cx));
                    }
                    let text = cx.new(|cx| TextViewState::markdown(&body, cx).hit_testable(true));
                    let wait = text
                        .read(cx)
                        .is_parsing()
                        .then(|| cx.observe(&text, move |this, text, cx| this.was_read(id, &text, cx)));
                    self.texts.insert(id, Ready { body, text, _wait: wait });
                }
            }
        }
    }

    /// The list may have measured the row above the view while its text had no height.
    fn was_read(&mut self, id: (i64, usize), text: &Entity<TextViewState>, cx: &mut Context<Self>) {
        let Some(ready) = self.texts.get_mut(&id).filter(|_| !text.read(cx).is_parsing()) else { return };
        ready._wait = None;
        self.measure(id, cx);
    }

    /// The same for the pictures in the texts and those of a message.
    pub(super) fn picture_was_read(&mut self, message: Option<i64>, cx: &mut Context<Self>) {
        if let Some(key) = message {
            return self.measure((key, 0), cx);
        }
        let with: Vec<_> =
            self.texts.iter().filter(|(_, ready)| ready.body.contains("![")).map(|(id, _)| *id).collect();
        with.into_iter().for_each(|id| self.measure(id, cx));
    }
}
