use super::{Row, Transcript, land};
use crate::theme;
use crate::ui::composer::chooser::{Chooser, Target, pictures_row, with_list};
use crate::ui::composer::{field, problem, writing};
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::secret;
use crate::ui::session_menu::{self, Asked, What};
use crate::ui::{OpenSession, OpenSkill, Shared, StopEditing};
use agentmind_desktop::app::Choice;
use agentmind_desktop::drafts::whole;
use agentmind_desktop::graph::{Place, Session};
use agentmind_desktop::task::too_long;
use agentmind_desktop::{aside, words};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex};
use gpui_kit::*;
use std::time::{Duration, Instant};

const WARNING: &str = "The chat goes on from here in a new session. This one keeps its later messages.";
/// For a session that just began to be read.
const PATIENCE: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(200);

/// How much higher than its message the box is at most when it opens.
const ROOM: Pixels = px(100.);

/// The box is gone, so the keyboard needs another place.
pub struct Edited;

/// The answer goes above the box of the Side chat.
pub struct AskAbout(pub SharedString);

/// The session in which the chat goes on. None without a change.
pub struct Left(Option<String>);

pub struct EditBox {
    shared: Shared,
    session: String,
    at: String,
    was: String,
    text: Entity<TextareaState>,
    chooser: Entity<Chooser>,
    /// It is on its way, which can take half a minute.
    busy: bool,
    failed: Option<String>,
    ringed: bool,
    _watch: [Subscription; 2],
}

impl EventEmitter<Left> for EditBox {}

impl EditBox {
    /// `asked` is the message without its pictures, which stand above the box and go along by themselves.
    fn new(
        shared: Shared,
        session: &Session,
        at: String,
        asked: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12).submit_on_enter(true));
        let chooser = cx.new(|cx| Chooser::new(shared.clone(), &text, window, cx));
        let (was, kept) = {
            let mut drafts = shared.drafts();
            (drafts.sentence(&shared.backend.placed(asked)), drafts.text(&draft(&session.id, &at)).to_string())
        };
        let content = chooser.update(cx, |chooser, cx| {
            chooser.copies = true;
            chooser.aim(Some(Target::session(session)), window, cx);
            chooser.show(if kept.is_empty() { &was } else { &kept }, cx)
        });
        text.update(cx, |text, cx| {
            text.set_value(content.0, window, cx);
            text.set_selected_range(content.1..content.1, cx);
            text.focus(window, cx);
        });
        let watch = [
            cx.subscribe_in(&text, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let now = this.chooser.read(cx).whole(cx);
                    this.failed = None;
                    this.keep(if now == this.was { String::new() } else { now }, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                _ => {}
            }),
            cx.on_focus(&text.focus_handle(cx), window, |this, window, cx| {
                this.ringed = window.last_input_was_keyboard();
                cx.notify();
            }),
        ];
        Self {
            shared,
            session: session.id.clone(),
            at,
            was,
            text,
            chooser,
            busy: false,
            failed: None,
            ringed: false,
            _watch: watch,
        }
    }

    fn keep(&self, text: String, cx: &App) {
        self.shared.drafts().write(&draft(&self.session, &self.at), text);
        self.shared.save_drafts(cx);
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.keep(String::new(), cx);
            cx.emit(Left(None));
        }
    }

    fn ready(&self, cx: &App) -> bool {
        !self.busy && !self.chooser.read(cx).whole(cx).trim().is_empty()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        cx.notify();
        let (text, named) = (self.chooser.read(cx).whole(cx), self.chooser.read(cx).named(cx));
        if too_long(&text).is_some() {
            return;
        }
        self.failed = None;
        self.busy = true;
        let choice = {
            let drafts = self.shared.drafts();
            let mode = drafts.mode(&self.session).map(|mode| mode.id);
            Choice { mode, ..drafts.chosen(&self.session).unwrap_or_default().choice() }
        };
        let shared = self.shared.clone();
        let session = self.session.clone();
        let at = self.at.clone();
        cx.spawn_in(window, async move |this, cx| {
            let backend = shared.backend.clone();
            let id = session.clone();
            let message = at.clone();
            let answer = cx
                .background_spawn(async move {
                    backend.edit(&id, &message, &whole(&text, &named, |id| backend.mention(id, true))?, &choice)
                })
                .await;
            match answer {
                Ok(now) => {
                    shared.drafts().write(&draft(&session, &at), String::new());
                    let _ = cx.update(|_, cx| shared.save_drafts(cx));
                    // A new session has a page only when it was read.
                    let since = Instant::now();
                    while now != session && !known(&shared, &now) && since.elapsed() < PATIENCE {
                        cx.background_executor().timer(LOOK).await;
                    }
                    if this.update(cx, |_, cx| cx.emit(Left(Some(now)))).is_err() {
                        let _ = cx.update(|window, cx| sent().show(window, cx));
                    }
                }
                Err(why) => {
                    let why = format!("Your edit was not sent. {}", words::plainly(&why));
                    let told = this.update(cx, |this, cx| {
                        (this.busy, this.failed) = (false, Some(why.clone()));
                        cx.notify();
                    });
                    // Its page was left. The text is kept, and the composer says why.
                    if told.is_err() {
                        shared.drafts().trouble(&session, why);
                    }
                }
            }
        })
        .detach();
    }
}

