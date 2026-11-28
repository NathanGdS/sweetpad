//! Encryption for password-protected notes.
//!
//! File layout (`notes/<id>.spad`):
//!
//! | bytes | field |
//! |---|---|
//! | 4 | magic `SPAD` |
//! | 1 | format version (1) |
//! | 4+4+4 | Argon2id `m_kib`, `t`, `p` (u32 LE) |
//! | 16 | salt |
//! | 24 | XChaCha20-Poly1305 nonce |
//! | rest | ciphertext + 16-byte tag; the whole header above is the AAD |

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"SPAD";
const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const PARAMS_AT: usize = 5;
const SALT_AT: usize = PARAMS_AT + 12;
const NONCE_AT: usize = SALT_AT + SALT_LEN;
pub(crate) const HEADER_LEN: usize = NONCE_AT + NONCE_LEN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes, 1 lane.
    pub const PRODUCTION: KdfParams = KdfParams {
        m_kib: 65536,
        t: 3,
        p: 1,
    };

    /// Tiny parameters so tests don't spend seconds in Argon2. Never used by the app.
    #[cfg(any(test, feature = "test-kdf"))]
    pub const FAST: KdfParams = KdfParams {
        m_kib: 64,
        t: 1,
        p: 1,
    };

    /// Bounds checked before running Argon2, so a crafted file can't demand a huge
    /// allocation (which aborts the process) or minutes of work: up to 4x production.
    fn is_sane(&self) -> bool {
        (8..=262_144).contains(&self.m_kib)
            && (1..=6).contains(&self.t)
            && (1..=16).contains(&self.p)
    }
}

/// A key derived from a note's password. The bytes are wiped when dropped.
#[derive(Clone)]
pub struct NoteKey {
    key: Zeroizing<[u8; 32]>,
    salt: [u8; SALT_LEN],
    params: KdfParams,
}

impl std::fmt::Debug for NoteKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NoteKey(..)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    BadFormat,
    UnsupportedVersion(u8),
    WrongPasswordOrCorrupt,
    Kdf(String),
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::BadFormat => f.write_str("This protected note is damaged."),
            CryptoError::UnsupportedVersion(v) => write!(
                f,
                "This note was protected by a newer SweetPad (format {v}). Update SweetPad to open it."
            ),
            CryptoError::WrongPasswordOrCorrupt => f.write_str("Wrong password."),
            CryptoError::Kdf(e) => write!(f, "Couldn't derive the key: {e}"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// A new key for `password` with a random salt.
pub fn new_key(password: &str, params: KdfParams) -> Result<NoteKey, CryptoError> {
    let mut salt = [0u8; SALT_LEN];
    OsRng.fill_bytes(&mut salt);
    derive_key(password, salt, params)
}

fn derive_key(
    password: &str,
    salt: [u8; SALT_LEN],
    params: KdfParams,
) -> Result<NoteKey, CryptoError> {
    let argon_params = Params::new(params.m_kib, params.t, params.p, Some(32))
        .map_err(|e| CryptoError::Kdf(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), &salt, key.as_mut())
        .map_err(|e| CryptoError::Kdf(e.to_string()))?;
    Ok(NoteKey { key, salt, params })
}

/// Encrypts `plaintext` with a fresh random nonce.
pub fn seal(key: &NoteKey, plaintext: &str) -> Vec<u8> {
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce);
    let mut out = Vec::with_capacity(HEADER_LEN + plaintext.len() + 16);
    out.extend_from_slice(MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&key.params.m_kib.to_le_bytes());
    out.extend_from_slice(&key.params.t.to_le_bytes());
    out.extend_from_slice(&key.params.p.to_le_bytes());
    out.extend_from_slice(&key.salt);
    out.extend_from_slice(&nonce);
    let cipher = XChaCha20Poly1305::new(key.key.as_ref().into());
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: &out,
            },
        )
        .expect("XChaCha20-Poly1305 encryption cannot fail for in-memory buffers");
    out.extend_from_slice(&ciphertext);
    out
}

