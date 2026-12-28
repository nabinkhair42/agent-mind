//! The folder of a session whose rows do not name it: Cursor and version 2 of Grok Build name the folder of a project after its
//! path, and Antigravity has it in a database of its own.

use crate::cursor::{LOGS, look_up, tools};
use crate::kiro::name;
use crate::pictures::here;
use serde_json::Value;
use std::io::Result;
use std::path::{Path, PathBuf};

/// A path as Cursor writes it: one `-` for whatever is no letter and no digit.
fn short(path: &str) -> String {
    let parts = path.split(|c: char| !c.is_ascii_alphanumeric()).filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join("-")
}

/// The name of the project that a transcript of Cursor's lies in.
fn project(transcript: &Path) -> Option<String> {
    let logs = transcript.ancestors().find(|folder| folder.ends_with(LOGS))?;
    Some(short(&name(logs, 1))).filter(|name| !name.is_empty())
}

/// The folder that a transcript of Cursor's belongs to, when exactly one here fits its name.
pub(crate) fn of_project(transcript: &Path) -> Option<String> {
    let name = project(transcript)?;
    if !cfg!(windows) {
        return only(Path::new("/"), &name);
    }
    let (drive, rest) = name.split_once('-').filter(|(drive, _)| drive.len() == 1)?;
    only(Path::new(&format!("{drive}:\\")), rest)
}

/// Nothing also where a folder cannot be read, because another one could fit there.
fn only(root: &Path, name: &str) -> Option<String> {
    let mut found = Vec::new();
    fits(root, name, &mut found).ok()?;
    match &found[..] {
        [one] => one.to_str().map(String::from),
        _ => None,
    }
}

/// Goes only into the folders with which the name begins, so it looks at few.
fn fits(folder: &Path, name: &str, found: &mut Vec<PathBuf>) -> Result<()> {
    if name.is_empty() {
        found.push(folder.into());
    }
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let own = short(&entry.file_name().to_string_lossy());
        let (path, rest) = (entry.path(), name.strip_prefix(&own));
        // One without a letter or a digit leaves no trace in the name. A link to a folder above it would have no end.
        let inside = if own.is_empty() { entry.file_type()?.is_dir() } else { rest.is_some() && path.is_dir() };
        let rest =
            rest.and_then(|rest| if own.is_empty() || rest.is_empty() { Some(rest) } else { rest.strip_prefix('-') });
        if let Some(rest) = rest.filter(|_| inside) {
            fits(&path, rest, found)?;
        }
    }
    Ok(())
}

/// The same from what a tool of the agent was asked for, such as the file that it edited: the folder around that which has the
/// name of the project.
pub(crate) fn of_row(transcript: &Path, row: &Value) -> Option<String> {
    let mut named = tools(row)
        .flat_map(|tool| [&tool.input["working_directory"], &tool.input["path"]])
        .filter_map(|path| Path::new(path.as_str()?).is_absolute().then_some(path.as_str()?))
        .peekable();
    named.peek()?;
    let name = project(transcript)?;
    named.find_map(|path| {
        Path::new(path).ancestors().filter_map(Path::to_str).find(|folder| short(folder) == name).map(String::from)
    })
}

/// The first folder that Antigravity opened a conversation in: `<app>/brain/<id>/.system_generated/logs/transcript.jsonl`.
pub(crate) fn of_antigravity(transcript: &Path, id: &str) -> Option<String> {
    let app = transcript.ancestors().nth(5)?;
    let row = "SELECT workspace_uris FROM conversation_summaries WHERE conversation_id = ?1";
    let listed = look_up(&app.join("conversation_summaries.db"), row, id).unwrap_or_default();
    let listed = listed[0].as_str().and_then(|uri| uri.strip_prefix("file://")).map(decoded);
    // One over the Agent Client Protocol has it only here.
    let noted = || {
        let about = std::fs::read(app.join("conversations").join(format!("{id}.meta"))).ok()?;
        serde_json::from_slice::<Value>(&about).ok()?["cwd"].as_str().map(String::from)
    };
    let folder = here(&listed.or_else(noted)?).filter(|folder| folder.is_dir())?;
    folder.to_str().map(String::from)
}

