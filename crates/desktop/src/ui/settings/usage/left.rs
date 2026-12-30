use super::super::super::panel;
use super::super::named;
use super::sign;
use crate::theme;
use agentmind_desktop::app::{Allowance, Span};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    pub left: Allowance,
    /// The names of its devices.
    pub on: Vec<String>,
}

/// `left` by the number of its device, and `devices` with the number, name and agents of each, only those that are
/// shown. A subscription that two devices name with the same login stands once, with both names and the newer numbers.
/// Every agent of a device has a card, also one that tells nothing.
pub fn gather(left: &[(i64, &Allowance)], devices: &[(i64, String, Vec<Agent>)]) -> Vec<Card> {
    let name = |n: i64| devices.iter().find(|(m, ..)| *m == n).map(|(_, name, _)| name.clone()).unwrap_or_default();
    let mut all: Vec<Card> = Vec::new();
    for (n, left) in left {
        let login = email(left).filter(|email| !email.is_empty());
        match all.iter_mut().find(|card| card.left.agent == left.agent && login.is_some() && email(&card.left) == login)
        {
            Some(card) => {
                card.on.push(name(*n));
                if left.at > card.left.at {
                    (card.left.at, card.left.windows) = (left.at, left.windows.clone());
                }
            }
            None => all.push(Card { left: (*left).clone(), on: vec![name(*n)] }),
        }
    }
    for (n, device, agents) in devices {
        let silent = agents.iter().filter(|agent| !left.iter().any(|(m, left)| m == n && left.agent == **agent));
        all.extend(silent.map(|agent| Card {
            left: Allowance { agent: *agent, account: None, at: 0, windows: Vec::new() },
            on: vec![device.clone()],
        }));
    }
    all
}

fn email(left: &Allowance) -> Option<&str> {
    left.account.as_ref().map(|account| &*account.who.email)
}

/// `devices`: whether the cards say theirs.
pub fn cards(all: Vec<Card>, devices: bool, now: i64, cx: &App) -> Vec<AnyElement> {
    // Always a grid of three, so one alone is as wide as each of three. In a narrow window fewer fit.
    let empty = if all.is_empty() { 0 } else { 2 };
    let empty = (0..empty).map(|_| div().flex_1().min_w(theme::LEFT_CARD).px(theme::TIGHT).into_any_element());
    all.into_iter().map(|one| card(one, devices, now, cx).into_any_element()).chain(empty).collect()
}

fn card(Card { left, on }: Card, devices: bool, now: i64, cx: &App) -> impl IntoElement + use<> {
    let name = words::with_account(words::agent(Some(left.agent)).unwrap_or_default(), left.account.as_ref());
    let on = devices.then(|| on.join(", ")).filter(|on| !on.is_empty());
    let [id, label] = [
        format!("left-{name}-{}", on.as_deref().unwrap_or_default()),
        format!("What is left of {name}{}", on.as_ref().map(|on| format!(" on {on}")).unwrap_or_default()),
    ];
    let told = words::told(&left, now).map(|told| div().flex_none().child(told).into_any_element());
    let quiet = cx.theme().muted_foreground;
    let title = h_flex()
        .min_w_0()
        .gap(theme::CLOSE)
        .child(sign(Some(left.agent), cx))
        .child(div().truncate().child(name))
        .children(on.map(|on| div().flex_none().text_color(quiet).child(on)));
    let rows = left.windows.iter().map(|window| row(window, now, cx));
    let nothing = left.windows.is_empty().then(|| div().text_color(quiet).child(words::nothing_left(left.agent)));
    panel::tray(cx)
        .id(SharedString::from(id))
        .role(Role::Group)
        .aria_label(label)
        .flex_1()
        .min_w(theme::LEFT_CARD)
        .child(named(title, told, cx))
        // Beside a panel with more rows it is as high as that one.
        .child(panel::surface(cx).flex_1().p(theme::NEAR).gap(theme::NEAR).children(rows).children(nothing))
        .test_support()
}

fn row(window: &Span, now: i64, cx: &App) -> Div {
    let theme = cx.theme();
    let words = h_flex().flex_wrap().justify_between().gap_x(theme::NEAR).child(words::span(window.minutes)).child(
        div().text_color(theme.muted_foreground).font_features(theme::numbers()).child(words::used(window, now)),
    );
    // An empty bar would say that nothing is used.
    let bar = window.used.map(|used| {
        let used =
            div().h_full().rounded_full().bg(theme::filling(used, theme)).w(relative(used.min(100) as f32 / 100.));
        div().h(theme::TIGHT).rounded_full().bg(theme.muted).child(used)
    });
    v_flex().gap(theme::ROW_SIDE).child(words).children(bar)
}

#[cfg(test)]
mod tests {
    use super::{Agent, Allowance, Span, gather};
    use agentmind_desktop::app::{Login, Who};

    #[test]
    fn one_subscription_on_two_devices_is_one_card_and_a_silent_agent_has_one_too() {
        let login = |name: &str, email: &str| Login {
            id: Some(name.into()),
            name: name.into(),
            who: Who { email: email.into(), ..Who::default() },
            ..Login::default()
        };
        let left = |account: Login, at: i64| Allowance {
            agent: Agent::Claude,
            account: Some(account),
            at,
            windows: vec![Span { minutes: 300, used: Some(at), until: None }],
        };
        let [max, pro, there, unknown] = [
            left(login("Max", "max@shop.test"), 1),
            left(login("Pro", "pro@shop.test"), 2),
            left(login("Pro at home", "pro@shop.test"), 3),
            left(login("New", ""), 4),
        ];
        let devices = [(0, "Mac".into(), vec![Agent::Claude, Agent::Copilot]), (1, "PC".into(), vec![Agent::Claude])];
        let all = gather(&[(0, &max), (0, &pro), (1, &there), (0, &unknown), (1, &unknown)], &devices);
        let seen: Vec<_> = all
            .iter()
            .map(|card| {
                (card.left.agent, card.left.account.as_ref().map(|a| &*a.name), card.on.join(", "), card.left.at)
            })
            .collect();
        assert_eq!(
            seen,
            [
                (Agent::Claude, Some("Max"), "Mac".into(), 1),
                (Agent::Claude, Some("Pro"), "Mac, PC".into(), 3),
                (Agent::Claude, Some("New"), "Mac".into(), 4),
                (Agent::Claude, Some("New"), "PC".into(), 4),
                (Agent::Copilot, None, "Mac".into(), 0),
            ]
        );
    }
}
