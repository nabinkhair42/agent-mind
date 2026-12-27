//! One program of an agent that takes and gives rows of JSON over its input and output.

use crate::Res;
use crate::agents::{Setup, end_all, launch};
use agentmind::store::held;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdout, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The longest row that is read. A picture in an old conversation comes as one.
const ROW: u64 = 64 << 20;
/// How long a program that is told to end may take.
const ENDS: Duration = Duration::from_secs(2);

pub struct Pipe {
    program: u32,
    /// What is written to the program, by a thread of its own: one that does not read holds up nobody. None ends its input.
    input: Mutex<Option<Sender<String>>>,
    /// Once it has ended: its code, when it has one.
    ended: Arc<OnceLock<Option<i32>>>,
}

impl Pipe {
    /// Starts a program. `setup` adds its options, and says what becomes of its errors, which else go nowhere. Its output is
    /// for `read`. `errors` gets what it writes there.
    pub fn open(program: &str, setup: Setup, errors: impl FnOnce(&mut Child)) -> Res<(Self, ChildStdout)> {
        let mut child = launch(program, &|command| {
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            setup(command)
        })?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("The program has no input or output.".into());
        };
        errors(&mut child);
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
        Ok((Self { program, input: Mutex::new(Some(input)), ended }, stdout))
    }

    /// Reads until the program ends.
    pub fn read(&self, output: ChildStdout, mut hear: impl FnMut(Value)) {
        let (mut output, mut row) = (BufReader::new(output), Vec::new());
        loop {
            row.clear();
            match output.by_ref().take(ROW).read_until(b'\n', &mut row) {
                Ok(1..) if row.ends_with(b"\n") => {}
                _ => break,
            }
            // A program can print something else in between.
            if let Ok(message) = serde_json::from_slice(&row) {
                hear(message);
            }
        }
    }

    /// False when the program takes nothing any more.
    pub fn write(&self, message: &Value) -> bool {
        held(&self.input).as_ref().is_some_and(|input| input.send(format!("{message}\n")).is_ok())
    }

    /// The code with which the program ended, when it has one.
    pub fn code(&self) -> Option<i32> {
        self.ended.get().copied().flatten()
    }

    /// Ends the program with everything it started. Some do not end when their input does. Can take four seconds, and is
    /// false when it still runs after that.
    pub fn close(&self) -> bool {
        held(&self.input).take();
        for how in ["-TERM", "-KILL"] {
            if self.ended.get().is_some() {
                return true;
            }
            end_all(self.program, how);
            let deadline = Instant::now() + ENDS;
            while self.ended.get().is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        self.ended.get().is_some()
    }
}
