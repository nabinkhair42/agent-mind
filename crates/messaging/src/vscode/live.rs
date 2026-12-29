//! What a chat in VS Code does at this moment: the actions its agent host sends to everybody who shows that chat.

use super::find;
use crate::local::wait;
use crate::{Res, SILENCE, Tell};
use agentmind::live::{Answer, AskedQuestion, Choice, Did, Permission, Said, Told, now, permission, seconds, uses};
use agentmind::steps::Kind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Only the page on screen may listen: for as long as somebody does, the host keeps the session loaded and warns whoever
/// opens it in a terminal.
pub fn listen(user_data: &Path, session: &str, tell: &mut Tell) -> Res<bool> {
    let Some((mut host, chat)) = find(user_data, session) else { return Ok(false) };
    let mut told = Chat::default();
    let (mut new, mut text) = (told.joined(&host.state(&chat)?["activeTurn"]), Vec::new());
    loop {
        let on = if new.is_empty() { tell(None) } else { new.drain(..).all(|did| tell(Some(did))) };
        // The host has nothing to say while the chat rests, so only silence in a turn is told.
        let mut quiet =
            || tell(told.silent().then(|| (Did::Word("Copilot has sent nothing for 10 minutes".into()), now())));
        if !on || !wait(&mut host.stream, Duration::MAX, &mut quiet)? {
            let _ = host.write(
                &json!({ "jsonrpc": "2.0", "method": "unsubscribe", "params": { "channel": chat } }).to_string(),
            );
            return Ok(true);
        }
        // A ping wakes it too, and after that there can be silence again.
        let Some(message) = host.next(&mut text)? else { continue };
        if message["method"] == "action" && message["params"]["channel"] == chat.as_str() {
            new = told.action(&message["params"]["action"]);
        }
    }
}

#[derive(Default)]
struct Chat {
    /// By the id of the call: only its start holds the name.
    tools: HashMap<String, String>,
    /// By the id of the call.
    asks: HashMap<String, String>,
    /// The host does not say when a part ends: the next thing it does ends it.
    writes: Option<String>,
    /// The last sign of a model that is to answer. None as well once its silence was told.
    sign: Option<Instant>,
    silent: bool,
}

impl Chat {
    /// What the turn said to its end is in its transcript.
    fn joined(&mut self, turn: &Value) -> Vec<(Did, i64)> {
        let mut out = at(vec![Did::Rested], None);
        if !turn.is_null() {
            out.extend(at(began(&turn["id"]), turn["startedAt"].as_str()));
            let mut parts = Vec::new();
            turn["responseParts"].as_array().into_iter().flatten().for_each(|part| self.part(part, &mut parts));
            let over: Vec<String> =
                parts.iter().filter_map(|did| if let Did::Ends(id) = did { Some(id.clone()) } else { None }).collect();
            parts.retain(|did| !matches!(did, Did::Says { id, .. } | Did::Thinks { id, .. } if over.contains(id)));
            self.sign = (!parts.iter().any(|did| matches!(did, Did::Wants(_)))).then(Instant::now);
            out.extend(at(parts, None));
        }
        out
    }

