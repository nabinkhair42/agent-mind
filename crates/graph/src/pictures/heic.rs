//! Photos as an iPhone stores them. No agent takes HEIC, and only the system may read it for us: a decoder in here would need
//! licences for its patents. So a Mac makes a JPEG of one, with its own program.

use crate::error::Res;

/// Why one is not shown, as a sentence.
pub const CANNOT: &str =
    if cfg!(target_os = "macos") { "This photo cannot be read." } else { "HEIC photos open only on a Mac." };

/// By its first bytes.
pub fn is(bytes: &[u8]) -> bool {
    let kinds: [&[u8]; 8] = [b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1"];
    bytes.get(4..8) == Some(b"ftyp") && bytes.get(8..12).is_some_and(|kind| kinds.contains(&kind))
}

#[cfg(not(target_os = "macos"))]
pub fn jpeg(_: &[u8]) -> Res<Vec<u8>> {
    Err(CANNOT.into())
}

/// Takes part of a second, so never on the window's thread. How the photo was held stands in the JPEG, as in one of a camera.
#[cfg(target_os = "macos")]
pub fn jpeg(bytes: &[u8]) -> Res<Vec<u8>> {
    use super::{LARGEST, random};
    use std::os::unix::fs::DirBuilderExt as _;
    /// Every photo of a phone has fewer pixels. The program would unpack more than that into memory.
    const PIXELS: u64 = 60_000_000;
    /// The longest side of what comes out. Agents make a picture much smaller than that.
    const LONGEST: u64 = 4096;

    if bytes.len() as u64 > LARGEST {
        return Err("Pictures can have 20 MB at most".into());
    }
    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let folder = Folder(std::env::temp_dir().join(format!("agentmind-photo-{}", random())));
    std::fs::DirBuilder::new().mode(0o700).create(&folder.0)?;
    let (from, to) = (folder.0.join("photo.heic"), folder.0.join("photo.jpg"));
    std::fs::write(&from, bytes)?;
    let about = sips(&["-g", "pixelWidth", "-g", "pixelHeight"], &from, None)?;
    let side = |name: &str| {
        about.lines().find_map(|line| line.trim().strip_prefix(name)?.trim().parse::<u64>().ok()).ok_or(CANNOT)
    };
    let (width, height) = (side("pixelWidth:")?, side("pixelHeight:")?);
    if width.saturating_mul(height) > PIXELS {
        return Err("This photo is too large".into());
    }
    let longest = LONGEST.to_string();
    let mut how = vec!["-s", "format", "jpeg", "-s", "formatOptions", "90"];
    // It would also make a small one larger.
    if width.max(height) > LONGEST {
        how.extend(["-Z", &longest]);
    }
    sips(&how, &from, Some(&to))?;
    Ok(std::fs::read(to).map_err(|_| CANNOT)?)
}

/// The program for pictures that every Mac has. What it says goes to a file, so it never waits for a reader.
#[cfg(target_os = "macos")]
fn sips(how: &[&str], from: &std::path::Path, to: Option<&std::path::Path>) -> Res<String> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let says = from.with_extension("txt");
    let mut work = Command::new("/usr/bin/sips");
    work.args(how).arg(from);
    if let Some(to) = to {
        work.arg("--out").arg(to);
    }
    let mut work = work.stdin(Stdio::null()).stdout(std::fs::File::create(&says)?).stderr(Stdio::null()).spawn()?;
    let until = Instant::now() + Duration::from_secs(20);
    let done = loop {
        match work.try_wait()? {
            Some(done) => break done.success(),
            None if Instant::now() > until => {
                let _ = work.kill();
                let _ = work.wait();
                break false;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    if done { Ok(std::fs::read_to_string(says)?) } else { Err(CANNOT.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_is_known_by_its_first_bytes() {
        let begins = |kind: &str| is(&[b"\0\0\0\x24ftyp", kind.as_bytes(), b"\0\0\0\0"].concat());
        assert_eq!([begins("heic"), begins("mif1"), begins("avif"), begins("mp42")], [true, true, false, false]);
        assert!(!is(b"") && !is(b"\0\0\0\x24ftyp"));
    }

    #[test]
    fn what_is_no_photo_says_so() {
        let made_up = b"\0\0\0\x24ftypheic made up";
        assert_eq!(jpeg(made_up).unwrap_err().to_string(), CANNOT);
    }
}
