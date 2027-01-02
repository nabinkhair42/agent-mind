//! The question before AgentMind reads the sessions of an agent, and the note when one is new on this device (issue 90).

use super::Shell;
use crate::theme;
use crate::ui::icons::mark;
use crate::ui::parts::{Toast, Tone, asking};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::import::Ask;
use agentmind_desktop::settings::{found, import_from};
use agentmind_desktop::words;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

impl Shell {
    /// Whether a question about the import is still to come in this run, or open. `first` only the one before anything was
    /// read: with the other everything goes on as before. Not when no agent is here, because then none comes.
    pub(super) fn import_waits(&self, first: bool) -> bool {
        let Some(import) = &self.import else { return true }; // Not known yet.
        let asks = import.ask.is_some_and(|ask| !first || ask == Ask::First);
        let here = import.reading || import.agents.iter().any(|agent| agent.found.is_some());
        !self.import_closed && asks && here
    }

    /// Once: the agents are looked for, and the New task page asks its agent for the models.
    pub(super) fn let_programs_start(&mut self, cx: &mut Context<Self>) {
        if self.shared.held.replace(false) {
            self.look_for_starters(cx);
            self.task.update(cx, |task, cx| task.read_models(cx));
        }
    }

    fn import_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.import_closed = true;
        self.tell_status(cx);
        self.let_programs_start(cx);
        self.show_news(window, cx);
    }

    /// Once in each run, and never over what an agent waits for.
    pub(super) fn ask_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(import) = &self.import else { return };
        let waits = !matches!(&self.overview, Some(Ok(overview)) if overview.approvals.is_empty());
        let Some(ask) = import.ask else { return self.tell_new(window, cx) };
        let here: Vec<_> =
            import.agents.iter().filter_map(|agent| Some((agent.agent, found(agent.found.as_ref()?)))).collect();
        // Before the first look nobody knows which agents are here.
        let early = ask == Ask::First && import.reading;
        if self.import_asked || waits || early || here.is_empty() || window.has_active_dialog(cx) {
            return;
        }
        self.import_asked = true;
        let chosen = cx.new(|_| here.iter().map(|(agent, _)| (*agent, true)).collect::<Vec<_>>());
        let on = |chosen: &Entity<Vec<(Agent, bool)>>, cx: &App| -> Vec<Agent> {
            chosen.read(cx).iter().filter(|(_, on)| *on).map(|(agent, _)| *agent).collect()
        };
        let (title, about) = match ask {
            Ask::First => (
                "Import your sessions?",
                "AgentMind reads what these agents wrote on this computer, changes none of their files, and shares it only with devices that you connect.",
            ),
            Ask::Keep => (
                "Keep importing your sessions?",
                "AgentMind imported these without asking you first. Choose what it may go on reading.",
            ),
        };
        let rows = chosen.clone();
        let question = asking(title, about, "Keep").by_itself().body(move |cx| {
            let quiet = cx.theme().muted_foreground;
            let rows = here.iter().enumerate().map(|(ix, (agent, what))| {
                let (agent, chosen) = (*agent, rows.clone());
                let name = words::agent(Some(agent)).unwrap_or_default();
                let switch = Switch::new(("import-agent", ix))
                    .accessibility_label(name)
                    .checked(chosen.read(cx)[ix].1)
                    .on_click(move |on, window, cx| {
                        chosen.update(cx, |chosen, _| chosen[ix].1 = *on);
                        window.refresh();
                    });
                // A long folder gives way, the switch never.
                let what = div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_right()
                    .text_color(quiet)
                    .font_features(theme::numbers())
                    .child(what.clone());
                h_flex()
                    .min_h(theme::NAV_ROW)
                    .gap(theme::APART)
                    .child(h_flex().flex_none().gap(theme::CLOSE).child(mark(Some(agent), cx)).child(name))
                    .child(what)
                    .child(div().flex_none().child(switch))
            });
            // Not in the first question, where nothing was imported yet.
            let later = (ask == Ask::Keep).then(|| {
                div()
                    .pt(theme::NEAR)
                    .text_color(quiet)
                    .child("What was imported can be taken out under Settings > Import.")
            });
            v_flex().children(rows).children(later).into_any_element()
        });
        let shown = chosen.clone();
        let question = match ask {
            Ask::First => {
                let backend = self.shared.backend.clone();
                question
                    .verb_by(move |cx| match import_from(&on(&shown, cx)) {
                        Some(verb) => (verb.into(), true),
                        None => ("Import".into(), false),
                    })
                    // Escape is "Not now" too.
                    .or("Not now", move |_, cx| {
                        let backend = backend.clone();
                        cx.background_spawn(async move { backend.answer_import(&[]) }).detach();
                    })
            }
            // Nothing is answered: it comes again at the next start, and until then all is read as before.
            Ask::Keep => question.or("Not now", |_, _| {}),
        };
        let this = cx.weak_entity();
        let question = question.then(move |window, cx| {
            let _ = this.update(cx, |this, cx| this.import_closed(window, cx));
        });
        let backend = self.shared.backend.clone();
        question.open(window, cx, move |_, cx| {
            let (backend, on) = (backend.clone(), on(&chosen, cx));
            cx.background_spawn(async move { backend.answer_import(&on) })
        });
    }

    /// An agent that appeared after the answer stays off until the person says yes. Each is told of once.
    fn tell_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(import) = &self.import else { return };
        let new = import.agents.iter().filter(|agent| agent.found.is_some() && agent.on.is_none());
        let new: Vec<Agent> = new.map(|agent| agent.agent).filter(|agent| !self.told_new.contains(agent)).collect();
        for agent in new {
            self.told_new.push(agent);
            let backend = self.shared.backend.clone();
            let off = backend.clone();
            cx.background_spawn(async move { off.import_agent(agent, false) }).detach();
            let name = words::agent(Some(agent)).unwrap_or_default();
            Toast::new(format!("new-agent-{name}"), Tone::You, format!("{name} is new on this computer"))
                .act("Import", move |_, cx| {
                    let backend = backend.clone();
                    cx.background_spawn(async move { backend.import_agent(agent, true) }).detach();
                })
                .show(window, cx);
        }
    }
}
