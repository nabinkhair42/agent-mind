use super::*;
use crate::ingest::Ingester;
use crate::usage_by_time::{Past, used};
use serde_json::json;
use std::path::PathBuf;

struct Made(PathBuf, Store, Ingester);

impl Made {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("agentmind-usage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        Self(dir, store, Ingester::new())
    }

    fn read(&mut self, agent: Agent, name: &str, rows: &[Value]) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        self.2.file(&mut self.1, agent, &path).unwrap();
    }

    fn of(&self, session: &str) -> Usage {
        of(&self.1.conn, &format!("session:{session}")).unwrap().unwrap_or_default()
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tokens([fresh, cached, written, output, reasoning]: [i64; 5]) -> Tokens {
    Tokens { fresh, cached, written, output, reasoning }
}

const AT: &str = "2026-01-02T12:00:00.000Z";

fn said(id: &str, numbers: [i64; 4]) -> Value {
    let [fresh, cached, written, output] = numbers;
    let usage = json!({"input_tokens":fresh,"cache_read_input_tokens":cached,"cache_creation_input_tokens":written,"output_tokens":output});
    json!({"type":"assistant","timestamp":AT,"cwd":"/none/shop","requestId":"r","uuid":format!("{id}{output}"),
        "message":{"id":id,"model":"claude-opus-5-5","content":[{"type":"text","text":"Done"}],"usage":usage}})
}

#[test]
fn an_answer_of_claude_code_counts_once_wherever_it_stands() {
    let mut made = Made::new("claude");
    let first = [said("m1", [10, 100, 20, 1]), said("m1", [10, 100, 20, 5]), said("m2", [2, 130, 5, 7])];
    made.read(Agent::Claude, "s1.jsonl", &first);
    let all = tokens([12, 230, 25, 12, 0]);
    assert_eq!((made.of("s1").total, made.of("s1").window), (all, Some(Window { used: 144, size: None })));

    let mut resumed = first.to_vec();
    resumed.push(said("m3", [1, 0, 0, 1]));
    made.read(Agent::Claude, "s2.jsonl", &resumed);
    let mut copy = said("m1", [10, 100, 20, 5]);
    copy["forkedFrom"] = json!({"sessionId":"s1"});
    made.read(Agent::Claude, "s0.jsonl", &[copy, said("m4", [3, 0, 0, 1])]);
    assert_eq!(
        [made.of("s1").total, made.of("s2").total, made.of("s0").total],
        [all, tokens([1, 0, 0, 1, 0]), tokens([3, 0, 0, 1, 0])]
    );

    // A sub-agent counts for its session, but has a window of its own. What Claude Code says itself used nothing.
    made.read(Agent::Claude, "s1/subagents/agent-a.jsonl", &[said("m5", [1000, 0, 0, 1])]);
    let own = json!({"type":"assistant","timestamp":AT,"message":{"id":"x","model":"<synthetic>","content":[],"usage":{"input_tokens":0,"output_tokens":0}}});
    let mut advised = said("m6", [1, 0, 0, 1]);
    advised["message"]["usage"]["iterations"] = json!([{"type":"message","input_tokens":1},{"type":"advisor_message","model":"claude-fable-5","input_tokens":50,"output_tokens":5}]);
    let boundary = json!({"type":"system","subtype":"compact_boundary","timestamp":AT,"compactMetadata":{"trigger":"auto","preTokens":144}});
    made.read(Agent::Claude, "s1.jsonl", &[&first[..], &[own, advised]].concat());
    let usage = made.of("s1");
    assert_eq!(usage.total, tokens([1063, 230, 25, 19, 0]));
    assert_eq!(usage.models[1], ("claude-fable-5".into(), tokens([50, 0, 0, 5, 0])));
    assert_eq!(usage.window.unwrap().used, 2);
    made.read(Agent::Claude, "s1.jsonl", &[&first[..], &[boundary]].concat());
    assert_eq!(
        (made.of("s1").total, made.of("s1").window),
        (usage.total, None),
        "nobody knows how full it is until the next answer"
    );
}

#[test]
fn a_message_has_its_price_once() {
    let mut made = Made::new("price");
    let mut long = said("m1", [1000, 100_000, 2000, 500]);
    long["message"]["usage"]["cache_creation"] =
        json!({"ephemeral_5m_input_tokens":500,"ephemeral_1h_input_tokens":1500});
    let mut fast = said("m2", [1000, 0, 0, 100]);
    fast["message"]["usage"]["speed"] = json!("fast");
    let mut unknown = said("m3", [7, 0, 0, 1]);
    unknown["message"]["model"] = json!("claude-opus-9");
    for name in ["s1.jsonl", "s2.jsonl"] {
        made.read(Agent::Claude, name, &[long.clone(), long.clone(), fast.clone(), unknown.clone()]);
    }
    let sums = |store: &Store| used(&store.conn, Past::Days(100_000), |_| false).unwrap().sums(None, None);
    let ours = sums(&made.1);
    // $4 for a million new ones and $20 of output, which the fast one pays twice.
    let want = Cost {
        fresh: 4000 + 8000,
        cached: 20_000,
        written: 2500 + 12_000,
        output: 10_000 + 4000,
        whole: 0,
        unpriced: 8,
    };
    assert_eq!((ours.total.cost, ours.sessions), (want, 1));
    assert_eq!(ours.models[1].1.cost, Cost { unpriced: 8, ..Cost::default() });

    // A graph from before prices is counted once more.
    made.1.conn.execute_batch("UPDATE usage SET hour = 0, mode = 0; UPDATE source SET counted = 0").unwrap();
    assert_ne!(sums(&made.1).total.cost, want);
    assert!(!fill(&mut made.1, Duration::from_secs(60), &mut HashSet::new()).unwrap());
    assert_eq!(sums(&made.1), ours);

    let mut theirs = Store::open(Path::new(":memory:")).unwrap();
    theirs.update_team(&["a".into()], &[]).unwrap();
    let mut batch = made.1.changes(0).unwrap();
    theirs.apply("a", &batch).unwrap();
    assert_eq!(sums(&theirs).total, ours.total);
    let row = batch.rows.iter_mut().find(|(id, ..)| id == "session:s1").unwrap();
    let body = &mut row.1.as_mut().unwrap()[1];
    *body =
        body.lines().map(|line| line.split(' ').take(8).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
    theirs.apply("a", &batch).unwrap();
    assert_eq!(
        sums(&theirs).total,
        Spent { tokens: ours.total.tokens, cost: Cost { unpriced: ours.total.tokens.total(), ..Cost::default() } }
    );
}

#[test]
fn a_graph_from_before_prices_gets_them() {
    let mut made = Made::new("before");
    made.read(Agent::Claude, "s1.jsonl", &[said("m1", [10, 0, 0, 1])]);
    let path = made.0.join("t.db");
    let columns = ["hour", "mode", "cost", "cost_fresh", "cost_cached", "cost_written", "cost_output", "unpriced"];
    made.1
        .conn
        .execute_batch(&format!(
            "DROP INDEX usage_time; {}",
            columns.map(|name| format!("ALTER TABLE usage DROP COLUMN {name};")).concat()
        ))
        .unwrap();
    let mut store = Store::open(&path).unwrap();
    assert!(waits(&store.conn).unwrap() && !fill(&mut store, Duration::from_secs(60), &mut HashSet::new()).unwrap());
    assert_eq!(used(&store.conn, Past::Days(100_000), |_| false).unwrap().sums(None, None).total.cost.total(), 60);
}

#[test]
fn codex_writes_down_what_is_left_of_the_subscription() {
    let mut made = Made::new("limits");
    let row = |at: &str, id: Option<&str>, used: f64| {
        let window = |used: f64, minutes: i64| json!({"used_percent":used,"window_minutes":minutes,"resets_at":1_767_370_000 + minutes});
        json!({"type":"event_msg","timestamp":at,"payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":id,"primary":window(used, 300),"secondary":window(9., 10_080)}}})
    };
    let file = |n: &str| format!("rollout-2026-01-02T12-00-00-{}-1111-7111-1111-111111111111.jsonl", n.repeat(8));
    made.read(
        Agent::Codex,
        &file("1"),
        &[
            &began("0.153.0", None)[..],
            &[
                row("2026-01-02T13:00:00Z", None, 20.),
                row("2026-01-02T13:10:00Z", Some("codex"), 24.5),
                row("2026-01-02T13:11:00Z", Some("codex_other"), 99.),
            ],
        ]
        .concat(),
    );
    made.read(
        Agent::Codex,
        &file("2"),
        &[&began("0.153.0", None)[..], &[row("2026-01-02T12:30:00Z", None, 3.)]].concat(),
    );
    let found: Vec<_> =
        limits(&made.1.conn).unwrap().into_iter().map(|l| (l.agent, l.minutes, l.used, l.until)).collect();
    assert_eq!(
        found,
        [("codex".into(), 300, 24.5, Some(1_767_370_300)), ("codex".into(), 10_080, 9., Some(1_767_380_080))],
        "the newest of the subscription itself"
    );
}

