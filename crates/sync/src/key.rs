//! The key that this computer proves itself with.

use super::Res;
use data_encoding::HEXLOWER;
use iroh::SecretKey;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::time::{Duration, Instant};

/// 256 random bits, for invites and request ids.
pub fn random_id() -> String {
    // iroh already brings the system's secure random source.
    HEXLOWER.encode(&SecretKey::generate().to_bytes())
}

/// Locks a file that only one AgentMind can have. A program that is just being started holds a copy of every open file
/// for a moment, so the lock can outlast the AgentMind that had it.
pub fn lock(file: &File) -> Result<(), TryLockError> {
    let begun = Instant::now();
    loop {
        match file.try_lock() {
            Err(TryLockError::WouldBlock) if begun.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            done => return done,
        }
    }
}

/// Reads this computer's key, or makes one the first time.
pub(super) fn machine_key(path: &Path) -> Res<(SecretKey, File)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    // On Windows the user's profile folder already keeps other users out.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    // Some network drives have no file locks; sync still works there.
    if let Err(TryLockError::WouldBlock) = lock(&file) {
        return Err("AgentMind is already running on this device.".into());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        let key = SecretKey::generate();
        write_key(&mut file, &key)?;
        return Ok((key, file));
    }
    let bytes: [u8; 32] =
        bytes.try_into().map_err(|_| "The file machine.key is damaged. Delete it and join your team again.")?;
    Ok((SecretKey::from_bytes(&bytes), file))
}

pub(super) fn write_key(file: &mut File, key: &SecretKey) -> std::io::Result<()> {
    file.rewind()?;
    file.write_all(&key.to_bytes())?;
    file.sync_all()
}
