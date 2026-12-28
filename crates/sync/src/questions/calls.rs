//! The questions that this computer can put to another.

use super::handler::{Live, Work};
use super::{ANY_TIME, Ask, MAX_PICTURE, News, Next, PACE, check, question, said};
use crate::contact::why_not;
use crate::{ASK, Error, Link, Res, Team};
use agentmind::live::{Answer, Live as Picture, MOST_STEPS, Now, now};
use agentmind::models::{Choice, Model, Pick};
use agentmind::modes::Modes;
use agentmind::steps::{Output, Step};
use agentmind::usage::Breakdown;
use agentmind_changes::{Diff, FileChange, Scope};
use iroh::endpoint::VarInt;
use tokio::time::sleep;

impl Team {
    async fn name_of(&self, computer: &str) -> String {
        self.peer(computer).await.ok().flatten().map_or("That computer".into(), |peer| peer.name)
    }

    /// Asks one computer which sessions are running and where a new task could start.
    pub async fn live(&self, computer: &str) -> Res<Live> {
        self.ask(computer, &Ask::Live { about: Vec::new() }).await.map(|(live, ..): News| live)
    }

    /// Queues a follow-up on the computer that owns the session. With the same `request` it is queued only once.
    pub async fn follow_up(
        &self,
        computer: &str,
        request: &str,
        session: &str,
        text: &str,
        choice: &Choice,
    ) -> Delivery {
        let ask = Ask::FollowUp {
            request: request.into(),
            session: session.into(),
            text: text.into(),
            choice: choice.clone(),
        };
        if let Err(e) = check(&ask) {
            return Delivery::Refused(e.to_string());
        }
        if *choice != Choice::default() {
            // An older one would leave the choice out without a word. Nothing has left yet.
            match self.live(computer).await {
                Ok(live) if live.switches && (live.modes || choice.mode.is_none()) => {}
                Ok(_) if choice.mode.is_some() => return Delivery::Refused(no_mode(&self.name_of(computer).await)),
                Ok(_) => {
                    return Delivery::Refused(format!(
                        "{} has an older AgentMind that cannot change the model. Update it there, or send this without choosing one.",
                        self.name_of(computer).await
                    ));
                }
                Err(e) => return Delivery::NotSent(why_not(e)),
            }
        }
        let answer = match self.answer_to::<String>(computer, &ask).await {
            Err(Error::Unsure(_)) => return Delivery::Unsure,
            Err(e) => return Delivery::NotSent(why_not(e)),
            Ok(answer) => answer,
        };
        match answer {
            Ok(_) => Delivery::Done,
            // It hung up before it read this.
            Err(e @ Error::Cut { .. }) => Delivery::NotSent(why_not(e)),
            Err(Error::Unsure(_)) => Delivery::Unsure,
            Err(e) => Delivery::Refused(e.to_string()),
        }
    }

    /// Starts a task on one computer and returns the new session id. `request` works as in `follow_up`.
    pub async fn new_task(
        &self,
        computer: &str,
        request: &str,
        agent: &str,
        folder: &str,
        text: &str,
        choice: &Choice,
    ) -> Res<String> {
        let live = if *choice == Choice::default() { None } else { Some(self.live(computer).await?) };
        if let Some(live) = live.filter(|live| !live.chooses || !live.modes && choice.mode.is_some()) {
            let name = self.name_of(computer).await;
            if live.chooses {
                return Err(no_mode(&name).into());
            }
            return Err(format!("{name} has an older AgentMind that cannot use the chosen model or effort. Update it there, or start the task without choosing.").into());
        }
        let (request, agent, folder, text, choice) =
            (request.into(), agent.into(), folder.into(), text.into(), choice.clone());
        self.ask(computer, &Ask::NewTask { request, agent, folder, text, choice }).await
    }

    /// Whether another agent can go on with a session on one computer when this one asks. The error says why not.
    pub async fn hands_over(&self, computer: &str) -> Res<()> {
        let live = self.live(computer).await?;
        if live.hands_over && live.modes {
            return Ok(());
        }
        let name = self.name_of(computer).await;
        Err(match live.hands_over {
            true => format!("{name} does not know that this device is yours. Choose “My device” for this one there."),
            false => format!("{name} has an older AgentMind that cannot do this. Update it there."),
        }
        .into())
    }

