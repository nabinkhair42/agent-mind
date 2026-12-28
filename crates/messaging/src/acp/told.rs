use agentmind::live::Permission;
use agentmind::steps::Kind;
use serde_json::Value;

/// What each provider calls the command and the file that a tool gets.
const COMMAND: [&str; 4] = ["command", "CommandLine", "command_line", "cmd"];
const FILE: [&str; 7] = ["path", "file_path", "filePath", "TargetFile", "targetFile", "AbsolutePath", "url"];
const WORDS: [&str; 5] = ["pattern", "query", "Query", "searchTerm", "url"];

fn field(call: &Value, names: &[&str]) -> Option<String> {
    let input = &call["rawInput"];
    names.iter().find_map(|name| match &input[*name] {
        Value::Array(words) => Some(words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")),
        value => value.as_str().map(String::from),
    })
}

fn files(call: &Value) -> Vec<String> {
    let list = |name: &str| {
        call[name]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["path"].as_str())
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let mut files = [list("locations"), list("content")].concat();
    files.extend(field(call, &FILE).filter(|_| files.is_empty()));
    let mut seen = Vec::new();
    files.retain(|file| {
        !seen.contains(file) && {
            seen.push(file.clone());
            true
        }
    });
    files
}

/// Several files stand on a line each.
pub fn tool(call: &Value) -> (Kind, String) {
    let title = || call["title"].as_str().unwrap_or_default().trim_matches('`').to_string();
    let files = files(call).join("\n");
    match call["kind"].as_str() {
        Some("execute") => (Kind::Ran, field(call, &COMMAND).unwrap_or_else(title)),
        Some("read" | "fetch") if !files.is_empty() => (Kind::Read, files),
        Some("edit" | "delete" | "move") if !files.is_empty() => (Kind::Changed, files),
        Some("search") => (Kind::Searched, field(call, &WORDS).unwrap_or_else(title)),
        // Cursor names a sub-agent only in the input.
        _ if call["rawInput"]["_toolName"] == "task" => {
            (Kind::Asked, field(call, &["description"]).unwrap_or_else(title))
        }
        _ => (Kind::Used, title()),
    }
}

/// What a command is for, in the agent's words.
pub fn why(call: &Value) -> String {
    field(call, &["description"]).filter(|_| call["kind"] == "execute").unwrap_or_default()
}

pub fn output(call: &Value) -> String {
    let parts = call["content"].as_array().into_iter().flatten().filter_map(|part| part["content"]["text"].as_str());
    let shown = parts.collect::<Vec<_>>().join("\n");
    let raw = &call["rawOutput"];
    let said = raw
        .as_str()
        .or_else(|| ["content", "combinedOutput", "stdout", "output"].iter().find_map(|name| raw[*name].as_str()));
    if shown.is_empty() { said.unwrap_or_default().into() } else { shown }
}

/// The answers that a request offers for "yes, this once" and "no, this once". None for a question with other choices:
/// one of Cursor's looks like a permission with several ways to allow it.
pub fn answers(options: &Value) -> Option<[String; 2]> {
    let one = |kind: &str| {
        let mut all = options
            .as_array()?
            .iter()
            .filter(|option| option["kind"] == kind)
            .filter_map(|option| option["optionId"].as_str());
        all.next().filter(|_| all.next().is_none()).map(String::from)
    };
    Some([one("allow_once")?, one("reject_once")?])
}

/// What the agent asks, with everything that would happen.
pub fn permission(id: String, call: &Value, options: &Value) -> Permission {
    let open = answers(options).is_some();
    let (kind, about) = tool(call);
    let title = call["title"].as_str().unwrap_or_default();
    let mut text = Vec::new();
    if kind == Kind::Ran {
        text.push(about.clone());
    } else if !title.is_empty() && title != about {
        text.push(title.into());
    }
    // The command stands above, and a description says nothing about what happens. The last two are Grok Build's own.
    let hidden = |name: &str, value: &Value| {
        kind == Kind::Ran
            && (COMMAND.contains(&name)
                || matches!(name, "description" | "commands" | "variant")
                || name == "is_background" && value == false)
    };
    for (name, value) in call["rawInput"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, value)| !hidden(name, value) && !value.is_null())
    {
        text.push(value.as_str().map_or_else(|| format!("{name}: {value}"), |words| format!("{name}: {words}")));
    }
    for part in call["content"].as_array().into_iter().flatten() {
        match part["type"].as_str() {
            Some("diff") => {
                let (path, old, new) = (
                    part["path"].as_str().unwrap_or_default(),
                    part["oldText"].as_str(),
                    part["newText"].as_str().unwrap_or_default(),
                );
                text.push(path.into());
                text.extend(old.into_iter().flat_map(str::lines).map(|line| format!("- {line}")));
                text.extend(new.lines().map(|line| format!("+ {line}")));
            }
            _ => text.extend(part["content"]["text"].as_str().map(String::from)),
        }
    }
    if !open {
        text.extend(
            options
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|option| Some(format!("- {}", option["name"].as_str()?))),
        );
    }
    Permission {
        id,
        open,
        lasting: None,
        question: !open,
        kind,
        about: if matches!(kind, Kind::Read | Kind::Changed) { about.replace('\n', ", ") } else { about },
        text: text.join("\n"),
        asks: Vec::new(),
        reads: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tool_call_of_each_provider_is_understood() {
        let call = |kind: &str, title: &str, input: Value| json!({ "kind": kind, "title": title, "rawInput": input });
        for (call, wanted) in [
            (call("execute", "`ls`", json!({ "command": "ls -la" })), (Kind::Ran, "ls -la")),
            (call("execute", "ls", json!({ "CommandLine": "ls", "Cwd": "/w" })), (Kind::Ran, "ls")),
            (call("execute", "`echo hi`", Value::Null), (Kind::Ran, "echo hi")),
            (call("read", "Read", json!({ "path": "/w/a.rs" })), (Kind::Read, "/w/a.rs")),
            (call("search", "Find", json!({ "pattern": "fn main" })), (Kind::Searched, "fn main")),
            (
                call("other", "Task", json!({ "_toolName": "task", "description": "Look around" })),
                (Kind::Asked, "Look around"),
            ),
            (call("other", "Run a workflow", json!({})), (Kind::Used, "Run a workflow")),
            (
                json!({ "kind": "edit", "title": "Edit", "locations": [{ "path": "/w/a.rs", "line": 1 }], "content": [{ "type": "diff", "path": "/w/a.rs" }] }),
                (Kind::Changed, "/w/a.rs"),
            ),
            (
                json!({ "kind": "edit", "locations": [{ "path": "/w/a, b.rs" }, { "path": "/w/c.rs" }] }),
                (Kind::Changed, "/w/a, b.rs\n/w/c.rs"),
            ),
        ] {
            assert_eq!(tool(&call), (wanted.0, wanted.1.into()));
        }
    }

    #[test]
    fn a_question_shows_all_that_would_happen_and_only_a_plain_one_has_buttons() {
        let option = |id: &str, kind: &str| json!({ "optionId": id, "name": id, "kind": kind });
        let plain = json!([option("always", "allow_always"), option("yes", "allow_once"), option("no", "reject_once")]);
        assert_eq!(answers(&plain), Some(["yes".into(), "no".into()]), "never for always");
        let edit = json!({ "kind": "edit", "title": "Run edit_file?", "content": [{ "type": "diff", "path": "a.txt", "oldText": "one", "newText": "two" }], "rawInput": { "AllowMultiple": false } });
        let asked = permission("x".into(), &edit, &plain);
        assert_eq!(
            (asked.open, asked.question, asked.kind, asked.about.as_str()),
            (true, false, Kind::Changed, "a.txt")
        );
        assert_eq!(asked.text, "Run edit_file?\nAllowMultiple: false\na.txt\n- one\n+ two");
        let move_ = json!({ "kind": "move", "locations": [{ "path": "a.txt" }, { "path": "b.txt" }] });
        assert_eq!(permission("x".into(), &move_, &plain).about, "a.txt, b.txt");
        let run = json!({ "kind": "execute", "title": "List", "rawInput": { "command": "ls", "description": "Harmless", "cwd": "/w" } });
        assert_eq!(permission("x".into(), &run, &plain).text, "ls\ncwd: /w");
        // As Grok Build 2.0.25 asked it.
        let grok = |background: bool| {
            let input = json!({ "variant": "Bash", "command": "ls", "description": "Look around", "is_background": background });
            let content = json!([{ "type": "content", "content": { "type": "text", "text": "Look around" } }]);
            let call = json!({ "kind": "execute", "title": "Execute `ls`", "rawInput": input, "content": content });
            (permission("x".into(), &call, &plain).text, why(&call))
        };
        assert_eq!(grok(false), ("ls\nLook around".into(), "Look around".into()));
        assert_eq!(grok(true).0, "ls\nis_background: true\nLook around");
        // Cursor's own questions come this way too. None of the choices is a permission.
        let choices = json!([option("red", "allow_once"), option("blue", "allow_once"), option("skip", "reject_once")]);
        let asked = permission("x".into(), &json!({ "title": "Which color?" }), &choices);
        assert_eq!((asked.open, asked.question, asked.text.as_str()), (false, true, "- red\n- blue\n- skip"));
    }
}
