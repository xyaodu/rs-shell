//! Passphrase-encrypted configuration backup export/import.
//!
//! The export is a JSON envelope:
//!
//! ```json
//! {
//!   "magic": "rs-shell-backup",
//!   "version": 1,
//!   "kdf": "pbkdf2-sha256",
//!   "iterations": 600000,
//!   "salt_b64": "...",
//!   "nonce_b64": "...",
//!   "ciphertext_b64": "..."
//! }
//! ```
//!
//! The key is derived with PBKDF2-HMAC-SHA256 (600,000 iterations on
//! export, per current OWASP guidance for this KDF) from the passphrase
//! and a random 32-byte salt, and the plaintext is sealed with
//! AES-256-GCM under a random 12-byte nonce. Salt and nonce come from
//! the OS RNG via `ring`. The envelope magic/version are bound as
//! additional authenticated data, so tampering with any envelope field
//! (including the iteration count, which changes the derived key) makes
//! decryption fail instead of silently producing garbage.
//!
//! Security notes:
//!
//! * An empty passphrase is rejected on both export and import. The
//!   passphrase is used verbatim (never trimmed) and is never stored.
//! * A wrong passphrase and a tampered ciphertext are indistinguishable
//!   under AEAD; both return [`BackupError::DecryptionFailed`]. Nothing
//!   in this module panics on malformed input.
//! * On import the iteration count is range-checked
//!   (210,000..=5,000,000) before deriving, so a crafted envelope can
//!   neither downgrade the KDF nor stall import with an absurd count.
//! * This module only transforms bytes. What goes into the plaintext
//!   (and whether secrets belong in a backup at all) is the caller's
//!   decision; see the project security principles in `AGENTS.md`.

use std::fmt;
use std::num::NonZeroU32;

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2::{derive, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

const MAGIC: &str = "rs-shell-backup";
const VERSION: u32 = 1;
const KDF: &str = "pbkdf2-sha256";
/// Iterations used for new exports (OWASP recommendation for
/// PBKDF2-HMAC-SHA256).
const ITERATIONS: u32 = 600_000;
/// Lowest iteration count accepted on import.
const MIN_ITERATIONS: u32 = 210_000;
/// Highest iteration count accepted on import (anti-stall bound).
const MAX_ITERATIONS: u32 = 5_000_000;
const SALT_LEN: usize = 32;
const NONCE_LEN: usize = 12; // AES-GCM standard nonce size
const KEY_LEN: usize = 32; // AES-256
/// Additional authenticated data binding ciphertext to this format.
const AAD: &[u8] = b"rs-shell-backup:v1";

/// Why a backup export or import failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupError {
    /// The passphrase was empty.
    EmptyPassphrase,
    /// The envelope is not valid JSON, has the wrong magic, missing or
    /// malformed fields, invalid base64, or out-of-range parameters.
    InvalidEnvelope(String),
    /// The envelope version is not supported by this build.
    UnsupportedVersion(u32),
    /// The envelope names a KDF this build does not support.
    UnsupportedKdf(String),
    /// Decryption failed: wrong passphrase or tampered envelope.
    /// These two cases cannot be distinguished under AEAD.
    DecryptionFailed,
    /// Encryption or random generation failed (should not happen with a
    /// working OS RNG).
    EncryptionFailed,
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackupError::EmptyPassphrase => write!(f, "passphrase must not be empty"),
            BackupError::InvalidEnvelope(reason) => {
                write!(f, "invalid backup envelope: {reason}")
            }
            BackupError::UnsupportedVersion(version) => {
                write!(f, "unsupported backup version: {version}")
            }
            BackupError::UnsupportedKdf(kdf) => {
                write!(f, "unsupported backup key derivation: {kdf}")
            }
            BackupError::DecryptionFailed => {
                write!(f, "decryption failed: wrong passphrase or corrupted backup")
            }
            BackupError::EncryptionFailed => write!(f, "backup encryption failed"),
        }
    }
}

impl std::error::Error for BackupError {}

