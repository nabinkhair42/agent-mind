use super::done::{done, to_session};
use super::prose::text_of;
use super::rows::{Row, Told, copied, live};
use super::{ENDS, OfTold, ShowBackground, Tail, Transcript, actions, left_at};
use crate::theme;
use crate::ui::composer::chooser::paste_tile;
use crate::ui::files::{Whose, small_pictures};
use crate::ui::{parts, secret, talks};
use agentmind_desktop::talk;
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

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
        .child(h_flex().min_w_0().child(name).when(!open, |d| d.max_w(relative(0.5)).flex_none()))
        .when(!open, |d| d.child(secret::line("told-words", &told.words, cx)))
        .child(parts::chevron(open));
    let (key, page) = (row.key, view.clone());
    let button = parts::line_button(("told", key as u64));
    let button =
        button.accessibility_label(format!("Message from {title}: {}", told.words)).aria_expanded(open).child(words);
    let button = button.on_click(move |_, _, cx| page.update(cx, |this, cx| this.unfold_message(key, cx)));
    // Before the record has it and while nothing keeps it, its agent reads it between two of its own steps.
    let on_its_way = key < 0 && told.waits.is_none();
    let button = button.when(on_its_way, |button| button.tooltip(words::READS_IT));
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
        .children(why(told, cx))
        .children(way_out(told, view, cx))
        .children(talks::of_message(view, told.number.as_deref(), told.by.as_deref(), row.key, cx))
        .child(time);
    let whole = open.then(|| {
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

/// Why a message of another agent still waits or did not go, in the words of the tray. A long reason would push the
/// line out of its place, so all of it is under the pointer (issue 118).
fn why(told: &Told, cx: &App) -> Option<impl IntoElement + use<>> {
    let waits = told.waits.as_ref().filter(|waits| !waits.says.is_empty())?;
    let color = if waits.failed { theme::danger(cx.theme()) } else { cx.theme().muted_foreground };
    let says = SharedString::from(waits.says.clone());
    let words = says.clone();
    let line = div().id("why").role(Role::Status).test_support();
    let line = line.flex_none().max_w(relative(0.35)).truncate().text_size(theme::SMALL).text_color(color);
    Some(line.child(says).tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx)))
}

/// What the person can do about it, as its row on the tray would have offered: nothing of an agent ever stands there,
/// and they must never lose the way out (issue 118).
fn way_out(told: &Told, view: &Entity<Transcript>, cx: &App) -> Option<impl IntoElement + use<>> {
    let waits = told.waits.as_ref()?;
    let quiet = cx.theme().muted_foreground;
    let act = |name: &'static str, icon: assets::IconName, words: &'static str, of: OfTold| {
        let page = view.clone();
        Button::new(name)
            .ghost()
            .size(theme::WIDE)
            .p_0()
            .icon(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(quiet))
            .accessibility_label(words)
            .tooltip(words)
            .on_click(move |_, _, cx| page.update(cx, |_, cx| cx.emit(of.clone())))
    };
    let id = waits.id;
    let again = waits.failed.then(|| act("told-again", assets::IconName::RefreshCw, "Send again", OfTold::Again(id)));
    let remove = waits.removable.then(|| {
        let away = act("told-remove", assets::IconName::Trash, "Remove the message", OfTold::Remove(id));
        parts::takes_away(away, cx)
    });
    Some(h_flex().flex_none().gap(theme::TIGHT).children(again).children(remove))
}

fn between(first: bool, second: bool) -> Pixels {
    match (first, second) {
        (false, true) => theme::BEFORE_YOU,
        (false, false) => theme::WIDE,
        // Between two of the person the time stands there under the pointer.
        (true, _) => theme::AFTER_YOU,
    }
}

