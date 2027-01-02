use super::{Composer, Did, small_button};
use crate::ui::transcript::OfTold;
use crate::ui::{Shared, now, parts};
use agentmind_desktop::app::{Choice, Followup, from_computer, is_elsewhere};
use agentmind_desktop::drafts::{Edit, Mentioned, Next, whole};
use agentmind_desktop::graph::Session;
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::words::Notice;
use agentmind_desktop::{queue, task, wishes, words};
use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A second press of Enter within this time after the one that queued a message is a double press.
const DOUBLE: Duration = Duration::from_millis(500);

/// How often a follow-up is held while somebody edits it. It ends by itself after 30 seconds.
const HOLD: Duration = Duration::from_secs(10);

/// Stands for "Continue here" and the way back in `Composer::pressed`.
pub(super) const COMES: i64 = i64::MIN;

impl Composer {
    pub(super) fn can_come(&self) -> bool {
        self.session.as_ref().is_some_and(|session| keeper::can(session, Turn::Open).come.yes())
    }

    /// With the message that failed because the session is open somewhere else: it waits from then on.
    pub(super) fn come_button(&self, name: &'static str, failed: Option<i64>, cx: &mut Context<Self>) -> AnyElement {
        let runs = self.runs(failed.unwrap_or(COMES));
        parts::starts(small_button(name, "Continue here", cx), IconName::LogIn, runs)
            .disabled(self.is_busy() && !runs)
            .on_click(cx.listener(move |this, _, window, cx| this.come(failed, window, cx)))
            .into_any_element()
    }