#[derive(Serialize, Deserialize)]
struct Envelope {
    magic: String,
    version: u32,
    kdf: String,
    iterations: u32,
    salt_b64: String,
    nonce_b64: String,
    ciphertext_b64: String,
}

/// Encrypt `plaintext` under `passphrase`, returning the JSON envelope.
///
/// A fresh random salt and nonce are generated per call, so encrypting
/// the same plaintext twice yields different envelopes.
pub fn encrypt_backup(plaintext: &[u8], passphrase: &str) -> Result<String, BackupError> {
    if passphrase.is_empty() {
        return Err(BackupError::EmptyPassphrase);
    }
    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut salt)
        .and_then(|()| rng.fill(&mut nonce_bytes))
        .map_err(|_| BackupError::EncryptionFailed)?;

    let key = derive_key(passphrase, &salt, ITERATIONS);
    let sealing_key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &key).map_err(|_| BackupError::EncryptionFailed)?,
    );
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut ciphertext = plaintext.to_vec();
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::from(AAD), &mut ciphertext)
        .map_err(|_| BackupError::EncryptionFailed)?;

    let envelope = Envelope {
        magic: MAGIC.to_string(),
        version: VERSION,
        kdf: KDF.to_string(),
        iterations: ITERATIONS,
        salt_b64: base64_encode(&salt),
        nonce_b64: base64_encode(&nonce_bytes),
        ciphertext_b64: base64_encode(&ciphertext),
    };
    serde_json::to_string(&envelope).map_err(|_| BackupError::EncryptionFailed)
}

/// Decrypt a JSON envelope produced by [`encrypt_backup`].
///
/// Returns [`BackupError::DecryptionFailed`] for a wrong passphrase or
/// any tampering, and a descriptive [`BackupError::InvalidEnvelope`] /
/// `Unsupported*` error for structurally invalid input. Never panics.
pub fn decrypt_backup(envelope: &str, passphrase: &str) -> Result<Vec<u8>, BackupError> {
    if passphrase.is_empty() {
        return Err(BackupError::EmptyPassphrase);
    }
    let envelope: Envelope =
        serde_json::from_str(envelope).map_err(|e| BackupError::InvalidEnvelope(e.to_string()))?;
    if envelope.magic != MAGIC {
        return Err(BackupError::InvalidEnvelope(
            "not an rs-shell backup".to_string(),
        ));
    }
    if envelope.version != VERSION {
        return Err(BackupError::UnsupportedVersion(envelope.version));
    }
    if envelope.kdf != KDF {
        return Err(BackupError::UnsupportedKdf(envelope.kdf));
    }
    if !(MIN_ITERATIONS..=MAX_ITERATIONS).contains(&envelope.iterations) {
        return Err(BackupError::InvalidEnvelope(format!(
            "iteration count {} out of accepted range",
            envelope.iterations
        )));
    }
    let salt = decode_field("salt", &envelope.salt_b64)?;
    if !(16..=64).contains(&salt.len()) {
        return Err(BackupError::InvalidEnvelope(
            "salt has unexpected length".to_string(),
        ));
    }
    let nonce_bytes = decode_field("nonce", &envelope.nonce_b64)?;
    let nonce_array: [u8; NONCE_LEN] = nonce_bytes
        .try_into()
        .map_err(|_| BackupError::InvalidEnvelope("nonce has unexpected length".to_string()))?;
    let mut ciphertext = decode_field("ciphertext", &envelope.ciphertext_b64)?;
    if ciphertext.len() < AES_256_GCM.tag_len() {
        return Err(BackupError::InvalidEnvelope(
            "ciphertext shorter than authentication tag".to_string(),
        ));
    }

    let key = derive_key(passphrase, &salt, envelope.iterations);
    let opening_key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &key).map_err(|_| BackupError::DecryptionFailed)?,
    );
    let nonce = Nonce::assume_unique_for_key(nonce_array);
    let plaintext = opening_key
        .open_in_place(nonce, Aad::from(AAD), &mut ciphertext)
        .map_err(|_| BackupError::DecryptionFailed)?;
    Ok(plaintext.to_vec())
}

