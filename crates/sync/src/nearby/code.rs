//! The six digits, and the proof that both computers have the same ones.

use iroh::{EndpointId, SecretKey};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// One side of a key exchange that works only if both sides have the same code (SPAKE2). Somebody who listens learns nothing
/// about the code, and somebody in the middle can try one code each time. It holds for the keys of these two computers only.
pub(crate) struct Half(Spake2<Ed25519Group>);

impl Half {
    pub(crate) fn shown(code: &str, shows: &EndpointId, types: &EndpointId) -> (Self, Vec<u8>) {
        let (half, message) =
            Spake2::start_a(&Password::new(code), &Identity::new(shows.as_bytes()), &Identity::new(types.as_bytes()));
        (Self(half), message)
    }

    pub(crate) fn typed(code: &str, shows: &EndpointId, types: &EndpointId) -> (Self, Vec<u8>) {
        let (half, message) =
            Spake2::start_b(&Password::new(code), &Identity::new(shows.as_bytes()), &Identity::new(types.as_bytes()));
        (Self(half), message)
    }

    /// How the computer where the code was typed proves that it has the same key, and how the one that shows it does.
    pub(crate) fn proofs(self, theirs: &[u8]) -> Option<([u8; 32], [u8; 32])> {
        let key = self.0.finish(theirs).ok()?;
        let proof = |who: &[u8]| {
            Sha256::new().chain_update(b"agentmind/nearby/2 ").chain_update(who).chain_update(&key).finalize().into()
        };
        Some((proof(b"typed"), proof(b"shown")))
    }
}

/// Six random digits.
pub(super) fn new_code() -> String {
    let random = SecretKey::generate().to_bytes();
    let start = random.first_chunk().map_or(0, |start| u64::from_be_bytes(*start));
    format!("{:06}", start % 1_000_000)
}