fn counted(total: i64, last: [i64; 4]) -> Value {
    let [input, cached, output, reasoning] = last;
    let last = json!({"input_tokens":input,"cached_input_tokens":cached,"output_tokens":output,"reasoning_output_tokens":reasoning,"total_tokens":input + output});
    let info =
        json!({"total_token_usage":{"total_tokens":total},"last_token_usage":last,"model_context_window":200_000});
    json!({"type":"event_msg","timestamp":AT,"payload":{"type":"token_count","info":info}})
}

fn began(version: &str, from: Option<&str>) -> [Value; 2] {
    [
        json!({"type":"session_meta","timestamp":AT,"payload":{"cwd":"/none/shop","cli_version":version,"forked_from_id":from}}),
        json!({"type":"turn_context","timestamp":AT,"payload":{"cwd":"/none/shop","model":"gpt-6-sol"}}),
    ]
}

#[test]
fn the_running_totals_of_codex_are_not_added_up() {
    let [one, two, three] = ["1", "2", "3"].map(|n| n.repeat(8) + "-1111-7111-1111-111111111111");
    let file = |id: &str| format!("rollout-2026-01-02T12-00-00-{id}.jsonl");
    let mut made = Made::new("codex");
    let limits =
        json!({"type":"event_msg","timestamp":AT,"payload":{"type":"token_count","info":null,"rate_limits":{}}});
    // The same totals come again when only the limits of the subscription changed.
    let rows =
        [counted(110, [100, 60, 10, 4]), counted(110, [100, 60, 10, 4]), limits, counted(330, [200, 150, 20, 0])];
    made.read(Agent::Codex, &file(&one), &[&began("0.150.0", None)[..], &rows].concat());
    let all = tokens([90, 210, 0, 30, 4]);
    let usage = made.of(&one);
    assert_eq!((usage.total, usage.window), (all, Some(Window { used: 220, size: Some(200_000) })));
    assert_eq!(usage.models, [("gpt-6-sol".into(), all)]);
    made.read(
        Agent::Codex,
        &file(&two),
        &[&began("0.150.0", Some(&one))[..], &rows, &[counted(332, [1, 0, 1, 0])]].concat(),
    );
    assert_eq!([made.of(&one).total, made.of(&two).total], [all, tokens([1, 0, 0, 1, 0])]);

    // Since 0.153 each answer has a record. A fork begins with the totals of the other session, without its records.
    let usage = json!({"input_tokens":50,"cached_input_tokens":20,"cache_write_input_tokens":10,"output_tokens":5,"reasoning_output_tokens":2});
    let record = json!({"type":"token_usage_record","timestamp":AT,"payload":{"thread_id":three,"response_id":"resp_1","model":"gpt-6-luna","usage":usage}});
    made.read(
        Agent::Codex,
        &file(&three),
        &[&began("0.153.0", Some(&one))[..], &rows, &[record, counted(385, [50, 20, 5, 2])]].concat(),
    );
    assert_eq!(made.of(&three).models, [("gpt-6-luna".into(), tokens([20, 20, 10, 5, 2]))]);
}

