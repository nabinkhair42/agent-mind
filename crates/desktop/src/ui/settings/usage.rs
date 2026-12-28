//! How many tokens the agents used, or what they would cost, over time, by type, agent and model, as on the page of T3
//! Code. Above that, what is left of the subscriptions.

mod chart;
mod drawn;
mod left;

use drawn::{THIS, agent_row, sign};

use super::super::picker::{Chosen, Picker};
use super::super::{Shared, icons};
use super::archived::offer;
use agentmind_desktop::app::{Allowance, HERE, Past, Reply, Sums, Used};
use gpui_kit::*;
use std::time::{Duration, Instant};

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
            let asks = backend.clone();
            let mut asked = Some(cx.background_spawn(async move { asks.ask_limits() }));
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
                // The numbers from before stand there until then.
                if let Some(asked) = asked.take()
                    && asked.await
                {
                    continue;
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
            // The chosen agent stays when it did nothing in this time. An account is only on this device.
            let could = |name: &&String| !name.is_empty() && (self.on.is_none_or(|n| n == THIS) || !name.contains('/'));
            let chosen = self.agent.read(cx).chosen(cx).filter(could).cloned();
            let all = used.sums(None, self.on).agents;
            let agent = offer(
                &self.agent,
                "All providers",
                all.iter().map(|(name, ..)| name.as_str()).chain(chosen.as_deref()),
                agent_row,
                cx,
            );
            self.sums = used.sums(agent.as_deref(), self.on);
            if self.cost() {
                self.sums.agents.sort_by_key(|(_, spent, _)| -spent.cost.total());
                self.sums.models.sort_by_key(|(_, spent)| -spent.cost.total());
            }
        }
        cx.notify();
    }

    /// Whether the person chose a provider or a device.
    fn filtered(&self, cx: &App) -> bool {
        [&self.agent, &self.computer].into_iter().any(|menu| menu.read(cx).chosen(cx).is_some_and(|id| !id.is_empty()))
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        for menu in [&self.agent, &self.computer] {
            menu.update(cx, |menu, cx| menu.choose("", cx));
        }
        self.add_up(cx);
    }

    fn cost(&self) -> bool {
        self.shared.layout.get().cost
    }
}
