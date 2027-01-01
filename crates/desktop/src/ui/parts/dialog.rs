//! The two dialogs of the app: one for content, and a question before something happens.

use super::{PAGE, danger, main, normal, scroll, spinner, untold};
use crate::theme;
use agentmind_desktop::words;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::{AlertDialog, Dialog, DialogEntrance, DialogId};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, WindowExt as _, v_flex, window_paddings};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

pub type Done = Result<(), String>;

/// How far a key goes that moves by lines, as a part of the height.
const LINES: f32 = 0.1;

/// The window less 16 on each side, at most `most`, less the line of 1 px around the dialog.
fn room(window: &Window, most: Pixels) -> Pixels {
    let edges = window_paddings(window);
    (window.viewport_size().height - edges.top - edges.bottom - theme::APART * 2.).min(most) - px(2.)
}

fn edge(cx: &App) -> Hsla {
    cx.theme().foreground.opacity(0.1)
}

/// The kit gives a dialog its name only together with a title of its own size, so the group in it has the name.
fn named(title: &SharedString, high: Pixels) -> Stateful<Div> {
    v_flex().id("dialog-parts").role(Role::Group).aria_label(title.clone()).w_full().max_h(high)
}

fn head(title: SharedString, about: SharedString, cx: &App) -> Div {
    let title = div()
        .id("dialog-title")
        .role(Role::Heading)
        .text_size(theme::DIALOG_TITLE)
        .line_height(theme::WIDE)
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
        .test_support();
    let about = (!about.is_empty())
        .then(|| div().text_size(theme::READING).text_color(cx.theme().muted_foreground).child(about));
    v_flex().flex_none().gap(theme::CLOSE).child(title).children(about)
}

/// The action is the last one. It stands on top where the window is too narrow for a row.
fn row(buttons: impl IntoIterator<Item = AnyElement>, window: &Window) -> Div {
    let narrow = window.viewport_size().width < theme::DIALOG_NARROW;
    let row = div().flex().flex_none().gap(theme::CLOSE).children(buttons);
    if narrow { row.flex_col_reverse() } else { row.justify_end() }
}

/// A dialog for content. Its head and its buttons stand still, and only the middle scrolls.
pub struct Content {
    pub title: SharedString,
    pub about: SharedString,
    pub wide: Pixels,
    pub scroll: ScrollHandle,
    pub body: AnyElement,
    pub buttons: Vec<Button>,
}

impl Content {
    pub fn on(self, dialog: Dialog, window: &Window, cx: &App) -> Dialog {
        let line = edge(cx);
        let head = head(self.title.clone(), self.about, cx)
            .px(theme::WIDE)
            .pr(theme::WIDE + theme::BUTTON)
            .pt(theme::WIDE)
            .pb(theme::APART)
            .border_b_1()
            .border_color(line);
        let body = div()
            .id("dialog-body")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(theme::WIDE)
            .py(theme::APART)
            .child(self.body);
        let buttons = (!self.buttons.is_empty()).then(|| {
            row(self.buttons.into_iter().map(IntoElement::into_any_element), window)
                .px(theme::WIDE)
                .py(theme::APART)
                .border_t_1()
                .border_color(line)
        });
        let close = untold("close", IconName::Close, "Close").on_click(|_, window, cx| window.close_dialog(cx));
        let scrolled = self.scroll;
        let parts = named(&self.title, room(window, theme::DIALOG_HIGH))
            .on_key_down(move |event, window, _| {
                let pages = match event.keystroke.key.as_str() {
                    "pageup" => -PAGE,
                    "pagedown" => PAGE,
                    "up" => -LINES,
                    "down" => LINES,
                    _ => return,
                };
                scroll(&scrolled, pages);
                window.refresh();
            })
            .child(head)
            .child(body)
            .children(buttons)
            .child(div().absolute().top(theme::APART).right(theme::APART).child(close));
        dialog
            .close_button(false)
            .centered()
            .entrance(DialogEntrance::Fade)
            .w(self.wide)
            .min_h_0()
            .p_0()
            .gap_0()
            .rounded(theme::DIALOG_RADIUS)
            .border_color(line)
            .bg(cx.theme().popover)
            // Enter presses only the button that has the keyboard.
            .on_ok(|_, _, _| false)
            .child(parts)
    }
}

type Act = Rc<dyn Fn(&mut Window, &mut App) -> Task<Done>>;
type Body = Box<dyn Fn(&App) -> AnyElement>;
type Refused = Box<dyn Fn(&mut Window, &mut App)>;
/// The words of the button, and whether it can be pressed.
type Verb = Box<dyn Fn(&App) -> (SharedString, bool)>;
type Then = Rc<dyn Fn(&mut Window, &mut App)>;

