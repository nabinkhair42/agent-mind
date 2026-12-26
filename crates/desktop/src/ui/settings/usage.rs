//! How many tokens the agents used, or what they would cost, over time, by type, agent and model, as on the page of T3
//! Code. Above that, what is left of the subscriptions.

mod chart;
mod left;

use super::super::picker::{Chosen, Picker};
use super::super::{Shared, icons, now, panel, parts};
use super::archived::offer;
use super::{Page, choice, heading, say, still_loading};
use crate::theme;
use agentmind_desktop::app::{Allowance, HERE, Past, Reply, Spent, Sums, Used};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::words;
use agentmind_engine::models;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::table::{Table, TableBody, TableCell, TableHead, TableHeader, TableRow};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// The number of this computer among those of `App::usage`.
const THIS: i64 = 0;
/// Between two looks at the numbers, while old sessions are still counted and otherwise.
const FAST: Duration = Duration::from_secs(2);
const SLOW: Duration = Duration::from_secs(10);
/// A long time in a large history takes a moment to add up, and most of the time nobody is doing that.
const REST: u32 = 20;
/// The least that the sign of a refresh turns, so that a click can be seen to have done something.
const TURN: Duration = Duration::from_millis(400);

const TIMES: [(&str, Past); 4] = [
    ("Past 24h", Past::Hours(24)),
    ("7 days", Past::Days(7)),
    ("30 days", Past::Days(30)),
    ("90 days", Past::Days(90)),
];

/// The tokens, and the names of the computers by number, this one first.
type Read = (Used, Vec<(i64, String)>);
/// By the number of their computer.
type Left = Vec<(i64, Allowance)>;

pub struct Usage {
    shared: Shared,
    /// One for each of `TIMES` that was read.
    read: [Option<Read>; 4],
    /// Which of them the person chose, and which one the page shows until that is read.
    chosen: usize,
    shown: usize,
    agent: Entity<Picker>,
    computer: Entity<Picker>,
    left: Left,
    /// The number of the chosen computer. None for all.
    on: Option<i64>,
    /// What `shown`, `agent` and `computer` leave.
    sums: Sums,
    /// The table has the hours or days, not the models.
    by_time: bool,
    failed: Option<String>,
    turning: bool,
    reading: Task<()>,
    _watch: [Subscription; 2],
}

