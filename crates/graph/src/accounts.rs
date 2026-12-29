//! An account is a folder where the agent's own program keeps its login (ADR 0029). AgentMind never looks for it there.

use crate::error::Res;
use crate::ingest::{Agent, read_json};
use crate::store::held;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Whose login lies in the folder that this variable names. The others have one for the whole device, also Kiro with a
/// `KIRO_HOME` of its own: `docs/providers/kiro.md` says how that was tried.
const SEVERAL: [(Agent, &str); 4] = [
    (Agent::Claude, "CLAUDE_CONFIG_DIR"),
    (Agent::Codex, "CODEX_HOME"),
    (Agent::Copilot, "COPILOT_HOME"),
    (Agent::Grok, "GROK_HOME"),
];

/// In characters.
pub const MAX_NAME: usize = 30;
pub const USUAL: &str = "Default";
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

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Who {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[error("The account of this session was removed from AgentMind.")]
pub struct Removed;

#[derive(Clone, PartialEq, Debug)]
pub struct Login {
    /// None is the one that the agent has anyway.
    pub id: Option<String>,
    pub name: String,
    pub given: bool,
    pub who: Who,
    /// Nobody has signed in to it or named it yet, so nothing can start with it.
    pub empty: bool,
}

impl Login {
    fn new(id: Option<String>, given: &str, who: Who) -> Self {
        let unknown = if id.is_some() { NEW } else { USUAL };
        let name = [given, &who.email, &who.name].into_iter().find(|name| !name.is_empty()).unwrap_or(unknown).into();
        Self { id, name, given: !given.is_empty(), who, empty: false }
    }

    pub fn known(&self) -> bool {
        self.given || self.who != Who::default()
    }

    /// For where the address stands beside it. Two accounts of one person have the same name there.
    pub fn title(&self) -> &str {
        if self.given || self.who.name.is_empty() { &self.name } else { &self.who.name }
    }

    pub fn email(&self) -> Option<&str> {
        Some(&*self.who.email).filter(|email| !email.is_empty() && *email != self.title())
    }

    /// "Work (ana@shop.test)", or only the address.
    pub fn full(&self) -> String {
        let given = self.email().filter(|_| self.given);
        given.map_or(self.name.clone(), |email| format!("{} ({email})", self.name))
    }
}

pub struct Accounts {
    data: PathBuf,
    all: Vec<Account>,
    logins: Value,
    went_on: Value,
}

/// The person let a session go on with another account.
#[derive(Clone, PartialEq, Debug)]
pub struct WentOn {
    /// In seconds since 1970.
    pub at: i64,
    /// Which organization was signed in then. The yes was for that one.
    pub signed: Option<String>,
}

impl Accounts {
    pub fn read(data: &Path) -> Self {
        Self { data: data.into(), all: all(data), logins: logins(data), went_on: read_json(&went_on_file(data)) }
    }

    /// The usual one first.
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

    /// The one that the person chose last for its session, and else the one in whose folder it lies.
    pub fn of(&self, transcript: &Path) -> Result<Option<&Account>, Removed> {
        self.went_on(transcript).last().map_or_else(|| self.beside(transcript), |last| self.chosen(last))
    }

    /// In order. A helper's transcript lies in a folder with the name of its session.
    fn went_on(&self, transcript: &Path) -> &[Value] {
        let of = |part: &Path| self.went_on.get(named(part.file_stem()?.to_str()?))?.as_array();
        let rows = transcript.ancestors().find_map(of);
        rows.map_or(&[], |rows| rows)
    }

    fn chosen(&self, row: &Value) -> Result<Option<&Account>, Removed> {
        row["account"].as_str().map(|id| self.account(id).ok_or(Removed)).transpose()
    }

    fn beside(&self, transcript: &Path) -> Result<Option<&Account>, Removed> {
        let known = self.all.iter().find(|account| transcript.starts_with(&account.folder));
        if known.is_none() && transcript.starts_with(folders(&self.data)) { Err(Removed) } else { Ok(known) }
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.all.iter().find(|account| account.id == id)
    }

    /// None also when its agent has only the usual one, because then nobody has to know which one it is.
    pub fn login(&self, agent: Agent, id: Option<&str>) -> Option<Login> {
        let logins = self.logins(agent);
        if logins.len() < 2 { None } else { logins.into_iter().find(|login| login.id.as_deref() == id) }
    }
}

/// The session in the name of a transcript. Codex has `rollout-<time>-<session>`, and `_<segment>` behind it after an edit.
fn named(name: &str) -> &str {
    name.strip_prefix("rollout-").and_then(|rest| rest.get(20..56)).unwrap_or(name)
}

static CHANGING: Mutex<()> = Mutex::new(());

/// By session, what `go_on_with` notes. It never leaves the computer.
fn went_on_file(data: &Path) -> PathBuf {
    data.join("session-accounts.json")
}

fn list(data: &Path) -> PathBuf {
    data.join("accounts.json")
}

fn folders(data: &Path) -> PathBuf {
    data.join("accounts")
}

/// By the id of the account, or by the agent for the usual one, with its given name. It never leaves the computer.
fn logins(data: &Path) -> Value {
    read_json(&data.join("logins.json"))
}

fn given(logins: &Value, agent: Agent) -> &str {
    logins[agent.name()]["given"].as_str().unwrap_or_default()
}

/// Returns whether anything is new.
fn note(data: &Path, key: &str, change: impl FnOnce(&mut Value)) -> Res<bool> {
    let before = logins(data);
    let mut now = if before.is_object() { before.clone() } else { json!({}) };
    change(&mut now[key]);
    if now != before {
        replace(&data.join("logins.json"), &serde_json::to_vec_pretty(&now)?)?;
    }
    Ok(now != before)
}

/// None is the usual account.
pub fn note_who(data: &Path, agent: Agent, id: Option<&str>, who: &Who) -> Res<bool> {
    let _one = held(&CHANGING);
    note(data, id.unwrap_or(agent.name()), |login| {
        login["name"] = who.name.as_str().into();
        login["email"] = who.email.as_str().into();
    })
}

/// In the order in which they were added.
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

/// An empty name takes the given one away. `id` is the account that gets it.
fn allowed(data: &Path, accounts: &[Account], agent: Agent, name: &str, id: Option<&str>) -> Res<String> {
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

pub fn add(data: &Path, agent: Agent, name: &str) -> Res<Account> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    if variable(agent).is_none() {
        return Err("This agent works with one account.".into());
    }
    let name = allowed(data, &accounts, agent, name, Some(""))?;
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
        let name = allowed(data, &accounts, agent, name, None)?;
        return note(data, agent.name(), |login| login["given"] = name.into()).map(drop);
    };
    let at = accounts.iter().position(|account| account.id == id).ok_or(Removed)?;
    accounts[at].name = allowed(data, &accounts, accounts[at].agent, name, Some(id))?;
    write(data, &accounts)
}

