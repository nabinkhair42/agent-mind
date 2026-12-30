//! An account is a folder where the agent's own program keeps its login (ADR 0029). AgentMind never looks for it there.

use crate::error::Res;
use crate::ingest::{Agent, read_json};
use crate::secrets::clean;
use crate::store::{clip, held};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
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

const LOOKING: &str = "Looking";
pub const OUT: &str = "Not signed in";
const UNSAID: &str = "Login not known";

pub fn variable(agent: Agent) -> Option<&'static str> {
    SEVERAL.iter().find(|(known, _)| *known == agent).map(|(_, variable)| *variable)
}

#[derive(Clone, PartialEq, Debug)]
pub struct Account {
    /// Also the name of its folder. No agent is called like this.
    pub id: String,
    pub agent: Agent,
    pub folder: PathBuf,
    /// Up to 0.8.7 the person named it, mostly before anybody asked whose it is. Nobody is shown that name any more.
    named: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Who {
    pub name: String,
    pub email: String,
    /// Of an agent with a login for each service that it connects to: the service and the name of that login, which is empty
    /// when nobody says it.
    pub services: Vec<(String, String)>,
}

/// What the agent's program said when it was asked whose login it has.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Whose {
    #[default]
    NotAsked,
    /// `Who` can still say whose it was.
    Nobody,
    /// Somebody can be signed in, and the program does not say who.
    Unsaid,
    Said,
}

#[derive(Clone, Copy, PartialEq, Debug, thiserror::Error)]
#[error("The account of this session was removed from AgentMind.")]
pub struct Removed;

/// Its names can have an address in them, so they stay in the window, here and on the connected devices (ADR 0029).
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Login {
    /// None is the one that the agent has anyway.
    pub id: Option<String>,
    /// For one line, and no other account of its agent has the same: the name of the login, or its address when two have one
    /// name.
    pub name: String,
    pub who: Who,
    pub whose: Whose,
    /// Nobody has signed in to it yet, so nothing can start with it.
    pub empty: bool,
}

impl Login {
    fn new(id: Option<String>, row: &Value, named: bool) -> Self {
        let of = |what: &str| row[what].as_str().unwrap_or_default().to_string();
        let services = serde_json::from_value(row["services"].clone()).unwrap_or_default();
        let who = Who { name: of("name"), email: of("email"), services };
        let known = who != Who::default();
        let whose = match row {
            Value::Null if id.is_none() || named => Whose::NotAsked,
            Value::Null => Whose::Nobody,
            row if row["out"] == true => Whose::Nobody,
            _ if known => Whose::Said,
            _ => Whose::Unsaid,
        };
        let state = match whose {
            Whose::NotAsked => LOOKING,
            Whose::Nobody => OUT,
            Whose::Unsaid | Whose::Said => UNSAID,
        };
        let service = |(service, login): &(String, String)| match &**login {
            "" => format!("{service} (signed in)"),
            login => format!("{service} ({login})"),
        };
        let services = who.services.iter().map(service).collect::<Vec<_>>().join(", ");
        let name = [&*who.name, &services, &who.email, state].into_iter().find(|name| !name.is_empty());
        let empty = id.is_some() && whose == Whose::Nobody && !known;
        Self { id, name: name.unwrap_or_default().into(), who, whose, empty }
    }

    /// For what another computer sent.
    pub fn checked(self) -> Self {
        let short = |text: &str| clip(&clean(text), 200);
        let services = self.who.services.iter().take(20).map(|(service, name)| (short(service), short(name))).collect();
        let who = Who { name: short(&self.who.name), email: short(&self.who.email), services };
        Self { name: short(&self.name), who, ..self }
    }

    /// For where the address stands beside it. Two accounts of one person have the same name there.
    pub fn title(&self) -> &str {
        if self.who.name.is_empty() { &self.name } else { &self.who.name }
    }

    pub fn email(&self) -> Option<&str> {
        Some(&*self.who.email).filter(|email| !email.is_empty() && *email != self.title())
    }

    /// "Ana Lee (ana@shop.test)", or what is known of it.
    pub fn full(&self) -> String {
        self.email().map_or(self.title().into(), |email| format!("{} ({email})", self.title()))
    }
}

