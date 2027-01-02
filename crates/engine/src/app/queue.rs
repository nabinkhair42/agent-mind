use super::work::{branches, folder, shown_path};
use super::{App, Choice, Command, HERE, Reply, hide, text};
use crate::agents::{Agents, Folders, bare};
use crate::graph::{self, Agent};
use crate::team::give;
use agentmind::live::Answer;
use agentmind::store::{Store, held};
use agentmind::{attached, pictures, turns};
use agentmind_changes as changes;
use agentmind_messaging::{self as messaging, Stopped};
use agentmind_sync::{self as sync, Deed, Near};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Another device never gets this row.
const SKILLS: &str = "skills";
const MOST_SKILLS: usize = 5000;

impl App {
    /// One that is offline may be new when it is back.
    pub fn takes_files(&self, at: &str) -> Reply<()> {
        let computer = if at.starts_with("session:") {
            self.elsewhere(at)?.map(|(computer, _)| computer)
        } else {
            Some(at.to_string())
        };
        let old =
            |near: &Near| Some(&near.peer.id) == computer.as_ref() && near.link.online() && !near.live.takes_files;
        if self.team.near().iter().any(old) { Err(sync::NEEDS_NEW.into()) } else { Ok(()) }
    }

    pub(super) fn can_go(&self, computer: &str, message: &str) -> Reply<()> {
        let (_, files) = attached::pack(&self.folders.data, message).map_err(text)?;
        if files.is_empty() { Ok(()) } else { self.takes_files(computer) }
    }

    /// For a file that is no picture and waits for another computer. Gives the path of the copy.
    pub fn keep_file(&self, path: &Path) -> Reply<String> {
        attached::keep(&self.folders.data, path).map_err(text)
    }

    pub fn keep_picture(&self, from: impl std::io::Read) -> Reply<Option<String>> {
        pictures::keep(&self.folders.data, from).map_err(text)
    }

    /// For a long text that somebody pasted, which goes along as a file.
    pub fn keep_paste(&self, words: &str) -> Reply<attached::Paste> {
        attached::keep_paste(&self.folders.data, words).map_err(text)
    }

    /// So many bytes of it at `most`.
    pub fn pasted(&self, path: &str, most: usize) -> Reply<String> {
        attached::pasted(&self.folders.data, path, most as u64).map_err(text)
    }

    /// A text from the graph with the paths of the pasted texts in it, so that it can be sent once more.
    pub fn placed(&self, words: &str) -> String {
        attached::placed(&self.folders.data, words).into_owned()
    }

    /// The copies that a text names. None for one that is gone.
    pub fn copies(&self, text: &str) -> Vec<(String, Option<PathBuf>)> {
        let found = |path: String| (pictures::copy(&self.folders.data, &path), path);
        pictures::taken(text).1.into_iter().map(found).map(|(copy, path)| (path, copy)).collect()
    }

    /// A follow-up for a teammate's session waits here until that computer can be reached, for 7 days at most, and
    /// stays in the queue until that computer says that the agent has it, or why not. From this one on the session
    /// works with the `choice`, one of `session_models`, or the follow-up fails.
    pub fn send(&self, session: &str, message: &str, choice: &Choice) -> Reply<i64> {
        self.send_keyed(session, message, choice, None)
    }

    /// `key` is the one that the window gave the message at Enter, by which it knows after a restart that the message is in
    /// the queue already.
    pub fn send_keyed(&self, session: &str, message: &str, choice: &Choice, key: Option<&str>) -> Reply<i64> {
        if let Some((computer, _)) = self.elsewhere(session)? {
            self.can_go(&computer, message)?;
            if let Some(near) = self.team.one(&computer).filter(|near| near.link.apart()) {
                return Err(near.link.problem(&near.peer.name).unwrap_or_default());
            }
            if messaging::command(message).is_some() {
                self.does_all(&computer)?;
            }
            let id =
                messaging::enqueue_to(&self.graph()?.store(), bare(session), message, choice, key).map_err(text)?;
            self.team.post();
            return Ok(id);
        }
        let message = &told(&self.folders, &self.agents, session, message)?;
        let command = self.is_command(session, message)?;
        let store = self.graph()?.store();
        let id = if command {
            messaging::enqueue_command(&store, bare(session), message, choice, key)
        } else {
            messaging::enqueue_keyed(&store, bare(session), message, choice, key)
        };
        let id = id.map_err(text)?;
        self.agents.wake();
        self.choices.leaves(bare(session), choice);
        Ok(id)
    }

