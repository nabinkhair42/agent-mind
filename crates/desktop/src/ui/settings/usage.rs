//! How many tokens the agents used, over time, by type, agent and model, as on the page of T3 Code. No prices: they differ
//! by plan, and nobody writes them down.

mod chart;

use super::super::model_menu;
use super::super::session_menu::roomy;
use super::super::{Shared, icons, parts, picker};
use super::{Page, choice, heading, say, still_loading};
use crate::theme;
use agentmind_desktop::app::{Past, Reply, Used, Sums};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::words;
use agentmind_engine::models;
use gpui_kit::base::Side;
use gpui_kit::component::button::{Button, Toggle, ToggleGroup};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::table::{Table, TableBody, TableCell, TableHead, TableHeader, TableRow};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// Between two looks at the numbers, while old sessions are still counted and otherwise.
const FAST: Duration = Duration::from_secs(2);
const SLOW: Duration = Duration::from_secs(10);
/// A long time in a large history takes a moment to add up, and most of the time nobody is doing that.
const REST: u32 = 20;
/// The least that the sign of a refresh turns, so that a click can be seen to have done something.
const TURN: Duration = Duration::from_millis(400);

const TIMES: [(&str, Past); 4] = [("Past 24h", Past::Hours(24)), ("7 days", Past::Days(7)), ("30 days", Past::Days(30)), ("90 days", Past::Days(90))];

/// The tokens, and the names of the computers by number, this one first.
type Read = (Used, Vec<(i64, String)>);

pub struct Usage {
    shared: Shared,
    /// One for each of `TIMES` that was read.
    read: [Option<Read>; 4],
    /// Which of them the person chose, and which one the page shows until that is read.
    chosen: usize,
    shown: usize,
    /// All of them for None.
    agent: Option<String>,
    computer: Option<i64>,
    /// What `shown`, `agent` and `computer` leave.
    sums: Sums,
    /// The table has the hours or days, not the models.
    by_time: bool,
    failed: Option<String>,
    turning: bool,
    reading: Task<()>,
}

