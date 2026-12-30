//! The signed list of versions. `Source::look` in crates/desktop/src/update.rs reads it, and its tests read lists made
//! here, so a change on one side fails there.

use ed25519_dalek::{Signer as _, SigningKey};
use serde::Serialize;
use std::collections::BTreeMap;

/// What follows the signature in the first line. The order of the fields is the order in the signed text.
#[derive(Serialize)]
struct List<'a> {
    version: &'a str,
    notes: &'a str,
    /// By system and processor, as in "macos-aarch64".
    packages: BTreeMap<&'a str, Package<'a>>,
}

#[derive(Serialize)]
struct Package<'a> {
    url: &'a str,
    size: u64,
    signature: String,
}

pub struct Built {
    pub name: String,
    pub url: String,
    pub bytes: Vec<u8>,
}

/// A line with the signature, then the version, what is new in it, and the packages.
pub fn list(key: &[u8; 32], version: &str, notes: &str, packages: &[Built]) -> String {
    let key = SigningKey::from_bytes(key);
    let sign = |what: &[u8]| hex(&key.sign(what).to_bytes());
    let packages = packages
        .iter()
        .map(|built| {
            (
                built.name.as_str(),
                Package { url: &built.url, size: built.bytes.len() as u64, signature: sign(&built.bytes) },
            )
        })
        .collect();
    let list = serde_json::to_string_pretty(&List { version, notes, packages }).expect("only text and numbers");
    format!("{}\n{list}", sign(list.as_bytes()))
}

pub fn public(key: &[u8; 32]) -> String {
    hex(SigningKey::from_bytes(key).verifying_key().as_bytes())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
