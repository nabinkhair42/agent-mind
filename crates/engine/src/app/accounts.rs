//! Several accounts of one agent on this computer (ADR 0029). Nothing about them ever goes to another computer, also not to
//! the person's own ones.

use super::subscriptions::GOOD;
use super::{App, HERE, Reply, hide, text};
use crate::graph::Agent;
use agentmind::store::{Store, held, same_work};
use agentmind::usage;
use agentmind_messaging as messaging;
use agentmind_messaging::accounts;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

pub use agentmind::accounts::{Accounts, Login, Who};

/// When somebody was signed in to each account, by its id or the name of its agent.
static SIGNED_IN: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

impl App {
    /// The accounts of an agent, the usual one first. With only that one there is nothing to choose. Only looks at what is in
    /// memory, so the window's thread can call it.
    pub fn accounts(&self, agent: Agent) -> Vec<Login> {
        held(&self.accounts).logins(agent)
    }

    fn changed_accounts(&self) {
        *held(&self.accounts) = Accounts::read(&self.folders.data);
        held(&super::subscriptions::ASKED).clear(); // Perhaps somebody signed in.
        self.agents.wake();
    }

    pub fn takes_accounts(agent: Agent) -> bool {
        accounts::variable(agent).is_some()
    }

    /// Adds an account with a folder of its own. Nobody is signed in to it yet, and until then it has no name. `place` is as in `messaging::add_mod`: a new
    /// account of Claude Code gets the add-on when the usual one has it. That can take a minute, and the account is there
    /// also when it fails.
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
        Ok(account.id)
    }

    /// An empty name leaves it to the login. None is the usual account.
    pub fn rename_account(&self, agent: Agent, id: Option<&str>, name: &str) -> Reply<()> {
        accounts::rename(&self.folders.data, agent, id, name).map_err(text)?;
        self.changed_accounts();
        Ok(())
    }

    /// Forgets an account in AgentMind. Its folder stays, with its login and its sessions.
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

    /// Asks the agent's own program whether somebody is signed in to an account, and keeps whose login it is. Can take ten seconds.
    /// Only when the person looks, because asking often can end a login: a yes is good for some minutes, unless `again`.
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
            if self.accounts(agent).len() > 1
                && let Err(e) = self.ask_limit(agent, id)
            {
                eprintln!("agentmind: {} did not say what is left: {}", agent.name(), hide(&e));
            }
        }
        Ok(signed_in)
    }

    /// What a terminal needs so that programs in it work with the account of a session. Empty for the usual one.
    pub fn terminal_of(&self, session: &str) -> Vec<(String, String)> {
        let path = self.graph().ok().and_then(|graph| {
            agentmind::steps::transcript(&graph.store().conn, session).ok().and_then(|(path, _)| path)
        });
        let account = path.and_then(|path| accounts::of(&self.folders.data, Path::new(&path)).ok().flatten());
        account.map(|account| accounts::environment(account.agent, &account.folder)).unwrap_or_default()
    }

    pub fn terminal_for(&self, agent: Agent, id: Option<&str>) -> Vec<(String, String)> {
        let account = self.account(agent, id).ok().flatten();
        account.map(|account| accounts::environment(agent, &account.folder)).unwrap_or_default()
    }

    /// Has another account of the same agent go on with a session of this computer, and returns the new session. `name` is how a
    /// text names the old one, and `words` is what the person writes to it. Only after their click: the other account
    /// gets the conversation. Can take a minute.
    pub fn go_on_as(&self, session: &str, account: Option<&str>, name: &str, words: &str) -> Reply<String> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        let path = agentmind::steps::transcript(&store.conn, session).map_err(text)?.0;
        let agent = Agent::of_source(&path.ok_or("That session is not on this computer.")?);
        let to = self.account(agent, account)?;
        if agent == Agent::Claude {
            // The whole conversation goes along in a copy.
            let words = same_work(name, session, words);
            let bare = session.trim_start_matches("session:");
            let id = messaging::copy_to(&store, &self.folders.homes(), bare, to.as_ref(), &words);
            self.agents.wake();
            return id.map(|id| format!("session:{id}")).map_err(|e| hide(&text(e)));
        }
        // No program has a way to do that between two folders, so it gets what another agent would get.
        let task = format!("{}{name}\n\n{words}\n\n{name}:\n", super::GOES_ON);
        let task = task.clone() + &self.hand_over(session, task.len())?;
        let folder = super::folder(&self.graph()?.main, session)?;
        self.start_task(HERE, agent, account, &folder.to_string_lossy(), &task, &Default::default())
    }

    /// The variable that has a login of its own, with which the usual account works in place of its folder.
    pub fn login_from_outside(agent: Agent) -> Option<&'static str> {
        accounts::token(agent)
    }

    pub fn sign_in(agent: Agent) -> &'static str {
        accounts::sign_in(agent)
    }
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
        // A session of Codex that also says what is left of its subscription.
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
