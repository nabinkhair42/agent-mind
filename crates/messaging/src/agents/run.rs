use super::{QUICK, SLOW};
use crate::{Agent, Error, Res};
use agentmind::secrets::clean;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

pub(crate) struct Output {
    pub(super) program: String,
    pub ok: bool,
    pub out: String,
    pub err: String,
}

impl Output {
    pub fn checked(self) -> Res<String> {
        if self.ok {
            return Ok(self.out);
        }
        let Some(agent) = agent_of(&self.program).filter(|_| unknown(&self.err)) else {
            let said = self.err.trim();
            if said.is_empty() {
                let name = agent_of(&self.program).map_or(self.program.as_str(), |agent| agent.title());
                return Err(format!("{name} stopped without a reason.").into());
            }
            return Err(format!("{} refused: {said}", self.program).into());
        };
        // Its usage text helps nobody in a row, and the log keeps it for whoever looks into it.
        eprintln!("agentmind: {} did not know what it was asked: {}", self.program, clean(self.err.trim()));
        let version = super::known_version(agent).map_or(String::new(), |version| format!(" {version}"));
        Err(format!("{}{version} does not know this yet. Update it.", agent.title()).into())
    }
}

/// How the usual parsers of command lines (clap, commander, yargs) say that they do not know an argument or a command.
fn unknown(err: &str) -> bool {
    let err = err.to_lowercase();
    ["unexpected argument", "unrecognized subcommand", "unknown option", "unknown command", "unknown argument"]
        .iter()
        .any(|says| err.contains(says))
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

/// On in the tests of this crate, and switched on by `without_agents`.
static NO_AGENTS: AtomicBool = AtomicBool::new(cfg!(test));

/// From now on this process starts no program of an agent, as if none were installed. For tests that make the whole
/// app: its background work asks every agent, and the PATH of a test can still lead to the person's own.
pub fn without_agents() {
    NO_AGENTS.store(true, Ordering::Relaxed);
}

pub fn launch(program: &str, setup: Setup) -> Res<Child> {
    if NO_AGENTS.load(Ordering::Relaxed) && agent_of(program).is_some() {
        return Err(Error::NoCommand(program.into()));
    }
    find(program, setup).map_err(|e| match e.kind() {
        ErrorKind::NotFound => Error::NoCommand(program.into()),
        _ => format!("Could not run {program}: {e}").into(),
    })
}

/// With everything it started: what npm installs is a script, and the agent behind it would go on. Windows knows only
/// one way to do that, whatever `how` says.
pub(crate) fn end_all(program: u32, how: &str) {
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

#[cfg(unix)]
pub(super) static SHELL_PATH: Mutex<Option<(Instant, String)>> = Mutex::new(None);

/// An app opened from the Dock or a launcher does not get the PATH from the user's shell, so ask the shell.
#[cfg(unix)]
pub(super) fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    if let Some(chosen) = chosen(program) {
        return start(&chosen, setup);
    }
    let mut command = Command::new(program);
    setup(&mut command)?;
    // Its own group, so stopping AgentMind from a terminal stops neither a task nor a message on its way.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    match command.spawn() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    let path = shell_path()?;
    if path.is_empty() {
        // The system would look in the current folder then, which can be a project with a program of that name.
        return Err(ErrorKind::NotFound.into());
    }
    command.env("PATH", path).spawn()
}

/// One that is not on the PATH of AgentMind may need the programs of the shell's, such as `node`.
#[cfg(unix)]
fn start(program: &Path, setup: Setup) -> std::io::Result<Child> {
    let mut command = Command::new(program);
    setup(&mut command)?;
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let shell = shell_path().unwrap_or_default();
    let rest = if shell.is_empty() { std::env::var_os("PATH").unwrap_or_default() } else { shell.into() };
    let folders = program.parent().map(Path::to_path_buf).into_iter().chain(std::env::split_paths(&rest));
    if let Ok(path) = std::env::join_paths(folders) {
        command.env("PATH", path);
    }
    command.spawn()
}

/// The PATH of the person's login shell, remembered for a while. Empty when the shell did not say.
#[cfg(unix)]
pub fn shell_path() -> std::io::Result<String> {
    shell_path_of(&std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()), QUICK)
}

/// A shell that is too slow is remembered as an empty PATH, like an answer, so that each start of an agent does not
/// wait for it again. The one that waited still gets the error.
#[cfg(unix)]
pub(super) fn shell_path_of(shell: &str, limit: Duration) -> std::io::Result<String> {
    let remember =
        |path: &str| *SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), path.into()));
    if let Some((_, path)) = SHELL_PATH.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(path);
    }
    match agentmind::ingest::output(Command::new(shell).args(["-ilc", "printf '\\n%s' \"$PATH\""]), limit) {
        Err(e) if e.kind() == ErrorKind::TimedOut => {
            remember("");
            Err(e)
        }
        out => {
            let path = out.ok().and_then(|o| Some(String::from_utf8_lossy(&o.stdout).lines().last()?.to_string()));
            let path = path.unwrap_or_default();
            remember(&path);
            Ok(path)
        }
    }
}

