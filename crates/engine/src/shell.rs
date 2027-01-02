//! Starts the person's shell and lets somebody hear what it prints. The window draws it.

pub use agentmind_sync::random_id;
use agentmind_sync::{Grid, Printed, Program};
use alacritty_terminal::Term;
use alacritty_terminal::event::{EventListener, OnResize, VoidListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Config;
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite, Options};
use polling::{Event, PollMode, Poller};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::thread::{self, JoinHandle};
#[cfg(unix)]
use std::time::{Duration, Instant};
use std::{env, fs};

mod held;

pub use held::cannot;

const PIECE: usize = 64 * 1024;

/// Whether a shell for another device stays in the folder of its session (issue 80).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hold {
    /// As the person's own terminal, for a device that gets everything here.
    Free,
    Held,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size {
    pub columns: u16,
    pub lines: u16,
    pub cell: (u16, u16),
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.lines.into()
    }

    fn columns(&self) -> usize {
        self.columns.into()
    }
}

impl From<Size> for WindowSize {
    fn from(size: Size) -> Self {
        Self { num_lines: size.lines, num_cols: size.columns, cell_width: size.cell.0, cell_height: size.cell.1 }
    }
}

impl From<Size> for Grid {
    fn from(Size { columns, lines, cell }: Size) -> Self {
        [columns, lines, cell.0, cell.1]
    }
}

impl From<Grid> for Size {
    fn from([columns, lines, width, height]: Grid) -> Self {
        Self { columns: columns.max(2), lines: lines.max(1), cell: (width, height) }
    }
}

/// Of an environment, each with its value.
type Names = Vec<(String, String)>;

pub struct Start<'a> {
    pub folder: &'a Path,
    /// What the shell finds in its environment beside the usual.
    pub more: Names,
    pub size: Size,
    /// The data folder, for the files that a shell starts with.
    pub data: &'a Path,
    /// A word that nobody can guess. The shell prints `\e]7717;<mark>;C\a` where a command begins, and the exit code in
    /// place of the C before each prompt. It leaves the environment at once, so no text that a program prints
    /// ends the command by chance or by design.
    pub mark: &'a str,
}

