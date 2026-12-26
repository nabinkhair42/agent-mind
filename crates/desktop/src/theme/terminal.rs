//! The colors that programs in the terminal ask for by number. Those with a name are made for each look, so that they can be
//! read on the page; the others are the same everywhere.

use alacritty_terminal::vte::ansi::{NamedColor, Rgb};

/// Black, red, green, yellow, blue, magenta, cyan and white, and then the bright ones. In the light and the dark look.
const NAMED: [[u32; 16]; 2] = [
    [
        0x24292f, 0xcf222e, 0x116329, 0x7a4d00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781, 0x57606a, 0xa40e26, 0x1a7f37,
        0x633c01, 0x1f6feb, 0x8a4bd8, 0x207c86, 0x424a53,
    ],
    [
        0x5b636e, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4, 0x7d8590, 0xffa198, 0x56d364,
        0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xffffff,
    ],
];
/// Text and page, as in `colors.rs`: a program asks for them to choose its own colors.
const PAGE: [[u32; 2]; 2] = [[0x1c1c1c, 0xffffff], [0xededed, 0x181818]];
/// The steps of the cube of 216 colors.
const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn rgb(color: u32) -> Rgb {
    let [_, r, g, b] = color.to_be_bytes();
    Rgb { r, g, b }
}

/// None for a number that has no color.
pub fn terminal(index: usize, dark: bool) -> Option<Rgb> {
    let [text, page] = PAGE[dark as usize];
    Some(match index {
        0..16 => rgb(NAMED[dark as usize][index]),
        16..232 => {
            let at = index - 16;
            Rgb { r: STEPS[at / 36], g: STEPS[at / 6 % 6], b: STEPS[at % 6] }
        }
        232..256 => {
            let grey = 8 + 10 * (index - 232) as u8;
            Rgb { r: grey, g: grey, b: grey }
        }
        _ if index == NamedColor::Background as usize => rgb(page),
        // The faint ones are made from the others where they are drawn.
        _ if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&index) => {
            rgb(NAMED[dark as usize][index - NamedColor::DimBlack as usize])
        }
        _ if index < alacritty_terminal::term::color::COUNT => rgb(text),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_has_its_color() {
        let hex = |index, dark| terminal(index, dark).map(|c| u32::from_be_bytes([0, c.r, c.g, c.b]));
        assert_eq!([hex(1, false), hex(1, true)], [Some(0xcf222e), Some(0xff7b72)]);
        assert_eq!([hex(16, true), hex(231, true), hex(208, true)], [Some(0), Some(0xffffff), Some(0xff8700)]);
        assert_eq!([hex(232, true), hex(255, true)], [Some(0x080808), Some(0xeeeeee)]);
        assert_eq!([hex(256, true), hex(257, true), hex(260, true)], [Some(0xededed), Some(0x181818), Some(0xff7b72)]);
        assert_eq!(hex(269, true), None);
    }
}
