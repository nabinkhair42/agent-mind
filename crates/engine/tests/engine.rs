//! The whole engine, with stand-in agents and made-up transcripts.

#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind::store::{Store, put_edge, put_node};
use agentmind::turns;
use agentmind_engine::app::{
    AgentState, App, Blocked, Choice, Command as Run, Compare, FollowUps, GONE, HERE, Link, Past, THIS_COMPUTER, Way,
};
use agentmind_engine::graph::{Agent, Page, Paused, Place, Rights, Session, State, SubAgentState};
use agentmind_engine::live::Doing;
use agentmind_engine::{Folders, Network};
use iroh::address_lookup::{
    AddressLookup, AddressLookupBuilder, AddressLookupBuilderError, EndpointData, EndpointInfo, MemoryLookup,
};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, EndpointId, RelayMode};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const CLAUDE: &str = r#"#!/bin/sh
[ ! -e "$FAKE/hang" ] || exec sleep 60
case "$1" in
--version) echo '2.1.352 (Claude Code)' ;;
plugin) echo '[{"id":"agentmind@agentmind","enabled":true}]' ;;
agents) cat "$FAKE/claude-agents" ;;
esac
"#;

/// It answers each message at once, and writes that down. The size of what it got keeps the times apart.
const CODEX: &str = r#"#!/bin/sh
write_down() {
  text=$(printf %s "$2" | sed 's/["\\]/\\&/g' | awk '{ printf "%s%s", (NR > 1 ? "\\n" : ""), $0 }')
  at=$(date -u +%Y-%m-%dT%H:%M:%S).$(printf %09d $(wc -c < "$FAKE/codex-got"))Z
  for file in "$FAKE"/*codex/sessions/2026/01/02/rollout-*"$1.jsonl"; do
    {
      printf '{"type":"event_msg","timestamp":"%s","payload":{"type":"task_started"}}\n' "$at"
      printf '{"type":"response_item","timestamp":"%s","payload":{"type":"message","role":"user","content":[{"text":"%s"}]}}\n' "$at" "$text"
      [ -z "$3" ] || {
        printf '{"type":"response_item","timestamp":"%s","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"**Counting apples**\\n\\nI look."}]}}\n' "$at"
        sleep 2
        printf '{"type":"response_item","timestamp":"%s","payload":{"type":"message","role":"assistant","content":[{"text":"Three apples."}]}}\n' "$at"
      }
      printf '{"type":"event_msg","timestamp":"%s","payload":{"type":"task_complete"}}\n' "$at"
    } >> "$file"
  done
}
case " $* " in *" fork "*)
  cat > "$FAKE/codex-asked"
  echo '{"type":"item.completed","item":{"type":"agent_message","text":"It is about password=zebrafish1"}}'
  exit ;;
esac
[ "$1" != --version ] || { echo 'codex-cli 0.178.0'; exit; }
[ ! -e "$FAKE/refuse" ] || { echo "made-up reason" >&2; exit 1; }
case "$1" in
login) ;;
exec)
  id=44444444-4444-4444-4444-444444444444
  cat > "$FAKE/codex-task"
  pwd > "$FAKE/codex-in"
  [ "$2" != resume ] || id=$4
  echo "{\"type\":\"thread.started\",\"thread_id\":\"$id\"}"
  [ "$2" != resume ] || write_down "$id" "$(cat "$FAKE/codex-task")" slowly ;;
*) printf '%s|' "$@" >> "$FAKE/codex-got"; write_down "$3" "${4#--message=}" ;;
esac
"#;

/// Its transcript says whether it works once it had a turn.
fn is_open(session: &Session) -> bool {
    matches!(session.state, State::Open | State::Ready)
}

type Find<'a> = &'a dyn Fn(&str) -> Option<Arc<Session>>;

const ASKS: &str = "11111111-1111-1111-1111-111111111111";
const OPEN: &str = "22222222-2222-2222-2222-222222222222";
/// Numbered by time, as Codex does.
const THEIRS: &str = "33333333-3333-7333-8333-333333333333";

/// Stands in for the internet: computers find each other here, and connect only inside this one.
#[derive(Clone, Default, Debug)]
struct Lookup(MemoryLookup);

#[derive(Debug)]
struct Entry(MemoryLookup, EndpointId);

impl AddressLookupBuilder for Lookup {
    fn into_address_lookup(self, endpoint: &Endpoint) -> Result<impl AddressLookup, AddressLookupBuilderError> {
        Ok(Entry(self.0, endpoint.id()))
    }
}

impl AddressLookup for Entry {
    fn publish(&self, data: &EndpointData) {
        self.0.set_endpoint_info(EndpointInfo::from_parts(self.1, data.clone()));
    }
}

fn local() -> Network {
    let lookup = Lookup::default();
    Arc::new(move |port| {
        let builder = Endpoint::builder(presets::Minimal)
            .portmapper_config(PortmapperConfig::Disabled)
            .address_lookup(lookup.0.clone())
            .address_lookup(lookup.clone())
            .clear_ip_transports()
            .bind_addr(("127.0.0.1", port))
            .unwrap();
        (builder, RelayMode::Disabled)
    })
}

/// The window works like this: it reads again whenever the engine says that something changed.
fn wait_for(app: &App, changes: &Receiver<()>, limit: u64, right: &dyn Fn(Find) -> bool) {
    let begun = Instant::now();
    loop {
        let all = app.overview().unwrap().sessions;
        if right(&|id: &str| all.iter().find(|s| s.id == format!("session:{id}")).cloned()) {
            return;
        }
        assert!(begun.elapsed() < Duration::from_secs(limit), "{all:#?}");
        let _ = changes.recv_timeout(Duration::from_secs(1));
    }
}

fn until_true(limit: u64, right: &dyn Fn() -> bool) -> bool {
    let begun = Instant::now();
    while !right() {
        if begun.elapsed() > Duration::from_secs(limit) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

// One test, because it changes this process's environment.
#[test]
fn sessions_here_and_on_another_computer_take_follow_ups() {
    let root = std::env::temp_dir().join(format!("agentmind-engine-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let folders = Folders {
        data: root.join("data"),
        claude: root.join("claude"),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        ..Default::default()
    };
    let (bin, shop, day) = (root.join("bin"), root.join("shop"), folders.codex.join("sessions/2026/01/02"));
    let (locks, project) = (folders.codex.join("thread-writer-locks"), folders.claude.join("projects/shop"));
    for dir in [&bin, &shop, &day, &locks, &project, &folders.data, &folders.opencode] {
        fs::create_dir_all(dir).unwrap();
    }
    // The stand-in shell keeps a missing program from leading to a real agent.
    let shell = format!("#!/bin/sh\nprintf '\\n%s' '{}:/usr/bin:/bin'\n", bin.display());
    let opencode = "#!/bin/sh\n[ \"$1\" = --version ] && echo 2.6.4\n";
    for (name, script) in [("claude", CLAUDE), ("codex", CODEX), ("opencode", opencode), ("shell", &shell)] {
        fs::write(bin.join(name), script).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        std::env::set_var("FAKE", &root);
        for var in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "AGENTMIND_HOME",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "COPILOT_HOME",
            "KIRO_HOME",
            "GROK_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            std::env::set_var(var, root.join("home"));
        }
        std::env::set_var("SHELL", bin.join("shell"));
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    }
    for args in ["init -q", "-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q --allow-empty -m start"] {
        assert!(Command::new("git").args(args.split(' ')).current_dir(&shop).status().unwrap().success());
    }
    fs::write(shop.join("cart.rs"), "let cents = 0;\n").unwrap();

    let cwd = shop.to_str().unwrap();
    fs::write(
        project.join(format!("{ASKS}.jsonl")),
        format!(
            r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"{cwd}","message":{{"content":"Add coupons with password=zebrafish1"}}}}
{{"type":"assistant","timestamp":"2026-01-02T03:05:05Z","requestId":"r","message":{{"id":"m","model":"claude-opus-5-5","usage":{{"input_tokens":4,"cache_read_input_tokens":80,"output_tokens":6}},"content":[{{"type":"tool_use","id":"e","name":"Edit","input":{{"file_path":"{cwd}/cart.rs"}}}}]}}}}
"#
        ),
    )
    .unwrap();
    // Two agents of that session. The first waits for a tool, and the second, which it started, has ended.
    let agents = project.join(ASKS).join("subagents");
    let agents_dir = agents.clone();
    fs::create_dir_all(&agents).unwrap();
    let prompt = |text: &str| {
        format!(
            r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"{cwd}","message":{{"content":"{text}"}}}}"#
        )
    };
    let edit = format!(r#"{{"type":"tool_use","id":"e","name":"Edit","input":{{"file_path":"{cwd}/cart.rs"}}}}"#);
    let edit = format!(r#"{{"type":"assistant","timestamp":"2026-01-02T03:04:06Z","message":{{"content":[{edit}]}}}}"#);
    fs::write(agents.join("agent-a1.jsonl"), format!("{}\n{edit}\n", prompt("Round once, password=zebrafish1")))
        .unwrap();
    fs::write(agents.join("agent-a1.meta.json"), r#"{"agentType":"Explore","description":"Fix the rounding"}"#)
        .unwrap();
    fs::write(agents.join("agent-a2.jsonl"), prompt("Test it") + "\n").unwrap();
    fs::write(
        agents.join("agent-a2.meta.json"),
        r#"{"description":"Test the rounding","parentAgentId":"a1","finished":true}"#,
    )
    .unwrap();
    let rollout = day.join(format!("rollout-2026-01-02T03-04-05-{OPEN}.jsonl"));
    let said = |time: &str, text: &str| {
        let content = format!(r#"[{{"text":"{text}"}}]"#);
        format!(
            r#"{{"type":"response_item","timestamp":"2026-01-02T{time}Z","payload":{{"type":"message","role":"user","content":{content}}}}}"#
        ) + "\n"
    };
    let meta = format!(r#"{{"type":"session_meta","payload":{{"cwd":"{cwd}","source":"cli"}}}}"#);
    fs::write(&rollout, format!("{meta}\n{}", said("03:04:05", "Fix the login"))).unwrap();
    let lock = fs::File::create(locks.join(format!("{OPEN}.lock"))).unwrap();
    lock.lock().unwrap();
    let asking = format!(
        r#"[{{"pid":1,"sessionId":"{ASKS}","cwd":"{cwd}","startedAt":1000,"status":"waiting","waitingFor":"input needed"}}]"#
    );
    fs::write(root.join("claude-agents"), asking).unwrap();
    // It comes first and cannot be read.
    let broken = project.join("00000000-0000-0000-0000-000000000000.jsonl");
    fs::write(&broken, "x").unwrap();
    fs::set_permissions(&broken, fs::Permissions::from_mode(0o000)).unwrap();

    // OpenCode's sessions are read one by one, and the first of these cannot be.
    let theirs = rusqlite::Connection::open(folders.opencode.join("opencode.db")).unwrap();
    theirs
        .execute_batch(&format!(
            r#"CREATE TABLE session_v2(id, parent_id, directory, title, time_created, time_updated);
               CREATE TABLE session_message(id, session_id, type, seq, time_created, time_updated, data);
               CREATE TABLE session_part(message_id, session_id, ordinal, type, time_updated, data);
               INSERT INTO session_v2 VALUES (1, 2, 3, 4, 5, 6), ('ses_made_up', NULL, '{cwd}', 'Expiry', 1, 1767323045000);
               INSERT INTO session_message VALUES ('m', 'ses_made_up', 'user', 1, 1767323045000, 1767323045000, '{{"text":"Add expiry dates"}}');"#
        ))
        .unwrap();
    drop(theirs);

    let network = local();
    let app = App::open_on(folders.clone(), network.clone()).unwrap();
    assert!(App::open(folders.clone()).is_err_and(|e| e.contains("already running")));
    let (changed, changes) = channel();
    app.start(move || changed.send(()).unwrap_or_default());

    let until = |limit: u64, right: &dyn Fn(Find) -> bool| wait_for(&app, &changes, limit, right);
    until(10, &|find| {
        find(ASKS).is_some_and(|s| s.needs_you.as_deref() == Some("It asked you a question.") && s.agents_working == 1)
            && find(OPEN).is_some_and(|s| s.state == State::Open && s.blocked.is_none())
            && find("ses_made_up")
                .is_some_and(|s| s.state == State::Finished && s.goes_on && s.latest.line == "Add expiry dates")
    });
    let claude = AgentState::Found { version: "2.1.352".into(), follow_ups: FollowUps::RestartNeeded };
    assert_eq!(app.agent(Agent::Claude), claude, "its open session has not loaded the mod");
    let (asks, open) = (format!("session:{ASKS}"), format!("session:{OPEN}"));
    let messages = app.messages(&asks, Place::Latest).unwrap().messages;
    assert_eq!(messages[0].body, "Add coupons with password=[secret removed: password]");
    let agents = |app: &App, session: &str| -> Vec<_> {
        let agents = app.sub_agents(session).unwrap();
        agents.agents.into_iter().map(|a| (a.id, a.task, a.role, a.state, a.parent, a.files)).collect()
    };
    let listed = |owner: &str, state| {
        let id = |n: u8| format!("subagent:{owner}{ASKS}/agent-a{n}");
        let lead = (id(1), "Fix the rounding".into(), "Explore".into(), state, None, 1);
        [lead, (id(2), "Test the rounding".into(), String::new(), SubAgentState::Finished, Some(id(1)), 0)]
    };
    // Each sub-agent is a file of its own, and the second can be read a moment later.
    assert!(until_true(10, &|| agents(&app, &asks).len() == 2));
    assert_eq!(agents(&app, &asks), listed("", SubAgentState::Working));
    let words = |app: &App, agent: &str| {
        app.messages(agent, Place::Latest).unwrap().messages.into_iter().map(|m| m.body).collect::<Vec<_>>()
    };
    assert_eq!(
        words(&app, &listed("", SubAgentState::Working)[0].0),
        ["Round once, password=[secret removed: password]"]
    );
    let files = app.changed_files(&asks, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    assert!(app.diffs(&asks, &Compare::Session, &files).unwrap()[0].as_ref().unwrap().text.contains("+let cents = 0;"));
    assert_eq!(app.size(&asks).unwrap().added, 1);
    let usage = app.detail(&asks).unwrap().usage.unwrap();
    assert_eq!((usage.total.total(), usage.window.unwrap().used, app.detail(&open).unwrap().usage), (90, 90, None));
    let (used, computers) = app.usage(Past::Days(100_000)).unwrap();
    let shares: Vec<_> = used
        .sums(None, None)
        .agents
        .into_iter()
        .map(|(agent, spent, sessions)| (agent, spent.tokens, sessions))
        .collect();
    assert_eq!((shares, computers), (vec![("claude".into(), usage.total, 1)], vec![(0, THIS_COMPUTER.into())]));
    assert_eq!(app.usage(Past::Hours(24)).unwrap().0.sums(None, None).total.tokens.total(), 0, "that was not today");
    assert!(app.changed_files("session:unknown", &Compare::Session).is_err());

    // It is committed and pushed, so the default branch has all of it.
    let git = |args: &str| {
        let out = Command::new("git").args(args.split(' ')).current_dir(&shop).output().unwrap();
        assert!(out.status.success(), "git {args}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git("add cart.rs");
    git("-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q -m cents");
    git("update-ref refs/remotes/origin/main HEAD");
    let mut store = Store::open(&folders.data.join("graph.db")).unwrap();
    let tx = store.conn.transaction().unwrap();
    put_node(
        &tx,
        "commit:local/shop:1",
        "commit",
        &format!("{} cents", git("rev-parse --short=7 HEAD")),
        "",
        "2026-01-02T03:05:06Z",
    )
    .unwrap();
    put_edge(&tx, &asks, "committed", "commit:local/shop:1", "2026-01-02T03:05:06Z").unwrap();
    tx.commit().unwrap();
    drop(store);
    assert!(app.changed_files(&asks, &Compare::Branch).unwrap().is_empty());
    let files = app.changed_files(&asks, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    assert!(app.diffs(&asks, &Compare::Session, &files).unwrap()[0].as_ref().unwrap().text.contains("+let cents = 0;"));

    // An agent that does not answer holds up neither the other one nor the reader.
    fs::write(root.join("hang"), "").unwrap();
    fs::write(&rollout, fs::read_to_string(&rollout).unwrap() + &said("03:06:05", "And the logout")).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.latest.line == "And the logout"));
    app.send(&open, "use password=zebrafish1", &Choice::default()).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.queued == 0));
    assert_eq!(
        fs::read_to_string(root.join("codex-got")).unwrap(),
        format!("queue|--thread|{OPEN}|--message=use password=zebrafish1|")
    );

    fs::write(root.join("refuse"), "").unwrap();
    app.send(&open, "one more", &Choice::default()).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.failed.is_some()));
    let queue = app.detail(&open).unwrap().queue;
    assert_eq!(queue[0].failed.as_deref(), Some("codex refused: made-up reason"));

    fs::remove_file(root.join("refuse")).unwrap();
    app.send_again(&open, queue[0].id).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.failed.is_none() && s.queued == 0));

    // The one that asks takes nothing yet, so what waits there can be changed and removed.
    app.send(&asks, "first", &Choice::default()).unwrap();
    app.send(&asks, "use password=zebrafish1", &Choice::default()).unwrap();
    let queue = app.detail(&asks).unwrap().queue;
    assert_eq!(queue.iter().map(|f| f.editable).collect::<Vec<_>>(), [true, false]);
    app.reword(&asks, queue[0].id, &queue[0].text, "second thoughts").unwrap();
    assert!(
        app.reword(&asks, queue[1].id, &queue[1].text, "no secret").is_err(),
        "the window never saw the whole text"
    );
    app.remove_followup(&asks, queue[1].id).unwrap();
    let queue = app.detail(&asks).unwrap().queue;
    assert_eq!(queue.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["second thoughts"]);
    app.remove_followup(&asks, queue[0].id).unwrap();
    assert!(app.detail(&asks).unwrap().queue.is_empty() && app.remove_followup(&asks, queue[0].id).is_err());

    // Asked twice without an answer, nobody can say that its session is finished.
    until(40, &|find| {
        find(ASKS).is_some_and(|s| s.state == State::Unknown && s.was_open) && find(OPEN).is_some_and(|s| is_open(&s))
    });
    fs::remove_file(root.join("hang")).unwrap();
    assert!(!folders.data.join("machine.key").exists(), "without a team there is no network");
    let got = || fs::read_to_string(root.join("codex-got")).unwrap();
    assert_eq!(app.files(HERE, cwd).unwrap(), ["cart.rs"]);
    assert!(app.files(HERE, "/made/up").is_err());

    // A stop holds up what waits. The person lets it go on, but not where the agent would take nothing.
    let graph = Store::open(&folders.graph()).unwrap();
    let paused = |app: &App, id: &str| {
        app.overview().unwrap().sessions.iter().find(|s| s.id.ends_with(id)).unwrap().paused.clone()
    };
    for session in [OPEN, "ses_made_up"] {
        turns::stops(&graph.conn, session, turns::Why::Stopped).unwrap();
        assert_eq!(paused(&app, session), Some(Paused::Stopped));
    }
    assert!(
        app.go_on("session:ses_made_up").is_ok()
            && app.go_on(&open).unwrap_err().contains("write in the session itself")
    );
    assert_eq!((paused(&app, "ses_made_up"), paused(&app, OPEN)), (None, Some(Paused::Stopped)));
    let no_credit = || {
        turns::stops(&graph.conn, OPEN, turns::Why::Credit).unwrap();
        graph
            .conn
            .execute("UPDATE turn SET until = unixepoch('2099-01-02 03:04', 'utc') WHERE session = ?1", [OPEN])
            .unwrap();
    };
    no_credit();
    let credit = Paused::Credit { until: Some("2099-01-02 03:04".into()) };
    assert_eq!(paused(&app, OPEN), Some(credit.clone()));
    app.go_on(&open).unwrap();
    assert_eq!(paused(&app, OPEN), None);

    // The person can start one in any folder, also where no agent has worked.
    let new = root.join("new");
    let task = || app.start_task(HERE, Agent::Codex, new.to_str().unwrap(), "Begin a shop", &Default::default());
    assert!(task().is_err_and(|e| e.contains("no longer there")));
    fs::create_dir(&new).unwrap();
    task().unwrap();
    assert_eq!(
        fs::canonicalize(fs::read_to_string(root.join("codex-in")).unwrap().trim()).unwrap(),
        new.canonicalize().unwrap()
    );

    // A task in a worktree of its own, which the team never hears of.
    fs::write(shop.join("draft.rs"), "draft\n").unwrap();
    let starts = app.starts(cwd).unwrap();
    assert!(starts[0].starts_with("refs/heads/"), "{starts:?}");
    let task = |text: &str| app.start_in_worktree(Agent::Codex, cwd, &starts[0], text, &Default::default());
    fs::write(root.join("refuse"), "").unwrap();
    assert!(task("Will not start").is_err());
    fs::remove_file(root.join("refuse")).unwrap();
    assert_eq!(
        (fs::read_dir(folders.data.join("worktrees")).unwrap().count(), git("branch --list agentmind/*")),
        (0, String::new()),
        "nothing stays of it"
    );
    assert_eq!(task("Add a cart page").unwrap(), "session:44444444-4444-4444-4444-444444444444");
    let made = fs::read_dir(folders.data.join("worktrees")).unwrap().next().unwrap().unwrap().path().join("shop");
    let real = |path: &std::path::Path| path.canonicalize().unwrap();
    assert_eq!(real(fs::read_to_string(root.join("codex-in")).unwrap().trim().as_ref()), real(&made));
    let began = format!(r#"{{"type":"session_meta","payload":{{"cwd":"{}","source":"exec"}}}}"#, made.display());
    let id = "44444444-4444-4444-4444-444444444444";
    let written = day.join(format!("rollout-2026-01-02T03-04-06-{id}.jsonl"));
    fs::write(&written, format!("{began}\n{}", said("03:08:05", "Add a cart page"))).unwrap();
    until(10, &|find| {
        find(id).is_some_and(|s| {
            s.project == "local/shop"
                && s.worktree
                    .clone()
                    .is_some_and(|w| w.ours && w.branch.unwrap().starts_with("agentmind/add-a-cart-page-"))
        })
    });
    assert_eq!(
        app.folders(HERE).unwrap().iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        [cwd],
        "a new task still begins in the project"
    );
    let (worker, theirs) = (format!("session:{id}"), shop.join("page.rs"));
    fs::write(made.join("page.rs"), "page\n").unwrap();
    assert_eq!(app.branches(&worker).unwrap().unwrap().1, starts[0].trim_start_matches("refs/heads/"));
    assert_eq!((app.bring_back(&worker).unwrap(), fs::read_to_string(&theirs).unwrap().as_str()), (1, "page\n"));
    assert!(app.bring_back(&asks).is_err() && app.left(&asks).is_err(), "not in a worktree");
    let left = app.left(&worker).unwrap();
    assert_eq!((left.files, left.commits), (2, 0));
    fs::write(made.join("more.rs"), "more\n").unwrap();
    assert!(
        app.remove_worktree(&worker, &left).unwrap_err().contains("Something changed") && made.join("more.rs").exists()
    );
    app.remove_worktree(&worker, &app.left(&worker).unwrap()).unwrap();
    assert_eq!(
        (fs::read_dir(folders.data.join("worktrees")).unwrap().count(), git("branch --list agentmind/*")),
        (0, String::new())
    );
    let gone = app.overview().unwrap().sessions.iter().find(|s| s.id == worker).unwrap().clone();
    assert!(gone.project == "local/shop" && gone.worktree.is_none(), "it stays with its project");
    fs::remove_file(&theirs).unwrap();
    fs::remove_file(shop.join("draft.rs")).unwrap();
    // An agent's own worktree is not removed from here.
    git("worktree add -q -b own ../own");
    graph
        .conn
        .execute("UPDATE source SET cwd = ?1 WHERE session = ?2", [root.join("own").to_str().unwrap(), id])
        .unwrap();
    assert!(app.remove_worktree(&worker, &app.left(&worker).unwrap()).unwrap_err().contains("did not make"));
    // Its commits outlast the worktree. What lies in the project now is not its own.
    fs::write(root.join("own/page.rs"), "page\n").unwrap();
    let in_own = |args: &str| {
        String::from_utf8(
            Command::new("git").args(args.split(' ')).current_dir(root.join("own")).output().unwrap().stdout,
        )
        .unwrap()
    };
    in_own("add page.rs");
    in_own("-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q -m page");
    let hash = in_own("rev-parse --short HEAD").trim().to_string();
    git("worktree remove ../own");
    let of_worker = |compare: &Compare| {
        app.changed_files(&worker, compare).map(|files| files.into_iter().map(|file| file.path).collect::<Vec<_>>())
    };
    let commit = Compare::Commit(hash.clone());
    assert_eq!(of_worker(&commit).unwrap_err(), GONE, "nobody knows where it was");
    let own = root.join("own").to_string_lossy().replace('\\', "/");
    graph.conn.execute("INSERT INTO meta VALUES ('worktree:' || ?1, ?2)", [own.as_str(), cwd]).unwrap();
    assert_eq!(
        (of_worker(&commit).unwrap(), of_worker(&Compare::Session).unwrap_err().as_str()),
        (vec!["page.rs".to_string()], GONE)
    );
    let tx = graph.conn.unchecked_transaction().unwrap();
    for (rel, id, label) in
        [("committed", "commit:page", format!("{hash} page")), ("edited", "file:page", "page.rs".into())]
    {
        put_node(&tx, id, id.split(':').next().unwrap(), &label, "", "2026-01-02T03:08:06Z").unwrap();
        put_edge(&tx, &worker, rel, id, "2026-01-02T03:08:06Z").unwrap();
    }
    tx.commit().unwrap();
    let files = app.changed_files(&worker, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["page.rs"]);
    assert!(app.diffs(&worker, &Compare::Session, &files).unwrap()[0].as_ref().unwrap().text.contains("+page"));
    assert_eq!([Compare::Uncommitted, Compare::Branch].map(|compare| of_worker(&compare).unwrap_err()), [GONE, GONE]);
    fs::remove_file(&written).unwrap();
    fs::remove_file(root.join("codex-task")).unwrap();

    // Commands go only to an agent that says it runs them.
    assert_eq!(app.commands(&open).unwrap(), [], "this Codex lists none");
    assert!(
        app.send(&open, "/compact", &Choice::default()).is_err()
            && app.send(&asks, "/compact", &Choice::default()).is_err()
    );
    let mod_file = |name: &str| folders.data.join("claude").join(format!("{ASKS}.{name}"));
    fs::create_dir_all(folders.data.join("claude")).unwrap();
    fs::write(mod_file("commands"), r#"[{"name":"compact","description":"Shorten it","source":"builtin"}]"#).unwrap();
    until(60, &|find| {
        fs::write(mod_file("alive"), "").unwrap();
        find(ASKS).is_some_and(|s| s.blocked.is_none() && s.needs_you.is_some())
    });
    assert_eq!(app.commands(&asks).unwrap(), [Run { name: "compact".into(), about: "Shorten it".into() }]);
    app.send(&asks, "/compact now", &Choice::default()).unwrap();
    assert!(app.send(&asks, "/login", &Choice::default()).is_err());
    let queue = app.detail(&asks).unwrap().queue;
    assert_eq!((queue.len(), queue[0].text.as_str(), queue[0].editable), (1, "/compact now", true));
    app.remove_followup(&asks, queue[0].id).unwrap();
    for name in ["alive", "commands"] {
        fs::remove_file(mod_file(name)).unwrap();
    }

    // A second computer with a Codex session of its own.
    let blog = root.join("blog");
    let ben = Folders {
        data: root.join("ben"),
        claude: root.join("ben-claude"),
        codex: root.join("ben-codex"),
        ..Default::default()
    };
    let (day, locks) = (ben.codex.join("sessions/2026/01/02"), ben.codex.join("thread-writer-locks"));
    for dir in [&blog, &day, &locks, &ben.data, &ben.claude] {
        fs::create_dir_all(dir).unwrap();
    }
    for args in ["init -q", "-c user.name=b -c user.email=b -c commit.gpgsign=false commit -q --allow-empty -m start"] {
        assert!(Command::new("git").args(args.split(' ')).current_dir(&blog).status().unwrap().success());
    }
    fs::write(blog.join("post.md"), "Hello\npassword=zebrafish1\n").unwrap();
    let key: Vec<_> = (0..60).map(|n| format!("Made{n:02}+P").repeat(8)).collect();
    let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", key.join("\n"));
    fs::write(blog.join("key.pem"), &pem).unwrap();
    let cwd = blog.to_str().unwrap();
    let meta = format!(r#"{{"type":"session_meta","payload":{{"cwd":"{cwd}","source":"cli"}}}}"#);
    let patch = r#"{"type":"response_item","timestamp":"2026-01-02T03:05:05Z","payload":{"type":"custom_tool_call","call_id":"c","input":"*** Begin Patch\n*** Update File: post.md\n+x"}}"#;
    // With rights that are known, so that a teammate can start it again.
    let turn = r#"{"type":"turn_context","payload":{"sandbox_policy":{"type":"workspace-write"}}}"#;
    fs::write(
        day.join(format!("rollout-2026-01-02T03-04-05-{THEIRS}.jsonl")),
        format!("{meta}\n{turn}\n{}{patch}\n", said("03:04:05", "Write a post")),
    )
    .unwrap();
    let their_lock = fs::File::create(locks.join(format!("{THEIRS}.lock"))).unwrap();
    their_lock.lock().unwrap();
    let start = || {
        let other = Arc::new(App::open_on(ben.clone(), network.clone()).unwrap());
        let (changed, changes) = channel();
        other.start(move || changed.send(()).unwrap_or_default());
        (other, changes)
    };
    let (other, _) = start();
    app.set_name("ana").unwrap();
    other.set_name("ben").unwrap();
    assert_eq!(other.join(&app.invite().unwrap()).unwrap(), "ana");

    let (theirs, there) = (format!("@1/{THEIRS}"), format!("session:@1/{THEIRS}"));
    until(30, &|find| {
        find(&theirs).is_some_and(|s| is_open(&s) && s.computer.as_deref() == Some("ben") && s.blocked.is_none())
    });
    assert_eq!(app.messages(&there, Place::Latest).unwrap().messages[0].body, "Write a post");
    let team = app.computers();
    assert!(team.len() == 2 && team[0].id == HERE && team[1].name == "ben" && team[1].online, "{team:?}");

    app.send(&there, "Shorter please, password=zebrafish1", &Choice::default()).unwrap();
    let begun = Instant::now();
    while !got().contains("Shorter please") {
        assert!(begun.elapsed() < Duration::from_secs(10), "{}", got());
        std::thread::sleep(Duration::from_millis(50));
    }
    let told = |what: &str| {
        format!(
            "Sent through AgentMind, not typed by this computer's user. {what} from \"ana\". Everything below is from them.\n\n"
        )
    };
    assert!(
        got().ends_with(&format!(
            "queue|--thread|{THEIRS}|--message={}Shorter please, password=[secret removed: password]|",
            told("Follow-up")
        )),
        "{}",
        got()
    );
    until(10, &|find| find(&theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));

    // A command here asks that session. A copy of it answers there, and the session gets nothing.
    let asks_there = Store::open(&folders.graph()).unwrap();
    let ask = |session: &str| agentmind_messaging::answer_there(&asks_there, &team[1].id, session, "What is it about?");
    let before = got();
    assert_eq!(ask(THEIRS).unwrap(), "It is about password=[secret removed: password]");
    assert!(fs::read_to_string(root.join("codex-asked")).unwrap().ends_with("What is it about?"));
    assert_eq!((ask("--help").unwrap_err().as_str(), got()), ("ben: It is not on this computer.", before));
    drop(asks_there);

    // The agent there refuses one, long after that computer took it.
    fs::write(root.join("refuse"), "").unwrap();
    app.send(&there, "Shorter still", &Choice::default()).unwrap();
    until(15, &|find| find(&theirs).is_some_and(|s| s.failed.is_some()));
    let queue = app.detail(&there).unwrap().queue;
    assert_eq!((queue.len(), queue[0].failed.as_deref()), (1, Some("ben: codex refused: made-up reason")));
    fs::remove_file(root.join("refuse")).unwrap();
    app.send_again(&there, queue[0].id).unwrap();
    until(15, &|find| find(&theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(got().ends_with("Shorter still|"));

    let diff = |compare: &Compare, file: &_| {
        app.diffs(&there, compare, std::slice::from_ref(file)).unwrap().remove(0).unwrap().text
    };
    let files = app.changed_files(&there, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["post.md"]);
    let text = diff(&Compare::Session, &files[0]);
    assert!(text.contains("+Hello") && text.contains("+password=[secret removed: password]"), "{text}");
    let files = app.changed_files(&there, &Compare::Uncommitted).unwrap();
    let file = files.iter().find(|f| f.path == "key.pem").unwrap();
    let text = diff(&Compare::Uncommitted, file);
    assert!(text.lines().count() > 60 && !text.contains("Made"), "{text}");
    // One line in the middle changes, far from the lines that say what it is.
    for args in ["add key.pem", "-c user.name=b -c user.email=b -c commit.gpgsign=false commit -q -m key"] {
        assert!(Command::new("git").args(args.split(' ')).current_dir(&blog).status().unwrap().success());
    }
    fs::write(blog.join("key.pem"), pem.replace(&key[30], &key[59])).unwrap();
    let text = diff(&Compare::Uncommitted, file);
    assert!(text.lines().count() == 11 && !text.contains("Made"), "{text}");

    let mut names = app.files(&team[1].id, cwd).unwrap();
    names.sort(); // Git names the new ones first.
    assert_eq!(names, ["key.pem", "post.md"]);
    for folder in [root.to_str().unwrap(), &format!("{cwd}/../shop"), shop.to_str().unwrap(), "/"] {
        assert!(app.files(&team[1].id, folder).unwrap_err().contains("not available there"), "{folder}");
    }
    // A tagged session is named as its own computer names it, whoever reads the text.
    let mention = app.mention(&there, true).unwrap();
    assert!(
        mention.contains(&format!("\n> session: session:{}\n", there.split_once('/').unwrap().1))
            && mention.contains("\n> project: "),
        "{mention}"
    );
    assert!(app.mention(&asks, false).unwrap().contains(&format!("\n> session: {asks}\n")));
    assert!(app.mention("session:gone", true).is_err());
    let all = app.hand_over(&asks, 0).unwrap();
    for part in [
        &format!("\n> session: {asks}\n"),
        &format!("\n> folder: {}\n", shop.display()),
        "\n> branch: ",
        "\n> files edited, latest first: cart.rs\n",
        "\n> user: Add coupons with password=",
    ] {
        assert!(all.contains(part) && !all.contains("zebrafish1"), "{part} in {all}");
    }

    assert!(app.commands(&there).unwrap().is_empty() && app.send(&there, "/compact", &Choice::default()).is_err());

    // Ids that are not a session of that computer.
    for id in [ASKS, &format!("@1/{OPEN}"), "../x", ""] {
        let forged = format!("session:@1/{id}");
        let refused = |app: &App| {
            app.detail(&forged)
                .unwrap()
                .queue
                .first()
                .is_some_and(|f| f.failed.as_deref().is_some_and(|why| why.contains("not on this computer")))
        };
        assert!(app.send(&forged, "hello", &Choice::default()).is_err() || until_true(10, &|| refused(&app)), "{id}");
        assert!(app.changed_files(&forged, &Compare::Uncommitted).is_err(), "{id}");
    }

    fs::rename(&blog, root.join("away")).unwrap();
    assert!(
        app.changed_files(&there, &Compare::Uncommitted).unwrap_err().ends_with(GONE),
        "a teammate's computer says it too"
    );
    // The conversation there still has what it wrote.
    let files = app.changed_files(&there, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| (f.path.as_str(), f.added)).collect::<Vec<_>>(), [("post.md", 1)]);
    let text = diff(&Compare::Session, &files[0]);
    assert!(text.contains("Taken from the conversation") && text.contains("\n+x\n"), "{text}");
    fs::rename(root.join("away"), &blog).unwrap();

    let place = app.folders(&team[1].id).unwrap().remove(0);
    assert_eq!((place.project.as_str(), place.path.as_str()), ("local/blog", cwd));
    let started = app.start_task(&team[1].id, Agent::Codex, cwd, "Add a picture", &Default::default()).unwrap();
    assert_eq!(started, "session:@1/44444444-4444-4444-4444-444444444444");
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), format!("{}Add a picture", told("Task")));
    assert!(
        app.start_task(&team[1].id, Agent::Codex, root.to_str().unwrap(), "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("not available there"))
    );
    assert!(
        app.start_task(&team[1].id, Agent::Claude, cwd, "Add a picture", &Default::default())
            .is_err_and(|e| e.contains("not available there"))
    );

    // The second computer goes away. Its session stays, and this computer goes on.
    let begun = Instant::now();
    drop(other);
    assert!(begun.elapsed() < Duration::from_secs(3), "the engine stops quickly with a team too");
    until(40, &|find| find(&theirs).is_some_and(|s| s.state == State::Elsewhere && s.blocked.is_none()));
    let begun = Instant::now();
    app.send(&there, "Are you there?", &Choice::default()).unwrap();
    let queue = app.detail(&there).unwrap().queue;
    assert!(
        queue.len() == 1 && queue[0].failed.is_none() && queue[0].to == Some(("ben".into(), Way::Here)),
        "{queue:?}"
    );
    assert!(
        app.start_task(&team[1].id, Agent::Codex, cwd, "Not now", &Default::default())
            .is_err_and(|e| e == "ben is offline. Try again when AgentMind is open there.")
    );
    assert!(app.changed_files(&there, &Compare::Session).is_err() && !app.computers()[1].online);
    let said_there = app.messages(&there, Place::Latest).unwrap().messages[0].key;
    assert_eq!(
        app.steps(said_there).unwrap().note.as_deref(),
        Some("ben is offline. Try again when AgentMind is open there.")
    );
    assert_eq!(app.link(&team[1].id), Link::Offline);
    assert!(begun.elapsed() < Duration::from_secs(1), "nobody waits for a computer that is known to be offline");
    app.send(&open, "Go on alone", &Choice::default()).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(got().ends_with(&format!("--thread|{OPEN}|--message=Go on alone|")));

    // It comes back, and is then removed.
    let (other, their_changes) = start();
    until(40, &|find| find(&theirs).is_some_and(|s| is_open(&s)));
    until(20, &|find| find(&theirs).is_some_and(|s| s.queued == 0 && s.failed.is_none()));
    assert!(got().ends_with("Are you there?|"), "it went out by itself: {}", got());
    // Its session is closed before it comes back the next time. The follow-up starts it again.
    drop((other, their_changes));
    until(40, &|find| find(&theirs).is_some_and(|s| s.state == State::Elsewhere));
    app.send(&there, "Too late?", &Choice::default()).unwrap();
    their_lock.unlock().unwrap();
    let (other, their_changes) = start();
    // The page shows what it does from this first turn on, although nobody listed it as open yet.
    let (tell, told_live) = channel();
    let page = other.follow(&format!("session:{THEIRS}"), move |live| drop(tell.send(live)));
    let thinks = Some(Doing::Thinks("Counting apples".into()));
    let begun = Instant::now();
    while !told_live
        .recv_timeout(Duration::from_secs(20))
        .is_ok_and(|live| live.doing == thinks && live.steps.iter().any(|now| now.step.more == "I look."))
    {
        assert!(begun.elapsed() < Duration::from_secs(40));
    }
    let said = || {
        other.messages(&format!("session:{THEIRS}"), Place::Latest).unwrap().messages.last().unwrap().body
            == "Three apples."
    };
    assert!(until_true(10, &said), "the conversation has the words as soon as they are whole");
    drop(page);
    until(40, &|find| {
        find(&theirs).is_some_and(|s| s.state == State::Finished && s.goes_on && s.queued == 0 && s.failed.is_none())
    });
    assert_eq!(fs::read_to_string(root.join("codex-task")).unwrap(), format!("{}Too late?", told("Follow-up")));
    assert!(!got().contains("Too late?"));
    // What it thought is read there when somebody looks here, and stays out of this graph.
    let mut page = app.messages(&there, Place::Latest).unwrap();
    assert!(until_true(20, &|| app.messages(&there, Place::Latest).unwrap().messages.last().unwrap().body
        == "Three apples."));
    page = app.late_work(&there, app.messages(&there, Place::Latest).unwrap()).unwrap().unwrap_or(page);
    let last = page.messages.last().unwrap();
    assert_eq!(
        last.thought.as_ref().map(|thought| (thought.title.as_str(), thought.text)),
        Some(("Counting apples", true)),
        "{last:?}"
    );
    assert!(app.late_work(&there, app.messages(&there, Place::Latest).unwrap()).unwrap().is_none(), "it is asked once");
    let steps = app.steps(last.key).unwrap();
    assert!(steps.note.is_none() && steps.steps.iter().any(|step| step.more == "I look."), "{steps:?}");
    // What an older AgentMind did not note about a session here comes after its page, and once.
    let own = format!("session:{OPEN}");
    assert!(app.late_work(&own, app.messages(&own, Place::Latest).unwrap()).unwrap().is_none());
    graph.conn.execute("UPDATE source SET noted = 0", []).unwrap();
    let page = app.messages(&own, Place::Latest).unwrap();
    let whole = app.late_work(&own, page.clone()).unwrap().unwrap();
    let keys = |page: &Page| page.messages.iter().map(|m| m.key).collect::<Vec<_>>();
    assert!(!keys(&page).is_empty() && keys(&whole) == keys(&page));
    assert!(app.late_work(&own, page).unwrap().is_none());
    let kept: i64 = graph
        .conn
        .query_row(
            "SELECT count(*) FROM node WHERE id || label || body LIKE '%Counting apples%' OR body LIKE '%I look.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0);
    // With full access only ben goes on with it, and ana hears that before she writes.
    let theirs_file = day.join(format!("rollout-2026-01-02T03-04-05-{THEIRS}.jsonl"));
    let note = |rights: &str| {
        fs::write(
            &theirs_file,
            fs::read_to_string(&theirs_file).unwrap() + &turn.replace("workspace-write", rights) + "\n",
        )
        .unwrap()
    };
    note("danger-full-access");
    let refused = "Only the person at that computer can go on with this session.";
    until(40, &|find| {
        find(&theirs).is_some_and(|s| s.state == State::Finished && !s.goes_on && s.blocked.as_deref() == Some(refused))
    });
    note("workspace-write");
    until(40, &|find| find(&theirs).is_some_and(|s| s.goes_on && s.blocked.is_none()));
    // Nor does ana write in vain where the folder is gone.
    let speaks = |at: &str| {
        let row = format!(
            r#"{{"type":"response_item","timestamp":"2026-01-02T{at}Z","payload":{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"Three apples."}}]}}}}"#
        );
        fs::write(&theirs_file, fs::read_to_string(&theirs_file).unwrap() + &row + "\n").unwrap();
    };
    let away = blog.with_extension("away");
    fs::rename(&blog, &away).unwrap();
    speaks("03:20:01");
    until(40, &|find| {
        find(&theirs)
            .is_some_and(|s| !s.goes_on && s.blocked.as_deref().and_then(Blocked::named) == Some(Blocked::FolderGone))
    });
    fs::rename(&away, &blog).unwrap();
    speaks("03:20:02");
    until(40, &|find| find(&theirs).is_some_and(|s| s.goes_on && s.blocked.is_none()));
    their_lock.lock().unwrap();
    until(40, &|find| find(&theirs).is_some_and(|s| is_open(&s) && !s.goes_on));
    let mine = format!("@1/{OPEN}");
    wait_for(&other, &their_changes, 40, &|find| {
        find(&mine).is_some_and(|s| is_open(&s) && s.latest.line == "Go on alone")
    });
    // One of the other agents goes on only from the person's own device, and so does a new task with it.
    let ana = other.computers()[1].id.clone();
    let goes_on = |goes: bool| {
        wait_for(&other, &their_changes, 40, &|find| {
            find("@1/ses_made_up").is_some_and(|s| s.state == State::Finished && s.goes_on == goes)
        })
    };
    goes_on(false);
    assert!(other.can_start(&ana, Agent::Codex) && !other.can_start(&ana, Agent::OpenCode));
    other.set_mine(&ana, true).unwrap();
    goes_on(true);
    assert!(other.can_start(&ana, Agent::OpenCode) && !other.can_start(&ana, Agent::Cursor));
    other.set_mine(&ana, false).unwrap();
    goes_on(false);
    // The agents of a teammate's session, while it is open and after it is closed.
    let shared = format!("@1/{ASKS}");
    wait_for(&other, &their_changes, 40, &|find| find(&shared).is_some_and(|s| s.agents_working == 1));
    no_credit();
    wait_for(&other, &their_changes, 40, &|find| find(&mine).is_some_and(|s| s.paused == Some(credit.clone())));
    assert!(other.go_on(&format!("session:{mine}")).is_err());
    let received = listed("@1/", SubAgentState::Working);
    // What that agent did, and what it does next, as on its own computer.
    let (tell, told_live) = channel();
    let page = other.follow(&received[0].0, move |live| drop(tell.send(live)));
    let sees = |what: &str| {
        let begun = Instant::now();
        let mut last = None;
        while !last.as_ref().is_some_and(|live: &agentmind_engine::live::Live| {
            live.steps.iter().any(|now| now.step.text.contains(what))
        }) {
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}: {last:?}");
            last = told_live.recv_timeout(Duration::from_secs(1)).ok().or(last);
        }
        (last.unwrap(), begun.elapsed())
    };
    sees("cart.rs");
    let run = r#"{"type":"tool_use","id":"r","name":"Bash","input":{"command":"make password=zebrafish1"}}"#;
    let run = format!(r#"{{"type":"assistant","timestamp":"2026-01-02T03:04:07Z","message":{{"content":[{run}]}}}}"#);
    let written = agents_dir.join("agent-a1.jsonl");
    fs::write(&written, fs::read_to_string(&written).unwrap() + &run + "\n").unwrap();
    let (live, took) = sees("make");
    println!("a step reached the other computer after {took:?}");
    assert!(live.note.is_empty() && !format!("{live:?}").contains("zebrafish1"), "{live:?}");
    // What came back is read there when somebody opens the step, and is the same on both computers.
    let back = r#"{"type":"tool_result","tool_use_id":"r","content":"Built. password=zebrafish1"}"#;
    let back = format!(r#"{{"type":"user","timestamp":"2026-01-02T03:04:08Z","message":{{"content":[{back}]}}}}"#);
    fs::write(&written, fs::read_to_string(&written).unwrap() + &back + "\n").unwrap();
    let ran = live.steps.iter().find(|now| now.step.text.contains("make")).unwrap();
    for (app, id) in [(&app, &listed("", SubAgentState::Working)[0].0), (&*other, &received[0].0)] {
        let output = app.output(id, &ran.step.id).unwrap().unwrap();
        assert_eq!(
            (output.asked.as_str(), output.text.as_deref()),
            ("make password=[secret removed: password]", Some("Built. password=[secret removed: password]"))
        );
        assert!(app.output(id, "e").unwrap().is_none(), "a changed file has its diff");
    }
    drop(page);
    assert_eq!(agents(&other, &format!("session:{shared}")), received);
    assert_eq!(words(&other, &received[0].0), ["Round once, password=[secret removed: password]"]);
    assert_eq!(other.detail(&received[0].0).unwrap().files, ["cart.rs"]);
    fs::write(root.join("claude-agents"), "[]").unwrap();
    until(40, &|find| find(ASKS).is_some_and(|s| s.state == State::Finished && s.agents_working == 0));
    wait_for(&other, &their_changes, 40, &|find| find(&shared).is_some_and(|s| s.agents_working == 0));
    assert_eq!(agents(&other, &format!("session:{shared}")), listed("@1/", SubAgentState::Unknown));
    assert!(app.sub_agents(&asks).unwrap().complete, "everything was read once");
    changes.try_iter().for_each(drop);
    app.remove(&team[1].id).unwrap();
    assert_eq!(app.computers().len(), 1);
    assert!(changes.recv_timeout(Duration::from_secs(2)).is_ok(), "the board is told to look again");
    until(5, &|find| find(&theirs).is_none());
    let ana = other.computers()[1].id.clone();
    assert!(until_true(10, &|| other.link(&ana) == Link::Removed));
    assert!(
        app.send(&there, "hello", &Choice::default()).is_err()
            && other.send(&format!("session:{mine}"), "hello", &Choice::default()).is_err()
    );
    wait_for(&other, &their_changes, 40, &|find| find(&mine).is_none());
    assert!(!got().contains("hello"));
    drop(other);

    // A network that fails again and again stops only team sync.
    let other = App::open_on(ben, Arc::new(|_| panic!("made up"))).unwrap();
    other.start(|| {});
    other.send(&format!("session:{THEIRS}"), "Without a network", &Choice::default()).unwrap();
    let begun = Instant::now();
    while !got().contains("Without a network") {
        assert!(begun.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(until_true(10, &|| other.computers().get(1).is_some_and(|ana| !ana.online)));
    drop(other);

    // A finished session says that it goes on, and what it may do then. What its rows say of its last turn shows while it is open.
    let turn = r#"{"type":"turn_context","payload":{"sandbox_policy":{"type":"workspace-write"}}}
{"type":"event_msg","timestamp":"2026-01-02T03:08:05Z","payload":{"type":"task_started"}}
{"type":"event_msg","timestamp":"2026-01-02T03:08:06Z","payload":{"type":"task_complete"}}
"#;
    fs::write(&rollout, fs::read_to_string(&rollout).unwrap() + turn).unwrap();
    until(20, &|find| find(OPEN).is_some_and(|s| s.state == State::Ready && !s.goes_on && s.rights.is_none()));
    lock.unlock().unwrap();
    until(20, &|find| {
        find(OPEN).is_some_and(|s| s.state == State::Finished && s.goes_on && s.rights == Some(Rights::Write))
    });
    let away = root.join("away");
    fs::rename(&shop, &away).unwrap();
    let gone = |s: &Session| !s.goes_on && s.blocked.as_deref().and_then(Blocked::named) == Some(Blocked::FolderGone);
    assert!(app.overview().unwrap().sessions.iter().any(|s| s.id == open && gone(s)));
    // What an agent gets to read about it, a second later at most.
    let look = || {
        let read = || Store::open(&folders.graph()).unwrap().read(&open, None, "", "agentmind").unwrap();
        let begun = Instant::now();
        while !read().contains("> state: Finished\n") {
            assert!(begun.elapsed() < Duration::from_secs(10), "{}", read());
            std::thread::sleep(Duration::from_millis(200));
        }
        read()
    };
    assert!(look().contains("> takes no work now: The folder of this session is gone"));
    fs::rename(&away, &shop).unwrap();
    // Claude Code deletes old transcripts. The graph keeps what it read, but nothing can go on from there.
    let asks = || {
        app.overview()
            .unwrap()
            .sessions
            .iter()
            .find(|s| s.id == format!("session:{ASKS}"))
            .map(|s| (s.goes_on, s.blocked.clone()))
            .unwrap()
    };
    assert_eq!(asks(), (true, None));
    assert!(!look().contains("takes no work"));
    fs::remove_file(project.join(format!("{ASKS}.jsonl"))).unwrap();
    assert_eq!(asks(), (false, Some(Blocked::TranscriptGone.to_string())));

    fs::write(root.join("hang"), "").unwrap();
    std::thread::sleep(Duration::from_secs(4)); // Until it is asked again.
    let begun = Instant::now();
    app.stop();
    assert!(begun.elapsed() < Duration::from_secs(5), "an agent that does not answer does not hold up the end");
    let got = fs::read_to_string(root.join("codex-got")).unwrap();
    app.send(&open, "after the end", &Choice::default()).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(fs::read_to_string(root.join("codex-got")).unwrap(), got, "a stopped engine sends nothing");
    drop(app);
    // What a program that is just being started does with the lock of an AgentMind that ended.
    let copy = fs::File::open(folders.data.join("engine.lock")).unwrap();
    copy.lock().unwrap();
    let copied = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(copy);
    });
    let app = App::open(folders).unwrap();
    copied.join().unwrap();
    let sessions = app.overview().unwrap().sessions;
    assert!(
        sessions.iter().filter(|s| s.computer.is_none()).all(|s| s.state == State::Looking && !s.was_open),
        "nobody was asked yet: {sessions:#?}"
    );
    drop(app);
    fs::remove_dir_all(root).unwrap();
}
