use super::Kind;
use crate::ingest::{self, patched, unescape_patch};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub(super) const TELLS: &str = "agentmind tell ";
pub(super) const ASKS: &str = "agentmind ask ";
pub(super) const REPLIES: &str = "agentmind reply ";

/// With a command, a file as the agent names it, the words it looks for, or the task of an agent it starts. The files
/// of a patch stand on a line each. Clean it first and put it on one line after that: the filter finds the middle of a
/// key only on lines of its own. Codex writes the input as a text with JSON in it. The text is empty while the input is
/// not known, and only a tool that has no kind of its own is told by its name.
pub fn tool(name: &str, input: &Value) -> (Kind, String) {
    let parsed = input.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let fields = parsed.as_ref().unwrap_or(input);
    let field = |names: &[&str]| names.iter().find_map(|name| fields[*name].as_str()).unwrap_or_default().to_string();
    let (kind, text) = match name.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
        "bash" | "shell" | "powershell" | "execcommand" | "shellcommand" | "localshell" | "runcommand"
        | "executebash" | "executepwsh" | "runterminalcommand" | "runterminalcmd" => {
            let list: Vec<&str> =
                fields["command"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let text = match list[..] {
                [_, flag, command] if flag.starts_with('-') && flag.to_ascii_lowercase().contains('c') => {
                    command.into()
                }
                [] => field(&["command", "cmd", "CommandLine"]),
                _ => list.join(" "),
            };
            (Kind::Ran, text)
        }
        // What was in a file never opens, so no tool that reads one may be missing here.
        "read" | "readfile" | "readfiles" | "readmultiplefiles" | "readcode" | "code" | "fsread" | "view"
        | "viewfile" | "notebookread" | "webfetch" => (
            Kind::Read,
            field(&["file_path", "filePath", "path", "Path", "AbsolutePath", "notebook_path", "url", "target_file"]),
        ),
        "grep" | "glob" | "rg" | "search" | "websearch" | "grepsearch" | "searchweb" => {
            (Kind::Searched, field(&["pattern", "query", "Query", "glob_pattern", "search_term"]))
        }
        "applypatch" | "patch" => {
            let patch = ["patchText", "input", "patch"]
                .iter()
                .find_map(|name| fields[*name].as_str())
                .or(input.as_str())
                .unwrap_or_default();
            (Kind::Changed, patched(&unescape_patch(patch)).collect::<Vec<_>>().join("\n"))
        }
        "edit"
        | "multiedit"
        | "write"
        | "notebookedit"
        | "editfile"
        | "writefile"
        | "create"
        | "strreplace"
        | "fswrite"
        | "fsappend"
        | "deletefile"
        | "delete"
        | "editnotebook"
        | "multistrreplace"
        | "searchreplace"
        | "hashlineedit"
        | "writetofile"
        | "replacefilecontent"
        | "multireplacefilecontent"
        | "sedfile" => (
            Kind::Changed,
            field(&[
                "file_path",
                "filePath",
                "path",
                "Path",
                "notebook_path",
                "targetFile",
                "TargetFile",
                "target_file",
                "target_notebook",
            ]),
        ),
        "task" | "agent" | "subagent" | "spawnagent" => {
            (Kind::Asked, field(&["description", "task", "message", "prompt"]))
        }
        // Gemini CLI documents `activate_skill` with `name`, Cline's docs name `use_skill` but not its fields.
        "skill" | "useskill" | "activateskill" => (
            Kind::Used,
            Some(field(&["skill", "name"]))
                .filter(|skill| !skill.is_empty())
                .map(|skill| format!("the skill {skill}"))
                .unwrap_or_default(),
        ),
        // Claude Code writes to its other sessions, and to its sub-agents, whose ids look like `a3f0…`. Codex has a
        // tool of this name too, only for sub-agents and without `to`.
        "sendmessage" if fields["to"].is_string() => {
            static HELPER: LazyLock<Regex> = LazyLock::new(|| Regex::new("^a[0-9a-f]{12,}$").expect("a valid pattern"));
            let (to, says) = (field(&["to"]), field(&["message"]));
            // Two with the same name are told apart by a sign: `Cart [k3]`.
            let to = to.strip_suffix(']').and_then(|to| to.rsplit_once(" [")).map_or(to.as_str(), |(name, _)| name);
            if HELPER.is_match(to) {
                (Kind::Asked, field(&["summary", "message"]))
            } else {
                (Kind::Used, format!("{TELLS}'{}' '{}'", to.replace('\'', "’"), says.replace('\'', "’")))
            }
        }
        name if name.contains("agentmind")
            && ["asksession", "tellsession", "reply"].iter().any(|tool| name.ends_with(tool)) =>
        {
            let word = |names: &[&str]| field(names).replace('\'', "’");
            let does = match name {
                name if name.ends_with("asksession") => ASKS,
                name if name.ends_with("reply") => REPLIES,
                _ if fields["quiet"] == true => "agentmind tell --quiet ",
                _ => "agentmind tell --notify ",
            };
            let (to, says) = (word(&["session", "exchange"]), word(&["question", "work", "words"]));
            (Kind::Used, format!("{does}'{to}' '{says}'"))
        }
        name if name.contains("agentmind") && name.ends_with("readexchange") => {
            (Kind::Used, format!("agentmind read \"{}\"", field(&["exchange"]).replace('"', "'")))
        }
        name if name.contains("agentmind") && name.ends_with("findsession") => {
            (Kind::Used, format!("agentmind sessions \"{}\"", field(&["words"]).replace('"', "'")))
        }
        name if name.contains("agentmind") && name.ends_with("readsession") => {
            (Kind::Used, format!("agentmind read \"{}\"", field(&["session"]).replace('"', "'")))
        }
        _ => (Kind::Used, String::new()),
    };
    // Most agents have no tool for a skill: they read its file.
    let (kind, text) = match skill_read(kind, &text) {
        Some(folder) => (Kind::Used, format!("the skill {folder}")),
        None => (kind, text),
    };
    let kind = if text.is_empty() && name.eq_ignore_ascii_case("webfetch") { Kind::Used } else { kind };
    // `mcp__<server>__<tool>` is a tool of another program.
    if text.is_empty() && kind == Kind::Used {
        (kind, name.trim_start_matches("mcp__").replace("__", " "))
    } else {
        (kind, text)
    }
}

