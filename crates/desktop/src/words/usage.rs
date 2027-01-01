use super::{ago, count, number, time, tokens};
use crate::app::{Allowance, Span};
use crate::graph::{Agent, Session};
use std::sync::Arc;

/// How old the numbers of a subscription can be before they say so, in seconds.
const FRESH: i64 = 15 * 60;
const DAY: i64 = 86_400;

/// Which of the agents of these sessions are missing on the page, so that nobody takes them for unused.
pub fn no_tokens(sessions: &[Arc<Session>]) -> Option<String> {
    let mut silent = vec![Agent::Antigravity, Agent::Kiro, Agent::Cursor];
    silent.retain(|agent| sessions.iter().any(|session| session.agent == Some(*agent)));
    let (last, others) = silent.split_last()?;
    if others.is_empty() {
        return Some(format!("{} writes down no tokens, so it is missing here.", last.title()));
    }
    let others = others.iter().map(|agent| agent.title()).collect::<Vec<_>>().join(", ");
    Some(format!("{others} and {} write down no tokens, so they are missing here.", last.title()))
}

/// Millionths of a dollar as "$1,204.50", and "<$0.01" for what would round to nothing.
pub fn money(n: i64) -> String {
    let cents = (n.max(0) + 5000) / 10_000;
    if n > 0 && cents == 0 { "<$0.01".into() } else { format!("${}.{:02}", number(cents as usize / 100), cents % 100) }
}

/// The same for the lines of a chart, which are round: "$0.025", "$250", "$2.5k".
pub fn money_short(n: i64) -> String {
    let dollars = n.max(0) as f64 / 1e6;
    match n {
        1_000_000_000.. => format!("${}", tokens(dollars as i64)),
        _ if n % 1_000_000 == 0 => format!("${dollars}"),
        _ if n % 10_000 == 0 => format!("${dollars:.2}"),
        _ => format!("${dollars}"),
    }
}

pub fn span(minutes: i64) -> String {
    match minutes {
        0 => "Spending limit".into(),
        10_080 => "Week".into(),
        m if m % 1440 == 0 => count((m / 1440) as usize, "day"),
        m if m % 60 == 0 => count((m / 60) as usize, "hour"),
        m => format!("{m} min"),
    }
}

/// "62% used, new at 14:05", "31% used, new on Friday".
pub fn used(span: &Span, now: i64) -> String {
    let Some(used) = span.used else { return "Began anew, not known yet".into() };
    let new = span.until.as_ref().map(|until| {
        let (on, when) = renews(until, now);
        format!(", new {on} {when}")
    });
    format!("{used}% used{}", new.unwrap_or_default())
}

/// "until 14:05", "until Friday": when a limit that is used up begins anew.
pub fn until(until: &(i64, String), now: i64) -> String {
    format!("until {}", renews(until, now).1)
}

/// "38% left, new at 14:05": the limit that is nearest to its end, as the status bar says it.
pub fn left_in(span: &Span, now: i64) -> Option<String> {
    let used = span.used?;
    let new = span.until.as_ref().map(|until| {
        let (on, when) = renews(until, now);
        format!(", new {on} {when}")
    });
    Some(format!("{}% left{}", (100 - used).max(0), new.unwrap_or_default()))
}

/// The word before the time, and the time.
fn renews((until, at): &(i64, String), now: i64) -> (&'static str, String) {
    match until - now {
        // The clock is enough: it does not come twice before that.
        0..DAY => ("at", at.split_once(' ').map_or("", |(_, clock)| clock).into()),
        left if left < 6 * DAY => ("on", super::moment(at).split(',').next().unwrap_or_default().into()),
        _ => ("on", time(at.split(' ').next().unwrap_or_default(), "")),
    }
}

/// "3 h ago". None while the numbers are fresh, and when nothing was told: then `at` is 0.
pub fn told(left: &Allowance, now: i64) -> Option<String> {
    (left.at > 0 && now - left.at >= FRESH).then(|| format!("{} ago", ago(left.at, now)))
}

/// On the card of an agent that told nothing about its limits. Only Claude Code and Codex tell them.
pub fn nothing_left(agent: Agent) -> &'static str {
    if matches!(agent, Agent::Claude | Agent::Codex) { "Not known yet" } else { "Does not say what is left" }
}

/// "Mac: as of 3 h ago", for another device whose numbers are that old. None while they are fresh.
pub fn as_of(device: &str, heard: i64, now: i64) -> Option<String> {
    (now - heard >= FRESH).then(|| format!("{device}: as of {} ago", ago(heard, now)))
}

/// "5 hours 62%, week 31% used · 3 h ago". None when nothing is known now.
pub fn left(left: &Allowance, now: i64) -> Option<String> {
    let known = left.windows.iter().filter_map(|window| Some(format!("{} {}%", span(window.minutes), window.used?)));
    let known =
        known.enumerate().map(|(ix, one)| if ix > 0 { one.to_lowercase() } else { one }).collect::<Vec<_>>().join(", ");
    (!known.is_empty())
        .then(|| [Some(format!("{known} used")), told(left, now)].into_iter().flatten().collect::<Vec<_>>().join(" · "))
}
