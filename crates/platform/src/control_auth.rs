//! Per-instance bearer authentication token for local loopback control sockets and streams.
//!
//! Kept in `curvebook-platform` (`L0`) so headless binaries (`curvebook-cli`) can validate
//! `--control-token` without pulling in `curvebook-ui-egui` or GUI crates.

use std::fmt;
use std::io;

use subtle::ConstantTimeEq as _;

/// Number of random bytes encoded into an auto-generated control authentication token (256 bits).
pub const CONTROL_AUTH_TOKEN_BYTES: usize = 32;

/// Number of random bytes in each mutual challenge-response nonce (256 bits / 64 hex characters).
pub const CONTROL_AUTH_NONCE_BYTES: usize = 32;

/// Domain separation label for the server's HMAC-SHA256 proof in the loopback control handshake.
pub const CONTROL_AUTH_SERVER_DOMAIN: &[u8] = b"curvebook-control-v1:server";

/// Domain separation label for the client's HMAC-SHA256 proof in the loopback control handshake.
pub const CONTROL_AUTH_CLIENT_DOMAIN: &[u8] = b"curvebook-control-v1:client";

/// Minimum accepted length in bytes for a caller-supplied control token.
///
/// The challenge-response handshake returns a proof keyed by the token, so a short token could be
/// guessed without the connection's retry limits. Generated tokens are far longer.
pub const MIN_CONTROL_TOKEN_BYTES: usize = 16;

/// Hard upper bound on accepted control token length in bytes.
pub const MAX_CONTROL_TOKEN_BYTES: usize = 512;

/// Compute the 32-byte RFC 2104 HMAC-SHA256 authentication code for `key` over `message`.
#[must_use]
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    hmac_sha256_parts(key, &[message])
}

/// Compute the 32-byte RFC 2104 HMAC-SHA256 authentication code for `key` over concatenated `parts`.
#[must_use]
pub fn hmac_sha256_parts(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut key_block = [0_u8; 64];
    if key.len() > 64 {
        let hashed = crate::sha256::sha256_bytes(key);
        if let Some(dst) = key_block.get_mut(..32) {
            dst.copy_from_slice(&hashed);
        }
    } else if let Some(dst) = key_block.get_mut(..key.len()) {
        dst.copy_from_slice(key);
    }

    let mut ipad = key_block;
    for byte in &mut ipad {
        *byte ^= 0x36;
    }
    let mut inner = crate::sha256::Sha256::new();
    inner.update(&ipad);
    for part in parts {
        inner.update(part);
    }
    let inner_digest = inner.finalize();

    let mut opad = key_block;
    for byte in &mut opad {
        *byte ^= 0x5c;
    }
    let mut outer = crate::sha256::Sha256::new();
    outer.update(&opad);
    outer.update(&inner_digest);
    outer.finalize()
}

/// Format a 32-byte nonce or HMAC proof as a lowercase 64-character hexadecimal string.
#[must_use]
pub fn encode_hex_32(bytes: &[u8; 32]) -> String {
    crate::sha256::digest_to_hex(bytes)
}

/// Decode a 64-character hexadecimal string into 32 raw bytes.
///
/// Returns `None` if `hex` is not exactly 64 ASCII hexadecimal digits.
#[must_use]
pub fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let raw = hex.as_bytes();
    if raw.len() != 64 {
        return None;
    }
    let decode_nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0_u8; 32];
    let (pairs, _) = raw.as_chunks::<2>();
    for (dst, &[hi, lo]) in out.iter_mut().zip(pairs) {
        *dst = (decode_nibble(hi)? << 4) | decode_nibble(lo)?;
    }
    Some(out)
}

/// Single-use pending challenge state held on one server connection between `auth_challenge` and
/// `auth_response`.
///
/// Consumed by value in [`ControlAuth::verify_challenge_response`] so callers must remove it from
/// the connection state before verification, preventing replay on both success and failure.
#[derive(Clone, PartialEq, Eq)]
pub struct PendingControlChallenge {
    client_nonce: [u8; CONTROL_AUTH_NONCE_BYTES],
    server_nonce: [u8; CONTROL_AUTH_NONCE_BYTES],
}

impl fmt::Debug for PendingControlChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PendingControlChallenge([REDACTED])")
    }
}

