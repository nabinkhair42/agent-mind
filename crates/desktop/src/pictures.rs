//! Reads a picture into memory, with limits: a small file can hold a picture that fills it.

pub use agentmind_engine::attached::shown;
pub use agentmind_engine::pictures::{MOST, Picture as Sent, cleaned, noted, split, taken, with, words};
use gpui_kit::RenderImage;
use image::{Frame, ImageFormat, ImageReader, Limits};
use std::io::{Cursor, Read as _};
use std::path::Path;
use std::sync::Arc;

const FILE_BYTES: u64 = 20_000_000;
const MEMORY: u64 = 200_000_000;
const LONGEST: u32 = 12_000;

/// Not on the window's thread.
pub fn read(path: &Path, longest: u32) -> Option<Arc<RenderImage>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > FILE_BYTES { None } else { decode(&bytes, longest) }
}

/// Made smaller when it is longer than `longest`. Of one that moves, only the first picture.
pub fn decode(bytes: &[u8], longest: u32) -> Option<Arc<RenderImage>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    if !matches!(reader.format()?, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP | ImageFormat::Ico) {
        return None;
    }
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(LONGEST), Some(LONGEST), Some(MEMORY));
    reader.limits(limits);
    let mut picture = reader.decode().ok()?;
    if picture.width().max(picture.height()) > longest {
        picture = picture.thumbnail(longest, longest);
    }
    let mut pixels = picture.into_rgba8();
    // The window wants blue first.
    pixels.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn a_picture_is_read_smaller_and_a_huge_one_not_at_all() {
        let png = |width, height| {
            let mut bytes = Cursor::new(Vec::new());
            RgbaImage::from_pixel(width, height, Rgba([200, 100, 0, 255])).write_to(&mut bytes, ImageFormat::Png).unwrap();
            bytes.into_inner()
        };
        let small = decode(&png(400, 100), 200).unwrap();
        assert_eq!((small.size(0).width.0, small.size(0).height.0), (200, 50));
        assert_eq!(small.as_bytes(0).unwrap()[..4], [0, 100, 200, 255]);
        assert!(decode(&png(LONGEST + 1, 1), 200).is_none());
        // Its first part says that it is 11,000 by 11,000, which would be 480 MB.
        let mut bomb = png(1, 1);
        bomb[16..24].copy_from_slice(&[0, 0, 0x2a, 0xf8, 0, 0, 0x2a, 0xf8]);
        assert!(decode(&bomb, 200).is_none());
        assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg'/>", 200).is_none());
    }
}
