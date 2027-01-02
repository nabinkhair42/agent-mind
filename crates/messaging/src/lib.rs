//! Finds running agent sessions, delivers queued follow-ups to them and starts new ones.

pub mod accounts;
mod acp;
mod agents;
mod approval;
mod ask;
mod begin;
mod behind;
mod blocked;
mod claude;
mod cline;
mod codex;
mod cut;
mod cut_off;
mod delivery;
mod error;
mod exchange;
pub mod facts;
mod free;
pub mod github;
mod here;
mod lead;
mod line;
mod link;
mod local;
mod log;
mod modes;
mod opencode;
mod outgoing;
mod pipe;
mod provider;
mod queue;
mod ready;
mod resets;
mod runs;
mod silent;
mod sizes;
pub mod skills;
mod started;
mod suggestions;
mod tell;
mod update;
mod vscode;

pub use accounts::Account;
pub use agentmind::suggested::Plan;
#[cfg(unix)]
pub use agents::shell_path;
pub use agents::{
    CLAUDE_NEEDED, Program, Programs, RUNNING, add_mod, add_mod_to_new, agent_with_accounts as agent, known_version,
    loads_alone, models, move_mod, programs, remove_mod, without_agents,
};
pub use approval::{Approval, What as Wants, answer_approval, approvals, plan_approval};
pub use ask::{
    ANSWER_TIME, ANSWERS, Asked, COPY, answer, answer_aside, answer_there, answered, can_answer, questions, told,
};
use begin::known_project;
pub use begin::{
    Again, REFUSED, again, can_start, copies, fork, go_on_as, has_transcript, start, start_from, start_in, start_modes,
    start_typed, stuck, task_commands, task_models, task_modes,
};
pub use behind::{behind, end_behind};
pub use blocked::{ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, Blocked, CLAUDE_SILENT, OLD_CODEX};
#[doc(hidden)]
pub use claude::account::{any as any_claude_account, set_any as set_any_claude_account};
pub use claude::{attach, end_task, follow as claude_follow, in_shell, job_turn as claude_turn, wait_for_answer};
pub use claude::{note_made, trust};
pub use codex::share_locks as share_codex_locks;
pub use cut::{edit, fork_at};
pub use delivery::{CLAUDE_KEEPS, claude_done, claude_next, deliver, last_used, link, renew_mods, signs, tasks_ended};
use delivery::{
    Sent, Words, caught_up, change, claim, mod_is_new, mod_says, next_mode, plugin_alive, set_status, signal, source,
};
pub use error::{Error, Res};
pub use exchange::{COMMAND, Patience, TOOL, ask_session, reply, reply_with};
pub use here::{coming, continue_here, let_go, open_in_app, stay};
pub use lead::{NO_ROLE, NOT_FREED, archive, direct, mode_id, note_mode, note_stop};
pub use line::{SILENCE, end_all as end_ours};
pub use log::{Event, What, events, note, note_answers, note_of, report, speaker};
pub use modes::session_modes;
pub use outgoing::{
    FromTeammates, Standing, awaited, ended, enqueue_to, fail_old, from_teammates, joined, move_there, next_for,
    now_there, said_now, standing, status_for, tried, unanswered, unsaid_now,
};
pub use provider::{Change, Set, agent_of, line as provider_line, only_here, set as set_at_provider};
pub use queue::{
    Standstill, all_queued, claude_ended, claude_window, command, commands, enqueue, enqueue_command, enqueue_from,
    enqueue_keyed, enqueue_with, finished_commands, forget, go_on, having, hold, move_from, move_to, queued,
    ran_wishes, remove, reword, run_wish, send_again, send_now, send_now_from, send_there, standstill, tend,
};
use queue::{check, check_session, offered, signed};
pub use ready::ready;
pub use resets::go_on_after_reset;
pub use runs::{Caller, RUN, allow, fresh, tidy};
pub use silent::{CONTINUE, Does, tell_silent};
pub use sizes::note_sizes;
pub use started::{
    AT_ONCE, BEGUN, Wanted, always, began, begins, begun_here, room, set_always, start_at_once, start_session,
    starters, tell_begun,
};
pub use suggestions::{approval_id, click, click_began, click_failed, put_away, starts_cut_off, suggestions};
pub use tell::{tell, tell_with};
pub use update::{
    Failed as UpdateFailed, How as HowToUpdate, Ran as UpdateRan, Step as UpdateStep, behind as behind_newest,
    how as how_to_update, newest, update as update_agent,
};
pub use vscode::OFF as VSCODE_OFF;

