//! What a terminal shows, as rows of text and color, and how they are drawn.

use super::shell::Size;
use crate::theme;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Boundary, Column, Direction, Line, Point as Place};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Term, point_to_viewport};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

/// How strong the faint text of a program is.
const FAINT: f32 = 0.66;
/// The space around the text.
pub const AROUND: Pixels = px(10.);

/// Letters of one kind beside each other, from this column on.
#[derive(Clone, PartialEq, Debug)]
pub struct Piece {
    column: usize,
    text: String,
    look: Look,
    /// Wide letters and those with marks above them stand alone, so that nothing after them moves.
    alone: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Look {
    color: Hsla,
    underline: Option<UnderlineStyle>,
    struck: bool,
}

/// A background from one column to another.
#[derive(Clone, PartialEq, Debug)]
pub struct Fill {
    from: usize,
    to: usize,
    color: Hsla,
}

#[derive(Default)]
pub struct Row {
    pub pieces: Vec<Piece>,
    pub fills: Vec<Fill>,
}

pub struct Cursor {
    pub shape: CursorShape,
    pub line: usize,
    pub column: usize,
    /// It stands on a letter of two columns.
    pub wide: bool,
    /// The letter below a block is drawn again on it.
    pub letter: String,
}

pub struct Screen {
    pub rows: Vec<Row>,
    pub cursor: Option<Cursor>,
}

/// The colors of the page that a screen needs.
#[derive(Clone, Copy)]
pub struct Paint {
    pub dark: bool,
    pub selected: Hsla,
}

fn of(Rgb { r, g, b }: Rgb) -> Hsla {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: 1. }.into()
}

/// A program can give a number another color.
fn color(color: Color, own: &Colors, bold: bool, dark: bool) -> Hsla {
    let index = match color {
        Color::Spec(color) => return of(color),
        // There is no bold letter in the font, so bold text of the first eight colors is bright, as terminals always did it.
        Color::Named(named) if bold && (named as usize) < 8 => named.to_bright() as usize,
        Color::Named(named) => named as usize,
        Color::Indexed(index) => index.into(),
    };
    own[index].or_else(|| theme::terminal(index, dark)).map(of).unwrap_or_default()
}

pub fn read<T: EventListener>(term: &Term<T>, paint: Paint) -> Screen {
    let content = term.renderable_content();
    let mut rows: Vec<Row> = Vec::new();
    rows.resize_with(term.screen_lines(), Row::default);
    let mut cursor = None;
    for cell in content.display_iter {
        let Some(place) = point_to_viewport(content.display_offset, cell.point) else { continue };
        let Some(row) = rows.get_mut(place.line) else { continue };
        let (column, flags) = (place.column.0, cell.flags);
        let wide = flags.contains(Flags::WIDE_CHAR);
        let own = |c, bold| color(c, content.colors, bold, paint.dark);
        let (mut ink, mut page) = (own(cell.fg, flags.contains(Flags::BOLD)), own(cell.bg, false));
        let mut filled = cell.bg != Color::Named(NamedColor::Background);
        if flags.contains(Flags::DIM) {
            ink = ink.opacity(FAINT);
        }
        if flags.contains(Flags::INVERSE) {
            (ink, page, filled) = (page, ink, true);
        }
        let selected = content
            .selection
            .is_some_and(|range| range.contains_cell(&cell, content.cursor.point, content.cursor.shape));
        if filled {
            row.fill(column, page);
        }
        if selected {
            row.fill(column, if filled { page.blend(paint.selected) } else { paint.selected });
        }
        let letter = if flags.contains(Flags::HIDDEN) { ' ' } else { cell.c };
        let marks = cell.zerowidth().unwrap_or_default();
        if cell.point == content.cursor.point && content.cursor.shape != CursorShape::Hidden {
            let letter = [letter].iter().chain(marks).collect();
            cursor = Some(Cursor { shape: content.cursor.shape, line: place.line, column, wide, letter });
        }
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let line = flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(cell.underline_color().map_or(ink, |c| own(c, false))),
            wavy: flags.contains(Flags::UNDERCURL),
        });
        let look = Look { color: ink, underline: line, struck: flags.contains(Flags::STRIKEOUT) };
        row.write(column, letter, marks, wide, look);
    }
    for row in &mut rows {
        row.end();
    }
    Screen { rows, cursor }
}

impl Row {
    /// The last one counts, so a selection lies over what was there.
    fn fill(&mut self, column: usize, color: Hsla) {
        match self.fills.last_mut() {
            Some(last) if last.color == color && last.to >= column => last.to = column + 1,
            _ => self.fills.push(Fill { from: column, to: column + 1, color }),
        }
    }