/// Before something happens. Only its first button and Escape close it, and neither while the action runs.
pub struct Question {
    title: SharedString,
    about: SharedString,
    verb: SharedString,
    loses: bool,
    body: Option<Body>,
    no: SharedString,
    refused: Option<Refused>,
    by_itself: bool,
    /// Enter in its field is a yes.
    written: bool,
    /// Instead of `verb`, for a button that says what the choices in the body make of it.
    verb_by: Option<Verb>,
    /// After it closed, with a yes or without.
    then: Option<Then>,
    /// A third button between the no and the yes, which loses something.
    also: Option<(SharedString, Then)>,
}

#[derive(Default)]
struct Doing {
    dialog: Option<DialogId>,
    runs: bool,
    failed: Option<String>,
    then: Option<Then>,
}

pub fn asking(
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    verb: impl Into<SharedString>,
) -> Question {
    Question {
        title: title.into(),
        about: about.into(),
        verb: verb.into(),
        loses: false,
        body: None,
        no: "Cancel".into(),
        refused: None,
        by_itself: false,
        written: false,
        verb_by: None,
        then: None,
        also: None,
    }
}

/// Before something is gone for good.
pub fn asking_to_lose(
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    verb: impl Into<SharedString>,
) -> Question {
    Question { loses: true, ..asking(title, about, verb) }
}

pub fn ask_for_name(
    title: &'static str,
    about: &'static str,
    (now, hint): (String, SharedString),
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(now));
    let (written, field) = (name.clone(), name.clone());
    let question =
        asking(title, about, "Rename").body(move |_| Input::new(&field).aria_label("Name").into_any_element());
    Question { written: true, ..question }.open(window, cx, move |window, cx| {
        let name = written.read(cx).value().to_string();
        done(name, window, cx);
        Task::ready(Ok(()))
    });
    name.update(cx, |name, cx| {
        name.focus(window, cx);
        name.select_all(window, cx);
    });
}

impl Question {
    /// Between the words and the buttons.
    pub fn body(self, body: impl Fn(&App) -> AnyElement + 'static) -> Self {
        Self { body: Some(Box::new(body)), ..self }
    }

    /// The name of the button that says no, and what a no does.
    pub fn or(self, no: &'static str, refused: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { no: no.into(), refused: Some(Box::new(refused)), ..self }
    }

    /// The words of the button and whether it can be pressed, from what was chosen in the body.
    pub fn verb_by(self, verb: impl Fn(&App) -> (SharedString, bool) + 'static) -> Self {
        Self { verb_by: Some(Box::new(verb)), ..self }
    }

    /// Runs once the dialog has gone, after a yes, a no or Escape.
    pub fn then(self, then: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { then: Some(Rc::new(then)), ..self }
    }

    /// A third button, in red between the no and the yes, that closes the question and does `act`.
    pub fn also(self, words: &'static str, act: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { also: Some((words.into(), Rc::new(act))), ..self }
    }

    /// The keys that the person presses at this moment are meant for something else.
    pub fn by_itself(self) -> Self {
        Self { by_itself: true, ..self }
    }

    /// `act` runs after a yes. The dialog waits for it, closes when it worked, and says why when it did not.
    pub fn open(self, window: &mut Window, cx: &mut App, act: impl Fn(&mut Window, &mut App) -> Task<Done> + 'static) {
        let (no, rest) = (cx.focus_handle(), cx.focus_handle());
        let first = match window.focused_input(cx).filter(|_| self.by_itself) {
            Some(field) => field.focus_handle(cx),
            None if self.by_itself => rest.clone(),
            None => no.clone(),
        };
        let doing = cx.new(|_| Doing { then: self.then.clone(), ..Doing::default() });
        let (this, act, now): (_, Act, _) = (Rc::new(self), Rc::new(act), doing.clone());
        let dialog = window
            .open_alert_dialog(cx, move |alert, window, cx| this.draw(alert, &now, &act, (&no, &rest), window, cx));
        doing.update(cx, |doing, _| doing.dialog = Some(dialog));
        first.focus(window, cx);
    }

