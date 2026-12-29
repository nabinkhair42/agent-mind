//! Several accounts of one agent on this computer (ADR 0029). Nothing about them ever goes to another computer, also not to
//! the person's own ones.

use super::subscriptions::GOOD;
use super::{App, Choice, HERE, Reply, hide, text};
use crate::graph::Agent;
use agentmind::store::{Store, held};
use agentmind::usage;
use agentmind_messaging as messaging;
use agentmind_messaging::accounts;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

pub use agentmind::accounts::{Accounts, Login, Who};

/// By the id of the account or the name of its agent.
static SIGNED_IN: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

impl App {
    /// The usual one first. With only that one there is nothing to choose. Only looks at what is in memory, so the
    /// window's thread can call it.
    pub fn accounts(&self, agent: Agent) -> Vec<Login> {
        held(&self.accounts).logins(agent)
    }

    fn changed_accounts(&self) {
        // Held while the list is read, or of two changes at once an older list could come last.
        let mut asked = held(&super::subscriptions::ASKED);
        *held(&self.accounts) = Accounts::read(&self.folders.data);
        asked.clear(); // Perhaps somebody signed in.
        self.agents.wake();
    }

    pub fn takes_accounts(agent: Agent) -> bool {
        accounts::variable(agent).is_some()
    }

    /// The new account has no name until somebody signs in to it. `place` is as in `messaging::add_mod`: one of Claude
    /// Code gets the add-on when the usual one has it. That can take a minute, and when it fails the account is there.
    pub fn add_account(&self, agent: Agent, place: Option<(&Path, &Path)>) -> Reply<String> {
        // One in which nobody signed in is still free.
        if let Some(id) = self.accounts(agent).into_iter().find(|login| login.empty).and_then(|login| login.id) {
            return Ok(id);
        }
        let account = accounts::add(&self.folders.data, agent, "").map_err(text)?;
        self.changed_accounts();
        if agent == Agent::Claude
            && let Err(e) = messaging::add_mod_to_new(&account.folder, place)
        {
            eprintln!("agentmind: a new account did not get the add-on: {}", hide(&text(e)));
        }
        // Tried again with its first task.
        if agent == Agent::Codex
            && let Err(e) = messaging::share_codex_locks(&self.folders.homes(), &account.folder)
        {
            eprintln!("agentmind: a new account does not share its locks: {}", hide(&text(e)));
        }
        Ok(account.id)
    }

    /// An empty name leaves it to the login. None is the usual account.
    pub fn rename_account(&self, agent: Agent, id: Option<&str>, name: &str) -> Reply<()> {
        accounts::rename(&self.folders.data, agent, id, name).map_err(text)?;
        self.changed_accounts();
        Ok(())
    }

    /// Its folder stays, with its login and its sessions.
    pub fn remove_account(&self, id: &str) -> Reply<()> {
        accounts::remove(&self.folders.data, id).map_err(text)?;
        self.changed_accounts();
        usage::forget_limits(&self.graph()?.adder().conn, id).map_err(text)?;
        Ok(())
    }

    pub fn account_folder(&self, agent: Agent, id: &str) -> Reply<PathBuf> {
        Ok(self.account(agent, Some(id))?.ok_or("There is no such account.")?.folder)
    }

    pub(crate) fn account(&self, agent: Agent, id: Option<&str>) -> Reply<Option<accounts::Account>> {
        accounts::chosen(&self.folders.data, agent, id).map_err(text)
    }

    /// Keeps whose login it is. Can take ten seconds. Only when the person looks, because asking often can end a login:
    /// a yes is good for some minutes, unless `again`.
    pub fn signed_in(&self, agent: Agent, id: Option<&str>, again: bool) -> Reply<bool> {
        let key = id.unwrap_or(agent.name());
        if !again && held(&SIGNED_IN).get(key).is_some_and(|at| at.elapsed() < GOOD) {
            return Ok(true);
        }
        let account = self.account(agent, id)?;
        let own = account.as_ref().map(|account| &*account.folder);
        let who = accounts::who(&self.folders.homes(), agent, own).map_err(|e| hide(&text(e)))?;
        let signed_in = who.is_some();
        if signed_in {
            held(&SIGNED_IN).insert(key.into(), Instant::now());
        } else {
            held(&SIGNED_IN).remove(key);
        }
        // Where there is only one account, nobody needs to know whose it was.
        if let Some(who) = who.or_else(|| (!Self::takes_accounts(agent)).then(Who::default))
            && accounts::note_who(&self.folders.data, agent, id, &who).map_err(text)?
        {
            self.changed_accounts();
            // What is known of its limits can be of the login from before.
            usage::forget_limits(&self.graph()?.adder().conn, key).map_err(text)?;
            if accounts::says_usage(agent)
                && self.accounts(agent).len() > 1
                && let Err(e) = self.ask_limit(agent, id)
            {
                eprintln!("agentmind: {} did not say what is left: {}", agent.name(), hide(&e));
            }
        }
        Ok(signed_in)
    }