#[test]
fn copilot_tells_each_answer_or_only_the_sum() {
    let mut made = Made::new("copilot");
    let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":AT,"id":kind,"data":data});
    let usage =
        json!({"inputTokens":100,"cacheReadTokens":70,"cacheWriteTokens":10,"outputTokens":9,"reasoningTokens":3});
    let sum = |n: i64| {
        row(
            "session.shutdown",
            json!({"currentTokens":n,"modelMetrics":{"gpt-6-sol":{"usage":{"inputTokens":n,"outputTokens":1}}}}),
        )
    };
    made.read(Agent::Copilot, "old/events.jsonl", &[sum(40), sum(90)]);
    assert_eq!((made.of("old").total, made.of("old").window.unwrap().used), (tokens([90, 0, 0, 1, 0]), 90));
    let mut record = json!({"usage":usage});
    for (name, value) in [
        ("model", json!("gpt-6-sol")),
        ("apiCallId", json!("c1")),
        ("accounting", json!({"sourceSessionId":"new","sequence":1})),
    ] {
        record["usage"][name] = value;
    }
    let record = row("session.usage_record", record);
    made.read(
        Agent::Copilot,
        "new/events.jsonl",
        &[record.clone(), record, row("assistant.message", json!({"apiCallId":"c1","content":"Done"})), sum(100)],
    );
    assert_eq!((made.of("new").total, made.of("new").window.unwrap().used), (tokens([20, 70, 10, 9, 3]), 100));
}

