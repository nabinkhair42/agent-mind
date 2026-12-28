//! The accounts that the person added to an agent, beside the one that it has anyway (ADR 0029). Each one is a folder in which the
//! agent's own program keeps its login, its settings and its sessions. AgentMind only knows the folder, the name, and whose
//! login it is as that program says it. It never looks for a login there.

use crate::error::Res;
use crate::ingest::Agent;
use crate::store::held;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// The agents that can have several, with the variable that names the folder. Kiro (`KIRO_HOME`) and Grok Build (`GROK_HOME`)
/// are a line each, once two logins were tried there.
const SEVERAL: [(Agent, &str); 2] = [(Agent::Claude, "CLAUDE_CONFIG_DIR"), (Agent::Codex, "CODEX_HOME")];

/// Longest name, in characters.
pub const MAX_NAME: usize = 30;
/// What the account is called that an agent has anyway, until it is known whose it is.
pub const USUAL: &str = "Default";
/// The same for one that was added.
const NEW: &str = "New account";

pub fn variable(agent: Agent) -> Option<&'static str> {
    SEVERAL.iter().find(|(known, _)| *known == agent).map(|(_, variable)| *variable)
}

#[derive(Clone, PartialEq, Debug)]
pub struct Account {
    /// Also the name of its folder. No agent is called like this.
    pub id: String,
    pub agent: Agent,
    /// Empty when the person gave it none.
    pub name: String,
    pub folder: PathBuf,
}

/// Whose login an account is, as the agent's program said it last.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Who {
    /// Empty when it does not say.
    pub name: String,
    pub email: String,
}

/// A session is in the folder of an account that the person removed.
#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[error("The account of this session was removed from AgentMind.")]
pub struct Removed;

/// One of the accounts of an agent, as the window names it.
#[derive(Clone, PartialEq, Debug)]
pub struct Login {
    /// None is the one that the agent has anyway.
    pub id: Option<String>,
    /// What tells it from the others: the name that the person gave it, or else its address, or else the name of the login.
    pub name: String,
    pub given: bool,
    pub who: Who,
    /// It was added, and nobody has signed in to it or named it yet. Nothing can start with it.
    pub empty: bool,
}

impl Login {
    fn new(id: Option<String>, given: &str, who: Who) -> Self {
        let unknown = if id.is_some() { NEW } else { USUAL };
        let name = [given, &who.email, &who.name].into_iter().find(|name| !name.is_empty()).unwrap_or(unknown).into();
        Self { id, name, given: !given.is_empty(), who, empty: false }
    }

    /// Whether anything tells whose it is.
    pub fn known(&self) -> bool {
        self.given || self.who != Who::default()
    }

    /// Its name where the address stands beside it. Two accounts of one person have the same one.
    pub fn title(&self) -> &str {
        if self.given || self.who.name.is_empty() { &self.name } else { &self.who.name }
    }

    /// The address, unless it is the title already.
    pub fn email(&self) -> Option<&str> {
        Some(&*self.who.email).filter(|email| !email.is_empty() && *email != self.title())
    }

    /// For one line: "Work (ana@shop.test)", or only the address.
    pub fn full(&self) -> String {
        let given = self.email().filter(|_| self.given);
        given.map_or(self.name.clone(), |email| format!("{} ({email})", self.name))
    }
}

/// The list as it was when it was read, for whoever looks up many sessions.
pub struct Accounts {
    data: PathBuf,
    all: Vec<Account>,
    logins: Value,
}

impl Accounts {
    pub fn read(data: &Path) -> Self {
        Self { data: data.into(), all: all(data), logins: logins(data) }
    }

    /// The accounts of an agent, the usual one first.
    pub fn logins(&self, agent: Agent) -> Vec<Login> {
        let who = |key: &str| {
            let of = |what: &str| self.logins[key][what].as_str().unwrap_or_default().to_string();
            Who { name: of("name"), email: of("email") }
        };
        let usual = Login::new(None, given(&self.logins, agent), who(agent.name()));
        let added = self.all.iter().filter(|account| account.agent == agent);
        let added = added.map(|account| Login {
            empty: account.name.is_empty() && self.logins[&account.id].is_null(),
            ..Login::new(Some(account.id.clone()), &account.name, who(&account.id))
        });
        std::iter::once(usual).chain(added).collect()
    }

