//! "Run" at a block of code, and what the agent of the session hears of it.

use super::terminal::{Became, Of, Terminal, Terminals};
use super::{Shared, parts};
use crate::theme;
use agentmind_desktop::app::Choice;
use agentmind_desktop::graph::Session;
use agentmind_desktop::keeper::{self, Turn};
use agentmind_desktop::ran::{self, Output};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashMap;
use std::time::Duration;

const SEEN: Duration = Duration::from_secs(5);

/// The key of the message, and where the block begins in its text.
pub type Block = (i64, usize);

#[derive(Default)]
pub struct Runs {
    all: HashMap<Block, Run>,
}

impl Runs {
    /// Whether something in this message ran or runs.
    pub fn knows(&self, message: i64) -> bool {
        self.all.keys().any(|(key, _)| *key == message)
    }
}

struct Run {
    /// Where the output goes.
    session: String,
    agent: Option<&'static str>,
    command: String,
    step: Step,
    terminal: WeakEntity<Terminal>,
    _hears: Option<Subscription>,
}

enum Step {
    /// It is not in the shell yet, or several lines wait for the Enter of the person.
    Waits,
    Runs {
        ends: bool,
    },
    /// Nothing was sent by itself.
    Ended(Output),
    Sending,
    /// For a moment it is in sight without the pointer.
    Sent {
        now: bool,
        /// The row of the queue says for what.
        waits: bool,
    },
    Refused,
}

impl Shared {
    /// Only after a click of the person.
    pub fn run(&self, session: &Session, block: Block, command: String, terminals: &Entity<Terminals>, cx: &mut App) {
        let terminal = terminals.update(cx, |terminals, cx| terminals.free(cx));
        let shared = self.clone();
        let hears = cx.subscribe(&terminal, move |_, Of(of, became), cx| {
            if *of == block {
                shared.became(block, became, cx);
            }
        });
        let run = Run {
            session: session.id.clone(),
            agent: (!keeper::takes_nothing(session)).then(|| words::speaker(session.agent)),
            command: command.clone(),
            step: Step::Waits,
            terminal: terminal.downgrade(),
            _hears: Some(hears),
        };
        self.runs.update(cx, |runs, cx| {
            runs.all.insert(block, run);
            cx.notify();
        });
        terminal.update(cx, |terminal, cx| terminal.run_block(block, command, cx));
    }

    fn became(&self, block: Block, became: &Became, cx: &mut App) {
        let step = match became {
            Became::Begun { ends } => Step::Runs { ends: *ends },
            Became::Ended(output)
                if self.layout.get().tell_runs
                    && self.runs.read(cx).all.get(&block).is_some_and(|run| run.agent.is_some()) =>
            {
                return self.tell_run(block, output.clone(), cx);
            }
            Became::Ended(output) => Step::Ended(output.clone()),
            Became::Refused => Step::Refused,
            Became::Gone => {
                return self.runs.update(cx, |runs, cx| {
                    runs.all.remove(&block);
                    cx.notify();
                });
            }
        };
        self.step(block, step, cx);
    }

    fn step(&self, block: Block, step: Step, cx: &mut App) {
        self.runs.update(cx, |runs, cx| {
            if let Some(run) = runs.all.get_mut(&block) {
                if !matches!(step, Step::Runs { .. }) {
                    run._hears = None;
                }
                run.step = step;
                cx.notify();
            }
        });
    }

    /// The button "Send output".
    fn send_output(&self, block: Block, cx: &mut App) {
        let Some(run) = self.runs.read(cx).all.get(&block) else { return };
        let output = match &run.step {
            Step::Ended(output) => Some(output.clone()),
            _ => run.terminal.upgrade().and_then(|terminal| terminal.update(cx, |terminal, _| terminal.output(block))),
        };
        if let Some(output) = output {
            self.tell_run(block, output, cx);
        }
    }

    /// As a follow-up of the person, by the same rules as one that they write.
    fn tell_run(&self, block: Block, output: Output, cx: &mut App) {
        let Some((id, command)) =
            self.runs.read(cx).all.get(&block).map(|run| (run.session.clone(), run.command.clone()))
        else {
            return;
        };
        self.step(block, Step::Sending, cx);
        let (shared, backend) = (self.clone(), self.backend.clone());
        cx.spawn(async move |cx| {
            let (to, printed) = (id.clone(), output.clone());
            let (joins, goes) = {
                let sessions = shared.sessions.borrow();
                let session = sessions.iter().find(|s| s.id == id);
                session.map_or((false, false), |s| (keeper::can(s, Turn::Open).now.yes(), words::goes_at_once(s)))
            };
            let sent = cx
                .background_spawn(async move {
                    let queued = backend.send(&to, &ran::message(&command, &printed), &Choice::default())?;
                    // It is safe in the queue. When the turn has just ended, it waits like any other.
                    let joined = joins
                        && backend
                            .send_now(&to, queued)
                            .inspect_err(|why| eprintln!("agentmind: a follow-up waits: {why}"))
                            .is_ok();
                    Ok::<_, String>(joined || goes)
                })
                .await;
            let step = match sent {
                Ok(sent) => Step::Sent { now: true, waits: !sent },
                Err(why) => {
                    let why = format!("The output was not sent. {}", words::plainly(&why));
                    shared.drafts().trouble(&id, why);
                    Step::Ended(output)
                }
            };
            cx.update(|cx| shared.step(block, step, cx));
            cx.background_executor().timer(SEEN).await;
            // It covers the end of a long line.
            cx.update(|cx| {
                if let Some(Run { step: Step::Sent { waits, .. }, .. }) = shared.runs.read(cx).all.get(&block) {
                    shared.step(block, Step::Sent { now: false, waits: *waits }, cx);
                }
            });
        })
        .detach();
    }
}