    fn draw(
        self: &Rc<Self>,
        alert: AlertDialog,
        doing: &Entity<Doing>,
        act: &Act,
        (first, rest): (&FocusHandle, &FocusHandle),
        window: &Window,
        cx: &App,
    ) -> AlertDialog {
        let now = doing.read(cx);
        let (runs, line) = (now.runs, edge(cx));
        let refuse = {
            let this = self.clone();
            move |window: &mut Window, cx: &mut App| this.refused.iter().for_each(|refused| refused(window, cx))
        };
        let (pressed, wrote) = ((doing.clone(), act.clone()), (doing.clone(), act.clone()));
        let (refused, then) = (refuse.clone(), now.then.clone());
        let no = normal("no", self.no.clone()).track_focus(first).disabled(runs).on_click(move |_, window, cx| {
            refused(window, cx);
            window.close_dialog(cx);
            then.iter().for_each(|then| then(window, cx));
        });
        let (verb, can) = self.verb_by.as_ref().map_or((self.verb.clone(), true), |verb| verb(cx));
        let yes = if self.loses { danger("yes", verb, cx) } else { main("yes", verb) };
        let yes = yes.on_click(move |_, window, cx| run(&pressed.0, &pressed.1, window, cx));
        // The ring stands over the words, so the button keeps its width.
        let yes = yes.disabled(runs || !can).when(runs, |yes| yes.text_color(transparent_black()));
        let ring = runs.then(|| {
            let ring = spinner(theme::SMALL_ICON, cx.theme().muted_foreground);
            div().absolute().inset_0().flex().items_center().justify_center().child(ring)
        });
        let yes = v_flex().relative().child(yes).children(ring);
        let failed = now.failed.clone().map(|why| {
            div()
                .id("failed")
                .role(Role::Alert)
                .flex_none()
                .p(theme::NEAR)
                .rounded(theme::RADIUS)
                .bg(theme::tint(theme::danger(cx.theme())))
                .text_size(theme::BODY)
                .text_color(theme::on_tint(theme::danger(cx.theme()), cx.theme()))
                .child(why)
                .test_support()
        });
        let body = self.body.as_ref().map(|body| {
            let body = div().child(body(cx));
            div().id("dialog-body").min_h_0().overflow_y_scroll().child(body)
        });
        let parts = named(&self.title, room(window, Pixels::MAX))
            .p(theme::WIDE)
            .gap(theme::WIDE)
            .track_focus(rest)
            .child(head(self.title.clone(), self.about.clone(), cx))
            .children(body)
            .children(failed)
            .child(row(
                [Some(no.into_any_element()), self.also_button(runs, cx), Some(yes.into_any_element())]
                    .into_iter()
                    .flatten(),
                window,
            ));
        let (written, asked) = (self.written, doing.clone());
        alert
            .centered()
            .entrance(DialogEntrance::Fade)
            .width(theme::QUESTION)
            .min_h_0()
            .p_0()
            .gap_0()
            .rounded(theme::DIALOG_RADIUS)
            .border_color(line)
            .bg(cx.theme().popover)
            // Enter says yes only on the button itself, or in the one field that the question has.
            .on_ok(move |_, window, cx| {
                if written {
                    run(&wrote.0, &wrote.1, window, cx);
                }
                false
            })
            .on_cancel(move |_, window, cx| {
                let closes = !asked.read(cx).runs;
                if closes {
                    refuse(window, cx);
                    // The kit closes it after this.
                    if let Some(then) = asked.read(cx).then.clone() {
                        window.defer(cx, move |window, cx| then(window, cx));
                    }
                }
                closes
            })
            // Without buttons of the kit's own.
            .footer(div())
            .child(parts)
    }
}

impl Question {
    fn also_button(&self, runs: bool, cx: &App) -> Option<AnyElement> {
        let (words, act) = self.also.clone()?;
        let button = danger("also", words, cx).disabled(runs).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            act(window, cx);
        });
        Some(button.into_any_element())
    }
}

fn run(doing: &Entity<Doing>, act: &Act, window: &mut Window, cx: &mut App) {
    if doing.read(cx).runs {
        return;
    }
    let working = act(window, cx);
    doing.update(cx, |doing, _| (doing.runs, doing.failed) = (true, None));
    window.refresh();
    let doing = doing.downgrade();
    let told = async move |cx: &mut AsyncWindowContext| {
        let done = working.await;
        let _ = cx.update(|window, cx| {
            let failed = done.err().map(|why| words::plainly(&why));
            let dialog = doing.update(cx, |doing, _| {
                (doing.runs, doing.failed) = (false, failed.clone());
                doing.dialog.filter(|_| failed.is_none())
            });
            match (dialog, failed) {
                (Ok(Some(dialog)), _) => {
                    window.close_dialog_by_id(dialog, cx);
                    if let Ok(Some(then)) = doing.read_with(cx, |doing, _| doing.then.clone()) {
                        then(window, cx);
                    }
                }
                // A menu of the app closed the dialog meanwhile.
                (Err(_), Some(why)) => {
                    super::Toast::new("asked", super::Tone::Bad, "That did not work").about(why).show(window, cx)
                }
                _ => {}
            }
            window.refresh();
        });
    };
    window.spawn(cx, told).detach();
}