fn derive_key(passphrase: &str, salt: &[u8], iterations: u32) -> [u8; KEY_LEN] {
    let iterations = NonZeroU32::new(iterations).expect("iteration count validated");
    let mut key = [0u8; KEY_LEN];
    derive(
        PBKDF2_HMAC_SHA256,
        iterations,
        salt,
        passphrase.as_bytes(),
        &mut key,
    );
    key
}

fn decode_field(name: &str, value: &str) -> Result<Vec<u8>, BackupError> {
    base64_decode(value)
        .ok_or_else(|| BackupError::InvalidEnvelope(format!("{name} is not valid base64")))
}

// --- Minimal standard base64 (RFC 4648, with padding) ---------------------
// Implemented locally to avoid adding a dependency for three fields.

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(BASE64_ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(BASE64_ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            BASE64_ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Strict decoder: rejects invalid characters, whitespace, missing or
/// misplaced padding, and non-canonical trailing bits are not checked.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut values = Vec::with_capacity(bytes.len());
    for (i, &byte) in bytes.iter().enumerate() {
        if byte == b'=' {
            if i < bytes.len() - padding {
                return None; // padding only at the very end
            }
            values.push(0);
        } else {
            values.push(base64_value(byte)?);
        }
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in values.chunks(4) {
        let n = (chunk[0] as u32) << 18
            | (chunk[1] as u32) << 12
            | (chunk[2] as u32) << 6
            | chunk[3] as u32;
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
    }
    out.truncate(out.len() - padding);
    Some(out)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "correct horse battery staple";

    /// One shared envelope for tests that only need *a* valid backup,
    /// so the debug test run does not pay PBKDF2 for every case.
    fn shared_envelope() -> &'static str {
        static ENVELOPE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        ENVELOPE.get_or_init(|| encrypt_backup(b"secret config", PASSPHRASE).unwrap())
    }

    #[test]
    fn round_trip_text_and_binary() {
        let plaintext = br#"{"hosts":[{"name":"web"}]}"#;
        let envelope = encrypt_backup(plaintext, PASSPHRASE).unwrap();
        assert_eq!(decrypt_backup(&envelope, PASSPHRASE).unwrap(), plaintext);

        let binary: Vec<u8> = (0u8..=255).collect();
        let envelope = encrypt_backup(&binary, PASSPHRASE).unwrap();
        assert_eq!(decrypt_backup(&envelope, PASSPHRASE).unwrap(), binary);
    }

    #[test]
    fn round_trip_empty_plaintext() {
        let envelope = encrypt_backup(b"", PASSPHRASE).unwrap();
        assert_eq!(decrypt_backup(&envelope, PASSPHRASE).unwrap(), b"");
    }

    #[test]
    fn envelope_shape_and_parameters() {
        let envelope = encrypt_backup(b"PLAINTEXT-MARKER", PASSPHRASE).unwrap();
        let value: serde_json::Value = serde_json::from_str(&envelope).unwrap();
        assert_eq!(value["magic"], "rs-shell-backup");
        assert_eq!(value["version"], 1);
        assert_eq!(value["kdf"], "pbkdf2-sha256");
        assert!(value["iterations"].as_u64().unwrap() >= 210_000);
        assert_eq!(
            base64_decode(value["salt_b64"].as_str().unwrap())
                .unwrap()
                .len(),
            32
        );
        assert_eq!(
            base64_decode(value["nonce_b64"].as_str().unwrap())
                .unwrap()
                .len(),
            12
        );
        // Plaintext must not appear in the envelope.
        assert!(!envelope.contains("PLAINTEXT-MARKER"));
    }

    #[test]
    fn each_export_uses_fresh_salt_and_nonce() {
        let first = encrypt_backup(b"same", PASSPHRASE).unwrap();
        let second = encrypt_backup(b"same", PASSPHRASE).unwrap();
        assert_ne!(first, second);
        let first: serde_json::Value = serde_json::from_str(&first).unwrap();
        let second: serde_json::Value = serde_json::from_str(&second).unwrap();
        assert_ne!(first["salt_b64"], second["salt_b64"]);
        assert_ne!(first["nonce_b64"], second["nonce_b64"]);
        assert_ne!(first["ciphertext_b64"], second["ciphertext_b64"]);
    }

    #[test]
    fn wrong_passphrase_is_rejected() {
        let envelope = shared_envelope();
        assert_eq!(
            decrypt_backup(envelope, "wrong passphrase"),
            Err(BackupError::DecryptionFailed)
        );
        // Passphrases are verbatim: surrounding whitespace matters.
        assert_eq!(
            decrypt_backup(envelope, &format!(" {PASSPHRASE}")),
            Err(BackupError::DecryptionFailed)
        );
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let envelope = shared_envelope();
        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        let ciphertext = value["ciphertext_b64"].as_str().unwrap().to_string();
        // Flip the first base64 character to a different valid one.
        let replacement = if ciphertext.starts_with('A') {
            "B"
        } else {
            "A"
        };
        value["ciphertext_b64"] =
            serde_json::Value::String(format!("{replacement}{}", &ciphertext[1..]));
        assert_eq!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::DecryptionFailed)
        );
    }

    #[test]
    fn tampered_parameters_are_rejected() {
        let envelope = shared_envelope();

        // A different (in-range) iteration count derives a different key.
        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        value["iterations"] = serde_json::json!(210_000);
        assert_eq!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::DecryptionFailed)
        );

        // Downgraded or absurd iteration counts are refused up front.
        for iterations in [1u64, 209_999, 5_000_001, u64::from(u32::MAX)] {
            let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
            value["iterations"] = serde_json::json!(iterations);
            assert!(
                matches!(
                    decrypt_backup(&value.to_string(), PASSPHRASE),
                    Err(BackupError::InvalidEnvelope(_))
                ),
                "iterations={iterations} must be refused"
            );
        }

        // Swapped salt also fails authentication.
        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        value["salt_b64"] = serde_json::Value::String(base64_encode(&[7u8; 32]));
        assert_eq!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::DecryptionFailed)
        );
    }

    #[test]
    fn empty_passphrase_is_rejected() {
        assert_eq!(
            encrypt_backup(b"data", ""),
            Err(BackupError::EmptyPassphrase)
        );
        assert_eq!(
            decrypt_backup(shared_envelope(), ""),
            Err(BackupError::EmptyPassphrase)
        );
    }

    #[test]
    fn malformed_envelopes_error_without_panicking() {
        for input in [
            "",
            "not json",
            "{}",
            "[]",
            r#"{"magic":"other","version":1,"kdf":"pbkdf2-sha256","iterations":600000,"salt_b64":"","nonce_b64":"","ciphertext_b64":""}"#,
        ] {
            assert!(
                matches!(
                    decrypt_backup(input, PASSPHRASE),
                    Err(BackupError::InvalidEnvelope(_))
                ),
                "input {input:?} must be InvalidEnvelope"
            );
        }

        let envelope = shared_envelope();

        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        value["version"] = serde_json::json!(2);
        assert_eq!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::UnsupportedVersion(2))
        );

        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        value["kdf"] = serde_json::json!("argon2id");
        assert_eq!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::UnsupportedKdf("argon2id".to_string()))
        );

        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        value["ciphertext_b64"] = serde_json::json!("!!!not-base64!!!");
        assert!(matches!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::InvalidEnvelope(_))
        ));

        let mut value: serde_json::Value = serde_json::from_str(envelope).unwrap();
        value["nonce_b64"] = serde_json::json!(base64_encode(&[0u8; 8]));
        assert!(matches!(
            decrypt_backup(&value.to_string(), PASSPHRASE),
            Err(BackupError::InvalidEnvelope(_))
        ));
    }

    #[test]
    fn base64_round_trip_and_strictness() {
        for len in 0..=64usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            if data.is_empty() {
                assert_eq!(base64_encode(&data), "");
                continue;
            }
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
        }
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        for invalid in ["", "Zg", "Zg=", "Z===", "====", "Zm9v ", "Zm9\nv", "Zm$v"] {
            assert_eq!(base64_decode(invalid), None, "{invalid:?} must be rejected");
        }
    }
}