    /// Has another agent go on with the work of a session there, and returns the new session id. `request` works as in
    /// `follow_up`.
    pub async fn go_on(
        &self,
        computer: &str,
        request: &str,
        session: &str,
        agent: &str,
        text: &str,
        choice: &Choice,
    ) -> Res<String> {
        self.hands_over(computer).await?;
        let (request, session, agent, text, choice) =
            (request.into(), session.into(), agent.into(), text.into(), choice.clone());
        self.ask(computer, &Ask::GoOn { request, session, agent, text, choice }).await
    }

    /// The models that an agent on one computer offers for a new task. None from an older AgentMind.
    pub async fn models(&self, computer: &str, agent: &str) -> Res<Vec<Model>> {
        if !self.live(computer).await?.chooses {
            return Ok(Vec::new());
        }
        self.ask(computer, &Ask::Models { agent: agent.into() }).await
    }

    /// The modes of a session on one computer. None from one that takes no mode from here.
    pub async fn session_modes(&self, computer: &str, session: &str) -> Res<Modes> {
        if !self.live(computer).await?.modes {
            return Ok(Modes::default());
        }
        self.ask(computer, &Ask::SessionModes { session: session.into() }).await
    }

    /// The modes that a new task can begin in there, for an agent whose modes are not the same everywhere. An older
    /// AgentMind hangs up.
    pub async fn task_modes(&self, computer: &str, agent: &str) -> Res<Modes> {
        self.ask(computer, &Ask::TaskModes { agent: agent.into() }).await
    }

    /// The models that a session on one computer can go on with. An error also says why there are none.
    pub async fn session_models(&self, computer: &str, session: &str) -> Res<Vec<Model>> {
        if !self.live(computer).await?.switches {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind that cannot change the model.").into());
        }
        self.ask(computer, &Ask::SessionModels { session: session.into() }).await
    }

    /// Tells the computer with a session what was chosen for its next message, or that it was taken back. Returns
    /// `Choices::at` there. It counts once, also when it is told again.
    pub async fn choose(&self, computer: &str, session: &str, pick: &Pick, on: bool, ago: u64) -> Res<i64> {
        self.ask(computer, &Ask::Choose { session: session.into(), pick: pick.clone(), on, ago }).await
    }

    /// Ends a turn on another computer. It counts only now, so nothing is kept for one that cannot be reached.
    pub async fn stop(&self, computer: &str, session: &str, turn: &str) -> Res<()> {
        self.ask(computer, &Ask::Stop { session: session.into(), turn: turn.into() }).await
    }

    /// Answers what an agent asks on the person's own other computer.
    pub async fn permit(&self, computer: &str, session: &str, id: &str, answer: &Answer) -> Res<()> {
        let (session, id) = (session.into(), id.into());
        let ask = match answer {
            // An older AgentMind knows these two, and offers nothing else.
            Answer::Allow | Answer::Deny => Ask::Permit { session, id, yes: *answer == Answer::Allow },
            answer => Ask::Answer { session, id, answer: answer.clone() },
        };
        self.ask(computer, &ask).await
    }

    /// The files a session changed, read on the computer that owns the session.
    pub async fn changed_files(&self, computer: &str, session: &str, scope: Scope) -> Res<Vec<FileChange>> {
        self.ask(computer, &Ask::ChangedFiles { session: session.into(), scope }).await
    }

    /// The changes in some of the files `changed_files` listed, by their `path`. They are asked for over one connection,
    /// so that the other computer finds out only once what to compare. It remembers that as long as the connection, so this one
    /// is always new.
    pub async fn diffs(&self, computer: &str, session: &str, scope: &Scope, paths: &[&str]) -> Res<Vec<Res<Diff>>> {
        let ask = |path: &&str| Ask::Diff { session: session.into(), scope: scope.clone(), path: path.to_string() };
        let asks: Vec<Ask> = paths.iter().map(ask).collect();
        asks.iter().try_for_each(check)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let mut diffs = Vec::new();
        for ask in &asks {
            diffs.push(question(&conn, &peer, ask).await);
        }
        conn.close(VarInt::from_u32(0), b"");
        Ok(diffs)
    }