/// Only forgets the account. Its folder stays, with the login and the sessions in it.
pub fn remove(data: &Path, id: &str) -> Res<()> {
    let _one = held(&CHANGING);
    let mut accounts = read(data)?;
    accounts.retain(|account| account.id != id);
    write(data, &accounts)?;
    let mut went_on = read_json(&went_on_file(data));
    if let Some(sessions) = went_on.as_object_mut() {
        sessions.values_mut().filter_map(Value::as_array_mut).for_each(|rows| rows.retain(|row| row["account"] != id));
        sessions.retain(|_, rows| rows.as_array().is_some_and(|rows| !rows.is_empty()));
        replace(&went_on_file(data), &serde_json::to_vec_pretty(&went_on)?)?;
    }
    note(data, id, |login| *login = Value::Null).map(drop)
}

/// The session stays where it is, and from now on `account` works on it (ADR 0033). None is the usual one. `signed` is as
/// in `WentOn`. Only after a click: that account gets the whole conversation.
pub fn go_on_with(data: &Path, session: &str, account: Option<&str>, signed: Option<&str>) -> Res<()> {
    let _one = held(&CHANGING);
    let mut went_on = read_json(&went_on_file(data));
    if !went_on.is_object() {
        went_on = json!({});
    }
    let row = json!({ "at": crate::live::now(), "account": account, "signed": signed });
    match went_on[session].as_array_mut() {
        Some(rows) => rows.push(row),
        None => went_on[session] = json!([row]),
    }
    replace(&went_on_file(data), &serde_json::to_vec_pretty(&went_on)?)
}

/// None for a session that stayed with the account it began with.
pub fn went_on(data: &Path, transcript: &Path) -> Option<WentOn> {
    let known = Accounts::read(data);
    let last = known.went_on(transcript).last()?;
    Some(WentOn { at: last["at"].as_i64()?, signed: last["signed"].as_str().map(String::from) })
}

/// The folder in which the transcript lies, also that of a removed account. None is the usual one.
pub fn home(data: &Path, transcript: &Path) -> Option<PathBuf> {
    let known = all(data).into_iter().map(|account| account.folder).find(|folder| transcript.starts_with(folder));
    known.or_else(|| {
        let folders = folders(data);
        Some(folders.join(transcript.strip_prefix(&folders).ok()?.components().next()?))
    })
}

/// None is the account that its agent has anyway.
pub fn of(data: &Path, transcript: &Path) -> Result<Option<Account>, Removed> {
    Accounts::read(data).of(transcript).map(|account| account.cloned())
}

