//! The card of one session.

use super::{Board, quiet};
use crate::theme;
use crate::ui::icons::{self, mark};
use crate::ui::parts::{self, Tone, sign};
use crate::ui::preview::here;
use crate::ui::session_menu::{self, Asked, Of, What};
use crate::ui::{now, panel, secret};
use agentmind_desktop::app::{Size as Changed, no_answer};
use agentmind_desktop::board::Column;
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;

/// The computer of a session, and whether it is this one.
pub(super) struct Device {
    here: bool,
    name: SharedString,
}

/// What a card shows that is not of the session itself.
#[derive(Clone, Copy)]
pub(super) struct Marks {
    pub(super) unread: bool,
    pub(super) selected: bool,
}

/// Whether a row is at an end of its column.
pub(super) struct Ends {
    pub(super) first: bool,
    pub(super) last: bool,
}

impl Board {
    pub(super) fn device(&self, session: &Session) -> Option<Device> {
        match words::computer(session) {
            Some(name) => Some(Device { here: false, name: name.to_string().into() }),
            None => self.several.then(|| Device { here: true, name: here(&self.shared).into() }),
        }
    }

    /// What a card says beside the agent's mark. On the board of one project its name would be on every card.
    pub(super) fn place_name(&self, session: &Session) -> String {
        let agent = words::agent(session.agent).filter(|_| self.project.is_some());
        agent.unwrap_or_else(|| words::project(&session.project)).into()
    }

    pub(super) fn card(
        &self,
        session: &Session,
        column: Column,
        Marks { unread, selected }: Marks,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let size = self.sizes.get(&session.id).and_then(|(_, size)| *size);
        let credit = words::out_of_credit(session, &self.today);
        let silent = session.needs_you.is_none() && session.failed.as_deref().is_some_and(no_answer);
        let ask = |what| Asked { id: session.id.clone(), what, at: None };
        let ways = match credit {
            _ if silent => vec![self.way_out(ask(What::SendAgain), None, cx)],
            None => Vec::new(),
            Some(_) => {
                let accounts = self.shared.other_accounts(session).into_iter().map(|login| {
                    (Asked { at: login.id.clone(), ..ask(What::OtherAccount) }, Some(words::go_on_as(&login)))
                });
                let next = self.shared.next_agent(session).map(|_| (ask(What::HandOver), None));
                accounts.chain(next).map(|(asked, name)| self.way_out(asked, name, cx)).collect()
            }
        };
        // Their words begin where those above them do. A line of its own, because a card has no room for both in one.
        let ways = (!ways.is_empty())
            .then(|| h_flex().flex_wrap().px(theme::NEAR - theme::TIGHT).pb(theme::TIGHT).children(ways));
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let latest = &session.latest;

        let (lines, color) = if column == Column::NeedsYou { (3, theme.foreground) } else { (2, quiet) };
        let said = match column {
            Column::NeedsYou if session.needs_you.is_none() => session.followup.as_deref().unwrap_or_default(),
            Column::NeedsYou => latest.ask.as_deref().unwrap_or(&latest.line),
            _ => &latest.line,
        };
        // The session itself waits, and only its agents work.
        let waits = column == Column::Working && !session.works();
        let doing = latest.file.as_deref().filter(|_| column == Column::Working && !waits).map(words::short_path);
        let agents = words::agents_working(session);
        let broke = words::broke(session).then_some(words::BROKE);
        let line = agents.as_deref().map(|agents| behind_line(agents, assets::IconName::Bot, waits, cx));
        let behind = words::behind(session);
        let behind_it = behind.as_deref().map(|what| behind_line(what, assets::IconName::SquareTerminal, false, cx));
        let body = if column == Column::Working && !waits {
            now_line(doing.as_deref(), said, cx)
        } else {
            div().mt(theme::TIGHT).text_color(color).child(secret::lines("said", said, lines, cx))
        };
        let footer = footer(session, column, size, credit.as_deref(), cx);

        let title = SharedString::from(session.title.clone());
        // Inside the card, because the column cuts off what is beside it.
        let ring = || div().absolute().inset_0().rounded(theme::TRAY_RADIUS).border_2().border_color(theme.ring);
        let asks = words::asks(session).unwrap_or_default();
        let device = self.device(session);
        pressable(
            session,
            &[
                doing.as_deref().unwrap_or(said),
                &agents.unwrap_or_default(),
                &behind.unwrap_or_default(),
                asks,
                credit.as_deref().or(broke).unwrap_or_default(),
                if unread { "Unread" } else { "" },
            ],
        )
        .child(
            panel::tray(cx)
                .relative()
                .group_hover("card", |d| d.bg(theme.muted.blend(theme.list_hover)))
                .child(
                    small(cx)
                        .pt(px(5.))
                        .pb(px(7.))
                        .child(mark(session.agent, cx))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(6.))
                                .child(name_of(self.place_name(session), device.is_some(), session))
                                .children(icons::worktree(session, cx))
                                .children(device.map(|device| computer(device, cx))),
                        )
                        .children(unread.then(|| new(cx)))
                        .child(div().flex_none().font_features(theme::numbers()).child(words::ago(session.at, now()))),
                )
                .child(
                    panel::surface(cx)
                        .group_hover("card", |d| d.bg(theme.popover.blend(theme.list_hover)))
                        .p(theme::NEAR)
                        .text_size(theme::BODY)
                        .line_height(px(20.))
                        .child(
                            div()
                                .id("title")
                                .font_weight(FontWeight::MEDIUM)
                                .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                                .child(secret::lines("title", &session.title, 2, cx)),
                        )
                        .child(body)
                        .children(line)
                        .children(behind_it),
                )
                .children(footer.map(|f| f.pt(px(7.)).pb(theme::TIGHT)))
                .children(ways)
                .when(selected, |d| d.child(ring())),
        )
    }

    /// The way out of used-up credit or of silence, in words as quiet as those above it.
    fn way_out(&self, asked: Asked, name: Option<String>, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().muted_foreground;
        let name = name.unwrap_or_else(|| session_menu::face(asked.what, &asked.id, &self.shared).0.into());
        let button = parts::quiet(SharedString::from(name.clone()), name)
            .xsmall()
            .h(px(20.))
            .px(theme::TIGHT)
            .rounded(theme::MENU_ROW_RADIUS)
            .text_color(quiet);
        let button = button.on_click(cx.listener(move |_, _, _, cx| cx.emit(asked.clone())));
        // A click here is not one on the card.
        div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(button)
    }

    pub(super) fn with_menu(
        &self,
        card: Stateful<Div>,
        session: &Arc<Session>,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let whose = Of::Session(session.clone());
        self.menus.of(card, &cx.entity(), whose, selected, &self.shared).test_support().into_any_element()
    }
}

