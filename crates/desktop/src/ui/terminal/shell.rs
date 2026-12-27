//! The shell behind a terminal: the person's own, in the folder of a session. It reads and writes on a thread of its own, and
//! its screen is kept in memory only.

use crate::theme;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, Term};
use alacritty_terminal::tty::{self, Options};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// How many lines above the screen are kept.
const HISTORY: usize = 10_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Told {
    /// There is something new to draw.
    Changed,
    Ended,
}

/// How many letters fit, and how large one is.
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

/// Hears what the shell does, on its thread.
#[derive(Clone)]
pub struct Ear(Arc<Inner>);

struct Inner {
    told: async_channel::Sender<Told>,
    /// The window was told of a change and has not looked yet.
    waits: AtomicBool,
    dark: AtomicBool,
    shell: OnceLock<EventLoopSender>,
}

impl Ear {
    fn new(told: async_channel::Sender<Told>, dark: bool) -> Self {
        Self(Arc::new(Inner { told, waits: false.into(), dark: dark.into(), shell: OnceLock::new() }))
    }

    fn send(&self, message: Msg) {
        if let Some(shell) = self.0.shell.get() {
            // It fails only once the shell has ended.
            let _ = shell.send(message);
        }
    }

    fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.send(Msg::Input(bytes.into()));
    }
}

impl EventListener for Ear {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup if !self.0.waits.swap(true, Ordering::AcqRel) => drop(self.0.told.try_send(Told::Changed)),
            Event::Exit => drop(self.0.told.try_send(Told::Ended)),
            Event::PtyWrite(answer) => self.write(answer.into_bytes()),
            Event::ColorRequest(index, answer) => {
                if let Some(color) = theme::terminal(index, self.0.dark.load(Ordering::Relaxed)) {
                    self.write(answer(color).into_bytes());
                }
            }
            _ => {}
        }
    }
}

pub struct Shell {
    pub screen: Arc<FairMutex<Term<Ear>>>,
    ear: Ear,
}

impl Shell {
    /// Starts a program, so never on the window's thread.
    pub fn start(
        folder: &Path,
        more: &[(String, String)],
        size: Size,
        dark: bool,
        told: async_channel::Sender<Told>,
    ) -> io::Result<Self> {
        Self::start_with(login_shell(), folder, more, size, dark, told)
    }

    fn start_with(
        program: Option<tty::Shell>,
        folder: &Path,
        more: &[(String, String)],
        size: Size,
        dark: bool,
        told: async_channel::Sender<Told>,
    ) -> io::Result<Self> {
        // The library would start it in another folder without a word.
        if !folder.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "The folder of this session is gone."));
        }
        let ear = Ear::new(told, dark);
        // A program could fill the clipboard with a command that the person then pastes.
        let config = Config { scrolling_history: HISTORY, osc52: Osc52::Disabled, ..Config::default() };
        let screen = Arc::new(FairMutex::new(Term::new(config, &size, ear.clone())));
        let options = Options {
            shell: program,
            working_directory: Some(folder.into()),
            env: environment(|name| std::env::var_os(name).is_some()).into_iter().chain(more.iter().cloned()).collect(),
            ..Options::default()
        };
        let program = tty::new(&options, size.into(), 0)?;
        let work = EventLoop::new(screen.clone(), ear.clone(), program, true, false)?;
        // Nobody else can have set it.
        let _ = ear.0.shell.set(work.channel());
        // It ends with the shell, or by the message of `drop`.
        drop(work.spawn());
        Ok(Self { screen, ear })
    }

    /// `sh` reads no file of the person who runs the tests.
    #[cfg(all(test, unix))]
    pub fn start_in_sh(folder: &Path, size: Size, told: async_channel::Sender<Told>) -> io::Result<Self> {
        Self::start_with(Some(tty::Shell::new("/bin/sh".into(), vec![])), folder, &[], size, true, told)
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.ear.write(bytes);
    }

    pub fn resize(&self, size: Size) {
        self.ear.send(Msg::Resize(size.into()));
        self.screen.lock().resize(size);
    }

    /// The window looks now, so it wants to hear of the next change.
    pub fn looked(&self) {
        self.ear.0.waits.store(false, Ordering::Release);
    }

    pub fn dark(&self, dark: bool) {
        self.ear.0.dark.store(dark, Ordering::Relaxed);
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.ear.send(Msg::Shutdown);
    }
}

/// On a Mac an app that the Dock starts does not have the folders of the person's programs: only a login shell finds them.
/// The library's own way there ends in a program that belongs to the system, which AgentMind could not stop.
#[cfg(target_os = "macos")]
fn login_shell() -> Option<tty::Shell> {
    let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty());
    Some(tty::Shell::new(shell.unwrap_or_else(|| "/bin/zsh".into()), vec!["-l".into()]))
}

#[cfg(not(target_os = "macos"))]
fn login_shell() -> Option<tty::Shell> {
    None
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

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
