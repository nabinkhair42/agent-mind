//! Picks the numbers of tokens out of the rows of a transcript, for each agent as it writes them.

use super::limits::{self, Limit};
use super::{Mode, Tokens};
use crate::accounts;
use crate::grok;
use crate::ingest::{Agent, copilot_helper, open};
use crate::live;
use crate::models::{Choice, is_id};
use crate::secrets::clean;
use rusqlite::{Connection, Result, Transaction, params};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};

enum Found {
    Answer { key: String, session: String, at: i64, model: String, tokens: Tokens, priced: Priced },
    Window { at: i64, used: Option<i64>, size: Option<i64> },
}

/// What the price of an answer depends on beside its tokens, see `PRICED`.
#[derive(Clone, Copy, Default)]
struct Priced {
    hour: i64,
    mode: Mode,
    cost: i64,
}

/// Reads the numbers in the rows of one transcript.
pub(crate) struct Meter {
    agent: Agent,
    path: PathBuf,
    /// Without `session:`. For a sub-agent, the one that started it.
    session: String,
    helper: bool,
    /// The session has a record of each answer, so its running totals say nothing new.
    recorded: bool,
    /// Whose running totals a Codex transcript goes on with, and whether its version writes only those.
    begun: Option<(String, bool)>,
    /// Copilot's last record: its call, and what stood in the window after it.
    call: (String, i64),
    /// What is left of the subscription, by the last row that says it.
    limits: Vec<Limit>,
    found: Vec<Found>,
}

impl Meter {
    pub fn new(conn: &Connection, agent: Agent, path: &Path, session: &str, helper: bool) -> Result<Self> {
        let recorded = "SELECT EXISTS (SELECT 1 FROM usage WHERE session = 'session:' || ?1 AND key GLOB 'record/*')";
        // A sub-agent of Codex has records of its own, or none.
        let recorded =
            !(helper && agent == Agent::Codex) && conn.prepare_cached(recorded)?.query_row([session], |r| r.get(0))?;
        Ok(Self {
            agent,
            path: path.into(),
            session: session.into(),
            helper,
            recorded,
            begun: None,
            call: Default::default(),
            limits: Vec::new(),
            found: Vec::new(),
        })
    }

