use super::handler::{Behind, Live, Work};
use super::{ANY_TIME, Ask, Deed, How, MAX_PICTURE, MOST_OPEN, News, Next, PACE, check, question, said};
use crate::contact::why_not;
use crate::files::{Counted, Edit, Saved, Stamp};
use crate::{ASK, Error, Link, Res, Team};
use agentmind::live::{Answer, Live as Picture, MOST_STEPS, Now, now};
use agentmind::models::{Choice, Model, Pick};
use agentmind::modes::Modes;
use agentmind::steps::{Output, Step};
use agentmind::store::{Act, SessionMark, Wish};
use agentmind::suggested::Told;
use agentmind::usage::Breakdown;
use agentmind_changes::{Around, Diff, FileChange, Scope};
use iroh::endpoint::VarInt;
use serde_json::Value;
use tokio::time::sleep;

impl Team {
    async fn name_of(&self, computer: &str) -> String {
        self.peer(computer).await.ok().flatten().map_or("That computer".into(), |peer| peer.name)
    }

    pub async fn live(&self, computer: &str) -> Res<Live> {
        self.ask(computer, &Ask::Live { about: Vec::new() }).await.map(|(live, ..): News| live)
    }

    /// With the same `request` it is queued only once.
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
        match self.answer_to::<String>(computer, &ask).await {
            Ok(Ok(_)) => Delivery::Done,
            Err(Error::Unsure(_)) | Ok(Err(Error::Unsure(_))) => Delivery::Unsure,
            // It hung up before it read this.
            Err(e) | Ok(Err(e @ Error::Cut { .. })) => Delivery::NotSent(why_not(e)),
            Ok(Err(e)) => Delivery::Refused(e.to_string()),
        }
    }

    pub async fn new_task(
        &self,
        computer: &str,
        request: &str,
        (agent, account): (&str, Option<&str>),
        folder: &str,
        text: &str,
        choice: &Choice,
    ) -> Res<String> {
        self.knows(computer, account).await?;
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
        let account = account.map(String::from);
        self.ask(computer, &Ask::NewTask { request, agent, folder, text, choice, account }).await
    }

    /// One that is older than its accounts would take the usual one without a word.
    async fn knows(&self, computer: &str, account: Option<&str>) -> Res<()> {
        if account.is_none() { Ok(()) } else { self.does_all(computer).await }
    }

    async fn does_all(&self, computer: &str) -> Res<()> {
        if self.live(computer).await?.does_all {
            return Ok(());
        }
        Err(format!("{} has an older AgentMind that cannot do this. Update it there.", self.name_of(computer).await)
            .into())
    }

    pub async fn act(&self, computer: &str, deed: Deed) -> Res<()> {
        self.does_all(computer).await?;
        self.ask(computer, &Ask::Do { deed }).await
    }

    /// Returns the id there of the session that goes on. `request` works as in `follow_up`.
    pub async fn begin(&self, computer: &str, request: &str, session: &str, text: &str, how: How) -> Res<String> {
        self.does_all(computer).await?;
        let (request, session, text) = (request.into(), session.into(), text.into());
        self.ask(computer, &Ask::Begin { request, session, text, how }).await
    }

    /// See `Ask::Moving`.
    pub async fn moving(&self, computer: &str, session: &str, agent: &str, account: Option<&str>) -> Res<(bool, bool)> {
        self.does_all(computer).await?;
        let (session, agent, account) = (session.into(), agent.into(), account.map(String::from));
        self.ask(computer, &Ask::Moving { session, agent, account }).await
    }

    /// See `Ask::Commands`. Empty from an older AgentMind, whose sessions take none from here.
    pub async fn commands(&self, computer: &str, agent: Option<&str>, at: &str) -> Res<Vec<(String, String)>> {
        if !self.live(computer).await?.does_all {
            return Ok(Vec::new());
        }
        self.ask(computer, &Ask::Commands { agent: agent.map(String::from), at: at.into() }).await
    }

    /// See `Ask::SkillFiles`. An older AgentMind does not know the question, and then the error says so.
    pub async fn skill_files(&self, computer: &str, agent: Option<&str>, at: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::SkillFiles { agent: agent.map(String::from), at: at.into() }).await
    }

    pub async fn skill(
        &self,
        computer: &str,
        agent: Option<&str>,
        at: &str,
        name: &str,
    ) -> Res<Option<(String, String)>> {
        self.ask(computer, &Ask::Skill { agent: agent.map(String::from), at: at.into(), name: name.into() }).await
    }

    pub async fn happened(&self, computer: &str, session: &str) -> Res<Vec<Value>> {
        self.does_all(computer).await?;
        self.ask(computer, &Ask::Happened { session: session.into() }).await
    }

    pub async fn hands_over(&self, computer: &str) -> Res<()> {
        let live = self.live(computer).await?;
        if live.hands_over && live.modes {
            return Ok(());
        }
        let name = self.name_of(computer).await;
        Err(format!("{name} has an older AgentMind that cannot do this. Update it there.").into())
    }

    /// Returns the new session id. `request` works as in `follow_up`.
    pub async fn go_on(
        &self,
        computer: &str,
        request: &str,
        session: &str,
        (agent, account): (&str, Option<&str>),
        text: &str,
        choice: &Choice,
    ) -> Res<String> {
        self.hands_over(computer).await?;
        self.knows(computer, account).await?;
        let (request, session, agent, text, choice) =
            (request.into(), session.into(), agent.into(), text.into(), choice.clone());
        let account = account.map(String::from);
        self.ask(computer, &Ask::GoOn { request, session, agent, text, choice, account }).await
    }

    /// Empty from an older AgentMind.
    pub async fn models(&self, computer: &str, agent: &str, account: Option<&str>) -> Res<Vec<Model>> {
        self.knows(computer, account).await?;
        if !self.live(computer).await?.chooses {
            return Ok(Vec::new());
        }
        self.ask(computer, &Ask::Models { agent: agent.into(), account: account.map(String::from) }).await
    }

    /// Empty from one that takes no mode from here.
    pub async fn session_modes(&self, computer: &str, session: &str) -> Res<Modes> {
        if !self.live(computer).await?.modes {
            return Ok(Modes::default());
        }
        self.ask(computer, &Ask::SessionModes { session: session.into() }).await
    }

    /// For an agent whose modes are not the same everywhere. An older AgentMind hangs up.
    pub async fn task_modes(&self, computer: &str, agent: &str) -> Res<Modes> {
        self.ask(computer, &Ask::TaskModes { agent: agent.into() }).await
    }

    pub async fn session_models(&self, computer: &str, session: &str) -> Res<Vec<Model>> {
        if !self.live(computer).await?.switches {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind that cannot change the model.").into());
        }
        self.ask(computer, &Ask::SessionModels { session: session.into() }).await
    }

    /// Returns `Choices::at` there. It counts once, also when it is told again.
    pub async fn choose(&self, computer: &str, session: &str, pick: &Pick, on: bool, ago: u64) -> Res<i64> {
        self.ask(computer, &Ask::Choose { session: session.into(), pick: pick.clone(), on, ago }).await
    }

    /// It counts only now, as with `stop`. Returns what came of it.
    pub async fn lead(&self, computer: &str, session: &str, by: &str, act: &Act) -> Res<String> {
        if self.live(computer).await?.leads.is_none() {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind that cannot do this. Update it there.").into());
        }
        self.ask(computer, &Ask::Lead { session: session.into(), by: by.into(), act: act.clone() }).await
    }

    /// The ids in them are those there. What is open beyond the first 50 has no plan.
    pub async fn suggestions(&self, computer: &str, session: &str, open: &[String]) -> Res<Told> {
        let open = open.iter().take(MOST_OPEN).cloned().collect();
        let told: Told = self.ask(computer, &Ask::Suggestions { session: session.into(), open }).await?;
        Ok(tokio::task::spawn_blocking(|| told.checked()).await?)
    }

    /// Can take half a minute. Done twice, it starts once.
    pub async fn suggested(&self, computer: &str, session: &str, id: &str, start: bool) -> Res<()> {
        self.ask(computer, &Ask::Suggested { session: session.into(), id: id.into(), start }).await
    }

    /// Returns `Live::wish_lists` there.
    pub async fn wish(&self, computer: &str, wish: Wish) -> Res<i64> {
        self.ask(computer, &Ask::Wish { wish }).await
    }

    /// Returns the number of `Live::marks` there after it.
    pub async fn mark(&self, computer: &str, mark: SessionMark) -> Res<i64> {
        self.ask(computer, &Ask::Mark { mark }).await
    }

    /// It counts only now, so nothing is kept for one that cannot be reached.
    pub async fn stop(&self, computer: &str, session: &str, turn: &str) -> Res<()> {
        self.ask(computer, &Ask::Stop { session: session.into(), turn: turn.into() }).await
    }

    pub async fn come(&self, computer: &str, session: &str, on: bool) -> Res<()> {
        self.ask(computer, &Ask::Come { session: session.into(), on }).await
    }

    pub async fn let_session_go(&self, computer: &str, session: &str, sure: bool) -> Res<()> {
        self.ask(computer, &Ask::LetGo { session: session.into(), sure }).await
    }

    pub async fn permit(&self, computer: &str, session: &str, id: &str, answer: &Answer) -> Res<()> {
        let (session, id) = (session.into(), id.into());
        let ask = match answer {
            // An older AgentMind knows these two, and offers nothing else.
            Answer::Allow | Answer::Deny => Ask::Permit { session, id, yes: *answer == Answer::Allow },
            answer => Ask::Answer { session, id, answer: answer.clone() },
        };
        self.ask(computer, &ask).await
    }

    pub async fn changed_files(&self, computer: &str, session: &str, scope: Scope) -> Res<Vec<FileChange>> {
        self.ask(computer, &Ask::ChangedFiles { session: session.into(), scope }).await
    }

    /// `paths` as `changed_files` listed them. Over one connection, so that the other computer finds out only once
    /// what to compare. It remembers that as long as the connection, so this one is always new.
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

    /// Relative to a folder that `live` listed, with forward slashes.
    pub async fn files(&self, computer: &str, folder: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::Files { folder: folder.into() }).await
    }

    pub async fn session_files(&self, computer: &str, session: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::SessionFiles { session: session.into() }).await
    }

    // shortcut: with more than 50 ignored folders open the list stays as it was, ask in parts when somebody opens so many.
    pub async fn ignored(&self, computer: &str, session: &str, open: &[String]) -> Res<Vec<String>> {
        self.ask(computer, &Ask::Ignored { session: session.into(), open: open.to_vec() }).await
    }

    pub async fn find_file(&self, computer: &str, session: &str, from: &str, path: &str) -> Res<Option<String>> {
        self.ask(computer, &Ask::FindFile { session: session.into(), from: from.into(), path: path.into() }).await
    }

    /// The device with the session writes, after its own `check` and its own border (ADR 0045), as in those below.
    pub async fn make_file(&self, computer: &str, session: &str, path: &str) -> Res<()> {
        let ask = Ask::MakeFile { session: session.into(), path: path.into(), folder: false };
        self.ask(computer, &ask).await
    }

    pub async fn make_folder(&self, computer: &str, session: &str, path: &str) -> Res<()> {
        let ask = Ask::MakeFile { session: session.into(), path: path.into(), folder: true };
        self.ask(computer, &ask).await
    }

    pub async fn move_file(&self, computer: &str, session: &str, from: &str, to: &str) -> Res<()> {
        let ask = Ask::MoveFile { session: session.into(), from: from.into(), to: to.into() };
        self.ask(computer, &ask).await
    }

    pub async fn copy_file(&self, computer: &str, session: &str, from: &str, into: &str) -> Res<String> {
        let ask = Ask::CopyFile { session: session.into(), from: from.into(), into: into.into() };
        self.ask(computer, &ask).await
    }

    /// Gives what the system there calls the place it went to.
    pub async fn trash_file(&self, computer: &str, session: &str, path: &str) -> Res<String> {
        self.ask(computer, &Ask::TrashFile { session: session.into(), path: path.into() }).await
    }

    pub async fn count_files(&self, computer: &str, session: &str, path: &str) -> Res<Counted> {
        self.ask(computer, &Ask::CountFiles { session: session.into(), path: path.into() }).await
    }

    pub async fn edit_file(&self, computer: &str, session: &str, path: &str) -> Res<Edit> {
        self.ask(computer, &Ask::EditFile { session: session.into(), path: path.into() }).await
    }

    pub async fn save_file(&self, computer: &str, session: &str, path: &str, text: &str, stamp: Stamp) -> Res<Saved> {
        let ask = Ask::SaveFile { session: session.into(), path: path.into(), text: text.into(), stamp };
        self.ask(computer, &ask).await
    }

    /// Without `before` it goes last. Both are named by their requests. Doing it twice changes nothing.
    pub async fn move_follow_up(&self, computer: &str, request: &str, before: Option<&str>) -> Res<()> {
        self.ask(computer, &Ask::Move { request: request.into(), before: before.map(String::from) }).await
    }

    /// `request` is that of the follow-up.
    pub async fn send_now(&self, computer: &str, request: &str) -> Res<()> {
        self.ask(computer, &Ask::Now { request: request.into() }).await
    }

    /// Goes on until the connection ends or this is dropped.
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

    pub async fn steps(&self, computer: &str, message: &str) -> Res<Option<Vec<Step>>> {
        self.ask(computer, &Ask::Steps { message: message.into() }).await
    }

    pub async fn output(&self, computer: &str, id: &str, step: &str) -> Res<Option<Output>> {
        let output: Option<Output> = self.ask(computer, &Ask::Output { id: id.into(), step: step.into() }).await?;
        Ok(tokio::task::spawn_blocking(|| output.map(Output::checked)).await?)
    }

    pub async fn context(&self, computer: &str, session: &str) -> Res<Option<Breakdown>> {
        if !self.live(computer).await?.tells_context {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind that cannot show this. Update it there.").into());
        }
        let found: Option<Breakdown> = self.ask(computer, &Ask::Context { session: session.into() }).await?;
        Ok(found.map(Breakdown::checked))
    }

    // shortcut: what is open beyond the first 50 stays unread, ask in parts when somebody opens so many.
    pub async fn background(&self, computer: &str, session: &str, open: &[String]) -> Res<Behind> {
        let open = open.iter().take(MOST_OPEN).cloned().collect();
        let all: Behind = self.ask(computer, &Ask::Background { session: session.into(), open }).await?;
        let checked =
            move || all.into_iter().map(|(task, output)| (task.checked(), output.map(Output::checked))).collect();
        Ok(tokio::task::spawn_blocking(checked).await?)
    }

    /// Can take ten seconds.
    pub async fn end_background(&self, computer: &str, session: &str, task: &str) -> Res<()> {
        self.ask(computer, &Ask::EndBackground { session: session.into(), task: task.into() }).await
    }

    pub async fn branches(&self, computer: &str, session: &str) -> Res<(String, String)> {
        self.ask(computer, &Ask::Branches { session: session.into() }).await
    }

    pub async fn around(&self, computer: &str, session: &str) -> Res<Around> {
        self.ask(computer, &Ask::Around { session: session.into() }).await
    }

    /// Can take two minutes, and five for a person who asks `aside`.
    pub async fn ask_session(&self, computer: &str, session: &str, question: &str, aside: bool) -> Res<String> {
        if !self.live(computer).await?.answers {
            let name = self.name_of(computer).await;
            return Err(format!("{name} has an older AgentMind whose sessions answer no questions.").into());
        }
        self.ask(computer, &Ask::Question { session: session.into(), text: question.into(), aside }).await
    }

    pub async fn work(&self, computer: &str, id: &str, from: &str) -> Res<Vec<Work>> {
        self.ask(computer, &Ask::Work { id: id.into(), from: from.into() }).await
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    Done,
    Refused(String),
    NotSent(Link),
    /// It may have arrived. Trying again with the same request is safe for a week.
    Unsure,
}

fn no_mode(name: &str) -> String {
    format!(
        "{name} has an older AgentMind that takes no mode from this device. Update it there, or send it without a mode."
    )
}
