//! How the rows of a conversation look.

use super::rows::{Done, Row, Shown, Told, What, copied, joined, live};
use super::{ENDS, OpenFile, Tail, Transcript, actions, todos};
use crate::theme;
use crate::ui::files::{chip, in_line, leads, sent_pictures};
use crate::ui::links::Rich;
use crate::ui::preview::on_rest;
use crate::ui::{OpenSession, icons, parts, secret};
use agentmind_desktop::graph::Kind;
use agentmind_desktop::{mention, talk};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::markdown_ast::Node;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewState,
    TextViewStyle,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// One of the rows before a message, with all of them.
pub(super) fn done(rows: &[Row], ix: usize, done: &Done, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let row = &rows[ix];
    let next = rows.get(ix + 1);
    let (above, below) = joined(rows, ix);
    let key = row.key;
    let n = done.n;
    let quiet = cx.theme().muted_foreground;
    let last = next.is_none_or(|next| next.done.is_none());
    let side = (theme::SMALL_ICON + theme::CLOSE) * done.depth.saturating_sub(1) as f32;
    let place = div()
        .w_full()
        .max_w(theme::MEASURE)
        .pl(side)
        .when(last, |d| d.pb(theme::CLOSE))
        .text_size(theme::BODY)
        .text_color(quiet);
    let place = place.when(last && next.is_some_and(|next| next.you), |d| d.pb(theme::AFTER_YOU));
    let join = || div().absolute().left(theme::SMALL_ICON / 2. - px(0.5)).w(px(1.)).bg(quiet.opacity(0.4));
    // Half a row, without the icon and a little space.
    let half = theme::STEP / 2. - theme::SMALL_ICON / 2. - px(3.);
    let icons = done.depth == 1 && matches!(done.what, What::Step(_));
    let place = match done.depth {
        0 => place,
        _ if icons => place
            .relative()
            .when(above, |d| d.child(join().top_0().h(half)))
            .when(below, |d| d.child(join().top(theme::STEP - half).bottom_0())),
        _ => place.relative().when(below, |d| d.child(join().top_0().bottom_0())),
    };
    let place = match &done.what {
        What::Printed { asked, quiet, text, said, .. } => {
            let words = div()
                .children(
                    (!asked.is_empty())
                        .then(|| div().text_color(cx.theme().foreground).child(secret::whole("asked", asked, cx))),
                )
                .children(
                    (!quiet.is_empty()).then(|| div().font_family(cx.theme().font_family.clone()).child(quiet.clone())),
                )
                .children((!text.is_empty()).then(|| secret::whole("printed", text, cx)));
            // The conversation takes the wheel from a plain area that scrolls, but not from one of the kit.
            let block = block(cx).when(*said, |d| d.font_family(cx.theme().font_family.clone()).text_size(theme::BODY));
            place.child(block.child(
                words.overflow_y_scrollbar().id(ElementId::from(format!("printed-{key}-{n}"))).max_h(theme::PRINTED),
            ))
        }
        What::Line { label, .. } => {
            let words = h_flex()
                .min_w_0()
                .gap(theme::TIGHT)
                .text_size(theme::BODY)
                .text_color(quiet)
                .child(secret::line("worked", label, cx))
                .children(chevron(done));
            let place = place.when(done.depth > 0, |d| d.pl(theme::SMALL_ICON + theme::CLOSE));
            // As high as the button, because the one can become the other.
            if done.open.is_some() {
                place.flex().child(unfolds(row, done, view, label.to_string()).child(words))
            } else {
                place.child(words.h_6())
            }
        }
        What::Todos(list) => {
            place.py(theme::TIGHT).child(todos::card(ElementId::from(format!("to-do-{key}-{n}")), list, cx))
        }
        What::Note(note) => place.py(theme::TIGHT).child(note.clone()),
        What::Text => {
            let text = text_of(row, view, cx);
            place.pb(theme::CLOSE).child(
                div().pl(theme::SMALL_ICON + theme::CLOSE).line_height(relative(theme::READING_LINES)).child(text),
            )
        }
        What::Step(step) => self::step(place, step, rows, ix, done, view, cx),
    };
    div().w_full().flex().justify_center().child(place).into_any_element()
}

fn chevron(done: &Done) -> Option<Icon> {
    done.open.map(|open| {
        Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).with_size(theme::BODY).flex_none()
    })
}

