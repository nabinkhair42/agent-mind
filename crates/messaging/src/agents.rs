//! What each agent's own command line offers for listing sessions, handing them a message and starting one.

mod add_on;
mod offers;
mod run;
mod start;

use crate::accounts::{Own, owns, run_as};
use crate::acp;
use crate::{Agent, AgentState, Blocked, Error, FollowUps, LiveSession, Res};
pub use add_on::{add_mod, add_mod_to_new, loads_alone, move_mod, remove_mod};
use add_on::{add_on_of, claude_mod, no_plugin};
use agentmind::secrets::clean;
use agentmind::store::{Store, held};
use agentmind::worktree;
pub use offers::models;
pub(crate) use offers::{Cut, ask_claude, ask_codex, client, talk};
#[cfg(unix)]
use run::SHELL_PATH;
#[cfg(unix)]
pub use run::shell_path;
pub(crate) use run::{Output, collect, end_all, run, run_set, run_with};
pub use run::{Program, Programs, Setup, forget_versions, launch, programs, read, without_agents};
use serde_json::{Value, json};
pub use start::{RUNNING, start_opencode};
pub(crate) use start::{SIGNED_OUT, claude, claude_choice, signed_in};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) const QUICK: Duration = Duration::from_secs(10);
pub(crate) const SLOW: Duration = Duration::from_secs(30);
const KEPT: Duration = Duration::from_secs(5);
/// The first Claude Code that tells the mod whether its session is idle. The mod's plugin.json and README name it too.
pub const CLAUDE_NEEDED: &str = "2.1.333";

pub fn claude_sessions(rows: &[Value], data: &Path, own: Own) -> Vec<LiveSession> {
    let mut found = rows.iter().filter_map(|row| claude_session(row, own)).collect::<Vec<_>>();
    for session in &mut found {
        session.can_send = crate::plugin_alive(data, &session.session);
        // The list calls it busy as long as a command runs in the background. The mod knows better, and hears it first.
        if session.needs_you.is_none() && crate::mod_says(data, &session.session).as_deref() == Some("idle") {
            session.busy = Some(false);
        }
        // Written by the first mod that asks for something new while a turn runs.
        session.joins = session.can_send
            && std::fs::read(crate::signal(data, &session.session, "alive"))
                .is_ok_and(|says| says.starts_with(b"joins"));
        session.blocked = match session.can_send {
            true => None,
            false => Some(no_plugin(own)),
        };
    }
    found
}

/// Many others open a dialog in the terminal, or change what the agent may do.
pub(crate) const BUILT_IN: [&str; 6] = ["compact", "code-review", "review", "security-review", "simplify", "init"];

/// The mod wrote it down from Claude Code's own list. An older one writes none, and cannot run any.
pub fn claude_commands(data: &Path, session: &str) -> Vec<crate::Command> {
    if crate::plugin_alive(data, session) { noted(&crate::signal(data, session, "commands")) } else { Vec::new() }
}

/// None of a file that is only half there.
fn noted(file: &Path) -> Vec<crate::Command> {
    let listed: Vec<Value> =
        std::fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let offered = |row: &&Value| match row["name"].as_str() {
        Some(name) => !name.starts_with('_') && (row["source"] != "builtin" || BUILT_IN.contains(&name)),
        None => false,
    };
    let command = |row: &Value| {
        Some(crate::Command {
            name: row["name"].as_str()?.into(),
            about: row["description"].as_str().unwrap_or_default().into(),
        })
    };
    listed.iter().filter(offered).filter_map(command).collect()
}

/// In the form of the mod.
pub(crate) fn note_commands(data: &Path, session: &str, listed: &Value) -> Res<()> {
    let words = |text: &Value| clean(text.as_str().unwrap_or_default()).to_string();
    let row = |one: &Value| {
        let source = if one["builtin"] == true { "builtin" } else { "user" };
        json!({ "name": words(&one["name"]), "description": words(&one["description"]), "source": source })
    };
    let rows: Vec<Value> = listed.as_array().into_iter().flatten().map(row).collect();
    let (file, new) = (crate::signal(data, session, "commands"), crate::signal(data, session, "commands-new"));
    std::fs::create_dir_all(data.join("claude"))?;
    std::fs::write(&new, json!(rows).to_string())?;
    Ok(std::fs::rename(new, file)?)
}

