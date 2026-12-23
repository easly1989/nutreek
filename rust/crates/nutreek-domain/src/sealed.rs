//! Secrets kept in the database: the tokens of the store plugins and the keys of the authenticator
//! apps. The envelope of Go (specs/auth.md, section 11): standard base64 of the nonce (12 bytes), the
//! AES-256-GCM text and its tag (16 bytes); the key is the SHA-256 of `NUTREEK_SECRET_KEY`.

use std::fmt;

use aes_gcm::{Aes256Gcm, KeyInit, aead::Aead};
use base64::engine::general_purpose::{GeneralPurpose, PAD, STANDARD};
use base64::{Engine, alphabet};
use sha2::{Digest, Sha256};

/// As lenient as Go, which also skips line ends.
const READER: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    PAD.with_decode_allow_trailing_bits(true),
);

const NONCE: usize = 12;
const MIN_SECRET: usize = 16;

/// Says nothing of the secret or of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealedError {
    ShortSecret,
    /// Not an envelope, changed, or sealed with another key.
    Unreadable,
    /// The key is right, but what it sealed is not UTF-8: Go seals any bytes a form sends.
    NotText,
    TooLong,
}

impl fmt::Display for SealedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ShortSecret => {
                "NUTREEK_SECRET_KEY: at least 16 characters required (e.g. openssl rand -hex 32)"
            }
            Self::Unreadable => "the stored secret is not readable with this key",
            Self::NotText => "the stored secret is not text: enter it again",
            Self::TooLong => "the secret is too long to seal",
        })
    }
}

impl std::error::Error for SealedError {}

#[derive(Clone)]
pub struct SecretBox(Aes256Gcm);

impl fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBox")
    }
}

impl SecretBox {
    pub fn new(secret: &str) -> Result<Self, SealedError> {
        if secret.len() < MIN_SECRET {
            return Err(SealedError::ShortSecret);
        }
        let key: [u8; 32] = Sha256::digest(secret).into();
        Ok(Self(Aes256Gcm::new(&key.into())))
    }

    /// `nonce` must be drawn from the operating system for this call and never used again: two texts
    /// sealed with the same one give both away.
    pub fn seal(&self, text: &str, nonce: [u8; NONCE]) -> Result<String, SealedError> {
        let sealed = self.0.encrypt(&nonce.into(), text.as_bytes());
        let sealed = sealed.map_err(|_| SealedError::TooLong)?;
        Ok(STANDARD.encode([&nonce[..], &sealed].concat()))
    }

    pub fn open(&self, sealed: &str) -> Result<String, SealedError> {
        let open = || {
            let raw = READER.decode(sealed.replace(['\r', '\n'], "")).ok()?;
            let (nonce, text) = raw.split_first_chunk::<NONCE>()?;
            self.0.decrypt(&(*nonce).into(), text).ok()
        };
        String::from_utf8(open().ok_or(SealedError::Unreadable)?).map_err(|_| SealedError::NotText)
    }
}
