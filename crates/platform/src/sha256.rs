//! Pure-Rust NIST FIPS PUB 180-4 SHA-256 cryptographic hash implementation.
//!
//! Provides both the streaming [`Sha256`] hasher (`new` / `update` / `finalize`) and one-shot
//! convenience functions [`sha256_bytes`] and [`sha256_hex`].
//!
//! Reference: National Institute of Standards and Technology (NIST). (2015). *Secure Hash Standard
//! (SHS)*, Federal Information Processing Standards Publication 180-4 (`FIPS PUB 180-4`).

const K256: [[u32; 16]; 4] = [
    [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
    ],
    [
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
    ],
    [
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
    ],
    [
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ],
];

const H0: [u32; 8] = [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19];

#[inline]
const fn sigma0(x: u32) -> u32 {
    x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3)
}

#[inline]
const fn sigma1(x: u32) -> u32 {
    x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10)
}

#[inline]
const fn schedule_word(w16: u32, w15: u32, w7: u32, w2: u32) -> u32 {
    w16.wrapping_add(sigma0(w15)).wrapping_add(w7).wrapping_add(sigma1(w2))
}

#[inline]
const fn expand_16(w: [u32; 16]) -> [u32; 16] {
    let [mut w0, mut w1, mut w2, mut w3, mut w4, mut w5, mut w6, mut w7, mut w8, mut w9, mut w10, mut w11, mut w12, mut w13, mut w14, mut w15] = w;
    w0 = schedule_word(w0, w1, w9, w14);
    w1 = schedule_word(w1, w2, w10, w15);
    w2 = schedule_word(w2, w3, w11, w0);
    w3 = schedule_word(w3, w4, w12, w1);
    w4 = schedule_word(w4, w5, w13, w2);
    w5 = schedule_word(w5, w6, w14, w3);
    w6 = schedule_word(w6, w7, w15, w4);
    w7 = schedule_word(w7, w8, w0, w5);
    w8 = schedule_word(w8, w9, w1, w6);
    w9 = schedule_word(w9, w10, w2, w7);
    w10 = schedule_word(w10, w11, w3, w8);
    w11 = schedule_word(w11, w12, w4, w9);
    w12 = schedule_word(w12, w13, w5, w10);
    w13 = schedule_word(w13, w14, w6, w11);
    w14 = schedule_word(w14, w15, w7, w12);
    w15 = schedule_word(w15, w0, w8, w13);
    [w0, w1, w2, w3, w4, w5, w6, w7, w8, w9, w10, w11, w12, w13, w14, w15]
}

#[inline]
fn compress_16_rounds(s: &mut [u32; 8], k: &[u32; 16], w: &[u32; 16]) {
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *s;
    for (&ki, &wi) in k.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(ki).wrapping_add(wi);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    *s = [a, b, c, d, e, f, g, h];
}

fn compress_block(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0_u32; 16];
    let (word_chunks, _) = block.as_chunks::<4>();
    for (slot, word) in w.iter_mut().zip(word_chunks) {
        *slot = u32::from_be_bytes(*word);
    }

    let [k0, k1, k2, k3] = K256;
    let mut s = *state;
    compress_16_rounds(&mut s, &k0, &w);
    w = expand_16(w);
    compress_16_rounds(&mut s, &k1, &w);
    w = expand_16(w);
    compress_16_rounds(&mut s, &k2, &w);
    w = expand_16(w);
    compress_16_rounds(&mut s, &k3, &w);

    for (slot, delta) in state.iter_mut().zip(s) {
        *slot = slot.wrapping_add(delta);
    }
}

/// Streaming NIST FIPS PUB 180-4 SHA-256 hasher.
#[derive(Debug, Clone)]
pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_bytes: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    /// Create a fresh SHA-256 hasher initialized with the FIPS 180-4 initial hash values.
    #[must_use]
    pub const fn new() -> Self {
        Self { state: H0, buffer: [0_u8; 64], buffer_len: 0, total_bytes: 0 }
    }

    /// Absorb `data` into the running SHA-256 digest state.
    pub fn update(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        let mut rest = data;

        if self.buffer_len > 0 {
            let space = 64 - self.buffer_len;
            if rest.len() < space {
                if let Some(dst) = self.buffer.get_mut(self.buffer_len..self.buffer_len + rest.len()) {
                    dst.copy_from_slice(rest);
                }
                self.buffer_len += rest.len();
                return;
            }
            if let Some((head, tail)) = rest.split_at_checked(space) {
                if let Some(dst) = self.buffer.get_mut(self.buffer_len..64) {
                    dst.copy_from_slice(head);
                }
                let block = self.buffer;
                compress_block(&mut self.state, &block);
                self.buffer_len = 0;
                rest = tail;
            }
        }

        let (blocks, rem) = rest.as_chunks::<64>();
        for block in blocks {
            compress_block(&mut self.state, block);
        }
        if !rem.is_empty() {
            if let Some(dst) = self.buffer.get_mut(..rem.len()) {
                dst.copy_from_slice(rem);
            }
            self.buffer_len = rem.len();
        }
    }

    /// Finalize padding and return the 32-byte SHA-256 digest.
    #[must_use]
    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        if let Some(slot) = self.buffer.get_mut(self.buffer_len) {
            *slot = 0x80;
        }
        self.buffer_len += 1;

        if self.buffer_len > 56 {
            if let Some(tail) = self.buffer.get_mut(self.buffer_len..64) {
                tail.fill(0);
            }
            let block = self.buffer;
            compress_block(&mut self.state, &block);
            if let Some(head) = self.buffer.get_mut(..56) {
                head.fill(0);
            }
        } else if let Some(mid) = self.buffer.get_mut(self.buffer_len..56) {
            mid.fill(0);
        }
        if let Some(len_slot) = self.buffer.get_mut(56..64) {
            len_slot.copy_from_slice(&bit_len.to_be_bytes());
        }
        let final_block = self.buffer;
        compress_block(&mut self.state, &final_block);

        let mut out = [0_u8; 32];
        let (out_words, _) = out.as_chunks_mut::<4>();
        for (dst, word) in out_words.iter_mut().zip(self.state) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
        out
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
