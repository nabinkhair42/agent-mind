//! Where a command begins and ends, by the marks that the shell prints (`crates/engine/src/shell.rs`), and what a command
//! from the button "Run" printed between the two. Nothing else of a terminal is kept here, so nothing else can leave it.

use super::shell::Size;
use crate::ui::runs::Block;
use agentmind_desktop::ran::Output;
use alacritty_terminal::Term;
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{BidirectionalIterator as _, Dimensions as _};
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::term::Config;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::Processor;

/// More lines than the agent gets, so that the secret filter sees where a key begins.
const KEPT: usize = 2_000;
/// The longest end of a mark: an exit code of Windows.
const LONGEST: usize = 24;

pub struct Marks {
    begin: Vec<u8>,
    /// The start of a mark whose rest did not come yet.
    half: Vec<u8>,
    size: Size,
    /// None until the shell said once that it waits for a command. Some shells never do.
    waits: Option<bool>,
    /// What the person typed that may stand behind the prompt, and whether Enter was the end of it.
    typed: Option<bool>,
    run: Option<Run>,
}

struct Run {
    block: Block,
    step: Step,
    /// What it prints. Until the shell says where it begins, from the line after the command on.
    out: Option<Recorder>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    /// Several lines wait for the Enter of the person.
    Pasted,
    Entered,
    Runs,
    /// This shell does not say where a command ends, and the person has typed something since.
    Closed,
    Over(i64),
}

impl Marks {
    pub fn new(mark: &str, size: Size) -> Self {
        let begin = format!("\x1b]7717;{mark};").into_bytes();
        Self { begin, half: Vec::new(), size, waits: None, typed: None, run: None }
    }

    pub fn resize(&mut self, size: Size) {
        self.size = size;
        if let Some(out) = self.run.as_mut().and_then(|run| run.out.as_mut()) {
            out.screen.resize(size);
        }
    }

    /// Whether the shell says where a command ends.
    pub fn says(&self) -> bool {
        self.waits.is_some()
    }

    /// It waits for a command, and nothing stands behind its prompt.
    pub fn is_free(&self) -> bool {
        self.waits == Some(true) && self.typed.is_none()
    }

    /// All that the shell prints comes through here. Returns whether something began or ended.
    pub fn hear(&mut self, bytes: &[u8]) -> bool {
        let mut new = false;
        let joined;
        let mut rest = if self.half.is_empty() {
            bytes
        } else {
            joined = [std::mem::take(&mut self.half), bytes.to_vec()].concat();
            &joined[..]
        };
        while let Some(at) = rest.iter().position(|b| *b == 0x1b) {
            let from = &rest[at..];
            if !from.starts_with(&self.begin) {
                if self.begin.starts_with(from) {
                    self.print(&rest[..at]);
                    self.half = from.to_vec();
                    return new;
                }
                self.print(&rest[..=at]);
                rest = &rest[at + 1..];
                continue;
            }
            let word = &from[self.begin.len()..];
            let end = word.iter().take(LONGEST).position(|b| matches!(b, 0x07 | 0x1b));
            self.print(&rest[..at]);
            match end {
                Some(end) => {
                    self.mark(&word[..end]);
                    new = true;
                    rest = &word[end..];
                    // Behind an Escape stands a backslash, which the recorder drops with it.
                    rest = rest.strip_prefix(b"\x07").unwrap_or(rest);
                }
                None if word.len() < LONGEST => {
                    self.half = from.to_vec();
                    return new;
                }
                None => rest = word,
            }
        }
        self.print(rest);
        new
    }

