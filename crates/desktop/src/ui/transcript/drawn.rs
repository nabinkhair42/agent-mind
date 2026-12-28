//! How the messages of a conversation look, and its end.

use super::done::{done, to_session};
use super::prose::text_of;
use super::rows::{Row, Told, copied, live};
use super::{ENDS, ShowBackground, Tail, Transcript, actions};
use crate::theme;
use crate::ui::files::{Whose, small_pictures};
use crate::ui::{parts, secret};
use agentmind_desktop::talk;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// A message of another agent session: one quiet line, which opens to all of it.
fn letter(rows: &[Row], ix: usize, told: &Told, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let row = &rows[ix];
    let quiet = cx.theme().muted_foreground;
    let open = view.read(cx).unfolded.contains(&rows[ix].key);
    let (name, title) = match &told.by {
        Some(by) => {
            let sessions = view.read(cx).shared.sessions.borrow();
            let session = if by.is_empty() { talk::named(&sessions, &told.title) } else { talk::find(&sessions, by) };
            let title = session.as_ref().map_or(told.title.clone(), |session| session.title.clone().into());
            (to_session(session, title.clone(), view, cx), title)
        }
        None => (div().min_w_0().truncate().child(told.title.clone()).into_any_element(), told.title.clone()),
    };
    let words = h_flex()
        .min_w_0()
        .gap(theme::CLOSE)
        .text_size(theme::BODY)
        .text_color(quiet)
        .child(Icon::new(assets::IconName::MessageSquare).with_size(theme::SMALL_ICON).flex_none())
        .child(div().flex_none().child("Message from"))
        .child(h_flex().min_w_0().child(name).when(!open, |d| d.max_w(relative(0.5)).flex_none().child(":")))
        .when(!open, |d| d.child(secret::line("told-words", &told.words, cx)))
        .child(
            Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                .with_size(theme::BODY)
                .flex_none(),
        );
    let (key, page) = (row.key, view.clone());
    let button = Button::new(("told", key as u64)).ghost().small().max_w_full().ml(-theme::CLOSE).px(theme::CLOSE);
    let button =
        button.accessibility_label(format!("Message from {title}: {}", told.words)).aria_expanded(open).child(words);
    let button = button.on_click(move |_, _, cx| page.update(cx, |this, cx| this.unfold_message(key, cx)));
    let moment = row.moment.clone();
    let time =
        div().id(("told-at", key as u64)).flex_none().text_size(theme::SMALL).text_color(quiet).child(row.time.clone());
    let time =
        time.when(!moment.is_empty(), |d| d.tooltip(move |window, cx| Tooltip::new(moment.clone()).build(window, cx)));
    let line = h_flex()
        .w_full()
        .h(theme::STEP)
        .gap(theme::APART)
        .child(div().flex().flex_1().min_w_0().child(button))
        .child(time);
    let whole = open.then(|| {
        // Below the name, and quiet, because no person wrote it.
        let text = div().pl(theme::SMALL_ICON + theme::CLOSE).text_size(theme::BODY).opacity(0.65);
        text.line_height(relative(theme::READING_LINES)).child(text_of(row, view, cx))
    });
    let below = rows.get(ix + 1).map_or(px(0.), |next| between(true, next.asks()));
    let said = v_flex().id("said").test_support().role(Role::Group).aria_label(format!("{title}, {}", row.time));
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(said.w_full().max_w(theme::MEASURE).pb(below).gap(theme::TIGHT).child(line).children(whole))
        .into_any_element()
}

/// The space between two messages, by whether the person wrote them.
fn between(first: bool, second: bool) -> Pixels {
    match (first, second) {
        (false, true) => theme::BEFORE_YOU,
        (true, false) => theme::AFTER_YOU,
        (false, false) => theme::WIDE,
        // The time stands there under the pointer.
        (true, true) => theme::AFTER_YOU,
    }
}

