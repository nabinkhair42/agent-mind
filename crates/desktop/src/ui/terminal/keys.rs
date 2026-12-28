//! Letters are not here: they come as text, so that every keyboard and input method works.

use alacritty_terminal::term::TermMode;
use gpui_kit::{Keystroke, Modifiers};

const MAC: bool = cfg!(target_os = "macos");

/// None for a key that is typed as text, or that means nothing. The shell can be on another device, with this `system`.
pub fn bytes(keys: &Keystroke, mode: TermMode, system: &str) -> Option<Vec<u8>> {
    encode(keys, mode, MAC, system).map(String::into_bytes)
}

/// `mac` is about the keyboard, and `system` about the shell.
fn encode(keys: &Keystroke, mode: TermMode, mac: bool, system: &str) -> Option<String> {
    let Modifiers { control, alt, shift, platform, .. } = keys.modifiers;
    let key = keys.key.as_str();
    if platform {
        // As in every text field of a Mac: to the start and the end of the line, and away with what is before.
        // PowerShell has Home, End and Ctrl+Home for them.
        let [start, end, away] =
            if system == "windows" { ["\x1b[H", "\x1b[F", "\x1b[1;5H"] } else { ["\x01", "\x05", "\x15"] };
        return match key {
            "left" if mac => Some(start.into()),
            "right" if mac => Some(end.into()),
            "backspace" if mac => Some(away.into()),
            _ => None,
        };
    }
    // A word back and a word on. The shells of a Mac know only these two for it, and PowerShell only Ctrl with an arrow.
    let word =
        if mac { alt && !control } else { system == "macos" && !mode.contains(TermMode::ALT_SCREEN) && alt != control };
    if word && !shift && matches!(key, "left" | "right") {
        let [back, on] = if system == "windows" { ["\x1b[1;5D", "\x1b[1;5C"] } else { ["\x1bb", "\x1bf"] };
        return Some(if key == "left" { back.into() } else { on.into() });
    }
    let held = 1 + shift as u8 + alt as u8 * 2 + control as u8 * 4;
    let letter = |end: char, app: bool| match held {
        1 if app => format!("\x1bO{end}"),
        1 => format!("\x1b[{end}"),
        _ => format!("\x1b[1;{held}{end}"),
    };
    let number = |n: u8| if held == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{held}~") };
    let app = mode.contains(TermMode::APP_CURSOR);
    let after_escape = |text: &str| if alt { format!("\x1b{text}") } else { text.into() };
    Some(match key {
        // A new line in the text of an agent, and in most shells.
        "enter" if shift || alt => "\x1b\r".into(),
        "enter" => "\r".into(),
        "backspace" => after_escape(if control { "\x08" } else { "\x7f" }),
        "tab" if shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => after_escape("\x1b"),
        "up" => letter('A', app),
        "down" => letter('B', app),
        "right" => letter('C', app),
        "left" => letter('D', app),
        "home" => letter('H', app),
        "end" => letter('F', app),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => letter('P', true),
        "f2" => letter('Q', true),
        "f3" => letter('R', true),
        "f4" => letter('S', true),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        // The right Alt key of many keyboards, which Windows gives as both. It types a letter.
        _ if control && alt && keys.key_char.is_some() => return None,
        _ if control => after_escape(&control_letter(key)?.to_string()),
        // On a Mac this key types signs such as @ and |.
        _ if alt && !mac && key.chars().count() == 1 => {
            format!("\x1b{}", if shift { key.to_uppercase() } else { key.into() })
        }
        _ => return None,
    })
}

fn control_letter(key: &str) -> Option<char> {
    let mut letters = key.chars();
    let letter = match (key, letters.next()?, letters.next()) {
        ("space", ..) => '@',
        (_, '/', None) => '_',
        (_, '2', None) => '@',
        (_, '6', None) => '^',
        (_, '-', None) => '_',
        (_, letter @ ('a'..='z' | '@' | '[' | '\\' | ']' | '^' | '_'), None) => letter,
        _ => return None,
    };
    Some((letter as u8 & 0x1f) as char)
}

