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
use std::path::Path;
use std::sync::Arc;
use std::{env, fs};

const PIECE: usize = 64 * 1024;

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

    /// For another device of the same person, which draws the screen and answers what a program asks of it.
    pub(crate) fn far(self, out: Arc<Printed>) -> io::Result<Far> {
        // The library wants a screen. Nobody looks at this one.
        let config = Config { scrolling_history: 0, ..Config::default() };
        let small = Size { columns: 2, lines: 1, cell: (1, 1) };
        let screen = Arc::new(FairMutex::new(Term::new(config, &small, VoidListener)));
        let out = Out(out);
        self.own(screen, VoidListener, move |bytes| out.0.add(bytes)).map(Far)
    }

    /// Without a name it is the one that the system has for the person.
    pub fn shell<T: EventListener + Send + 'static>(
        mut self,
        shell: Option<&str>,
        screen: Arc<FairMutex<Term<T>>>,
        ear: T,
        heard: impl FnMut(&[u8]) + Send + 'static,
    ) -> io::Result<EventLoopSender> {
        // The library would start it in another folder without a word.
        if !self.folder.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "The folder of this session is gone."));
        }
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
        let options = Options {
            shell: shell.map(|shell| tty::Shell::new(shell.into(), args)),
            working_directory: Some(self.folder.into()),
            env: all,
            #[cfg(windows)]
            escape_args: true,
            ..Options::default()
        };
        let pty = Heard { pty: tty::new(&options, self.size.into(), 0)?, heard };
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

/// It goes with the shell, however that ended.
struct Out(Arc<Printed>);

impl Drop for Out {
    fn drop(&mut self) {
        self.0.over();
    }
}

/// The library keeps what it reads to itself, so this stands between the two.
struct Heard<F> {
    pty: tty::Pty,
    heard: F,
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
}