impl Start<'_> {
    /// Starts a program, so never on the window's thread. `heard` gets all that it prints, on a thread of its own, before
    /// the screen has it.
    pub fn own<T: EventListener + Send + 'static>(
        self,
        screen: Arc<FairMutex<Term<T>>>,
        ear: T,
        heard: impl FnMut(&[u8]) + Send + 'static,
    ) -> io::Result<EventLoopSender> {
        let shell = env::var("SHELL").ok().filter(|shell| !shell.is_empty());
        let shell = match shell {
            _ if cfg!(windows) => Some("powershell".into()),
            None if cfg!(target_os = "macos") => Some("/bin/zsh".into()),
            shell => shell,
        };
        self.shell(shell.as_deref(), screen, ear, heard)
    }

    /// For another device, which draws the screen and answers what a program asks of it.
    pub(crate) fn far(self, out: Arc<Printed>, hold: Hold) -> io::Result<Far> {
        // The library wants a screen. Nobody looks at this one.
        let config = Config { scrolling_history: 0, ..Config::default() };
        let small = Size { columns: 2, lines: 1, cell: (1, 1) };
        let screen = Arc::new(FairMutex::new(Term::new(config, &small, VoidListener)));
        if hold == Hold::Free {
            let out = Out(out, None);
            return self.own(screen, VoidListener, move |bytes| out.0.add(bytes)).map(Far);
        }
        if let Some(why) = cannot() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, why));
        }
        let scratch = env::temp_dir().join(format!("agentmind-held-{}", random_id()));
        fs::create_dir(&scratch)?;
        // From here on it goes with the shell, or with an error.
        let out = Out(out, Some(scratch.clone()));
        let (program, args) = self.held(&scratch)?;
        out.0.add(format!("{}\r\n", held::SEES).as_bytes());
        let shell = tty::Shell::new(program, args);
        self.run(Some(shell), HashMap::new(), screen, VoidListener, move |bytes| out.0.add(bytes)).map(Far)
    }

    /// A fixed shell of the system, which reads none of the person's files, with the marks.
    fn held(&self, scratch: &Path) -> io::Result<(String, Vec<String>)> {
        #[cfg(unix)]
        fs::set_permissions(scratch, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        fs::write(scratch.join(".zshenv"), include_str!("shell/start.zsh"))?;
        let bash = scratch.join("start.bash");
        fs::write(&bash, include_str!("shell/start.bash"))?;
        let bash = bash.to_string_lossy();
        let after = if cfg!(target_os = "macos") { vec!["-i"] } else { vec!["--rcfile", &bash, "-i"] };
        let home = env::var_os("HOME").map(PathBuf::from);
        // The programs that the person's own terminal finds.
        #[cfg(unix)]
        let path = agentmind_messaging::shell_path().unwrap_or_default();
        #[cfg(not(unix))]
        let path = String::new();
        let path = if path.is_empty() { env::var("PATH").unwrap_or_default() } else { path };
        held::Border::of(self.folder, scratch, home.as_deref(), &path)?.command(self.mark, &after)
    }

    /// Without a name it is the one that the system has for the person.
    pub fn shell<T: EventListener + Send + 'static>(
        mut self,
        shell: Option<&str>,
        screen: Arc<FairMutex<Term<T>>>,
        ear: T,
        heard: impl FnMut(&[u8]) + Send + 'static,
    ) -> io::Result<EventLoopSender> {
        // On a Mac an app that the Dock starts does not have the folders of the person's programs: only a login shell finds
        // them. The library's own way there ends in a program that belongs to the system, which AgentMind could not stop.
        let login = cfg!(target_os = "macos");
        let args = shell.map(|shell| {
            marked(shell, login, &self.data.join("shell"), self.mark, env::var_os("ZDOTDIR")).unwrap_or_else(|e| {
                eprintln!("agentmind: the shell starts without its marks: {e}");
                (if login { vec!["-l".into()] } else { Vec::new() }, Vec::new())
            })
        });
        let (args, marks) = args.unwrap_or_default();
        let mut all = environment(|name| env::var_os(name).is_some());
        all.extend(marks.into_iter().chain(std::mem::take(&mut self.more)));
        let shell = shell.map(|shell| tty::Shell::new(shell.into(), args));
        self.run(shell, all, screen, ear, heard)
    }

    fn run<T: EventListener + Send + 'static>(
        self,
        shell: Option<tty::Shell>,
        env: HashMap<String, String>,
        screen: Arc<FairMutex<Term<T>>>,
        ear: T,
        heard: impl FnMut(&[u8]) + Send + 'static,
    ) -> io::Result<EventLoopSender> {
        // The library would start it in another folder without a word.
        if !self.folder.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "The folder of this session is gone."));
        }
        let options = Options {
            shell,
            working_directory: Some(self.folder.into()),
            env,
            #[cfg(windows)]
            escape_args: true,
            ..Options::default()
        };
        let pty = Heard {
            pty: tty::new(&options, self.size.into(), 0)?,
            #[cfg(unix)]
            drain: Drain::default(),
            heard,
        };
        let work = EventLoop::new(screen, ear, pty, true, false)?;
        let shell = work.channel();
        // It ends with the shell, or by the message `Shutdown`.
        drop(work.spawn());
        Ok(shell)
    }
}

/// The arguments and the environment with which a shell prints the marks, beside the person's own files. One that is not
/// known here starts as always.
fn marked(
    shell: &str,
    login: bool,
    files: &Path,
    mark: &str,
    zdotdir: Option<OsString>,
) -> io::Result<(Vec<String>, Names)> {
    let name = Path::new(shell).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut args = if login { vec!["-l".into()] } else { Vec::new() };
    let mut more = vec![("AGENTMIND_MARK".into(), mark.into())];
    let written = |name: &str, text: &str| {
        let path = files.join(name);
        // One that is there can be read by another shell at this moment.
        if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            fs::create_dir_all(files)?;
            fs::write(&path, text)?;
        }
        Ok::<_, io::Error>(path.to_string_lossy().into_owned())
    };
    match name.as_str() {
        "zsh" => {
            written(".zshenv", include_str!("shell/start.zsh"))?;
            more.push(("ZDOTDIR".into(), files.to_string_lossy().into()));
            more.extend(zdotdir.map(|own| ("AGENTMIND_ZDOTDIR".into(), own.to_string_lossy().into())));
        }
        "bash" => {
            args = vec!["--init-file".into(), written("start.bash", include_str!("shell/start.bash"))?];
            more.extend(login.then(|| ("AGENTMIND_LOGIN".into(), "1".into())));
        }
        "fish" => args.extend(["-C".into(), include_str!("shell/start.fish").into()]),
        // As text, because Windows runs no script from a file until the person allows it.
        "powershell" | "pwsh" => {
            args.extend(["-NoExit".into(), "-Command".into(), include_str!("shell/start.ps1").into()])
        }
        _ => more.clear(),
    }
    Ok((args, more))
}

