//! For the shared app server and for a program of AgentMind.

use agentmind::live::{self, Answer, AskedQuestion, Blocked, Choice, Did, Permission, Said, now, permission, uses};
use agentmind::steps::Kind;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Default)]
pub struct Told {
    /// When a follow-up joins, Codex cuts off what it writes and does not say so: the next thing ends it.
    writes: Option<String>,
    /// By the id of each change of files. The question about one only names it.
    changes: HashMap<String, Value>,
    asks: HashMap<String, String>,
    cwd: String,
    tries: bool,
}

/// Only to be read: Codex has a way to allow it once, `/approve`, in its own terminal, and documents none for programs. Codex
/// calls this message unstable, so one of another form is left out.
fn blocked(params: &Value) -> Option<Blocked> {
    let action = &params["action"];
    let text = |name: &str| action[name].as_str().map(String::from);
    let all = |name: &str, with: &str| {
        let parts = action[name].as_array()?.iter().filter_map(Value::as_str);
        Some(parts.collect::<Vec<_>>().join(with))
    };
    let (kind, text) = match action["type"].as_str()? {
        "command" => (Kind::Ran, text("command")?),
        "execve" => (Kind::Ran, all("argv", " ")?),
        "applyPatch" => (Kind::Changed, all("files", "\n")?),
        "networkAccess" => (Kind::Used, text("target")?),
        "mcpToolCall" => (Kind::Used, format!("{} {}", text("server")?, text("toolName")?)),
        _ => return None,
    };
    let reason = params["review"]["rationale"].as_str().unwrap_or_default().into();
    let (id, tool) = (params["reviewId"].as_str()?.into(), action["type"].as_str()?.into());
    Some(Blocked { id, kind, tool, text, reason, open: false })
}

impl Told {
    pub fn new(cwd: &str) -> Self {
        Self { cwd: cwd.into(), ..Self::default() }
    }

    /// What the turn said to its end is in its transcript.
    pub fn joined(&mut self, turn: &Value) -> Vec<(Did, i64)> {
        let mut out = vec![(Did::Rested, now())];
        if turn["status"] == "inProgress" {
            out.push((Did::Began, turn["startedAt"].as_i64().unwrap_or_else(now)));
            out.extend(at(named(turn), &Value::Null));
            let said = |item: &&Value| item["type"] == "agentMessage" && !item["completedAtMs"].is_null();
            for item in turn["items"].as_array().into_iter().flatten().filter(|item| !said(item)) {
                out.extend(at(self.began(item), &item["startedAtMs"]));
                if !item["completedAtMs"].is_null() {
                    out.extend(at(self.ended(item), &item["completedAtMs"]));
                }
            }
        }
        out
    }

    pub fn message(&mut self, message: &Value) -> Vec<(Did, i64)> {
        let params = &message["params"];
        let text = |name: &str| params[name].as_str().unwrap_or_default().to_string();
        let (id, part) = (text("itemId"), format!("{}/{}", text("itemId"), params["summaryIndex"]));
        let method = message["method"].as_str().unwrap_or_default();
        let reached = method.starts_with("item/") && std::mem::take(&mut self.tries);
        let mut did = match method {
            "turn/started" => [vec![Did::Began], named(&params["turn"])].concat(),
            "turn/completed" => {
                *self = Self { cwd: std::mem::take(&mut self.cwd), ..Self::default() };
                vec![Did::Over]
            }
            "item/started" => self.began(&params["item"]),
            "item/completed" => self.ended(&params["item"]),
            "item/agentMessage/delta" => vec![Did::Says { id, text: text("delta"), more: true }],
            "item/reasoning/summaryPartAdded" => {
                let mut out: Vec<Did> = self
                    .writes
                    .take_if(|writes| writes.starts_with(&format!("{id}/")))
                    .map(Did::Ends)
                    .into_iter()
                    .collect();
                out.extend(self.writes(Did::Thinks { id: part.clone(), text: String::new(), more: false }, part));
                out
            }
            "item/reasoning/summaryTextDelta" => vec![Did::Thinks { id: part, text: text("delta"), more: true }],
            "serverRequest/resolved" => {
                let id = params["requestId"].to_string();
                vec![Did::Ends(self.asks.remove(&id).unwrap_or(format!("ask/{id}")))]
            }
            "item/commandExecution/requestApproval"
            | "item/fileChange/requestApproval"
            | "item/tool/requestUserInput" => {
                // The server counts its requests anew when it starts, so the name holds the item too.
                let asked = self.wants(
                    format!("ask/{}/{id}", message["id"]),
                    params,
                    message["method"] == "item/commandExecution/requestApproval",
                );
                self.asks.insert(message["id"].to_string(), asked.id.clone());
                vec![Did::Wants(asked)]
            }
            "item/autoApprovalReview/completed" if params["review"]["status"] == "denied" => {
                blocked(params).map(Did::Blocked).into_iter().collect()
            }
            // Codex never gives up by itself while it has no connection.
            "error" if params["willRetry"] == true => {
                self.tries = true;
                let words = params["error"]["message"].as_str().unwrap_or("Reconnecting...");
                vec![Did::Word(words.replace("...", "…"))]
            }
            // The terminal answers these. Somebody who joins later gets them again.
            method
                if ["/requestApproval", "/requestUserInput", "/elicitation/request"]
                    .iter()
                    .any(|end| method.ends_with(end)) =>
            {
                vec![Did::Asks(format!("ask/{}", message["id"]))]
            }
            _ => Vec::new(),
        };
        if reached {
            did.insert(0, Did::Word(String::new()));
        }
        at(did, &message["emittedAtMs"])
    }