    /// `used` is what the session used last, for rows that name no model.
    pub fn row(&mut self, row: &Value, used: &Choice) {
        let at = || row["timestamp"].as_str().and_then(live::seconds).unwrap_or_default();
        if self.agent == Agent::Grok && !self.helper {
            if let Some(used) = grok::window(row) {
                self.window(at(), Some(used), None);
            }
            let update = grok::update(row);
            if update["sessionUpdate"] == "turn_completed" {
                self.grok(&update["prompt_id"], at(), &update["usage"], None);
            }
            return;
        }
        match (self.agent, row["type"].as_str()) {
            (Agent::Claude, Some("assistant")) => self.claude(row, at()),
            // The price is the one that Cline worked out itself.
            (Agent::Cline, Some("assistant")) => {
                let (message, tokens) = (&row["message"], anthropic(&row["message"]["usage"]));
                if !self.helper && tokens.total() > 0 {
                    self.window(at(), Some(tokens.total()), None);
                }
                let key = format!("cline/{}", message["id"].as_str().unwrap_or_default());
                let priced = Priced { cost: dollars(&row["cost"]), ..Priced::default() };
                self.answer(key, &self.session.clone(), at(), message["model"].as_str(), tokens, priced);
            }
            (Agent::Claude, Some("system")) if row["subtype"] == "compact_boundary" && !self.helper => {
                self.window(at(), row["compactMetadata"]["postTokens"].as_i64(), None)
            }
            (Agent::Codex, Some("token_usage_record")) => {
                let p = &row["payload"];
                self.recorded = true;
                let thread = p["thread_id"].as_str().filter(|_| !self.helper).unwrap_or(&self.session).to_string();
                if let Some(id) = p["response_id"].as_str() {
                    self.answer(
                        format!("record/codex/{id}"),
                        &thread,
                        at(),
                        p["model"].as_str(),
                        codex(&p["usage"]),
                        Priced::default(),
                    );
                }
            }
            (Agent::Codex, Some("event_msg")) if row["payload"]["type"] == "token_count" => {
                let told = limits::codex(&row["payload"]["rate_limits"], at());
                if !told.is_empty() {
                    self.limits = told;
                }
                let info = &row["payload"]["info"];
                let (last, total) = (&info["last_token_usage"], count(&info["total_token_usage"]["total_tokens"]));
                if last.is_null() {
                    return; // It only says how much of the subscription is left.
                }
                if !self.helper {
                    self.window(at(), Some(count(&last["total_tokens"])), info["model_context_window"].as_i64());
                }
                if !self.recorded {
                    let (thread, alone) = self.begun.get_or_insert_with(|| begun(&self.path, &self.session)).clone();
                    if alone {
                        // The same total twice is the same answer, also in a fork, which begins with a copy.
                        // shortcut: a fork of a fork from before Codex 0.153 counts what the first one did twice, follow the chain if that matters.
                        self.answer(
                            format!("total/codex/{thread}/{total}"),
                            &self.session.clone(),
                            at(),
                            used.model.as_deref(),
                            codex(last),
                            Priced::default(),
                        );
                    }
                }
            }
            (Agent::Copilot, Some("session.usage_record")) => {
                let (u, from) = (&row["data"]["usage"], &row["data"]["usage"]["accounting"]);
                self.recorded = true;
                let owner = from["sourceSessionId"].as_str().unwrap_or(&self.session).to_string();
                let key = match (from["sequence"].as_i64(), row["id"].as_str()) {
                    (Some(n), _) => format!("record/copilot/{owner}/{n}"),
                    (_, Some(id)) => format!("record/copilot/{id}"),
                    _ => return,
                };
                let tokens = copilot(u);
                self.call = (u["apiCallId"].as_str().unwrap_or_default().into(), tokens.total());
                self.answer(key, &owner, at(), u["model"].as_str(), tokens, Priced::default());
            }
            // The record of a sub-agent does not say that it is one, but its message does.
            (Agent::Copilot, Some("assistant.message")) if copilot_helper(row).is_none() => {
                if !self.call.0.is_empty() && row["data"]["apiCallId"] == *self.call.0 {
                    self.window(at(), Some(self.call.1), None);
                }
            }
            (Agent::Copilot, Some("session.shutdown")) => {
                let d = &row["data"];
                self.window(at(), d["currentTokens"].as_i64(), None);
                // The totals of the whole session, so that the next ones take their place.
                for (model, about) in
                    d["modelMetrics"].as_object().into_iter().flatten().filter(|_| !self.recorded).collect::<Vec<_>>()
                {
                    self.answer(
                        format!("total/copilot/{}/{model}", self.session),
                        &self.session.clone(),
                        at(),
                        Some(model),
                        copilot(&about["usage"]),
                        Priced { mode: Mode::Sum, ..Priced::default() },
                    );
                }
            }
            _ => {}
        }
    }

    /// An answer stands in several rows with one id, each with the numbers so far.
    fn claude(&mut self, row: &Value, at: i64) {
        let (message, u) = (&row["message"], &row["message"]["usage"]);
        // A fork begins with a copy of the other session.
        let owner = row["forkedFrom"]["sessionId"].as_str().unwrap_or(&self.session).to_string();
        let key = match (message["id"].as_str(), row["uuid"].as_str()) {
            (Some(id), _) if row["requestId"].is_string() => format!("claude/{id}"),
            // Other providers than Anthropic can give the same id again in another session.
            (Some(id), _) => format!("claude/{owner}/{id}"),
            (_, Some(id)) => format!("claude/{id}"),
            _ => return,
        };
        let all = anthropic(u);
        if !self.helper && row["isSidechain"] != true && all.total() > 0 {
            self.window(at, Some(all.total()), None);
        }
        // An adviser is another model, which the numbers of the answer leave out.
        let advice = u["iterations"].as_array().into_iter().flatten().filter(|i| i["type"] == "advisor_message");
        for (i, advice) in advice.enumerate() {
            self.answer(
                format!("{key}/advice.{i}"),
                &owner,
                at,
                advice["model"].as_str(),
                anthropic(advice),
                priced(advice),
            );
        }
        self.answer(key, &owner, at, message["model"].as_str(), all, priced(u));
    }

    /// One turn that version 2 of Grok Build noted beside the transcript.
    pub fn turn(&mut self, turn: &Value) {
        let at = turn["endedAt"].as_str().and_then(live::seconds).unwrap_or_default();
        if !self.helper {
            self.grok(&turn["turnId"], at, turn, turn["primaryModelId"].as_str());
        }
    }

