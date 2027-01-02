//! NIST FIPS PUB 180-4 SHA-256 cryptographic hash wrapper backed by `sha2`.
//!
//! Provides both the streaming [`Sha256`] hasher (`new` / `update` / `finalize`) and one-shot
//! convenience functions [`sha256_bytes`] and [`sha256_hex`].
//!
//! Reference: National Institute of Standards and Technology (NIST). (2015). *Secure Hash Standard
//! (SHS)*, Federal Information Processing Standards Publication 180-4 (`FIPS PUB 180-4`).

use sha2::Digest as _;

/// Streaming NIST FIPS PUB 180-4 SHA-256 hasher.
#[derive(Debug, Clone)]
pub struct Sha256 {
    inner: sha2::Sha256,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    /// Create a fresh SHA-256 hasher initialized with the FIPS 180-4 initial hash values.
    #[must_use]
    pub fn new() -> Self {
        Self { inner: sha2::Sha256::new() }
    }

    /// Absorb `data` into the running SHA-256 digest state.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// Finalize padding and return the 32-byte SHA-256 digest.
    #[must_use]
    pub fn finalize(self) -> [u8; 32] {
        self.inner.finalize().into()
    }

    /// Finalize padding and return the lowercase 64-character hexadecimal SHA-256 digest.
    #[must_use]
    pub fn finalize_hex(self) -> String {
        digest_to_hex(&self.finalize())
    }
}

/// Format a 32-byte digest as a lowercase 64-character hexadecimal string.
#[must_use]
pub fn digest_to_hex(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hex_char = |nibble: u8| -> char { HEX.get(usize::from(nibble & 0x0F)).copied().map_or('0', char::from) };
    let mut out = String::with_capacity(64);
    for &byte in digest {
        out.push(hex_char(byte >> 4));
        out.push(hex_char(byte & 0x0F));
    }
    out
}

/// Compute the 32-byte NIST FIPS PUB 180-4 SHA-256 digest of `data`.
#[must_use]
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize()
}

/// Compute the lowercase 64-character hexadecimal NIST FIPS PUB 180-4 SHA-256 digest of `data`.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    digest_to_hex(&sha256_bytes(data))
}

#[cfg(test)]
mod tests {
    use super::{Sha256, digest_to_hex, sha256_bytes, sha256_hex};

    #[test]
    fn matches_nist_fips_180_4_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // 448-bit (56 bytes) — exact single-block padding overflow boundary.
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 896-bit (112 bytes) — NIST CAVP multi-block vector.
        assert_eq!(
            sha256_hex(b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
        // 1,000,000 repetitions of 'a' — NIST FIPS 180-4 long message vector.
        let mut hasher = Sha256::new();
        let block_a = [b'a'; 1000];
        for _ in 0..1000 {
            hasher.update(&block_a);
        }
        assert_eq!(hasher.finalize_hex(), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn streaming_matches_one_shot_across_block_boundaries() {
        for len in [0_usize, 1, 55, 56, 57, 63, 64, 65, 119, 120, 127, 128, 129, 255] {
            let msg: Vec<u8> = (0..len).map(|i| ((i * 37 + 11) & 0xFF) as u8).collect();
            let expected = sha256_bytes(&msg);
            for chunk_size in [1_usize, 3, 7, 13, 31, 64, 65] {
                let mut h = Sha256::default();
                h.update(&[]);
                for chunk in msg.chunks(chunk_size) {
                    h.update(chunk);
                }
                h.update(&[]);
                assert_eq!(h.finalize(), expected, "mismatch for len={len}, chunk_size={chunk_size}");
            }
            assert_eq!(digest_to_hex(&expected), sha256_hex(&msg));
        }
    }
}