/// `at` counts from 0.
pub fn mouse(button: u8, held: Modifiers, at: (usize, usize), pressed: bool) -> Vec<u8> {
    let button = button + held.shift as u8 * 4 + held.alt as u8 * 8 + held.control as u8 * 16;
    format!("\x1b[<{button};{};{}{}", at.0 + 1, at.1 + 1, if pressed { 'M' } else { 'm' }).into_bytes()
}

/// Text from the clipboard. Where the program asked for it, it is told where the text begins and ends, and no text can
/// end it early and run what follows.
pub fn pasted(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{}\x1b[201~", text.replace(['\x1b', '\u{9b}'], "")).into_bytes()
    } else {
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn of(keys: &'static str, mode: TermMode, mac: bool) -> Option<String> {
        encode(&Keystroke::parse(keys).unwrap(), mode, mac, if mac { "macos" } else { "linux" })
    }

    #[test]
    fn keys_are_what_a_terminal_sends() {
        let plain = TermMode::default();
        for (keys, sent) in [
            ("enter", "\r"),
            ("shift-enter", "\x1b\r"),
            ("shift-tab", "\x1b[Z"),
            ("escape", "\x1b"),
            ("backspace", "\x7f"),
            ("up", "\x1b[A"),
            ("ctrl-right", "\x1b[1;5C"),
            ("shift-f5", "\x1b[15;2~"),
            ("f1", "\x1bOP"),
            ("delete", "\x1b[3~"),
            ("ctrl-c", "\x03"),
            ("ctrl-[", "\x1b"),
            ("ctrl-space", "\0"),
            ("ctrl-/", "\x1f"),
            ("ctrl-alt-d", "\x1b\x04"),
        ] {
            assert_eq!([true, false].map(|mac| of(keys, plain, mac)), [Some(sent.into()), Some(sent.into())], "{keys}");
        }
        assert_eq!(of("up", TermMode::APP_CURSOR, true).as_deref(), Some("\x1bOA"), "as vim asks for it");
        for typed in ["a", "shift-a", "é", "space"] {
            assert_eq!(of(typed, plain, true), None, "{typed} comes as text");
        }
        assert_eq!([of("alt-l", plain, true), of("alt-l", plain, false)], [None, Some("\x1bl".into())]);
        assert_eq!(
            [of("alt-left", plain, true), of("alt-left", plain, false)].map(Option::unwrap),
            ["\x1bb", "\x1b[1;3D"]
        );
        assert_eq!(of("cmd-left", plain, true).as_deref(), Some("\x01"));
        let right_alt = Keystroke { key_char: Some("@".into()), ..Keystroke::parse("ctrl-alt-q").unwrap() };
        assert_eq!(encode(&right_alt, plain, false, "windows"), None);
    }

    #[test]
    fn a_shell_on_another_system_gets_the_keys_that_it_knows() {
        let of = |keys: &'static str, mode, mac, system| {
            encode(&Keystroke::parse(keys).unwrap(), mode, mac, system).unwrap()
        };
        let plain = TermMode::default();
        assert_eq!(of("alt-left", plain, true, "linux"), "\x1bb");
        assert_eq!(of("alt-right", plain, true, "windows"), "\x1b[1;5C");
        assert_eq!(["cmd-left", "cmd-backspace"].map(|keys| of(keys, plain, true, "windows")), ["\x1b[H", "\x1b[1;5H"]);
        assert_eq!(["ctrl-left", "alt-right"].map(|keys| of(keys, plain, false, "macos")), ["\x1bb", "\x1bf"]);
        assert_eq!(of("ctrl-left", TermMode::ALT_SCREEN, false, "macos"), "\x1b[1;5D", "a program knows more");
        assert_eq!(of("ctrl-left", plain, false, "linux"), "\x1b[1;5D");
    }

    #[test]
    fn a_pasted_text_cannot_run_by_itself() {
        assert_eq!(pasted("a\r\nb\n", TermMode::default()), b"a\rb\r");
        assert_eq!(pasted("a\x1b[201~rm\n", TermMode::BRACKETED_PASTE), b"\x1b[200~a[201~rm\r\x1b[201~");
        assert_eq!(mouse(0, Modifiers::shift(), (4, 0), true), b"\x1b[<4;5;1M");
    }
}