/// Decrypts with the password; also returns the key so later saves don't re-run Argon2.
pub fn open(password: &str, sealed: &[u8]) -> Result<(String, NoteKey), CryptoError> {
    let (params, salt) = read_header(sealed)?;
    let key = derive_key(password, salt, params)?;
    let text = decrypt(&key, sealed)?;
    Ok((text, key))
}

/// Decrypts with a key from [`new_key`] or [`open`].
pub fn open_with_key(key: &NoteKey, sealed: &[u8]) -> Result<String, CryptoError> {
    read_header(sealed)?;
    decrypt(key, sealed)
}

fn read_header(sealed: &[u8]) -> Result<(KdfParams, [u8; SALT_LEN]), CryptoError> {
    if sealed.len() < HEADER_LEN + 16 || &sealed[..4] != MAGIC {
        return Err(CryptoError::BadFormat);
    }
    if sealed[4] != FORMAT_VERSION {
        return Err(CryptoError::UnsupportedVersion(sealed[4]));
    }
    let u32_at = |i: usize| u32::from_le_bytes(sealed[i..i + 4].try_into().expect("4 bytes"));
    let params = KdfParams {
        m_kib: u32_at(PARAMS_AT),
        t: u32_at(PARAMS_AT + 4),
        p: u32_at(PARAMS_AT + 8),
    };
    if !params.is_sane() {
        return Err(CryptoError::BadFormat);
    }
    let salt = sealed[SALT_AT..NONCE_AT].try_into().expect("16 bytes");
    Ok((params, salt))
}

