//! The terminal of a session: the person's own shell in its folder. It goes on while other pages are open and while the window
//! is closed, and ends with AgentMind. Nothing of it is stored or shared, and AgentMind never types into it by itself.

mod bar;
mod input;
mod keys;
mod screen;
mod several;
mod shell;

use super::ToggleTerminal;
use super::parts;
use super::picture::with_menu;
use super::popup::{Item, Row};
use crate::changes_view::note;
use crate::theme;
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use bar::{Lines, Place};
use gpui_kit::component::input::{Copy, Paste};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName};
use gpui_kit::*;
use input::Typing;
use screen::{AROUND, Letters, Paint, Under};
pub use several::Terminals;
use shell::{Shell, Size, Told};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// What `keys::mouse` calls the wheel, and what it adds while the mouse moves.
const WHEEL: u8 = 64;
const MOVES: u8 = 32;

/// The keys that belong to the shell here, although they do something else in the rest of the window.
pub fn bind_keys(cx: &mut App) {
    let everywhere = ["escape", "tab", "shift-tab", "shift-f10", "pageup", "pagedown"];
    cx.bind_keys(everywhere.map(|keys| KeyBinding::new(keys, NoAction, Some("Terminal"))));
    // Ctrl with a letter is a command of the shell, but for the one that leads out of it. On a Mac the window has Cmd instead.
    if !cfg!(target_os = "macos") {
        let out = parts::keys(&ToggleTerminal, cx).map(|keys| keys.unparse(cx.platform_info().os));
        let ctrl = ('a'..='z').chain(['[', ']', '\\', '/']).map(|key| format!("ctrl-{key}"));
        let in_terminal = Rc::new(KeyBindingContextPredicate::parse("Terminal").expect("a valid context"));
        let shells = ctrl.filter(|keys| Some(keys) != out.as_ref()).map(|keys| {
            KeyBinding::load(&keys, Box::new(NoAction), Some(in_terminal.clone()), false, None, cx)
                .expect("a valid key")
        });
        let shells: Vec<_> = shells.collect();
        cx.bind_keys(shells);
    }
    // Elsewhere VS Code has no key for it either: Ctrl+K belongs to the shell.
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-k", Clear, Some("Terminal"))]);
    }
}

actions!(terminal, [Clear]);

/// The shell has ended, by its own `exit` or because its session went away.
pub struct Ended;

enum State {
    /// It starts when it is drawn for the first time, because only then its size is known.
    New,
    Starts,
    Runs(Shell),
    Failed(SharedString),
    Ended,
}

/// What the shell finds in its environment beside the usual. It is asked for away from the window's thread.
pub type Environment = Arc<dyn Fn() -> Vec<(String, String)> + Send + Sync>;

pub struct Terminal {
    folder: PathBuf,
    more: Environment,
    state: State,
    /// Starts the shell and then hears from it.
    work: Task<()>,
    /// The person has typed in this shell.
    typed: bool,
    /// What `run` types when the shell is there.
    first: Option<String>,
    size: Option<Size>,
    /// Where its first letter was drawn, and how large a letter is.
    drawn: Option<(Point<Pixels>, Letters)>,
    /// The same for the scrollbar.
    place: Rc<Cell<Place>>,
    focus: FocusHandle,
    /// What an input method has not finished yet.
    composing: String,
    /// The part of a line that the wheel has gone so far.
    wheel: f32,
    /// The button that a program holds, or the person's own selection.
    held: Option<Held>,
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Selecting,
    Program(u8, (usize, usize)),
}

impl EventEmitter<Ended> for Terminal {}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Terminal {
    pub fn new(folder: PathBuf, more: Environment, cx: &mut Context<Self>) -> Self {
        Self {
            folder,
            more,
            state: State::New,
            work: Task::ready(()),
            typed: false,
            first: None,
            size: None,
            drawn: None,
            place: Rc::default(),
            focus: cx.focus_handle(),
            composing: String::new(),
            wheel: 0.,
            held: None,
        }
    }