/// For someone who is on another page when it was sent.
fn sent() -> Toast {
    Toast::new("edited", Tone::Good, "Your edit was sent").about("The chat goes on in a new session.")
}

fn draft(session: &str, at: &str) -> String {
    format!("{session} edit {at}")
}

fn known(shared: &Shared, id: &str) -> bool {
    shared.sessions.borrow().iter().any(|session| session.is(id))
}

impl Render for EditBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.ready(cx);
        let ringed = self.ringed && self.text.focus_handle(cx).is_focused(window);
        let note = div()
            .flex_1()
            .min_w(theme::EDIT_NOTE)
            .px(theme::ROW_SIDE)
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .child(WARNING);
        let cancel = parts::normal("cancel-edit", "Cancel")
            .disabled(self.busy)
            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)));
        let send = parts::main("send-edit", "Send")
            .loading(self.busy)
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        let buttons = h_flex().flex_none().ml_auto().gap(theme::CLOSE).child(cancel).child(send);
        let why = self.failed.clone().or_else(|| self.chooser.read(cx).note(cx).map(String::from));
        // The wheel over it still moves the conversation.
        let field = field(ringed, cx)
            .block_mouse_except_scroll()
            .children(pictures_row(&self.chooser, !self.busy, window, cx))
            // No picture: one that is pasted has no way to the agent from here.
            .child(
                writing(&self.text, &self.chooser, false)
                    .aria_label(format!("Edit your message. {WARNING}"))
                    .disabled(self.busy),
            )
            .children(why.map(|why| div().ml(-theme::ROW_SIDE).child(problem(why, cx))))
            .child(h_flex().w_full().flex_wrap().pt(theme::ROW_SIDE).gap(theme::CLOSE).child(note).child(buttons));
        div()
            .w_full()
            .key_context("Editing")
            .on_action(cx.listener(|this, _: &StopEditing, _, cx| this.cancel(cx)))
            .child(with_list(&self.chooser, field))
    }
}

pub(super) struct Editing {
    key: i64,
    edit: Entity<EditBox>,
    _watch: [Subscription; 2],
}

impl Transcript {
    /// Another agent goes on from here, and what was said before is then no longer of this session.
    fn moves(&self) -> bool {
        self.pending.iter().any(|sent| sent.goes_on.is_some())
    }

    pub(super) fn edit_of(&self, row: &Row) -> Option<Entity<EditBox>> {
        self.editing.as_ref().filter(|editing| editing.key == row.key).map(|editing| editing.edit.clone())
    }

    pub fn edits(&self, window: &Window, cx: &App) -> bool {
        self.editing.as_ref().is_some_and(|editing| editing.edit.read(cx).text.focus_handle(cx).is_focused(window))
    }

    fn edit(&mut self, key: i64, window: &mut Window, cx: &mut Context<Self>) {
        // One that is on its way stays, to say how it ended.
        if self.editing.as_ref().is_some_and(|editing| editing.edit.read(cx).busy) {
            return;
        }
        let row = self.rows.iter().find(|row| row.key == key && row.done.is_none());
        let Some((session, (at, asked))) =
            self.now.clone().zip(row.and_then(|row| Some((row.at.clone()?, row.asked.clone()?))))
        else {
            return;
        };
        let shared = self.shared.clone();
        let edit = cx.new(|cx| EditBox::new(shared, &session, at, &asked, window, cx));
        let watch =
            cx.subscribe_in(&edit, window, |this, _, Left(now), window, cx| this.edited(now.clone(), window, cx));
        let chooser = edit.read(cx).chooser.clone();
        let opens = cx.subscribe(&chooser, |_, _, open: &OpenSkill, cx| cx.emit(open.clone()));
        self.put_away(cx);
        self.editing = Some(Editing { key, edit, _watch: [watch, opens] });
        self.hold(key, cx);
        let ix = self.rows.iter().position(|row| row.key == key && row.done.is_none());
        if let Some(ix) = ix.filter(|ix| !self.drawn.borrow().fits(*ix, ROOM)) {
            self.scroller.update(cx, |scroller, cx| land(scroller, ix, cx));
        }
    }

