//! Runs the programs of the agents: finds them, waits for what they print, and ends them.

#[cfg(unix)]
use super::QUICK;
use super::SLOW;
use crate::{Error, Res};
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
#[cfg(unix)]
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub(crate) struct Output {
    program: String,
    pub ok: bool,
    pub out: String,
    pub err: String,
}

impl Output {
    pub fn checked(self) -> Res<String> {
        if self.ok { Ok(self.out) } else { Err(format!("{} refused: {}", self.program, self.err.trim()).into()) }
    }
}

pub(crate) fn run(program: &str, args: &[&str], folder: Option<&Path>, limit: Duration) -> Res<Output> {
    run_with(program, args, folder, &[], limit)
}

pub(crate) fn run_with(
    program: &str,
    args: &[&str],
    folder: Option<&Path>,
    env: &[(&str, &str)],
    limit: Duration,
) -> Res<Output> {
    let set = |command: &mut Command| {
        command.envs(env.iter().copied());
        if let Some(folder) = folder {
            command.current_dir(folder);
        }
    };
    run_set(program, args, &set, limit)
}

/// `set` changes the command before it starts.
pub(crate) fn run_set(program: &str, args: &[&str], set: &dyn Fn(&mut Command), limit: Duration) -> Res<Output> {
    let mut child = launch(program, &|command| {
        command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        set(command);
        Ok(())
    })?;
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            // Only what changes something gets the longer time.
            let next = if limit == SLOW {
                ", so this may have arrived. Check before you try again."
            } else {
                ". Try again in a moment."
            };
            return Err(format!("{program} did not answer in time{next}").into());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    Ok(Output { program: program.into(), ok: status.success(), out: collect(out), err: collect(err) })
}

pub fn read(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let Some(mut pipe) = pipe else { return };
        let mut buffer = [0; 8192];
        while let Ok(n @ 1..) = pipe.read(&mut buffer) {
            if tx.send(buffer[..n].to_vec()).is_err() {
                return;
            }
        }
    });
    rx
}

/// A service the command started can keep the pipe open after the command has ended, so stop after a second.
pub(crate) fn collect(pipe: Receiver<Vec<u8>>) -> String {
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut bytes = Vec::new();
    while let Ok(chunk) = pipe.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        bytes.extend(chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub type Setup<'a> = &'a dyn Fn(&mut Command) -> std::io::Result<()>;

pub fn launch(program: &str, setup: Setup) -> Res<Child> {
    find(program, setup).map_err(|e| match e.kind() {
        ErrorKind::NotFound => Error::NoCommand(program.into()),
        _ => format!("Could not run {program}: {e}").into(),
    })
}

/// Ends a program of `launch` with everything it started: what npm installs is a script, and the agent behind it would go on.
/// Windows knows only one way to do that, whatever `how` says.
pub(crate) fn end_all(program: u32, how: &str) {
    // `find` gave it a group of its own.
    #[cfg(unix)]
    let mut all = Command::new("/bin/kill");
    #[cfg(unix)]
    all.args([how, "--", &format!("-{program}")]);
    #[cfg(windows)]
    let mut all = Command::new("taskkill");
    #[cfg(windows)]
    let _ = how;
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        all.args(["/T", "/F", "/PID", &program.to_string()]),
        0x0800_0000,
    ); // CREATE_NO_WINDOW
    let _ = all.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// The PATH of the user's shell, and when it was asked.
#[cfg(unix)]
pub(super) static SHELL_PATH: Mutex<Option<(Instant, String)>> = Mutex::new(None);

/// An app opened from the Dock or a launcher does not get the PATH from the user's shell, so ask the shell.
#[cfg(unix)]
pub(super) fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    let mut command = Command::new(program);
    setup(&mut command)?;
    // Its own group, so stopping AgentMind from a terminal stops neither a task nor a message on its way.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match command.spawn() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    let known = || SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, path)| path.clone());
    let path = if let Some(path) = known() {
        path
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        // A shell that hangs is asked again next time; any other answer is kept.
        match agentmind::ingest::output(Command::new(shell).args(["-ilc", "printf '\\n%s' \"$PATH\""]), QUICK) {
            Err(e) if e.kind() == ErrorKind::TimedOut => return Err(e),
            out => {
                let path = out.ok().and_then(|o| Some(String::from_utf8_lossy(&o.stdout).lines().last()?.to_string()));
                let path = path.unwrap_or_default();
                *SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), path.clone()));
                path
            }
        }
    };
    if path.is_empty() {
        // The system would look in the current folder then, which can be a project with a program of that name.
        return Err(ErrorKind::NotFound.into());
    }
    command.env("PATH", path).spawn()
}

/// npm installs an agent as a `.cmd` file. That goes through cmd.exe, which refuses line breaks, cuts long text and
/// runs a `node.exe` that lies in the project, so start what the file would start.
#[cfg(windows)]
pub(super) fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    let spawn = |mut command: Command| {
        setup(&mut command)?;
        command.creation_flags(0x0800_0200).spawn() // CREATE_NO_WINDOW and CREATE_NEW_PROCESS_GROUP
    };
    match spawn(Command::new(program)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let shim = std::env::split_paths(&path).map(|dir| dir.join(format!("{program}.cmd"))).find(|file| file.is_file());
    let shim = shim.ok_or(ErrorKind::NotFound)?;
    let target = shim_target(&String::from_utf8_lossy(&std::fs::read(&shim)?))
        .map(|target| shim.with_file_name("").join(target));
    let target = target.filter(|target| target.is_file()).ok_or_else(|| {
        std::io::Error::other(format!("{} does not start it the way npm does. Install it again.", shim.display()))
    })?;
    if target.extension().is_some_and(|end| end == "exe") {
        return spawn(Command::new(target));
    }
    let own = shim.with_file_name("node.exe"); // Node unpacked by hand has npm's files beside it.
    let mut node = Command::new(if own.is_file() { own } else { "node".into() });
    node.arg(target);
    spawn(node)
}

/// The last program that a script made by npm or pnpm names beside itself is the one it starts.
#[cfg(any(windows, test))]
pub(super) fn shim_target(script: &str) -> Option<&str> {
    let mut beside = script.split('"').filter_map(|part| part.strip_prefix(r"%dp0%\").or(part.strip_prefix(r"%~dp0\")));
    beside.next_back().filter(|target| target.ends_with(".js") || target.ends_with(".exe"))
}