    /// Those of `keys`, given at Enter, that the queue has.
    pub fn queued_keys(&self, keys: &[String]) -> Reply<Vec<String>> {
        messaging::having(&self.graph()?.store(), keys).map_err(text)
    }

    /// The person began to write to `session`. Where AgentMind would hand the message to a program of its own, that
    /// program starts now in the background, without a word, so that it is there at Enter (issue 96).
    pub fn ready(&self, session: &str) {
        if !self.may_read().contains(&Agent::Claude) || !matches!(self.elsewhere(session), Ok(None)) {
            return;
        }
        let (folders, session) = (self.folders.clone(), bare(session).to_string());
        // A reason why none started is no news: the message says it again at Enter.
        std::thread::spawn(move || {
            if let Ok(store) = Store::open(&folders.graph()) {
                let _ = messaging::ready(&store, &folders.homes(), &session);
            }
        });
    }

    /// As it was written, which the window never sees if it holds a secret.
    pub fn send_again(&self, session: &str, id: i64) -> Reply<()> {
        messaging::send_again(&self.graph()?.store(), bare(session), id).map_err(text)?;
        self.agents.wake();
        self.team.post();
        Ok(())
    }

    /// Only for the click of the person in this window, after they saw `folder`. No agent, command or other device may
    /// call it, because Claude Code then starts the hooks and servers of that project without asking.
    pub fn trust_folder(&self, folder: &Path) -> Reply<()> {
        messaging::trust(&self.folders.data, folder).map_err(text)
    }

    /// Where the session is open, whichever login and mode it has there.
    pub fn send_there(&self, session: &str, id: i64) -> Reply<()> {
        messaging::send_there(&self.graph()?.store(), bare(session), id).map_err(text)?;
        self.agents.wake();
        self.team.post();
        Ok(())
    }

    pub fn send_last_again(&self, sessions: &[String]) -> Reply<()> {
        for session in sessions {
            let queue = self.agents.queue(&self.graph()?.store(), session).map_err(text)?;
            if let Some(last) = queue.iter().rfind(|one| one.failed.is_some()) {
                return self.send_again(session, last.id);
            }
        }
        Err("Nothing is left to send again.".into())
    }

    /// `was` is its text as it was shown.
    pub fn reword(&self, session: &str, id: i64, was: &str, message: &str) -> Reply<()> {
        let told = match self.elsewhere(session)? {
            Some((computer, _)) => {
                self.can_go(&computer, message)?;
                message.to_string()
            }
            None => told(&self.folders, &self.agents, session, message)?,
        };
        let message = &told;
        let command = self.is_command(session, message)?;
        messaging::reword(&self.graph()?.store(), bare(session), id, was, message, command).map_err(text)?;
        self.agents.wake();
        Ok(())
    }

    pub fn remove_followup(&self, session: &str, id: i64) -> Reply<()> {
        messaging::remove(&self.graph()?.store(), bare(session), id).map_err(text)?;
        self.agents.wake();
        self.choices.stays(bare(session));
        Ok(())
    }