/// The path in an address, in which other signs are written as `%20`.
pub fn decoded(text: &str) -> String {
    let (mut bytes, mut rest) = (Vec::with_capacity(text.len()), text.as_bytes());
    while let Some((first, more)) = rest.split_first() {
        let sign =
            (*first == b'%').then(|| u8::from_str_radix(std::str::from_utf8(more.get(..2)?).ok()?, 16).ok()).flatten();
        bytes.push(sign.unwrap_or(*first));
        rest = if sign.is_some() { &more[2..] } else { more };
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::{Agent, Ingester};
    use crate::store::Store;
    use serde_json::json;
    use std::fs;

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agentmind-folder-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn projects(store: &Store) -> Vec<(String, String)> {
        let sql = "SELECT s.id, p.label FROM edge e JOIN node s ON s.id = e.src JOIN node p ON p.id = e.dst WHERE e.rel = 'in' ORDER BY s.id";
        let mut rows = store.conn.prepare(sql).unwrap();
        rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|row| row.unwrap()).collect()
    }

    /// As an older AgentMind left the graph: it had read everything, and knew no folder.
    fn forget(store: Store, dir: &Path) -> Store {
        store.conn.execute_batch("DELETE FROM meta WHERE key = 'session_folders'").unwrap();
        drop(store);
        Store::open(&dir.join("t.db")).unwrap()
    }

    #[test]
    fn a_name_counts_only_where_one_folder_fits() {
        let dir = place("names");
        for folder in ["work/my-shop/src", "work/my/other", ".config/a_b.c", "home/日本/shop"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let only =
            |name: &str| only(&dir, name).map(|found| Path::new(&found).strip_prefix(&dir).unwrap().to_path_buf());
        assert_eq!(only("work-my-shop"), Some("work/my-shop".into()));
        assert_eq!(only("config-a-b-c"), Some(".config/a_b.c".into()));
        assert_eq!(only("work-my-sho"), None);
        assert_eq!(only("home-shop"), Some("home/日本/shop".into()));
        assert_eq!(only("home"), None, "the folder in it has the same name");
        fs::create_dir_all(dir.join("work/my/shop")).unwrap();
        assert_eq!(only("work-my-shop"), None, "it could be either");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_a_tool_was_asked_for_names_the_folder() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let log = |project: &str| Path::new("/h/.cursor/projects").join(project).join(LOGS).join("a/a.jsonl");
        let row = |key: &str, path: &str| json!({"role":"assistant","message":{"content":[{"type":"tool_use","name":"x","input":{key:path}}]}});
        let project = if cfg!(windows) { "c-none-my-shop".replacen('c', "C", 1) } else { "none-my-shop".into() };
        let shop = format!("{root}none/my_shop");
        for (key, path) in [("path", format!("{shop}/src/cart.rs")), ("working_directory", shop.clone())] {
            let found = of_row(&log(&project), &row(key, &path));
            assert_eq!(found.map(|found| found.replace('\\', "/")), Some(shop.replace('\\', "/")));
        }
        assert_eq!(of_row(&log(&project), &row("path", "src/cart.rs")), None);
        assert_eq!(of_row(&log(&project), &row("path", &format!("{root}none/other/a.rs"))), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_session_of_cursor_gets_the_folder_that_its_project_is_named_after() {
        let dir = place("cursor");
        let shop = dir.join("my shop");
        let log = dir.join(".cursor/projects").join(short(shop.to_str().unwrap())).join(LOGS).join("a/a.jsonl");
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&log, "{\"role\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"<user_query>Fix it</user_query>\"}]}}\n").unwrap();
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        Ingester::new().file(&mut store, Agent::Cursor, &log).unwrap();
        assert_eq!(projects(&store), [("session:a".into(), "local/unknown".into())]);

        fs::create_dir_all(&shop).unwrap();
        let mut store = forget(store, &dir);
        assert!(Ingester::new().file(&mut store, Agent::Cursor, &log).unwrap());
        assert_eq!(projects(&store), [("session:a".into(), "local/my shop".into())]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_conversation_of_antigravity_gets_the_folder_that_it_was_opened_in() {
        let dir = place("antigravity");
        let (app, shop) = (dir.join("antigravity"), dir.join("my shop"));
        let log = |id: &str| app.join("brain").join(id).join(".system_generated/logs/transcript.jsonl");
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        for id in ["a", "b", "c"] {
            fs::create_dir_all(log(id).parent().unwrap()).unwrap();
            let row = json!({"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-01-02T03:04:05.000Z","content":"Fix it"});
            fs::write(log(id), format!("{row}\n")).unwrap();
            Ingester::new().file(&mut store, Agent::Antigravity, &log(id)).unwrap();
        }
        assert!(projects(&store).iter().all(|(_, project)| project == "local/unknown"));

        fs::create_dir_all(&shop).unwrap();
        fs::create_dir_all(app.join("conversations")).unwrap();
        let path = shop.to_str().unwrap().replace('\\', "/").replace(' ', "%20");
        let uri = format!("file://{}{path}", if cfg!(windows) { "/" } else { "" });
        let theirs = rusqlite::Connection::open(app.join("conversation_summaries.db")).unwrap();
        theirs.execute_batch("CREATE TABLE conversation_summaries(conversation_id TEXT PRIMARY KEY, title TEXT, workspace_uris TEXT)").unwrap();
        let listed = json!([uri, "file:///none/other"]).to_string();
        theirs
            .execute(
                "INSERT INTO conversation_summaries VALUES ('a', 'x', ?1), ('c', 'x', '[\"file:///none/gone\"]')",
                [listed],
            )
            .unwrap();
        theirs.close().unwrap();
        fs::write(app.join("conversations/b.meta"), json!({ "cwd": shop }).to_string()).unwrap();

        let mut store = forget(store, &dir);
        for id in ["a", "b", "c"] {
            Ingester::new().file(&mut store, Agent::Antigravity, &log(id)).unwrap();
        }
        let of = |id: &str, project: &str| (format!("session:{id}"), format!("local/{project}"));
        assert_eq!(projects(&store), [of("a", "my shop"), of("b", "my shop"), of("c", "unknown")]);
        drop(store); // Windows does not delete an open file.
        fs::remove_dir_all(dir).unwrap();
    }
}
