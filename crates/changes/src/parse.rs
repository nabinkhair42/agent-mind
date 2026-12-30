use super::run::Out;
use super::{Diff, FileChange, Hunk, Kind, Line, LineKind};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub(super) const DIFF_LINES: usize = 20_000;

pub(super) const LINE_CHARS: usize = 4_000;

const BIG_FILE: u64 = 64 << 20;

/// Control characters become their Unicode pictures (␀ ␛ ␡), hidden or direction-changing ones their code, <U+202E>.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => out.push(c),
            '\0'..='\x1f' => out.extend(char::from_u32(0x2400 + c as u32)),
            '\x7f' => out.push('␡'),
            '\u{80}'..='\u{9f}'
            | '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}' => {
                let _ = write!(out, "<U+{:04X}>", c as u32);
            }
            _ => out.push(c),
        }
    }
    out
}

/// Git reads much more than ids, such as searches through every commit message.
pub fn is_id(name: &str) -> bool {
    (4..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The full name of one, and nothing that git reads as a search or as a commit beside it.
pub fn is_branch(name: &str) -> bool {
    let signs = |c: char| c.is_control() || " ~^:?*[\\".contains(c);
    (name.starts_with("refs/heads/") || name.starts_with("refs/remotes/"))
        && name.len() <= 1024
        && !name.contains(signs)
        && !["..", "@{"].iter().any(|part| name.contains(part))
}

#[cfg(unix)]
pub(super) fn os_path(name: &[u8]) -> PathBuf {
    <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(name).into()
}

#[cfg(not(unix))]
pub(super) fn os_path(name: &[u8]) -> PathBuf {
    String::from_utf8_lossy(name).into_owned().into()
}

/// The names in a list with `-z`, without those that are no text.
pub(super) fn split(out: &[u8]) -> Vec<String> {
    out.split(|b| *b == 0)
        .filter_map(|name| String::from_utf8(name.to_vec()).ok())
        .filter(|name| !name.is_empty())
        .collect()
}

/// Forward slashes, with no empty, "." or ".." parts. None when it climbs out of the top.
pub(super) fn tidy(path: &str) -> Option<String> {
    let mut path = path.to_string();
    if cfg!(windows) {
        path = path.replace('\\', "/");
        if path.as_bytes().get(1) == Some(&b':') {
            path[..1].make_ascii_lowercase(); // The same drive can be written C: or c:.
        }
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Lines in a new file, and whether it is binary, judged the way git does.
pub(super) fn measure(path: &Path) -> io::Result<(u32, bool)> {
    let meta = path.symlink_metadata()?;
    if meta.is_symlink() {
        return Ok((1, false)); // Its content is the path it points to.
    }
    if !meta.is_file() || meta.len() > BIG_FILE {
        return Ok((0, meta.is_file()));
    }
    let mut file = std::fs::File::open(path)?.take(BIG_FILE);
    let (mut buf, mut lines, mut last, mut seen) = (vec![0; 64 << 10], 0, b'\n', 0);
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok((lines + u32::from(last != b'\n'), false));
        }
        if seen < 8000 && buf[..n.min(8000 - seen)].contains(&0) {
            return Ok((0, true));
        }
        seen += n;
        lines += buf[..n].iter().filter(|b| **b == b'\n').count() as u32;
        last = buf[n - 1];
    }
}

/// With every line as one that stayed the same, so that it is cut and made visible like a diff. None when it is binary.
pub fn whole(file: &[u8]) -> Option<Diff> {
    if file[..file.len().min(8000)].contains(&0) {
        return None;
    }
    let lines = || file.split_inclusive(|b| *b == b'\n');
    let count = lines().count();
    let mut out = format!("@@ -1,{count} +1,{count} @@\n").into_bytes();
    lines().for_each(|line| out.extend([b" ", line].concat()));
    if !file.ends_with(b"\n") {
        // The last line ends like the one before it, or a file from Windows would seem to mix its line endings.
        let windows = lines().rev().nth(1).is_some_and(|line| line.ends_with(b"\r\n"));
        out.extend(if windows { &b"\r\n"[..] } else { b"\n" });
    }
    Some(parse_diff(&Out { out, ..Out::default() }, false))
}

/// Reads `git diff --raw --numstat -z`: first a kind for every file, then its line counts.
pub(super) fn parse_list(out: &[u8]) -> Vec<FileChange> {
    let mut parts = out.split(|b| *b == 0).map(String::from_utf8_lossy);
    let (mut files, mut index) = (Vec::<FileChange>::new(), HashMap::<String, usize>::new());
    while let Some(part) = parts.next() {
        if part.starts_with(':') {
            let status = part.rsplit(' ').next().unwrap_or_default();
            let kind = match status.as_bytes().first() {
                Some(b'A') => Kind::Added,
                Some(b'D') => Kind::Deleted,
                Some(b'R') => Kind::Renamed,
                _ => Kind::Modified,
            };
            let old_path = if kind == Kind::Renamed { parts.next().map(|p| p.into_owned()) } else { None };
            let Some(path) = parts.next().map(|p| p.into_owned()) else { break };
            // A merge conflict can list its file twice: once as unmerged, once with the real change.
            let at = *index.entry(path.clone()).or_insert(files.len());
            let file = FileChange { path, old_path, kind, added: 0, removed: 0, binary: false };
            if at == files.len() {
                files.push(file);
            } else if status != "U" {
                files[at] = file;
            }
        } else if let [added, removed, path] = part.splitn(3, '\t').collect::<Vec<_>>()[..] {
            let path = if path.is_empty() { parts.nth(1).unwrap_or_default().into_owned() } else { path.to_string() };
            if let Some(file) = index.get(&path).map(|i| &mut files[*i]) {
                file.binary = added == "-";
                file.added += added.parse().unwrap_or(0);
                file.removed += removed.parse().unwrap_or(0);
            }
        }
    }
    files
}

/// For a renamed file only the section that renames counts; its two paths can match other files as well.
pub(super) fn parse_diff(out: &Out, renamed: bool) -> Diff {
    let mut diff = Diff { hunks: Vec::new(), cut: out.cut };
    let (mut wanted, mut in_hunk, mut old_mode) = (!renamed, false, String::new());
    let (mut old, mut new, mut count) = (0, 0, 0);
    // Lines that end in a bare \n, to tell a CRLF file from one with mixed endings.
    let (mut bare, mut last_bare) = (0, false);
    for raw in out.out.split_inclusive(|b| *b == b'\n') {
        let Some(raw) = raw.strip_suffix(b"\n") else { break }; // Only output that was cut stops mid-line.
        let text = String::from_utf8_lossy(raw);
        if text.starts_with("diff --git ") {
            (wanted, in_hunk) = (!renamed, false);
        } else if text.starts_with("rename from ") {
            wanted = true;
        } else if let Some(mode) = text.strip_prefix("old mode ") {
            old_mode = mode.to_string();
        } else if let Some(mode) = text.strip_prefix("new mode ") {
            diff.hunks
                .push(Hunk { heading: format!("File mode changed from {old_mode} to {mode}"), lines: Vec::new() });
        } else if let Some(ranges) = text.strip_prefix("@@ ") {
            let start =
                |sign| text.split(' ').find_map(|p| p.strip_prefix(sign)?.split(',').next()?.parse::<u32>().ok());
            (old, new) = (start('-').unwrap_or(0), start('+').unwrap_or(0));
            in_hunk = wanted;
            if in_hunk {
                // Git adds a line from further up in the file. It can be part of a private key that no filter recognizes.
                let ranges = ranges.split(" @@").next().unwrap_or_default();
                diff.hunks.push(Hunk { heading: visible(&format!("@@ {ranges} @@")), lines: Vec::new() });
            }
        } else if in_hunk && let Some(hunk) = diff.hunks.last_mut() {
            if count == DIFF_LINES {
                diff.cut = true;
                break;
            }
            count += 1;
            let kind = match raw.first() {
                Some(b'+') => LineKind::Added,
                Some(b'-') => LineKind::Removed,
                _ => LineKind::Same,
            };
            if raw.first() == Some(&b'\\') {
                bare -= usize::from(last_bare);
                hunk.lines.push(Line { kind, old: None, new: None, text: text.into_owned() });
                continue;
            }
            last_bare = !raw.ends_with(b"\r");
            bare += usize::from(last_bare);
            let mut line = Line { kind, old: None, new: None, text: text.get(1..).unwrap_or_default().to_string() };
            if kind != LineKind::Added {
                line.old = Some(old);
                old += 1;
            }
            if kind != LineKind::Removed {
                line.new = Some(new);
                new += 1;
            }
            hunk.lines.push(line);
        }
    }
    for line in diff.hunks.iter_mut().flat_map(|h| &mut h.lines) {
        if bare == 0 && line.text.ends_with('\r') {
            line.text.pop();
        }
        if let Some((end, _)) = line.text.char_indices().nth(LINE_CHARS) {
            line.text.truncate(end);
            line.text.push('…');
            diff.cut = true;
        }
        line.text = visible(&line.text);
    }
    diff
}