/// The last ones of the folder, or else of any. Only remembered, because asking Claude Code without a session would
/// start the hooks and plugins of the person.
/// `account` first, when it is named: None in it is the usual one.
pub(crate) fn last_commands(
    store: &Store,
    data: &Path,
    folder: &Path,
    account: Option<Own>,
) -> Res<Vec<crate::Command>> {
    // A worktree has what its project has.
    let main = worktree::of(folder).and_then(|tree| {
        let rest = folder.strip_prefix(&tree.root).ok()?;
        Some(tree.main?.components().chain(rest.components()).collect::<PathBuf>())
    });
    let main = main.as_deref().unwrap_or(folder);
    let mut stmt = store.conn.prepare_cached("SELECT session FROM source WHERE cwd IN (?1, ?2)")?;
    let here = stmt
        .query_map([folder.to_string_lossy(), main.to_string_lossy()], |r| r.get(0))?
        .collect::<Result<HashSet<String>, _>>()?;
    let mut path = store.conn.prepare_cached("SELECT path FROM source WHERE session = ?1 LIMIT 1")?;
    let mut other = |session: &str| {
        let Some(account) = account else { return false };
        let path: Option<String> = path.query_row([session], |r| r.get(0)).ok();
        let of = path.map(|path| agentmind::accounts::of(data, Path::new(&path)).ok().flatten().map(|one| one.folder));
        of.is_none_or(|of| of.as_deref() != account)
    };
    let files = std::fs::read_dir(data.join("claude")).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .filter_map(|file| {
            let session = file.file_name().to_str()?.strip_suffix(".commands")?.to_string();
            // The file itself, see `signs`.
            let at = Reverse(file.path().symlink_metadata().ok()?.modified().ok()?);
            Some((other(&session), !here.contains(&session), at, file.path()))
        })
        .collect();
    files.sort();
    Ok(files.iter().map(|(.., file)| noted(file)).find(|list| !list.is_empty()).unwrap_or_default())
}

/// The process that has the session open does the writing, so there is never a second writer.
// shortcut: other users of this computer can see the text in the process list for a moment, switch to
// the app server's thread/queue/add when it is no longer experimental.
pub fn send(own: Own, session: &LiveSession, text: &str) -> Res<()> {
    // One argument, so text that starts with a dash is not read as an option.
    let args = ["queue", "--thread", &session.session, &format!("--message={text}")];
    run_as(Agent::Codex, own, &args, SLOW)?.checked()?;
    Ok(())
}

type Last<T> = Mutex<Option<(Instant, T)>>;
/// Its own lock for each agent, because one may take long to answer.
static STATES: Mutex<BTreeMap<&str, Arc<Last<AgentState>>>> = Mutex::new(BTreeMap::new());

/// `restart` says that an open session cannot take follow-ups. Takes up to 10 seconds, so the answer is kept for a
/// moment: a window that comes to the front asks each time.
pub fn agent(agent: Agent, restart: bool) -> AgentState {
    let last = STATES.lock().unwrap_or_else(|e| e.into_inner()).entry(agent.name()).or_default().clone();
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_none_or(|(at, _)| at.elapsed() > KEPT) {
        #[cfg(unix)]
        if matches!(last.take(), Some((_, AgentState::NotFound))) {
            // It may have been installed since, into a folder that the shell only names now.
            SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(at, _)| at.elapsed() > KEPT);
        }
        *last = None;
        forget_versions(agent);
        let state = ask_agent(agent).unwrap_or_else(|e| {
            if matches!(e, Error::NoCommand(_)) { AgentState::NotFound } else { AgentState::Failed(e.to_string()) }
        });
        *last = Some((Instant::now(), state));
    }
    match last.as_ref().expect("it was just set").1.clone() {
        AgentState::Found { version, follow_ups: FollowUps::Ready } if restart => {
            AgentState::Found { version, follow_ups: FollowUps::RestartNeeded }
        }
        state => state,
    }
}