    /// The numbers of one turn of Grok Build, with those of the sub-agents that it started, so theirs are left out. A copy
    /// of a session begins with the turns of the other one, which keep their ids.
    fn grok(&mut self, id: &Value, at: i64, about: &Value, model: Option<&str>) {
        let id = id.as_str().map_or_else(|| format!("{}/{at}", self.session), String::from);
        let models = about["modelUsage"].as_object().filter(|models| !models.is_empty());
        let alone = models.is_none_or(|models| models.len() == 1);
        let parts: Vec<_> = match models {
            Some(models) => models.iter().map(|(model, part)| (Some(model.as_str()), part)).collect(),
            None => vec![(model, about)],
        };
        for (model, part) in parts {
            let n = |name: &str| count(&part[name]);
            let tokens = Tokens::split(
                n("inputTokens"),
                n("cachedReadTokens"),
                n("cacheCreationTokens"),
                n("outputTokens"),
                n("reasoningTokens"),
            );
            // What the program was billed, 10,000 to a millionth of a dollar.
            let ticks = part["costUsdTicks"].as_i64().or(about["costUsdTicks"].as_i64().filter(|_| alone));
            let cost = sane(ticks.filter(|_| about["costIsPartial"] != true).unwrap_or_default() / 10_000);
            let key = format!("grok/{id}/{}", model.unwrap_or_default());
            self.answer(key, &self.session.clone(), at, model, tokens, Priced { cost, ..Priced::default() });
        }
    }

    /// One message of OpenCode, whose rows are in a database.
    pub fn opencode(&mut self, kind: &str, data: &Value, created: i64) {
        let (t, time) = (&data["tokens"], &data["time"]);
        // This provider runs Claude Code, whose own transcript says the same.
        let provider = data["model"]["providerID"].as_str().or(data["providerID"].as_str());
        let own = provider != Some("claude-agent");
        let ended = time["completed"].as_i64();
        if kind == "compaction" && !self.helper {
            self.window(created / 1000, None, None);
        }
        if !matches!(kind, "assistant" | "compaction") || !t.is_object() || (ended.is_none() && kind == "assistant") {
            return; // Until it ends the numbers are not final.
        }
        let tokens = opencode(t);
        if kind == "assistant" && !self.helper && tokens.total() > 0 {
            self.window(created / 1000, Some(tokens.total()), None);
        }
        if own {
            // A fork copies messages under new ids, but with their times.
            let key = format!("opencode/{}-{}", time["created"].as_i64().unwrap_or(created), ended.unwrap_or_default());
            let model = data["model"]["id"].as_str().or(data["modelID"].as_str());
            self.answer(
                key,
                &self.session.clone(),
                created / 1000,
                model,
                tokens,
                Priced { cost: dollars(&data["cost"]), ..Priced::default() },
            );
        }
    }

    fn answer(&mut self, key: String, session: &str, at: i64, model: Option<&str>, tokens: Tokens, priced: Priced) {
        if tokens.total() > 0 {
            let model = model.filter(|id| is_id(id)).map(clean).unwrap_or_default().to_string();
            self.found.push(Found::Answer { key, session: format!("session:{session}"), at, model, tokens, priced });
        }
    }

    fn window(&mut self, at: i64, used: Option<i64>, size: Option<i64>) {
        if matches!(self.found.last(), Some(Found::Window { .. })) {
            self.found.pop(); // Only the last one counts.
        }
        self.found.push(Found::Window { at, used: used.map(sane), size: size.filter(|size| *size > 0).map(sane) });
    }