/// The folder of the skill, for a step that only reads `<folder>/SKILL.md`: by a tool for files, or by a command that
/// does nothing else (`cat`, `sed -n 1,200p`, `Get-Content`). Any other command, or a second file, is no such step.
fn skill_read(kind: Kind, text: &str) -> Option<&str> {
    fn folder(path: &str) -> Option<&str> {
        let mut parts = path.rsplit(['/', '\\']);
        (parts.next()? == "SKILL.md").then_some(())?;
        parts.next().filter(|folder| !folder.is_empty() && *folder != "~")
    }
    match kind {
        Kind::Read => folder(text.trim_matches(['"', '\''])),
        Kind::Ran if !text.contains(['|', '&', ';', '<', '>', '$', '`', '(', '\n']) => {
            let mut words = text.split_whitespace();
            let reader = words.next()?.to_ascii_lowercase();
            ["cat", "sed", "head", "tail", "less", "more", "bat", "type", "get-content", "gc"]
                .contains(&reader.as_str())
                .then_some(())?;
            let mut files = words
                .filter(|word| !word.starts_with('-'))
                .map(|word| word.trim_matches(['"', '\'']))
                .filter(|word| !word.chars().all(|c| c.is_ascii_digit() || ",p+".contains(c)));
            let (file, rest) = (files.next()?, files.next());
            rest.is_none().then(|| folder(file)).flatten()
        }
        _ => None,
    }
}

pub(crate) fn antigravity_call(call: &Value) -> (&str, &Value) {
    let input = ["args", "parameters", "input"].iter().map(|name| &call[*name]).find(|input| input.is_object());
    (call["name"].as_str().unwrap_or("a tool"), input.unwrap_or(&Value::Null))
}

pub(crate) struct Item<'a> {
    pub kind: Kind,
    pub about: String,
    pub output: &'a str,
}

pub(crate) fn codex_item(item: &Value) -> Option<Item<'_>> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    Some(match item["type"].as_str() {
        Some("CommandExecution") => {
            let parsed = list(&item["parsed_cmd"]);
            // What Codex itself takes a command for.
            let (kind, text) = match &parsed[..] {
                [one] if one["type"] == "read" => tool("read", one),
                [one] if one["type"] == "search" => tool("search", one),
                _ => tool("shell", item),
            };
            let (kind, about) = if text.is_empty() { tool("shell", item) } else { (kind, text) };
            Item { kind, about, output: item["aggregated_output"].as_str().unwrap_or_default() }
        }
        Some("WebSearch") => {
            Item { kind: Kind::Searched, about: item["query"].as_str().unwrap_or_default().into(), output: "" }
        }
        Some("McpToolCall") => {
            let name = [&item["server"], &item["tool"]].map(|name| name.as_str().unwrap_or_default()).join(" ");
            let (kind, about) = tool(&name, &item["arguments"]);
            Item { kind, about, output: item["error"]["message"].as_str().unwrap_or_default() }
        }
        Some("CollabAgentToolCall") if item["tool"] == "spawn_agent" => {
            Item { kind: Kind::Asked, about: tool("spawn_agent", item).1, output: "" }
        }
        Some("FileChange") => {
            let files =
                item["changes"].as_object().into_iter().flat_map(|files| files.keys().cloned()).collect::<Vec<_>>();
            Item { kind: Kind::Changed, about: files.join("\n"), output: item["stderr"].as_str().unwrap_or_default() }
        }
        _ => return None,
    })
}

/// Older sessions of Codex say the exit code of a command in words.
pub(crate) fn exits_badly(output: &str) -> bool {
    static CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^(?:Exit code:|Process exited with code) (-?\d+)").expect("a valid pattern"));
    CODE.captures(output).is_some_and(|code| &code[1] != "0")
}

pub(crate) fn copilot_end(d: &Value) -> (bool, &str) {
    let failed = d["success"] == false || d["shellExecution"]["exitCode"].as_i64().is_some_and(|code| code != 0);
    (failed, d["result"]["content"].as_str().or(d["error"]["message"].as_str()).unwrap_or_default())
}

/// It is either a string or a list of parts.
pub(crate) fn texts(content: &Value) -> String {
    ingest::texts(content).collect::<Vec<_>>().join("\n")
}