/// The button of a row, which shows what is below it when there is something.
fn unfolds(row: &Row, done: &Done, view: &Entity<Transcript>, label: String) -> Button {
    let (key, n) = (row.key, done.n);
    let button = Button::new(ElementId::from(format!("done-{key}-{n}")))
        .ghost()
        .small()
        .max_w_full()
        .ml(-theme::CLOSE)
        .px(theme::CLOSE);
    let view = view.clone();
    button.accessibility_label(label).when_some(done.open, |b, open| {
        b.aria_expanded(open).on_click(move |_, _, cx| view.update(cx, |this, cx| this.unfold(key, n, cx)))
    })
}

/// What a program said, on a ground of its own.
fn block(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .mb(theme::CLOSE)
        .px(theme::NEAR)
        .py(theme::CLOSE)
        .rounded(theme::SURFACE_RADIUS)
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .text_size(theme::SMALL)
        .line_height(theme::CODE_LINE)
}

/// One thing the agent did.
fn step(place: Div, step: &Shown, rows: &[Row], ix: usize, done: &Done, view: &Entity<Transcript>, cx: &App) -> Div {
    let row = &rows[ix];
    let next = rows.get(ix + 1);
    let quiet = cx.theme().muted_foreground;
    // They stay until the whole is there.
    let came = next
        .filter(|_| done.open == Some(true))
        .and_then(|next| next.done.as_ref())
        .and_then(|done| if let What::Printed { about, .. } = &done.what { Some(about) } else { None });
    let to = step.to.as_ref().map(|to| {
        let (session, title) =
            talk::other(&view.read(cx).shared.sessions.borrow(), to, came.and_then(|about| about.as_deref()));
        let title = SharedString::from(title);
        (to_session(session, title.clone(), view, cx), title)
    });
    let (to, to_title) = to.unzip();
    let color = if step.failed { theme::danger(cx.theme()) } else { quiet };
    let text = div()
        .min_w_0()
        .text_color(cx.theme().foreground)
        .when(step.kind == Kind::Ran, |d| d.font_family(cx.theme().mono_font_family.clone()).text_size(theme::SMALL));
    // A long folder is cut before the name of the file, and a long message before the hash of the commit.
    let file = matches!(step.kind, Kind::Read | Kind::Changed) && !step.rest.is_empty();
    let text = text.when(file, |d| d.flex_none().max_w(theme::STEP_NAME));
    let words = h_flex()
        .min_w_0()
        .gap(theme::CLOSE)
        .text_size(theme::BODY)
        .text_color(quiet)
        .child(if step.runs {
            icons::runs(cx).into_any_element()
        } else {
            icon(step).with_size(theme::SMALL_ICON).flex_none().text_color(color).into_any_element()
        })
        .child(div().flex_none().text_color(color).child(step.verb.clone()))
        .when(!step.text.is_empty(), |d| d.child(text.child(secret::line("step", &step.text, cx))))
        .children(to)
        .when(!step.rest.is_empty(), |d| {
            d.child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(step.kind == Kind::Committed, |d| d.flex_none())
                    .child(step.rest.clone()),
            )
        })
        .children(chevron(done));
    let label = [&step.verb, &step.text, &to_title.unwrap_or_default(), &step.rest]
        .map(|part| part.as_str())
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let words = match &step.file {
        _ if done.open.is_some() => unfolds(row, done, view, label).child(words).into_any_element(),
        Some(path) if step.kind == Kind::Read => {
            let named =
                div().id("read").min_w_0().child(unfolds(row, done, view, format!("Show {}", step.text)).child(words));
            leads(&view.read(cx).rich.files, path.clone(), None, named).into_any_element()
        }
        Some(path) => {
            let (from, path) = (view.clone(), path.clone());
            let show = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                from.update(cx, |_, cx| cx.emit(OpenFile(path.clone())))
            };
            unfolds(row, done, view, format!("Show the changes of {}", step.text))
                .child(words)
                .on_click(show)
                .into_any_element()
        }
        None => words.into_any_element(),
    };
    let took = div().flex_none().text_size(theme::SMALL).child(step.took.clone());
    let line = h_flex()
        .w_full()
        .h(theme::STEP)
        .gap(theme::APART)
        .child(div().flex().flex_1().min_w_0().child(words))
        .child(took);
    let lines = (!step.last.is_empty() && came.is_none())
        .then(|| block(cx).ml(theme::SMALL_ICON + theme::CLOSE).child(secret::whole("last", &step.last, cx)));
    place.child(line).children(lines)
}

