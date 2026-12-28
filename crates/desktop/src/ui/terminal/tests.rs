use super::*;
use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Column, Point as Place};
use core::prelude::v1::test;
use std::time::{Duration, Instant};

fn shows(terminal: &Entity<Terminal>, cx: &mut VisualTestContext) -> String {
    terminal.read_with(cx, |terminal, _| {
        let screen = terminal.shell().unwrap().screen.lock();
        screen.bounds_to_string(
            Place::new(screen.topmost_line(), Column(0)),
            Place::new(screen.bottommost_line(), screen.last_column()),
        )
    })
}

fn wait(terminal: &Entity<Terminal>, words: &str, cx: &mut VisualTestContext) {
    wait_until(terminal, words, |shown| shown.contains(words), cx);
}

fn wait_until(terminal: &Entity<Terminal>, what: &str, is: impl Fn(&str) -> bool, cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_secs(20);
    while !is(&shows(terminal, cx)) {
        assert!(Instant::now() < until, "{what} is not in: {}", shows(terminal, cx));
        std::thread::sleep(Duration::from_millis(20));
        cx.run_until_parked();
    }
}

/// Waits until the shell asks for a command. Keys that come one by one while it changes over can get lost.
fn prompt(terminal: &Entity<Terminal>, cx: &mut VisualTestContext) {
    wait_until(terminal, "the prompt", |shown| shown.trim_end().ends_with(['$', '#']), cx);
}

#[gpui_kit::test]
fn what_is_typed_reaches_the_shell_and_escape_too(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
        crate::ui::bind_keys(Default::default(), cx);
    });
    let folder = std::env::temp_dir();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let terminal = cx.new(|cx| {
            let mut terminal = Terminal::new(At::Here(folder.clone(), std::sync::Arc::new(Default::default)), cx);
            let size = Size { columns: 40, lines: 10, cell: (8, 16) };
            let shell = Shell::start_in_sh(&folder, size, async_channel::unbounded().0).unwrap();
            (terminal.state, terminal.size) = (State::Runs(shell), Some(size));
            terminal
        });
        made = Some(terminal.clone());
        gpui_kit::component::Root::new(terminal, window, cx)
    });
    let terminal = made.unwrap();
    // The person types while the shell still starts.
    let shell = terminal.update(cx, |terminal, _| std::mem::replace(&mut terminal.state, State::Starts));
    cx.update(|window, cx| terminal.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();
    cx.simulate_input("echo e$((1+2))f");
    cx.simulate_keystrokes("enter");
    terminal.update(cx, |terminal, cx| {
        terminal.state = shell;
        terminal.send_first(cx);
    });
    wait(&terminal, "e3f", cx);
    prompt(&terminal, cx);
    cx.simulate_input("echo a$((40+2))b");
    cx.simulate_keystrokes("enter");
    wait(&terminal, "a42b", cx);
    prompt(&terminal, cx);
    // Without a shell these keys go back, or to the next button.
    cx.simulate_input("echo c$((1+2))d; cat -v");
    cx.simulate_keystrokes("enter");
    wait(&terminal, "c3d", cx); // Until then the shell itself would take the next keys.
    cx.simulate_keystrokes("escape tab enter");
    // The terminal shows them first, and then `cat` once more. Before that nothing runs that Ctrl-C could stop.
    wait_until(&terminal, "^[ twice", |shown| shown.matches("^[").count() > 1, cx);
    cx.simulate_keystrokes("ctrl-c");
    prompt(&terminal, cx);
    if cfg!(target_os = "macos") {
        cx.simulate_keystrokes("cmd-k");
        assert!(!shows(&terminal, cx).contains("a42b"));
    }
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("echo x$((1+1))y\n".into())));
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-shift-v" });
    wait(&terminal, "x2y", cx);
    terminal.update(cx, |terminal, cx| terminal.over(cx));
    assert!(terminal.read_with(cx, |terminal, _| matches!(terminal.state, State::Ended)));
    // Nobody typed in this one: it says so and stays.
    terminal.update(cx, |terminal, cx| {
        terminal.typed = false;
        terminal.over(cx)
    });
    assert!(terminal.read_with(cx, |terminal, _| matches!(terminal.state, State::Failed(_))));
}