/// What the agent does now, between the messages it has and those that wait, and one quiet line. When the record has them
/// they stand where they stood, because the line has its place also when it is empty.
pub(super) fn tail(
    tail: &Tail,
    rows: &[Row],
    names: (&'static str, Option<&'static str>),
    view: &Entity<Transcript>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let quiet = cx.theme().muted_foreground;
    let line = |words: String, right: bool| {
        let line = div()
            .id("said-now")
            .role(Role::Status)
            .max_w(theme::MEASURE)
            .w_full()
            .truncate()
            .text_size(theme::SMALL)
            .line_height(ENDS)
            .text_color(quiet);
        h_flex().w_full().h(ENDS).justify_center().child(line.when(right, |d| d.text_right()).child(words))
    };
    let this = view.read(cx);
    let now = this.live.as_ref().filter(|_| this.lives);
    let (count, lives) = (tail.sent.len(), now.is_some());
    let before = if lives { this.taken() } else { count };
    let sent = |(ix, (rows, says)): (usize, &(Vec<Row>, String))| {
        let next = tail.sent.get(ix + 1).map(|(_, next)| next);
        // One line is enough for those that wait for the same.
        let says = says.clone();
        let own = (ix + 1 < count && !says.is_empty() && next != Some(&says) && !(lives && ix < before))
            .then(|| line(says, true));
        let space = if ix + 1 < count || lives && ix < before { theme::AFTER_YOU } else { px(0.) };
        let texts = rows.iter().enumerate().map(|(ix, row)| {
            let text = message(rows, ix, (names.0, None), view, window, cx);
            div().w_full().when(row.you, |d| d.opacity(0.65)).child(text)
        });
        // What is in them has the same ids in each, and in the live words beside them.
        v_flex().id(("sent", rows[0].key as u64)).w_full().pb(space).children(texts).children(own)
    };
    let (first, waiting): (Vec<_>, Vec<_>) = tail.sent.iter().enumerate().partition(|(ix, _)| *ix < before);
    // The last answer already has the room for its Copy button below it.
    let above = rows.last().filter(|_| !first.is_empty()).map_or(px(0.), |row| {
        let next = tail.sent.first().is_some_and(|(rows, _)| rows[0].you);
        (between(row.you, next) - if row.you { px(0.) } else { theme::COPY }).max(px(0.))
    });
    // The quiet line would say the same once more.
    let working = tail.working.clone().filter(|_| now.is_none_or(|now| now.picture.line.is_none()));
    let now = now.map(|now| live(rows, now, names, view, window, cx));
    let gap = now.as_ref().filter(|_| !waiting.is_empty()).map_or(px(0.), |(_, space)| theme::BEFORE_YOU - *space);
    let says =
        tail.sent.last().map(|(_, says)| says.clone()).filter(|says| !says.is_empty() && !(lives && before == count));
    let behind = tail.behind.clone().filter(|_| says.is_none() && working.is_none());
    let below = match behind {
        Some(what) => {
            let view = view.clone();
            let words = h_flex()
                .min_w_0()
                .gap(theme::TIGHT)
                .text_size(theme::SMALL)
                .child(Icon::new(assets::IconName::Layers).with_size(theme::MARK).flex_none())
                .child(div().min_w_0().truncate().child(what.clone()));
            let button = Button::new("behind")
                .ghost()
                .small()
                .max_w_full()
                .ml(-theme::CLOSE)
                .px(theme::CLOSE)
                .text_color(cx.theme().link)
                .accessibility_label(what)
                .child(words)
                .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(ShowBackground)));
            let place = div().w_full().max_w(theme::MEASURE).flex().child(button);
            h_flex().w_full().h(ENDS).justify_center().child(place)
        }
        None => line(says.clone().or(working).unwrap_or_default(), says.is_some()),
    };
    let first = first.into_iter().map(sent).collect::<Vec<_>>();
    let waiting = waiting.into_iter().map(sent).collect::<Vec<_>>();
    v_flex()
        .w_full()
        .pt(above)
        .children(first)
        .children(now.map(|(now, _)| now))
        .child(v_flex().w_full().pt(gap).children(waiting))
        .child(below)
        .into_any_element()
}