    pub fn of(&self, transcript: &Path) -> Result<Option<&Account>, Removed> {
        let known = self.all.iter().find(|account| transcript.starts_with(&account.folder));
        if known.is_none() && transcript.starts_with(folders(&self.data)) { Err(Removed) } else { Ok(known) }
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.all.iter().find(|account| account.id == id)
    }

    /// The one with this id. None when its agent has only the usual one, because then nobody has to know which one it is.
    pub fn login(&self, agent: Agent, id: Option<&str>) -> Option<Login> {
        let logins = self.logins(agent);
        if logins.len() < 2 { None } else { logins.into_iter().find(|login| login.id.as_deref() == id) }
    }
}

/// Held while the list changes.
static CHANGING: Mutex<()> = Mutex::new(());

fn list(data: &Path) -> PathBuf {
    data.join("accounts.json")
}

fn folders(data: &Path) -> PathBuf {
    data.join("accounts")
}

/// Whose each login is, by the id of the account, or by the agent for the usual one, which also has its given name here.
/// Only for the eyes of this person: it never leaves the computer.
fn logins(data: &Path) -> Value {
    fs::read(data.join("logins.json")).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// The name that the person gave the usual account.
fn given(logins: &Value, agent: Agent) -> &str {
    logins[agent.name()]["given"].as_str().unwrap_or_default()
}

/// Changes what is known about one login. Returns whether anything is new.
fn note(data: &Path, key: &str, change: impl FnOnce(&mut Value)) -> Res<bool> {
    let before = logins(data);
    let mut now = if before.is_object() { before.clone() } else { json!({}) };
    change(&mut now[key]);
    if now != before {
        replace(&data.join("logins.json"), &serde_json::to_vec_pretty(&now)?)?;
    }
    Ok(now != before)
}

/// Keeps whose login an account is. None is the usual one.
pub fn note_who(data: &Path, agent: Agent, id: Option<&str>, who: &Who) -> Res<bool> {
    let _one = held(&CHANGING);
    note(data, id.unwrap_or(agent.name()), |login| {
        login["name"] = who.name.as_str().into();
        login["email"] = who.email.as_str().into();
    })
}

/// In the order in which they were added. `data` is AgentMind's folder.
pub fn all(data: &Path) -> Vec<Account> {
    read(data).unwrap_or_else(|e| {
        // Their sessions then count as removed, so nothing goes to a wrong account.
        eprintln!("agentmind: cannot read the list of accounts: {e}");
        Vec::new()
    })
}

fn read(data: &Path) -> Res<Vec<Account>> {
    let text = match fs::read(list(data)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        text => text?,
    };
    let account = |row: &Value| {
        Some(Account {
            id: row["id"].as_str()?.into(),
            agent: Agent::named(row["agent"].as_str()?)?,
            name: row["name"].as_str()?.into(),
            folder: row["folder"].as_str()?.into(),
        })
    };
    let rows: Vec<Value> = serde_json::from_slice(&text)?;
    Ok(rows.iter().filter_map(account).collect())
}

fn write(data: &Path, accounts: &[Account]) -> Res<()> {
    let row = |account: &Account| json!({ "id": account.id, "agent": account.agent.name(), "name": account.name, "folder": account.folder });
    replace(&list(data), &serde_json::to_vec_pretty(&accounts.iter().map(row).collect::<Vec<_>>())?)
}

/// Nobody ever reads half of it.
fn replace(file: &Path, text: &[u8]) -> Res<()> {
    let new = file.with_extension("new");
    fs::write(&new, text)?;
    Ok(fs::rename(new, file)?)
}

/// The name as it is kept, or why it cannot be one. An empty one takes the given name away. `id` is the account that gets it.
fn named(data: &Path, accounts: &[Account], agent: Agent, name: &str, id: Option<&str>) -> Res<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let same = |other: &str| other.to_lowercase() == name.to_lowercase();
    let taken = |account: &Account| account.agent == agent && Some(&*account.id) != id && same(&account.name);
    match name.chars().count() {
        0 => Ok(name),
        n if n > MAX_NAME => Err(format!("A name can have {MAX_NAME} characters. This one has {n}.").into()),
        _ if name.contains('@') => Err("Use a name such as Work, not an address.".into()),
        _ if accounts.iter().any(taken) || id.is_some() && (same(USUAL) || same(given(&logins(data), agent))) => {
            Err("Another account has this name already.".into())
        }
        _ => Ok(name),
    }
}