fn environment(has: impl Fn(&str) -> bool) -> HashMap<String, String> {
    let mut all = vec![
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("TERM_PROGRAM", "AgentMind"),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
    ];
    // An app that the Dock starts has none of these, and then programs print no letter outside English.
    if cfg!(target_os = "macos") && !["LC_ALL", "LC_CTYPE", "LANG"].into_iter().any(has) {
        all.push(("LANG", "en_US.UTF-8"));
    }
    all.into_iter().map(|(name, value)| (name.into(), value.into())).collect()
}

/// A shell that another device shows.
pub(crate) struct Far(EventLoopSender);

impl Far {
    /// It fails only once the shell has ended.
    fn send(&self, message: Msg) {
        let _ = self.0.send(message);
    }
}

impl Program for Far {
    fn write(&self, bytes: Vec<u8>) {
        self.send(Msg::Input(bytes.into()));
    }

    fn resize(&self, grid: Grid) {
        self.send(Msg::Resize(Size::from(grid).into()));
    }

    fn end(&self) {
        self.send(Msg::Shutdown);
    }
}

/// It goes with the shell, however that ended, and with it the folder of a held shell.
struct Out(Arc<Printed>, Option<PathBuf>);

impl Drop for Out {
    fn drop(&mut self) {
        self.0.over();
        if let Some(scratch) = &self.1 {
            let _ = fs::remove_dir_all(scratch);
        }
    }
}

/// The library keeps what it reads to itself, so this stands between the two.
struct Heard<F> {
    pty: tty::Pty,
    /// After `pty`, so that it stops only once the shell is gone.
    #[cfg(unix)]
    drain: Drain,
    heard: F,
}

/// Sees the shell out, because the library waits for it on the thread that read what it printed. An exiting shell waits
/// until that is read. And the bash 3.2 of a Mac only notes a hang-up that comes just before it waits for a key, and goes on
/// waiting. A second one ends it. Both kept it until AgentMind quit.
#[cfg(unix)]
#[derive(Default)]
struct Drain(Option<(Arc<AtomicBool>, JoinHandle<()>)>);

#[cfg(unix)]
impl Drain {
    fn start(&mut self, mut terminal: fs::File, shell: u32) {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            let mut lost = [0; PIECE];
            let (mut last, mut pause) = (Instant::now(), Duration::from_millis(50));
            // Asked before each piece, because a program that ignores the hang-up can print without end.
            while !stopped.load(Ordering::Relaxed) {
                // No key does it: one that ends the line runs half a command, and Ctrl+C reaches more than the shell. The number
                // is the shell's until the library has seen it end.
                if last.elapsed() > pause {
                    let _ = Command::new("/bin/kill").args(["-HUP", &shell.to_string()]).output();
                    (last, pause) = (Instant::now(), pause * 2);
                }
                match terminal.read(&mut lost) {
                    Ok(1..) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(5)),
                    _ => break,
                }
            }
        });
        self.0 = Some((stop, thread));
    }
}

#[cfg(unix)]
impl Drop for Drain {
    fn drop(&mut self) {
        if let Some((stop, thread)) = self.0.take() {
            stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        }
    }
}

#[cfg(unix)]
impl<F> Drop for Heard<F> {
    fn drop(&mut self) {
        match self.pty.file().try_clone() {
            Ok(terminal) => self.drain.start(terminal, self.pty.child().id()),
            Err(e) => eprintln!("agentmind: a shell may run on until AgentMind quits: {e}"),
        }
    }
}

impl<F: FnMut(&[u8])> Read for Heard<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // Little at once, because somebody can wait for each piece.
        let most = buf.len().min(PIECE);
        let n = self.pty.reader().read(&mut buf[..most])?;
        (self.heard)(&buf[..n]);
        Ok(n)
    }
}