    /// Ends the shell and what runs in it.
    pub fn end(&mut self, cx: &mut Context<Self>) {
        (self.state, self.work) = (State::Ended, Task::ready(()));
        cx.emit(Ended);
        cx.notify();
    }

    /// The shell has ended by itself. Where nobody typed anything yet, it could not work here, and the person must hear of that.
    fn over(&mut self, cx: &mut Context<Self>) {
        if self.typed {
            return self.end(cx);
        }
        self.state = State::Failed("Your shell ended by itself right after it started.".into());
        cx.notify();
    }

    /// Types a command, once the shell is there.
    pub fn run(&mut self, line: String, cx: &mut Context<Self>) {
        let line = line + "\r";
        if self.shell().is_some() { self.send(line.into_bytes(), cx) } else { self.first = Some(line) }
    }

    fn shell(&self) -> Option<&Shell> {
        if let State::Runs(shell) = &self.state { Some(shell) } else { None }
    }

    fn mode(&self) -> TermMode {
        self.shell().map_or(TermMode::NONE, |shell| *shell.screen.lock().mode())
    }

    /// It was drawn with so much room.
    fn fit(&mut self, size: Size, dark: bool, cx: &mut Context<Self>) {
        let changed = self.size.replace(size) != Some(size);
        match &self.state {
            State::New => self.start(size, dark, cx),
            State::Runs(shell) => {
                if changed {
                    shell.resize(size);
                }
                shell.dark(dark);
                shell.looked();
            }
            _ => {}
        }
    }

    fn start(&mut self, size: Size, dark: bool, cx: &mut Context<Self>) {
        (self.state, self.typed) = (State::Starts, false);
        let (tell, told) = async_channel::unbounded();
        let (folder, more) = (self.folder.clone(), self.more.clone());
        let starts = cx.background_spawn(async move { Shell::start(&folder, &more(), size, dark, tell) });
        self.work = cx.spawn(async move |this, cx| {
            let started = starts.await;
            let _ = this.update(cx, |this, cx| {
                this.state = match started {
                    Ok(shell) => {
                        // The panel can have another size by now.
                        if let Some(now) = this.size.filter(|now| *now != size) {
                            shell.resize(now);
                        }
                        State::Runs(shell)
                    }
                    Err(e) => State::Failed(e.to_string().into()),
                };
                if let Some(line) = this.first.take_if(|_| matches!(this.state, State::Runs(_))) {
                    this.send(line.into_bytes(), cx);
                }
                cx.notify();
            });
            while let Ok(told) = told.recv().await {
                let heard = this.update(cx, |this, cx| match told {
                    Told::Changed => cx.notify(),
                    Told::Ended => this.over(cx),
                });
                if heard.is_err() || told == Told::Ended {
                    return;
                }
            }
        });
    }