/// Adds an account with an empty folder that only this person can open. Without a name it is called by its login.
pub fn add(data: &Path, agent: Agent, name: &str) -> Res<Account> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    if variable(agent).is_none() {
        return Err("This agent works with one account.".into());
    }
    let name = named(data, &accounts, agent, name, Some(""))?;
    fs::create_dir_all(folders(data))?;
    let mut number = 2;
    let (id, folder) = loop {
        let id = format!("{}-{number}", agent.name());
        let folder = folders(data).join(&id);
        // The folder of a removed account still has its sessions.
        match create_private(&folder) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
            done => break done.map(|()| (id, folder))?,
        }
    };
    let account = Account { id, agent, name, folder };
    accounts.push(account.clone());
    write(data, &accounts)?;
    Ok(account)
}

fn create_private(folder: &Path) -> std::io::Result<()> {
    let create = fs::DirBuilder::new();
    #[cfg(unix)]
    let create = {
        let mut create = create;
        std::os::unix::fs::DirBuilderExt::mode(&mut create, 0o700);
        create
    };
    create.create(folder)
}

/// None is the usual account.
pub fn rename(data: &Path, agent: Agent, id: Option<&str>, name: &str) -> Res<()> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    let Some(id) = id else {
        let name = named(data, &accounts, agent, name, None)?;
        return note(data, agent.name(), |login| login["given"] = name.into()).map(drop);
    };
    let at = accounts.iter().position(|account| account.id == id).ok_or(Removed)?;
    accounts[at].name = named(data, &accounts, accounts[at].agent, name, Some(id))?;
    write(data, &accounts)
}

/// Only forgets the account. Its folder stays, with the login and the sessions in it.
pub fn remove(data: &Path, id: &str) -> Res<()> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    accounts.retain(|account| account.id != id);
    write(data, &accounts)?;
    note(data, id, |login| *login = Value::Null).map(drop)
}

/// Whose a transcript is, by the folder that it lies in. None is the account that its agent has anyway.
pub fn of(data: &Path, transcript: &Path) -> Result<Option<Account>, Removed> {
    Accounts::read(data).of(transcript).map(|account| account.cloned())
}

/// The same for whoever has only the graph. One in memory has no accounts.
pub(crate) fn of_graph(conn: &Connection, transcript: &Path) -> Result<Option<Account>, Removed> {
    folder_of(conn).map_or(Ok(None), |data| of(data, transcript))
}

/// The account of every session here whose agent has several.
pub fn by_session(conn: &Connection) -> rusqlite::Result<HashMap<String, Login>> {
    let Some(known) = folder_of(conn).map(Accounts::read).filter(|known| !known.all.is_empty()) else {
        return Ok(HashMap::new());
    };
    let login = |path: &str| {
        let account = known.of(Path::new(path)).ok()?;
        known.login(Agent::of_source(path), account.map(|account| &*account.id))
    };
    let mut rows = conn.prepare_cached("SELECT session, path FROM source ORDER BY modified")?;
    let mut found = HashMap::new();
    for row in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (session, path) = row?;
        found.extend(login(&path).map(|login| (format!("session:{session}"), login)));
    }
    Ok(found)
}

/// AgentMind's folder, from its graph.
fn folder_of(conn: &Connection) -> Option<&Path> {
    Path::new(conn.path()?).parent().filter(|path| !path.as_os_str().is_empty())
}

fn copy(data: &Path, session: &str) -> PathBuf {
    data.join("account-copies").join(session)
}

/// Notes that a session begins now as a copy that goes on with another account. Claude Code does not mark the rows that it
/// copies, and the old session above the new one has them already.
pub fn note_copy(data: &Path, session: &str) -> Res<()> {
    let file = copy(data, session);
    fs::create_dir_all(file.with_file_name(""))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(fs::write(file, now.as_millis().to_string())?)
}