impl Usage {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let [agent, computer] =
            ["Agent", "Device"].map(|name| cx.new(|cx| Picker::new(name, None, Vec::new(), None, window, cx).at_top()));
        let watch = [&agent, &computer].map(|picker| cx.subscribe(picker, |this, _, _: &Chosen, cx| this.add_up(cx)));
        let mut this = Self {
            shared,
            read: Default::default(),
            chosen: 0,
            shown: 0,
            agent,
            computer,
            left: Vec::new(),
            on: None,
            sums: Sums::default(),
            by_time: false,
            failed: None,
            turning: false,
            reading: Task::ready(()),
            _watch: watch,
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
                let (read, left) =
                    cx.background_spawn(async move { (backend.usage(TIMES[ix].1), backend.subscriptions()) }).await;
                let took = begun.elapsed();
                let wait = if read.as_ref().is_ok_and(|(used, _)| used.complete) { SLOW } else { FAST };
                if this.update(cx, |this, cx| this.show(ix, read, left, cx)).is_err() {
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

    fn show(&mut self, ix: usize, read: Reply<Read>, left: Reply<Left>, cx: &mut Context<Self>) {
        if let Ok(left) = left {
            if !left.is_empty() {
                cx.notify(); // How long ago it was told changes too.
            }
            self.left = left;
        }
        match read {
            Ok(read) => {
                if self.shown == ix && self.failed.is_none() && self.read[ix].as_ref() == Some(&read) {
                    return;
                }
                self.read[ix] = Some(read);
                self.shown = ix;
                self.failed = None;
            }
            // What is there already stays.
            Err(why) => self.failed = Some(why),
        }
        self.add_up(cx);
    }

    fn add_up(&mut self, cx: &mut Context<Self>) {
        if let Some((used, computers)) = &self.read[self.shown] {
            // The chosen agent stays when it did nothing in this time.
            let chosen = self.agent.read(cx).chosen(cx).filter(|name| !name.is_empty()).cloned();
            let all = used.sums(None, None).agents;
            let agent = offer(
                &self.agent,
                "All providers",
                all.iter().map(|(name, ..)| name.as_str()).chain(chosen.as_deref()),
                agent_row,
                cx,
            );
            let ids: Vec<String> = computers
                .iter()
                .enumerate()
                .map(|(ix, (n, _))| if ix == 0 { HERE.into() } else { n.to_string() })
                .collect();
            let find = |id: &str| ids.iter().position(|one| one == id).map(|ix| &computers[ix]);
            let row = |id: &str| {
                (find(id).map(|(_, name)| name.clone()).unwrap_or_default().into(), icons::computer(id == HERE))
            };
            let computer = offer(&self.computer, "All devices", ids.iter().map(String::as_str), row, cx);
            self.on = computer.and_then(|id| find(&id).map(|(n, _)| *n));
            self.sums = used.sums(agent.as_deref(), self.on);
            if self.cost() {
                self.sums.agents.sort_by_key(|(_, spent, _)| -spent.cost.total());
                self.sums.models.sort_by_key(|(_, spent)| -spent.cost.total());
            }
        }
        cx.notify();
    }

    fn cost(&self) -> bool {
        self.shared.layout.get().cost
    }

    /// The tokens or what they would cost, whichever the page shows.
    fn n(&self, spent: &Spent) -> i64 {
        if self.cost() { spent.cost.total() } else { spent.tokens.total() }
    }

    /// A short number of tokens, with the whole one beside the pointer, or money.
    fn number<I: Into<ElementId>>(&self, id: I, n: i64) -> impl Styled + IntoElement + use<I> {
        let number = if self.cost() {
            parts::money(id.into(), n)
        } else {
            parts::short(id.into(), n).tooltip(move |window, cx| Tooltip::new(words::all_tokens(n)).build(window, cx))
        };
        number.test_support()
    }

    /// The name of the page, whose tokens it shows, of which time, and the button that reads them again.
    fn top(&self, window: &Window, cx: &Context<Self>) -> Div {
        let chosen = self.chosen;
        let times = ToggleGroup::new("time")
            .accessibility_label("Time")
            .children(
                TIMES.iter().enumerate().map(|(ix, (name, _))| Toggle::new(*name).label(*name).checked(ix == chosen)),
            )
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
        let cost = self.cost();
        let unit = ToggleGroup::new("unit")
            .accessibility_label("Show")
            .children(
                [("Tokens", false), ("Cost", true)].map(|(name, is)| Toggle::new(name).label(name).checked(is == cost)),
            )
            .on_click(cx.listener(|this, picked: &Vec<bool>, _, cx| {
                if picked.contains(&true) {
                    this.shared.keep_layout(|layout| layout.cost = picked[1], cx);
                    this.add_up(cx);
                }
            }));
        let again =
            parts::icon("refresh", assets::IconName::RefreshCw, "Refresh").loading(self.turning).mr(-theme::CLOSE);
        let again = again
            .when(self.turning, |b| b.icon(parts::spinner(theme::ICON, cx.theme().muted_foreground)))
            .on_click(cx.listener(|this, _, _, cx| this.look(cx)));
        let menus = self.read[self.shown].as_ref().map(|(_, computers)| {
            let agent = self.agent.read(cx).chosen(cx).map_or("", String::as_str);
            let here = self.computer.read(cx).chosen(cx).is_none_or(|id| id == HERE);
            // Without a team there is nothing to choose.
            let from =
                (computers.len() > 1).then(|| Picker::draw(&self.computer, "", icons::computer(here), None, false, cx));
            h_flex()
                .min_w_0()
                .gap(theme::TIGHT)
                .child(Picker::draw(&self.agent, "", agent_row(agent).1, None, false, cx))
                .children(from)
        });
        let (name, times) = (
            heading(Page::Usage, cx).p_0(),
            h_flex().flex_wrap().gap(theme::CLOSE).child(choice(unit, cx)).child(choice(times, cx)),
        );
        let top = h_flex()
            .flex_wrap()
            .justify_between()
            .gap_x(theme::NEAR)
            .gap_y(theme::CLOSE)
            .pt(theme::NEAR)
            .pb(theme::WIDE);
        if window.viewport_size().width < theme::NARROW {
            // Each on a line of its own, and none for the button alone.
            return top
                .child(h_flex().w_full().justify_between().child(name).child(again))
                .children(menus)
                .child(times);
        }
        top.child(h_flex().min_w_0().gap(theme::APART).child(name).children(menus))
            .child(h_flex().gap(theme::CLOSE).child(times).child(again))
    }

    /// The total with the part of each agent, and beside it the chart.
    fn total(&self, used: &Used, cx: &App) -> Div {
        let (sums, quiet) = (&self.sums, cx.theme().muted_foreground);
        let counting =
            (!used.complete).then(|| div().id("usage-state").role(Role::Status).child("Still counting older sessions"));
        let cost = self.cost();
        let all = self.n(&sums.total);
        let sessions = words::count(sums.sessions, "session");
        let unpriced = sums.total.cost.unpriced;
        let without = (unpriced > 0)
            .then(|| format!("{} tokens are left out: they have no known price.", words::tokens(unpriced)));
        let notes = ["At API prices. Your subscription is not billed by token.".into()].into_iter().chain(without);
        let below = v_flex()
            .text_color(quiet)
            .child(if cost { format!("in {sessions}") } else { format!("tokens in {sessions}") })
            .children(counting)
            .children(cost.then(|| v_flex().pt(theme::CLOSE).gap(px(2.)).text_size(theme::SMALL).children(notes)));
        let total = self
            .number("total", all)
            .text_size(theme::TOTAL)
            .line_height(theme::TOTAL_LINE)
            .font_weight(FontWeight::MEDIUM);
        let agents = sums.agents.iter().enumerate().map(|(ix, (name, spent, sessions))| {
            let agent = Agent::named(name);
            let name = h_flex()
                .min_w_0()
                .gap(theme::CLOSE)
                .child(sign(agent, cx))
                .child(div().truncate().child(words::agent(agent).unwrap_or("Unknown agent")));
            let share = format!("{} · {}", words::share(self.n(spent), all), words::count(*sessions, "session"));
            v_flex()
                .gap(px(2.))
                .child(
                    h_flex()
                        .justify_between()
                        .gap(theme::NEAR)
                        .child(name)
                        .child(self.number(("agent", ix), self.n(spent))),
                )
                .child(div().text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).child(share))
        });
        let left = v_flex()
            .flex_basis(theme::USAGE_TOTAL)
            .min_w_0()
            .child(h_flex().child(total))
            .child(below)
            .child(v_flex().pt(theme::WIDE).gap(theme::APART).children(agents));
        let values: Vec<i64> = sums.times.iter().map(|spent| self.n(spent)).collect();
        let name = title("chart-title", format!("{} by {}", if cost { "Cost" } else { "Tokens" }, self.each()));
        let right = v_flex()
            .flex_grow(1.)
            .flex_basis(theme::LEAST_CHART)
            .min_w_0()
            .gap(theme::APART)
            .child(name)
            .child(chart::draw(&used.times, &values, cost, cx));
        h_flex().flex_wrap().items_start().gap_x(theme::WIDE * 2.).gap_y(theme::WIDE).child(left).child(right)
    }

    /// What the chart and the table have one of.
    fn each(&self) -> &'static str {
        if matches!(TIMES[self.shown].1, Past::Hours(_)) { "hour" } else { "day" }
    }