/// Structured error returned by [`ControlAuth::from_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlAuthError {
    /// Provided token string was empty.
    Empty,
    /// Provided token string was shorter than [`MIN_CONTROL_TOKEN_BYTES`].
    TooShort { min_bytes: usize },
    /// Provided token string exceeded [`MAX_CONTROL_TOKEN_BYTES`].
    TooLong { max_bytes: usize },
    /// Provided token string contained whitespace or control characters.
    InvalidCharacters,
}

impl fmt::Display for ControlAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("control token must not be empty"),
            Self::TooShort { min_bytes } => write!(f, "control token must be at least {min_bytes} bytes long; use a random value"),
            Self::TooLong { max_bytes } => write!(f, "control token exceeds {max_bytes} bytes"),
            Self::InvalidCharacters => f.write_str("control token must not contain whitespace or control characters"),
        }
    }
}

impl std::error::Error for ControlAuthError {}

/// Per-instance bearer secret enforcing authentication on local control sockets and streams.
#[derive(Clone, Eq)]
pub struct ControlAuth {
    token: String,
}

impl PartialEq for ControlAuth {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.token.as_bytes().ct_eq(other.token.as_bytes()))
    }
}

impl fmt::Debug for ControlAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ControlAuth([REDACTED])")
    }
}

impl ControlAuth {
    /// Generate a fresh 256-bit cryptographically random control authentication token.
    ///
    /// # Errors
    /// Returns an I/O error if OS entropy cannot be read.
    pub fn generate() -> io::Result<Self> {
        let bytes = generate_entropy_bytes()?;
        Ok(Self { token: crate::sha256::digest_to_hex(&bytes) })
    }

    /// Validate and wrap a caller-supplied control authentication token.
    ///
    /// # Errors
    /// Returns [`ControlAuthError`] when `token` is empty, contains whitespace or control
    /// characters, is shorter than [`MIN_CONTROL_TOKEN_BYTES`], or exceeds
    /// [`MAX_CONTROL_TOKEN_BYTES`].
    pub fn from_token(token: impl Into<String>) -> Result<Self, ControlAuthError> {
        let candidate = token.into();
        if candidate.is_empty() {
            return Err(ControlAuthError::Empty);
        }
        if candidate.len() > MAX_CONTROL_TOKEN_BYTES {
            return Err(ControlAuthError::TooLong { max_bytes: MAX_CONTROL_TOKEN_BYTES });
        }
        if candidate.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
            return Err(ControlAuthError::InvalidCharacters);
        }
        if candidate.len() < MIN_CONTROL_TOKEN_BYTES {
            return Err(ControlAuthError::TooShort { min_bytes: MIN_CONTROL_TOKEN_BYTES });
        }
        Ok(Self { token: candidate })
    }

    /// Borrow the raw secret token string for writing to a restricted local token file or client.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.token
    }

    /// Verify `candidate` against the secret token using constant-time byte comparison.
    #[must_use]
    pub fn verify(&self, candidate: &str) -> bool {
        bool::from(self.token.as_bytes().ct_eq(candidate.as_bytes()))
    }

    /// Generate a fresh 256-bit cryptographically random challenge nonce.
    ///
    /// # Errors
    /// Returns an I/O error if OS entropy cannot be read.
    pub fn generate_nonce() -> io::Result<[u8; CONTROL_AUTH_NONCE_BYTES]> {
        generate_entropy_bytes()
    }

    /// Compute the server's 32-byte HMAC-SHA256 proof:
    /// `HMAC-SHA256(token, b"curvebook-control-v1:server" || client_nonce || server_nonce)`.
    #[must_use]
    pub fn server_proof(&self, client_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES], server_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES]) -> [u8; 32] {
        hmac_sha256_parts(self.token.as_bytes(), &[CONTROL_AUTH_SERVER_DOMAIN, client_nonce, server_nonce])
    }

    /// Compute the client's 32-byte HMAC-SHA256 proof:
    /// `HMAC-SHA256(token, b"curvebook-control-v1:client" || client_nonce || server_nonce)`.
    #[must_use]
    pub fn client_proof(&self, client_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES], server_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES]) -> [u8; 32] {
        hmac_sha256_parts(self.token.as_bytes(), &[CONTROL_AUTH_CLIENT_DOMAIN, client_nonce, server_nonce])
    }

    /// Verify `candidate` against [`Self::server_proof`] in constant time.
    #[must_use]
    pub fn verify_server_proof(
        &self,
        client_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES],
        server_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES],
        candidate: &[u8; 32],
    ) -> bool {
        bool::from(self.server_proof(client_nonce, server_nonce).ct_eq(candidate))
    }

    /// Verify `candidate` against [`Self::client_proof`] in constant time.
    #[must_use]
    pub fn verify_client_proof(
        &self,
        client_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES],
        server_nonce: &[u8; CONTROL_AUTH_NONCE_BYTES],
        candidate: &[u8; 32],
    ) -> bool {
        bool::from(self.client_proof(client_nonce, server_nonce).ct_eq(candidate))
    }

    /// Validate a 64-hex `client_nonce`, generate a fresh 32-byte `server_nonce`, and return
    /// `(pending_challenge, server_nonce_hex, server_proof_hex)`.
    ///
    /// Returns `Ok(None)` if `client_nonce_hex` is not a valid 64-character hex string.
    ///
    /// # Errors
    /// Returns an I/O error if OS entropy generation fails.
    pub fn begin_server_challenge(&self, client_nonce_hex: &str) -> io::Result<Option<(PendingControlChallenge, String, String)>> {
        let Some(client_nonce) = decode_hex_32(client_nonce_hex) else {
            return Ok(None);
        };
        let server_nonce = Self::generate_nonce()?;
        let server_proof = self.server_proof(&client_nonce, &server_nonce);
        Ok(Some((PendingControlChallenge { client_nonce, server_nonce }, encode_hex_32(&server_nonce), encode_hex_32(&server_proof))))
    }

    /// Consume a single-use [`PendingControlChallenge`] and verify `client_proof_hex` in constant
    /// time.
    #[must_use]
    pub fn verify_challenge_response(&self, pending: PendingControlChallenge, client_proof_hex: &str) -> bool {
        let Some(candidate) = decode_hex_32(client_proof_hex) else {
            return false;
        };
        self.verify_client_proof(&pending.client_nonce, &pending.server_nonce, &candidate)
    }
}

