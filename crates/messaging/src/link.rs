//! Rows of JSON-RPC over the input and output of a program. Both sides ask.

use crate::pipe::Pipe;
use agentmind::store::held;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::ChildStdout;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Failed {
    Refused(i64, String),
    Silent,
    Gone,
}

/// The code of a used-up limit. It is Grok Build's own; the others say it in other ways.
pub const USED_UP: i64 = -32003;

pub struct Link {
    pipe: Pipe,
    waiting: Mutex<HashMap<u64, Sender<Result<Value, Failed>>>>,
    last: AtomicU64,
    /// Whether each row names the version of JSON-RPC, which Codex leaves out.
    named: bool,
}

impl Link {
    pub fn new(pipe: Pipe, named: bool) -> Self {
        Self { pipe, waiting: Mutex::default(), last: AtomicU64::new(0), named }
    }

    /// Reads until the program ends. An answer to `call` goes there, and everything else to `hear`, in the order it
    /// came.
    pub fn read(&self, output: ChildStdout, mut hear: impl FnMut(&Value)) {
        self.pipe.read(output, |message| {
            let asker = message["id"]
                .as_u64()
                .filter(|_| message["method"].is_null())
                .and_then(|id| held(&self.waiting).remove(&id));
            match asker {
                Some(asker) => drop(asker.send(answer(&message))),
                None => hear(&message),
            }
        });
        held(&self.waiting).clear();
        self.close();
    }

    fn write(&self, mut message: Value) -> Result<(), Failed> {
        if self.named {
            message["jsonrpc"] = "2.0".into();
        }
        self.pipe.write(&message).then_some(()).ok_or(Failed::Gone)
    }

    /// The answer goes to `hear`. `before` gets the number of the request before it is sent.
    pub fn ask(&self, method: &str, params: Value, before: impl FnOnce(u64)) -> Result<(), Failed> {
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        before(id);
        self.write(json!({"id": id, "method": method, "params": params}))
    }

    pub fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, Failed> {
        let (tell, told) = channel();
        self.ask(method, params, |id| drop(held(&self.waiting).insert(id, tell)))?;
        told.recv_timeout(limit)
            .unwrap_or_else(|e| Err(if e == RecvTimeoutError::Timeout { Failed::Silent } else { Failed::Gone }))
    }

    pub fn tell(&self, method: &str, params: Value) {
        let _ = self.write(json!({"method": method, "params": params}));
    }

    pub fn answer(&self, id: &Value, result: Value) {
        let _ = self.write(json!({"id": id, "result": result}));
    }

    pub fn unknown(&self, id: &Value) {
        let _ = self.write(json!({"id": id, "error": {"code": -32601, "message": "Method not found"}}));
    }

    pub fn code(&self) -> Option<i32> {
        self.pipe.code()
    }

    /// Ends the program with everything it started.
    pub fn close(&self) -> bool {
        self.pipe.close()
    }
}

pub fn answer(message: &Value) -> Result<Value, Failed> {
    let error = &message["error"];
    if error.is_null() {
        return Ok(message["result"].clone());
    }
    // Cursor and Grok Build say it better in the details, where Grok Build puts a table of its settings below the
    // reason.
    let details = error["data"]["message"].as_str().or(error["data"].as_str());
    let words = details.or(error["message"].as_str()).unwrap_or("it gave no reason");
    let words = words.split("\n\n").next().unwrap_or_default().trim();
    // Kiro has the code of a missing login for much more, and names beside it what it is.
    let code = match error["data"]["errorType"].as_str() {
        Some("MonthlyLimitError" | "UsageLimitReachedError") => USED_UP,
        None | Some("SignInRequiredError") => error["code"].as_i64().unwrap_or_default(),
        Some(_) => 0,
    };
    Err(Failed::Refused(code, words.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_stands_in_the_details() {
        // As Grok Build 2.0.25 answered.
        let words = |data: Value| {
            let error = json!({ "code": -32603, "message": "Internal error", "data": data });
            answer(&json!({ "id": 1, "error": error })).unwrap_err()
        };
        let table = "Unauthorized (401): wrong key\n\n  Model:     made-up\n  Auth:      ApiKey";
        assert!(words(json!({ "message": table })) == Failed::Refused(-32603, "Unauthorized (401): wrong key".into()));
        assert!(words(json!("Rate limited (429)")) == Failed::Refused(-32603, "Rate limited (429)".into()));
        assert!(words(Value::Null) == Failed::Refused(-32603, "Internal error".into()));
    }

    #[test]
    fn a_used_up_limit_is_no_missing_login() {
        let refused = |kind: &str| {
            let error = json!({ "code": -32000, "message": "made up", "data": { "errorType": kind } });
            answer(&json!({ "id": 1, "error": error })).unwrap_err()
        };
        assert!(refused("SignInRequiredError") == Failed::Refused(-32000, "made up".into()));
        assert!(refused("MonthlyLimitError") == Failed::Refused(USED_UP, "made up".into()));
        assert!(refused("InternalServerError") == Failed::Refused(0, "made up".into()));
    }
}