    /// One card with a tile for each sum, as the KPI cards of Tallwatch: the number, and what it is below it.
    fn sums(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let (line, wide) =
            (cx.theme().sidebar_accent, window.viewport_size().width >= theme::NARROW + self.shared.sidebar());
        let [fresh, cached, _, output, _] = self.by_kind();
        let columns = [
            (if self.cost() { "Total" } else { "Processed" }, self.n(&self.sums.total)),
            ("Cached input", cached),
            ("Uncached input", fresh),
            ("Output", output),
        ]
        .map(|(name, n)| {
            let n = self
                .number(name, n)
                .text_size(theme::SUM)
                .line_height(theme::SUM_LINE)
                .font_weight(FontWeight::SEMIBOLD);
            let name = div().truncate().text_color(cx.theme().muted_foreground).child(name);
            v_flex()
                .flex_1()
                .min_w_0()
                .px(theme::APART)
                .py(px(14.))
                .gap(theme::TIGHT)
                .child(h_flex().child(n))
                .child(name)
                .border_color(line)
        });
        let [one, two, three, four] = columns;
        // A narrow window has two and two.
        let pairs = [[one, two.border_l_1()], [three.when(wide, |d| d.border_l_1()), four.border_l_1()]];
        let [first, second] = pairs.map(|pair| h_flex().flex_1().min_w_0().items_stretch().children(pair));
        let card = panel::card(cx).id("totals").role(Role::Group).aria_label("Totals").when(wide, |d| d.flex_row());
        card.child(first).child(second.when(!wide, |d| d.border_t_1().border_color(line))).test_support()
    }

