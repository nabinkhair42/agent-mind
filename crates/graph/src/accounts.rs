//! The accounts that the person added to an agent, beside the one that it has anyway (ADR 0029). Each one is a folder in which the
//! agent's own program keeps its login, its settings and its sessions. AgentMind only knows the name and the folder. It
//! never looks for a login there.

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
/// What the account is called that an agent has anyway.
pub const USUAL: &str = "Default";

pub fn variable(agent: Agent) -> Option<&'static str> {
    SEVERAL.iter().find(|(known, _)| *known == agent).map(|(_, variable)| *variable)
}

#[derive(Clone, PartialEq, Debug)]
pub struct Account {
    /// Also the name of its folder. No agent is called like this.
    pub id: String,
    pub agent: Agent,
    pub name: String,
    pub folder: PathBuf,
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
    pub name: String,
}

/// The list as it was when it was read, for whoever looks up many sessions.
pub struct Accounts {
    data: PathBuf,
    all: Vec<Account>,
}

impl Accounts {
    pub fn read(data: &Path) -> Self {
        Self { data: data.into(), all: all(data) }
    }

    /// The accounts of an agent, the usual one first.
    pub fn logins(&self, agent: Agent) -> Vec<Login> {
        let added = self.all.iter().filter(|account| account.agent == agent);
        let added = added.map(|account| Login { id: Some(account.id.clone()), name: account.name.clone() });
        std::iter::once(Login { id: None, name: USUAL.into() }).chain(added).collect()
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
    let new = list(data).with_extension("new");
    fs::write(&new, serde_json::to_vec_pretty(&accounts.iter().map(row).collect::<Vec<_>>())?)?;
    Ok(fs::rename(new, list(data))?)
}

/// The name as it is kept, or why it cannot be one. `but` is the account that has it already.
fn named(accounts: &[Account], agent: Agent, name: &str, but: Option<&str>) -> Res<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let taken = |account: &Account| {
        account.agent == agent && Some(&*account.id) != but && account.name.to_lowercase() == name.to_lowercase()
    };
    match name.chars().count() {
        0 => Err("Write a name, such as Work.".into()),
        n if n > MAX_NAME => Err(format!("A name can have {MAX_NAME} characters. This one has {n}.").into()),
        _ if name.contains('@') => Err("Use a name such as Work, not an address.".into()),
        _ if accounts.iter().any(taken) || name.eq_ignore_ascii_case(USUAL) => {
            Err("Another account has this name already.".into())
        }
        _ => Ok(name),
    }
}

/// Adds an account with an empty folder that only this person can open.
pub fn add(data: &Path, agent: Agent, name: &str) -> Res<Account> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    if variable(agent).is_none() {
        return Err("This agent works with one account.".into());
    }
    let name = named(&accounts, agent, name, None)?;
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

pub fn rename(data: &Path, id: &str, name: &str) -> Res<()> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    let at = accounts.iter().position(|account| account.id == id).ok_or(Removed)?;
    accounts[at].name = named(&accounts, accounts[at].agent, name, Some(id))?;
    write(data, &accounts)
}

/// Only forgets the account. Its folder stays, with the login and the sessions in it.
pub fn remove(data: &Path, id: &str) -> Res<()> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    accounts.retain(|account| account.id != id);
    write(data, &accounts)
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
            (Agent::Claude, " "),
            (Agent::Claude, "default"),
            (Agent::Claude, "ana@shop.test"),
            (Agent::Copilot, "Other"),
        ] {
            assert!(add(&data, agent, name).is_err(), "{name}");
        }
        rename(&data, &work.id, "Client").unwrap();
        rename(&data, &work.id, "client").unwrap();
        assert!(rename(&data, "claude-9", "Nobody").is_err());

        let transcript = work.folder.join("projects/shop/a.jsonl");
        assert_eq!(of(&data, &transcript).unwrap().unwrap().name, "client");
        assert_eq!(of(&data, Path::new("/home/ana/.claude/projects/shop/a.jsonl")), Ok(None));
        remove(&data, &work.id).unwrap();
        assert_eq!(of(&data, &transcript), Err(Removed));
        assert!(work.folder.is_dir(), "it stays on the disk");
        assert_eq!(add(&data, Agent::Claude, "Work").unwrap().id, "claude-3", "it gets no folder with old sessions");

        fs::write(list(&data), "broken").unwrap();
        assert!(add(&data, Agent::Claude, "New").is_err(), "nothing is written over a list that cannot be read");
        fs::remove_dir_all(data).unwrap();
    }
}