    /// Empty for the usual account.
    pub fn terminal_of(&self, session: &str) -> Vec<(String, String)> {
        let graph = self.graph().ok();
        graph.map(|graph| terminal_of(&graph.store(), &self.folders.data, session)).unwrap_or_default()
    }

    pub fn terminal_for(&self, agent: Agent, id: Option<&str>) -> Vec<(String, String)> {
        let account = self.account(agent, id).ok().flatten();
        account.map(|account| accounts::environment(agent, &account.folder)).unwrap_or_default()
    }

    /// Returns the session that goes on, which is the same one where `goes_whole` says so (ADR 0033, 0040). With the account
    /// that it has already it is a new one with a quote, for a server that refuses the old one. `name` is how a text names
    /// the old one, and `words` is what the person writes to it. An empty field of `choice` stays as the session has it, except a
    /// mode without checks. Only after their click: the other account gets the conversation. Can take a minute.
    pub fn go_on_as(
        &self,
        session: &str,
        account: Option<&str>,
        name: &str,
        words: &str,
        choice: &Choice,
    ) -> Reply<String> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let path = agentmind::steps::transcript(&store.conn, session).map_err(text)?.0;
        let path = path.ok_or("That session is not on this computer.")?;
        let (agent, own) = (Agent::of_source(&path), accounts::of(&self.folders.data, Path::new(&path)));
        let to = self.account(agent, account)?;
        if accounts::same_session(&path) && own.is_ok_and(|own| own != to) {
            let bare = session.trim_start_matches("session:");
            let went = messaging::go_on_as(&store, &self.folders.homes(), bare, to.as_ref(), words, choice);
            self.agents.wake();
            return went.map(|()| session.into()).map_err(|e| hide(&text(e)));
        }
        // It gets what another agent would get.
        let task = format!("{}{name}\n\n{words}\n\n{name}:\n", super::GOES_ON);
        let task = task.clone() + &self.hand_over(session, task.len())?;
        let folder = super::folder(&self.graph()?.main, session)?;
        self.start_task(HERE, agent, account, &folder.to_string_lossy(), &task, choice)
    }

    /// Whether a session of the usual account would go on without the person's own instructions. Can take ten seconds.
    pub fn lacks_instructions(&self, agent: Agent, account: Option<&str>) -> bool {
        let usual = if agent == Agent::Copilot { &self.folders.copilot } else { &self.folders.claude };
        let to = self.account(agent, account).ok().flatten();
        to.is_some_and(|to| accounts::lacks_instructions(agent, usual, &to.folder))
    }

    /// Whether another account goes on with the session itself, and not with a quote of it. Reads a file.
    pub fn goes_whole(&self, session: &str) -> bool {
        let path = self.graph().ok().and_then(|graph| {
            agentmind::steps::transcript(&graph.store().conn, session).ok().and_then(|(path, _)| path)
        });
        path.is_some_and(|path| accounts::same_session(&path))
    }

    /// The usual account works with the login in this variable in place of the one in its folder.
    pub fn login_from_outside(agent: Agent) -> Option<&'static str> {
        accounts::token(agent)
    }

    pub fn sign_in(agent: Agent) -> &'static str {
        accounts::sign_in(agent)
    }
}