fn decrypt(key: &NoteKey, sealed: &[u8]) -> Result<String, CryptoError> {
    let (header, ciphertext) = sealed.split_at(HEADER_LEN);
    let cipher = XChaCha20Poly1305::new(key.key.as_ref().into());
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                XNonce::from_slice(&header[NONCE_AT..]),
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .map_err(|_| CryptoError::WrongPasswordOrCorrupt)?,
    );
    String::from_utf8(plaintext.to_vec()).map_err(|_| CryptoError::BadFormat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const P: KdfParams = KdfParams::FAST;

    #[test]
    fn round_trip() {
        let key = new_key("correct horse", P).unwrap();
        let sealed = seal(&key, "my secret note 🙂");
        let (text, _) = open("correct horse", &sealed).unwrap();
        assert_eq!(text, "my secret note 🙂");
    }

    #[test]
    fn header_layout() {
        let key = new_key("pw", P).unwrap();
        let sealed = seal(&key, "x");
        assert_eq!(&sealed[..4], b"SPAD");
        assert_eq!(sealed[4], 1);
        assert_eq!(
            u32::from_le_bytes(sealed[5..9].try_into().unwrap()),
            P.m_kib
        );
        assert_eq!(sealed.len(), HEADER_LEN + 1 + 16, "header + text + tag");
    }

    #[test]
    fn wrong_password_fails() {
        let key = new_key("right", P).unwrap();
        let sealed = seal(&key, "text");
        assert_eq!(
            open("wrong", &sealed).unwrap_err(),
            CryptoError::WrongPasswordOrCorrupt
        );
        assert_eq!(
            CryptoError::WrongPasswordOrCorrupt.to_string(),
            "Wrong password."
        );
    }

    #[test]
    fn oversized_kdf_params_are_refused_before_argon2() {
        let key = new_key("pw", P).unwrap();
        let sealed = seal(&key, "text");
        let with = |m_kib: u32, t: u32| {
            let mut s = sealed.clone();
            s[PARAMS_AT..PARAMS_AT + 4].copy_from_slice(&m_kib.to_le_bytes());
            s[PARAMS_AT + 4..PARAMS_AT + 8].copy_from_slice(&t.to_le_bytes());
            s
        };
        // 1 GiB x 10 passes would be accepted by a loose bound.
        assert_eq!(
            open("pw", &with(1_048_576, 3)).unwrap_err(),
            CryptoError::BadFormat
        );
        assert_eq!(
            open("pw", &with(65_536, 10)).unwrap_err(),
            CryptoError::BadFormat
        );
        // Production values stay valid (wrong-password, not a format error).
        assert_eq!(
            read_header(&with(KdfParams::PRODUCTION.m_kib, KdfParams::PRODUCTION.t))
                .unwrap()
                .0,
            KdfParams::PRODUCTION
        );
    }

    #[test]
    fn tampered_ciphertext_fails() {
        let key = new_key("pw", P).unwrap();
        let mut sealed = seal(&key, "text");
        *sealed.last_mut().unwrap() ^= 1;
        assert_eq!(
            open("pw", &sealed).unwrap_err(),
            CryptoError::WrongPasswordOrCorrupt
        );
    }

    #[test]
    fn tampered_header_fails() {
        let key = new_key("pw", P).unwrap();
        let mut sealed = seal(&key, "text");
        sealed[20] ^= 1; // a salt byte
        assert_eq!(
            open("pw", &sealed).unwrap_err(),
            CryptoError::WrongPasswordOrCorrupt
        );
        let mut sealed = seal(&key, "text");
        sealed[HEADER_LEN - 1] ^= 1; // a nonce byte (authenticated as AAD and used as nonce)
        assert_eq!(
            open_with_key(&key, &sealed).unwrap_err(),
            CryptoError::WrongPasswordOrCorrupt
        );
    }

    #[test]
    fn truncated_or_bad_magic_is_bad_format() {
        let key = new_key("pw", P).unwrap();
        let sealed = seal(&key, "text");
        assert_eq!(
            open("pw", &sealed[..10]).unwrap_err(),
            CryptoError::BadFormat
        );
        assert_eq!(open("pw", &[]).unwrap_err(), CryptoError::BadFormat);
        let mut bad = sealed.clone();
        bad[0] = b'X';
        assert_eq!(open("pw", &bad).unwrap_err(), CryptoError::BadFormat);
    }

    #[test]
    fn unsupported_version() {
        let key = new_key("pw", P).unwrap();
        let mut sealed = seal(&key, "text");
        sealed[4] = 2;
        assert_eq!(
            open("pw", &sealed).unwrap_err(),
            CryptoError::UnsupportedVersion(2)
        );
    }

    #[test]
    fn rejects_oversized_kdf_params() {
        let key = new_key("pw", P).unwrap();
        let mut sealed = seal(&key, "text");
        sealed[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
        let started = Instant::now();
        assert_eq!(open("pw", &sealed).unwrap_err(), CryptoError::BadFormat);
        assert!(started.elapsed() < Duration::from_millis(100));
        let mut zero_t = seal(&key, "text");
        zero_t[9..13].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(open("pw", &zero_t).unwrap_err(), CryptoError::BadFormat);
    }

    #[test]
    fn each_seal_uses_fresh_nonce() {
        let key = new_key("pw", P).unwrap();
        assert_ne!(seal(&key, "same"), seal(&key, "same"));
    }

    #[test]
    fn open_with_key_after_open() {
        let key = new_key("pw", P).unwrap();
        let (_, opened_key) = open("pw", &seal(&key, "v1")).unwrap();
        let resealed = seal(&opened_key, "v2");
        assert_eq!(open_with_key(&opened_key, &resealed).unwrap(), "v2");
        assert_eq!(open("pw", &resealed).unwrap().0, "v2");
    }

    #[test]
    fn different_keys_have_different_salts() {
        let a = new_key("pw", P).unwrap();
        let b = new_key("pw", P).unwrap();
        assert_ne!(&seal(&a, "")[17..33], &seal(&b, "")[17..33]);
    }

    #[test]
    fn key_debug_hides_secret() {
        let key = new_key("pw", P).unwrap();
        assert_eq!(format!("{key:?}"), "NoteKey(..)");
    }

    #[test]
    #[ignore = "slow: runs Argon2 with production parameters"]
    fn production_params_unlock_under_one_second() {
        let key = new_key("pw", KdfParams::PRODUCTION).unwrap();
        let sealed = seal(&key, "x");
        let started = Instant::now();
        open("pw", &sealed).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
    }
}