/// A graph in memory has no accounts.
pub(crate) fn of_graph(conn: &Connection, transcript: &Path) -> Result<Option<Account>, Removed> {
    folder_of(conn).map_or(Ok(None), |data| of(data, transcript))
}

pub(crate) fn several(conn: &Connection, agent: Agent) -> bool {
    folder_of(conn).is_some_and(|data| all(data).iter().any(|account| account.agent == agent))
}

/// Only those whose agent has several.
pub fn by_session(conn: &Connection) -> rusqlite::Result<HashMap<String, Login>> {
    let last = |(session, mut logins): (String, Logins)| Some((session, logins.pop()?.1?));
    Ok(by_time(conn)?.into_iter().filter_map(last).collect())
}

/// Since when each account worked on a session, in order. None is one that was removed.
pub(crate) type Logins = Vec<(i64, Option<Login>)>;

/// By session. Only those whose agent has several.
pub(crate) fn by_time(conn: &Connection) -> rusqlite::Result<HashMap<String, Logins>> {
    let Some(known) = folder_of(conn).map(Accounts::read).filter(|known| !known.all.is_empty()) else {
        return Ok(HashMap::new());
    };
    let logins = |path: &str| -> Logins {
        let login = |account: Result<Option<&Account>, Removed>| {
            known.login(Agent::of_source(path), account.ok()?.map(|account| &*account.id))
        };
        let transcript = Path::new(path);
        let later = known.went_on(transcript).iter();
        let later = later.map(|row| (row["at"].as_i64().unwrap_or(0), login(known.chosen(row))));
        std::iter::once((0, login(known.beside(transcript)))).chain(later).collect()
    };
    let mut rows = conn.prepare_cached("SELECT session, path FROM source ORDER BY modified")?;
    let mut found = HashMap::new();
    for row in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (session, path) = row?;
        let logins = logins(&path);
        if logins.iter().any(|(_, login)| login.is_some()) {
            found.insert(format!("session:{session}"), logins);
        }
    }
    Ok(found)
}

fn folder_of(conn: &Connection) -> Option<&Path> {
    Path::new(conn.path()?).parent().filter(|path| !path.as_os_str().is_empty())
}

/// When it began, in milliseconds since 1970, for a copy that AgentMind made for another account before ADR 0033. Claude Code
/// does not mark the rows that it copies, and the old session above the new one has them already.
pub(crate) fn copied(conn: &Connection, session: &str) -> Option<i64> {
    fs::read_to_string(folder_of(conn)?.join("account-copies").join(session)).ok()?.parse().ok()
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
            (Agent::Kiro, "Other"),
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

        let (usual, helper) = (
            Path::new("/home/ana/.claude/projects/shop/b.jsonl"),
            "/home/ana/.claude/projects/shop/b/subagents/c.jsonl",
        );
        go_on_with(&data, "b", id, Some("org")).unwrap();
        for path in [usual, Path::new(helper)] {
            assert_eq!(of(&data, path).unwrap().map(|account| account.id).as_ref(), Some(&work.id));
        }
        assert_eq!((went_on(&data, usual).unwrap().signed.as_deref(), home(&data, usual)), (Some("org"), None));
        go_on_with(&data, "a", None, None).unwrap();
        assert_eq!((of(&data, &transcript), home(&data, &transcript)), (Ok(None), Some(work.folder.clone())));
        go_on_with(&data, "a", id, None).unwrap();
        let (bare, other) = ("11111111-0000-4000-8000-000000000001", Some(&*codex.id));
        go_on_with(&data, bare, other, None).unwrap();
        for name in [format!("{bare}.jsonl"), format!("{bare}_22222222.jsonl"), format!("{bare}.jsonl.zst")] {
            let path = format!("/home/ana/.codex/sessions/2026/01/02/rollout-2026-01-02T03-04-05-{name}");
            assert_eq!(of(&data, Path::new(&path)).unwrap().as_ref(), Some(&codex), "{name}");
        }

        remove(&data, &work.id).unwrap();
        assert_eq!((of(&data, usual), went_on(&data, usual)), (Ok(None), None), "it goes on as it began");
        assert_eq!((of(&data, &transcript), home(&data, &transcript)), (Ok(None), Some(work.folder.clone())));
        fs::remove_file(went_on_file(&data)).unwrap();
        assert!(!fs::read_to_string(data.join("logins.json")).unwrap().contains("shop.test"));
        assert_eq!(of(&data, &transcript), Err(Removed));
        assert!(work.folder.is_dir(), "it stays on the disk");
        assert_eq!(add(&data, Agent::Claude, "Work").unwrap().id, "claude-3", "it gets no folder with old sessions");

        fs::write(list(&data), "broken").unwrap();
        assert!(add(&data, Agent::Claude, "New").is_err(), "nothing is written over a list that cannot be read");
        fs::remove_dir_all(data).unwrap();
    }
}