    fn put_away(&mut self, cx: &mut Context<Self>) {
        if let Some(Editing { key, .. }) = self.editing.take() {
            self.hold(key, cx);
        }
    }

    fn hold(&mut self, key: i64, cx: &mut Context<Self>) {
        if let Some(ix) = self.rows.iter().position(|row| row.key == key && row.done.is_none()) {
            self.resize(ix..ix + 1, 1, true, cx);
        }
        cx.notify();
    }

    fn edited(&mut self, now: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.put_away(cx);
        let Some(now) = now else { return cx.emit(Edited) };
        if self.session.as_ref() == Some(&now) {
            self.read(Place::Latest, cx);
            return cx.emit(Edited);
        }
        let (open, view) = (OpenSession { id: now, hit: None }, cx.weak_entity());
        // Someone who went on to another page stays there.
        if self.live.is_some() && known(&self.shared, &open.id) {
            return cx.emit(open);
        }
        let show = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |_, cx| cx.emit(open.clone()));
        };
        sent().act("Open", show).show(window, cx);
        cx.emit(Edited);
    }
}

/// Dimmed with the reason when it cannot be changed.
pub fn pencil(row: &Row, view: &Entity<Transcript>, cx: &App) -> Option<Button> {
    let this = view.read(cx);
    row.at.as_ref().filter(|_| row.you && row.from.is_none() && this.now.is_some() && !this.moves())?;
    let secret = || row.copy.as_ref().is_some_and(|words| secret::any(words));
    let why = this.fixed.or_else(|| {
        row.asked.is_none().then(|| {
            if secret() { "It holds a hidden secret, which editing would lose" } else { "Too long to edit here" }
        })
    });
    let (key, view) = (row.key, view.clone());
    let button = Button::new(("edit", key as u64))
        .ghost()
        .xsmall()
        .icon(Lucide::Pencil)
        .disabled(why.is_some())
        .tooltip(why.unwrap_or("Edit"));
    let label = why.map_or("Edit the message".to_string(), |why| format!("Edit the message, not possible: {why}"));
    Some(
        button
            .accessibility_label(label)
            .on_click(move |_, window, cx| view.update(cx, |this, cx| this.edit(key, window, cx))),
    )
}

/// Dimmed with the reason when there is no folder to fork in.
pub fn branch(row: &Row, view: &Entity<Transcript>, cx: &App) -> Option<Button> {
    let this = view.read(cx);
    let (at, session) = row.at.clone().zip(this.now.clone().filter(|session| session.copies && !this.moves()))?;
    let why = (session.computer.is_none() && session.folder.is_none()).then_some("No folder");
    let asked = Asked { id: session.id.clone(), what: What::Fork, at: Some(at) };
    let view = view.clone();
    let button = Button::new(("branch", row.key as u64))
        .ghost()
        .xsmall()
        .icon(session_menu::face(What::Fork, &session.id, &this.shared).1)
        .disabled(why.is_some())
        .tooltip(why.unwrap_or("Branch in new chat"));
    let label = why.map_or("Branch in new chat".to_string(), |why| format!("Branch in new chat, not possible: {why}"));
    Some(button.accessibility_label(label).on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(asked.clone()))))
}

/// Dimmed with the reason when the session cannot be asked on the side.
pub fn ask_aside(row: &Row, view: &Entity<Transcript>, cx: &App) -> Option<Button> {
    let this = view.read(cx);
    let (answer, session) = row.copy.clone().zip(this.now.clone())?;
    let why = aside::refused(&session);
    let view = view.clone();
    let label =
        why.as_ref().map_or("Ask in side chat".to_string(), |why| format!("Ask in side chat, not possible: {why}"));
    let button = Button::new(("ask-aside", row.key as u64))
        .ghost()
        .xsmall()
        .icon(Lucide::MessagesSquare)
        .disabled(why.is_some())
        .tooltip(why.unwrap_or("Ask in side chat".into()));
    Some(button.accessibility_label(label).on_click(move |_, _, cx| {
        view.update(cx, |_, cx| cx.emit(AskAbout(answer.clone())));
    }))
}

#[cfg(test)]
mod tests {
    use super::super::rows::Rows;
    use super::super::tests::{message, page, window};
    use super::*;
    use crate::ui::results::tests::session;
    use agentmind_desktop::BODY;
    use core::prelude::v1::test;
    use gpui_kit::test::TestWindowExt as _;