/// What stands beside Copy, and whether it has to be seen without the pointer.
pub fn sign(shared: &Shared, block: Block, run: impl Fn(&mut App) + 'static, cx: &App) -> (Div, bool) {
    let known = shared.runs.read(cx).all.get(&block);
    let step = known.map(|run| &run.step);
    let runs = matches!(step, Some(Step::Waits | Step::Runs { ends: true } | Step::Sending));
    let agent = known.and_then(|run| run.agent);
    let sends = agent.is_some() && matches!(step, Some(Step::Runs { .. } | Step::Ended(_)));
    let says = match (step, agent) {
        (Some(Step::Sent { waits: true, .. }), _) => Some("Waits in the queue".into()),
        (Some(Step::Sent { .. }), Some(agent)) => Some(format!("Sent to {agent}")),
        (Some(Step::Refused), _) => Some("This shell takes only one line at a time".into()),
        _ => None,
    };
    let shared = shared.clone();
    let send = sends.then(|| {
        Button::new("send-output")
            .ghost()
            .xsmall()
            .label("Send output")
            .on_click(move |_, _, cx| shared.send_output(block, cx))
    });
    let icon = if runs {
        let turns = parts::spinner(theme::SMALL_ICON, cx.theme().muted_foreground);
        div().id("runs").role(Role::Status).aria_label("Runs in the terminal").child(turns).into_any_element()
    } else {
        const NAME: &str = "Run in the terminal";
        let button = Button::new("run").ghost().xsmall().icon(assets::IconName::Play);
        button.tooltip(NAME).accessibility_label(NAME).on_click(move |_, _, cx| run(cx)).into_any_element()
    };
    let row = h_flex().gap(theme::TIGHT).when_some(says, |d, says| d.child(says)).children(send).child(icon);
    (row, step.is_some_and(|step| !matches!(step, Step::Sent { now: false, .. })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind_desktop::graph::State;
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn the_person_decides_whether_the_agent_hears_of_it(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-runs-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(gpui_kit::init);
        let session = Session { id: "session:a".into(), folder: Some(data.clone()), ..Session::default() };
        let block = (1, 0);
        let step = |session: &Session, tells: bool, became: Became, cx: &mut TestAppContext| {
            cx.update(|cx| {
                let mut layout = shared.layout.get();
                layout.tell_runs = tells;
                shared.layout.set(layout);
                let terminals = shared.terminals(session, cx).unwrap();
                shared.run(session, block, "ls".into(), &terminals, cx);
                shared.became(block, &became, cx);
                match shared.runs.read(cx).all.get(&block).map(|run| &run.step) {
                    None => "none",
                    Some(Step::Ended(_)) => "ended",
                    Some(Step::Sending) => "sending",
                    Some(_) => "other",
                }
            })
        };
        let ended = || Became::Ended(Output { text: "a".into(), lines: 1, code: Some(0) });
        assert_eq!(step(&session, true, ended(), cx), "sending");
        assert_eq!(step(&session, false, ended(), cx), "ended", "it waits for \"Send output\"");
        let cline = Session { agent: Some(agentmind_desktop::graph::Agent::Cline), ..session.clone() };
        assert_eq!(step(&cline, true, ended(), cx), "ended");
        assert_eq!(step(&session, true, Became::Gone, cx), "none");
        let mut sent = |now: Session| {
            *shared.sessions.borrow_mut() = vec![std::sync::Arc::new(now.clone())];
            step(&now, true, ended(), cx);
            cx.run_until_parked();
            cx.update(|cx| match shared.runs.read(cx).all.get(&block).map(|run| &run.step) {
                Some(Step::Sent { now: true, waits }) => !waits,
                _ => panic!("it was not sent"),
            })
        };
        let works = Session { state: State::Working, ..session.clone() };
        assert!(!sent(works.clone()), "the turn that runs cannot take it");
        assert!(sent(Session { joins: true, ..works }));
        let rests = Session { state: State::Ready, ..session };
        assert!(!sent(Session { queued: 1, ..rests.clone() }), "another one goes first");
        assert!(sent(rests));
        cx.run_until_parked();
        let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
    }
}
