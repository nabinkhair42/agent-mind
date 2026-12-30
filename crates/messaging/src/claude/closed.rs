use agentmind::ingest;
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;
use std::time::{Duration, Instant};

/// Claude Code tells its add-on of the end a moment before that is in the transcript.
const WRITES: Duration = Duration::from_secs(2);
/// In bytes. It is read several times, and the whole file can be large.
const END: u64 = 1 << 18;

/// Whether the turn that just ended was cut off because Claude Code closes: its add-on hears the same word as after a
/// stop. `$.turn.abort` leaves no row, so without one the person stopped it.
pub(crate) fn closes(transcript: &Path) -> bool {
    let begun = Instant::now();
    loop {
        if let Some(by_person) = cut(transcript) {
            return !by_person;
        }
        if begun.elapsed() >= WRITES || !transcript.exists() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn cut(transcript: &Path) -> Option<bool> {
    let from = transcript.metadata().ok()?.len().saturating_sub(END);
    // The first row can be half a one, and so can the one that is being written.
    let rows = ingest::open(transcript, from).ok()?.split(b'\n').map_while(Result::ok);
    let rows = rows.filter_map(|row| serde_json::from_slice::<Value>(&row).ok());
    let said = |row: &Value| matches!(row["type"].as_str(), Some("user" | "assistant")) && row["isSidechain"] != true;
    ingest::cut_by_person(&rows.filter(said).last()?)
}

#[cfg(test)]
mod tests {
    use crate::claude_ended;
    use agentmind::store::Store;
    use agentmind::turns::{self, Why};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn only_a_stop_of_the_person_holds_the_queue_and_not_a_program_that_closes() {
        let file = std::env::temp_dir().join(format!("agentmind-closed-{}.jsonl", std::process::id()));
        let store = Store::open(Path::new(":memory:")).unwrap();
        let sql =
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, 'a', '/w', '', 0)";
        store.conn.execute(sql, [file.to_str().unwrap()]).unwrap();
        let ends = |row: serde_json::Value| {
            let asks = json!({ "type": "user", "message": { "content": "Fix the cart" } });
            std::fs::write(&file, format!("{asks}\n{row}\n")).unwrap();
            claude_ended(&store, "a", "aborted").unwrap();
            turns::paused(&store.conn).unwrap().get("a").map(|pause| pause.why)
        };
        let words = json!({ "content": [{ "type": "text", "text": "[Request interrupted by user]" }] });
        assert_eq!(ends(json!({ "type": "user", "message": words, "interruptedByShutdown": true })), None);
        assert_eq!(ends(json!({ "type": "user", "message": words })), Some(Why::Stopped));
        turns::go_on(&store.conn, "a").unwrap();
        let answers = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "I look" }] } });
        assert_eq!(ends(answers), Some(Why::Stopped), "a stop from AgentMind leaves no row");
        std::fs::remove_file(file).unwrap();
    }
}