#[test]
fn a_message_of_opencode_counts_when_it_ended() {
    let made = Made::new("opencode");
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut data = json!({"model":{"id":"kimi-k2.5","providerID":"x"},"time":{"created":1_798_000_000_000i64},
        "tokens":{"input":5,"output":2,"reasoning":3,"cache":{"read":7,"write":1}}});
    for (session, ended) in [("a", None), ("a", Some(1_798_000_009_000i64)), ("fork", Some(1_798_000_009_000))] {
        data["time"]["completed"] = json!(ended);
        let mut meter = Meter::new(&store.conn, Agent::OpenCode, &made.0, session, false).unwrap();
        meter.opencode("assistant", &data, 1_798_000_000_000);
        let tx = store.conn.transaction().unwrap();
        meter.save(&tx).unwrap();
        tx.commit().unwrap();
    }
    let usage = |session| of(&store.conn, session).unwrap().unwrap();
    assert_eq!((usage("session:a").total, usage("session:fork").total), (tokens([5, 7, 1, 5, 3]), Tokens::default()));
    assert_eq!(usage("session:fork").window.unwrap().used, 18);
    data["cost"] = json!(0.0123);
    let mut meter = Meter::new(&store.conn, Agent::OpenCode, &made.0, "a", false).unwrap();
    meter.opencode("assistant", &data, 1_798_000_000_000);
    let tx = store.conn.transaction().unwrap();
    meter.save(&tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        used(&store.conn, Past::Days(100_000), |_| false).unwrap().sums(None, None).total.cost,
        Cost { whole: 12_300, ..Cost::default() }
    );
}