pub(crate) fn terminal_of(store: &Store, data: &Path, session: &str) -> Vec<(String, String)> {
    let path = agentmind::steps::transcript(&store.conn, session).ok().and_then(|(path, _)| path);
    let account = path.and_then(|path| accounts::of(data, Path::new(&path)).ok().flatten());
    account.map(|account| accounts::environment(account.agent, &account.folder)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Folders;
    use crate::graph::LiveMap;
    use agentmind::live::now;
    use std::fs;

    #[test]
    fn a_session_names_its_account_only_when_there_are_several() {
        let root = std::env::temp_dir().join(format!("agentmind-engine-accounts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folder = |name: &str| root.join(name);
        fs::create_dir_all(folder("data")).unwrap();
        let folders = Folders { data: folder("data"), codex: folder("codex"), ..Folders::default() };
        let app = App::open(folders.clone()).unwrap();
        let write = |home: &Path, id: &str, used: u32| {
            let at: String = Store::open(Path::new(":memory:"))
                .unwrap()
                .conn
                .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ')", [], |r| r.get(0))
                .unwrap();
            let rows = [
                serde_json::json!({ "timestamp": at, "type": "session_meta", "payload": { "id": id, "cwd": root } }),
                serde_json::json!({ "timestamp": at, "type": "response_item", "payload": { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "Fix the cart" }] } }),
                serde_json::json!({ "timestamp": at, "type": "event_msg", "payload": { "type": "token_count", "info": { "last_token_usage": { "input_tokens": used, "output_tokens": 1 }, "total_token_usage": { "input_tokens": used, "output_tokens": 1 } }, "rate_limits": { "primary": { "used_percent": used, "window_minutes": 300, "resets_at": now() + 600 } } } }),
            ];
            let day = home.join("sessions/2026/01/02");
            fs::create_dir_all(&day).unwrap();
            let rows: String = rows.iter().map(|row| format!("{row}\n")).collect();
            fs::write(day.join(format!("rollout-2026-01-02T00-00-00-{id}.jsonl")), rows).unwrap();
        };
        let read = || {
            let mut store = Store::open(&folders.graph()).unwrap();
            for (agent, path) in folders.transcripts() {
                folders.reader().file(&mut store, agent, &path).unwrap();
            }
            let sessions = app.graph().unwrap().sessions(&LiveMap::new()).unwrap();
            let mut names: Vec<_> =
                sessions.into_iter().map(|session| session.account.map(|account| account.name)).collect();
            names.sort();
            let left = app.subscriptions().unwrap().into_iter();
            let left: Vec<_> = left.map(|(_, one)| (one.account.map(|a| a.name), one.windows[0].used)).collect();
            (names, left)
        };
        let name = |name: &str| Some(name.to_string());

        write(&folders.codex, "11111111-0000-4000-8000-000000000001", 10);
        assert_eq!(read(), (vec![None], vec![(None, Some(10))]));
        let work = app.add_account(Agent::Codex, None).unwrap();
        assert_eq!(app.add_account(Agent::Codex, None).as_ref(), Ok(&work), "nobody signed in to that one yet");
        app.rename_account(Agent::Codex, Some(&work), "Zebra").unwrap();
        write(&app.account_folder(Agent::Codex, &work).unwrap(), "11111111-0000-4000-8000-000000000002", 20);
        let both = [name("Default"), name("Zebra")];
        assert_eq!(read(), (both.to_vec(), vec![(name("Default"), Some(10)), (name("Zebra"), Some(20))]));
        let used = app.usage(crate::app::Past::Days(2)).unwrap().0.sums(None, None);
        let agents: Vec<_> =
            used.agents.iter().map(|(agent, spent, _)| (agent.as_str(), spent.tokens.total())).collect();
        assert_eq!(agents, [("codex/Zebra", 21), ("codex/Default", 11)]);
        assert_eq!(used.models.len(), 1, "both have the same models");
        let terminal = app.terminal_of("session:11111111-0000-4000-8000-000000000002");
        assert_eq!(terminal[0].0, "CODEX_HOME");
        assert!(app.terminal_of("session:11111111-0000-4000-8000-000000000001").is_empty());
        let graph = fs::read(folders.graph()).unwrap();
        assert!(!graph.windows(5).any(|part| part == b"Zebra"), "nothing that is shared has its name");

        app.remove_account(&work).unwrap();
        assert_eq!(read(), (vec![None, None], vec![(None, Some(10))]), "its sessions stay");
        assert!(app.start_task(HERE, Agent::Codex, Some(&work), "/", "Go", &Default::default()).is_err());
        drop(app); // Windows does not delete an open file.
        fs::remove_dir_all(root).unwrap();
    }
}