    /// One with a negative number is from this window, and was for another account.
    pub(super) fn come(&mut self, failed: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let agent = self.session.as_ref().and_then(|session| session.agent);
        let ours = failed.filter(|nr| *nr < 0);
        let account = ours.zip(agent).and_then(|(nr, agent)| self.shared.drafts().for_account(&id, nr, agent));
        let ours = ours.filter(|_| account.is_some()); // One for another provider stays on the tray.
        let (backend, to) = (self.shared.backend.clone(), id.clone());
        // All that failed for the same reason wait from then on.
        let refused = |f: &&Followup| f.id > 0 && f.failed.as_deref().is_some_and(is_elsewhere);
        let again: Vec<_> = self.queue.iter().filter(|_| failed.is_some()).filter(refused).map(|f| f.id).collect();
        let ask = move || {
            let choice = account.as_ref().map(|(another, _)| another.choice()).unwrap_or_default();
            let account =
                account.as_ref().map(|(another, words)| (another.account.as_deref(), words.as_str(), &choice));
            backend.continue_here(&to, account)?;
            again.into_iter().try_for_each(|nr| backend.send_again(&to, nr))
        };
        let done = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(nr) = ours {
                this.shared.drafts().take_failed(&id, nr);
                this.shared.save_drafts(cx);
            }
        };
        self.hand_over("It cannot go on here.", window, cx, ask, done, |_| {});
        self.pressed = failed.unwrap_or(COMES);
    }

    pub(super) fn stay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.hand_over("It still waits.", window, cx, move || backend.stay_there(&id), |_, _, _| {}, |_| {});
        self.pressed = COMES;
    }

    /// Not here: into the program that has the session open, with the login and the mode that it has there.
    pub(super) fn send_there(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if followup < 0 {
            let mut drafts = self.shared.drafts();
            let Some((another, text, named)) = drafts.take_failed(&id, followup) else { return };
            let box_text = drafts.text(&id).to_string();
            drafts.leave(&id, text, named, false, Choice { mode: None, ..another.picked.choice() }, now());
            drafts.write(&id, box_text);
            drop(drafts);
            cx.emit(Did::Left);
            return self.bring(id, window, cx);
        }
        let backend = self.shared.backend.clone();
        let ask = move || backend.send_there(&id, followup);
        self.hand_over("Your follow-up was not queued.", window, cx, ask, |_, _, _| {}, |_| {});
        self.pressed = followup;
    }

    pub(super) fn edited(&self) -> Option<i64> {
        self.shared.drafts().edits.get(&self.session.as_ref()?.id).map(|edit| edit.followup)
    }

    /// Nobody may take the follow-up that is being edited, nor one behind it.
    pub(super) fn hold(&mut self, cx: &mut Context<Self>) {
        let Some((id, followup)) = self.id().zip(self.edited()) else {
            self.holding = Task::ready(());
            return;
        };
        let backend = self.shared.backend.clone();
        self.holding = cx.spawn(async move |_, cx| {
            loop {
                let (backend, id) = (backend.clone(), id.clone());
                // When it cannot be held it can go out meanwhile, and then the box says so.
                let _ = cx.background_spawn(async move { backend.hold_followup(&id, followup, true) }).await;
                cx.background_executor().timer(HOLD).await;
            }
        });
    }

    pub(super) fn start_editing(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if self.edited() == Some(followup) {
            return self.focus(window, cx);
        }
        let Some(text) = self.queue.iter().find(|f| f.id == followup && f.editable).map(|f| f.text.clone()) else {
            return;
        };
        {
            let mut drafts = self.shared.drafts();
            if let Some(edit) = drafts.edits.get(&id).filter(|edit| edit.changed()) {
                let now = edit.now.clone();
                drafts.remark(&id, now, "Save or cancel your change first.");
                return cx.notify();
            }
            let was = drafts.sentence(&text);
            drafts.edits.insert(id.clone(), Edit { followup, whole: text, now: was.clone(), was });
            drafts.forgive(&id);
        }
        self.hold(cx);
        self.fill(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let edit = {
            let mut drafts = self.shared.drafts();
            drafts.forgive(&id);
            drafts.edits.remove(&id)
        };
        if let Some(edit) = edit {
            let backend = self.shared.backend.clone();
            cx.background_spawn(async move { backend.hold_followup(&id, edit.followup, false) }).detach();
        }
        self.hold(cx);
        self.fill(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// Into the queue, or into the running turn where the agent can take it. `other` is the key that does not do what Enter
    /// does.
    pub(super) fn send(&mut self, other: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask_aside(window, cx) {
            return;
        }
        let text = self.chooser.read(cx).whole(cx);
        let Some(id) = self.id().filter(|_| self.open() && !text.trim().is_empty() && !self.chooser.read(cx).adding())
        else {
            return;
        };
        // The tray says so already.
        if task::too_long(&text).is_some() {
            return;
        }
        self.chooser.update(cx, |chooser, cx| chooser.settle(cx));
        if let Some(words) = wishes::asked(&text).map(String::from) {
            return self.wish(id, text, words, window, cx);
        }
        let named = self.chooser.read(cx).named(cx);
        let edit = self.shared.drafts().edits.get(&id).cloned();
        if let Some(edit) = edit {
            if text == edit.was {
                return self.stop_editing(window, cx);
            }
            return self.reword(id, Edit { now: text, ..edit }, named, window, cx);
        }
        // Behind a text that starts another agent all others are for that one.
        let starts = self.shared.drafts().starting(&id).is_some();
        let joins = other != self.shared.layout.get().enter_joins;
        if let Some(other) = self.other().filter(|_| !starts) {
            // The tray says why, in place of what went wrong before, and the text stays.
            if self.cannot().is_some_and(|(_, sure)| sure) {
                self.shared.drafts().forgive(&id);
                return self.ask_other(cx);
            }
            if self.session.as_ref().is_some_and(|session| words::at_work(session).is_some()) {
                self.shared.drafts().forgive(&id);
                return cx.notify();
            }
            self.shared.drafts().write(&id, String::new());
            return self.begin(other, text, named, window, cx);
        }
        if !starts && self.unusable().is_some() {
            // It says so above the text. It can be there again since the agent was asked.
            self.shared.drafts().forgive(&id);
            self.ask_models(cx);
            return self.ask_modes(cx);
        }
        let choice = match starts {
            true => Choice::default(),
            false => Choice { mode: self.mode().map(|mode| mode.id), ..self.picked().unwrap_or_default().choice() },
        };
        let mode = self.mode_now();
        let into = |s: &Arc<Session>| {
            keeper::can(s, Turn::Open).now.yes()
                && queue::joins_turn(s.agent, &text)
                && task::joins(s, &choice, mode.as_deref())
        };
        let now = joins && !starts && self.session.as_ref().is_some_and(into);
        self.leave(id, Next { text, named, now, choice }, window, cx);
    }

    pub(super) fn leave(&mut self, id: String, next: Next, window: &mut Window, cx: &mut Context<Self>) {
        let Next { text, named, now: at_once, choice } = next;
        self.left_at = (!at_once).then(Instant::now);
        self.shared.drafts().leave(&id, text, named, at_once, choice, now());
        self.fill(window, cx);
        self.shared.save_drafts(cx);
        cx.emit(Did::Left);
        cx.notify();
        self.bring(id, window, cx);
    }

    fn bring(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let (shared, page) = (self.shared.clone(), cx.weak_entity());
        cx.spawn_in(window, async move |_, cx| bring(&shared, &id, &page, cx).await).detach();
    }

    /// Enter. In an empty box (and the key of Send now the same), where a message waits only because the agent works, it is Send now for that message, once for
    /// each press: not for the press that queued it, and not while the key is held.
    pub(super) fn pressed_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chooser.read(cx).whole(cx).trim().is_empty() {
            return self.send(false, window, cx);
        }
        self.send_waiting(window, cx);
    }

    fn send_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let double = self.left_at.is_some_and(|at| at.elapsed() < DOUBLE);
        if self.enter_held || double || self.is_busy() {
            return;
        }
        if let Some(next) = self.enter_target() {
            self.send_now(next, window, cx);
        }
    }

    /// The message that Enter sends from an empty box: the last that the person wrote, when the running turn takes it and
    /// nothing but the work of the agent holds it back.
    pub(super) fn enter_target(&self) -> Option<i64> {
        let mode = self.mode_now();
        let goes: Vec<_> = self.queue.iter().map(|f| self.goes_with(f, mode.as_deref())).collect();
        self.enter_row(&goes).map(|ix| self.queue[ix].id)
    }

    pub(super) fn enter_row(&self, goes: &[Option<Result<(), Notice>>]) -> Option<usize> {
        self.session.as_ref().filter(|s| words::waits_on_work(s) && self.edited().is_none())?;
        let own = self.other().is_none() && self.starting().is_none();
        let theirs = |f: &Followup| f.from.is_none() && f.by.is_none() && f.failed.is_none() && !f.sending;
        own.then(|| self.queue.iter().zip(goes).rposition(|(f, goes)| theirs(f) && matches!(goes, Some(Ok(())))))
            .flatten()
    }

    /// The key of Send now, whichever the person chose. Where nothing can go into a turn it does what Enter does.
    pub(super) fn pressed_send_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let takes = self.session.as_ref().is_some_and(|session| keeper::can(session, Turn::Open).now.yes());
        let asking = self.question.read(cx).asking().cloned();
        if let Some(asking) = asking.filter(|asking| asking.read(cx).is_written(window, cx)) {
            asking.update(cx, |asking, cx| asking.next(window, cx));
        } else if takes && self.edited().is_none() {
            self.send_other(window, cx);
        } else if self.input.focus_handle(cx).is_focused(window) {
            self.send(false, window, cx);
        } else {
            cx.propagate();
        }
    }

    /// The other way than Enter, and from an empty box the follow-up that Enter would send goes now.
    fn send_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chooser.read(cx).whole(cx).trim().is_empty() {
            return self.send(true, window, cx);
        }
        self.send_waiting(window, cx);
    }

    /// The box goes back to the draft at once, and when the new words are refused, to them.
    fn reword(&mut self, id: String, edit: Edit, named: Vec<Mentioned>, window: &mut Window, cx: &mut Context<Self>) {
        self.shared.drafts().edits.remove(&id);
        self.hold(cx);
        self.fill(window, cx);
        if let Some(shown) = self.all.iter_mut().find(|f| f.id == edit.followup) {
            shown.text = edit.now.clone();
        }
        cx.emit(Did::Read);
        let backend = self.shared.backend.clone();
        let to = id.clone();
        let new = edit.now.clone();
        let back = edit.clone();
        let ask = move || {
            backend.reword(
                &to,
                edit.followup,
                &edit.whole,
                &whole(&new, &named, |id| backend.mention(id, from_computer(&to).is_none()))?,
            )?;
            // Without this answer it ends a little later.
            let _ = backend.hold_followup(&to, edit.followup, false);
            Ok(())
        };
        let refused = move |shared: &Shared| {
            let mut drafts = shared.drafts();
            let another = drafts.edits.contains_key(&id);
            if another {
                drafts.give_back(&id, &back.now);
            } else {
                drafts.edits.insert(id.clone(), back);
                drafts.is_about_box(&id);
            }
        };
        self.hand_over("Your change was not saved.", window, cx, ask, |_, _, _| {}, refused);
    }

    pub(super) fn send_again(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        if followup < 0 {
            let failed = self.shared.drafts().take_failed(&id, followup);
            let Some((another, text, named)) = failed else { return };
            let own = self.session.as_ref().is_some_and(|s| another.is_of(s));
            let mut drafts = self.shared.drafts();
            if !own && drafts.starting(&id).is_none() {
                drop(drafts);
                return self.begin(another, text, named, window, cx);
            }
            // That agent has the conversation by now, or gets it soon.
            let box_text = drafts.text(&id).to_string();
            let choice =
                if own && drafts.starting(&id).is_none() { another.picked.choice() } else { Choice::default() };
            drafts.leave(&id, text, named, false, choice, now());
            drafts.write(&id, box_text);
            drop(drafts);
            cx.emit(Did::Left);
            return self.bring(id, window, cx);
        }
        let backend = self.shared.backend.clone();
        self.hand_over(
            "Your follow-up was not queued.",
            window,
            cx,
            move || backend.send_again(&id, followup),
            |_, _, _| {},
            |_| {},
        );
        self.pressed = followup;
    }

    /// Only a click of the person opens it, and the keyboard begins on Cancel.
    pub(super) fn ask_to_trust(&self, followup: i64, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (this, backend) = (cx.weak_entity(), self.shared.backend.clone());
        let about = words::trusting(&folder);
        parts::asking("Trust this folder?", about, "Trust and send").open(window, cx, move |window, cx| {
            let (backend, folder, this) = (backend.clone(), folder.clone(), this.clone());
            let trusted = cx.background_spawn(async move { backend.trust_folder(&folder) });
            window.spawn(cx, async move |cx| {
                trusted.await?;
                let _ = this.update_in(cx, |this, window, cx| this.send_again(followup, window, cx));
                Ok(())
            })
        });
    }

    pub(super) fn send_now(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.hand_over(
            "It waits, because it could not be sent now.",
            window,
            cx,
            move || backend.send_now(&id, followup),
            |_, _, _| {},
            |_| {},
        );
        self.pressed = followup;
    }

    /// After "Stop and send": before every other one that waits, with its own choice, and the pause of that stop ends
    /// as after any message that the person sends. Those behind it keep their order.
    pub(super) fn send_first(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        // One that is being sent stays before it, so nothing goes twice.
        let first = self.queue.first().map(|f| f.id).filter(|first| *first != followup);
        let backend = self.shared.backend.clone();
        let ask = move || {
            if first.is_some() {
                backend.move_followup(&id, followup, first)?;
            }
            backend.go_on(&id)
        };
        self.hand_over("It waits, because it could not go first.", window, cx, ask, |_, _, _| {}, |_| {});
        self.pressed = followup;
    }

    /// Lets a queue go on that stopped with its agent.
    pub(super) fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.id() else { return };
        let backend = self.shared.backend.clone();
        self.hand_over("Your follow-ups still wait.", window, cx, move || backend.go_on(&id), |_, _, _| {}, |_| {});
        self.pressed = 0;
    }

    /// What the person chose in the line of a message that another agent sent. Such a message is in no queue of theirs,
    /// so its line offers what its row on the tray would have (issue 118).
    pub fn of_told(&mut self, of: &OfTold, window: &mut Window, cx: &mut Context<Self>) {
        match *of {
            OfTold::Again(id) => self.send_again(id, window, cx),
            OfTold::Remove(id) => self.ask_to_remove(id, window, cx),
        }
    }

    pub(super) fn ask_to_remove(&self, followup: i64, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let about = "Its text and pictures are gone for good.";
        parts::asking_to_lose("Remove this follow-up?", about, "Remove follow-up").open(
            window,
            cx,
            move |window, cx| {
                this.update(cx, |this, cx| this.remove(followup, window, cx)).unwrap_or_else(|_| Task::ready(Ok(())))
            },
        );
    }

    fn remove(&mut self, followup: i64, window: &mut Window, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let Some(id) = self.id() else { return Task::ready(Ok(())) };
        if followup < 0 {
            self.shared.drafts().take_failed(&id, followup);
            self.shared.save_drafts(cx);
            cx.emit(Did::Read);
            return Task::ready(Ok(()));
        }
        let (backend, to) = (self.shared.backend.clone(), id.clone());
        let removing = cx.background_spawn(async move { backend.remove_followup(&to, followup) });
        cx.spawn_in(window, async move |this, cx| {
            let done = removing.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Also after a refusal: the queue on the screen can be out of date.
                cx.emit(Did::Sent);
                if done.is_err() {
                    return;
                }
                this.shared.drafts().forget(&id, followup);
                if this.id().as_ref() != Some(&id) {
                    return;
                }
                this.all.retain(|f| f.id != followup);
                cx.emit(Did::Read);
                // Its button is gone too, so the keyboard goes on from the box.
                if this.open() {
                    this.focus(window, cx);
                }
            });
            done
        })
    }

    pub(super) fn runs(&self, followup: i64) -> bool {
        self.is_busy() && self.pressed == followup
    }

    pub(super) fn is_busy(&self) -> bool {
        self.session.as_ref().is_some_and(|s| self.busy.contains(&s.id))
    }

    /// `failed` begins the sentence for the person. `refused` puts back what must not be lost, also without a window.
    pub(super) fn hand_over(
        &mut self,
        failed: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        ask: impl FnOnce() -> Result<(), String> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        refused: impl FnOnce(&Shared) + 'static,
    ) {
        let Some(id) = self.id() else { return };
        self.busy.push(id.clone());
        self.pressed = -1;
        self.shared.drafts().forgive(&id);
        cx.notify();
        let shared = self.shared.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_spawn(async move { ask() }).await;
            let good = answer.is_ok();
            if let Err(why) = answer {
                shared.drafts().trouble(&id, format!("{failed} {}", words::plainly(&why)));
                refused(&shared);
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(ix) = this.busy.iter().position(|busy| *busy == id) {
                    this.busy.swap_remove(ix);
                }
                if good {
                    done(this, window, cx);
                } else if this.id().as_ref() == Some(&id) {
                    this.refill(window, cx);
                    this.hold(cx);
                }
                // Also after a refusal: the queue on the screen can be out of date.
                cx.emit(Did::Sent);
                cx.notify();
            });
        })
        .detach();
    }
}