/// The add-on has to be in each account.
pub fn agent_with_accounts(data: &Path, agent: Agent, restart: bool) -> AgentState {
    let added = if agent == Agent::Claude { owns(data, agent) } else { Vec::new() };
    // All at once: Claude Code takes about a second to list the add-ons of one account.
    let (state, lacks) = std::thread::scope(|scope| {
        let asked: Vec<_> = added.iter().flatten().map(|own| scope.spawn(|| add_on_of(Some(own)))).collect();
        let state = self::agent(agent, restart);
        let known = asked.into_iter().filter_map(|asked| asked.join().ok()?.ok());
        (state, known.filter(|is| *is != FollowUps::Ready).collect::<Vec<_>>())
    });
    match (state, lacks.first()) {
        (AgentState::Found { version, follow_ups: FollowUps::Ready | FollowUps::RestartNeeded }, Some(lacks)) => {
            AgentState::Found { version, follow_ups: *lacks }
        }
        (state, _) => state,
    }
}

/// Whether the program of an agent is here. Kept for some minutes: every look at a missing one asks the person's shell.
pub fn is_here(agent: Agent) -> bool {
    static LAST: Mutex<BTreeMap<&str, (Instant, bool)>> = Mutex::new(BTreeMap::new());
    if let Some((at, here)) = held(&LAST).get(agent.name())
        && at.elapsed() < Duration::from_secs(5 * 60)
    {
        return *here;
    }
    let here = self::agent(agent, false) != AgentState::NotFound;
    held(&LAST).insert(agent.name(), (Instant::now(), here));
    here
}

fn ask_agent(agent: Agent) -> Res<AgentState> {
    // The programs of some have another name: `kiro` and `cursor` open an editor.
    let printed = acp::version(agent).unwrap_or_else(|| run(agent.name(), &["--version"], None, QUICK)?.checked())?;
    let version = version_in(&printed).unwrap_or_default();
    let follow_ups = match agent {
        // Such a Claude Code does not load the mod, or loads it and never says when the session is idle.
        Agent::Claude if older(&version, CLAUDE_NEEDED) => FollowUps::UpdateNeeded,
        Agent::Claude => claude_mod(None)?,
        // They need no preparation. Which of their sessions take follow-ups is known for each session.
        _ => FollowUps::Ready,
    };
    Ok(AgentState::Found { version, follow_ups })
}

pub(crate) fn version_in(printed: &str) -> Option<String> {
    let version = printed
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()));
    Some(version?.trim_end_matches(['.', ',']).to_string())
}

/// What the program said when it was last asked. Asks nobody, so it can be said in any sentence.
pub fn known_version(agent: Agent) -> Option<String> {
    let last = STATES.lock().unwrap_or_else(|e| e.into_inner()).get(agent.name())?.clone();
    let last = last.lock().unwrap_or_else(|e| e.into_inner());
    match &last.as_ref()?.1 {
        AgentState::Found { version, .. } if !version.is_empty() => Some(version.clone()),
        _ => None,
    }
}

/// False when one of the two cannot be read.
pub fn older(version: &str, needed: &str) -> bool {
    let parts = |version: &str| {
        version.split('-').next()?.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()
    };
    parts(version).zip(parts(needed)).is_some_and(|(version, needed)| version < needed)
}

pub const OPENCODE_OFF: &str = "OpenCode's background server does not start. Open OpenCode, then try again.";

/// Lists the sessions of one account.
pub(crate) fn claude_rows(own: Own, extra: &[&str]) -> Res<Vec<Value>> {
    let output = claude(own, &[&["agents", "--json"], extra].concat(), QUICK)?;
    if let Some(why) = crate::claude::refused(&output.err).filter(|_| !output.ok) {
        return Err(why.into());
    }
    Ok(serde_json::from_str(&output.checked()?)?)
}

fn claude_session(row: &Value, own: Own) -> Option<LiveSession> {
    let pid = row["pid"].as_u64()?; // Without a pid it is a background session that is not running.
    crate::claude::note_job(
        row["sessionId"].as_str()?,
        (row["kind"] == "background").then(|| (pid, own.map(Into::into))),
    );
    Some(LiveSession {
        agent: Agent::Claude,
        session: row["sessionId"].as_str()?.into(),
        cwd: row["cwd"].as_str().unwrap_or_default().into(),
        busy: works(row),
        started_at: row["startedAt"].as_i64().map(|ms| ms / 1000),
        needs_you: needs_you(row),
        can_send: false,
        blocked: Some(Blocked::InstallPlugin),
        joins: false,
    })
}

pub(crate) fn works(row: &Value) -> Option<bool> {
    match (row["state"].as_str(), row["status"].as_str()) {
        (Some("working"), _) | (_, Some("busy" | "waiting")) => Some(true),
        (_, Some("idle")) => Some(false),
        _ => None,
    }
}