/// `names` are the agent's, and that of who leads a sub-agent.
pub(super) fn message(
    rows: &[Row],
    ix: usize,
    names: (&'static str, Option<&'static str>),
    view: &Entity<Transcript>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let row = &rows[ix];
    let theme = cx.theme();
    let (agent, lead) = names;
    if let Some(before) = &row.done {
        return done(rows, ix, before, view, cx);
    }
    if let Some(told) = &row.told {
        return letter(rows, ix, told, view, cx);
    }
    // While the agent goes on, its last message is no answer yet, and the next one follows it.
    let this = view.read(cx);
    let goes_on = row.key >= 0 && ix + 1 == rows.len() && this.lives && this.taken() == 0;
    let copy = copied(rows, ix).filter(|_| row.you || !goes_on);
    let below =
        rows.get(ix + 1).map(Row::asks).or(goes_on.then_some(false)).map_or(px(0.), |next| between(row.you, next));
    // Room for the line with Copy and the time, which stands in the free space below every other answer.
    let below = if !row.you && copy.is_some() || row.ended.is_some() { below.max(theme::COPY) } else { below };
    let last = ix + 1 == rows.len();
    let sent = |count| {
        small_pictures(&this.rich.files, &this.spot(row.key, cx), &Whose::Message(row.key), count, cx)
            .max_w(relative(0.82))
            .justify_end()
    };
    if let Some(edit) = this.edit_of(row) {
        let pictures = (row.pictures > 0).then(|| sent(row.pictures));
        return div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(theme::MEASURE)
                    .pb(below)
                    .items_end()
                    .gap(theme::CLOSE)
                    .children(pictures)
                    .child(edit),
            )
            .into_any_element();
    }
    let name: SharedString = if row.you {
        row.from.clone().unwrap_or(lead.unwrap_or("You").into())
    } else {
        row.agent.unwrap_or(agent).into()
    };
    let text = text_of(row, view, cx);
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
            .child(div().text_size(theme::SMALL).text_color(theme.muted_foreground).child(name.clone()))
            .child(text),
        true => text
            .ml_auto()
            .max_w(relative(0.82))
            .px(theme::APART)
            .py(px(10.))
            .rounded(theme::BUBBLE_RADIUS)
            .bg(theme::bubble(theme)),
        false => text.w_full(),
    };
    let text = match row.pictures {
        0 => text,
        count => v_flex()
            .w_full()
            .items_end()
            .gap(theme::CLOSE)
            .child(sent(count))
            .when(!row.body.is_empty(), |d| d.child(text)),
    };
    // Copy and the times stand in the free space below the message, so nothing moves.
    let quiet = |below: Pixels| {
        div()
            .absolute()
            .right_0()
            .bottom(below)
            .h(theme::AFTER_YOU)
            .flex()
            .items_center()
            .text_size(theme::SMALL)
            .text_color(theme.muted_foreground)
    };
    let dated = |id: &'static str, words: SharedString| {
        let moment = row.moment.clone();
        div()
            .id((id, row.key as u64))
            .child(words)
            .when(!moment.is_empty(), |d| d.tooltip(move |window, cx| Tooltip::new(moment.clone()).build(window, cx)))
    };
    let ended = row.ended.clone().map(|ended| quiet(below - theme::COPY).child(dated("ended", ended)));
    let hidden = !window.last_input_was_keyboard();
    // One that is on its way has words about it there.
    let seen = |always: bool, part: AnyElement| {
        div().child(part).when(!always && hidden, |d| d.opacity(0.).group_hover("answer", |d| d.opacity(1.)))
    };
    let change = actions::pencil(row, view, cx).map(|button| seen(false, button.into_any_element()));
    let more = copy.filter(|_| !row.you).and_then(|_| actions::more(row, view, cx));
    let open = more.as_ref().is_some_and(|(_, open)| *open);
    let copy = copy.map(|text| {
        let name = if row.you { "Copy the message" } else { "Copy the answer" };
        let button =
            Clipboard::new(("copy", row.key as u64)).value(text.clone()).tooltip("Copy").accessibility_label(name);
        seen(!row.you && last || open, button.when(row.you, |button| button.xsmall()).into_any_element())
    });
    let (mine, copy) = if row.you { (copy, None) } else { (None, copy) };
    let said_at = row.from.as_ref().map_or(row.time.clone(), |from| format!("From {from} · {}", row.time)).into();
    // The time keeps its place at the edge of the bubble when Copy comes beside it.
    let said_at = (row.plain.is_some() && !row.time.is_empty()).then(|| {
        quiet(below - theme::AFTER_YOU)
            .gap(theme::TIGHT)
            .children(mine)
            .children(change)
            .child(dated("said-at", said_at))
    });
    let copy = copy.map(|button| {
        // One quiet line in the free space below the answer. The icon stands below the first letter of the text.
        h_flex()
            .absolute()
            .left(-theme::COPY_SIDE)
            .bottom(below - theme::COPY)
            .gap(theme::TIGHT)
            .child(button)
            .children(more.map(|(button, _)| seen(last || open, button)))
    });
    // Who speaks shows in the shape. Screen readers get it in words, with the time.
    let said =
        div().id("said").test_support().group("message").role(Role::Group).aria_label(format!("{name}, {}", row.time));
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
                .child(said.w_full().flex().child(text))
                .children(copy)
                .children(ended)
                .children(said_at),
        )
        .into_any_element()
}

/// A question and its answer, where the end of the conversation is going to be.
pub(super) fn shape(cx: &App) -> AnyElement {
    let bars = [0.9, 0.95, 0.6].map(|width| h_flex().h(theme::CODE_LINE).child(parts::bar(relative(width), cx)));
    let question = h_flex()
        .justify_end()
        .pb(theme::AFTER_YOU)
        .child(parts::block(theme::SETTING_ROW, theme::BUBBLE_RADIUS, cx).w(relative(0.5)));
    let turn =
        v_flex().w_full().max_w(theme::MEASURE).pb(theme::OVERLAP + theme::BEFORE_YOU).child(question).children(bars);
    v_flex().size_full().overflow_hidden().justify_end().items_center().px(theme::BESIDE).child(turn).into_any_element()
}