    /// None is the end. It goes on waiting where it is, here or on a teammate's computer, and only changes places with
    /// others that wait there too. Moved before one that an agent is taking, it comes right after that one.
    pub fn move_followup(&self, session: &str, id: i64, before: Option<i64>) -> Reply<()> {
        let bare = bare(session);
        let there = messaging::move_there(&self.graph()?.store(), bare, id, before).map_err(text)?;
        if let Some((request, next)) = there {
            let (computer, _) = self.elsewhere(session)?.ok_or("That session is not on another computer.")?;
            self.newer(&computer)?;
            self.team.ask(&computer, async |team| team.move_follow_up(&computer, &request, next.as_deref()).await)?;
            // When it ended a moment ago, there is nothing left to show in another place.
            let _ = messaging::move_to(&self.graph()?.store(), bare, id, before);
            return Ok(());
        }
        messaging::move_to(&self.graph()?.store(), bare, id, before).map_err(text)?;
        self.agents.wake();
        Ok(())
    }

    /// The agent reads it after its present step, and nothing is cut off. When the turn has ended meanwhile it goes as
    /// a normal one. Either way it goes once.
    pub fn send_now(&self, session: &str, id: i64) -> Reply<()> {
        // Its own connection, because the agent can be asked for its mode.
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        messaging::send_now(&store, &self.folders.homes(), bare(session), id).map_err(text)?;
        let there = messaging::now_there(&self.graph()?.store(), id).map_err(text)?;
        if let Some((request, (computer, _))) = there.zip(self.elsewhere(session)?) {
            let asked = self.team.ask(&computer, async |team| team.send_now(&computer, &request).await);
            if asked.is_err() {
                messaging::joined(&self.graph()?.store(), &computer, &request, false).map_err(text)?;
            }
            return asked;
        }
        self.agents.wake();
        Ok(())
    }

    /// Also holds those behind it. Ends by itself 30 seconds after the last call, so the window has to repeat it. Fails
    /// when the follow-up has left already.
    pub fn hold_followup(&self, session: &str, id: i64, held: bool) -> Reply<()> {
        messaging::hold(&self.graph()?.store(), bare(session), id, held).map_err(text)?;
        if !held {
            self.agents.wake();
        }
        Ok(())
    }

    /// The first one goes when the session can take it. Two agents take nothing after a stop, so it fails for their
    /// open sessions.
    pub fn go_on(&self, session: &str) -> Reply<()> {
        if let Some((computer, session)) = self.elsewhere(session)? {
            return self.act(&computer, Deed::GoOn { session });
        }
        goes_on(&self.agents, &self.graph()?.store(), session)
    }