    /// New input, cache read, cache write, output, and the costs that an agent wrote down as one sum.
    fn by_kind(&self) -> [i64; 5] {
        let Spent { tokens: t, cost: c } = &self.sums.total;
        if self.cost() {
            [c.fresh, c.cached, c.written, c.output, c.whole]
        } else {
            [t.fresh, t.cached, t.written, t.output, 0]
        }
    }

    /// One bar of four greys. The words below it say the same, in the same order.
    fn kinds(&self, cx: &App) -> Div {
        let all = self.n(&self.sums.total);
        let greys = theme::kinds(cx.theme()).into_iter().chain([cx.theme().border]);
        let kinds = ["Input", "Cache read", "Cache write", "Output", "Not split"]
            .into_iter()
            .zip(self.by_kind())
            .filter(|(name, n)| *n > 0 || *name != "Not split");
        let kinds: Vec<_> = kinds.zip(greys).collect();
        let parts = kinds.iter().filter(|((_, n), _)| *n > 0).map(|((_, n), grey)| {
            // A small part can still be seen, and the others give the room for it.
            div()
                .h_full()
                .flex_basis(relative(*n as f32 / all as f32))
                .flex_shrink_1()
                .min_w(theme::LEAST_KIND)
                .rounded(px(2.))
                .bg(*grey)
        });
        let bar = div()
            .flex()
            .w_full()
            .h(theme::KINDS)
            .gap(px(2.))
            .rounded(theme::SMALL_RADIUS)
            .overflow_hidden()
            .children(parts);
        let legend = kinds.iter().map(|((name, n), grey)| {
            let mark = div().flex_none().size(theme::CLOSE).rounded(px(2.)).bg(*grey);
            h_flex()
                .gap(theme::CLOSE)
                .child(mark)
                .child(div().text_color(cx.theme().muted_foreground).child(*name))
                .child(self.number(*name, *n))
        });
        section(
            title("kinds-title", "By type"),
            v_flex()
                .gap(theme::NEAR)
                .child(bar)
                .child(h_flex().flex_wrap().gap_x(theme::WIDE).gap_y(theme::TIGHT).children(legend)),
        )
    }