fn icon(step: &Shown) -> Icon {
    match step.kind {
        _ if step.failed => Icon::new(IconName::CircleX),
        Kind::Asked if step.to.is_some() => Icon::new(assets::IconName::MessageSquare),
        Kind::Thought => Icon::new(assets::IconName::Brain),
        Kind::Ran => Icon::new(IconName::SquareTerminal),
        Kind::Read => Icon::new(IconName::File),
        Kind::Searched | Kind::Looked => Icon::new(IconName::Search),
        Kind::Changed => Icon::new(assets::IconName::Pencil),
        Kind::Asked => Icon::new(assets::IconName::Bot),
        Kind::Used if step.list => Icon::new(assets::IconName::ListChecks),
        Kind::Used => Icon::new(assets::IconName::Wrench),
        Kind::Committed => Icon::new(assets::IconName::GitCommitHorizontal),
    }
}

/// The name of a session in a line that opens, as a link to it when this computer knows the session.
fn to_session(
    session: Option<Arc<agentmind_desktop::graph::Session>>,
    title: SharedString,
    view: &Entity<Transcript>,
    cx: &App,
) -> AnyElement {
    let shared = view.read(cx).shared.clone();
    let name = div().id("to-session").min_w_0().text_color(cx.theme().foreground).child(secret::line("to", &title, cx));
    let Some(session) = session else { return name.into_any_element() };
    let (view, open) = (view.clone(), OpenSession { id: session.id.clone(), hit: None });
    let name = on_rest(name, session, shared, false)
        .test_support()
        .role(Role::Link)
        .aria_label(title)
        .cursor_pointer()
        .hover(|d| d.underline());
    let name = name.on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(open.clone())));
    // The line around it must not open too.
    div().min_w_0().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(name).into_any_element()
}