    /// The files in a folder that `live` listed, relative to it and with forward slashes.
    pub async fn files(&self, computer: &str, folder: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::Files { folder: folder.into() }).await
    }

    /// The files below the folder of a session there.
    pub async fn session_files(&self, computer: &str, session: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::SessionFiles { session: session.into() }).await
    }

    /// See `Handler::find_file`.
    pub async fn find_file(&self, computer: &str, session: &str, from: &str, path: &str) -> Res<Option<String>> {
        self.ask(computer, &Ask::FindFile { session: session.into(), from: from.into(), path: path.into() }).await
    }

    /// Moves a follow-up that waits on the other computer: before another one from here, or behind them all. Both are named
    /// by their requests. Doing it twice changes nothing.
    pub async fn move_follow_up(&self, computer: &str, request: &str, before: Option<&str>) -> Res<()> {
        self.ask(computer, &Ask::Move { request: request.into(), before: before.map(String::from) }).await
    }

    /// Tells what an agent on another computer does, each time that changes, until the connection ends or this is dropped.
    pub async fn follow_page(&self, computer: &str, id: &str, tell: impl Fn(Picture)) -> Res<()> {
        let ask = Ask::Follow { id: id.into() };
        check(&ask)?;
        let mut asked = self.put(computer, &ask).await?;
        let mut steps: Vec<Now> = Vec::new();
        loop {
            let next: Result<Next, String> = asked.hear(MAX_PICTURE, ANY_TIME).await?;
            let (same, new) = next.map_err(|e| said(&asked.peer.name, &e))?;
            let mut live = tokio::task::spawn_blocking(move || new.checked(now())).await?;
            steps.truncate(same);
            steps.append(&mut live.steps);
            steps.truncate(MOST_STEPS);
            live.steps = steps.clone();
            tell(live);
            sleep(PACE / 2).await; // Nobody can keep this computer busy with more.
        }
    }

    /// What the agent did before a message on another computer, whose id there this is.
    pub async fn steps(&self, computer: &str, message: &str) -> Res<Option<Vec<Step>>> {
        self.ask(computer, &Ask::Steps { message: message.into() }).await
    }

    /// What came back from one step of a session or a sub-agent there.
    pub async fn output(&self, computer: &str, id: &str, step: &str) -> Res<Option<Output>> {
        let output: Option<Output> = self.ask(computer, &Ask::Output { id: id.into(), step: step.into() }).await?;
        Ok(tokio::task::spawn_blocking(|| output.map(Output::checked)).await?)
    }

    /// What stands in the context window of a session there.
    pub async fn context(&self, computer: &str, session: &str) -> Res<Option<Breakdown>> {
        if !self.live(computer).await?.tells_context {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind that cannot show this. Update it there.").into());
        }
        let found: Option<Breakdown> = self.ask(computer, &Ask::Context { session: session.into() }).await?;
        Ok(found.map(Breakdown::checked))
    }

    /// What a session there says to a question of a session here. Can take two minutes.
    pub async fn ask_session(&self, computer: &str, session: &str, question: &str) -> Res<String> {
        if !self.live(computer).await?.answers {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind whose sessions answer no questions.").into());
        }
        self.ask(computer, &Ask::Question { session: session.into(), text: question.into() }).await
    }

    /// About a page of the messages of a session or a sub-agent there, from one on.
    pub async fn work(&self, computer: &str, id: &str, from: &str) -> Res<Vec<Work>> {
        self.ask(computer, &Ask::Work { id: id.into(), from: from.into() }).await
    }
}

/// What became of a follow-up for another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    /// It is in the queue there.
    Done,
    /// That computer does not take it. A sentence says why.
    Refused(String),
    /// It never left.
    NotSent(Link),
    /// It may have arrived. Trying again with the same request is safe for a week.
    Unsure,
}

fn no_mode(name: &str) -> String {
    format!("{name} takes no mode from this device. Choose “My device” for this one there, or send it without a mode.")
}