    fn mark(&mut self, word: &[u8]) {
        if word == b"C" {
            self.waits = Some(false);
            self.typed = self.typed.filter(|entered| !entered);
            if let Some(run) = self.run.as_mut().filter(|run| run.step == Step::Entered) {
                (run.step, run.out) = (Step::Runs, Some(Recorder::new(self.size)));
            }
            return;
        }
        let Some(code) = std::str::from_utf8(word).ok().and_then(|word| word.parse().ok()) else { return };
        let first = self.waits.replace(true).is_none();
        // Its lines went to the program, or run next.
        self.typed = self.typed.filter(|entered| !entered);
        match self.run.as_mut() {
            // It came while the shell still started, and is read now.
            Some(run) if run.step == Step::Entered && first => {}
            // The shell itself refused an entered one, and said why.
            Some(run) if matches!(run.step, Step::Entered | Step::Runs) => run.step = Step::Over(code),
            // It was taken back, with Ctrl+C.
            Some(run) if run.step == Step::Pasted => self.run = None,
            _ => {}
        }
    }

    fn print(&mut self, bytes: &[u8]) {
        let Some(run) = &mut self.run else { return };
        match (run.step, &mut run.out) {
            (Step::Entered | Step::Runs, Some(out)) => out.print(bytes),
            (Step::Entered, None) => {
                if let Some(end) = bytes.iter().position(|b| *b == b'\n') {
                    run.out.insert(Recorder::new(self.size)).print(&bytes[end + 1..]);
                }
            }
            _ => {}
        }
    }

    /// The command goes into the shell now. One that does not go with Enter waits for that of the person.
    pub fn begin(&mut self, block: Block, enter: bool) {
        self.run = Some(Run { block, step: if enter { Step::Entered } else { Step::Pasted }, out: None });
    }

    /// The person typed this. A command that they change is their own, and nobody hears of it.
    pub fn typed(&mut self, bytes: &[u8]) {
        // Ctrl+C takes away what stands behind the prompt.
        let enter = bytes.ends_with(b"\r") || bytes.ends_with(b"\x03");
        self.typed = Some(enter);
        let says = self.says();
        let Some(run) = &mut self.run else { return };
        match run.step {
            Step::Pasted if bytes == b"\r" => run.step = Step::Entered,
            Step::Pasted => self.run = None,
            Step::Entered if says => self.run = None,
            Step::Entered if enter => run.step = Step::Closed,
            _ => {}
        }
    }

    /// Whether the command that is here has begun, and whether it ended.
    pub fn now(&self) -> Option<(bool, bool)> {
        self.run.as_ref().map(|run| (run.step != Step::Pasted, matches!(run.step, Step::Over(_))))
    }

    /// What it printed so far. It is forgotten here then, so it goes only once.
    pub fn take(&mut self, block: Block) -> Option<Output> {
        let run = self.run.take_if(|run| run.block == block && run.step != Step::Pasted)?;
        let code = if let Step::Over(code) = run.step { Some(code) } else { None };
        let (text, lines) = run.out.map(Recorder::read).unwrap_or_default();
        Some(Output { text, lines, code })
    }
}

/// A screen of its own, which nobody sees, so that what a program drew over is gone here too.
struct Recorder {
    screen: Term<VoidListener>,
    parser: Processor,
    lines: usize,
}

impl Recorder {
    fn new(size: Size) -> Self {
        let config = Config { scrolling_history: KEPT, ..Config::default() };
        Self { screen: Term::new(config, &size, VoidListener), parser: Processor::new(), lines: 0 }
    }

    fn print(&mut self, bytes: &[u8]) {
        self.lines += bytes.iter().filter(|b| **b == b'\n').count();
        self.parser.advance(&mut self.screen, bytes);
    }

    fn read(mut self) -> (String, usize) {
        self.parser.stop_sync(&mut self.screen);
        let screen = &self.screen;
        let end = Point::new(screen.bottommost_line(), screen.last_column());
        let mut text = screen.bounds_to_string(Point::new(screen.topmost_line(), Column(0)), end);
        text.truncate(text.trim_end().len());
        // zsh puts this behind an output that does not end with a line of its own.
        let mut cells = screen.grid().iter_from(end);
        while cells.cell().c == ' ' && cells.prev().is_some() {}
        if cells.cell().c == '%' && cells.cell().flags.contains(Flags::INVERSE) {
            text.pop();
        }
        let lines = if screen.history_size() < KEPT { text.lines().count() } else { self.lines };
        (text, lines)
    }
}
