//! The shell reads and writes on a thread of its own, and its screen is kept in memory only.

use super::marks::Marks;
use crate::theme;
use crate::ui::Backend;
use agentmind_desktop::app::{Shown, Typed};
pub use agentmind_desktop::shell::Size;
use agentmind_desktop::shell::{Start, random_id};
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoopSender, Msg};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, Term};
use alacritty_terminal::vte::ansi::Processor;
use std::borrow::Cow;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

const HISTORY: usize = 10_000;

#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    Changed,
    /// A command began or ended.
    Marked,
    /// Only of a shell on another device: it is there, its device is away and why, and a program holds its picture back.
    Here,
    Away(String),
    Holds,
    Refused(String),
    Ended,
}

/// Hears what the shell does, on its thread.
#[derive(Clone)]
pub struct Ear(Arc<Inner>);

struct Inner {
    told: async_channel::Sender<Told>,
    /// The window was told of a change and has not looked yet.
    waits: AtomicBool,
    dark: AtomicBool,
    shell: OnceLock<To>,
}

enum To {
    Here(EventLoopSender),
    There(Box<dyn Fn(Typed) + Send + Sync>),
}

impl Ear {
    fn new(told: async_channel::Sender<Told>, dark: bool) -> Self {
        Self(Arc::new(Inner { told, waits: false.into(), dark: dark.into(), shell: OnceLock::new() }))
    }

    fn send(&self, message: Msg) {
        match (self.0.shell.get(), message) {
            // It fails only once the shell has ended.
            (Some(To::Here(shell)), message) => drop(shell.send(message)),
            (Some(To::There(shell)), Msg::Input(bytes)) => shell(Typed::Bytes(bytes.into_owned())),
            (Some(To::There(shell)), Msg::Resize(WindowSize { num_lines, num_cols, cell_width, cell_height })) => {
                shell(Typed::Grid([num_cols, num_lines, cell_width, cell_height]))
            }
            (Some(To::There(shell)), Msg::Shutdown) => shell(Typed::End),
            (None, _) => {}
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
    marks: Arc<Mutex<Marks>>,
    /// The operating system where it runs, as `std::env::consts::OS` names it.
    system: Arc<OnceLock<String>>,
    /// Of a shell on another device. The library has its own for one of this device.
    parser: Arc<Mutex<Processor>>,
}

impl Shell {
    /// Starts a program, so never on the window's thread. `around` is the data folder and what more the shell finds in its
    /// environment.
    pub fn start(
        folder: &Path,
        around: (&Path, Vec<(String, String)>),
        size: Size,
        dark: bool,
        told: async_channel::Sender<Told>,
    ) -> io::Result<Self> {
        Self::start_with(None, folder, around, size, dark, told)
    }

    fn start_with(
        program: Option<&str>,
        folder: &Path,
        (data, more): (&Path, Vec<(String, String)>),
        size: Size,
        dark: bool,
        told: async_channel::Sender<Told>,
    ) -> io::Result<Self> {
        let mark = random_id();
        let new = Self::empty(&mark, size, dark, told.clone());
        let _ = new.system.set(std::env::consts::OS.into());
        let (screen, ear, hears) = (new.screen.clone(), new.ear.clone(), new.marks.clone());
        let heard = move |bytes: &[u8]| {
            if locked(&hears).hear(bytes) {
                let _ = told.try_send(Told::Marked);
            }
        };
        let start = Start { folder, more, size, data, mark: &mark };
        let shell = match program {
            None => start.own(screen, ear, heard),
            program => start.shell(program, screen, ear, heard),
        }?;
        // Nobody else can have set it.
        let _ = new.ear.0.shell.set(To::Here(shell));
        Ok(new)
    }

    fn empty(mark: &str, size: Size, dark: bool, told: async_channel::Sender<Told>) -> Self {
        let ear = Ear::new(told, dark);
        // A program could fill the clipboard with a command that the person then pastes.
        let config = Config { scrolling_history: HISTORY, osc52: Osc52::Disabled, ..Config::default() };
        let screen = Arc::new(FairMutex::new(Term::new(config, &size, ear.clone())));
        let marks = Arc::new(Mutex::new(Marks::new(mark, size)));
        Self { screen, ear, marks, system: Arc::default(), parser: Arc::default() }
    }

    /// In the folder of a session on another device of this person. Its screen is kept here.
    pub fn there(
        backend: &Backend,
        session: &str,
        size: Size,
        dark: bool,
        told: async_channel::Sender<Told>,
    ) -> Result<Self, String> {
        let mark = random_id();
        let new = Self::empty(&mark, size, dark, told.clone());
        let (screen, ear, marks) = (new.screen.clone(), new.ear.clone(), new.marks.clone());
        let (system, parser) = (new.system.clone(), new.parser.clone());
        let tell = move |shown: Shown| {
            let news = match shown {
                Shown::Here(name) => {
                    let _ = system.set(name.into());
                    Told::Here
                }
                Shown::Printed(bytes) => {
                    if locked(&marks).hear(bytes) {
                        let _ = told.try_send(Told::Marked);
                    }
                    let mut parser = locked(&parser);
                    parser.advance(&mut *screen.lock(), bytes);
                    if parser.sync_bytes_count() == 0 {
                        return ear.send_event(Event::Wakeup);
                    }
                    Told::Holds
                }
                Shown::Away(why) => Told::Away(why),
                Shown::Ended => Told::Ended,
                Shown::Refused(why) => Told::Refused(why),
            };
            let _ = told.try_send(news);
        };
        let shell = backend.shell_there(session, &mark, size, tell)?;
        // Nobody else can have set it.
        let _ = new.ear.0.shell.set(To::There(shell));
        Ok(new)
    }

    /// Shows what a program holds back for too long, perhaps because it ended meanwhile.
    pub fn let_go(&self) {
        let mut parser = locked(&self.parser);
        if parser.sync_timeout().sync_timeout().is_some_and(|until| until <= Instant::now()) {
            parser.stop_sync(&mut *self.screen.lock());
            self.ear.send_event(Event::Wakeup);
        }
    }

    pub fn system(&self) -> &str {
        self.system.get().map_or("", |system| system)
    }

    /// `sh` reads no file of the person who runs the tests.
    #[cfg(all(test, unix))]
    pub fn start_in_sh(folder: &Path, size: Size, told: async_channel::Sender<Told>) -> io::Result<Self> {
        Self::start_with(Some("/bin/sh"), folder, (folder, vec![]), size, true, told)
    }

    pub fn marks(&self) -> MutexGuard<'_, Marks> {
        locked(&self.marks)
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.ear.write(bytes);
    }

    pub fn resize(&self, size: Size) {
        self.ear.send(Msg::Resize(size.into()));
        self.marks().resize(size);
        self.screen.lock().resize(size);
    }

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

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