    #[gpui_kit::test]
    fn an_edit_that_is_refused_or_left_is_not_lost(cx: &mut TestAppContext) {
        let (view, cx) = window("edit", Default::default(), cx);
        let said = |key: i64, body: &str| agentmind_desktop::graph::Message {
            id: Some(format!("m{key}")),
            ..message(key, "user", body)
        };
        let rows = page(vec![
            said(1, "The cart counts wrong."),
            said(2, &"x".repeat(BODY + 1)),
            said(3, "Use [secret removed: Slack token] now."),
        ]);
        let open = |view: &Entity<Transcript>, cx: &mut VisualTestContext| {
            cx.update(|window, cx| view.update(cx, |view, cx| view.edit(1, window, cx)));
            cx.run_until_parked();
            view.read_with(cx, |view, _| view.editing.as_ref().map(|editing| editing.edit.clone())).expect("a box")
        };
        let words = |edit: &Entity<EditBox>, cx: &mut VisualTestContext| {
            edit.read_with(cx, |edit, cx| edit.text.read(cx).value().to_string())
        };
        view.update(cx, |view, cx| {
            view.shared.sessions.replace(vec![session("session:a", "Cart")]);
            view.now = Some(session("session:a", "Cart"));
            view.add(Place::Latest, Rows { rows, ..Rows::default() }, cx);
        });
        // The graph has only the beginning of a long one, and not what the filter took out, so that would be lost.
        for key in [2, 3] {
            cx.update(|window, cx| view.update(cx, |view, cx| view.edit(key, window, cx)));
        }
        assert!(
            view.read_with(cx, |view, _| view.editing.is_none()
                && view.rows[1..3].iter().all(|row| row.asked.is_none()))
        );

        let edit = open(&view, cx);
        assert_eq!(words(&edit, cx), "The cart counts wrong.");
        cx.update(|window, cx| {
            edit.update(cx, |edit, cx| {
                edit.text.update(cx, |text, cx| text.set_value("The cart counts twice.", window, cx));
                edit.keep("The cart counts twice.".into(), cx);
                edit.send(window, cx);
                assert!(edit.busy);
            });
        });
        cx.run_until_parked();
        edit.read_with(cx, |edit, _| assert!(!edit.busy && edit.failed.is_some()));
        assert_eq!(words(&edit, cx), "The cart counts twice.");

        view.update(cx, |view, _| view.editing = None);
        let edit = open(&view, cx);
        assert_eq!(words(&edit, cx), "The cart counts twice.");
        edit.update(cx, |edit, cx| edit.cancel(cx));
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, _| view.editing.is_none()));
        let edit = open(&view, cx);
        assert_eq!(words(&edit, cx), "The cart counts wrong.", "Cancel lets go of it");
    }

    #[gpui_kit::test]
    fn an_answer_is_copied_asked_about_and_branched_from_three_buttons_in_that_order(cx: &mut TestAppContext) {
        let (view, cx) = window("branch", Default::default(), cx);
        let answer = agentmind_desktop::graph::Message { id: Some("m20".into()), ..message(20, "agent", "Done.") };
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = asked.clone();
        view.update(cx, |view, cx| {
            let folder = Some(std::env::temp_dir());
            let cart = Session {
                copies: true,
                folder,
                agent: Some(agentmind_desktop::graph::Agent::Claude),
                ..(*session("session:a", "Cart")).clone()
            };
            view.shared.sessions.replace(vec![std::sync::Arc::new(cart)]);
            view.add(Place::Latest, Rows { rows: page(vec![answer]), ..Rows::default() }, cx);
            cx.subscribe(&cx.entity(), move |_, _, asked: &Asked, _| heard.borrow_mut().push(asked.clone())).detach();
        });
        cx.run_until_parked();
        let left = |id: &'static str, cx: &mut VisualTestContext| {
            cx.update(|window, _| window.find((id, 20u64)).bounds().left())
        };
        let (copy, ask, branch) = (left("copy", cx), left("ask-aside", cx), left("branch", cx));
        assert!(copy < ask && ask < branch, "{copy:?} {ask:?} {branch:?}");
        let about = std::rc::Rc::new(std::cell::RefCell::new(None));
        let heard = about.clone();
        view.update(cx, |_, cx| {
            cx.subscribe(&cx.entity(), move |_, _, AskAbout(answer): &AskAbout, _| {
                *heard.borrow_mut() = Some(answer.clone())
            })
            .detach();
        });
        cx.update(|window, cx| window.click(("ask-aside", 20u64), cx));
        cx.run_until_parked();
        assert_eq!(about.borrow().as_deref(), Some("Done."));
        cx.update(|window, cx| window.click(("branch", 20u64), cx));
        cx.run_until_parked();
        let asked = asked.borrow();
        assert!(matches!(asked.as_slice(), [Asked { what: What::Fork, at: Some(at), .. }] if at == "m20"));
    }
}
