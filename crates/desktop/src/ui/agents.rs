//! The agents a session started. Opening one shows its conversation in the same place, with a way back.

use super::parts::{self, Lit};
use super::transcript::Transcript;
use super::{Back, Down, Open, PAGE, PageDown, PageUp, Shared, Up, icons, now, secret, still};
use crate::changes_view::note;
use crate::theme;
use agentmind_desktop::agents::{Line, lines};
use agentmind_desktop::app::{SubAgents, shown_path};
use agentmind_desktop::graph::{Session, State, SubAgent, SubAgentState};
use agentmind_desktop::words;
use gpui_kit::base::ElementExt;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;

/// Deeper ones stand no further to the right, so that their names keep some room.
const DEEPEST: usize = 4;
const NO_END: &str = "No end was recorded. The work was cut off, or an older version of the agent did not write one.";
const ELSEWHERE: &str = "The session's device cannot be reached, so its agents may have ended or still work.";

pub struct Agents {
    shared: Shared,
    session: String,
    speaker: &'static str,
    /// Why nobody knows how an agent ended.
    no_end: &'static str,
    /// Nothing until it was read.
    found: SubAgents,
    lines: Vec<Line>,
    /// What the person opened or closed.
    folds: HashMap<SubAgentState, bool>,
    selected: usize,
    /// The pointer is over the list, so the selected row is lit.
    pointed: bool,
    /// The one whose conversation is shown.
    open: Option<String>,
    transcript: Entity<Transcript>,
    width: Pixels,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    task: Task<()>,
}

impl Focusable for Agents {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Agents {
    pub fn new(shared: Shared, transcript: Entity<Transcript>, cx: &mut Context<Self>) -> Self {
        Self {
            shared,
            session: String::new(),
            speaker: "Agent",
            no_end: NO_END,
            found: unread(),
            lines: Vec::new(),
            folds: HashMap::new(),
            selected: 0,
            pointed: false,
            open: None,
            transcript,
            width: px(0.),
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            task: Task::ready(()),
        }
    }