impl<F: FnMut(&[u8])> EventedReadWrite for Heard<F> {
    type Reader = Self;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;

    #[expect(unsafe_code, reason = "the library's own way to say that the shell must outlive the poller")]
    unsafe fn register(&mut self, poll: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        // SAFETY: the caller keeps the same promise, and the shell lives as long as this.
        unsafe { self.pty.register(poll, event, mode) }
    }

    fn reregister(&mut self, poll: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poll, event, mode)
    }

    fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poll)
    }

    fn reader(&mut self) -> &mut Self {
        self
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.pty.writer()
    }
}

impl<F: FnMut(&[u8])> EventedPty for Heard<F> {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl<F> OnResize for Heard<F> {
    fn on_resize(&mut self, size: WindowSize) {
        self.pty.on_resize(size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mac_without_a_language_gets_one() {
        assert_eq!(environment(|_| false).contains_key("LANG"), cfg!(target_os = "macos"));
        assert!(!environment(|name| name == "LC_ALL").contains_key("LANG"));
        assert_eq!(environment(|_| true)["TERM"], "xterm-256color");
    }

    #[test]
    fn only_a_shell_that_is_known_starts_in_another_way() {
        let files = env::temp_dir().join(format!("agentmind-marks-{}", std::process::id()));
        let of = |shell: &str, login| marked(shell, login, &files, "m", Some("/own".into())).unwrap();
        assert_eq!(of("/bin/sh", true), (vec!["-l".into()], vec![]));
        assert!(!files.exists(), "nothing is written for it");
        let (args, more) = of("/opt/zsh", false);
        assert_eq!((args.len(), more[2].clone()), (0, ("AGENTMIND_ZDOTDIR".into(), "/own".into())));
        assert_eq!(more[1], ("ZDOTDIR".into(), files.to_string_lossy().into()));
        let (args, more) = of("/bin/bash", true);
        assert_eq!((args[0].as_str(), more[1].0.as_str()), ("--init-file", "AGENTMIND_LOGIN"));
        assert_eq!(of("/opt/PowerShell/pwsh", false).0[0], "-NoExit");
        fs::remove_dir_all(files).unwrap();
    }

    /// Real shells of the system, in a made-up home. Only programs that these started are ever signalled.
    #[cfg(unix)]
    #[test]
    fn closing_a_terminal_ends_its_shell() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        let runs = |pid: u32| {
            let state = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output();
            state.is_ok_and(|ps| ps.status.success() && !ps.stdout.starts_with(b"Z"))
        };
        let gone = |pid| {
            let until = Instant::now() + Duration::from_secs(5);
            while runs(pid) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            !runs(pid)
        };
        for shell in ["/bin/bash", "/bin/zsh"].into_iter().filter(|shell| Path::new(shell).exists()) {
            let home = env::temp_dir().join(format!("agentmind-end-{}{}", std::process::id(), shell.replace('/', "-")));
            fs::create_dir_all(&home).unwrap();
            let own = home.to_string_lossy().into_owned();
            let names = ["HOME", "AGENTMIND_ZDOTDIR", "BASH_SILENCE_DEPRECATION_WARNING"];
            let more = names.map(|name| (name.into(), own.clone()));
            let size = Size { columns: 80, lines: 24, cell: (1, 1) };
            let start = Start { folder: &home, more: more.to_vec(), size, data: &home, mark: "m" };
            let screen = Arc::new(FairMutex::new(Term::new(Config::default(), &size, VoidListener)));
            let (says, said) = mpsc::channel();
            let to = start
                .shell(Some(shell), screen, VoidListener, move |bytes| {
                    let _ = says.send(bytes.to_vec());
                })
                .unwrap();
            let line = "set +H\nsleep 60 & a=$!; nohup sleep 60 >/dev/null 2>&1 & b=$!; echo @$$,$a,$b@\n";
            to.send(Msg::Input(line.as_bytes().into())).unwrap();
            let (mut all, until) = (String::new(), Instant::now() + Duration::from_secs(20));
            let pids: Vec<u32> = loop {
                let found = all.split('@').find_map(|part| {
                    let pids: Vec<u32> = part.split(',').filter_map(|pid| pid.parse().ok()).collect();
                    (pids.len() == 3).then_some(pids)
                });
                if let Some(pids) = found {
                    break pids;
                }
                let more = said
                    .recv_timeout(until.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|_| panic!("{shell}: {all:?}"));
                all.push_str(&String::from_utf8_lossy(&more));
            };
            // Not before both have become `sleep`. Until then the first one is a copy of the shell, which can forget a hang-up as
            // it starts its program, in every terminal. And `nohup` still ends with one.
            let sleeps = |pid: u32| {
                let ps = std::process::Command::new("ps").args(["-o", "comm=", "-p", &pid.to_string()]).output();
                ps.unwrap().stdout.ends_with(b"sleep\n")
            };
            while !(sleeps(pids[1]) && sleeps(pids[2])) {
                assert!(Instant::now() < until, "{shell}: the commands did not start");
                std::thread::sleep(Duration::from_millis(10));
            }
            to.send(Msg::Shutdown).unwrap();
            let ended = [gone(pids[0]), gone(pids[1]), !runs(pids[2])];
            for pid in pids.into_iter().filter(|pid| runs(*pid)) {
                let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
            fs::remove_dir_all(&home).unwrap();
            // The shell and what it runs behind end, what the person set apart with nohup does not.
            assert_eq!(ended, [true, true, false], "{shell}");
        }
    }

    /// As the bash of a Mac does now and then, which no test can make it do.
    #[cfg(unix)]
    #[test]
    fn a_shell_that_forgets_the_first_hang_up_ends_with_the_next() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::mpsc::{self, RecvTimeoutError};
        let home = env::temp_dir().join(format!("agentmind-forgets-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let shell = home.join("forgets");
        // It ends by itself after half a minute, should the test fail.
        let script = "#!/bin/sh\ntrap 'trap - HUP' HUP\necho ready\nfor _ in $(seq 300); do sleep 0.1; done\n";
        fs::write(&shell, script).unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
        let size = Size { columns: 80, lines: 24, cell: (1, 1) };
        let start = Start { folder: &home, more: Vec::new(), size, data: &home, mark: "m" };
        let screen = Arc::new(FairMutex::new(Term::new(Config::default(), &size, VoidListener)));
        let (says, said) = mpsc::channel();
        let tell = move |bytes: &[u8]| drop(says.send(bytes.to_vec()));
        let to = start.shell(shell.to_str(), screen, VoidListener, tell).unwrap();
        said.recv_timeout(Duration::from_secs(20)).unwrap();
        to.send(Msg::Shutdown).unwrap();
        // Whoever hears it is let go once the shell has ended.
        assert_eq!(said.recv_timeout(Duration::from_secs(15)), Err(RecvTimeoutError::Disconnected));
        fs::remove_dir_all(home).unwrap();
    }
    /// The way a device that gets only the project opens one: the first line, the marks, and the border.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_held_terminal_starts_in_its_folder_with_its_marks() {
        use std::sync::mpsc;
        let root = env::temp_dir().join(format!("agentmind-held-pty-{}", std::process::id()));
        let (folder, scratch) = (root.join("project"), root.join("scratch"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&scratch).unwrap();
        fs::write(root.join("secret.txt"), "made-up-secret").unwrap();
        let size = Size { columns: 80, lines: 24, cell: (1, 1) };
        let start = Start { folder: &folder, more: Vec::new(), size, data: &root, mark: "m" };
        let (program, args) = start.held(&scratch).unwrap();
        let screen = Arc::new(FairMutex::new(Term::new(Config::default(), &size, VoidListener)));
        let (says, said) = mpsc::channel();
        let tell = move |bytes: &[u8]| drop(says.send(bytes.to_vec()));
        let to = start.run(Some(tty::Shell::new(program, args)), HashMap::new(), screen, VoidListener, tell).unwrap();
        to.send(Msg::Input(b"pwd; cat ../secret.txt; exit\n".as_slice().into())).unwrap();
        let mut all = String::new();
        while let Ok(more) = said.recv_timeout(Duration::from_secs(20)) {
            all.push_str(&String::from_utf8_lossy(&more));
        }
        fs::remove_dir_all(&root).unwrap();
        assert!(all.contains("\x1b]7717;m;C\x07") && all.contains("/project\r\n"), "{all:?}");
        assert!(all.contains("Operation not permitted") && !all.contains("made-up-secret"), "{all:?}");
    }
}
