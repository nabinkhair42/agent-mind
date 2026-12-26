//! The end of a transcript, read as it grows.

use super::{BACK, MOST};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

/// The end of a transcript that an agent writes. It only ever reads what is new.
pub(super) struct Tail {
    pub(super) path: PathBuf,
    pub(super) helper: bool,
    /// How far it was read. None before the first look.
    at: Option<u64>,
    /// The beginning of a row whose end is not written yet.
    rest: Vec<u8>,
    /// The reading began in the middle of a row, which is left out.
    cut: bool,
}

impl Tail {
    pub(super) fn new(path: PathBuf, helper: bool) -> Self {
        Self { path, helper, at: None, rest: Vec::new(), cut: false }
    }

    /// The new rows, and whether they are the first ones of what stands there now.
    pub(super) fn rows(&mut self) -> (bool, Vec<Value>) {
        self.read().unwrap_or_default() // It may be gone, or compressed because it is old.
    }

    /// Where the last whole row ended.
    pub(super) fn whole(&self) -> u64 {
        self.at.unwrap_or_default() - self.rest.len() as u64
    }

    fn read(&mut self) -> std::io::Result<(bool, Vec<Value>)> {
        let length = self.path.metadata()?.len();
        let anew = self.at.is_none_or(|at| at > length);
        let at = match self.at {
            Some(at) if !anew => at,
            // The first look, or it was written anew.
            _ => {
                let at = length.saturating_sub(BACK);
                (self.at, self.cut) = (Some(at), at > 0);
                self.rest.clear();
                at
            }
        };
        if at == length {
            return Ok((anew, Vec::new()));
        }
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(at))?;
        let read = file.take(MOST).read_to_end(&mut self.rest)?;
        self.at = Some(at + read as u64);
        let Some(end) = self.rest.iter().rposition(|byte| *byte == b'\n') else { return Ok((anew, Vec::new())) };
        let whole: Vec<u8> = self.rest.drain(..=end).collect();
        let rows = whole.split(|byte| *byte == b'\n').skip(std::mem::take(&mut self.cut) as usize);
        Ok((anew, rows.filter_map(|row| serde_json::from_slice(row).ok()).collect()))
    }
}