use agentmind::live::{Answer, Did};
use agentmind::models::{Choice, Model};
use agentmind::store::Store;
use agentmind::team::sent_by;
use agentmind::turns::{self, Why};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use agentmind::ingest::Agent;

#[derive(Clone, PartialEq, Debug)]
pub struct Command {
    pub name: String,
    /// In one line. Empty when nobody wrote it down.
    pub about: String,
}

#[derive(Debug, Clone, Default)]
pub struct Homes {
    pub data: PathBuf,
    pub codex: PathBuf,
    /// OpenCode writes the address of its background server there.
    pub opencode: PathBuf,
    /// VS Code's user data folder, where it publishes how to reach its Copilot sessions.
    pub vscode: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveSession {
    pub agent: Agent,
    /// The graph's node id without its `session:` prefix.
    pub session: String,
    pub cwd: String,
    /// None when the agent does not say.
    pub busy: Option<bool>,
    /// When this run of the session began, in seconds since 1970, when the agent says. Closing and opening it again
    /// begins a new one.
    pub started_at: Option<i64>,
    /// What the session waits for the user to do.
    pub needs_you: Option<String>,
    pub can_send: bool,
    /// `to_string()` gives a sentence for the user.
    pub blocked: Option<Blocked>,
    /// Into the turn that runs.
    pub joins: bool,
}

impl LiveSession {
    /// Free, and it takes follow-ups.
    fn free(agent: Agent, session: impl Into<String>, cwd: impl Into<String>) -> Self {
        Self {
            agent,
            session: session.into(),
            cwd: cwd.into(),
            busy: Some(false),
            started_at: None,
            needs_you: None,
            can_send: true,
            blocked: None,
            joins: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgentState {
    NotFound,
    /// Its command is there but gave no usable answer. A sentence for the user.
    Failed(String),
    /// `version` is only the number, and empty when the agent does not say it.
    Found {
        version: String,
        follow_ups: FollowUps,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FollowUps {
    Ready,
    /// The mod is on, but a session was open before and has not loaded it: `/reload-plugins`, or a restart.
    RestartNeeded,
    ModOff,
    ModMissing,
    UpdateNeeded,
}

#[derive(Debug, Clone)]
pub struct Queued {
    pub id: i64,
    pub session: String,
    /// Empty once it was sent.
    pub text: String,
    /// "waiting", "sent" or "failed: <why>". "sent" means that the agent started on it: its own transcript shows the
    /// words, or it said so. Of a command only that it was accepted is known, because no transcript has to show it.
    pub status: String,
    /// It still counts as waiting, but an agent is taking it or has it, so it can no longer be changed or removed.
    pub sending: bool,
    /// Nothing shows yet that the agent started on it. `sending` is true as well.
    pub given: Option<Given>,
    pub theirs: bool,
    /// The teammate's, by its id. None for a session here.
    pub computer: Option<String>,
    /// That computer has it, and it waits there. It also counts as waiting.
    pub there: bool,
    /// When it was written, in seconds since 1970. None when it is from before this was kept.
    pub at: Option<i64>,
    /// While it waits here: the local time at which `fail_old` gives it up, as `2026-01-31 14:05`.
    pub until: Option<String>,
    /// The failed one that was sent again with it.
    pub again: Option<i64>,
    /// What was chosen for it.
    pub choice: Choice,
    /// The one that the window gave it at Enter, or that it got when it was first sent.
    pub key: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Given {
    NotStarted,
    /// It was sent into the running turn.
    Now,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub id: i64,
    /// As that computer knows the session.
    pub session: String,
    pub text: String,
    /// The same for every try, so that the other computer takes it once.
    pub request: String,
    pub again: bool,
    pub choice: Choice,
}

/// What became of one try to hand a follow-up to another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    There,
    /// Nothing was tried.
    NotSent,
    /// It may have arrived. It goes again with the same request.
    Unsure,
    Failed(String),
}

impl Queued {
    /// The teammate or the agent session that sent it, and what they wrote. None for a follow-up of this computer's user.
    pub fn from(&self) -> Option<(&str, &str)> {
        sent_by("Follow-up", &self.text).filter(|_| self.theirs)
    }
}

pub fn unsure(why: &str) -> bool {
    ["may have arrived", "can still arrive", "may not have finished"].iter().any(|words| why.contains(words))
}

pub fn no_answer(why: &str) -> bool {
    why.ends_with(log::NO_ANSWER)
}

/// Longest message in bytes.
pub const MAX_BYTES: usize = agentmind::store::LONGEST_TASK;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS follow_up(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session TEXT NOT NULL,
  text TEXT NOT NULL,
  sender TEXT, -- id of the computer it came from, NULL when this computer's user typed it here
  status TEXT NOT NULL DEFAULT 'waiting',
  claimed_at INTEGER,
  key TEXT, -- random, set when it is first sent, and the same when it is sent again
  computer TEXT, -- id of the computer that has the session, NULL when it is here
  request TEXT, -- by which that computer knows it when it comes again
  at INTEGER,
  place INTEGER, -- where it stands in the queue once somebody moved it, NULL means at its id
  arrived TEXT, -- the time of the row in which the agent wrote it down
  held INTEGER, -- until when it stays, with those behind it, because somebody edits it
  now INTEGER, -- set when it goes into the running turn, here or on the other computer. 2 while that computer has it and has to hear of that
  again INTEGER, -- id of the failed one that was sent again with it
  choice TEXT, -- the model, the effort and the mode chosen for it, one in each line, NULL leaves the session as it is
  told TEXT, -- id of the agent session that wrote it as the graph here knows it, empty when that is not known, NULL when a person did; tell:<number> says what came of that work
  ended TEXT, -- how the work that an agent session here gave ended, when and why, see `Store::note_ends`
  noted TEXT, -- what the log has of it last, see `log::follow`
  back INTEGER, -- 1 while the session in `told` hears by itself what comes of it, see `Store::reports`, and 0 when it wants to hear nothing. Of a question: until when a command waits for the answer
  thread TEXT, -- the exchange of two agent sessions, `ask:<id>` or `tell:<id>` with the id of the row that began it, and `@<computer>` when that is on another one
  mark TEXT, -- what it is in there, see `team::Mark`. It ends with `continues` when AgentMind goes on by itself with a turn that somebody else began, see `cut_off::continues`
  began INTEGER, -- 1 when `session` began with it
  led INTEGER, -- 1 when the control room of the session wrote it and showed who it is, see `runs`
  wish INTEGER, -- 1 when it came from the wish list by itself, so it ends no pause as other words of the person do
  login INTEGER, -- 1 when the person chose the account of the session with it, so it runs under no other one
  stopped INTEGER, -- 1 while those behind it stand still because this one failed, at most one in a session, see `set_status`
  node INTEGER); -- rowid of the message of the record that it became, see `delivery::link`
CREATE INDEX IF NOT EXISTS follow_up_session ON follow_up(session, id);
-- A transcript that is read anew writes its messages again, and SQLite can give a freed rowid to another one. A message
-- can also keep its id with other words, as ids of rows that have none count from where they stand in the file. A row
-- on its way is then found again, and one that was sent has no words left for that and needs no link. The index `follow_up_node` keeps it quick, see `upgrade_follow_ups`.
CREATE TRIGGER IF NOT EXISTS follow_up_node_gone AFTER DELETE ON node BEGIN
  UPDATE follow_up SET node = NULL WHERE node = old.rowid;
END;
CREATE TRIGGER IF NOT EXISTS follow_up_node_changed AFTER UPDATE OF body ON node WHEN old.body <> new.body BEGIN
  UPDATE follow_up SET node = NULL WHERE node = old.rowid;
END;
CREATE INDEX IF NOT EXISTS follow_up_status ON follow_up(status);
CREATE TRIGGER IF NOT EXISTS follow_up_sender_removed AFTER UPDATE OF removed ON computer WHEN new.removed BEGIN
  UPDATE follow_up SET status = 'failed: The computer that sent this was removed from the team.'
  WHERE sender = new.id AND status = 'waiting';
END;
CREATE TRIGGER IF NOT EXISTS follow_up_target_removed AFTER UPDATE OF removed ON computer WHEN new.removed BEGIN
  UPDATE follow_up SET status = iif(status = 'waiting', 'failed: That computer was removed from the team, so this was not sent.',
    'failed: That computer was removed from the team while this was being sent. It may have arrived.')
  WHERE computer = new.id AND status IN ('waiting', 'sending', 'there');
END;
-- Once it was delivered and found in the record, nobody needs its words any more, nor those of the tries before it, and
-- they can hold a secret. `delivery::link` needs them until then, and lets go of them after a while.
DROP TRIGGER IF EXISTS follow_up_sent;
CREATE TRIGGER IF NOT EXISTS follow_up_done AFTER UPDATE OF status, node ON follow_up
WHEN new.status = 'sent' AND (new.node IS NOT NULL OR new.computer IS NOT NULL OR ltrim(new.text) LIKE '/%') BEGIN
  UPDATE follow_up SET text = '' WHERE id IN (
    WITH RECURSIVE tries(id) AS (SELECT new.id UNION SELECT f.again FROM follow_up f JOIN tries USING (id) WHERE f.again IS NOT NULL)
    SELECT id FROM tries);
END;
-- The activity log, see `log.rs`.
CREATE TABLE IF NOT EXISTS event(
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL, -- in seconds since 1970
  session TEXT NOT NULL,
  agent TEXT, -- NULL when nobody knows it
  way TEXT NOT NULL, -- how AgentMind reaches the session
  what TEXT NOT NULL,
  why TEXT NOT NULL, -- of an error, without secrets, names and paths
  follow_up INTEGER);
CREATE INDEX IF NOT EXISTS event_session ON event(session, id);
";

/// Follows what a session, or a sub-agent with a session of its own, does at this moment, where its agent has a stream for
/// that. It begins with [`Did::Rested`] and all that runs already, so it can simply be called again after it failed. `tell`
/// gets each thing with its time in seconds since 1970, and None about once a second in between. It goes on until `tell`
/// gives false, and then this is Ok(true). Ok(false) means that there is no stream, and an error that the stream ended.
pub fn listen(homes: &Homes, agent: Agent, session: &str, tell: &mut Tell) -> Res<bool> {
    match agent {
        _ if line::has(session) => line::listen(session, tell),
        Agent::Claude => claude::listen(&homes.data, session, tell),
        Agent::Copilot => vscode::listen(&homes.vscode, session, tell),
        Agent::Codex => codex::listen(&codex::home_of(homes, session), session, tell),
        Agent::OpenCode => opencode::listen(&homes.opencode, session, tell),
        _ => Ok(false),
    }
}

/// What a stop did to the turn that it named. An error says that nothing was cut off and why.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stopped {
    /// It cut the turn off, and [`turns::stops`] says so: the follow-ups of the session wait from now on.
    Cut,
    /// The turn was over before the stop reached it, so nothing was cut off.
    Over,
    /// Its agent took the stop and alone says how the turn ended, so only the record tells it, a moment later.
    Unsure,
}

/// Ends the turn that [`Did::Turn`] named, and nothing else: one that ended by itself meanwhile is no error, and the
/// turn after it runs on. The follow-ups of the session then wait for the person. That the agent took it does not say
/// that the turn ended, so it is looked at for five seconds. Can take fifteen seconds.
pub fn stop(store: &Store, homes: &Homes, session: &str, turn: &str) -> Res<Stopped> {
    check_session(session)?;
    if !agentmind::models::is_id(turn) {
        return Err("That turn does not exist.".into());
    }
    note(&store.conn, session, What::StopAsked, "");
    let ours = line::has(session);
    let done = stop_there(store, homes, session, turn);
    let said = match &done {
        Ok(true) => {
            store.conn.execute_batch(SCHEMA)?;
            change(store, session, |db| turns::stops(db, session, Why::Stopped))?;
            note(&store.conn, session, What::Stopped, "");
            Stopped::Cut
        }
        // The add-on takes the stop, and says itself how the turn ended.
        Ok(false)
            if !ours && source(store, session)?.is_some_and(|(path, _)| Agent::of_source(&path) == Agent::Claude) =>
        {
            note(&store.conn, session, What::StopTaken, "");
            Stopped::Unsure
        }
        Ok(false) => {
            note(&store.conn, session, What::StopLate, "");
            Stopped::Over
        }
        Err(why) => {
            note(&store.conn, session, What::NotStopped, &why.to_string());
            Stopped::Over
        }
    };
    done.map(|_| said)
}

/// False when the turn was over before.
fn stop_there(store: &Store, homes: &Homes, session: &str, turn: &str) -> Res<bool> {
    // These can be too new for the graph.
    if let Some(line) = line::ours(session) {
        return line.stop(turn);
    }
    let path = source(store, session)?.ok_or("That session is not on this computer.")?.0;
    Ok(match Agent::of_source(&path) {
        // Its mod says how a turn ended that it stopped, see `claude_ended`.
        Agent::Claude => {
            let place = claude::place(&homes.data, Path::new(&path), session)?;
            claude::stop(&homes.data, place.as_deref(), session, turn)?
        }
        Agent::Codex => {
            let home = homes.codex_of(&path)?.home;
            codex::stop(&home, session, turn)? && ends(store, session, || codex::runs(&home, session, turn))?
        }
        Agent::OpenCode => {
            opencode::stop(&homes.opencode, session, turn)?
                && ends(store, session, || opencode::runs(&homes.opencode, session, turn))?
        }
        Agent::Copilot => {
            vscode::stop(&homes.vscode, session, turn)?
                && ends(store, session, || vscode::runs_turn(&homes.vscode, session, turn))?
        }
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => {
            return Err("AgentMind does not run this session, so it cannot stop it.".into());
        }
    })
}

const ENDS: Duration = Duration::from_secs(5);

fn ends(store: &Store, session: &str, runs: impl Fn() -> Res<bool>) -> Res<bool> {
    note(&store.conn, session, What::StopTaken, "");
    let began = Instant::now();
    loop {
        let runs = runs();
        if matches!(runs, Ok(false)) {
            return Ok(true);
        }
        if began.elapsed() > ENDS {
            return Err(match runs {
                Ok(_) => "It is still working. Stop it there.".into(),
                Err(_) => "Nobody says whether it stopped. Look at the session there.".into(),
            });
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Gives a session of this computer another mode while it works. False when the next message has to bring it: that is not
/// possible, or another session's words began the turn, which has it only for itself. `clicked` is when the person of this
/// computer chose it, and None for a control room, which changes no such turn. Can take half a minute.
pub fn turn_to(session: &str, mode: &str, clicked: Option<Instant>) -> Res<bool> {
    check_session(session)?;
    Ok(claude::turn_to(session, mode, clicked)? || acp::turn_to(session, mode)?)
}

/// The same for the model and the effort, from the next step of the turn that runs. Can take half a minute.
pub fn turn_model(store: &Store, homes: &Homes, session: &str, choice: &Choice) -> Res<bool> {
    check_session(session)?;
    choice.check()?;
    let turned = match source(store, session)?.map(|(path, _)| Agent::of_source(&path)) {
        Some(Agent::OpenCode) => opencode::turn_model(&homes.opencode, session, choice)?,
        // One that is new has no transcript yet.
        Some(Agent::Claude) | None => claude::turn_model(session, choice)?,
        _ => false,
    };
    if turned {
        store.chose_model(session)?;
    }
    Ok(turned)
}

/// Only for the person of this computer. Can take three seconds.
pub fn permit(store: &Store, homes: &Homes, session: &str, id: &str, answer: &Answer) -> Res<()> {
    check_session(session)?;
    if !agentmind::models::is_id(id) {
        return Err("AgentMind cannot answer that.".into());
    }
    if let Answer::Says(all) = answer {
        // The same as for a follow-up, because the agent reads them as the person's words too.
        all.iter().filter(|said| !said.words.trim().is_empty()).try_for_each(|said| queue::check(&said.words))?;
    }
    let done = permit_there(store, homes, session, id, answer);
    let (what, why) = match (&done, answer) {
        (Err(why), _) => (What::NotReplied, why.to_string()),
        (Ok(()), Answer::Deny) => (What::Refused, String::new()),
        (Ok(()), _) => (What::Replied, String::new()),
    };
    note(&store.conn, session, what, &why);
    done
}

fn permit_there(store: &Store, homes: &Homes, session: &str, id: &str, answer: &Answer) -> Res<()> {
    if let Some(line) = line::ours(session) {
        return line.permit(id, answer);
    }
    let (path, _) = source(store, session)?.ok_or("That session is not on this computer.")?;
    match Agent::of_source(&path) {
        Agent::Claude => claude::permit(store, &homes.data, session, id, answer),
        Agent::Codex => codex::permit(&homes.codex_of(&path)?.home, session, id, answer),
        Agent::OpenCode => opencode::permit(&homes.opencode, session, id, answer),
        Agent::Copilot => vscode::permit(&homes.vscode, session, id, answer),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => {
            Err("AgentMind cannot answer that.".into())
        }
    }
}

const ANSWERED: &str = "It does not wait for this answer any more.";
const ONLY_ONCE: &str = "This can only be allowed once here.";

pub type Tell<'a> = dyn FnMut(Option<(Did, i64)>) -> bool + 'a;

/// Can take ten seconds, and is kept for half a minute or longer. Of Copilot, it is about the sessions of the terminal.
pub fn goes_on(agent: Agent) -> Result<bool, Blocked> {
    match agent {
        Agent::Codex => codex::goes_on(),
        Agent::Claude => claude::goes_on(),
        Agent::OpenCode | Agent::Cline => Ok(false),
        Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => Ok(agents::is_here(agent)),
    }
}

/// Ask each one in a thread of its own, so that one that is slow or silent holds up no other.
pub const ASKED: [Agent; 9] = Agent::ALL;

/// The open sessions of one agent, and none when it is not installed or does not run. An error says that it did not
/// answer, so nobody knows what its sessions do. Takes about a quarter of a second, and at most ten, or thirty for Claude
/// Code, which can be asked three things.
pub fn live_sessions(store: &Store, homes: &Homes, agent: Agent) -> Res<Vec<LiveSession>> {
    match agent {
        Agent::Claude => claude::sessions(store, &homes.data),
        Agent::Codex => codex::sessions(store, homes),
        Agent::OpenCode => opencode::sessions(&homes.opencode, &[]),
        Agent::Copilot => Ok([vscode::sessions(&homes.vscode, &[])?, line::sessions(store, agent)?].concat()),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => line::sessions(store, agent),
        Agent::Cline => cline::sessions(store),
    }
}

/// For the agents other than Claude Code and Codex. Antigravity, Kiro and Cursor have sessions that only they can go on
/// with.
pub fn starts_again(store: &Store, session: &str) -> Res<bool> {
    Ok(source(store, session)?.is_some_and(|(path, _)| match Agent::of_source(&path) {
        Agent::OpenCode => true,
        Agent::Copilot if vscode::wrote(Path::new(&path)) => true,
        _ => acp::takes(&path),
    }))
}

/// Then no other app has to be open.
pub fn runs_itself(store: &Store, session: &str) -> Res<bool> {
    Ok(source(store, session)?.is_some_and(|(path, _)| acp::takes(&path)))
}

/// Whether the commands of its agent say which session they come from. Without that it can have no role.
pub fn says_who(store: &Store, session: &str) -> Res<bool> {
    Ok(source(store, session)?.is_some_and(|(path, _)| match Agent::of_source(&path) {
        Agent::Cline => false,
        Agent::Copilot => acp::takes(&path), // VS Code tells it to nobody.
        _ => true,
    }))
}

pub fn program(agent: Agent) -> &'static str {
    acp::program(agent).unwrap_or(agent.name())
}

/// Also removes the transcript that AgentMind wrote itself. Every other one belongs to its agent and stays. Can take
/// four seconds.
pub fn delete_ours(data: &Path, session: &str) {
    acp::delete(data, session);
    line::end(session);
    ASKED.iter().for_each(|agent| cut_off::over(data, *agent, session));
}

/// Without it a finished session of Copilot cannot go on. Can take ten seconds.
pub fn vscode_runs(homes: &Homes) -> bool {
    vscode::runs(&homes.vscode)
}

/// Such an id can be part of a file name, a web address and a command. It is never read as an option.
fn is_id(session: &str) -> bool {
    session.starts_with(|c: char| c.is_ascii_alphanumeric())
        && session.len() <= 64
        && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn data_folder(store: &Store) -> Option<&Path> {
    data_folder_of(&store.conn)
}

fn data_folder_of(db: &Connection) -> Option<&Path> {
    db.path().and_then(|p| Path::new(p).parent()).filter(|p| !p.as_os_str().is_empty())
}

/// The models that a follow-up can choose from for one session of this computer, or a sentence that says why it can choose
/// none. Can take ten seconds. Whether it still can is looked at again when the follow-up goes.
pub fn session_models(store: &Store, homes: &Homes, session: &str) -> Res<Vec<Model>> {
    let Some((path, _)) = source(store, session)? else { return Err("That session is not on this computer.".into()) };
    let own = accounts::own(&homes.data, Path::new(&path))?;
    match Agent::of_source(&path) {
        // The other program lets go of it before the next message goes.
        agent @ (Agent::Claude | Agent::Codex) if here::is_waiting(store, session)? => {
            models(homes, agent, own.as_deref())
        }
        Agent::Claude => claude::can_choose(&homes.data, session, Path::new(&path))
            .and_then(|()| models(homes, Agent::Claude, own.as_deref())),
        Agent::Codex => codex::can_choose(&homes.codex_of(&path)?, session)
            .and_then(|()| models(homes, Agent::Codex, own.as_deref())),
        Agent::OpenCode => opencode::models(&homes.opencode, session),
        Agent::Copilot if vscode::wrote(Path::new(&path)) => vscode::models(&homes.vscode, session),
        agent if acp::takes(&path) => acp::session_models(&homes.data, agent, own.as_deref(), session),
        _ => Err("The model of this session can only be changed where it runs.".into()),
    }
}

#[cfg(test)]
pub(crate) mod tests;