    /// Empty when the agent reads them as plain text, and when the session takes nothing. Its own device is asked. Can take ten
    /// seconds.
    pub fn commands(&self, session: &str) -> Reply<Vec<Command>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.files_there(&computer, None, &there);
                self.commands_there(&computer, None, &there)
            }
            None => {
                let skills = session_skills(&self.folders, &self.agents, session)?;
                self.with_files(skills.iter().map(|skill| skill.name.clone()));
                Ok(self.know(commands(&self.folders, &self.agents, session)?))
            }
        }
    }

    /// The names of skills that have a `SKILL.md` which a click can open. Only from memory, so the window's thread can ask.
    pub fn skill_files(&self) -> Arc<HashSet<String>> {
        held(&self.team.skill_files).clone()
    }

    /// Names that have a `SKILL.md`, as `commands` finds them.
    pub fn with_files(&self, names: impl Iterator<Item = String>) {
        let mut known = held(&self.team.skill_files);
        let new: Vec<String> = names.filter(|name| !known.contains(name)).collect();
        if !new.is_empty() && known.len() < MOST_SKILLS {
            *known = Arc::new(known.iter().cloned().chain(new).collect());
        }
    }

    /// An older AgentMind there does not know the question: then its skills have no file to open.
    fn files_there(&self, computer: &str, agent: Option<&str>, at: &str) {
        if let Ok(names) = self.team.ask(computer, async |team| team.skill_files(computer, agent, at).await) {
            self.with_files(names.into_iter().take(MOST_SKILLS));
        }
    }

    /// The path and the Markdown of the `SKILL.md` that the list of this session found for `name`, from its device.
    pub fn skill(&self, session: &str, name: &str) -> Reply<Option<(String, String)>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.team.ask(&computer, async |team| team.skill(&computer, None, &there, name).await)
            }
            None => session_skill(&self.folders, &self.agents, session, name),
        }
    }

    /// The file and the description of the skill `name` for its card, from the same list as `skill`. On another device
    /// the words come from what its commands say, which a 0.9.1 answers too, without the folder that we add to twins.
    pub fn skill_card(&self, session: &str, name: &str) -> Reply<Option<(String, String)>> {
        let Some((computer, there)) = self.elsewhere(session)? else {
            let skills = session_skills(&self.folders, &self.agents, session)?;
            let found = skills.iter().find(|skill| skill.name == name);
            return Ok(found.map(|skill| (hide(&skill.file.to_string_lossy()), hide(&skill.about))));
        };
        let Some((file, _)) = self.skill(session, name)? else { return Ok(None) };
        let listed = self.commands_there(&computer, None, &there)?;
        let about = listed.into_iter().find(|command| command.name == name).map(|command| command.about);
        Ok(Some((file, hide(without_folder(&about.unwrap_or_default())))))
    }

    /// The same for a new task in `folder` of `computer`.
    pub fn task_skill(
        &self,
        computer: &str,
        agent: Agent,
        folder: &str,
        name: &str,
    ) -> Reply<Option<(String, String)>> {
        if computer != HERE {
            return self.team.ask(computer, async |team| team.skill(computer, Some(agent.name()), folder, name).await);
        }
        task_skill(&self.folders, agent, Path::new(folder), name)
    }

    /// `folder` is one of `computer`. Can take ten seconds.
    /// `account` is the one that the task starts with, None for the usual one.
    pub fn task_commands(
        &self,
        computer: &str,
        agent: Agent,
        account: Option<&str>,
        folder: &str,
    ) -> Reply<Vec<Command>> {
        if computer != HERE {
            self.files_there(computer, Some(agent.name()), folder);
            return self.commands_there(computer, Some(agent.name()), folder);
        }
        let found = messaging::skills::found(&self.folders.places(), agent, Path::new(folder));
        self.with_files(found.into_iter().map(|skill| skill.name));
        let account = messaging::accounts::chosen(&self.folders.data, agent, account).map_err(text)?;
        Ok(self.know(task_commands(&self.folders, agent, account.as_ref(), Path::new(folder))?))
    }

    fn commands_there(&self, computer: &str, agent: Option<&str>, at: &str) -> Reply<Vec<Command>> {
        let all = self.team.ask(computer, async |team| team.commands(computer, agent, at).await)?;
        let all = all.into_iter().take(MOST_SKILLS).map(|(name, about)| Command { name, about });
        Ok(self.know(all.collect()))
    }

    pub(super) fn know(&self, listed: Vec<Command>) -> Vec<Command> {
        let listed: Vec<_> = listed.into_iter().filter_map(offered).collect();
        let Ok(graph) = self.graph() else { return listed };
        let store = graph.store(); // Held to the end, because two agents can answer at once.
        self.load_skills(&store); // Perhaps before the first overview.
        let known = self.skills();
        if listed.iter().any(|command| !known.contains(&command.name)) && known.len() < MOST_SKILLS {
            let all: HashSet<_> = known.iter().cloned().chain(listed.iter().map(|one| one.name.clone())).collect();
            let kept = serde_json::to_string(&all).unwrap_or_default();
            if let Err(e) = store.set_meta(SKILLS, &kept) {
                eprintln!("agentmind: the names of the skills were not kept: {e}");
            }
            *held(&self.skills) = Arc::new(all);
        }
        listed
    }

    /// Only from memory, so the window's thread can ask.
    pub fn skills(&self) -> Arc<HashSet<String>> {
        held(&self.skills).clone()
    }

    pub(super) fn load_skills(&self, store: &Store) {
        let mut known = held(&self.skills);
        if known.is_empty()
            && let Some(kept) = store.meta(SKILLS).ok().flatten().and_then(|kept| serde_json::from_str(&kept).ok())
        {
            *known = Arc::new(kept);
        }
    }

    /// What stands in a text for a session that the person tagged with `@`, here or of a teammate. `here` says that the
    /// agent which reads it is on this computer: a path of this one means nothing on another.
    pub fn mention(&self, session: &str, here: bool) -> Reply<String> {
        let program = if here { messaging::in_shell() } else { "agentmind".into() };
        let mention = self
            .graph()?
            .store()
            .mention(session, &program)
            .map_err(text)?
            .ok_or("AgentMind does not know this session.")?;
        Ok(hide(&mention).lines().map(changes::visible).collect::<Vec<_>>().join("\n"))
    }

    /// The text with which another agent goes on. Asks git for the branch. The folder and the branch are only known for
    /// a session of this computer. `beside` is how many bytes the task has without it, so that the two fit into one.
    pub fn hand_over(&self, session: &str, beside: usize) -> Reply<String> {
        hand_over(&self.graph()?.main, session, beside)
    }

    /// OpenCode and VS Code can take ten seconds to list theirs, so for them a text that begins like one is queued at
    /// once, and `messaging::deliver` asks before it goes.
    fn is_command(&self, session: &str, message: &str) -> Reply<bool> {
        if self.elsewhere(session)?.is_some() {
            return Ok(messaging::command(message).is_some());
        }
        is_command(&self.folders, &self.agents, session, message)
    }

    /// `turn` is from a picture of the session, see `Live::turn`, so it never ends the one after it. A teammate's
    /// computer has to be there now: nothing waits for it. Can take ten seconds.
    pub fn stop_turn(&self, session: &str, turn: &str) -> Reply<Stopped> {
        let elsewhere = self.elsewhere(session)?;
        let said = self.agents.keeper.stop(session, || match &elsewhere {
            Some((computer, there)) => {
                // Another device does not say what its stop did, so only its record tells.
                self.team.ask(computer, async |team| team.stop(computer, there, turn).await).map(|()| Stopped::Unsure)
            }
            None => crate::team::stop(&self.folders, bare(session), turn),
        })?;
        self.agents.wake();
        Ok(said)
    }

    /// The session goes on here, or on its own device, once the program that has it open lets go of it (ADR 0034). `account`
    /// has the words for it too, only after the person said yes to it. Can take ten seconds.
    pub fn continue_here(&self, session: &str, account: Option<(Option<&str>, &str, &Choice)>) -> Reply<()> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            match account {
                Some((account, words, choice)) => {
                    self.can_go(&computer, words)?;
                    self.team.ask(&computer, async |team| {
                        let given = give(team, &self.folders.data, &computer, words).await;
                        let text =
                            given.map_err(|_| sync::Error::Told("The files of this message did not arrive.".into()))?;
                        let (session, account) = (there.clone(), account.map(String::from));
                        team.act(&computer, Deed::Come { session, account, text, choice: choice.clone() }).await
                    })?
                }
                None => self.team.ask(&computer, async |team| team.come(&computer, &there, true).await)?,
            }
        } else {
            crate::team::come(&self.folders, bare(session), true, account)?;
        }
        self.agents.wake();
        Ok(())
    }

    pub fn stay_there(&self, session: &str) -> Reply<()> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.team.ask(&computer, async |team| team.come(&computer, &there, false).await)?
            }
            None => crate::team::come(&self.folders, bare(session), false, None)?,
        }
        self.agents.wake();
        Ok(())
    }

    /// Ends the program of AgentMind, so that the session can be opened somewhere else. Without `sure` one that works is
    /// refused. Can take fifteen seconds.
    pub fn let_go(&self, session: &str, sure: bool) -> Reply<()> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.team.ask(&computer, async |team| team.let_session_go(&computer, &there, sure).await)?
            }
            None => crate::team::let_go(&self.folders, bare(session), sure)?,
        }
        self.agents.wake();
        Ok(())
    }

    /// Only for a session of Claude Code on this device. Can take ten seconds.
    pub fn open_in_app(&self, session: &str) -> Reply<()> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        messaging::open_in_app(&store, &self.folders.homes(), bare(session)).map_err(|e| hide(&text(e)))
    }

    /// `id` is from `Live::permission`. Can take three seconds.
    pub fn permit(&self, session: &str, id: &str, answer: &Answer) -> Reply<()> {
        let elsewhere = self.elsewhere(session)?;
        self.agents.keeper.answer(session, id, || match &elsewhere {
            Some((computer, there)) => {
                self.team.ask(computer, async |team| team.permit(computer, there, id, answer).await)
            }
            None => crate::team::permit(&self.folders, bare(session), id, answer),
        })?;
        self.agents.wake();
        Ok(())
    }
}