    fn action(&mut self, action: &Value) -> Vec<(Did, i64)> {
        let text = |name: &str| action[name].as_str().unwrap_or_default().to_string();
        let (id, ask) = (text("toolCallId"), format!("ask/{}", text("toolCallId")));
        let mut out = Vec::new();
        if std::mem::take(&mut self.silent) {
            out.push(Did::Word(String::new()));
            self.sign = Some(Instant::now());
        }
        self.sign = self.sign.map(|_| Instant::now());
        match action["type"].as_str().unwrap_or_default() {
            "chat/turnStarted" => {
                self.sign = Some(Instant::now());
                return at(began(&action["turnId"]), action["startedAt"].as_str());
            }
            "chat/responsePart" => self.part(&action["part"], &mut out),
            "chat/delta" => out.push(Did::Says { id: text("partId"), text: text("content"), more: true }),
            "chat/reasoning" => {
                out.push(Did::Thinks { id: text("partId"), text: text("content"), more: true });
                out.extend((!action["duration"].is_null()).then(|| Did::Ends(text("partId"))));
            }
            "chat/toolCallStart" => {
                self.wrote(&mut out);
                self.tools.insert(id.clone(), text("toolName"));
                out.push(uses(&id, &text("toolName"), &Value::Null));
            }
            // Without `confirmed` it waits for the person to allow it.
            "chat/toolCallReady" => {
                self.tool(&id, action, &action["toolInput"], action["confirmed"].is_null(), &mut out)
            }
            "chat/toolCallAuthRequired" => out.push(Did::Asks(ask)),
            "chat/toolCallAuthResolved" | "chat/toolCallResultConfirmed" => out.push(Did::Ends(ask)),
            "chat/toolCallConfirmed" => {
                out.push(Did::Ends(self.asks.remove(&id).unwrap_or(ask)));
                out.extend((action["approved"] == false).then_some(Did::Ends(id)));
            }
            "chat/toolCallComplete" => {
                self.tools.remove(&id);
                out.extend(self.asks.remove(&id).map(Did::Ends));
                let output = action["result"]["error"]["message"].as_str().unwrap_or_default().into();
                let over = if action["result"]["success"] == false { Did::Fails { id, output } } else { Did::Ends(id) };
                out.extend([
                    over,
                    if action["requiresResultConfirmation"] == true { Did::Asks(ask) } else { Did::Ends(ask) },
                ]);
            }
            "chat/inputRequested" => {
                self.sign = None;
                out.push(Did::Wants(input(&action["request"])));
            }
            "chat/inputCompleted" => {
                self.sign = Some(Instant::now());
                out.push(Did::Ends(text("requestId")));
            }
            kind @ ("chat/turnComplete" | "chat/turnCancelled" | "chat/error") => {
                if kind == "chat/turnComplete" {
                    self.wrote(&mut out);
                }
                *self = Self::default();
                out.push(Did::Over);
            }
            _ => {}
        }
        at(out, None)
    }

    /// True once, when a model that is to answer has said nothing for so long. A tool and the person may take their time.
    fn silent(&mut self) -> bool {
        let limit = Duration::from_secs(SILENCE.load(Ordering::Relaxed));
        let waits = self.tools.is_empty() && self.sign.is_some_and(|sign| sign.elapsed() > limit);
        self.silent |= waits;
        self.sign = self.sign.filter(|_| !waits);
        waits
    }

    fn part(&mut self, part: &Value, out: &mut Vec<Did>) {
        self.wrote(out);
        let text = |name: &str| part[name].as_str().unwrap_or_default().to_string();
        let id = text("id");
        match part["kind"].as_str().unwrap_or_default() {
            "markdown" => {
                out.push(Did::Says { id: id.clone(), text: text("content"), more: false });
                self.writes = Some(id);
            }
            "reasoning" => {
                out.push(Did::Thinks { id: id.clone(), text: text("content"), more: false });
                out.extend((!part["duration"].is_null()).then_some(Did::Ends(id)));
            }
            "toolCall" => {
                let call = &part["toolCall"];
                let status = call["status"].as_str().unwrap_or_default();
                let id = call["toolCallId"].as_str().unwrap_or_default();
                if matches!(status, "streaming" | "running" | "pending-confirmation" | "auth-required") {
                    self.tools.insert(id.into(), call["toolName"].as_str().unwrap_or_default().into());
                    // Half of an input could show the beginning of a secret.
                    let input = if status == "streaming" { &Value::Null } else { &call["toolInput"] };
                    self.tool(id, call, input, status == "pending-confirmation", out);
                    out.extend((status == "auth-required").then(|| Did::Asks(format!("ask/{id}"))));
                } else if status == "pending-result-confirmation" {
                    out.push(Did::Asks(format!("ask/{id}")));
                }
            }
            "inputRequest" if part["response"].is_null() => out.push(Did::Wants(input(&part["request"]))),
            _ => {}
        }
    }