impl Usage {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            shared,
            read: Default::default(),
            chosen: 0,
            shown: 0,
            agent: None,
            computer: None,
            sums: Sums::default(),
            by_time: false,
            failed: None,
            turning: false,
            reading: Task::ready(()),
        };
        this.look(cx);
        this
    }

    /// Reads the chosen time now, and then again and again.
    fn look(&mut self, cx: &mut Context<Self>) {
        let (backend, ix) = (self.shared.backend.clone(), self.chosen);
        self.turning = true;
        self.reading = cx.spawn(async move |this, cx| {
            let mut turn = Some(cx.background_executor().timer(TURN));
            loop {
                let (backend, begun) = (backend.clone(), Instant::now());
                let read = cx.background_spawn(async move { backend.usage(TIMES[ix].1) }).await;
                let took = begun.elapsed();
                let wait = if read.as_ref().is_ok_and(|(used, _)| used.complete) { SLOW } else { FAST };
                if this.update(cx, |this, cx| this.show(ix, read, cx)).is_err() {
                    return;
                }
                if let Some(turn) = turn.take() {
                    turn.await;
                    let _ = this.update(cx, |this, cx| {
                        this.turning = false;
                        cx.notify();
                    });
                }
                cx.background_executor().timer(wait.max(took * REST)).await;
            }
        });
        cx.notify();
    }

    fn show(&mut self, ix: usize, read: Reply<Read>, cx: &mut Context<Self>) {
        match read {
            Ok(read) => {
                if self.shown == ix && self.failed.is_none() && self.read[ix].as_ref() == Some(&read) {
                    return;
                }
                // A computer that left the team.
                if self.computer.is_some_and(|n| !read.1.iter().any(|(one, _)| *one == n)) {
                    self.computer = None;
                }
                (self.read[ix], self.shown, self.failed) = (Some(read), ix, None);
            }
            // What is there already stays.
            Err(why) => self.failed = Some(why),
        }
        self.add_up(cx);
    }

    fn add_up(&mut self, cx: &mut Context<Self>) {
        if let Some((used, _)) = &self.read[self.shown] {
            self.sums = used.sums(self.agent.as_deref(), self.computer);
        }
        cx.notify();
    }

    /// The name of the page, whose tokens it shows, of which time, and the button that reads them again.
    fn top(&self, cx: &Context<Self>) -> Div {
        let chosen = self.chosen;
        let times = ToggleGroup::new("time")
            .accessibility_label("Time")
            .children(TIMES.iter().enumerate().map(|(ix, (name, _))| Toggle::new(*name).label(*name).checked(ix == chosen)))
            // A click on the present time would leave none chosen.
            .on_click(cx.listener(|this, picked: &Vec<bool>, _, cx| {
                if let Some(ix) = picked.iter().position(|picked| *picked) {
                    this.chosen = ix;
                    if this.read[ix].is_some() {
                        this.shown = ix;
                        this.add_up(cx);
                    }
                    this.look(cx);
                }
            }));
        let again = parts::icon("refresh", assets::IconName::RefreshCw, "Refresh").loading(self.turning).mr(-theme::CLOSE);
        let again = again.when(self.turning, |b| b.icon(parts::spinner(theme::ICON, cx.theme().muted_foreground))).on_click(cx.listener(|this, _, _, cx| this.look(cx)));
        let menus = self.read[self.shown].as_ref().map(|(used, computers)| {
            let agent = |name: &str| (Some(name.to_string()), SharedString::from(words::agent(Agent::named(name)).unwrap_or("Unknown agent")), icons::agent(Agent::named(name)));
            let mut agents: Vec<_> = used.sums(None, None).agents.iter().map(|(name, ..)| agent(name)).collect();
            if let Some(name) = self.agent.as_ref().filter(|name| !agents.iter().any(|(one, ..)| one.as_ref() == Some(name))) {
                agents.push(agent(name));
            }
            agents.insert(0, (None, "All agents".into(), Icon::new(assets::IconName::Bot)));
            let mut from: Vec<_> = computers.iter().map(|(n, name)| (Some(*n), name.clone().into(), icons::computer(*n == computers[0].0))).collect();
            from.insert(0, (None, "All computers".into(), Icon::new(assets::IconName::Monitor)));
            let agents = menu("Agents", agents, self.agent.clone(), |this, agent| this.agent = agent, cx);
            // Without a team there is nothing to choose.
            let from = (computers.len() > 1).then(|| menu("Computers", from, self.computer, |this, computer| this.computer = computer, cx));
            h_flex().min_w_0().gap(theme::TIGHT).child(agents).children(from)
        });
        let left = h_flex().min_w_0().gap(theme::NEAR).child(heading(Page::Usage, cx).p_0()).children(menus);
        let right = h_flex().flex_none().gap(theme::CLOSE).child(choice(times, cx)).child(again);
        h_flex().flex_wrap().justify_between().gap_x(theme::NEAR).gap_y(theme::CLOSE).pt(theme::NEAR).pb(theme::WIDE).child(left).child(right)
    }

    /// The total with the part of each agent, and beside it the chart.
    fn total(&self, used: &Used, cx: &App) -> Div {
        let (sums, quiet) = (&self.sums, cx.theme().muted_foreground);
        let counting = (!used.complete).then(|| div().id("usage-state").role(Role::Status).child("Still counting older sessions"));
        let below = v_flex().text_color(quiet).child(format!("tokens in {}", words::count(sums.sessions, "session"))).children(counting);
        let total = number("total", sums.total.total()).text_size(theme::TOTAL).line_height(theme::TOTAL_LINE).font_weight(FontWeight::MEDIUM);
        let agents = sums.agents.iter().enumerate().map(|(ix, (name, tokens, sessions))| {
            let agent = Agent::named(name);
            let name = h_flex().min_w_0().gap(theme::CLOSE).child(sign(agent, cx)).child(div().truncate().child(words::agent(agent).unwrap_or("Unknown agent")));
            let share = format!("{} · {}", words::share(tokens.total(), sums.total.total()), words::count(*sessions, "session"));
            v_flex()
                .gap(px(2.))
                .child(h_flex().justify_between().gap(theme::NEAR).child(name).child(number(("agent", ix), tokens.total())))
                .child(div().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).child(share))
        });
        let left = v_flex().flex_none().w(theme::USAGE_TOTAL).child(h_flex().child(total)).child(below).child(v_flex().pt(theme::WIDE).gap(theme::APART).children(agents));
        let values: Vec<i64> = sums.times.iter().map(|tokens| tokens.total()).collect();
        let name = title("chart-title", format!("Tokens by {}", self.each()));
        let right = v_flex().flex_1().min_w(theme::LEAST_CHART).gap(theme::APART).child(name).child(chart::draw(&used.times, &values, cx));
        h_flex().flex_wrap().items_start().gap_x(theme::WIDE * 2.).gap_y(theme::WIDE).child(left).child(right)
    }

    /// What the chart and the table have one of.
    fn each(&self) -> &'static str {
        if matches!(TIMES[self.shown].1, Past::Hours(_)) { "hour" } else { "day" }
    }

    fn sums(&self, cx: &App) -> Div {
        let all = &self.sums.total;
        let columns = [("Processed", all.total()), ("Cached input", all.cached), ("Uncached input", all.fresh), ("Output", all.output)].map(|(name, n)| {
            let n = number(name, n).text_size(theme::SUM).font_weight(FontWeight::MEDIUM);
            v_flex().flex_1().min_w(theme::KIND).gap(px(2.)).child(div().text_color(cx.theme().muted_foreground).child(name)).child(h_flex().child(n))
        });
        section(title("totals-title", "Totals"), h_flex().flex_wrap().gap(theme::APART).children(columns))
    }

    /// One bar of four greys. The words below it say the same, in the same order.
    fn kinds(&self, cx: &App) -> Div {
        let (all, greys) = (&self.sums.total, theme::kinds(cx.theme()));
        let kinds = [("Input", all.fresh), ("Cache read", all.cached), ("Cache write", all.written), ("Output", all.output)];
        let parts = kinds.iter().zip(greys).filter(|((_, n), _)| *n > 0).map(|((_, n), grey)| {
            // A small part can still be seen, and the others give the room for it.
            div().h_full().flex_basis(relative(*n as f32 / all.total() as f32)).flex_shrink_1().min_w(theme::LEAST_KIND).rounded(px(2.)).bg(grey)
        });
        let bar = div().flex().w_full().h(theme::KINDS).gap(px(2.)).rounded(theme::SMALL_RADIUS).overflow_hidden().children(parts);
        let legend = kinds.iter().zip(greys).map(|((name, n), grey)| {
            let mark = div().flex_none().size(theme::CLOSE).rounded(px(2.)).bg(grey);
            h_flex().gap(theme::CLOSE).child(mark).child(div().text_color(cx.theme().muted_foreground).child(*name)).child(number(*name, *n))
        });
        section(title("kinds-title", "By type"), v_flex().gap(theme::NEAR).child(bar).child(h_flex().flex_wrap().gap_x(theme::WIDE).gap_y(theme::TIGHT).children(legend)))
    }

    fn table(&self, used: &Used, cx: &Context<Self>) -> Div {
        let (hours, by_time) = (self.each() == "hour", self.by_time);
        let second = if hours { "Hour" } else { "Day" };
        let by = ToggleGroup::new("breakdown")
            .accessibility_label("Breakdown by")
            .children([("Model", false), (second, true)].map(|(name, time)| Toggle::new(name).label(name).checked(time == by_time)))
            .on_click(cx.listener(|this, picked: &Vec<bool>, _, cx| {
                this.by_time = picked.get(1).copied().filter(|_| picked.contains(&true)).unwrap_or(this.by_time);
                cx.notify();
            }));
        let all = self.sums.total.total();
        let rows: Vec<(Option<Option<Agent>>, String, i64)> = if by_time {
            let today = used.times.last().and_then(|last| last.split(' ').next()).unwrap_or_default();
            let times = used.times.iter().zip(&self.sums.times).rev().filter(|(_, tokens)| tokens.total() > 0);
            times.map(|(time, tokens)| (None, words::time(time, today), tokens.total())).collect()
        } else {
            let name = |id: &str| if id.is_empty() { "Unknown model".into() } else { models::name(id) };
            self.sums.models.iter().map(|((agent, model), tokens)| (Some(Agent::named(agent)), name(model), tokens.total())).collect()
        };
        let quiet = cx.theme().muted_foreground;
        let head = TableRow::new()
            .child(TableHead::new().w(theme::PLACE).min_w(theme::PLACE).px_0().child("#"))
            .child(TableHead::new().px_0().child(if by_time { second } else { "Model" }))
            .children(["Share", "Tokens"].map(|name| TableHead::new().w(theme::NUMBER).min_w(theme::NUMBER).px_0().text_right().child(name)));
        let rows = rows.into_iter().enumerate().map(|(ix, (agent, name, n))| {
            let words = h_flex().min_w_0().gap(theme::CLOSE).children(agent.map(|agent| sign(agent, cx))).child(div().min_w_0().truncate().child(name));
            let bar = div().h(px(2.)).min_w(theme::LEAST_KIND).w(relative(n as f32 / all.max(1) as f32)).rounded_full().bg(cx.theme().link);
            let cell = || TableCell::new().px_0().py(theme::NEAR);
            TableRow::new()
                .child(cell().w(theme::PLACE).min_w(theme::PLACE).text_color(quiet).child((ix + 1).to_string()))
                .child(cell().child(v_flex().w_full().min_w_0().gap(theme::ROW_SIDE).child(words).child(bar)))
                .child(cell().w(theme::NUMBER).min_w(theme::NUMBER).text_right().text_color(quiet).child(words::share(n, all)))
                .child(cell().w(theme::NUMBER).min_w(theme::NUMBER).text_right().child(number(("row", ix), n)))
        });
        let table = Table::new().accessibility_label(format!("Tokens by {}", second.to_lowercase())).font_features(theme::numbers());
        let table = table.child(TableHeader::new().text_color(quiet).child(head)).child(TableBody::new().children(rows));
        section(h_flex().justify_between().child(title("breakdown-title", "Breakdown")).child(choice(by, cx)), table)
    }
}