/// See `App::hand_over`.
pub(super) fn hand_over(store: &Mutex<Store>, session: &str, beside: usize) -> Reply<String> {
    let place = folder(store, session).map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
    let branch = if place.is_empty() { None } else { branches(store, session).ok() };
    let branch = branch.map(|(branch, _)| branch).unwrap_or_default();
    let text = held(store).hand_over(session, &place, &branch, beside).map_err(text)?;
    let text = text.ok_or("AgentMind does not know this session.")?;
    Ok(hide(&text).lines().map(changes::visible).collect::<Vec<_>>().join("\n"))
}

/// `session` is one of this device, with `session:`, here and below.
pub(crate) fn goes_on(agents: &Agents, store: &Store, session: &str) -> Reply<()> {
    let live = agents.keeper.live();
    let paused = agents.paused(store, &live).map_err(text)?;
    // Some take nothing in an open session before the person writes there, see `Session::waits_there`.
    let waits = live.get(session).zip(paused.get(session)).is_some_and(|(open, pause)| {
        pause.why == turns::Why::Stopped
            && Agent::named(&open.agent)
                .is_some_and(|agent| messaging::facts::waits_there(agent, &open.session, open.started_at, pause.since))
    });
    if waits {
        return Err(
            "You stopped this session, so its agent takes nothing until you write in the session itself.".into()
        );
    }
    messaging::go_on(store, bare(session)).map_err(text)?;
    agents.wake();
    Ok(())
}