#[test]
fn a_graph_from_before_tokens_is_counted_once() {
    let mut made = Made::new("old");
    let mut rows = vec![said("m1", [10, 0, 0, 1])];
    made.read(Agent::Claude, "s1.jsonl", &rows);
    made.read(Agent::Claude, "s1/subagents/agent-a.jsonl", &[said("m2", [5, 0, 0, 1])]);
    let want = made.of("s1");
    made.1.conn.execute_batch("DELETE FROM usage; DELETE FROM context; UPDATE source SET counted = 0").unwrap();
    assert!(waits(&made.1.conn).unwrap());
    rows.push(said("m3", [1, 0, 0, 1]));
    made.read(Agent::Claude, "s1.jsonl", &rows);
    assert_eq!(made.of("s1"), Usage::default(), "it waits for the whole transcript");
    assert!(!fill(&mut made.1, Duration::from_secs(60), &mut HashSet::new()).unwrap());
    assert_eq!(made.of("s1").total.fresh, want.total.fresh + 1);
    assert!(!waits(&made.1.conn).unwrap());
    rows.push(said("m4", [1, 0, 0, 1]));
    made.read(Agent::Claude, "s1.jsonl", &rows);
    assert_eq!(made.of("s1").total.fresh, want.total.fresh + 2);
}

#[test]
fn a_transcript_that_cannot_be_read_now_is_counted_later() {
    let mut made = Made::new("unread");
    made.read(Agent::Claude, "s1.jsonl", &[said("m1", [10, 0, 0, 1])]);
    made.read(Agent::Claude, "s2.jsonl", &[said("m2", [5, 0, 0, 1])]);
    made.1.conn.execute_batch("DELETE FROM usage; UPDATE source SET counted = 0").unwrap();
    // A folder in its place cannot be read on any system.
    let (file, aside, mut unread) = (made.0.join("s1.jsonl"), made.0.join("aside"), HashSet::new());
    std::fs::rename(&file, &aside).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(!fill(&mut made.1, Duration::from_secs(60), &mut unread).unwrap(), "it does not try it again and again");
    assert_eq!((made.of("s1").total.fresh, made.of("s2").total.fresh, unread.len()), (0, 5, 1));
    assert!(waits(&made.1.conn).unwrap());

    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&aside, &file).unwrap();
    unread.clear();
    assert!(!fill(&mut made.1, Duration::from_secs(60), &mut unread).unwrap());
    assert_eq!((made.of("s1").total.fresh, unread.len()), (10, 0));
    assert!(!waits(&made.1.conn).unwrap());
}

#[test]
fn what_a_session_used_goes_to_teammates() {
    let mut made = Made::new("teammates");
    let [now, earlier]: [String; 2] = ["0 hours", "-3 hours"].map(|ago| {
        made.1.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [ago], |r| r.get(0)).unwrap()
    });
    let mut rows =
        [said("m0", [100, 0, 0, 1]), said("m1", [10, 0, 0, 1]), said("m2", [20, 0, 0, 1]), said("m3", [500, 0, 0, 1])];
    for (row, at) in rows[1..].iter_mut().zip([now.as_str(), &earlier, "2999-01-01T00:00:00Z"]) {
        row["timestamp"] = json!(at);
    }
    made.read(Agent::Claude, "s1.jsonl", &rows);
    let sums = |store: &Store, apart: &dyn Fn(i64) -> bool| {
        used(&store.conn, Past::Hours(24), apart).unwrap().sums(None, None)
    };
    let ours = sums(&made.1, &|_| false);
    assert_eq!(
        (ours.total.tokens, ours.times.iter().filter(|hour| hour.tokens.total() > 0).count()),
        (tokens([30, 0, 0, 2, 0]), 2)
    );

    let mut theirs = Store::open(Path::new(":memory:")).unwrap();
    theirs.update_team(&["a".into()], &[]).unwrap();
    for _ in 0..2 {
        let batch = made.1.changes(0).unwrap();
        theirs.apply("a", &batch).unwrap();
    }
    assert_eq!(of(&theirs.conn, "session:@1/s1").unwrap().unwrap(), made.of("s1"));
    let body: String =
        theirs.conn.query_row("SELECT body FROM node WHERE id = 'session:@1/s1'", [], |r| r.get(0)).unwrap();
    assert_eq!(body, "claude-opus-5-5\n\nclaude", "the numbers are no text to search");
    assert_eq!(sums(&theirs, &|_| false), ours, "with its hours");
    assert_eq!(sums(&theirs, &|n| n == 1).total.tokens, Tokens::default());

    let mut batch = made.1.changes(0).unwrap();
    let row = batch.rows.iter_mut().find(|(id, ..)| id == "session:s1").unwrap();
    row.1.as_mut().unwrap()[1] =
        "m\n\nclaude\nusage x 1 1 1 1 1 m\nusage 5 -7 9999999999999999 1 1 1 <b>\nusage 5 1\nwindow 5\nhello".into();
    theirs.apply("a", &batch).unwrap();
    assert_eq!(
        of(&theirs.conn, "session:@1/s1").unwrap().unwrap().models,
        [(String::new(), tokens([0, 1 << 40, 1, 1, 1]))]
    );
    let before = of(&theirs.conn, "session:@1/s1").unwrap();
    // Deleted there.
    batch.rows.iter_mut().for_each(|row| (row.1, row.2) = (None, Vec::new()));
    theirs.apply("a", &batch).unwrap();
    assert_eq!(of(&theirs.conn, "session:@1/s1").unwrap(), before, "its tokens stay, as there");
}