    /// From the person's keyboard. The page goes back to its end, where it is seen.
    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if let Some(shell) = self.shell() {
            let mut screen = shell.screen.lock();
            screen.selection = None;
            screen.scroll_display(Scroll::Bottom);
            drop(screen);
            shell.write(bytes);
            self.typed = true;
            cx.notify();
        }
    }

    fn selected(&self) -> Option<String> {
        self.shell()?.screen.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.selected() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.send(keys::pasted(&text, self.mode()), cx);
        }
    }

    /// A program with a page of its own draws that itself.
    fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.mode().contains(TermMode::ALT_SCREEN) {
            self.select(screen::clear, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let held = &keys.modifiers;
        let (mac, windows) = (cfg!(target_os = "macos"), cfg!(windows));
        // Ctrl+C stops a program, so elsewhere than on a Mac these two need Shift. Windows also takes them without it.
        let ours = if mac { held.platform && !held.control } else { held.control && held.shift };
        let plain = windows && held.control && !held.shift && !held.alt;
        match keys.key.as_str() {
            "c" if ours => self.copy(cx),
            "v" if ours || plain => self.paste(cx),
            "c" if plain && self.selected().is_some() => {
                self.copy(cx);
                self.select(|screen| screen.selection = None, cx);
            }
            "pageup" | "pagedown" if held.shift && !self.mode().contains(TermMode::ALT_SCREEN) => {
                let page = if keys.key == "pageup" { Scroll::PageUp } else { Scroll::PageDown };
                self.select(|screen| screen.scroll_display(page), cx);
            }
            _ => match keys::bytes(keys, self.mode()) {
                Some(bytes) => self.send(bytes, cx),
                None => return,
            },
        }
        cx.stop_propagation();
    }

    /// Changes what is seen, and not what the shell knows.
    fn select(&self, change: impl FnOnce(&mut alacritty_terminal::Term<shell::Ear>), cx: &mut Context<Self>) {
        if let Some(shell) = self.shell() {
            change(&mut shell.screen.lock());
            cx.notify();
        }
    }

    fn at(&self, at: Point<Pixels>) -> Option<Under> {
        let (corner, letters) = self.drawn.as_ref()?;
        Some(letters.at(*corner, at, self.size?))
    }

    /// The program in the terminal wants the mouse for itself. With Shift it stays the person's.
    fn takes_mouse(&self, held: Modifiers) -> bool {
        !held.shift && self.mode().intersects(TermMode::MOUSE_MODE) && self.mode().contains(TermMode::SGR_MOUSE)
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let Some(Under { line, column, side }) = self.at(event.position) else { return };
        if self.takes_mouse(event.modifiers) {
            self.held = Some(Held::Program(0, (column, line)));
            return self.program_hears(0, event.modifiers, (column, line), true);
        }
        let to_open = event.modifiers.secondary(cx);
        let mut url = None;
        self.select(
            |screen| {
                let place = screen::seen(screen, line, column);
                if to_open {
                    url = screen::link(screen, place);
                }
                let kind = match event.click_count {
                    2 => SelectionType::Semantic,
                    3 => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                screen.selection = Some(Selection::new(kind, place, side));
            },
            cx,
        );
        match url {
            Some(url) => cx.open_url(&url),
            None => self.held = Some(Held::Selecting),
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(Under { line, column, side }) = self.at(event.position) else { return };
        match self.held {
            // It was let go where nobody told us.
            Some(_) if event.pressed_button.is_none() => self.held = None,
            Some(Held::Selecting) => self.select(
                |screen| {
                    let place = screen::seen(screen, line, column);
                    if let Some(selection) = &mut screen.selection {
                        selection.update(place, side);
                    }
                },
                cx,
            ),
            Some(Held::Program(button, last)) if last != (column, line) => {
                self.held = Some(Held::Program(button, (column, line)));
                if self.mode().intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                    self.program_hears(button + MOVES, event.modifiers, (column, line), true);
                }
            }
            _ => {}
        }
    }

    fn release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        match self.held.take() {
            Some(Held::Program(button, last)) => {
                let at = self.at(event.position).map_or(last, |Under { line, column, .. }| (column, line));
                self.program_hears(button, event.modifiers, at, false);
            }
            Some(Held::Selecting) => self.select(
                |screen| {
                    if screen.selection.as_ref().is_some_and(Selection::is_empty) {
                        screen.selection = None;
                    }
                },
                cx,
            ),
            None => {}
        }
    }

    fn program_hears(&self, button: u8, held: Modifiers, at: (usize, usize), pressed: bool) {
        if let Some(shell) = self.shell() {
            shell.write(keys::mouse(button, held, at, pressed));
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (Some((_, letters)), Some(Under { line, column, .. })) = (&self.drawn, self.at(event.position)) else {
            return;
        };
        if event.touch_phase == TouchPhase::Started {
            self.wheel = 0.;
        }
        let height = letters.cell.height;
        self.wheel += event.delta.pixel_delta(height).y / height;
        let lines = self.wheel.trunc();
        self.wheel -= lines;
        cx.stop_propagation();
        if lines == 0. {
            return;
        }
        let (up, mode) = (lines > 0., self.mode());
        // At most a screen at once: nobody sees more, and each one is a message to the program.
        let times = (lines.abs() as usize).min(self.size.map_or(1, |size| size.lines.into()));
        if self.takes_mouse(event.modifiers) {
            for _ in 0..times {
                self.program_hears(WHEEL + !up as u8, event.modifiers, (column, line), true);
            }
        } else if mode.contains(TermMode::ALT_SCREEN) {
            // A program with a page of its own has no lines above it. Most of them move by the arrow keys.
            if mode.contains(TermMode::ALTERNATE_SCROLL)
                && let Some(arrow) = keys::bytes(&arrow(up), mode)
                && let Some(shell) = self.shell()
            {
                shell.write(arrow.repeat(times));
            }
        } else {
            self.select(|screen| screen.scroll_display(Scroll::Delta(lines as i32)), cx);
        }
    }

    fn rows(this: &Entity<Self>, selected: bool, keys: Option<Keystroke>) -> Vec<Row> {
        let item = |name: &'static str, icon: Icon, act: fn(&mut Self, &mut Context<Self>)| {
            let this = this.clone();
            Item::new(name, icon, move |_, cx| this.update(cx, act))
        };
        vec![
            Row::Item(Item { off: !selected, ..item("Copy", IconName::Copy.into(), Self::copy) }),
            Row::Item(item("Paste", assets::IconName::ClipboardPaste.into(), Self::paste)),
            Row::Item(Item { keys, ..item("Clear", assets::IconName::Eraser.into(), Self::clear) }),
        ]
    }
}