/// `waitingFor` names an open prompt. Without it, `blocked` still means the user has to act.
fn needs_you(row: &Value) -> Option<String> {
    Some(match row["waitingFor"].as_str() {
        Some("permission prompt") => "It needs your permission to continue.".into(),
        Some("input needed") => "It asked you a question.".into(),
        Some("sandbox request") => "It needs your permission to leave the sandbox.".into(),
        Some("worker request") => "One of its helper agents needs your answer.".into(),
        Some("goal proposal") => "It proposed a goal for you to approve.".into(),
        Some("dialog open") => "A dialog is open and waits for your answer.".into(),
        Some(other) => format!("It is waiting for you: {other}."),
        None if row["status"] == "waiting" || row["state"] == "blocked" => {
            "It needs you before it can continue.".into()
        }
        None => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::add_on::mod_in;
    use super::run::shim_target;
    use super::*;

    /// Else `move_mod` would add it again at each start, or never.
    #[test]
    fn the_mod_has_the_version_of_agentmind() {
        let manifest: Value = serde_json::from_str(include_str!("../claude-mod/.claude-plugin/plugin.json")).unwrap();
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn the_mod_is_on_off_or_missing() {
        assert_eq!(mod_in(r#"[{"id":"agentmind@agentmind","enabled":true}]"#).unwrap(), FollowUps::Ready);
        assert_eq!(mod_in(r#"[{"id":"agentmind@agentmind","enabled":false}]"#).unwrap(), FollowUps::ModOff);
        assert_eq!(mod_in(r#"[{"id":"another@one","enabled":true}]"#).unwrap(), FollowUps::ModMissing);
        assert!(mod_in("not a list").is_err());
    }

    #[test]
    fn claude_listing_keeps_running_sessions_and_reads_busy() {
        let rows: Vec<Value> = serde_json::from_str(
            r#"[{"pid":1,"sessionId":"a","cwd":"/w","kind":"interactive","status":"idle","startedAt":1798091000500},
                {"pid":2,"sessionId":"b","cwd":"/w","kind":"interactive","status":"busy"},
                {"pid":3,"sessionId":"c","cwd":"/w","kind":"interactive","status":"waiting","waitingFor":"permission prompt"},
                {"pid":4,"sessionId":"d","cwd":"/w","kind":"background","state":"working","status":"idle"},
                {"pid":5,"sessionId":"e","cwd":"/w","kind":"interactive"},
                {"sessionId":"f","cwd":"/w","kind":"background","state":"blocked"}]"#,
        )
        .unwrap();
        let got: Vec<_> =
            rows.iter().filter_map(|row| claude_session(row, None)).map(|s| (s.session, s.busy, s.can_send)).collect();
        let want = [("a", Some(false)), ("b", Some(true)), ("c", Some(true)), ("d", Some(true)), ("e", None)];
        assert_eq!(got, want.map(|(id, busy)| (id.to_string(), busy, false)));
        assert_eq!(claude_session(&rows[0], None).unwrap().started_at, Some(1798091000));
        assert_eq!(needs_you(&rows[2]).unwrap(), "It needs your permission to continue.");
        assert_eq!(needs_you(&rows[0]), None);
        let hidden =
            r#"{"pid":6,"sessionId":"1a2b3c4d-0000-4000-8000-000000000000","kind":"background","id":"1a2b3c4d"}"#;
        let hidden = claude_session(&serde_json::from_str(hidden).unwrap(), None).unwrap();
        assert_eq!(crate::claude::attach(&hidden.session).as_deref(), Some("claude attach 1a2b3c4d"));
        assert_eq!(crate::claude::attach("c"), None);
    }

    #[test]
    fn a_claude_code_that_is_too_old_is_noticed() {
        for old in ["2.1.332", "2.1.99", "2.0.400", "1.9.999", "2.1.332-beta.1"] {
            assert!(older(old, CLAUDE_NEEDED), "{old}");
        }
        for new in ["2.1.333", "2.1.1000", "2.2.0-beta.1", "3.0.0", "", "what?"] {
            assert!(!older(new, CLAUDE_NEEDED), "{new}");
        }
        assert!(
            include_str!("../claude-mod/.claude-plugin/plugin.json")
                .contains(&format!(r#""claude-code": ">={CLAUDE_NEEDED}""#))
        );
        assert!(
            include_str!("../claude-mod/README.md").contains(&format!("needs Claude Code {CLAUDE_NEEDED} or later"))
        );
    }

    /// What Codex 0.146.1 answers to `codex queue --thread <id> --message=<text>`, with exit code 2 (issue 143).
    const OLD_CODEX_SAYS: &str = "error: unexpected argument '--thread' found\n\n  tip: to pass '--thread' as a value, use '-- --thread'\n\nUsage: codex [OPTIONS] [PROMPT]\n       codex [OPTIONS] <COMMAND> [ARGS]\n\nFor more information, try '--help'.\n";

    /// Whatever the PATH holds, a test never reaches the person's own agents.
    #[test]
    fn no_test_starts_an_agent() {
        for program in ["claude", "codex", "kiro-cli"] {
            let refused = launch(program, &|_| Ok(())).unwrap_err();
            assert!(matches!(refused, Error::NoCommand(_)), "{program}");
        }
    }

    #[test]
    fn an_unknown_argument_is_said_plainly() {
        let said = |program: &str, err: &str| {
            let output = Output { program: program.into(), ok: false, out: String::new(), err: err.into() };
            output.checked().unwrap_err().to_string()
        };
        let old = said("codex", OLD_CODEX_SAYS);
        assert!(old.starts_with("Codex") && old.ends_with(" does not know this yet. Update it."), "{old}");
        assert!(said("opencode", "error: unknown option '--made-up'").starts_with("OpenCode"));
        assert!(said("cursor-agent", "error: unknown command 'made-up'").starts_with("Cursor"));
        assert_eq!(said("codex", "Not signed in"), "codex refused: Not signed in", "what is no usage error stays");
        for agent in Agent::ALL {
            let program = crate::acp::program(agent).unwrap_or(agent.name());
            assert_eq!(said(program, " \n"), format!("{} stopped without a reason.", agent.title()), "{program}");
        }
    }

    /// Stand-ins that answer like Codex: an old one first on the PATH and a new one after it.
    #[cfg(unix)]
    #[test]
    fn the_newest_codex_is_taken_and_an_old_one_alone_cannot_queue() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("agentmind-two-codex-{}", std::process::id()));
        let codex = |folder: &str, version: &str| {
            let file = root.join(folder).join("codex");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let script = format!(
                "#!/bin/sh\n[ \"$1\" = --version ] && echo 'codex-cli {version}' && exit 0\nprintf %s \"$OLD\" >&2\nexit 2\n"
            );
            std::fs::write(&file, script).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        };
        let (old, new) = (codex("npm", "0.146.1"), codex("installer", "0.180.0"));
        assert_eq!(run::newest(&[old.clone(), new.clone()]), Some(new.clone()));
        assert_eq!(run::newest(&[new.clone(), old.clone()]), Some(new));
        assert_eq!(run::newest(std::slice::from_ref(&old)), Some(old.clone()));
        let found = |version: &str| AgentState::Found { version: version.into(), follow_ups: FollowUps::Ready };
        assert!(!crate::codex::queues(found("0.146.1")));
        assert!(crate::codex::queues(found("0.149.0")) && crate::codex::queues(AgentState::NotFound));
        // It answers like the real one when it is asked anyway.
        let asked =
            std::process::Command::new(&old).args(["queue", "--thread", "a"]).env("OLD", OLD_CODEX_SAYS).output();
        assert_eq!(asked.unwrap().status.code(), Some(2));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Stand-ins for the version and the login shell: the one answers, the other sleeps longer than the limit.
    #[cfg(unix)]
    fn stand_in(name: &str, body: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("agentmind-slow-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(dir.with_extension("asked"));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        std::fs::write(&file, format!("#!/bin/sh\necho x >> '{}'\n{body}\n", dir.with_extension("asked").display()))
            .unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, file)
    }

    #[cfg(unix)]
    static SLOW: Mutex<()> = Mutex::new(());

    #[cfg(unix)]
    #[test]
    fn a_version_is_remembered_and_a_missing_answer_only_for_a_while() {
        let _one = SLOW.lock().unwrap_or_else(|e| e.into_inner());
        // `start` asks the login shell for its PATH: a made-up answer stands in.
        *SHELL_PATH.lock().unwrap() = Some((Instant::now(), String::new()));
        let (dir, quick) = stand_in("quick", "echo 'tool 1.2.3'");
        let asked =
            |dir: &Path| std::fs::read_to_string(dir.with_extension("asked")).unwrap_or_default().lines().count();
        let long = Duration::from_secs(60);
        // Long for one that answers, short for one that hangs.
        let (limit, short) = (Duration::from_secs(10), Duration::from_millis(400));
        assert_eq!(run::version_within(&quick, limit, long).as_deref(), Some("1.2.3"));
        assert_eq!(run::version_within(&quick, limit, Duration::ZERO).as_deref(), Some("1.2.3"));
        assert_eq!(asked(&dir), 1, "an answer is asked once");

        let (slow, hangs) = stand_in("hangs", "sleep 5");
        assert_eq!(run::version_within(&hangs, short, long), None);
        let again = Instant::now();
        assert_eq!(run::version_within(&hangs, short, long), None);
        assert!(
            again.elapsed() < Duration::from_millis(200) && asked(&slow) == 1,
            "no answer is not asked again at once"
        );
        assert_eq!(run::version_within(&hangs, short, Duration::ZERO), None);
        assert_eq!(asked(&slow), 2, "and is asked again after a while");
        *SHELL_PATH.lock().unwrap() = None;
        for dir in [dir, slow] {
            let _ = std::fs::remove_file(dir.with_extension("asked"));
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_login_shell_is_waited_for_once() {
        let _one = SLOW.lock().unwrap_or_else(|e| e.into_inner());
        *SHELL_PATH.lock().unwrap() = None;
        let (dir, shell) = stand_in("shell", "sleep 5");
        let shell = shell.to_string_lossy().to_string();
        let limit = Duration::from_millis(300);
        let first = run::shell_path_of(&shell, limit);
        assert_eq!(first.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        let again = Instant::now();
        assert_eq!(run::shell_path_of(&shell, limit).unwrap(), "");
        assert!(again.elapsed() < limit);
        *SHELL_PATH.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_test_finds_no_copy_of_any_agent() {
        // `version_of` starts the file itself, which `launch` would not let it.
        assert!(Agent::ALL.into_iter().all(|agent| programs(agent) == Programs::default()));
    }

    #[test]
    fn programs_are_looked_for_where_their_installers_put_them() {
        let var = |name: &str| Some(std::ffi::OsString::from(format!("made-up-{name}")));
        let found = run::installed(&var, Agent::Codex);
        assert_eq!(found[0], PathBuf::from("made-up-CODEX_INSTALL_DIR"));
        let kiro = run::installed(&var, Agent::Kiro);
        #[cfg(windows)]
        {
            let local = PathBuf::from(r"made-up-LOCALAPPDATA\Programs\OpenAI\Codex\bin");
            assert_eq!(found[1..], [local, PathBuf::from(r"made-up-APPDATA\npm")]);
            assert_eq!(kiro, [PathBuf::from(r"made-up-LOCALAPPDATA\Kiro-Cli"), PathBuf::from(r"made-up-APPDATA\npm")]);
        }
        #[cfg(unix)]
        {
            assert_eq!(found[1..], [PathBuf::from("made-up-HOME/.local/bin")]);
            assert_eq!(kiro, [PathBuf::from("made-up-HOME/.local/bin")]);
        }
        let agents = ["kiro-cli", "claude", "kiro"].map(run::agent_of);
        assert_eq!(agents, [Some(Agent::Kiro), Some(Agent::Claude), None], "never a program that opens an editor");
    }

    #[test]
    fn a_script_made_by_npm_names_what_it_starts() {
        let npm = r#"IF EXIST "%dp0%\node.exe" ( SET "_prog=%dp0%\node.exe" ) ELSE ( SET "_prog=node" )
endLocal & "%_prog%"  "%dp0%\node_modules\@openai\codex\bin\codex.js" %*"#;
        assert_eq!(shim_target(npm), Some(r"node_modules\@openai\codex\bin\codex.js"));
        let pnpm = r#"@IF EXIST "%~dp0\node.exe" ( "%~dp0\node.exe" "%~dp0\5\codex.js" %* ) ELSE ( node "%~dp0\5\codex.js" %* )"#;
        assert_eq!(shim_target(pnpm), Some(r"5\codex.js"));
        assert_eq!(shim_target(r#"@"%~dp0\..\codex.cmd" %*"#), None);
    }
}