    /// The question of a sub-agent about a change of files only names the change.
    pub fn helper(&mut self, item: &Value) {
        if item["type"] == "fileChange" {
            self.changes.insert(item["id"].as_str().unwrap_or_default().into(), item["changes"].clone());
        }
    }

    /// With all that would happen after a yes. No answer from here where a yes would hold for longer.
    fn wants(&self, id: String, params: &Value, command: bool) -> Permission {
        if params["questions"].is_array() {
            return Permission { asks: questions(params), ..permission(&id, "request_user_input", params) };
        }
        const KNOWN: [&str; 13] = [
            "threadId",
            "turnId",
            "itemId",
            "startedAtMs",
            "approvalId",
            "environmentId",
            "kind",
            "command",
            "commandActions",
            "proposedExecpolicyAmendment",
            "proposedNetworkPolicyAmendments",
            "availableDecisions",
            "cwd",
        ];
        let line = params["command"].as_str();
        let rest = params
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, value)| !value.is_null() && !KNOWN.contains(&name.as_str()));
        let rest = rest
            .map(|(name, value)| format!("{name}: {}", value.as_str().map_or_else(|| value.to_string(), String::from)));
        if command {
            let text = line
                .map(String::from)
                .into_iter()
                .chain(rest)
                .chain(params["cwd"].as_str().filter(|cwd| *cwd != self.cwd).map(|cwd| format!("cwd: {cwd}")))
                .collect::<Vec<_>>()
                .join("\n");
            let offers =
                |what: &str| params["availableDecisions"].as_array().map(|all| all.iter().any(|one| one == what));
            let once = offers("accept").unwrap_or(true);
            let plain = matches!(params["kind"].as_str(), None | Some("command"))
                && (line.is_some() || !params["networkApprovalContext"].is_null());
            return Permission {
                id,
                open: once && plain,
                lasting: (offers("acceptForSession") == Some(true)).then(|| same(params)),
                question: false,
                kind: Kind::Ran,
                about: line.unwrap_or_default().into(),
                text,
                asks: Vec::new(),
                reads: Vec::new(),
            };
        }
        let files = self
            .changes
            .get(params["itemId"].as_str().unwrap_or_default())
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let paths: Vec<&str> = files.iter().filter_map(|file| file["path"].as_str()).collect();
        let shown = files.iter().map(|file| {
            let to = file["kind"]["move_path"]
                .as_str()
                .or(file["kind"]["movePath"].as_str())
                .map_or(String::new(), |to| format!(" to {to}"));
            format!(
                "{} {}{to}\n{}",
                file["kind"]["type"].as_str().unwrap_or_default(),
                file["path"].as_str().unwrap_or_default(),
                file["diff"].as_str().unwrap_or_default()
            )
        });
        let text = shown.chain(rest).collect::<Vec<_>>().join("\n");
        Permission {
            id,
            open: !files.is_empty() && params["grantRoot"].is_null(),
            lasting: Some(format!("All changes to {}", paths.join(", "))),
            question: false,
            kind: Kind::Changed,
            about: paths.join(", "),
            text,
            asks: Vec::new(),
            reads: Vec::new(),
        }
    }

    fn began(&mut self, item: &Value) -> Vec<Did> {
        let text = |name: &str| item[name].as_str().unwrap_or_default();
        let id = text("id");
        let used = match text("type") {
            "agentMessage" => {
                return self.writes(Did::Says { id: id.into(), text: text("text").into(), more: false }, id.into());
            }
            // Each part of the summary gets a text of its own. Before the first one there is nothing to show.
            "reasoning" => return thought(item).map_or_else(Vec::new, |(id, thinks)| self.writes(thinks, id)),
            "commandExecution" => {
                // The command itself, without the shell that runs it.
                let parts: Vec<&str> = item["commandActions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["command"].as_str())
                    .collect();
                Some((
                    "exec_command".into(),
                    json!({ "cmd": if parts.is_empty() { text("command").into() } else { parts.join(" && ") } }),
                ))
            }
            "fileChange" => {
                self.helper(item);
                let changes = item["changes"].as_array().into_iter().flatten();
                let paths: Vec<&str> = changes.filter_map(|change| change["path"].as_str()).collect();
                Some(("edit_file".into(), json!({ "path": paths.join("\n") })))
            }
            "mcpToolCall" => Some((format!("mcp__{}__{}", text("server"), text("tool")), item["arguments"].clone())),
            "dynamicToolCall" => Some((text("tool").into(), item["arguments"].clone())),
            "collabAgentToolCall" => Some((text("tool").into(), json!({ "message": item["prompt"] }))),
            "webSearch" => Some(("web_search".into(), json!({ "query": item["query"] }))),
            "imageView" => Some(("view".into(), json!({ "path": item["path"] }))),
            _ => None,
        };
        let mut out = self.cut();
        out.extend(used.map(|(name, input): (String, Value)| uses(id, &name, &input)));
        out
    }

    /// The end of an item holds all of it, also what came before AgentMind joined.
    fn ended(&mut self, item: &Value) -> Vec<Did> {
        let text = |name: &str| item[name].as_str().unwrap_or_default().to_string();
        let (id, whole) = match item["type"].as_str() {
            Some("agentMessage") => (text("id"), Some(Did::Says { id: text("id"), text: text("text"), more: false })),
            Some("reasoning") => thought(item).map_or((text("id"), None), |(id, thinks)| (id, Some(thinks))),
            _ => (text("id"), None),
        };
        self.writes.take_if(|writes| *writes == id);
        // The same words as in a transcript, see `steps::codex_item`.
        let failed = matches!(item["status"].as_str(), Some("failed" | "declined"))
            || item["exitCode"].as_i64().is_some_and(|code| code != 0);
        let output = ["aggregatedOutput", "error"]
            .iter()
            .find_map(|name| item[name].as_str().or(item[name]["message"].as_str()))
            .unwrap_or_default();
        whole
            .into_iter()
            .chain([if failed { Did::Fails { id, output: output.into() } } else { Did::Ends(id) }])
            .collect()
    }

    fn writes(&mut self, did: Did, id: String) -> Vec<Did> {
        let mut out = self.cut();
        self.writes = Some(id);
        out.push(did);
        out
    }

    /// The model writes it again, so it goes. Its last word could also be a piece of a secret.
    fn cut(&mut self) -> Vec<Did> {
        let Some(id) = self.writes.take() else { return Vec::new() };
        vec![Did::Says { id: id.clone(), text: String::new(), more: false }, Did::Ends(id)]
    }
}