/// Usage adds up by these names, so two accounts never have the same one.
fn apart(mut all: Vec<Login>) -> Vec<Login> {
    let names = |all: &[Login]| all.iter().map(|login| login.name.to_lowercase()).collect::<Vec<_>>();
    let first = names(&all);
    for (login, name) in all.iter_mut().zip(&first) {
        if !login.who.email.is_empty() && first.iter().filter(|other| *other == name).count() > 1 {
            login.name = login.who.email.clone();
        }
    }
    let now = names(&all);
    for (ix, login) in all.iter_mut().enumerate().filter(|(_, login)| !login.empty) {
        let before = now[..ix].iter().filter(|name| **name == now[ix]).count();
        if before > 0 {
            login.name = format!("{} {}", login.name, before + 1);
        }
    }
    all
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
        let usual = Login::new(None, &self.logins[agent.name()], false);
        let added = self.all.iter().filter(|account| account.agent == agent);
        let added = added.map(|account| Login::new(Some(account.id.clone()), &self.logins[&account.id], account.named));
        apart(std::iter::once(usual).chain(added).collect())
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

/// By the id of the account, or by the agent for the usual one. It never leaves the computer.
fn logins(data: &Path) -> Value {
    read_json(&data.join("logins.json"))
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

/// `id` None is the usual account, and `who` None says that nobody is signed in.
pub fn note_who(data: &Path, agent: Agent, id: Option<&str>, who: Option<&Who>) -> Res<bool> {
    let _one = held(&CHANGING);
    note(data, id.unwrap_or(agent.name()), |login| match who {
        Some(Who { name, email, services }) => {
            *login = json!({ "name": name, "email": email });
            if !services.is_empty() {
                login["services"] = json!(services);
            }
        }
        // Where there is only one account, nobody needs to know whose it was.
        None if variable(agent).is_none() => *login = json!({ "out": true }),
        None => login["out"] = true.into(),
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
    let account = |row: &Value| {
        Some(Account {
            id: row["id"].as_str()?.into(),
            agent: Agent::named(row["agent"].as_str()?)?,
            folder: row["folder"].as_str()?.into(),
            named: row["name"].as_str().is_some_and(|name| !name.is_empty()),
        })
    };
    Ok(rows(data)?.iter().filter_map(account).collect())
}

fn rows(data: &Path) -> Res<Vec<Value>> {
    match fs::read(list(data)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        text => Ok(serde_json::from_slice(&text?)?),
    }
}

fn write(data: &Path, rows: &[Value]) -> Res<()> {
    replace(&list(data), &serde_json::to_vec_pretty(rows)?)
}

/// Nobody ever reads half of it.
fn replace(file: &Path, text: &[u8]) -> Res<()> {
    let new = file.with_extension("new");
    fs::write(&new, text)?;
    Ok(fs::rename(new, file)?)
}

pub fn add(data: &Path, agent: Agent) -> Res<Account> {
    let _one = held(&CHANGING);
    let mut rows = rows(data)?;
    if variable(agent).is_none() {
        return Err("This agent works with one account.".into());
    }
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
    // Version 0.8.7 leaves out an account without the field for a name.
    rows.push(json!({ "id": id, "agent": agent.name(), "name": "", "folder": folder }));
    write(data, &rows)?;
    Ok(Account { id, agent, folder, named: false })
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

/// Only forgets the account. Its folder stays, with the login and the sessions in it.
pub fn remove(data: &Path, id: &str) -> Res<()> {
    let _one = held(&CHANGING);
    let mut rows = rows(data)?;
    rows.retain(|row| row["id"] != id);
    write(data, &rows)?;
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
    let Some(known) = added(conn) else { return Ok(HashMap::new()) };
    let mut rows = conn.prepare_cached("SELECT session, path FROM source ORDER BY modified")?;
    let mut found = HashMap::new();
    for row in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (session, path) = row?;
        let logins = known.logins_of(&path);
        if logins.iter().any(|(_, login)| login.is_some()) {
            found.insert(format!("session:{session}"), logins);
        }
    }
    Ok(found)
}

/// None without an added account.
pub(crate) fn added(conn: &Connection) -> Option<Accounts> {
    folder_of(conn).map(Accounts::read).filter(|known| !known.all.is_empty())
}

impl Accounts {
    /// Of the session with this transcript.
    pub(crate) fn logins_of(&self, path: &str) -> Logins {
        let login = |account: Result<Option<&Account>, Removed>| {
            self.login(Agent::of_source(path), account.ok()?.map(|account| &*account.id))
        };
        let transcript = Path::new(path);
        let later = self.went_on(transcript).iter();
        let later = later.map(|row| (row["at"].as_i64().unwrap_or(0), login(self.chosen(row))));
        std::iter::once((0, login(self.beside(transcript)))).chain(later).collect()
    }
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

    fn who(name: &str, email: &str) -> Who {
        Who { name: name.into(), email: email.into(), ..Who::default() }
    }

    fn fresh(name: &str) -> PathBuf {
        let data = std::env::temp_dir().join(format!("agentmind-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        data
    }

    /// The name for one line, and the whole one.
    fn shown(data: &Path, agent: Agent) -> Vec<(String, String)> {
        Accounts::read(data).logins(agent).iter().map(|login| (login.name.clone(), login.full())).collect()
    }

    fn both(name: &str, full: &str) -> (String, String) {
        (name.into(), full.into())
    }

    #[test]
    fn an_account_is_called_what_its_login_is_called() {
        let data = fresh("called");
        let same = |name: &str| both(name, name);
        assert_eq!(shown(&data, Agent::Claude), [same("Looking")]);
        let note = |agent, id: Option<&str>, who: Option<&Who>| note_who(&data, agent, id, who).unwrap();
        assert!(note(Agent::Claude, None, None));
        assert_eq!(shown(&data, Agent::Claude), [same("Not signed in")]);
        assert!(!Accounts::read(&data).logins(Agent::Claude)[0].empty, "a variable can have a login for it");
        let home = who("Ana Lee", "ana@home.test");
        assert!(note(Agent::Claude, None, Some(&home)) && !note(Agent::Claude, None, Some(&home)));
        assert_eq!(shown(&data, Agent::Claude), [both("Ana Lee", "Ana Lee (ana@home.test)")]);

        let work = add(&data, Agent::Claude).unwrap().id;
        assert!(Accounts::read(&data).logins(Agent::Claude)[1].empty);
        note(Agent::Claude, Some(&work), Some(&who("Ana Lee", "ana@shop.test")));
        let two = [both("ana@home.test", "Ana Lee (ana@home.test)"), both("ana@shop.test", "Ana Lee (ana@shop.test)")];
        assert_eq!(shown(&data, Agent::Claude), two);
        assert!(note(Agent::Claude, Some(&work), None), "signed out");
        let out = Accounts::read(&data).logins(Agent::Claude).remove(1);
        assert_eq!((out.whose, out.email(), out.empty), (Whose::Nobody, Some("ana@shop.test"), false));
        note(Agent::Claude, Some(&work), Some(&home));
        let twice = shown(&data, Agent::Claude);
        assert_eq!((&*twice[0].0, &*twice[1].0), ("ana@home.test", "ana@home.test 2"));

        // Codex says only the address, and nothing for a key.
        note(Agent::Codex, None, Some(&who("", "ana@shop.test")));
        let key = add(&data, Agent::Codex).unwrap().id;
        note(Agent::Codex, Some(&key), Some(&Who::default()));
        assert_eq!(shown(&data, Agent::Codex), [same("ana@shop.test"), same("Login not known")]);
        assert!(!Accounts::read(&data).logins(Agent::Codex)[1].empty);
        note(Agent::Copilot, None, Some(&who("ana-lee", "")));
        assert_eq!(shown(&data, Agent::Copilot), [same("ana-lee")]);

        let services = [("OpenCode", ""), ("Mistral", "API key")].map(|(a, b)| (a.to_string(), b.to_string()));
        note(Agent::OpenCode, None, Some(&Who { services: services.to_vec(), ..Who::default() }));
        assert_eq!(shown(&data, Agent::OpenCode), [same("OpenCode (signed in), Mistral (API key)")]);
        assert_eq!(Accounts::read(&data).logins(Agent::OpenCode)[0].who.services, services);
        note(Agent::OpenCode, None, None);
        assert_eq!(shown(&data, Agent::OpenCode), [same("Not signed in")]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_files_of_0_8_7_lose_no_account_and_show_no_given_name() {
        let data = fresh("given");
        let row = |id: &str, name: &str| {
            let folder = folders(&data).join(id);
            fs::create_dir_all(&folder).unwrap();
            json!({ "id": id, "agent": "claude", "name": name, "folder": folder })
        };
        let old = json!([row("claude-2", "Work"), row("claude-3", "Client"), row("claude-4", "")]);
        fs::write(list(&data), old.to_string()).unwrap();
        let logins = json!({ "claude": { "given": "Home", "name": "Ana Lee", "email": "ana@home.test" },
            "claude-2": { "name": "Ana Lee", "email": "ana@shop.test" } });
        fs::write(data.join("logins.json"), logins.to_string()).unwrap();
        let names = |data: &Path| shown(data, Agent::Claude).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        let now = ["ana@home.test", "ana@shop.test", "Looking", "Not signed in"];
        assert_eq!(names(&data), now);
        let empty: Vec<_> = Accounts::read(&data).logins(Agent::Claude).iter().map(|login| login.empty).collect();
        assert_eq!(empty, [false, false, false, true], "nobody asked yet whose the one with a name is");
        remove(&data, &add(&data, Agent::Claude).unwrap().id).unwrap();
        assert_eq!(names(&data), now, "a change of the list keeps the others");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn an_account_is_a_folder_of_its_own() {
        let data = fresh("accounts");
        assert_eq!(all(&data), []);
        let work = add(&data, Agent::Claude).unwrap();
        let codex = add(&data, Agent::Codex).unwrap();
        assert_eq!((&*work.id, &*codex.id), ("claude-2", "codex-2"));
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&work.folder).unwrap().permissions()) & 0o777,
            0o700
        );
        assert!(add(&data, Agent::Kiro).is_err());
        let id = Some(&*work.id);
        note_who(&data, Agent::Claude, id, Some(&who("Ana Lee", "ana@shop.test"))).unwrap();
        let transcript = work.folder.join("projects/shop/a.jsonl");
        assert_eq!(of(&data, &transcript).unwrap().unwrap().id, "claude-2");
        assert_eq!(of(&data, Path::new("/home/ana/.claude/projects/shop/a.jsonl")), Ok(None));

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
        assert_eq!(add(&data, Agent::Claude).unwrap().id, "claude-3", "it gets no folder with old sessions");

        fs::write(list(&data), "broken").unwrap();
        assert!(add(&data, Agent::Claude).is_err(), "nothing is written over a list that cannot be read");
        fs::remove_dir_all(data).unwrap();
    }
}