    fn write(&mut self, column: usize, letter: char, marks: &[char], wide: bool, look: Look) {
        // A tab is one cell with the sign itself and then empty ones.
        let letter = if letter.is_control() { ' ' } else { letter };
        let alone = wide || !marks.is_empty();
        if let Some(last) = self.pieces.last_mut()
            && !alone
            && !last.alone
            && last.column + last.text.chars().count() == column
            && (last.look == look || letter == ' ' && look.underline.is_none() && !look.struck && last.look.plain())
        {
            return last.text.push(letter);
        }
        if letter == ' ' && !alone && look.plain() {
            return;
        }
        let text = [letter].iter().chain(marks).collect();
        self.pieces.push(Piece { column, text, look, alone });
    }

    /// Empty cells at the end of a piece show nothing.
    fn end(&mut self) {
        for piece in self.pieces.iter_mut().filter(|piece| piece.look.plain()) {
            piece.text.truncate(piece.text.trim_end_matches(' ').len());
        }
    }
}

impl Look {
    fn plain(&self) -> bool {
        self.underline.is_none() && !self.struck
    }
}

/// The cell under the pointer.
pub struct Under {
    pub line: usize,
    pub column: usize,
    /// Which half of it.
    pub side: Direction,
}

/// The letters of a terminal: all as wide as the widest one of the font, and lines without a gap, so that frames are whole.
#[derive(Clone)]
pub struct Letters {
    font: Font,
    size: Pixels,
    pub cell: gpui_kit::Size<Pixels>,
}

impl Letters {
    pub fn new(window: &Window, cx: &App) -> Self {
        let (text, font) = (window.text_system(), font(cx.theme().mono_font_family.clone()));
        let (id, size) = (text.resolve_font(&font), cx.theme().mono_font_size);
        let width = text.ch_advance(id, size).unwrap_or(size * 0.6);
        // Backgrounds of whole points have no seam between two lines.
        let height = (text.ascent(id, size) + text.descent(id, size).abs()).ceil().max((size * 1.3).round());
        Self { font, size, cell: gpui_kit::size(width, height) }
    }

    /// How much of it fits. At least so much that the library does not fail.
    pub fn fit(&self, room: gpui_kit::Size<Pixels>) -> Size {
        let count =
            |room: Pixels, one: Pixels, least: f32| ((room - AROUND * 2.) / one).floor().clamp(least, 1000.) as u16;
        Size {
            columns: count(room.width, self.cell.width, 2.),
            lines: count(room.height, self.cell.height, 1.),
            cell: (self.cell.width.as_f32().round() as u16, self.cell.height.as_f32() as u16),
        }
    }

    /// The cell at a place in the window.
    pub fn at(&self, corner: Point<Pixels>, at: Point<Pixels>, size: Size) -> Under {
        let (x, y) = ((at.x - corner.x) / self.cell.width, (at.y - corner.y) / self.cell.height);
        let column = (x.max(0.) as usize).min(usize::from(size.columns) - 1);
        let side = if x - column as f32 >= 0.5 { Direction::Right } else { Direction::Left };
        Under { line: (y.max(0.) as usize).min(usize::from(size.lines) - 1), column, side }
    }

    pub fn place(&self, corner: Point<Pixels>, line: usize, column: usize, columns: usize) -> Bounds<Pixels> {
        let at = corner + point(self.cell.width * column as f32, self.cell.height * line as f32);
        Bounds::new(at, gpui_kit::size(self.cell.width * columns as f32, self.cell.height))
    }

    fn draw(&self, piece: &Piece, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let struck = piece.look.struck.then(|| StrikethroughStyle { thickness: px(1.), color: None });
        let run = TextRun {
            len: piece.text.len(),
            font: self.font.clone(),
            color: piece.look.color,
            background_color: None,
            underline: piece.look.underline,
            strikethrough: struck,
        };
        let width = (!piece.alone).then_some(self.cell.width);
        let line = window.text_system().shape_line(piece.text.clone().into(), self.size, &[run], width);
        if let Err(e) = line.paint(at, self.cell.height, TextAlign::Left, None, window, cx) {
            eprintln!("agentmind: a line of the terminal was not drawn: {e}");
        }
    }