#[test]
fn the_size_that_claude_code_tells_stays_when_more_is_read() {
    let mut made = Made::new("size");
    let id = "session:s1";
    // The add-on can be faster than the reader.
    sized(&made.1.conn, id, 200_000).unwrap();
    assert_eq!(of(&made.1.conn, id).unwrap(), None);
    made.read(Agent::Claude, "s1.jsonl", &[said("m1", [10, 100, 20, 5])]);
    assert_eq!(made.of("s1").window, Some(Window { used: 135, size: Some(200_000) }));
    sized(&made.1.conn, id, 1_000_000).unwrap();
    let found = written(&made.1.conn, id).unwrap().unwrap().read().unwrap().unwrap();
    assert_eq!((found.used(), found.size), (135, Some(1_000_000)));
}

#[test]
fn another_device_hears_the_account_of_each_answer() {
    let ours = Store::open(Path::new(":memory:")).unwrap();
    let now = live::now();
    for (key, at, tokens) in [("1", now - 60, 5), ("2", now - 10, 7)] {
        let sql = "INSERT INTO usage(key, session, agent, at, model, fresh, cached, written, output, reasoning) VALUES (?1, 'session:a', 'claude', ?2, 'm', ?3, 0, 0, 0, 0)";
        ours.conn.execute(sql, params![key, at, tokens]).unwrap();
    }
    let login = |name: &str| Some(crate::accounts::Login { name: name.into(), ..Default::default() });
    let lines = tell(&ours.conn, "session:a", &vec![(0, login("Ana\nLee")), (now - 30, login("Shop"))]).unwrap();
    let mut theirs = Store::open(Path::new(":memory:")).unwrap();
    let tx = theirs.conn.transaction().unwrap();
    hear(&tx, "session:@1/a", Some(Agent::Claude), lines.iter().map(String::as_str)).unwrap();
    tx.commit().unwrap();
    let mut heard = theirs.conn.prepare("SELECT agent, fresh FROM usage ORDER BY at").unwrap();
    let heard: Vec<(String, i64)> =
        heard.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_>>().unwrap();
    assert_eq!(heard, [("claude/Ana Lee".into(), 5), ("claude/Shop".into(), 7)]);
    let lines = tell(&ours.conn, "session:a", &Vec::new()).unwrap();
    assert!(!lines.iter().any(|line| line.contains(ACCOUNT)), "with one account nobody has to know which");
}