/// What the agent lists, then the skills that AgentMind found. None where the session takes nothing.
pub(crate) fn commands(folders: &Folders, agents: &Agents, session: &str) -> Reply<Vec<Command>> {
    let listed = listed(folders, agents, session)?;
    Ok(messaging::skills::with_listed(listed, &session_skills(folders, agents, session)?))
}

pub(crate) fn task_commands(
    folders: &Folders,
    agent: Agent,
    account: Option<&messaging::Account>,
    folder: &Path,
) -> Reply<Vec<Command>> {
    let store = Store::open(&folders.graph()).map_err(text)?;
    let listed = messaging::task_commands(&store, &folders.homes(), agent, account, folder).map_err(text)?;
    Ok(messaging::skills::with_listed(listed, &messaging::skills::found(&folders.places(), agent, folder)))
}

pub(crate) fn session_skills(
    folders: &Folders,
    agents: &Agents,
    session: &str,
) -> Reply<Vec<messaging::skills::Skill>> {
    match agents.keeper.live().get(session) {
        Some(open) if !open.can_send => Ok(Vec::new()),
        _ => {
            let store = Store::open(&folders.graph()).map_err(text)?;
            messaging::skills::of_session(&store, &folders.places(), bare(session)).map_err(text)
        }
    }
}

/// A person's words as the agent of the session gets them, with the note about the skills that they name.
pub(crate) fn told(folders: &Folders, agents: &Agents, session: &str, message: &str) -> Reply<String> {
    let skills = session_skills(folders, agents, session)?;
    Ok(messaging::skills::told(message, &skills, || listed(folders, agents, session).unwrap_or_default()))
}

/// The same for a new task, or another agent that goes on in `folder`.
pub(crate) fn told_task(
    folders: &Folders,
    agent: Agent,
    account: Option<&messaging::Account>,
    folder: &Path,
    task: &str,
) -> String {
    let skills = messaging::skills::found(&folders.places(), agent, folder);
    let listed = || {
        let store = Store::open(&folders.graph()).ok();
        store
            .and_then(|store| messaging::task_commands(&store, &folders.homes(), agent, account, folder).ok())
            .unwrap_or_default()
    };
    messaging::skills::told(task, &skills, listed)
}