    /// `composing` is what an input method has not finished yet.
    pub fn draw_screen(
        &self,
        screen: &Screen,
        composing: &str,
        focused: bool,
        corner: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (line, row) in screen.rows.iter().enumerate() {
            for part in &row.fills {
                window.paint_quad(fill(self.place(corner, line, part.from, part.to - part.from), part.color));
            }
        }
        let (ink, page) = (cx.theme().foreground, cx.theme().title_bar);
        let block = screen
            .cursor
            .as_ref()
            .map(|cursor| (cursor, self.place(corner, cursor.line, cursor.column, 1 + cursor.wide as usize)));
        if let Some((cursor, place)) = &block
            && composing.is_empty()
        {
            let quad = match cursor.shape {
                _ if !focused => outline(*place, ink.opacity(FAINT), BorderStyle::Solid),
                CursorShape::Beam => fill(Bounds::new(place.origin, gpui_kit::size(px(1.5), place.size.height)), ink),
                CursorShape::Underline => {
                    let at = place.bottom_left() - point(px(0.), px(2.));
                    fill(Bounds::new(at, gpui_kit::size(place.size.width, px(2.))), ink)
                }
                _ => fill(*place, ink),
            };
            window.paint_quad(quad);
        }
        for (line, row) in screen.rows.iter().enumerate() {
            for piece in &row.pieces {
                self.draw(piece, self.place(corner, line, piece.column, 1).origin, window, cx);
                for (column, letter) in piece.text.chars().enumerate() {
                    let bounds = self.place(corner, line, piece.column + column, 1);
                    for (stroke, down) in arms(letter) {
                        let look = Look { color: piece.look.color, underline: None, struck: false };
                        let stroke = Piece { column: 0, text: stroke.into(), look, alone: true };
                        let at = bounds.origin + point(px(0.), self.cell.height * down);
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            self.draw(&stroke, at, window, cx)
                        });
                    }
                }
            }
        }
        let Some((cursor, place)) = block else { return };
        let look = Look { color: page, underline: None, struck: false };
        if !composing.is_empty() {
            let line = UnderlineStyle { thickness: px(1.), color: Some(ink), wavy: false };
            let look = Look { color: ink, underline: Some(line), struck: false };
            let piece = Piece { column: 0, text: composing.into(), look, alone: true };
            self.draw(&piece, place.origin, window, cx);
        } else if focused && !matches!(cursor.shape, CursorShape::Beam | CursorShape::Underline) && cursor.letter != " "
        {
            let piece = Piece { column: 0, text: cursor.letter.clone(), look, alone: true };
            self.draw(&piece, place.origin, window, cx);
        }
    }
}

/// A line is a little higher than the letters, so the upright strokes of a frame are drawn once more over the gap,
/// a quarter of a line further out, where a round corner is straight again.
fn arms(letter: char) -> impl Iterator<Item = (&'static str, f32)> {
    let up = "│├┤┴┼└┘╰╯".contains(letter).then_some(("╵", -0.25));
    let down = "│├┤┬┼┌┐╭╮".contains(letter).then_some(("╷", 0.25));
    up.into_iter().chain(down)
}

/// The address of a page at a place, also one that goes on in the next line. Only the web: a program chooses what it prints.
pub fn link<T>(term: &Term<T>, at: Place) -> Option<String> {
    let web = |text: &str| ["https://", "http://"].into_iter().filter_map(|start| text.find(start)).min();
    if let Some(named) = term.grid()[at].hyperlink() {
        return (web(named.uri()) == Some(0)).then(|| named.uri().into());
    }
    let ends = |cell: &Cell| cell.c.is_whitespace() || cell.c.is_control() || "\"'`<>│|".contains(cell.c);
    let goes_on = |line: Place| term.grid()[line.line][term.last_column()].flags.contains(Flags::WRAPLINE);
    if ends(&term.grid()[at]) {
        return None;
    }
    // To where the word begins and ends, and at most this far.
    let walk = |step: fn(Place, &Term<T>) -> Place, crosses: fn(Place, Place) -> Place| {
        let mut here = at;
        for _ in 0..4096 {
            let next = step(here, term);
            if next == here || next.line != here.line && !goes_on(crosses(here, next)) || ends(&term.grid()[next]) {
                break;
            }
            here = next;
        }
        here
    };
    let first = walk(|at, term| at.sub(term, Boundary::Grid, 1), |_, next| next);
    let last = walk(|at, term| at.add(term, Boundary::Grid, 1), |here, _| here);
    let (word, before) = (term.bounds_to_string(first, last), term.bounds_to_string(first, at).len());
    let from = word
        .match_indices("http")
        .map(|(at, _)| at)
        .filter(|from| web(&word[*from..]) == Some(0))
        .take_while(|from| *from < before)
        .last()?;
    let url = word[from..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '*']);
    (from + url.len() >= before).then(|| url.into())
}

/// Takes away what stands above the line of the cursor, and what went out of view. A long command keeps all of its lines.
pub fn clear<T>(term: &mut Term<T>) {
    let mut first = term.grid().cursor.point.line;
    while first > 0 && term.grid()[Line(first.0 - 1)][term.last_column()].flags.contains(Flags::WRAPLINE) {
        first -= 1;
    }
    term.selection = None;
    let grid = term.grid_mut();
    // Windows keeps a page of its own behind this one and counts its lines from the top, so there the line stays where it is.
    if cfg!(windows) {
        grid.reset_region(..first);
    } else {
        grid.scroll_up(&(Line(0)..Line(grid.screen_lines() as i32)), first.0 as usize);
        grid.cursor.point.line -= first.0;
    }
    grid.clear_history();
}

/// The first and the last cell of what is seen.
pub fn seen<T>(term: &Term<T>, line: usize, column: usize) -> Place {
    alacritty_terminal::term::viewport_to_point(term.grid().display_offset(), Place::new(line, Column(column)))
}

#[cfg(test)]
#[path = "screen_tests.rs"]
pub mod tests;