/// A message stands where it stood once the record has it, because the quiet line has its place also when it is empty.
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
            .test_support()
            .role(Role::Status)
            .aria_label(words.clone())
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
    // The record can have the message a moment before anybody says what the agent does.
    let works = || this.pending.is_empty() && this.now.as_ref().is_some_and(|now| now.works());
    let begun = left_at(&this.pending)
        .or_else(|| this.entered.as_ref().filter(|entered| !entered.began && works()).map(|entered| entered.at));
    let begun = begun.filter(|_| !lives);
    let starts = begun.map(|at| crate::ui::live::sent(crate::ui::now() - at, cx));
    // The line of the turn stands below them.
    let follows = lives || starts.is_some();
    let sent = |(ix, (rows, says)): (usize, &(Vec<Row>, String))| {
        let next = tail.sent.get(ix + 1).map(|(_, next)| next);
        // One line is enough for those that wait for the same.
        let says = says.clone();
        let own = (ix + 1 < count && !says.is_empty() && next != Some(&says) && !(lives && ix < before))
            .then(|| line(says, true));
        let space = if ix + 1 < count || follows && ix < before { theme::AFTER_YOU } else { px(0.) };
        let texts = (0..rows.len()).map(|ix| message(rows, ix, (names.0, None), view, window, cx));
        // What is in them has the same ids in each, and in the live words beside them.
        v_flex().id(("sent", rows[0].key as u64)).w_full().pb(space).children(texts).children(own)
    };
    let (first, waiting): (Vec<_>, Vec<_>) = tail.sent.iter().enumerate().partition(|(ix, _)| *ix < before);
    // The last answer already has the room for its Copy button below it.
    let above = rows.last().filter(|_| !first.is_empty()).map_or(px(0.), |row| {
        let next = tail.sent.first().is_some_and(|(rows, _)| rows[0].you);
        (between(row.you, next) - if row.you { px(0.) } else { theme::COPY }).max(px(0.))
    });
    let working = tail.working.clone().filter(|_| starts.is_none() && now.is_none_or(|now| now.picture.line.is_none()));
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
            let button = parts::line_button("behind")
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
        .children(now.map(|(now, _)| now).or(starts.map(IntoElement::into_any_element)))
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
    // Its suggested tasks stand right below that line, and bring the space to the next message.
    let below = if this.has_tasks(row.key) { theme::COPY } else { below };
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
    let text = match (row.pictures, &row.pastes[..]) {
        (0, []) => text,
        (count, pastes) => v_flex()
            .w_full()
            .items_end()
            .gap(theme::CLOSE)
            .children((count > 0).then(|| sent(count)))
            .children(pastes.iter().enumerate().map(|(ix, paste)| {
                let view = view.clone();
                let tile = paste_tile(paste, cx, move |open, cx| view.update(cx, |_, cx| cx.emit(open.clone())));
                div().id(ElementId::from(format!("pasted-{}-{ix}", row.key))).max_w(relative(0.82)).child(tile)
            }))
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
    let seen = |always: bool, part: AnyElement| {
        div().child(part).when(!always && hidden, |d| d.opacity(0.).group_hover("answer", |d| d.opacity(1.)))
    };
    let change = actions::pencil(row, view, cx).map(|button| seen(false, button.into_any_element()));
    let branch = copy.filter(|_| !row.you).and_then(|_| actions::branch(row, view, cx));
    let ask = copy.filter(|_| !row.you).and_then(|_| actions::ask_aside(row, view, cx));
    let copy = copy.map(|text| {
        let name = if row.you { "Copy the message" } else { "Copy the answer" };
        let button =
            Clipboard::new(("copy", row.key as u64)).value(text.clone()).tooltip("Copy").accessibility_label(name);
        seen(!row.you && last, button.when(row.you, |button| button.xsmall()).into_any_element())
    });
    let (mine, copy) = if row.you { (copy, None) } else { (None, copy) };
    let said_at = row.from.as_ref().map_or(row.time.clone(), |from| format!("From {from} · {}", row.time)).into();
    let said_at = (row.plain.is_some() && !row.time.is_empty()).then(|| {
        quiet(below - theme::AFTER_YOU)
            .gap(theme::TIGHT)
            // First, because it comes and goes, and the others stand at the right.
            .children(change)
            .children(mine)
            .child(dated("said-at", said_at))
    });
    let copy = copy.map(|button| {
        h_flex()
            .absolute()
            .left(-theme::COPY_SIDE)
            .bottom(below - theme::COPY)
            .gap(theme::TIGHT)
            .child(button)
            .children(ask.map(|button| seen(last, button.into_any_element())))
            .children(branch.map(|button| seen(last, button.into_any_element())))
    });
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
