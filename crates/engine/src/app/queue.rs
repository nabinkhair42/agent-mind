use super::work::{folder, shown_path};
use super::{App, Choice, Command, Reply, hide, text};
use crate::graph::Agent;
use agentmind::live::Answer;
use agentmind::store::{Store, held};
use agentmind::{attached, pictures, turns};
use agentmind_changes as changes;
use agentmind_messaging as messaging;
use agentmind_sync::{self as sync, Near};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the graph keeps the names of the skills. Another device never gets this row.
const SKILLS: &str = "skills";
const MOST_SKILLS: usize = 5000;

impl App {
    /// Refuses a computer, or the one that has a session, when its AgentMind is too old for pictures and files. One that is
    /// offline may be new when it is back.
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

    /// Copies a file that is no picture, to wait for another computer, and gives the path of the copy.
    pub fn keep_file(&self, path: &Path) -> Reply<String> {
        attached::keep(&self.folders.data, path).map_err(text)
    }

    pub fn keep_picture(&self, from: impl std::io::Read) -> Reply<Option<String>> {
        pictures::keep(&self.folders.data, from).map_err(text)
    }

    /// The copies that a text names. None for one that is gone.
    pub fn copies(&self, text: &str) -> Vec<(String, Option<PathBuf>)> {
        let found = |path: String| (pictures::copy(&self.folders.data, &path), path);
        pictures::taken(text).1.into_iter().map(found).map(|(copy, path)| (path, copy)).collect()
    }

    /// A follow-up for a teammate's session waits here until that computer can be reached, for 7 days at most. It stays in
    /// the queue until that computer says that the agent has it, or why not. Returns its id in the queue.
    /// From this one on the session works with the `choice`, one of `session_models`, or the follow-up fails.
    pub fn send(&self, session: &str, message: &str, choice: &Choice) -> Reply<i64> {
        if let Some((computer, _)) = self.elsewhere(session)? {
            self.can_go(&computer, message)?;
            if let Some(near) = self.team.one(&computer).filter(|near| near.link.apart()) {
                return Err(near.link.problem(&near.peer.name).unwrap_or_default());
            }
            let id =
                messaging::enqueue_to(&self.graph()?.store(), session.trim_start_matches("session:"), message, choice)
                    .map_err(text)?;
            self.team.post();
            return Ok(id);
        }
        let command = self.is_command(session, message)?;
        let id = self.agents.send(&self.graph()?.store(), session, message, command, choice).map_err(text)?;
        self.choices.leaves(session.trim_start_matches("session:"), choice);
        Ok(id)
    }

    pub fn send_again(&self, session: &str, id: i64) -> Reply<()> {
        self.agents.send_again(&self.graph()?.store(), session, id).map_err(text)?;
        self.team.post();
        Ok(())
    }

    /// The same for the last one that failed in one of these sessions.
    pub fn send_last_again(&self, sessions: &[String]) -> Reply<()> {
        for session in sessions {
            let queue = self.agents.queue(&self.graph()?.store(), session).map_err(text)?;
            if let Some(last) = queue.iter().rfind(|one| one.failed.is_some()) {
                return self.send_again(session, last.id);
            }
        }
        Err("Nothing is left to send again.".into())
    }

    /// Gives a waiting follow-up new words. `was` is its text as it was shown.
    pub fn reword(&self, session: &str, id: i64, was: &str, message: &str) -> Reply<()> {
        if let Some((computer, _)) = self.elsewhere(session)? {
            self.can_go(&computer, message)?;
        }
        let command = self.is_command(session, message)?;
        self.agents.reword(&self.graph()?.store(), session, id, was, message, command).map_err(text)
    }

    pub fn remove_followup(&self, session: &str, id: i64) -> Reply<()> {
        self.agents.remove_followup(&self.graph()?.store(), session, id).map_err(text)?;
        self.choices.stays(session.trim_start_matches("session:"));
        Ok(())
    }