/// npm installs an agent as a `.cmd` file. That goes through cmd.exe, which refuses line breaks, cuts long text and
/// runs a `node.exe` that lies in the project, so start what the file would start.
#[cfg(windows)]
pub(super) fn find(program: &str, setup: Setup) -> std::io::Result<Child> {
    if let Some(chosen) = chosen(program) {
        return start(&chosen, setup);
    }
    match start(Path::new(program), setup) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => return other,
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let shim = std::env::split_paths(&path).map(|dir| dir.join(format!("{program}.cmd"))).find(|file| file.is_file());
    start(&shim.ok_or(ErrorKind::NotFound)?, setup)
}

#[cfg(windows)]
fn start(shim: &Path, setup: Setup) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    let spawn = |mut command: Command| {
        setup(&mut command)?;
        command.creation_flags(0x0800_0200).spawn() // CREATE_NO_WINDOW and CREATE_NEW_PROCESS_GROUP
    };
    if !shim.extension().is_some_and(|end| end.eq_ignore_ascii_case("cmd")) {
        return spawn(Command::new(shim));
    }
    let target =
        shim_target(&String::from_utf8_lossy(&std::fs::read(shim)?)).map(|target| shim.with_file_name("").join(target));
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

#[cfg(any(windows, test))]
pub(super) fn shim_target(script: &str) -> Option<&str> {
    let mut beside = script.split('"').filter_map(|part| part.strip_prefix(r"%dp0%\").or(part.strip_prefix(r"%~dp0\")));
    beside.next_back().filter(|target| target.ends_with(".js") || target.ends_with(".exe"))
}

/// The agent whose program it is. Only these are looked for: `kiro` and `cursor` open an editor when asked for their
/// version, and no agent runs by those names.
pub(crate) fn agent_of(program: &str) -> Option<Agent> {
    match crate::acp::of_program(program) {
        Some(provider) => Some(provider.agent),
        None => Agent::named(program).filter(|agent| crate::acp::provider(*agent).is_none()),
    }
}

/// The program of an agent is often there more than once, above all on Windows (npm, its own installer, winget), and
/// the first on the PATH can be too old for what a newer one did (issue 143). Then the newest runs.
fn chosen(program: &str) -> Option<PathBuf> {
    let agent = agent_of(program)?;
    let all = found(program, agent);
    if all.len() < 2 { None } else { newest(&all) }.or_else(|| all.into_iter().next())
}

/// One copy of the program of an agent on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub file: PathBuf,
    /// None where it did not say.
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programs {
    /// The one that AgentMind runs.
    pub runs: Option<Program>,
    /// The others found, in the order of the PATH.
    pub others: Vec<Program>,
}

/// Each copy of the program of `agent` that AgentMind finds, the one that runs first. Asks each copy for its version
/// the first time and after it changed, so never on the window's thread.
pub fn programs(agent: Agent) -> Programs {
    // `version_of` starts the file itself, so it goes around `launch`.
    if NO_AGENTS.load(Ordering::Relaxed) {
        return Programs::default();
    }
    let program = crate::acp::program(agent).unwrap_or(agent.name());
    let all = found(program, agent);
    let runs = chosen(program);
    let copy = |file: &PathBuf| Program { file: file.clone(), version: version_of(file) };
    Programs {
        runs: runs.as_ref().map(copy),
        others: all.iter().filter(|file| Some(*file) != runs.as_ref()).map(copy).collect(),
    }
}

/// The first of the newest. None where no version can be read.
pub(super) fn newest(all: &[PathBuf]) -> Option<PathBuf> {
    let known = all.iter().filter_map(|program| Some((version_of(program)?, program)));
    let mut best: Option<(String, &PathBuf)> = None;
    for (version, program) in known {
        if best.as_ref().is_none_or(|(top, _)| super::older(top, &version)) {
            best = Some((version, program));
        }
    }
    best.map(|(_, program)| program.clone())
}

/// In the order of the PATH, each file once.
fn found(program: &str, agent: Agent) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = Vec::new();
    let mut seen = Vec::new();
    for folder in folders(agent) {
        for name in names(program) {
            let file = folder.join(name);
            let same = file.canonicalize().unwrap_or_else(|_| file.clone());
            if file.is_file() && !seen.contains(&same) {
                seen.push(same);
                all.push(file);
            }
        }
    }
    all
}

#[cfg(unix)]
fn names(program: &str) -> Vec<String> {
    vec![program.into()]
}

/// What npm makes is a `.cmd` file, and Codex's own installer puts an `.exe` there.
#[cfg(windows)]
fn names(program: &str) -> Vec<String> {
    vec![format!("{program}.exe"), format!("{program}.cmd")]
}

fn folders(agent: Agent) -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    #[cfg(unix)]
    let shell: OsString = shell_path().unwrap_or_default().into();
    #[cfg(windows)]
    let shell = OsString::new();
    let path = var("PATH").unwrap_or_default();
    let all = std::env::split_paths(&path).chain(std::env::split_paths(&shell)).chain(installed(&var, agent));
    // An empty or relative entry would find a program in the folder that AgentMind was started in.
    all.filter(|folder| folder.is_absolute()).collect()
}

