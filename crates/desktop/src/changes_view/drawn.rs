use super::read::{Body, File};
use super::words::{Row, Scope};
use super::{Changes, LeaveFiles, words};
use crate::theme;
use crate::ui::popup::Item;
use crate::ui::{parts, popup, secret};
use agentmind_desktop::app::{Compare, Kind};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;

/// The kit's list tells us about Escape and passes it on. Without this it would also leave the session.
pub fn leave_files(list: Div) -> Div {
    list.key_context("FileList").on_action(|_: &LeaveFiles, _, _| {})
}

/// Whether a line belongs to the old file, and its number.
pub(super) fn number(at: &DiffLinePosition) -> (bool, usize) {
    (at.side() == DiffSide::Original, at.line())
}

pub(super) fn compares(this: &Entity<Changes>, cx: &mut App) -> Vec<popup::Row> {
    let changes = this.read(cx);
    let row = |(ix, Scope { compare, title, about })| {
        let about = match &changes.branches {
            Some((_, base)) if compare == Compare::Branch => format!("Since {base}").into(),
            _ => SharedString::from(about),
        };
        let reads = changes.reads(ix);
        let off = matches!(reads, Some(Err(_)));
        let (about, count) = match reads {
            Some(Err(why)) => (why, None),
            reads => (about, reads.and_then(Result::ok)),
        };
        let (this, now) = (this.clone(), changes.compare == compare);
        let take = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.choose(compare.clone(), window, cx))
        };
        popup::Row::Item(Item {
            name: title.into(),
            about: Some(about),
            note: count.map(|count| agentmind_desktop::words::number(count).into()),
            now,
            off,
            take: Some(Rc::new(take)),
            ..Item::default()
        })
    };
    let mut rows: Vec<_> = words::scopes().into_iter().enumerate().map(row).collect();
    let chosen = matches!(changes.compare, Compare::Against(_));
    let (beside, why) = match &changes.against {
        _ if let Some(why) = changes.away() => (Vec::new(), Some(why)),
        None => (vec![popup::Row::Soon("Looking for branches".into())], None),
        Some(Err(why)) => (Vec::new(), Some(why.clone())),
        Some(Ok(all)) if all.is_empty() => (Vec::new(), Some("There is no other branch".into())),
        Some(Ok(all)) => (all.iter().map(|name| against(this, changes, name)).collect(), None),
    };
    rows.push(popup::Row::Item(Item {
        name: "Compare against".into(),
        off: why.is_some(),
        about: Some(
            why.unwrap_or_else(|| if chosen { words::title(&changes.compare) } else { "Another branch".into() }.into()),
        ),
        now: chosen,
        beside,
        find: Some("Find a branch"),
        ..Item::default()
    }));
    rows
}

fn against(this: &Entity<Changes>, changes: &Changes, name: &str) -> popup::Row {
    let (this, compare) = (this.clone(), Compare::Against(name.into()));
    let now = changes.compare == compare;
    let take =
        move |window: &mut Window, cx: &mut App| this.update(cx, |this, cx| this.choose(compare.clone(), window, cx));
    let name = agentmind_desktop::words::branch(name).into();
    popup::Row::Item(Item { name, now, take: Some(Rc::new(take)), ..Item::default() })
}

/// The kit draws the arrow before it and the lines around it.
pub(super) fn head(
    file: &File,
    below_closed: bool,
    heads: &Rc<RefCell<Vec<(Pixels, SharedString)>>>,
    view: &Entity<Changes>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let path = file.diff.path().clone();
    let heads = heads.clone();
    let view = view.clone();
    let (label, place) = (SharedString::from(file.row.label()), path.clone());
    // What the kit leaves free around this content, so that the grey under the pointer fills the whole header.
    let (around, side) = (rems(-0.25), px(-60.));
    let fill = div()
        .absolute()
        .top(around)
        .bottom(around)
        .left(side)
        .right(rems(-0.75))
        .group_hover("head", |d| d.bg(theme.list_hover));
    // Hides the line below a closed file, next to the one above this. This header is drawn later.
    let cover = below_closed.then(|| {
        div().absolute().top(rems(-0.25)).mt(px(-2.)).left(side).right(rems(-0.75)).h(px(1.)).bg(theme.title_bar)
    });
    let why = file.closed.filter(|why| !why.is_empty());
    let why = why.map(|why| div().flex_none().text_size(theme::SMALL).text_color(theme.muted_foreground).child(why));
    let content = h_flex()
        .id("head")
        .group("head")
        .relative()
        .w_full()
        .min_w_0()
        .h(theme::FILE_HEADER)
        .gap(theme::NEAR)
        .text_size(theme::BODY)
        .role(Role::Heading)
        .aria_label(label.clone())
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .children(cover)
        .child(fill)
        .child(about(&file.row, cx).child(folder(
            file.row.from.as_ref().map_or(file.row.folder.clone(), |from| format!("renamed from {from}")),
            cx,
        )))
        .children(why)
        .child(counts(file.row.file.added as usize, file.row.file.removed as usize, cx))
        .on_prepaint(move |bounds, _, _| heads.borrow_mut().push((bounds.top(), place.clone())))
        .on_click(move |_, window, cx| view.update(cx, |this, cx| this.fold(&path, window, cx)));
    div().w_full().min_w_0().child(content)
}