/// When it began, in milliseconds since 1970. None for every other session.
pub(crate) fn copied(conn: &Connection, session: &str) -> Option<i64> {
    fs::read_to_string(copy(folder_of(conn)?, session)).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_a_name_and_a_folder_of_its_own() {
        let data = std::env::temp_dir().join(format!("agentmind-accounts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        assert_eq!(all(&data), []);
        let work = add(&data, Agent::Claude, "  Work ").unwrap();
        let codex = add(&data, Agent::Codex, "Work").unwrap();
        assert_eq!((&*work.name, &*work.id, &*codex.id), ("Work", "claude-2", "codex-2"));
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&work.folder).unwrap().permissions()) & 0o777,
            0o700
        );
        for (agent, name) in [
            (Agent::Claude, "work"),
            (Agent::Claude, "default"),
            (Agent::Claude, "ana@shop.test"),
            (Agent::Copilot, "Other"),
        ] {
            assert!(add(&data, agent, name).is_err(), "{name}");
        }
        let id = Some(&*work.id);
        rename(&data, Agent::Claude, id, "Client").unwrap();
        rename(&data, Agent::Claude, id, "client").unwrap();
        assert!(rename(&data, Agent::Claude, Some("claude-9"), "Nobody").is_err());

        let transcript = work.folder.join("projects/shop/a.jsonl");
        assert_eq!(of(&data, &transcript).unwrap().unwrap().name, "client");
        assert_eq!(of(&data, Path::new("/home/ana/.claude/projects/shop/a.jsonl")), Ok(None));

        // Whose login it is stands beside a given name, and in place of one that nobody gave.
        let shown = || {
            let logins = Accounts::read(&data).logins(Agent::Claude);
            logins.iter().map(|login| (login.name.clone(), login.full())).collect::<Vec<_>>()
        };
        let both = |name: &str, full: &str| (name.to_string(), full.to_string());
        assert_eq!(shown(), [both("Default", "Default"), both("client", "client")]);
        let who = |name: &str, email: &str| Who { name: name.into(), email: email.into() };
        assert!(note_who(&data, Agent::Claude, None, &who("Ana Lee", "ana@home.test")).unwrap());
        assert!(!note_who(&data, Agent::Claude, None, &who("Ana Lee", "ana@home.test")).unwrap());
        assert!(note_who(&data, Agent::Claude, id, &who("Ana Lee", "ana@shop.test")).unwrap());
        assert_eq!(shown(), [both("ana@home.test", "ana@home.test"), both("client", "client (ana@shop.test)")]);
        let usual = Accounts::read(&data).logins(Agent::Claude).remove(0);
        assert_eq!((usual.title(), usual.email()), ("Ana Lee", Some("ana@home.test")));
        rename(&data, Agent::Claude, id, " ").unwrap();
        rename(&data, Agent::Claude, None, "Home").unwrap();
        assert!(rename(&data, Agent::Claude, id, "home").is_err());
        assert_eq!(shown(), [both("Home", "Home (ana@home.test)"), both("ana@shop.test", "ana@shop.test")]);

        // Copilot says only the name of a login.
        note_who(&data, Agent::Copilot, None, &who("ana-lee", "")).unwrap();
        let copilot = Accounts::read(&data).logins(Agent::Copilot).remove(0);
        assert_eq!((&*copilot.full(), copilot.title(), copilot.email()), ("ana-lee", "ana-lee", None));
        assert!(copilot.known() && !Accounts::read(&data).logins(Agent::Kiro)[0].known());

        let new = add(&data, Agent::Codex, "").unwrap();
        let empty = || Accounts::read(&data).logins(Agent::Codex).iter().map(|login| login.empty).collect::<Vec<_>>();
        assert_eq!(empty(), [false, false, true]);
        note_who(&data, Agent::Codex, Some(&new.id), &Who::default()).unwrap();
        assert_eq!(empty(), [false; 3], "a login by a key has no address");

        remove(&data, &work.id).unwrap();
        assert!(!fs::read_to_string(data.join("logins.json")).unwrap().contains("shop.test"));
        assert_eq!(of(&data, &transcript), Err(Removed));
        assert!(work.folder.is_dir(), "it stays on the disk");
        assert_eq!(add(&data, Agent::Claude, "Work").unwrap().id, "claude-3", "it gets no folder with old sessions");

        fs::write(list(&data), "broken").unwrap();
        assert!(add(&data, Agent::Claude, "New").is_err(), "nothing is written over a list that cannot be read");
        fs::remove_dir_all(data).unwrap();
    }
}