    /// A shell command comes as it is, and every other input as a text with JSON in it.
    fn tool(&mut self, id: &str, call: &Value, input: &Value, asks: bool, out: &mut Vec<Did>) {
        let Some(name) = self.tools.get(id) else { return };
        out.push(uses(id, name, &fields(input)));
        if asks {
            let asked = wants(id, name, call);
            self.asks.insert(id.into(), asked.id.clone());
            out.push(Did::Wants(asked));
        }
    }

    fn wrote(&mut self, out: &mut Vec<Did>) {
        out.extend(self.writes.take().map(Did::Ends));
    }
}

fn fields(input: &Value) -> Value {
    let text = input.as_str().unwrap_or_default();
    serde_json::from_str(text).ok().filter(Value::is_object).unwrap_or_else(|| json!({ "command": text }))
}

/// One call can ask twice, so the name of the question holds what it is about.
pub(super) fn wants(id: &str, name: &str, call: &Value) -> Permission {
    let words = |name: &str| call[name].as_str().or(call[name]["markdown"].as_str()).unwrap_or_default();
    let mut hash = DefaultHasher::new();
    ["toolInput", "confirmationTitle", "invocationMessage", "options"]
        .map(|name| call[name].to_string())
        .hash(&mut hash);
    let mut asked = permission(&format!("ask/{id}/{:x}", hash.finish()), name, &fields(&call["toolInput"]));
    // A long input is only named. And a yes that outlives the session is given in VS Code.
    asked.open &= call["toolInput"].is_string() && option(call, &Answer::Allow).is_some();
    asked.lasting = option(call, &Answer::AllowSession).and_then(|id| session_rules(id.as_str()?, name));
    // They say when the call wants more than its input shows, such as to run outside of the sandbox.
    for said in [words("confirmationTitle"), words("invocationMessage")] {
        if !said.is_empty() && !asked.text.contains(said) {
            asked.text = format!("{said}\n{}", asked.text);
        }
    }
    asked
}

/// `group` stands at the choices that hold for longer than once. Null when VS Code offers none at all, which means the
/// same as a plain yes or no.
pub(super) fn option(call: &Value, answer: &Answer) -> Option<Value> {
    let Some(all) = call["options"].as_array().filter(|all| !all.is_empty()) else {
        return (*answer != Answer::AllowSession).then_some(Value::Null);
    };
    let fits = |one: &&Value| match answer {
        Answer::Allow => one["kind"] == "approve" && one["group"].is_null(),
        Answer::AllowSession => {
            one["kind"] == "approve" && one["id"].as_str().is_some_and(|id| session_rules(id, "").is_some())
        }
        Answer::Deny => one["kind"] == "deny",
        Answer::Says(_) => false,
    };
    all.iter().find(fits).map(|one| one["id"].clone())
}

/// What a choice allows until the session ends, from the id that the host gives it (`sessionPermissions.ts`). None for
/// every other choice, most of all for one that VS Code would keep in its settings.
fn session_rules(id: &str, tool: &str) -> Option<String> {
    if id == "allow-session" {
        return Some(format!("Every use of {tool}"));
    }
    let rules: Vec<String> = serde_json::from_str(id.strip_prefix("allow-session-rules:")?).ok()?;
    (!rules.is_empty()).then(|| rules.join("\n"))
}