fn generate_entropy_bytes() -> io::Result<[u8; CONTROL_AUTH_TOKEN_BYTES]> {
    let mut buf = [0u8; CONTROL_AUTH_TOKEN_BYTES];
    getrandom::fill(&mut buf).map_err(|err| io::Error::other(format!("OS CSPRNG entropy generation failed: {err}")))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{CONTROL_AUTH_TOKEN_BYTES, ControlAuth, ControlAuthError, MAX_CONTROL_TOKEN_BYTES, MIN_CONTROL_TOKEN_BYTES};

    #[test]
    fn control_auth_validates_redacts_and_verifies() {
        let auth = ControlAuth::from_token("secret-token-123").expect("valid token");
        assert_eq!(auth.as_str(), "secret-token-123");
        assert_eq!(format!("{auth:?}"), "ControlAuth([REDACTED])");
        assert!(auth.verify("secret-token-123"));
        assert!(!auth.verify("secret-token-124"));
        assert!(!auth.verify("secret-token-12"));

        assert_eq!(
            ControlAuth::from_token("a".repeat(MIN_CONTROL_TOKEN_BYTES - 1)),
            Err(ControlAuthError::TooShort { min_bytes: MIN_CONTROL_TOKEN_BYTES })
        );
        assert!(ControlAuth::from_token("a".repeat(MIN_CONTROL_TOKEN_BYTES)).is_ok());

        assert_eq!(ControlAuth::from_token(""), Err(ControlAuthError::Empty));
        assert!(ControlAuth::from_token("has space").is_err());
        assert!(ControlAuth::from_token("has\nnewline").is_err());
        assert!(ControlAuth::from_token("a".repeat(MAX_CONTROL_TOKEN_BYTES + 1)).is_err());

        let generated = ControlAuth::generate().expect("generate token");
        assert_eq!(generated.as_str().len(), CONTROL_AUTH_TOKEN_BYTES * 2);
        assert!(generated.verify(generated.as_str()));
    }

    #[test]
    fn aud_07_27_control_auth_uses_os_csprng_without_random_state_fallback() {
        // Verify generated tokens are 256-bit lowercase hex strings with no collisions across draws.
        let mut seen = HashSet::new();
        for _ in 0..16 {
            let auth = ControlAuth::generate().expect("OS CSPRNG token generation");
            let tok = auth.as_str();
            assert_eq!(tok.len(), CONTROL_AUTH_TOKEN_BYTES * 2);
            assert!(tok.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "non-hex token: {tok}");
            assert!(tok.bytes().any(|b| b != b'0'), "degenerate all-zero token");
            assert!(seen.insert(tok.to_owned()), "duplicate CSPRNG token generated");
        }

        // Guard against reintroducing a non-cryptographic RandomState fallback in production code.
        let prod = include_str!("control_auth.rs").split("#[cfg(test)]").next().unwrap_or("");
        assert!(!prod.contains("RandomState"), "control_auth.rs production code must use OS CSPRNG rather than SipHash RandomState");
        assert!(prod.contains("getrandom::fill"), "control_auth.rs production code must invoke getrandom::fill");
    }

    #[test]
    fn hmac_sha256_matches_rfc_2104_and_rfc_4231_vectors() {
        use super::{decode_hex_32, encode_hex_32, hmac_sha256};

        // RFC 4231 Test Case 1
        assert_eq!(encode_hex_32(&hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        // RFC 4231 Test Case 2
        assert_eq!(
            encode_hex_32(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // RFC 4231 Test Case 3
        assert_eq!(encode_hex_32(&hmac_sha256(&[0xaa; 20], &[0xdd; 50])), "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe");
        // RFC 4231 Test Case 4
        let key4: [u8; 25] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25];
        assert_eq!(encode_hex_32(&hmac_sha256(&key4, &[0xcd; 50])), "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b");
        // RFC 4231 Test Case 6 (key > 64-byte block size)
        assert_eq!(
            encode_hex_32(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
        // RFC 4231 Test Case 7 (key > 64-byte block size AND data > 64-byte block size)
        assert_eq!(
            encode_hex_32(&hmac_sha256(
                &[0xaa; 131],
                b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm."
            )),
            "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"
        );

        // Hex decode validation.
        assert!(decode_hex_32("short").is_none());
        assert!(decode_hex_32(&"z".repeat(64)).is_none());
        let sample = [0xab_u8; 32];
        assert_eq!(decode_hex_32(&encode_hex_32(&sample)), Some(sample));
        assert_eq!(decode_hex_32(&encode_hex_32(&sample).to_ascii_uppercase()), Some(sample));
    }

    #[test]
    fn mutual_challenge_response_proves_both_sides_with_domain_separation() {
        use super::{decode_hex_32, encode_hex_32};

        let server_auth = ControlAuth::from_token("shared-loopback-secret").expect("server auth");
        let client_auth = ControlAuth::from_token("shared-loopback-secret").expect("client auth");
        let wrong_auth = ControlAuth::from_token("other-loopback-secret").expect("wrong auth");

        let client_nonce = ControlAuth::generate_nonce().expect("client nonce");
        let client_nonce_hex = encode_hex_32(&client_nonce);

        // Malformed client nonce is rejected cleanly.
        assert!(server_auth.begin_server_challenge("not-64-hex").expect("begin").is_none());

        let (pending, server_nonce_hex, server_proof_hex) =
            server_auth.begin_server_challenge(&client_nonce_hex).expect("begin").expect("valid challenge");
        assert_eq!(format!("{pending:?}"), "PendingControlChallenge([REDACTED])");

        let server_nonce = decode_hex_32(&server_nonce_hex).expect("server nonce hex");
        let server_proof = decode_hex_32(&server_proof_hex).expect("server proof hex");
        assert!(client_auth.verify_server_proof(&client_nonce, &server_nonce, &server_proof));
        assert!(!wrong_auth.verify_server_proof(&client_nonce, &server_nonce, &server_proof));

        // Domain separation: server proof must never validate as client proof.
        assert!(!server_auth.verify_challenge_response(pending.clone(), &server_proof_hex));

        // Valid client proof verifies; wrong token's client proof fails.
        let wrong_client_proof_hex = encode_hex_32(&wrong_auth.client_proof(&client_nonce, &server_nonce));
        assert!(!server_auth.verify_challenge_response(pending.clone(), &wrong_client_proof_hex));

        let valid_client_proof_hex = encode_hex_32(&client_auth.client_proof(&client_nonce, &server_nonce));
        assert!(server_auth.verify_challenge_response(pending, &valid_client_proof_hex));
    }
}
