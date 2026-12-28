//! The whole engine, with stand-in agents and made-up transcripts.

#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

mod alone;
mod stand_ins;
mod together;

use agentmind::store::Store;
use agentmind::turns;
use agentmind_engine::app::App;
use agentmind_engine::graph::{Paused, Place, Session, SubAgentState};
use agentmind_engine::{Folders, Network};
use stand_ins::{install, local};
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use together::Ben;

const ASKS: &str = "11111111-1111-1111-1111-111111111111";
const OPEN: &str = "22222222-2222-2222-2222-222222222222";
/// The one that the stand-in for Codex begins for a task.
const TASK: &str = "44444444-4444-4444-4444-444444444444";

// One test, because it changes this process's environment. Each step goes on from what the one before left.
#[test]
fn sessions_here_and_on_another_computer_take_follow_ups() {
    let here = Here::start();
    alone::what_the_agents_left_is_shown(&here);
    alone::pushed_work_is_no_change_of_the_branch(&here);
    alone::a_silent_agent_holds_up_no_other(&here);
    alone::what_waits_can_be_changed_and_removed(&here);
    alone::nobody_knows_about_a_silent_agent(&here);
    alone::a_stop_holds_up_the_queue(&here);
    alone::a_task_begins_in_any_folder(&here);
    alone::a_task_without_a_project_has_a_folder_of_its_own(&here);
    let written = alone::a_task_has_a_worktree_of_its_own(&here);
    alone::an_agents_own_worktree_stays(&here, &written);
    alone::commands_go_only_where_they_run(&here);

    let ben = Ben::new(&here);
    let other = together::a_second_computer_joins(&here, &ben);
    together::a_follow_up_goes_there(&here, &ben);
    together::a_session_there_answers(&here);
    together::an_agent_there_refuses(&here, &ben);
    together::changes_there_come_without_secrets(&here, &ben);
    together::files_there_have_names(&here, &ben);
    together::a_session_is_mentioned_and_handed_over(&here, &ben);
    together::made_up_ids_get_nothing(&here);
    together::the_folder_there_is_gone(&here, &ben);
    together::a_task_begins_there(&here, &ben);
    together::it_goes_away(&here, &ben, other);
    let (other, their_changes) = together::it_comes_back(&here, &ben);
    together::a_turn_there_is_followed(&here, &ben, &other);
    together::its_thoughts_stay_there(&here, &ben);
    together::an_older_session_gets_what_it_lacks(&here);
    together::a_session_there_says_who_can_go_on(&here, &ben);
    together::it_sees_this_computer_too(&other, &their_changes);
    together::only_an_own_device_can_do_more(&other, &their_changes);
    together::it_follows_the_agents_of_a_session_here(&here, &other, &their_changes);
    together::another_agent_goes_on_for_an_own_device(&here, &other, &their_changes);
    together::it_is_removed(&here, &ben, other, &their_changes);
    together::a_broken_network_stops_only_the_team(&here, &ben);

    alone::a_finished_session_says_whether_it_goes_on(&here);
    alone::the_engine_ends(here);
}

/// This computer, with a session of Claude Code that asks something and one of Codex that is open.
struct Here {
    root: PathBuf,
    folders: Folders,
    /// The project of all sessions.
    shop: PathBuf,
    /// Claude Code's transcripts of that project.
    project: PathBuf,
    /// Codex's transcripts, and the one of the open session.
    day: PathBuf,
    rollout: PathBuf,
    /// The session of Codex is open as long as it is held.
    lock: File,
    network: Network,
    app: App,
    changes: Receiver<()>,
    graph: Store,
    /// `ASKS` and `OPEN` as the graph names them.
    asks: String,
    open: String,
}