    /// Reads the agents of a session. Nothing of the session before stays.
    pub fn show(&mut self, session: &Session, cx: &mut Context<Self>) {
        if self.session != session.id {
            (self.session, self.speaker) = (session.id.clone(), words::speaker(session.agent));
            self.found = unread();
            self.lines = Vec::new();
            self.folds = HashMap::new();
            self.selected = 0;
            self.open = None;
            self.scroll = UniformListScrollHandle::new();
            self.watch(false, cx);
            cx.notify();
        }
        self.no_end = if session.state == State::Elsewhere { ELSEWHERE } else { NO_END };
        let (backend, id) = (self.shared.backend.clone(), session.id.clone());
        self.task = cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { backend.sub_agents(&id) }).await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(found) => this.take(found, cx),
                Err(e) => eprintln!("agentmind: could not read the session's agents: {e}"),
            });
        });
    }

    fn take(&mut self, found: SubAgents, cx: &mut Context<Self>) {
        // Not only when the agent in the list looks new: its time is in seconds, and two messages can have the same one.
        if self.open.is_some() {
            self.transcript.update(cx, |transcript, cx| transcript.refresh(cx));
        }
        let chosen = self.lines.get(self.selected).and_then(|line| self.agent(line)).map(|agent| agent.id.clone());
        // The time of a working agent goes on, also when nothing else is new.
        if self.found != found || found.agents.iter().any(|agent| agent.state == SubAgentState::Working) {
            self.found = found;
            self.arrange(cx);
        }
        if let Some(chosen) = chosen
            && let Some(ix) =
                self.lines.iter().position(|line| self.agent(line).is_some_and(|agent| agent.id == chosen))
        {
            self.selected = ix;
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.lines = lines(&self.found.agents, &self.folds);
        self.selected = self.selected.min(self.lines.len().saturating_sub(1));
        if matches!(self.lines.get(self.selected), Some(Line::Working(_))) {
            self.selected += 1;
        }
        cx.notify();
    }

    /// None when there are none for certain, or before anything is known.
    pub fn count(&self) -> Option<usize> {
        Some(self.found.agents.len()).filter(|count| *count > 0 || !self.found.complete)
    }

    fn agent(&self, line: &Line) -> Option<&SubAgent> {
        match line {
            Line::Agent { ix, .. } => self.found.agents.get(*ix),
            _ => None,
        }
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let next = self
            .selected
            .checked_add_signed(step)
            .filter(|ix| self.lines.get(*ix).is_some_and(|line| !matches!(line, Line::Working(_))));
        if let Some(ix) = next {
            self.selected = ix;
            self.scroll.scroll_to_item(if ix == 1 { 0 } else { ix }, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Opens an agent, or folds and unfolds a group.
    fn press(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = ix;
        match self.lines.get(ix) {
            Some(Line::Fold { state, open, .. }) => {
                self.folds.insert(*state, !open);
                self.arrange(cx);
            }
            Some(line) => {
                let Some(agent) = self.agent(line) else { return };
                let (id, speaker) = (agent.id.clone(), self.speaker);
                let lead = if agent.parent.is_some() { "From the agent that started it" } else { "From the session" };
                self.open = Some(id.clone());
                self.transcript.update(cx, |transcript, cx| transcript.open_agent(id, speaker, lead, cx));
                self.focus.focus(window, cx);
                cx.notify();
            }
            None => {}
        }
    }

    /// Whether somebody sees the conversation of the open agent.
    pub fn watch(&mut self, seen: bool, cx: &mut Context<Self>) {
        let seen = seen && self.open.is_some();
        self.transcript.update(cx, |transcript, cx| transcript.watch(seen, cx));
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.watch(false, cx);
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn row(&self, ix: usize, lit: Lit, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.lines.get(ix)?;
        let theme = cx.theme();
        let no_end = self.no_end;
        let quiet = theme.muted_foreground;
        let row = h_flex()
            .id(("agent", ix))
            .w_full()
            .h(theme::AGENT_ROW)
            .px(px(10.))
            .gap(theme::PALETTE_ICON_GAP)
            .rounded(theme::ROW_RADIUS)
            .text_size(theme::BODY);
        let side = |row: AnyElement| Some(div().w_full().px(theme::ROW_SIDE).child(row).into_any_element());
        let ringed = lit == Lit::Ringed;
        let lit = lit != Lit::No && ix == self.selected;
        let button = |row: Stateful<Div>, label: String, cx: &mut Context<Self>| {
            row.test_support()
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(ix == self.selected)
                .when(ix == self.selected, |d| d.aria_active_descendant())
                .border_1()
                .border_color(if lit && ringed { cx.theme().ring } else { transparent_black() })
                .when(lit, |d| d.bg(cx.theme().sidebar_accent))
                .cursor_pointer()
                // One lit row for the pointer and the arrow keys together.
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.selected != ix || !this.pointed {
                        (this.selected, this.pointed) = (ix, true);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.press(ix, window, cx)))
        };
        match *line {
            Line::Working(count) => {
                let count = div().text_color(quiet).font_features(theme::numbers()).child(words::number(count));
                side(row.gap(theme::CLOSE).child("Working").child(count).into_any_element())
            }
            Line::Fold { state, count, open } => {
                let name = if state == SubAgentState::Finished { "finished" } else { "unfinished" };
                let text = format!("{} {name}", words::number(count));
                let icon = Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .with_size(theme::SMALL_ICON);
                let label =
                    if state == SubAgentState::Unknown { format!("{text}. {}", self.no_end) } else { text.clone() };
                let row = button(row, label, cx).aria_expanded(open).text_color(quiet).font_features(theme::numbers());
                let row = row.when(state == SubAgentState::Unknown, |d| {
                    d.tooltip(move |window, cx| Tooltip::new(no_end).max_w(theme::MENU_WIDTH).build(window, cx))
                });
                side(row.child(text).child(div().flex_1()).child(icon).into_any_element())
            }
            Line::Agent { ix: place, depth } => {
                let agent = self.found.agents.get(place)?;
                let time = words::agent_time(agent, &self.found.today, now());
                let facts = |short| {
                    [words::agent_facts(agent, short), time.clone()]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                let lead = agent
                    .parent
                    .as_ref()
                    .and_then(|id| self.found.agents.iter().find(|agent| agent.id == *id))
                    .map(|lead| format!("Started by: {}", lead.task));
                let doing = agent.doing.as_ref().map(|doing| shown_path(&words::doing(doing)));
                let ended = Some(words::clock(&agent.last_on, &self.found.today))
                    .filter(|at| agent.state == SubAgentState::Finished && !at.is_empty())
                    .map_or(String::new(), |at| format!(" {at}"));
                let whole = [
                    Some(agent.task.clone()),
                    Some(format!("{}{ended} · {}", words::agent_state(agent.state), facts(false))),
                    doing.clone(),
                    lead,
                ]
                .into_iter()
                .flatten();
                let whole = SharedString::from(whole.collect::<Vec<_>>().join("\n"));
                let row = button(row, whole.replace('\n', ", ").replace(" · ", ", "), cx)
                    .ml(theme::AGENT_INDENT * depth.min(DEEPEST) as f32);
                let row = row
                    .w_auto()
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).max_w(theme::MENU_WIDTH).build(window, cx));
                let beside = h_flex()
                    .flex_none()
                    .max_w(relative(0.5))
                    .gap(theme::TIGHT)
                    .text_size(theme::SMALL)
                    .text_color(quiet)
                    .font_features(theme::numbers());
                // What it does now says more than what it did, and its time is never cut off.
                let beside = match doing {
                    Some(doing) => beside
                        .child(div().min_w_0().child(secret::line("doing", &doing, cx)))
                        .child(div().flex_none().child(format!("· {time}"))),
                    None => beside.child(div().min_w_0().truncate().child(facts(self.width < theme::WITH_KIND))),
                };
                side(
                    row.child(state(agent.state, cx))
                        .child(div().flex_1().min_w_0().child(secret::line("task", &agent.task, cx)))
                        .child(beside)
                        .into_any_element(),
                )
            }
        }
    }

    fn one(&self, agent: &SubAgent, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (quiet, no_end) = (cx.theme().muted_foreground, self.no_end);
        let back = parts::back("Back to the agents", cx.listener(|this, _, window, cx| this.close(window, cx)));
        let (says, time) = (words::agent_state(agent.state), words::agent_time(agent, &self.found.today, now()));
        let shown =
            if self.width < theme::WITH_AGENT_STATE && !time.is_empty() { None } else { Some(says.to_string()) };
        let shown =
            [shown, Some(time).filter(|time| !time.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let doing = h_flex()
            .id("agent-state")
            .role(Role::Status)
            .aria_label(says)
            .gap(px(6.))
            .text_size(theme::SMALL)
            .text_color(quiet)
            .font_features(theme::numbers());
        let about = if agent.state == SubAgentState::Unknown { no_end } else { says };
        let doing = doing
            .child(state(agent.state, cx))
            .child(shown)
            .tooltip(move |window, cx| Tooltip::new(about).max_w(theme::MENU_WIDTH).build(window, cx));
        let started = Some(words::clock(&agent.started_on, &self.found.today))
            .filter(|at| !at.is_empty())
            .map(|at| format!("started {at}"));
        let facts = [Some(words::agent_facts(agent, false)).filter(|facts| !facts.is_empty()), started]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        // In one line with the conversation above, which has a column of its own in a wide panel.
        let small = div()
            .w_full()
            .max_w(theme::MEASURE)
            .py(theme::NEAR)
            .text_size(theme::SMALL)
            .text_color(quiet)
            .child("The session leads this agent, so it takes no follow-ups.");
        measured(v_flex(), self.width, cx)
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Back, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &PageUp, window, cx| {
                this.transcript.update(cx, |t, cx| t.scroll(-PAGE, window, cx))
            }))
            .on_action(cx.listener(|this, _: &PageDown, window, cx| {
                this.transcript.update(cx, |t, cx| t.scroll(PAGE, window, cx))
            }))
            .child(parts::opened(back, &agent.task, facts, None, doing, cx))
            .child(div().flex_1().min_h_0().child(still(&self.transcript, window)))
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .justify_center()
                    .px(theme::BESIDE)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(small),
            )
            .children(parts::ringed(&self.focus, window, cx))
            .into_any_element()
    }
}

/// Tells the page how wide it is, once that changes.
fn measured<E: ElementExt>(page: E, width: Pixels, cx: &mut Context<Agents>) -> E {
    let view = cx.entity();
    page.on_prepaint(move |bounds, window, _| {
        if bounds.size.width != width {
            window.on_next_frame(move |_, cx| {
                view.update(cx, |this, cx| {
                    this.width = bounds.size.width;
                    cx.notify();
                })
            });
        }
    })
}

/// Before the first answer. An incomplete one would show the tab for a moment in every session.
fn unread() -> SubAgents {
    SubAgents { complete: true, ..SubAgents::default() }
}

/// The mark while it works, and a quiet mark after that.
fn state(state: SubAgentState, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let mark = |icon: Icon| {
        icon.with_size(theme::SMALL_ICON).flex_none().text_color(theme.muted_foreground).into_any_element()
    };
    match state {
        SubAgentState::Working => icons::works(theme::SMALL_ICON, theme.muted_foreground).into_any_element(),
        SubAgentState::Finished => mark(Icon::new(IconName::Check)),
        SubAgentState::Unknown => mark(Icon::new(assets::IconName::CircleDashed)),
    }
}

impl Render for Agents {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(agent) =
            self.open.as_ref().and_then(|id| self.found.agents.iter().find(|agent| agent.id == *id)).cloned()
        {
            return self.one(&agent, window, cx);
        }
        let page = v_flex().id("agents").key_context("Cards").track_focus(&self.focus).size_full();
        if self.lines.is_empty() {
            // Never "none": the tab goes away when that is certain.
            return page.child(note(None, "The session's agents are being read.", cx)).into_any_element();
        }
        let ringed = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let lit = if ringed {
            Lit::Ringed
        } else if self.pointed {
            Lit::Pointed
        } else {
            Lit::No
        };
        let rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|ix| this.row(ix, lit, cx)).collect::<Vec<_>>()
        });
        let list = div().relative().flex_1().min_h_0().child(
            uniform_list("rows", self.lines.len(), rows).track_scroll(&self.scroll).size_full().py(theme::ROW_SIDE),
        );
        let more = (!self.found.complete).then(|| {
            let more = div()
                .id("more-agents")
                .role(Role::Status)
                .flex_none()
                .px(theme::APART)
                .py(px(10.))
                .text_size(theme::SMALL)
                .text_color(cx.theme().muted_foreground);
            more.child("Older agents are still being read, so there may be more.")
        });
        measured(page, self.width, cx)
            .role(Role::List)
            .aria_label("Agents")
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.press(this.selected, window, cx)))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.pointed = false;
                    cx.notify();
                }
            }))
            .child(
                list.child(parts::fades(&self.scroll, cx.theme().title_bar, px(0.)))
                    .child(Scrollbar::vertical(&self.scroll)),
            )
            .children(more)
            .into_any_element()
    }
}
