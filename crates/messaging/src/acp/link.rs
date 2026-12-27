//! One program that speaks the Agent Client Protocol: rows of JSON-RPC over its input and output.

use super::provider::Provider;
use crate::Res;
use crate::pipe::Pipe;
use agentmind::store::held;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::process::ChildStdout;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// Why a request came to nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum Failed {
    /// The program said no, so nothing happened.
    Refused(i64, String),
    /// It did not answer in time.
    Silent,
    /// It ended.
    Gone,
}

pub struct Link {
    pipe: Pipe,
    waiting: Mutex<HashMap<u64, Sender<Result<Value, Failed>>>>,
    last: AtomicU64,
}

impl Link {
    /// Starts the program of a provider in a folder, with some more options. Its output is for `read`.
    pub fn open(provider: &Provider, more: &[&str], folder: &Path) -> Res<(Self, ChildStdout)> {
        let setup = |command: &mut std::process::Command| {
            command.args(provider.args).args(more).current_dir(folder);
            Ok(())
        };
        let (pipe, stdout) = Pipe::open(&provider.place(), &setup, |_| {})?;
        Ok((Self { pipe, waiting: Mutex::default(), last: AtomicU64::new(0) }, stdout))
    }

    /// Reads until the program ends. An answer to `call` goes there, and everything else to `hear`, in the order it came.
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

    fn write(&self, message: Value) -> Result<(), Failed> {
        self.pipe.write(&message).then_some(()).ok_or(Failed::Gone)
    }

    /// Sends a request whose answer goes to `hear`, and returns its number. `before` hears that number first.
    pub fn ask(&self, method: &str, params: Value, before: impl FnOnce(u64)) -> Result<(), Failed> {
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        before(id);
        self.write(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
    }

    /// Sends a request and waits for its answer.
    pub fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, Failed> {
        let (tell, told) = channel();
        self.ask(method, params, |id| drop(held(&self.waiting).insert(id, tell)))?;
        told.recv_timeout(limit)
            .unwrap_or_else(|e| Err(if e == RecvTimeoutError::Timeout { Failed::Silent } else { Failed::Gone }))
    }

    pub fn tell(&self, method: &str, params: Value) {
        let _ = self.write(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Answers a request of the program.
    pub fn answer(&self, id: &Value, result: Value) {
        let _ = self.write(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    /// The same for one that AgentMind does not know.
    pub fn unknown(&self, id: &Value) {
        let _ =
            self.write(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}}));
    }

    /// The code with which the program ended, when it has one.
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
    // Cursor says it better in the details.
    let words = error["data"]["message"].as_str().or(error["message"].as_str()).unwrap_or("it gave no reason");
    Err(Failed::Refused(error["code"].as_i64().unwrap_or_default(), words.into()))
}