fn arrow(up: bool) -> Keystroke {
    Keystroke { key: if up { "up" } else { "down" }.into(), ..Keystroke::default() }
}

impl Render for Terminal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let State::Failed(why) = &self.state {
            let again = parts::normal("retry", "Try again").icon(assets::IconName::RefreshCw).on_click(cx.listener(
                |this, _, _, cx| {
                    this.state = State::New;
                    cx.notify();
                },
            ));
            let note = note(Some("The terminal did not start"), why.clone(), cx).child(again.mt(theme::CLOSE));
            return note.into_any_element();
        }
        let (view, painted) = (cx.entity(), cx.entity());
        let (dark, focus) = (cx.theme().is_dark(), self.focus.clone());
        let paint = Paint { dark, selected: cx.theme().selection };
        let draws = canvas(
            move |bounds, window, cx| {
                let letters = Letters::new(window, cx);
                let corner = bounds.origin + point(AROUND, AROUND);
                view.update(cx, |this, cx| {
                    this.fit(letters.fit(bounds.size), dark, cx);
                    this.drawn = Some((corner, letters.clone()));
                    this.place.set(Place { page: bounds, line: letters.cell.height });
                    let screen = this.shell().map(|shell| screen::read(&shell.screen.lock(), paint));
                    (corner, letters, screen, this.composing.clone())
                })
            },
            move |bounds, (corner, letters, screen, composing), window, cx| {
                let Some(screen) = screen else { return };
                let cursor = screen.cursor.as_ref().map(|at| letters.place(corner, at.line, at.column, 1));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    letters.draw_screen(&screen, &composing, focus.is_focused(window), corner, window, cx);
                });
                window.handle_input(&focus, Typing { terminal: painted, cursor }, cx);
            },
        );
        let lines = self.shell().map(|shell| Lines { screen: shell.screen.clone(), place: self.place.clone() });
        let page = div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .role(Role::Terminal)
            .aria_label("Terminal")
            .relative()
            .size_full()
            .bg(cx.theme().title_bar)
            .cursor_text()
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &Clear, _, cx| this.clear(cx)))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .on_scroll(cx.listener(Self::scroll))
            .child(draws.size_full())
            .children(lines.map(|lines| Scrollbar::vertical(&lines)));
        let (this, screen) = (cx.entity(), self.shell().map(|shell| shell.screen.clone()));
        let keys = parts::keys(&Clear, cx);
        let rows = move || {
            let selected = screen.as_ref().is_some_and(|screen| screen.lock().selection.is_some());
            Self::rows(&this, selected, keys.clone())
        };
        with_menu(page, "Terminal", None, rows).into_any_element()
    }
}

#[cfg(test)]
mod tests;