/// Where installers put the programs, also when no PATH that AgentMind knows names the folder: a login shell of bash on
/// Windows can name it while PowerShell does not. Codex's from `scripts/install/install.ps1` and `install.sh` of
/// openai/codex, npm's global folder, and `~/.local/bin` of Claude Code's and Codex's own installers.
pub(super) fn installed(var: &dyn Fn(&str) -> Option<OsString>, agent: Agent) -> Vec<PathBuf> {
    let codex = agent == Agent::Codex;
    let own = var("CODEX_INSTALL_DIR").filter(|_| codex).map(PathBuf::from);
    #[cfg(windows)]
    let usual = {
        let local = var("LOCALAPPDATA").map(PathBuf::from);
        let provider = crate::acp::provider(agent);
        [
            local
                .clone()
                .filter(|_| codex)
                .map(|local| local.join("Programs").join("OpenAI").join("Codex").join("bin")),
            local.zip(provider).and_then(|(local, provider)| provider.installed(&local)),
            var("APPDATA").map(|roaming| Path::new(&roaming).join("npm")),
        ]
    };
    #[cfg(unix)]
    let usual = [var("HOME").map(|home| Path::new(&home).join(".local").join("bin"))];
    own.into_iter().chain(usual.into_iter().flatten()).collect()
}

type Stamp = (Option<SystemTime>, Option<SystemTime>);
/// With when it was asked: no answer is remembered only for `NO_ANSWER_KEPT`.
type Versions = HashMap<PathBuf, (Stamp, Option<String>, Instant)>;
const NO_ANSWER_KEPT: Duration = Duration::from_secs(60);
/// Asked once for each file: an update writes it anew, or the folder that the file leads to.
static VERSIONS: Mutex<Option<Versions>> = Mutex::new(None);

fn version_of(program: &Path) -> Option<String> {
    version_within(program, QUICK, NO_ANSWER_KEPT)
}

/// Remembers an answer until the file changes. A program that did not answer in `limit` (or did not start) counts as
/// without a version for `kept` only: on a busy computer the next try may be quick, and one that hangs holds up no start.
/// Forgets what was asked of the copies of `agent`, so the next question goes to the programs: a shim of pnpm, bun or
/// volta changes the version without touching the file that AgentMind starts.
pub fn forget_versions(agent: Agent) {
    let program = crate::acp::program(agent).unwrap_or(agent.name());
    let mut all = agentmind::store::held(&VERSIONS);
    if let Some(all) = all.as_mut() {
        for file in found(program, agent) {
            all.remove(&file);
        }
    }
}

pub(super) fn version_within(program: &Path, limit: Duration, kept: Duration) -> Option<String> {
    let target = program.canonicalize().unwrap_or_else(|_| program.into());
    // npm writes its files with one old time, and replaces the folder of the package.
    #[cfg(windows)]
    let target = match target.extension().is_some_and(|end| end.eq_ignore_ascii_case("cmd")) {
        true => std::fs::read(&target)
            .ok()
            .and_then(|script| Some(target.with_file_name("").join(shim_target(&String::from_utf8_lossy(&script))?)))
            .unwrap_or(target),
        false => target,
    };
    let at = |file: &Path| file.metadata().and_then(|meta| meta.modified()).ok();
    let stamp = (at(&target), target.parent().and_then(at));
    let known = |all: &mut Versions| {
        all.get(program)
            .filter(|(was, version, at)| *was == stamp && (version.is_some() || at.elapsed() < kept))
            .map(|(_, version, _)| version.clone())
    };
    if let Some(version) = known(agentmind::store::held(&VERSIONS).get_or_insert_default()) {
        return version;
    }
    let asked = start(program, &|command| {
        command.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        Ok(())
    });
    let version = asked.ok().and_then(|mut child| {
        let out = read(child.stdout.take());
        let deadline = Instant::now() + limit;
        while child.try_wait().ok()?.is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        super::version_in(&collect(out))
    });
    agentmind::store::held(&VERSIONS)
        .get_or_insert_default()
        .insert(program.into(), (stamp, version.clone(), Instant::now()));
    version
}