    /// Gives a follow-up that waits another place in the queue: before another one, or at the end. It goes on waiting
    /// where it is, here or on a teammate's computer, and only changes places with others that wait there too. Moved
    /// before one that an agent is taking, it comes right after that one.
    pub fn move_followup(&self, session: &str, id: i64, before: Option<i64>) -> Reply<()> {
        let bare = session.trim_start_matches("session:");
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

    /// Sends one waiting follow-up into the running turn: the agent reads it after its present step, and nothing is cut
    /// off. When the turn has ended meanwhile it goes as a normal one. Either way it goes once.
    pub fn send_now(&self, session: &str, id: i64) -> Reply<()> {
        if self.elsewhere(session)?.is_some() {
            return Err("Only the person at that computer can send it now.".into());
        }
        self.agents.send_now(&self.graph()?.store(), session, id).map_err(text)
    }

    /// Holds a waiting follow-up and those behind it while somebody edits it. It ends by itself 30 seconds after the last
    /// call, so the window has to repeat it.
    /// It fails when the follow-up has left already.
    pub fn hold_followup(&self, session: &str, id: i64, held: bool) -> Reply<()> {
        self.agents.hold_followup(&self.graph()?.store(), session, id, held).map_err(text)
    }

    /// Lets the queue of a session go on that is `paused`. The first one goes when the session can take it. Two agents take
    /// nothing after a stop, so it fails for their open sessions, and so it does for a teammate's.
    pub fn go_on(&self, session: &str) -> Reply<()> {
        if self.elsewhere(session)?.is_some() {
            return Err("Only the person at that computer can continue these follow-ups.".into());
        }
        let (live, store) = (self.agents.keeper.live(), self.graph()?.store());
        let paused = self.agents.paused(&store, &live).map_err(text)?;
        // Some take nothing in an open session before the person writes there, see `Session::waits_there`.
        let waits = live.get(session).zip(paused.get(session)).is_some_and(|(open, pause)| {
            pause.why == turns::Why::Stopped
                && Agent::named(&open.agent).is_some_and(|agent| {
                    messaging::facts::waits_there(agent, &open.session, open.started_at, pause.since)
                })
        });
        if waits {
            return Err(
                "You stopped this session, so its agent takes nothing until you write in the session itself.".into()
            );
        }
        self.agents.go_on(&store, session).map_err(text)
    }

    /// The commands that a follow-up in this session can begin with. Empty when its agent reads them as plain text, when
    /// the session takes nothing, and for a teammate's session: there every follow-up begins with who sent it, and nobody
    /// may run commands on somebody else's computer. Can take ten seconds.
    pub fn commands(&self, session: &str) -> Reply<Vec<Command>> {
        let live = self.agents.keeper.live();
        let homes = self.folders.homes();
        let all = match live.get(session) {
            Some(open) => match Agent::named(&open.agent).filter(|_| open.can_send) {
                Some(agent) => messaging::commands(&homes, agent, &open.session),
                None => Vec::new(),
            },
            None => {
                // Its own connection, because Codex is asked.
                let store = Store::open(&self.folders.graph()).map_err(text)?;
                messaging::finished_commands(&store, &homes, session.trim_start_matches("session:")).map_err(text)?
            }
        };
        Ok(self.know(all))
    }

    /// The commands and skills that a new task in a folder of this computer can name. Can take ten seconds.
    pub fn task_commands(&self, agent: Agent, folder: &str) -> Reply<Vec<Command>> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let all = messaging::task_commands(&store, &self.folders.homes(), agent, None, Path::new(folder));
        Ok(self.know(all.map_err(text)?))
    }

    pub(super) fn know(&self, listed: Vec<Command>) -> Vec<Command> {
        let listed: Vec<_> = listed.into_iter().filter_map(offered).collect();
        if let Ok(graph) = self.graph() {
            self.load_skills(&graph.store()); // An agent can answer before the first overview.
        }
        let known = self.skills();
        if listed.iter().any(|command| !known.contains(&command.name)) && known.len() < MOST_SKILLS {
            let all: HashSet<_> = known.iter().cloned().chain(listed.iter().map(|one| one.name.clone())).collect();
            let kept = serde_json::to_string(&all).unwrap_or_default();
            if let Err(e) = self.graph().and_then(|graph| graph.store().set_meta(SKILLS, &kept).map_err(text)) {
                eprintln!("agentmind: the names of the skills were not kept: {e}");
            }
            *held(&self.skills) = Arc::new(all);
        }
        listed
    }

