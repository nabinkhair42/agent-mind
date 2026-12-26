//! Runs git with a limit for its time and for what it says.

use super::Res;
use super::parse::visible;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use std::{io, thread};

pub(super) const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(super) struct Out {
    pub(super) code: Option<i32>,
    pub(super) out: Vec<u8>,
    pub(super) err: Vec<u8>,
    /// There was more output than allowed, so git was stopped.
    pub(super) cut: bool,
}

pub(super) fn run(mut cmd: Command, limit: usize, timeout: Duration) -> Res<Out> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // No console window.
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| {
        match e.kind() {
            io::ErrorKind::NotFound => "Git was not found. Install it to see changes.".to_string(),
            _ => format!("Git could not be started: {e}"),
        }
    })?;
    let (stdout, mut stderr) = (child.stdout.take().expect("a pipe"), child.stderr.take().expect("a pipe"));
    let (done, result) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let read = stdout.take(limit as u64 + 1).read_to_end(&mut out);
        let _ = done.send(read.map(|_| out));
    });
    let errors = thread::spawn(move || {
        let mut err = Vec::new();
        let _ = stderr.by_ref().take(64 << 10).read_to_end(&mut err);
        let _ = io::copy(&mut stderr, &mut io::sink());
        err
    });

    let result = result.recv_timeout(timeout);
    let cut = matches!(&result, Ok(Ok(out)) if out.len() > limit);
    if cut || !matches!(result, Ok(Ok(_))) {
        let _ = child.kill();
    }
    let code = child.wait()?.code();
    let Ok(out) = result else {
        return Err(format!("Git took longer than {} seconds, so it was stopped.", timeout.as_secs()).into());
    };
    let mut out = out?;
    out.truncate(limit);
    Ok(Out { code, out, err: errors.join().unwrap_or_default(), cut })
}

pub(super) fn explain(err: &[u8]) -> Box<dyn std::error::Error + Send + Sync> {
    let err = String::from_utf8_lossy(err);
    if err.contains("not a git repository") {
        return "This folder is not in a git repository, so there are no changes to show.".into();
    }
    if err.contains("must be run in a work tree") {
        return "This folder holds only git's own data, with no files to compare.".into();
    }
    if err.contains("dubious ownership") {
        return "Another user owns this repository, so git will not read it. To trust it, add it to git's safe.directory setting.".into();
    }
    let reason = err.lines().find_map(|l| l.strip_prefix("fatal: ").or(l.strip_prefix("error: ")));
    format!("Git could not read the changes: {}", visible(reason.unwrap_or("it gave no reason."))).into()
}

pub(super) fn line(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim_end().to_string()
}