/// None when one of them wants a secret: that is typed where nobody else sees it.
fn questions(params: &Value) -> Vec<AskedQuestion> {
    let all = params["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
    if all.iter().any(|one| one["isSecret"] == true) {
        return Vec::new();
    }
    let text = |from: &Value, name: &str| from[name].as_str().unwrap_or_default().to_string();
    let question = |one: &Value| {
        let choice = |option: &Value| Choice {
            value: text(option, "label"),
            name: text(option, "label"),
            about: text(option, "description"),
        };
        let choices: Vec<Choice> = one["options"].as_array().into_iter().flatten().map(choice).collect();
        AskedQuestion {
            key: text(one, "id"),
            text: text(one, "question"),
            own: one["isOther"] == true || choices.is_empty(),
            choices,
            ..AskedQuestion::default()
        }
    };
    all.iter().map(question).collect()
}

/// None when that was not offered.
pub fn given(asked: &Permission, answer: &Answer) -> Option<Value> {
    if !asked.takes(answer) {
        return None;
    }
    match answer {
        Answer::Allow => Some(json!({ "decision": "accept" })),
        Answer::AllowSession => Some(json!({ "decision": "acceptForSession" })),
        Answer::Deny => Some(json!({ "decision": "decline" })),
        Answer::Says(all) => answers(asked, all),
    }
}

/// The answers as Codex's own terminal writes them (`request_user_input/mod.rs`): own words are a note.
fn answers(asked: &Permission, said: &[Said]) -> Option<Value> {
    let one = |one: live::Told| {
        let mut all: Vec<String> = one.picked.into_iter().map(String::from).collect();
        if !one.words.is_empty() {
            all.extend((!one.question.choices.is_empty()).then(|| "None of the above".into()));
            all.push(format!("user_note: {}", one.words));
        }
        (one.question.key.clone(), json!({ "answers": all }))
    };
    Some(json!({ "answers": asked.told(said)?.into_iter().map(one).collect::<serde_json::Map<_, _>>() }))
}

/// Codex keeps this only in memory: the cache of its `sandboxing.rs`, and the hosts of its `network_approval.rs`.
fn same(params: &Value) -> String {
    let network = &params["networkApprovalContext"];
    match (network["protocol"].as_str(), network["host"].as_str()) {
        (Some(protocol), Some(host)) => format!("Connections to {protocol}://{host}"),
        _ => "This same command in the same folder".into(),
    }
}

fn named(turn: &Value) -> Vec<Did> {
    turn["id"].as_str().map(|id| Did::Turn(id.into())).into_iter().collect()
}

fn thought(item: &Value) -> Option<(String, Did)> {
    let parts = item["summary"].as_array()?;
    let id = format!("{}/{}", item["id"].as_str()?, parts.len().checked_sub(1)?);
    Some((id.clone(), Did::Thinks { id, text: parts.last()?.as_str()?.into(), more: false }))
}

fn at(did: Vec<Did>, ms: &Value) -> Vec<(Did, i64)> {
    let at = ms.as_i64().map_or_else(now, |ms| ms / 1000);
    did.into_iter().map(|did| (did, at)).collect()
}

#[cfg(test)]
mod tests;