/// One after the other. It goes on when the page or the window closes.
/// The same as `Composer::allow_once`, from a page without the box of that session.
pub fn allow_once<T: 'static>(shared: &Shared, id: String, text: String, window: &mut Window, cx: &mut Context<T>) {
    let written = shared.drafts().text(&id).to_string();
    shared.drafts().leave(&id, text, Vec::new(), false, Choice::default(), now());
    shared.drafts().write(&id, written);
    shared.save_drafts(cx);
    let shared = shared.clone();
    cx.spawn_in(window, async move |_, cx| bring(&shared, &id, &WeakEntity::new_invalid(), cx).await).detach();
}

pub(super) async fn bring(shared: &Shared, id: &String, page: &WeakEntity<Composer>, cx: &mut AsyncWindowContext) {
    if !shared.drafts().bring(id) {
        return;
    }
    loop {
        let Some((key, Next { text, named, now: at_once, choice })) = shared.drafts().next(id) else { return };
        let (backend, to) = (shared.backend.clone(), id.clone());
        let answer = cx
            .background_spawn(async move {
                let whole = whole(&text, &named, |id| backend.mention(id, from_computer(&to).is_none()))?;
                let queued = backend.send_keyed(&to, &whole, &choice, Some(&key))?;
                // It is safe in the queue now. When the turn has just ended, it waits like any other.
                if at_once && let Err(why) = backend.send_now(&to, queued) {
                    eprintln!("agentmind: a follow-up waits: {why}");
                }
                Ok::<_, String>((queued, whole))
            })
            .await;
        let refused = answer.is_err();
        {
            let mut drafts = shared.drafts();
            match answer {
                Ok((queued, whole)) => drafts.queued(id, queued, &whole),
                Err(why) => drafts.came_back(id, format!("Your follow-up was not queued. {}", words::plainly(&why))),
            }
        }
        let _ = cx.update(|_, cx| shared.save_drafts(cx));
        let _ = page.update_in(cx, |page, window, cx| {
            if refused && page.id().as_ref() == Some(id) {
                page.refill(window, cx);
            }
            cx.emit(Did::Sent);
            cx.notify();
        });
    }
}