/// The row is as wide as the longest line, so the text gets a width of its own.
pub(super) fn notice(file: &File, width: Pixels, reading: bool, view: &Entity<Changes>, cx: &App) -> AnyElement {
    let quiet = h_flex()
        .w(width)
        .gap(theme::NEAR)
        .px(theme::NEAR)
        .py(px(10.))
        .text_size(theme::BODY)
        .text_color(cx.theme().muted_foreground);
    match &file.body {
        Body::Waiting if reading => quiet.child("Reading the lines").into_any_element(),
        Body::Waiting => quiet.child("These lines were not read.").into_any_element(),
        Body::Nothing(why) => quiet.child(div().min_w_0().child(why.clone())).into_any_element(),
        Body::Failed(why) => {
            let (id, view) = (SharedString::from(format!("retry {}", file.diff.path())), view.clone());
            let retry = parts::starts(parts::small(parts::normal(id, "Try again")), Lucide::RefreshCw, reading);
            let retry = retry.on_click(move |_, window, cx| view.update(cx, |this, cx| this.refresh(window, cx)));
            quiet
                .child(div().min_w_0().child(format!("This file cannot be read. {why}")))
                .child(retry)
                .into_any_element()
        }
        Body::Lines => div().into_any_element(),
    }
}

pub fn note(title: Option<&'static str>, text: impl Into<SharedString>, cx: &App) -> Div {
    let text = div().id("note").role(Role::Status).text_color(cx.theme().muted_foreground).child(text.into());
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(theme::TIGHT)
        .p(theme::WIDE)
        .text_size(theme::BODY)
        .text_center()
        .children(title.map(|title| div().font_weight(FontWeight::MEDIUM).child(title)))
        .child(text.max_w(theme::MENU_WIDTH))
}

pub fn strip(icon: IconName, text: SharedString, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .id("strip")
        .role(Role::Status)
        .flex_none()
        .items_start()
        .gap(theme::CLOSE)
        .px(theme::NEAR)
        .pb(px(10.))
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small().mt(theme::MARKER))
        .child(div().flex_1().min_w_0().child(text))
}

pub(super) fn loading(cx: &App) -> impl IntoElement + use<> {
    let bar = |width: f32| parts::bar(relative(width), cx);
    let file = |head: f32, lines: &[f32]| {
        let head = h_flex()
            .h(theme::PANEL_HEADER)
            .px(theme::NEAR)
            .border_y_1()
            .border_color(cx.theme().border)
            .child(bar(head));
        v_flex().child(head).child(
            v_flex()
                .px(theme::NEAR)
                .py(theme::TIGHT)
                .children(lines.iter().map(|width| h_flex().h(theme::CODE_LINE).child(bar(*width)))),
        )
    };
    v_flex()
        .id("loading")
        .role(Role::Status)
        .aria_label("Reading the changes")
        .size_full()
        .overflow_hidden()
        .child(file(0.4, &[0.5, 0.35, 0.6, 0.7, 0.3]))
        .child(file(0.3, &[0.55, 0.45, 0.65, 0.4]))
}

/// A name that is too long loses its middle.
pub(super) fn about(row: &Row, cx: &App) -> Div {
    let theme = cx.theme();
    let (icon, color) = match row.file.kind {
        Kind::Added => (Lucide::SquarePlus, theme::added(theme)),
        Kind::Deleted => (Lucide::SquareMinus, theme::danger(theme)),
        Kind::Modified => (Lucide::SquareDot, theme.muted_foreground),
        Kind::Renamed => (Lucide::SquareArrowRight, theme.muted_foreground),
    };
    let (start, ending) = row.name.split_at(row.ending());
    h_flex()
        .flex_1()
        .min_w_0()
        .gap(theme::CLOSE)
        .child(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(color))
        .child(
            h_flex()
                .min_w_0()
                .child(div().min_w_0().child(secret::line("name", start, cx)))
                .child(div().flex_none().child(ending.to_string())),
        )
}

/// Cut at its start, because the nearest folder says the most.
pub fn folder(path: String, cx: &App) -> Div {
    let quiet =
        div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_size(theme::SMALL);
    quiet.text_color(cx.theme().muted_foreground).child(path)
}

pub(super) fn counts(added: usize, removed: usize, cx: &App) -> Div {
    let theme = cx.theme();
    let count = |sign: &str, n: usize, color| {
        (n > 0).then(|| div().text_color(color).child(format!("{sign}{}", agentmind_desktop::words::number(n))))
    };
    h_flex()
        .flex_none()
        .gap(theme::TIGHT)
        .text_size(theme::SMALL)
        .font_features(theme::numbers())
        .children(count("+", added, theme::added(theme)))
        .children(count("−", removed, theme::danger(theme)))
}