/// The same for a session that goes on in a copy or with `account`. Unlike `told` it also looks when a program that takes
/// no messages has the session open. Without a known folder the words stay as they are.
pub(crate) fn told_as(
    folders: &Folders,
    store: &Store,
    account: Option<&messaging::Account>,
    session: &str,
    words: &str,
) -> String {
    let source = graph::sources(&store.conn).unwrap_or_default().remove(session);
    match source.filter(|(_, folder)| !folder.as_os_str().is_empty()) {
        Some((agent, folder)) => told_task(folders, agent, account, &folder, words),
        None => words.into(),
    }
}

/// The `SKILL.md` that the list of the session or the task found for this name, as Markdown without its front
/// matter and with secrets covered. None when no folder has it.
pub(crate) fn skill_page(skills: &[messaging::skills::Skill], name: &str) -> Reply<Option<(String, String)>> {
    let page = messaging::skills::page(skills, name).map_err(text)?;
    Ok(page.map(|(file, words)| (hide(&file.to_string_lossy()), hide(&words))))
}

pub(crate) fn session_skill(
    folders: &Folders,
    agents: &Agents,
    session: &str,
    name: &str,
) -> Reply<Option<(String, String)>> {
    skill_page(&session_skills(folders, agents, session)?, name)
}

pub(crate) fn task_skill(
    folders: &Folders,
    agent: Agent,
    folder: &Path,
    name: &str,
) -> Reply<Option<(String, String)>> {
    skill_page(&messaging::skills::found(&folders.places(), agent, folder), name)
}

/// Only what the agent lists itself.
fn listed(folders: &Folders, agents: &Agents, session: &str) -> Reply<Vec<Command>> {
    let (live, homes) = (agents.keeper.live(), folders.homes());
    match live.get(session) {
        Some(open) => Ok(match Agent::named(&open.agent).filter(|_| open.can_send) {
            Some(agent) => messaging::commands(&homes, agent, &open.session),
            None => Vec::new(),
        }),
        None => {
            // Its own connection, because Codex is asked.
            let store = Store::open(&folders.graph()).map_err(text)?;
            messaging::finished_commands(&store, &homes, bare(session)).map_err(text)
        }
    }
}

pub(crate) fn is_command(folders: &Folders, agents: &Agents, session: &str, message: &str) -> Reply<bool> {
    let Some((name, _)) = messaging::command(message) else { return Ok(false) };
    let live = agents.keeper.live();
    let agent = live.get(session).filter(|live| live.can_send).and_then(|live| Agent::named(&live.agent));
    if agent.is_some_and(messaging::facts::commands_later) {
        return Ok(true);
    }
    // One whose name cannot be shown was never offered.
    let all = listed(folders, agents, session)?.into_iter().filter_map(offered);
    Ok(all.into_iter().any(|command| command.name == name))
}

pub(super) const MAX_ABOUT: usize = 200;

/// A project can hold any text as a command, so a name that cannot be shown as it is, is not offered.
pub(super) fn offered(command: Command) -> Option<Command> {
    let Command { name, about } = command;
    let good =
        !name.is_empty() && name.len() <= 100 && !name.contains(char::is_whitespace) && shown_path(&name) == name;
    let about = about.trim().lines().next().unwrap_or_default();
    good.then(|| Command { about: shown_path(about).chars().take(MAX_ABOUT).collect(), name })
}

/// `with_listed` puts the folder of a skill before its description where another has a like name.
pub(super) fn without_folder(about: &str) -> &str {
    let (folder, rest) = about.split_once(" · ").unwrap_or((about, ""));
    let ours = folder.starts_with(['~', '.']) && folder.ends_with("skills") && !folder.contains(' ');
    if ours { rest } else { about }
}
