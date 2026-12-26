//! Reads a picture into memory, with limits: a small file can hold a picture that fills it.

pub use agentmind_engine::attached::shown;
pub use agentmind_engine::pictures::{MOST, Picture as Sent, cleaned, noted, split, taken, with, words};
use gpui_kit::RenderImage;
use image::{DynamicImage, Frame, ImageFormat, ImageReader, Limits};
use std::io::{Cursor, Read as _};
use std::path::Path;
use std::sync::Arc;

const FILE_BYTES: u64 = 20_000_000;
const MEMORY: u64 = 200_000_000;
const LONGEST: u32 = 12_000;

/// Not on the window's thread, like all of these.
pub fn read(path: &Path, longest: u32) -> Option<Arc<RenderImage>> {
    decode(&file(path)?, longest)
}

/// Like `decode`, but not larger than `most` in width and height.
fn within(bytes: &[u8], most: [u32; 2]) -> Option<Arc<RenderImage>> {
    let mut picture = open(bytes)?;
    if picture.width() > most[0] || picture.height() > most[1] {
        picture = picture.thumbnail(most[0], most[1]);
    }
    let mut pixels = picture.into_rgba8();
    // The window wants blue first.
    pixels.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

fn file(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= FILE_BYTES).then_some(bytes)
}

pub fn load(picture: &Sent, most: [u32; 2]) -> Option<Arc<RenderImage>> {
    match picture {
        Sent::Bytes(bytes) => within(bytes, most),
        Sent::File(path) => within(&file(path)?, most),
        Sent::Gone => None,
    }
}

/// As the agent or the person had it.
pub fn bytes(picture: Sent) -> Option<Vec<u8>> {
    match picture {
        Sent::Bytes(bytes) => Some(bytes),
        Sent::File(path) => file(&path),
        Sent::Gone => None,
    }
}

/// The end of a file name for what the bytes are.
pub fn ending(bytes: &[u8]) -> Option<&'static str> {
    image::guess_format(bytes).ok()?.extensions_str().first().copied()
}

pub fn is_ending(end: &str) -> bool {
    ImageFormat::from_extension(end).is_some()
}

/// The whole picture as PNG.
pub fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    if image::guess_format(bytes).ok()? == ImageFormat::Png {
        return Some(bytes.to_vec());
    }
    let mut png = Cursor::new(Vec::new());
    open(bytes)?.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Made smaller when it is longer than `longest`. Of one that moves, only the first picture.
pub fn decode(bytes: &[u8], longest: u32) -> Option<Arc<RenderImage>> {
    within(bytes, [longest; 2])
}

fn open(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    if !matches!(
        reader.format()?,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP | ImageFormat::Ico
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(LONGEST);
    limits.max_image_height = Some(LONGEST);
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    reader.decode().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn a_picture_is_read_smaller_and_a_huge_one_not_at_all() {
        let png = |width, height| {
            let mut bytes = Cursor::new(Vec::new());
            RgbaImage::from_pixel(width, height, Rgba([200, 100, 0, 255]))
                .write_to(&mut bytes, ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        let small = decode(&png(400, 100), 200).unwrap();
        assert_eq!((small.size(0).width.0, small.size(0).height.0), (200, 50));
        assert_eq!(small.as_bytes(0).unwrap()[..4], [0, 100, 200, 255]);
        let low = load(&Sent::Bytes(png(400, 100)), [400, 50]).unwrap();
        assert_eq!((low.size(0).width.0, low.size(0).height.0), (200, 50));
        assert!(decode(&png(LONGEST + 1, 1), 200).is_none());
        // Its first part says that it is 11,000 by 11,000, which would be 480 MB.
        let mut bomb = png(1, 1);
        bomb[16..24].copy_from_slice(&[0, 0, 0x2a, 0xf8, 0, 0, 0x2a, 0xf8]);
        assert!(decode(&bomb, 200).is_none());
        assert!(decode(b"<svg xmlns='http://www.w3.org/2000/svg'/>", 200).is_none());
    }
}