/// A question with a number or a page of the web is answered in VS Code.
pub(super) fn input(request: &Value) -> Permission {
    let text = |from: &Value, name: &str| from[name].as_str().unwrap_or_default().to_string();
    let plan = &request["planReview"];
    let question = |one: &Value| {
        let kind = one["kind"].as_str().unwrap_or_default();
        let choice =
            |one: &Value| Choice { value: text(one, "id"), name: text(one, "label"), about: text(one, "description") };
        let choices = match kind {
            "boolean" => json!([{ "id": "true", "label": "Yes" }, { "id": "false", "label": "No" }]),
            _ => one["options"].clone(),
        };
        // Autopilot is chosen as a mode, after a question of its own.
        let fits = |choice: &Choice| plan.is_null() || !choice.value.starts_with("autopilot");
        let known = matches!(kind, "text" | "boolean" | "single-select" | "multi-select");
        known.then(|| AskedQuestion {
            key: text(one, "id"),
            text: if plan.is_null() { text(one, "message") } else { String::new() },
            choices: choices.as_array().into_iter().flatten().map(choice).filter(fits).collect(),
            many: kind == "multi-select",
            own: kind == "text" || one["allowFreeformInput"] == true,
            optional: one["required"] == false,
        })
    };
    let all = request["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
    let asks: Option<Vec<AskedQuestion>> = all.iter().map(question).filter(|_| request["url"].is_null()).collect();
    let shown = all.iter().flat_map(|one| {
        let options = one["options"].as_array().into_iter().flatten().map(|one| format!("- {}", text(one, "label")));
        [text(one, "message")].into_iter().chain(options)
    });
    let shown = [text(request, "message")].into_iter().filter(|text| !text.is_empty()).chain(shown);
    // The content is the summary of the agent, and the file has all of it.
    let whole = plan["planUri"].as_str().map(|uri| format!("\n\nAll of it: {}", super::file_path(uri)));
    Permission {
        id: text(request, "id"),
        open: false,
        lasting: None,
        question: true,
        kind: Kind::Used,
        about: text(plan, "title"),
        text: match plan["content"].as_str() {
            Some(content) => content.to_string() + &whole.unwrap_or_default(),
            None => shown.collect::<Vec<_>>().join("\n"),
        },
        asks: asks.unwrap_or_default(),
        reads: Vec::new(),
    }
}

pub(super) fn asks(part: &Value) -> Option<Permission> {
    let call = &part["toolCall"];
    if part["kind"] == "inputRequest" {
        return part["response"].is_null().then(|| input(&part["request"]));
    }
    let text = |name: &str| call[name].as_str().unwrap_or_default();
    (call["status"] == "pending-confirmation").then(|| wants(text("toolCallId"), text("toolName"), call))
}

pub(super) fn answering(part: &Value, turn: &Value, answer: &Answer) -> Option<Value> {
    if let Answer::Says(all) = answer {
        let answers = answers(&asks(part)?, all)?;
        let id = &part["request"]["id"];
        return Some(
            json!({ "type": "chat/inputCompleted", "requestId": id, "response": "accept", "answers": answers }),
        );
    }
    let (call, yes) = (&part["toolCall"], *answer != Answer::Deny);
    let mut action =
        json!({ "type": "chat/toolCallConfirmed", "turnId": turn, "toolCallId": call["toolCallId"], "approved": yes });
    let why = if yes { ("confirmed", "user-action") } else { ("reason", "denied") };
    action[why.0] = why.1.into();
    if let Some(option) = option(call, answer).filter(|option| !option.is_null()) {
        action["selectedOptionId"] = option;
    }
    Some(action)
}

fn answers(asked: &Permission, said: &[Said]) -> Option<Value> {
    let one = |one: Told| {
        let words: Vec<&str> = Some(one.words).filter(|words| !words.is_empty()).into_iter().collect();
        let value = match one.picked.first() {
            _ if one.question.many => json!({ "kind": "selected-many", "value": one.picked, "freeformValues": words }),
            Some(picked) => json!({ "kind": "selected", "value": picked }),
            None if words.is_empty() => return (one.question.key.clone(), json!({ "state": "skipped" })),
            None => json!({ "kind": "text", "value": one.words }),
        };
        (one.question.key.clone(), json!({ "state": "submitted", "value": value }))
    };
    Some(asked.told(said)?.into_iter().map(one).collect::<serde_json::Map<_, _>>().into())
}

fn began(turn: &Value) -> Vec<Did> {
    [Did::Began].into_iter().chain(turn.as_str().map(|id| Did::Turn(id.into()))).collect()
}

fn at(did: Vec<Did>, time: Option<&str>) -> Vec<(Did, i64)> {
    let at = time.and_then(seconds).unwrap_or_else(now);
    did.into_iter().map(|did| (did, at)).collect()
}

#[cfg(test)]
pub(super) mod tests;