impl Here {
    fn start() -> Self {
        let root = std::env::temp_dir().join(format!("agentmind-engine-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let folders = Folders {
            data: root.join("data"),
            claude: root.join("claude"),
            codex: root.join("codex"),
            opencode: root.join("opencode"),
            documents: root.join("documents"),
            ..Default::default()
        };
        let (bin, shop, day) = (root.join("bin"), root.join("shop"), folders.codex.join("sessions/2026/01/02"));
        let (locks, project) = (folders.codex.join("thread-writer-locks"), folders.claude.join("projects/shop"));
        for dir in [&bin, &shop, &day, &locks, &project, &folders.data, &folders.opencode] {
            fs::create_dir_all(dir).unwrap();
        }
        install(&root, &bin);
        for args in
            ["init -q", "-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q --allow-empty -m start"]
        {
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
        fs::create_dir_all(&agents).unwrap();
        let prompt = |text: &str| {
            format!(
                r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"{cwd}","message":{{"content":"{text}"}}}}"#
            )
        };
        let edit = format!(r#"{{"type":"tool_use","id":"e","name":"Edit","input":{{"file_path":"{cwd}/cart.rs"}}}}"#);
        let edit =
            format!(r#"{{"type":"assistant","timestamp":"2026-01-02T03:04:06Z","message":{{"content":[{edit}]}}}}"#);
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
        let graph = Store::open(&folders.graph()).unwrap();
        let (asks, open) = (format!("session:{ASKS}"), format!("session:{OPEN}"));
        Self { root, folders, shop, project, day, rollout, lock, network, app, changes, graph, asks, open }
    }

    fn until(&self, limit: u64, right: &dyn Fn(Find) -> bool) {
        wait_for(&self.app, &self.changes, limit, right);
    }

    fn git(&self, args: &str) -> String {
        let out = Command::new("git").args(args.split(' ')).current_dir(&self.shop).output().unwrap();
        assert!(out.status.success(), "git {args}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// What the stand-in for Codex got.
    fn got(&self) -> String {
        fs::read_to_string(self.root.join("codex-got")).unwrap()
    }

    /// The open session has used up its credit until the time in `credit`.
    fn no_credit(&self) {
        turns::stops(&self.graph.conn, OPEN, turns::Why::Credit).unwrap();
        self.graph
            .conn
            .execute("UPDATE turn SET until = unixepoch('2099-01-02 03:04', 'utc') WHERE session = ?1", [OPEN])
            .unwrap();
    }
}

fn credit() -> Paused {
    Paused::Credit { until: Some("2099-01-02 03:04".into()) }
}

/// A row of Codex in which the person says something.
fn said(time: &str, text: &str) -> String {
    let content = format!(r#"[{{"text":"{text}"}}]"#);
    format!(
        r#"{{"type":"response_item","timestamp":"2026-01-02T{time}Z","payload":{{"type":"message","role":"user","content":{content}}}}}"#
    ) + "\n"
}

/// Its transcript says whether it works once it had a turn.
fn is_open(session: &Session) -> bool {
    session.rests()
}

type Find<'a> = &'a dyn Fn(&str) -> Option<Arc<Session>>;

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

/// The sub-agents of a session: id, task, role, state, the one that started it, and how many files it changed.
type Helper = (String, String, String, SubAgentState, Option<String>, usize);

fn agents(app: &App, session: &str) -> Vec<Helper> {
    let agents = app.sub_agents(session).unwrap();
    agents.agents.into_iter().map(|a| (a.id, a.task, a.role, a.state, a.parent, a.files)).collect()
}

/// What `agents` gives for `ASKS`. `owner` stands before its id on another computer.
fn listed(owner: &str, state: SubAgentState) -> [Helper; 2] {
    let id = |n: u8| format!("subagent:{owner}{ASKS}/agent-a{n}");
    let lead = (id(1), "Fix the rounding".into(), "Explore".into(), state, None, 1);
    [lead, (id(2), "Test the rounding".into(), String::new(), SubAgentState::Finished, Some(id(1)), 0)]
}

fn words(app: &App, agent: &str) -> Vec<String> {
    app.messages(agent, Place::Latest).unwrap().messages.into_iter().map(|m| m.body).collect()
}