    fn table(&self, used: &Used, cx: &Context<Self>) -> Div {
        let (hours, by_time) = (self.each() == "hour", self.by_time);
        let second = if hours { "Hour" } else { "Day" };
        let by = ToggleGroup::new("breakdown")
            .accessibility_label("Breakdown by")
            .children(
                [("Model", false), (second, true)]
                    .map(|(name, time)| Toggle::new(name).label(name).checked(time == by_time)),
            )
            .on_click(cx.listener(|this, picked: &Vec<bool>, _, cx| {
                this.by_time = picked.get(1).copied().filter(|_| picked.contains(&true)).unwrap_or(this.by_time);
                cx.notify();
            }));
        let (cost, all) = (self.cost(), self.n(&self.sums.total));
        let (unit, wide) = if cost { ("Cost", theme::MONEY) } else { ("Tokens", theme::NUMBER) };
        struct Line<'a> {
            /// For a model, and None when its agent is unknown.
            agent: Option<Option<Agent>>,
            name: String,
            spent: &'a Spent,
        }
        let rows: Vec<Line> = if by_time {
            let today = used.times.last().and_then(|last| last.split(' ').next()).unwrap_or_default();
            let times = used.times.iter().zip(&self.sums.times).rev().filter(|(_, spent)| spent.tokens.total() > 0);
            times.map(|(time, spent)| Line { agent: None, name: words::time(time, today), spent }).collect()
        } else {
            let name = |id: &str| if id.is_empty() { "Unknown model".into() } else { models::name(id) };
            self.sums
                .models
                .iter()
                .map(|((agent, model), spent)| Line { agent: Some(Agent::named(agent)), name: name(model), spent })
                .collect()
        };
        let quiet = cx.theme().muted_foreground;
        let head = TableRow::new()
            .child(TableHead::new().w(theme::PLACE).min_w(theme::PLACE).px_0().child("#"))
            .child(TableHead::new().px_0().child(if by_time { second } else { "Model" }))
            .children(
                [("Share", theme::NUMBER), (unit, wide)]
                    .map(|(name, width)| TableHead::new().w(width).min_w(width).px_0().text_right().child(name)),
            );
        let rows = rows.into_iter().enumerate().map(|(ix, Line { agent, name, spent })| {
            let n = self.n(spent);
            let no_price = cost && n == 0 && spent.cost.unpriced > 0;
            let tokens = no_price.then(|| {
                div().flex_none().text_color(quiet).child(format!("{} tokens", words::tokens(spent.cost.unpriced)))
            });
            let words = h_flex()
                .min_w_0()
                .gap(theme::CLOSE)
                .children(agent.map(|agent| sign(agent, cx)))
                .child(div().min_w_0().truncate().child(name))
                .children(tokens);
            let bar = div()
                .h(px(2.))
                .min_w(theme::LEAST_KIND)
                .w(relative(n as f32 / all.max(1) as f32))
                .rounded_full()
                .bg(cx.theme().link);
            let cell = || TableCell::new().px_0().py(theme::NEAR);
            TableRow::new()
                .child(cell().w(theme::PLACE).min_w(theme::PLACE).text_color(quiet).child((ix + 1).to_string()))
                .child(cell().child(
                    v_flex().w_full().min_w_0().gap(theme::ROW_SIDE).child(words).children((!no_price).then_some(bar)),
                ))
                .child(
                    cell()
                        .w(theme::NUMBER)
                        .min_w(theme::NUMBER)
                        .text_right()
                        .text_color(quiet)
                        .children((!no_price).then(|| words::share(n, all))),
                )
                .child(cell().w(wide).min_w(wide).text_right().map(|cell| {
                    if no_price {
                        cell.text_color(quiet).child("No price")
                    } else {
                        cell.child(self.number(("row", ix), n))
                    }
                }))
        });
        let table = Table::new()
            .accessibility_label(format!("{unit} by {}", second.to_lowercase()))
            .font_features(theme::numbers());
        let table =
            table.child(TableHeader::new().text_color(quiet).child(head)).child(TableBody::new().children(rows));
        section(h_flex().justify_between().child(title("breakdown-title", "Breakdown")).child(choice(by, cx)), table)
    }
}

/// The name and the icon of an agent in the menu, and the icon for all of them.
fn agent_row(name: &str) -> (SharedString, Icon) {
    let agent = Agent::named(name);
    (
        words::agent(agent).unwrap_or("Unknown agent").into(),
        if name.is_empty() { Icon::new(assets::IconName::Bot) } else { icons::agent(agent) },
    )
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

impl Render for Usage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let failed = self
            .failed
            .as_ref()
            .map(|why| say("usage-problem", Err(format!("The numbers cannot be read. {why}").into()), cx));
        let top = self.top(window, cx);
        // Without a choice it is this computer: others of the same person mostly share the subscription.
        let agent = self.agent.read(cx).chosen(cx).cloned().unwrap_or_default();
        let left = self
            .left
            .iter()
            .filter(|(n, left)| *n == self.on.unwrap_or(THIS) && (agent.is_empty() || agent == left.agent.name()))
            .map(|(_, left)| left)
            .collect();
        let left = left::cards(left, now(), cx);
        let left = (!left.is_empty())
            .then(|| h_flex().id("left").flex_wrap().items_stretch().gap(theme::NEAR).pb(theme::WIDE).children(left));
        let page = v_flex().w_full().child(top).children(left).children(failed);
        let Some((used, _)) = &self.read[self.shown] else {
            return page
                .children(self.failed.is_none().then(|| still_loading("usage", "Adding up the tokens", window, cx)));
        };
        let missing = div()
            .text_color(quiet)
            .child("Antigravity, Kiro and Cursor write down no tokens, so they are missing here.");
        let content = v_flex().gap(theme::WIDE * 1.5);
        if self.sums.total.tokens.total() == 0 {
            let counting = if used.complete { "No tokens in this time." } else { "Still counting older sessions" };
            return page
                .child(content.child(div().id("usage-state").role(Role::Status).child(counting)).child(missing));
        }
        page.child(
            content
                .child(self.total(used, cx))
                .child(self.sums(window, cx))
                .child(self.kinds(cx))
                .child(self.table(used, cx))
                .child(missing),
        )
    }
}
