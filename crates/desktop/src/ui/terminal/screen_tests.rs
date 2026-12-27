use super::*;
// The kit has a `test` of its own.
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::Config;
use alacritty_terminal::vte::ansi::Processor;
use core::prelude::v1::test;

const PAINT: Paint = Paint { dark: true, selected: Hsla { h: 0.6, s: 1., l: 0.5, a: 0.3 } };

pub fn term(columns: u16, printed: &str) -> Term<VoidListener> {
    let mut term = Term::new(Config::default(), &Size { columns, lines: 4, cell: (8, 16) }, VoidListener);
    Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, printed.as_bytes());
    term
}

fn texts(row: &Row) -> Vec<(usize, &str)> {
    row.pieces.iter().map(|piece| (piece.column, piece.text.as_str())).collect()
}

fn hex(color: u32) -> Hsla {
    of(theme::terminal(color as usize, true).unwrap())
}

#[test]
fn letters_of_one_look_are_drawn_together() {
    let shown = read(&term(30, "ab \x1b[31mred \x1b[1mbold\x1b[0m  end\r\n\x1b[7m x \x1b[0m"), PAINT);
    assert_eq!(texts(&shown.rows[0]), [(0, "ab"), (3, "red"), (7, "bold"), (13, "end")]);
    let colors: Vec<_> = shown.rows[0].pieces.iter().map(|piece| piece.look.color).collect();
    assert_eq!(colors[1..3], [hex(1), hex(9)], "bold text is bright");
    // Turned round: the letters have the color of the page, and the space behind them that of the text.
    assert_eq!(shown.rows[1].fills, [Fill { from: 0, to: 3, color: hex(256) }]);
    assert_eq!(shown.rows[1].pieces[0].look.color, hex(257));
    let cursor = shown.cursor.unwrap();
    assert_eq!((cursor.line, cursor.column, cursor.wide), (1, 3, false));
}

#[test]
fn wide_letters_and_marks_move_nothing() {
    let shown = read(&term(30, "a漢b e\u{301}f"), PAINT);
    assert_eq!(texts(&shown.rows[0]), [(0, "a"), (1, "漢"), (3, "b"), (5, "e\u{301}"), (6, "f")]);
}

#[test]
fn a_selection_lies_over_the_colors() {
    let mut term = term(30, "ab\x1b[41mcd\x1b[0m");
    let mut selection = Selection::new(SelectionType::Simple, seen(&term, 0, 1), Direction::Left);
    selection.update(seen(&term, 0, 2), Direction::Right);
    term.selection = Some(selection);
    let fills = &read(&term, PAINT).rows[0].fills;
    assert_eq!(fills.iter().map(|fill| (fill.from, fill.to)).collect::<Vec<_>>(), [(1, 2), (2, 3), (2, 3), (3, 4)]);
    assert_eq!(term.selection_to_string().as_deref(), Some("bc"));
}

#[test]
fn only_addresses_of_the_web_open() {
    let of = |printed: &str, line, column| {
        let term = term(20, printed);
        link(&term, seen(&term, line, column))
    };
    let url = Some("https://a.example/b".to_string());
    assert_eq!(of("(https://a.example/b).", 0, 5), url);
    assert_eq!(of("see https://a.example/b now", 1, 1), url, "it goes on in the next line");
    assert_eq!(of("see https://a.example/b now", 0, 6), url);
    assert_eq!(of("see https://a.example/b now", 0, 1), None);
    assert_eq!(of("file:///etc/passwd", 0, 4), None);
    assert_eq!(of("\x1b]8;;file:///etc/x\x1b\\here\x1b]8;;\x1b\\", 0, 1), None);
    assert_eq!(of("\x1b]8;;https://a.example/b\x1b\\here\x1b]8;;\x1b\\", 0, 1), url);
}

#[test]
fn a_frame_goes_on_into_the_next_line() {
    let of = |letter| arms(letter).map(|(stroke, _)| stroke).collect::<String>();
    assert_eq!(['│', '╭', '╯', '─', 'a'].map(of), ["╵╷", "╷", "╵", "", ""]);
}

#[test]
fn clearing_keeps_only_the_command() {
    let mut term = term(10, "1\r\n2\r\n3\r\n4\r\n$ a long command");
    clear(&mut term);
    let shown = read(&term, PAINT);
    let rows: Vec<_> = shown.rows.iter().filter(|row| !row.pieces.is_empty()).map(|row| texts(row)[0].1).collect();
    assert_eq!((rows, term.history_size()), (vec!["$ a long c", "ommand"], 0));
    let cursor = shown.cursor.unwrap();
    // On Windows the line stays where it is.
    assert_eq!((cursor.line, cursor.column), (if cfg!(windows) { 3 } else { 1 }, 6));
}