/// What both kinds of card share: the name for screen readers, and that it can be clicked.
fn pressable(session: &Session, more: &[&str]) -> Stateful<Div> {
    let ago = words::ago(session.at, now());
    let mut label = vec![session.title.as_str(), words::project(&session.project), &ago];
    label.extend(words::agent(session.agent));
    label.extend(session.account.as_ref().map(|account| &*account.name));
    label.extend(words::computer(session));
    let worktree = words::worktree(session);
    label.extend(worktree.as_deref());
    label.extend(more);
    label.retain(|part| !part.is_empty());
    div()
        .id(ElementId::Name(session.id.clone().into()))
        .role(Role::Button)
        .aria_label(label.join(", "))
        .w_full()
        .group("card")
        .cursor_pointer()
}

/// The project keeps its room; the computer beside it is cut first. A long account gives way before the project does.
fn name_of(place: String, shares: bool, session: &Session) -> Div {
    // The usual one goes without saying.
    let account = session.account.as_ref().filter(|account| account.id.is_some());
    let account = account.map(|account| format!("· {}", account.name));
    let name = div().min_w_0().truncate().child(place);
    let account =
        account.map(|account| div().min_w_0().flex_shrink(100.).max_w(theme::BRANCH).truncate().child(account));
    h_flex()
        .min_w_0()
        .when(shares, |d| d.flex_none().max_w(relative(0.7)))
        .gap(theme::TIGHT)
        .child(name)
        .children(account)
}

pub(super) fn computer(Device { here, name }: Device, cx: &App) -> impl IntoElement + use<> {
    let icon = icons::computer(here).with_size(px(13.)).text_color(cx.theme().muted_foreground);
    h_flex().min_w_0().gap(theme::TIGHT).child(icon.flex_none()).child(div().min_w_0().truncate().child(name))
}

pub(super) fn finished(
    session: &Session,
    place: String,
    device: Option<Device>,
    Marks { unread, selected }: Marks,
    Ends { first, last }: Ends,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let commits = match session.latest.commits {
        // Nobody else says that it waits for a session that is closed or offline.
        _ if session.queued > 0 => waiting(session),
        _ if words::broke(session) => words::BROKE.into(),
        0 => String::new(),
        n => words::count(n, "commit"),
    };
    let follow_ups = if session.queued > 0 { "Follow-ups" } else { "" };
    pressable(session, &[follow_ups, &commits, if unread { "Unread" } else { "" }])
        .h(theme::FINISHED_ROW)
        .relative()
        .px(theme::NEAR)
        .flex()
        .pt(px(9.))
        .gap(theme::CLOSE)
        // The first and the last row follow the corners of the surface, which does not cut them off.
        .when(first, |d| d.rounded_t(theme::SURFACE_RADIUS))
        .when(last, |d| d.rounded_b(theme::SURFACE_RADIUS))
        .when(!last, |d| d.border_b_1().border_color(theme.sidebar_accent))
        .hover(|d| d.bg(theme.list_hover))
        .when(selected, |d| {
            d.child(div().absolute().inset_0().rounded(theme::SURFACE_RADIUS).border_2().border_color(theme.ring))
        })
        .child(div().pt(theme::TIGHT).child(mark(session.agent, cx)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap(theme::CLOSE)
                        .text_size(theme::BODY)
                        .line_height(px(20.))
                        .child(div().flex_1().min_w_0().child(secret::line("title", &session.title, cx)))
                        .children(unread.then(|| new(cx)))
                        .child(quiet(words::ago(session.at, now()), cx)),
                )
                .child(
                    h_flex()
                        .gap(px(6.))
                        .text_size(theme::SMALL)
                        .line_height(px(16.))
                        .text_color(theme.muted_foreground)
                        // Together they take what the commits leave, so a long name is cut and nothing goes past the edge.
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(6.))
                                .child(name_of(place, device.is_some(), session))
                                .children(icons::worktree(session, cx))
                                .children(device.map(|device| computer(device, cx))),
                        )
                        .child(quiet(commits, cx).when(words::broke(session), |d| d.text_color(theme::danger(theme)))),
                ),
        )
}

