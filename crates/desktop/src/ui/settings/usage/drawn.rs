use super::super::super::picker::Picker;
use super::super::super::{icons, now, panel, parts};
use super::super::{Page, choice, heading, say, still_loading};
use super::{TIMES, Usage, chart, left};
use crate::theme;
use agentmind_desktop::app::{HERE, Past, Spent, Used, belongs};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::words;
use agentmind_engine::models;
use gpui_kit::component::button::{Toggle, ToggleGroup};
use gpui_kit::component::table::{Table, TableBody, TableCell, TableHead, TableHeader, TableRow};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

const CLEAR: &str = "Clear filters";
/// As `by_kind` has them, in the totals and below them.
const NOT_SPLIT: &str = "Not split";
const KINDS: [&str; 5] = ["Input", "Cache read", "Cache write", "Output", NOT_SPLIT];

impl Usage {
    fn n(&self, spent: &Spent) -> i64 {
        if self.cost() { spent.cost.total() } else { spent.tokens.total() }
    }

    fn number<I: Into<ElementId>>(&self, id: I, n: i64) -> impl Styled + IntoElement + use<I> {
        let number = if self.cost() {
            parts::money(id.into(), n)
        } else {
            parts::short(id.into(), n).tooltip(move |window, cx| Tooltip::new(words::all_tokens(n)).build(window, cx))
        };
        number.test_support()
    }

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
            let from =
                (computers.len() > 1).then(|| Picker::draw(&self.computer, "", icons::computer(here), None, false, cx));
            h_flex()
                .min_w_0()
                .gap(theme::TIGHT)
                .child(Picker::draw(&self.agent, "", agent_row(agent).1, None, false, cx))
                .children(from)
                .children(self.filtered(cx).then(|| {
                    parts::icon("clear-filters", assets::IconName::Close, CLEAR)
                        .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                }))
        });
        let (name, times) = (
            heading(Page::Usage).p_0(),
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

    fn total(&self, used: &Used, cx: &App) -> Div {
        let (sums, quiet) = (&self.sums, cx.theme().muted_foreground);
        let counting =
            (!used.complete).then(|| div().id("usage-state").role(Role::Status).child("Still counting older sessions"));
        let devices = self.read[self.shown].as_ref().map_or(&[][..], |(_, devices)| devices.as_slice());
        let old = devices.iter().filter(|device| self.on.is_none_or(|on| on == device.n));
        let old = old.filter_map(|device| words::as_of(&device.name, device.heard?, now()));
        let cost = self.cost();
        let all = self.n(&sums.total);
        let sessions = words::count(sums.sessions, "session");
        let unpriced = sums.total.cost.unpriced;
        let without = (unpriced > 0).then(|| format!("{} tokens have no known price.", words::tokens(unpriced)));
        let notes = ["At API prices, not what a subscription costs.".into()].into_iter().chain(without);
        let below = v_flex()
            .text_color(quiet)
            .child(if cost { format!("in {sessions}") } else { format!("tokens in {sessions}") })
            .children(counting)
            .children(old.map(|old| div().child(old)))
            .children(cost.then(|| v_flex().pt(theme::CLOSE).gap(px(2.)).text_size(theme::SMALL).children(notes)));
        let total = self
            .number("total", all)
            .text_size(theme::TOTAL)
            .line_height(theme::TOTAL_LINE)
            .font_weight(FontWeight::MEDIUM);
        let agents = sums.agents.iter().enumerate().map(|(ix, (name, spent, sessions))| {
            let (agent, mut called) = provider(name);
            if !name.contains('/') && sums.agents.iter().any(|(other, ..)| other != name && belongs(other, name)) {
                called = format!("{called} · account not known");
            }
            let name =
                h_flex().min_w_0().gap(theme::CLOSE).child(sign(agent, cx)).child(div().truncate().child(called));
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

    fn each(&self) -> &'static str {
        if matches!(TIMES[self.shown].1, Past::Hours(_)) { "hour" } else { "day" }
    }

    fn sums(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let (line, wide) =
            (cx.theme().sidebar_accent, window.viewport_size().width >= theme::NARROW + self.shared.sidebar());
        let total = (if self.cost() { "Total" } else { "Processed" }, self.n(&self.sums.total));
        let parts = KINDS.into_iter().zip(self.by_kind()).filter(|(name, n)| *n > 0 || *name != NOT_SPLIT);
        // In a narrow window on two lines.
        let per_line = if wide { usize::MAX } else { 3 };
        let columns: Vec<_> = std::iter::once(total)
            .chain(parts)
            .enumerate()
            .map(|(ix, (name, n))| {
                let n = self
                    .number(("sum", ix), n)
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
                    .when(ix % per_line > 0, |d| d.border_l_1())
            })
            .collect();
        let card = panel::card(cx).id("totals").role(Role::Group).aria_label("Totals");
        if wide {
            return card.flex_row().children(columns).test_support();
        }
        let mut columns = columns.into_iter();
        let first: Vec<_> = columns.by_ref().take(per_line).collect();
        let [first, second] = [
            h_flex().flex_1().min_w_0().items_stretch().children(first),
            h_flex().flex_1().min_w_0().items_stretch().children(columns).border_t_1().border_color(line),
        ];
        card.child(first).child(second).test_support()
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

    fn kinds(&self, cx: &App) -> Div {
        let all = self.n(&self.sums.total);
        let colors = theme::kinds(cx.theme()).into_iter().chain([cx.theme().muted_foreground]);
        let kinds = KINDS.into_iter().zip(self.by_kind()).filter(|(name, n)| *n > 0 || *name != NOT_SPLIT);
        let kinds: Vec<_> = kinds.zip(colors).collect();
        let parts = kinds.iter().filter(|((_, n), _)| *n > 0).map(|((name, n), color)| {
            let says = SharedString::from(format!("{name} {}", words::share(*n, all)));
            // A small part can still be seen, and the others give the room for it.
            div()
                .id(*name)
                .h_full()
                .flex_basis(relative(*n as f32 / all as f32))
                .flex_shrink_1()
                .min_w(theme::LEAST_KIND)
                .rounded_full()
                .bg(*color)
                .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        });
        let bar = div()
            .flex()
            .w_full()
            .h(theme::KINDS + px(6.))
            .p(px(2.))
            .gap(px(2.))
            .rounded_full()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.5))
            .children(parts);
        let legend = kinds.iter().map(|((name, n), color)| {
            let mark = div().flex_none().size(theme::CLOSE).rounded(px(2.)).bg(*color);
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
            .accessibility_label(format!("{unit} by {}", if by_time { second } else { "Model" }.to_lowercase()))
            .font_features(theme::numbers());
        let table =
            table.child(TableHeader::new().text_color(quiet).child(head)).child(TableBody::new().children(rows));
        section(h_flex().justify_between().child(title("breakdown-title", "Breakdown")).child(choice(by, cx)), table)
    }
}

/// The name can have an account behind it, see `usage_by_time::Part`.
fn provider(name: &str) -> (Option<Agent>, String) {
    let (agent, account) = name.split_once('/').map_or((name, None), |(agent, account)| (agent, Some(account)));
    let agent = Agent::named(agent);
    let called = words::agent(agent).unwrap_or("Unknown agent");
    (agent, account.map_or(called.into(), |account| format!("{called} · {account}")))
}

pub(super) fn agent_row(name: &str) -> (SharedString, Icon) {
    let (agent, called) = provider(name);
    (called.into(), if name.is_empty() { Icon::new(assets::IconName::Bot) } else { icons::agent(agent) })
}

pub(super) fn sign(agent: Option<Agent>, cx: &App) -> impl IntoElement + use<> {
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
        let agent = self.agent.read(cx).chosen(cx).cloned().unwrap_or_default();
        let shown = |n: i64| self.on.is_none_or(|on| on == n);
        let takes = |name: &str| agent.is_empty() || belongs(name, &agent);
        let left: Vec<_> = self
            .left
            .iter()
            .filter(|(n, left)| shown(*n) && takes(&left.provider()))
            .map(|(n, left)| (*n, left))
            .collect();
        let devices = self.read[self.shown].as_ref().map_or(&[][..], |(_, devices)| devices.as_slice());
        let silent = devices.iter().filter(|device| shown(device.n)).map(|device| {
            let agents: Vec<_> = device.agents.iter().filter(|one| takes(one.name())).copied().collect();
            (device.n, device.name.clone(), agents)
        });
        let left = left::cards(left::gather(&left, &silent.collect::<Vec<_>>()), devices.len() > 1, now(), cx);
        let left = (!left.is_empty())
            .then(|| h_flex().id("left").flex_wrap().items_stretch().gap(theme::NEAR).pb(theme::WIDE).children(left));
        let page = v_flex().w_full().child(top).children(left).children(failed);
        let Some((used, _)) = &self.read[self.shown] else {
            return page
                .children(self.failed.is_none().then(|| still_loading("usage", "Adding up the tokens", window, cx)));
        };
        let missing = words::no_tokens(&self.shared.sessions.borrow()).map(|why| div().text_color(quiet).child(why));
        let content = v_flex().gap(theme::WIDE * 1.5);
        if self.sums.total.tokens.total() == 0 {
            let filtered = self.filtered(cx);
            let counting = match used.complete {
                false => "Still counting older sessions",
                true if filtered => "No tokens for these filters in this time.",
                true => "No tokens in this time.",
            };
            let clear = filtered.then(|| {
                parts::small(parts::normal("clear-all", CLEAR)).on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
            });
            let state = v_flex()
                .items_start()
                .gap(theme::NEAR)
                .child(div().id("usage-state").role(Role::Status).child(counting))
                .children(clear);
            return page.child(content.child(state).children(missing));
        }
        page.child(
            content
                .child(self.total(used, cx))
                .child(self.sums(window, cx))
                .child(self.kinds(cx))
                .child(self.table(used, cx))
                .children(missing),
        )
    }
}
