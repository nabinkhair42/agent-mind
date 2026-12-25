//! How many tokens the agents used, by time, agent and model. No prices: they differ by plan, and nobody writes them down.

use super::super::{Shared, icons::mark, parts};
use super::{Page, card, heading, say, still_loading};
use crate::theme;
use agentmind_desktop::app::{Tokens, Totals};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::words;
use agentmind_engine::models;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use std::time::Duration;

/// Between two looks at the numbers, while old sessions are still counted and otherwise.
const FAST: Duration = Duration::from_secs(2);
const SLOW: Duration = Duration::from_secs(10);

const TIMES: [(&str, u32); 3] = [("Today", 1), ("7 days", 7), ("30 days", 30)];

pub struct Usage {
    /// One for each of `TIMES`. None until they were read.
    totals: Option<Result<[Totals; 3], String>>,
    /// Which of them the lists of agents and models show.
    chosen: usize,
    _reading: Task<()>,
}

impl Usage {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        let reading = cx.spawn(async move |this, cx| {
            loop {
                let backend = shared.backend.clone();
                let read = move || {
                    let [a, b, c] = TIMES.map(|(_, days)| backend.usage(days));
                    Ok([a?, b?, c?])
                };
                let totals = cx.background_spawn(async move { read() }).await;
                let complete = totals.as_ref().is_ok_and(|[all, ..]: &[Totals; 3]| all.complete);
                let shown = this.update(cx, |this, cx| {
                    if this.totals.as_ref() != Some(&totals) {
                        this.totals = Some(totals);
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(if complete { SLOW } else { FAST }).await;
            }
        });
        Self { totals: None, chosen: 2, _reading: reading }
    }

    fn cards(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let all = match &self.totals {
            Some(Ok(all)) => all,
            Some(Err(why)) => {
                let why = say("usage-problem", Err(format!("The numbers cannot be read. {why}").into()), cx).py(theme::NEAR);
                return card("Tokens", None, [why.into_any_element()], None, cx);
            }
            None => return card("Tokens", None, [still_loading("usage", "Adding up the tokens", window, cx)], None, cx),
        };
        let state = (!all[0].complete).then(|| div().id("usage-state").role(Role::Status).child("Still counting older sessions").into_any_element());
        let times = TIMES.iter().zip(all).enumerate().map(|(ix, ((name, _), sum))| {
            // Most of a sum is read again and again from there, so a sum alone looks like more than it is.
            let cached = (sum.total.cached > 0).then(|| format!("{} from the cache", words::tokens(sum.total.cached)));
            row(("time", ix), div().child(*name), cached.unwrap_or_default(), &sum.total, cx)
        });
        let foot = "Counted from what the agents write down. AgentMind cannot read it for Antigravity, Kiro and Cursor.";
        let tokens = card("Tokens", state, times, Some(foot), cx);

        let (sum, chosen) = (&all[self.chosen], self.chosen);
        let picks = ToggleGroup::new("time")
            .single()
            .accessibility_label("Time")
            .gap(px(2.))
            .children(TIMES.iter().enumerate().map(|(ix, (name, _))| Toggle::new(*name).label(*name).checked(ix == chosen)))
            // A click on the present time would leave none chosen.
            .on_click(cx.listener(|this, picked: &Vec<bool>, _, cx| {
                this.chosen = picked.iter().position(|picked| *picked).unwrap_or(this.chosen);
                cx.notify();
            }));
        let agents = sum.agents.iter().map(|(name, tokens)| {
            let agent = Agent::named(name);
            let label = words::agent(agent).unwrap_or("Unknown agent");
            (h_flex().gap(theme::CLOSE).child(mark(agent, cx)).child(label), *tokens)
        });
        let models = sum.models.iter().map(|(id, tokens)| {
            let name = if id.is_empty() { "Unknown model".into() } else { models::name(id) };
            (h_flex().min_w_0().child(div().truncate().child(name)), *tokens)
        });
        let agents = rows("agent", agents, sum.total.total(), cx);
        let models = rows("model", models, sum.total.total(), cx);
        let agents = card("Agents", Some(picks.into_any_element()), agents, None, cx);
        v_flex().gap(theme::NEAR).child(tokens).child(agents).child(card("Models", Some(div().child(TIMES[chosen].0).into_any_element()), models, None, cx))
    }
}

/// One row for each, with its share of all.
fn rows(id: &'static str, all: impl Iterator<Item = (Div, Tokens)>, sum: i64, cx: &App) -> Vec<AnyElement> {
    let share = |tokens: &Tokens| match (tokens.total() * 100 + sum / 2) / sum.max(1) {
        0 => "under 1%".into(),
        share => format!("{share}%"),
    };
    let mut rows: Vec<AnyElement> = all.enumerate().map(|(ix, (name, tokens))| row((id, ix), name, share(&tokens), &tokens, cx)).collect();
    if rows.is_empty() {
        rows.push(div().py(theme::NEAR).text_color(cx.theme().muted_foreground).child("Nothing in this time.").into_any_element());
    }
    rows
}

/// A name, a quiet word about it, and its number.
fn row(id: (&'static str, usize), name: Div, about: String, tokens: &Tokens, cx: &App) -> AnyElement {
    let about = div().flex_none().text_color(cx.theme().muted_foreground).font_features(theme::numbers()).child(about);
    let row = h_flex().min_h(theme::NAV_ROW).py(theme::CLOSE).gap(theme::WIDE).child(name.flex_1());
    row.child(about).child(number(id, tokens)).into_any_element()
}

/// A short number, with all of it in a card beside the pointer.
fn number(id: (&'static str, usize), tokens: &Tokens) -> impl IntoElement + use<> {
    let (all, tokens) = (tokens.total(), *tokens);
    let whole = format!("{} tokens", words::number(all as usize));
    let shown = div().id(id).role(Role::Image).aria_label(whole).test_support().flex_none().min_w(theme::TOKENS).text_right().font_features(theme::numbers());
    shown.child(words::tokens(all)).tooltip(move |window, cx| Tooltip::element(move |_, cx| parts::tokens("All tokens", &tokens, cx)).build(window, cx))
}

impl Render for Usage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w_full().child(heading(Page::Usage, cx)).child(self.cards(window, cx))
    }
}