/// A row of small words above and below what a card says.
fn small(cx: &App) -> Div {
    h_flex()
        .px(theme::NEAR)
        .gap(theme::CLOSE)
        .text_size(theme::SMALL)
        .line_height(px(16.))
        .text_color(cx.theme().muted_foreground)
}

/// The agents that work for the session. Its own mark moves when the session itself `waits` for them.
fn behind_line(what: &str, icon: assets::IconName, waits: bool, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    let icon = Icon::new(icon).with_size(theme::SMALL).text_color(quiet);
    let icon = if waits { sign(Tone::Busy, cx) } else { div().flex_none().child(icon).into_any_element() };
    h_flex()
        .mt(theme::TIGHT)
        .gap(theme::CLOSE)
        .text_color(quiet)
        .child(icon)
        .child(div().min_w_0().truncate().child(what.to_string()))
}

/// What the session does now: the file it edited, or its words.
fn now_line(doing: Option<&str>, said: &str, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    let what = match doing {
        Some(file) => h_flex()
            .min_w_0()
            .gap(theme::TIGHT)
            .child(div().flex_none().text_color(quiet).child("Edited"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(theme::SMALL)
                    .child(agentmind_desktop::app::shown_path(file)),
            )
            .into_any_element(),
        None => div().min_w_0().flex_1().text_color(quiet).child(secret::line("doing", said, cx)).into_any_element(),
    };
    h_flex().mt(theme::CLOSE).gap(theme::CLOSE).child(sign(Tone::Busy, cx)).child(what)
}

/// The last row of a card: what the person has to know or do, or what came of the work.
fn footer(session: &Session, column: Column, size: Option<Changed>, credit: Option<&str>, cx: &App) -> Option<Div> {
    let theme = cx.theme();
    let followup = session.followup.as_deref().unwrap_or_default();
    let broke = words::broke(session).then_some(words::BROKE);
    match column {
        Column::NeedsYou => words::asks(session).map(|asks| {
            let tone = Tone::of(session);
            small(cx)
                .child(sign(tone, cx))
                .child(div().min_w_0().truncate().text_color(tone.color(theme)).child(asks.to_string()))
        }),
        _ if let Some(why) = credit.or(broke) => {
            let count = (session.queued > 0).then(|| div().flex_none().child(waiting(session)));
            let words = div().min_w_0().flex_1().truncate().child(why.to_string());
            Some(
                small(cx)
                    .children(broke.map(|_| sign(Tone::Bad, cx)))
                    .child(words.when(broke.is_some(), |d| d.text_color(theme::danger(theme))))
                    .children(count),
            )
        }
        _ if !followup.is_empty() => Some(
            small(cx)
                .child(Icon::new(assets::IconName::CornerDownRight).with_size(theme::SMALL_ICON).flex_none())
                .child(div().min_w_0().flex_1().child(secret::line("followup", followup, cx)))
                .when(session.queued > 1, |d| {
                    d.child(div().flex_none().font_features(theme::numbers()).child(format!("+{}", session.queued - 1)))
                }),
        ),
        // The number of files is known at once. The lines join it later, in the same row.
        Column::Ready if session.latest.files > 0 => {
            let size = size.unwrap_or(Changed { files: session.latest.files, added: 0, removed: 0 });
            Some(small(cx).child(panel::size(size.files, size.added, size.removed, cx)))
        }
        _ => None,
    }
}

fn waiting(session: &Session) -> String {
    format!("{} waiting", words::number(session.queued))
}

/// The dot has its word beside it only under the pointer; a card has no room for more.
pub(super) fn new(cx: &App) -> Stateful<Div> {
    div()
        .flex_none()
        .id("unread")
        .child(sign(Tone::You, cx))
        .tooltip(|window, cx| Tooltip::new("Unread").build(window, cx))
}