    pub fn save(self, tx: &Transaction) -> Result<()> {
        let now = live::now() + 3600; // For clocks that differ.
        let own = format!("session:{}", self.session);
        let mut changed = BTreeSet::new();
        let mut put = tx.prepare_cached(
            "INSERT INTO usage(key, session, agent, at, model, fresh, cached, written, output, reasoning, hour, mode, cost)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(key) DO UPDATE SET at = coalesce(min(nullif(at, 0), nullif(excluded.at, 0)), max(at, excluded.at)),
               model = iif(model = '', excluded.model, model), fresh = max(fresh, excluded.fresh), cached = max(cached, excluded.cached),
               written = max(written, excluded.written), output = max(output, excluded.output), reasoning = max(reasoning, excluded.reasoning),
               hour = max(hour, excluded.hour), mode = max(mode, excluded.mode), cost = max(cost, excluded.cost)
             WHERE excluded.fresh > fresh OR excluded.cached > cached OR excluded.written > written OR excluded.output > output
               OR excluded.reasoning > reasoning OR excluded.hour > hour OR excluded.mode > mode OR excluded.cost > cost OR excluded.at BETWEEN 1 AND at - 1",
        )?;
        let mut fill = tx.prepare_cached(
            "INSERT INTO context VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(session) DO UPDATE SET at = excluded.at, used = excluded.used, size = coalesce(excluded.size, size) WHERE excluded.at >= at
               AND (used IS NOT excluded.used OR at <> excluded.at)",
        )?;
        for found in self.found {
            match found {
                Found::Answer { key, session, at, model, tokens: t, priced: p } => {
                    let at = if at > now { 0 } else { at };
                    if put.execute(params![
                        key,
                        session,
                        self.agent.name(),
                        at,
                        model,
                        t.fresh,
                        t.cached,
                        t.written,
                        t.output,
                        t.reasoning,
                        p.hour,
                        p.mode as i64,
                        p.cost
                    ])? > 0
                    {
                        changed.insert(session);
                    }
                }
                Found::Window { at, .. } if at > now => {}
                Found::Window { at, used, size } => {
                    if fill.execute(params![own, at, used, size])? > 0 {
                        changed.insert(own.clone());
                    }
                }
            }
        }
        if self.limits.first().is_some_and(|limit| limit.at <= now)
            && let Ok(account) = accounts::of_graph(tx, &self.path)
        {
            limits::keep(tx, self.limits, account)?;
        }
        // Teammates ask for sessions that changed.
        let mut touch = tx.prepare_cached("UPDATE node SET at = at WHERE id = ?1")?;
        changed.iter().try_for_each(|session| touch.execute([session]).map(drop))
    }
}

/// A number that a person can have used. Above it, sums could overflow.
pub(super) fn sane(n: i64) -> i64 {
    n.clamp(0, 1 << 40)
}

fn count(value: &Value) -> i64 {
    sane(value.as_i64().unwrap_or_default())
}

pub(super) fn anthropic(u: &Value) -> Tokens {
    Tokens {
        fresh: count(&u["input_tokens"]),
        cached: count(&u["cache_read_input_tokens"]),
        written: count(&u["cache_creation_input_tokens"]),
        output: count(&u["output_tokens"]),
        reasoning: count(&u["output_tokens_details"]["thinking_tokens"]),
    }
}

/// The same in what an answer or an adviser of Claude used.
fn priced(u: &Value) -> Priced {
    let mode = if u["speed"] == "fast" { Mode::Fast } else { Mode::Plain };
    Priced { hour: count(&u["cache_creation"]["ephemeral_1h_input_tokens"]), mode, cost: 0 }
}

/// In millionths. 0 when the agent knows no price, and also when a subscription pays.
fn dollars(value: &Value) -> i64 {
    sane((value.as_f64().unwrap_or_default() * 1e6).round() as i64)
}

pub(super) fn opencode(t: &Value) -> Tokens {
    let reasoning = count(&t["reasoning"]);
    Tokens {
        fresh: count(&t["input"]),
        cached: count(&t["cache"]["read"]),
        written: count(&t["cache"]["write"]),
        output: count(&t["output"]) + reasoning,
        reasoning,
    }
}

pub(super) fn codex(u: &Value) -> Tokens {
    let [input, cached, written, output, reasoning] =
        ["input_tokens", "cached_input_tokens", "cache_write_input_tokens", "output_tokens", "reasoning_output_tokens"]
            .map(|name| count(&u[name]));
    Tokens::split(input, cached, written, output, reasoning)
}

pub(super) fn copilot(u: &Value) -> Tokens {
    let [input, cached, written, output, reasoning] =
        ["inputTokens", "cacheReadTokens", "cacheWriteTokens", "outputTokens", "reasoningTokens"]
            .map(|name| count(&u[name]));
    Tokens::split(input, cached, written, output, reasoning)
}

/// The thread a Codex transcript began as a copy of, or itself, and whether it is from before Codex 0.153, which was the
/// first to write a record of each answer.
fn begun(path: &Path, session: &str) -> (String, bool) {
    let mut first = Vec::new();
    let _ = open(path, 0).and_then(|mut text| text.read_until(b'\n', &mut first));
    let row: Value = serde_json::from_slice(&first).unwrap_or_default();
    let p = &row["payload"];
    let from = p["forked_from_id"].as_str().or(p["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str());
    let mut version =
        p["cli_version"].as_str().unwrap_or_default().split('.').map(|n| n.parse::<u32>().unwrap_or_default());
    let version = (version.next().unwrap_or_default(), version.next().unwrap_or_default());
    (from.unwrap_or(session).into(), version < (0, 153))
}
