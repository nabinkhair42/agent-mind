//! The number on the app icon, in the Dock and on the taskbar (issue 141): sessions that need the person and finished
//! ones that they have not looked at yet.

use crate::board::Column;
use crate::graph::Session;
use std::collections::BTreeSet;
use std::sync::Arc;

/// `listed` as the sidebar has them, without the archive and the sessions of a device that is away.
pub fn count(listed: &[Arc<Session>], unread: &BTreeSet<String>, on: bool) -> usize {
    if !on {
        return 0;
    }
    listed.iter().filter(|s| Column::of(s) == Column::NeedsYou || unread.contains(&s.id)).count()
}

/// What the Dock and a Linux dock show. None takes the number away.
pub fn label(count: usize) -> Option<String> {
    match count {
        0 => None,
        1..=99 => Some(count.to_string()),
        _ => Some("99+".into()),
    }
}

/// For a screen reader, where the taskbar has only a picture.
pub fn words(count: usize) -> String {
    match count {
        1 => "1 session needs you".into(),
        _ => format!("{count} sessions need you"),
    }
}

const RED: [u8; 3] = [0xe5, 0x48, 0x4d];

/// Three by five pixels, the upper bit on the left, for 0 to 9 and then +.
const GLYPHS: [[u8; 5]; 11] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
    [0, 2, 7, 2, 0],
];

/// The picture over the taskbar button of Windows: a red circle, `size` pixels wide and high, with the number in white,
/// as RGBA by rows. Over 9 it is "9+", because more cannot be read at 16 pixels.
pub fn dot(count: usize, size: usize) -> Vec<u8> {
    let mut pixels = vec![0; size * size * 4];
    let radius = size as f32 / 2.;
    for y in 0..size {
        for x in 0..size {
            let far = ((x as f32 + 0.5 - radius).powi(2) + (y as f32 + 0.5 - radius).powi(2)).sqrt();
            // A soft edge of one pixel.
            let alpha = (radius - far + 0.5).clamp(0., 1.);
            let at = (y * size + x) * 4;
            pixels[at..at + 3].copy_from_slice(&RED);
            pixels[at + 3] = (alpha * 255.).round() as u8;
        }
    }
    let glyphs: Vec<usize> = match count {
        0..=9 => vec![count],
        _ => vec![9, 10],
    };
    let scale = (size / 12).max(1);
    let wide = (glyphs.len() * 4 - 1) * scale;
    let (left, top) = (size.saturating_sub(wide) / 2, size.saturating_sub(5 * scale) / 2);
    for (ix, glyph) in glyphs.iter().enumerate() {
        for (row, bits) in GLYPHS[*glyph].iter().enumerate() {
            for column in (0..3).filter(|column| bits & (4 >> column) != 0) {
                for (dy, dx) in (0..scale).flat_map(|dy| (0..scale).map(move |dx| (dy, dx))) {
                    let (x, y) = (left + (ix * 4 + column) * scale + dx, top + row * scale + dy);
                    if x < size && y < size {
                        let at = (y * size + x) * 4;
                        pixels[at..at + 4].copy_from_slice(&[255; 4]);
                    }
                }
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::State;

    fn session(id: &str, state: State) -> Arc<Session> {
        Arc::new(Session { id: id.into(), title: id.into(), project: "shop".into(), state, ..Default::default() })
    }

    #[test]
    fn counts_each_session_that_needs_the_person_or_is_unread_once() {
        let mut failed = Session::clone(&session("failed", State::Closed));
        failed.failed = Some("made up".into());
        let listed = [
            session("asks", State::NeedsYou),
            session("asks and unread", State::NeedsYou),
            Arc::new(failed),
            session("unread", State::Ready),
            session("read", State::Ready),
            session("works", State::Working),
        ];
        // The archive and a device that is away are not in the list, and their marks count for nothing.
        let unread = ["asks and unread", "unread", "archived", "away"].map(String::from).into();
        assert_eq!(count(&listed, &unread, true), 4);
        assert_eq!(count(&listed, &unread, false), 0, "switched off");
        assert_eq!(count(&[], &unread, true), 0);
    }

    #[test]
    fn the_label_goes_at_0_and_stops_at_99() {
        assert_eq!(
            [0, 1, 99, 100, 1000].map(label),
            [None, Some("1".into()), Some("99".into()), Some("99+".into()), Some("99+".into())]
        );
        assert_eq!([1, 3].map(words), ["1 session needs you", "3 sessions need you"]);
    }

    #[test]
    fn the_dot_is_a_red_circle_with_the_number_in_white() {
        let pixel = |pixels: &[u8], size: usize, x: usize, y: usize| {
            let at = (y * size + x) * 4;
            <[u8; 4]>::try_from(&pixels[at..at + 4]).unwrap()
        };
        let three = dot(3, 16);
        assert_eq!(three.len(), 16 * 16 * 4);
        assert_eq!(pixel(&three, 16, 0, 0)[3], 0, "a corner is outside the circle");
        assert_eq!(pixel(&three, 16, 2, 8), [0xe5, 0x48, 0x4d, 255], "red inside, beside the number");
        // The 3 stands at 6 to 8 across and 5 to 9 down, and its middle row is full.
        assert_eq!(pixel(&three, 16, 7, 7), [255; 4]);
        assert_eq!(pixel(&three, 16, 6, 6)[..3], RED, "a 3 is open on the left");

        // "9+" at 16 pixels: the middle of the plus is white, and 12 looks like 100.
        let many = dot(12, 16);
        assert_eq!(many, dot(100, 16));
        assert_eq!(pixel(&many, 16, 9, 7), [255; 4]);
        assert_ne!(many, dot(9, 16));

        // At 200 % everything is twice as large.
        let large = dot(3, 32);
        assert_eq!(pixel(&large, 32, 15, 15), [255; 4]);
        assert_eq!(pixel(&large, 32, 0, 0)[3], 0);
    }
}
