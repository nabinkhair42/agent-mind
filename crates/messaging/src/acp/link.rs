//! One program that speaks the Agent Client Protocol: rows of JSON-RPC over its input and output.

use super::provider::Provider;
use crate::Res;
use crate::agents::{end_all, launch};
use agentmind::store::held;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{ChildStdout, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The longest row that is read. A picture in an old conversation comes as one.
const ROW: u64 = 64 << 20;
/// How long a program that is told to end may take.
const ENDS: Duration = Duration::from_secs(2);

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
    program: u32,
    /// What is written to the program, by a thread of its own: one that does not read holds up nobody. None ends its input.
    input: Mutex<Option<Sender<String>>>,
    waiting: Mutex<HashMap<u64, Sender<Result<Value, Failed>>>>,
    last: AtomicU64,
    /// Once it has ended: its code, when it has one.
    ended: Arc<OnceLock<Option<i32>>>,
}

impl Link {
    /// Starts the program of a provider in a folder, with some more options. Its output is for `read`.
    pub fn open(provider: &Provider, more: &[&str], folder: &Path) -> Res<(Self, ChildStdout)> {
        let mut child = launch(&provider.place(), &|command| {
            command
                .args(provider.args)
                .args(more)
                .current_dir(folder)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            Ok(())
        })?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("The program has no input or output.".into());
        };
        let (input, rows) = channel::<String>();
        std::thread::spawn(move || {
            rows.into_iter()
                .take_while(|row| stdin.write_all(row.as_bytes()).and_then(|()| stdin.flush()).is_ok())
                .for_each(drop)
        });
        let (program, ended) = (child.id(), Arc::new(OnceLock::new()));
        let over = ended.clone();
        std::thread::spawn(move || {
            // Collects the process when it ends.
            let _ = over.set(child.wait().ok().and_then(|how| how.code()));
        });
        Ok((
            Self { program, input: Mutex::new(Some(input)), waiting: Mutex::default(), last: AtomicU64::new(0), ended },
            stdout,
        ))
    }

    /// Reads until the program ends. An answer to `call` goes there, and everything else to `hear`, in the order it came.
    pub fn read(&self, output: ChildStdout, mut hear: impl FnMut(&Value)) {
        let (mut output, mut row) = (BufReader::new(output), Vec::new());
        loop {
            row.clear();
            match output.by_ref().take(ROW).read_until(b'\n', &mut row) {
                Ok(1..) if row.ends_with(b"\n") => {}
                _ => break,
            }
            // A program can print something else in between.
            let Ok(message) = serde_json::from_slice::<Value>(&row) else { continue };
            let asker = message["id"]
                .as_u64()
                .filter(|_| message["method"].is_null())
                .and_then(|id| held(&self.waiting).remove(&id));
            match asker {
                Some(asker) => drop(asker.send(answer(&message))),
                None => hear(&message),
            }
        }
        held(&self.waiting).clear();
        self.close();
    }

    fn write(&self, message: Value) -> Result<(), Failed> {
        held(&self.input).as_ref().and_then(|input| input.send(format!("{message}\n")).ok()).ok_or(Failed::Gone)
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
        self.ended.get().copied().flatten()
    }

    /// Ends the program with everything it started. Some do not end when their input does. Can take two seconds.
    pub fn close(&self) {
        held(&self.input).take();
        for how in ["-TERM", "-KILL"] {
            if self.ended.get().is_some() {
                return;
            }
            end_all(self.program, how);
            let deadline = Instant::now() + ENDS;
            while self.ended.get().is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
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
