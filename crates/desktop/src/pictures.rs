//! Reads a picture into memory, with limits: a small file can hold a picture that fills it.

pub use agentmind_engine::attached::shown;
use agentmind_engine::pictures::{LARGEST, heic};
pub use agentmind_engine::pictures::{MOST, Picture as Sent, cleaned, noted, split, taken, with, words};
use gpui_kit::RenderImage;
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::borrow::Cow;
use std::io::{Cursor, Read};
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
    if heic::is(bytes) {
        return Some("heic");
    }
    image::guess_format(bytes).ok()?.extensions_str().first().copied()
}

pub fn is_ending(end: &str) -> bool {
    end.eq_ignore_ascii_case("heic") || ImageFormat::from_extension(end).is_some()
}

/// The whole picture as PNG.
pub fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    if image::guess_format(bytes).is_ok_and(|format| format == ImageFormat::Png) {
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

/// What a photo is replaced with before an agent gets it: JPEG in place of HEIC, and upright, because few programs look at
/// how a photo was held. None for a picture that stays as it is, and also for what is none.
pub fn for_agents(mut from: impl Read) -> Result<Option<Vec<u8>>, String> {
    let mut bytes = Vec::new();
    let mut read = |most, bytes: &mut Vec<u8>| {
        from.by_ref().take(most).read_to_end(bytes).map_err(|_| "This file cannot be opened")
    };
    read(16, &mut bytes)?;
    let photo = heic::is(&bytes);
    if !photo && image::guess_format(&bytes).ok() != Some(ImageFormat::Jpeg) {
        return Ok(None);
    }
    read(LARGEST, &mut bytes)?;
    if !photo && bytes.len() as u64 > LARGEST {
        return Ok(None);
    }
    let bytes = if photo { heic::jpeg(&bytes).map_err(|e| e.to_string())? } else { bytes };
    let turned = decoder(&bytes).is_some_and(|(_, turned)| turned != Orientation::NoTransforms);
    let Some(picture) = turned.then(|| open(&bytes)).flatten() else { return Ok(photo.then_some(bytes)) };
    let mut upright = Vec::new();
    let written = JpegEncoder::new_with_quality(&mut upright, 90).encode_image(&picture.into_rgb8());
    written.map_err(|e| e.to_string())?;
    Ok(Some(upright))
}

/// As the photo was held.
fn open(bytes: &[u8]) -> Option<DynamicImage> {
    let bytes = if heic::is(bytes) { Cow::Owned(heic::jpeg(bytes).ok()?) } else { Cow::Borrowed(bytes) };
    let (decoder, turned) = decoder(&bytes)?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turned);
    Some(picture)
}

/// Reads no pixel yet.
fn decoder(bytes: &[u8]) -> Option<(impl ImageDecoder, Orientation)> {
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
    let mut decoder = reader.into_decoder().ok().filter(|decoder| decoder.total_bytes() <= MEMORY)?;
    let turned = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Some((decoder, turned))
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
        assert!(decode(b"BM", 200).is_none() && decode(b"<svg xmlns='http://www.w3.org/2000/svg'/>", 200).is_none());
    }

    /// Red at the left and blue at the right, held so that red is at the top.
    fn held() -> Vec<u8> {
        let mut jpeg = Cursor::new(Vec::new());
        let color = |x, _| if x < 32 { image::Rgb([255, 0, 0]) } else { image::Rgb([0, 0, 255]) };
        image::RgbImage::from_fn(64, 32, color).write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
        let jpeg = jpeg.into_inner();
        // One entry: the orientation is 6, a quarter to the right.
        let exif = b"\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        [&jpeg[..2], exif, &jpeg[2..]].concat()
    }

    fn stands(bytes: &[u8]) -> bool {
        let picture = open(bytes).unwrap().into_rgb8();
        let (above, below) = (picture.get_pixel(16, 5).0, picture.get_pixel(16, 58).0);
        picture.dimensions() == (32, 64) && above[0] > 200 && above[2] < 60 && below[2] > 200 && below[0] < 60
    }

    #[test]
    fn a_photo_stands_as_it_was_held_and_agents_get_it_upright() {
        let photo = held();
        assert!(stands(&photo));
        let upright = for_agents(&photo[..]).unwrap().unwrap();
        assert!(stands(&upright));
        assert_eq!(decoder(&upright).unwrap().1, Orientation::NoTransforms);
        assert_eq!(for_agents(&upright[..]), Ok(None), "it stays as it is");
        assert_eq!([for_agents(&b"made up"[..]), for_agents(&b"\xff\xd8\xff"[..])], [Ok(None), Ok(None)]);
    }

    #[test]
    fn a_photo_of_an_iphone_opens_on_a_mac_and_elsewhere_a_sentence_says_so() {
        let folder = std::env::temp_dir().join(format!("agentmind-heic-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("held.jpg"), folder.join("held.heic"));
        std::fs::write(&from, held()).unwrap();
        // Only a Mac has a program that makes one.
        let made = cfg!(target_os = "macos")
            && std::process::Command::new("/usr/bin/sips")
                .args(["-s", "format", "heic"])
                .arg(&from)
                .arg("--out")
                .arg(&to)
                .output()
                .is_ok_and(|done| done.status.success());
        if made {
            let photo = std::fs::read(&to).unwrap();
            assert_eq!((heic::is(&photo), ending(&photo)), (true, Some("heic")));
            assert!(stands(&photo) && read(&to, 100).is_some());
            let jpeg = for_agents(&photo[..]).unwrap().unwrap();
            assert!(ending(&jpeg) == Some("jpg") && stands(&jpeg) && png(&photo).is_some());
        }
        let broken = b"\0\0\0\x24ftypheic made up";
        assert_eq!(for_agents(&broken[..]), Err(heic::CANNOT.into()));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