/// A message of another agent session: one quiet line, which opens to all of it.
fn letter(rows: &[Row], ix: usize, told: &Told, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let row = &rows[ix];
    let quiet = cx.theme().muted_foreground;
    let open = view.read(cx).unfolded.contains(&rows[ix].key);
    let (name, title) = match &told.by {
        Some(by) => {
            let session = talk::find(&view.read(cx).shared.sessions.borrow(), by);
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
        let text = div().px(theme::APART).py(theme::NEAR).rounded(theme::SURFACE_RADIUS).bg(cx.theme().muted);
        text.text_size(theme::READING).line_height(relative(theme::READING_LINES)).child(text_of(row, view, cx))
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

/// The text of a row, which is ready near the view.
fn text_of(row: &Row, view: &Entity<Transcript>, cx: &App) -> TextView {
    match view.read(cx).texts.get(&row.id()) {
        Some(ready) => prose(
            TextView::new(&ready.text),
            Some((ready.text.clone(), ready.body.clone())),
            view,
            &view.read(cx).rich,
            cx,
        ),
        None => prose(
            TextView::markdown(ElementId::from(format!("text-{}-{}", row.id().0, row.id().1)), row.body.clone()),
            None,
            view,
            &view.read(cx).rich,
            cx,
        ),
    }
}

/// Markdown as the conversation shows it. `from` is the state and the source of a text that is ready.
pub fn prose(
    text: TextView,
    from: Option<(Entity<TextViewState>, SharedString)>,
    view: &Entity<Transcript>,
    rich: &Rich,
    cx: &App,
) -> TextView {
    let theme = cx.theme();
    let mut wide = StyleRefinement::default();
    // One that is too wide scrolls in itself, after its cells have wrapped.
    wide.overflow.x = Some(Overflow::Scroll);
    let text = text
        .plugin(InSession(view.clone()))
        .plugin(secret::InMarkdown::Sentence)
        .plugin(secret::InMarkdown::InlineCode)
        .plugin(secret::InMarkdown::Block)
        .selectable(true)
        .style(
            TextViewStyle::default()
                .code_block(StyleRefinement::default().border_0().rounded(theme::SURFACE_RADIUS))
                // As in Tallwatch: a quiet frame, the names of the columns on a tint, and one line between the rows.
                .table(
                    wide.font_features(theme::numbers())
                        .border_color(theme.border)
                        .rounded(theme::SURFACE_RADIUS)
                        .bg(transparent_black()),
                )
                .table_head(
                    StyleRefinement::default()
                        .bg(theme.muted)
                        .text_color(theme.muted_foreground)
                        .font_weight(FontWeight::MEDIUM),
                )
                // A short cell beside a long one stands at the first line of that, where the eye reads on.
                .table_cell(
                    StyleRefinement::default()
                        .border_color(transparent_black())
                        .justify_start()
                        .px(theme::NEAR)
                        .py(theme::CLOSE),
                ),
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
        .image_source(|_| ImageSource::Resource(Resource::Embedded("".into())));
    rich.show(text, from)
}

/// A session that a person named in a message.
#[derive(Clone)]
struct InSession(Entity<Transcript>);

impl MarkdownPlugin for InSession {
    fn name(&self) -> &str {
        "session"
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(link) = node else { return None };
        let id = link.url.strip_prefix(mention::SESSION)?;
        Some(MarkdownNode::new("session", id.to_string()).text(node.to_string()))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        at: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let id = node.data::<String>()?;
        let session = talk::find(&self.0.read(cx).shared.sessions.borrow(), id);
        let title = SharedString::from(node.as_text().to_string());
        let chip = chip("session", icons::agent(session.as_ref().and_then(|s| s.agent)), cx)
            .font_family(cx.theme().font_family.clone())
            .text_size(theme::BODY);
        let chip = chip
            .role(Role::Link)
            .aria_label(title.clone())
            .child(div().min_w_0().truncate().text_color(cx.theme().foreground).child(title));
        let (view, shared) = (self.0.clone(), self.0.read(cx).shared.clone());
        in_line(
            at,
            chip.when_some(session, |d, session| {
                let open = OpenSession { id: session.id.clone(), hit: None };
                on_rest(d, session, shared, false)
                    .cursor_pointer()
                    .hover(|d| d.bg(cx.theme().sidebar_accent.blend(cx.theme().list_hover)))
                    .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(open.clone())))
            }),
        )
    }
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
    let (count, taken) = (tail.sent.len(), tail.taken());
    let before = if now.is_some() { taken } else { count };
    let sent = |(ix, (row, says)): (usize, &(Row, String))| {
        let next = tail.sent.get(ix + 1).map(|(_, next)| next);
        // One line is enough for those that wait for the same.
        let says = says.clone();
        let own = (ix + 1 < count && !says.is_empty() && next != Some(&says)).then(|| line(says, true));
        let space = if ix + 1 < count || now.is_some() && ix < before { theme::AFTER_YOU } else { px(0.) };
        let text = message(std::slice::from_ref(row), 0, (names.0, None), view, window, cx);
        // What is in them has the same ids in each, and in the live words beside them.
        v_flex()
            .id(("sent", row.key as u64))
            .w_full()
            .pb(space)
            .child(div().w_full().opacity(0.65).child(text))
            .children(own)
    };
    let (first, waiting): (Vec<_>, Vec<_>) = tail.sent.iter().enumerate().partition(|(ix, _)| *ix < before);
    // The last answer already has the room for its Copy button below it.
    let above = rows
        .last()
        .filter(|_| !first.is_empty())
        .map_or(px(0.), |row| between(row.you, true) - if row.you { px(0.) } else { theme::COPY });
    // The quiet line would say the same once more.
    let working = tail.working.clone().filter(|_| now.is_none_or(|now| now.picture.line.is_none()));
    let now = now.map(|now| live(rows, now, names, view, window, cx));
    let gap = now.as_ref().filter(|_| !waiting.is_empty()).map_or(px(0.), |(_, space)| theme::BEFORE_YOU - *space);
    let says = tail.sent.last().map(|(_, says)| says.clone()).filter(|says| !says.is_empty());
    let below = line(says.clone().or(working).unwrap_or_default(), says.is_some());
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
    let goes_on = row.key >= 0 && ix + 1 == rows.len() && this.lives && this.tail.taken() == 0;
    let copy = copied(rows, ix).filter(|_| row.you || !goes_on);
    let below =
        rows.get(ix + 1).map(Row::asks).or(goes_on.then_some(false)).map_or(px(0.), |next| between(row.you, next));
    // Room for the line with Copy and the time, which stands in the free space below every other answer.
    let below = if !row.you && copy.is_some() || row.ended.is_some() { below.max(theme::COPY) } else { below };
    let last = ix + 1 == rows.len();
    if let Some(edit) = this.edit_of(row) {
        let pictures = (row.pictures > 0)
            .then(|| sent_pictures(&this.rich.files, &this.shared.backend, row.key, row.pictures, cx));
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
            .child(sent_pictures(&this.rich.files, &this.shared.backend, row.key, count, cx))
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