/// A quiet button that says what is chosen, and its menu.
fn menu<T: Clone + PartialEq + 'static>(
    name: &'static str,
    all: Vec<(Option<T>, SharedString, Icon)>,
    now: Option<T>,
    take: fn(&mut Usage, Option<T>),
    cx: &Context<Usage>,
) -> impl IntoElement + use<T> {
    let (_, words, icon) = all.iter().find(|(id, ..)| *id == now).unwrap_or(&all[0]).clone();
    let button: Button = picker::button(name, icon, model_menu::label(words.clone(), None, cx), true, false, false, false, cx).accessibility_label(format!("{name}: {words}"));
    let this = cx.entity();
    button.dropdown_menu(move |menu, _, _| {
        let menu = menu.accessibility_label(name).min_w(theme::SMALL_MENU).check_side(Side::Right);
        all.iter().cloned().fold(menu, |menu, (id, words, icon)| {
            let (this, checked) = (this.clone(), id == now);
            menu.item(PopupMenuItem::new(words).icon(roomy(icon)).checked(checked).on_click(move |_, _, cx| {
                this.update(cx, |this, cx| {
                    take(this, id.clone());
                    this.add_up(cx);
                })
            }))
        })
    })
}

fn sign(agent: Option<Agent>, cx: &App) -> impl IntoElement + use<> {
    icons::named(agent, icons::agent(agent).with_size(theme::SMALL_ICON).text_color(cx.theme().muted_foreground))
}

