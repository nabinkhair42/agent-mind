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

fn end(transcript: &Path) -> Option<impl Iterator<Item = Value> + use<>> {
    let from = transcript.metadata().ok()?.len().saturating_sub(END);
    // The first row can be half a one, and so can the one that is being written.
    let rows = ingest::open(transcript, from).ok()?.split(b'\n').map_while(Result::ok);
    Some(rows.filter_map(|row| serde_json::from_slice(&row).ok()))
}

/// Whether Claude's own app wrote the last row that names a program.
pub(crate) fn in_app(transcript: &Path) -> bool {
    let named = |row: Value| Some(row["entrypoint"].as_str()?.starts_with("claude-desktop"));
    end(transcript).and_then(|rows| rows.filter_map(named).last()).unwrap_or(false)
}

fn cut(transcript: &Path) -> Option<bool> {
    let rows = end(transcript)?;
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
        let wrote = |from: &str| json!({ "type": "user", "entrypoint": from }).to_string();
        for (rows, app) in
            [([wrote("cli"), wrote("claude-desktop")], true), ([wrote("claude-desktop"), wrote("cli")], false)]
        {
            std::fs::write(&file, rows.join("\n")).unwrap();
            assert_eq!(super::in_app(&file), app);
        }
        std::fs::remove_file(file).unwrap();
    }
}