    /// The names that stand out in a text. Only from memory, so the window's thread can ask.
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

    /// The text that stands for a session a person tagged with `@`: a quote with what is known about it now, and how
    /// the agent asks the session. For sessions here and of teammates. `here` says that the agent
    /// which reads it is on this computer: a path of this one means nothing on another.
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

    /// The text with which another agent goes on with the work of a session. Asks git for the branch. The folder and the
    /// branch are only known for a session of this computer.
    /// `beside` is how many bytes the task has without it, so that the two fit into one.
    pub fn hand_over(&self, session: &str, beside: usize) -> Reply<String> {
        let place = folder(&self.graph()?.main, session)
            .map(|folder| folder.to_string_lossy().into_owned())
            .unwrap_or_default();
        let branch = self.branches(session).ok().flatten().map(|(branch, _)| branch).unwrap_or_default();
        let text = self
            .graph()?
            .store()
            .hand_over(session, &place, &branch, beside)
            .map_err(text)?
            .ok_or("AgentMind does not know this session.")?;
        Ok(hide(&text).lines().map(changes::visible).collect::<Vec<_>>().join("\n"))
    }

    /// Whether a text goes as a command. OpenCode and VS Code can take ten seconds to list theirs, so for them a text that
    /// begins like one is queued at once, and `messaging::deliver` asks before it goes.
    fn is_command(&self, session: &str, message: &str) -> Reply<bool> {
        let Some((name, _)) = messaging::command(message) else { return Ok(false) };
        let live = self.agents.keeper.live();
        let agent = live.get(session).filter(|live| live.can_send).and_then(|live| Agent::named(&live.agent));
        if agent.is_some_and(messaging::facts::commands_later) {
            return Ok(true);
        }
        Ok(self.commands(session)?.iter().any(|command| command.name == name))
    }

    /// Ends the turn that a picture of the session named, see `Live::turn`, and never the one after it. A teammate's computer
    /// has to be there now: nothing waits for it. Can take ten seconds.
    pub fn stop_turn(&self, session: &str, turn: &str) -> Reply<()> {
        let elsewhere = self.elsewhere(session)?;
        self.agents.keeper.stop(session, || match &elsewhere {
            Some((computer, there)) => self.team.ask(computer, async |team| team.stop(computer, there, turn).await),
            None => crate::team::stop(&self.folders, session.trim_start_matches("session:"), turn),
        })?;
        self.agents.wake();
        Ok(())
    }

    /// Answers what a picture of the session said that its agent asks, see `Live::permission`. On another computer
    /// only when that is the person's own. Can take three seconds.
    pub fn permit(&self, session: &str, id: &str, answer: &Answer) -> Reply<()> {
        let elsewhere = self.elsewhere(session)?;
        self.agents.keeper.answer(session, id, || match &elsewhere {
            Some((computer, there)) => {
                self.team.ask(computer, async |team| team.permit(computer, there, id, answer).await)
            }
            None => crate::team::permit(&self.folders, session.trim_start_matches("session:"), id, answer),
        })?;
        self.agents.wake();
        Ok(())
    }
}

pub(super) const MAX_ABOUT: usize = 200;

/// A project can hold any text as a command, so its description is only shown, in one line. A name that cannot be shown
/// as it is, is not offered.
pub(super) fn offered(command: Command) -> Option<Command> {
    let Command { name, about } = command;
    let good =
        !name.is_empty() && name.len() <= 100 && !name.contains(char::is_whitespace) && shown_path(&name) == name;
    let about = about.trim().lines().next().unwrap_or_default();
    good.then(|| Command { about: shown_path(about).chars().take(MAX_ABOUT).collect(), name })
}