fn title(id: &'static str, words: impl Into<SharedString>) -> Stateful<Div> {
    div().id(id).role(Role::Heading).font_weight(FontWeight::MEDIUM).child(words.into())
}

fn section(title: impl IntoElement, content: impl IntoElement) -> Div {
    v_flex().gap(theme::NEAR).child(title).child(content)
}

/// A short number, with the whole one beside the pointer.
fn number(id: impl Into<ElementId>, n: i64) -> impl Styled + IntoElement {
    parts::short(id, n).test_support().tooltip(move |window, cx| Tooltip::new(words::all_tokens(n)).build(window, cx))
}

impl Render for Usage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let failed = self.failed.as_ref().map(|why| say("usage-problem", Err(format!("The numbers cannot be read. {why}").into()), cx));
        let top = self.top(cx);
        let page = v_flex().w_full().child(top).children(failed);
        let Some((used, _)) = &self.read[self.shown] else {
            return page.children(self.failed.is_none().then(|| still_loading("usage", "Adding up the tokens", window, cx)));
        };
        let missing = div().text_color(quiet).child("Antigravity, Kiro and Cursor write down no tokens, so they are missing here.");
        let content = v_flex().gap(theme::WIDE * 1.5);
        if self.sums.total.total() == 0 {
            let counting = if used.complete { "No tokens in this time." } else { "Still counting older sessions" };
            return page.child(content.child(div().id("usage-state").role(Role::Status).child(counting)).child(missing));
        }
        page.child(content.child(self.total(used, cx)).child(self.sums(cx)).child(self.kinds(cx)).child(self.table(used, cx)).child(missing))
    }
}
