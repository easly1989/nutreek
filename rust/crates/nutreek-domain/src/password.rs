//! Passwords, hashed as Go does (specs/auth.md): bcrypt, cost 12, `$2a$`, so that an account made
//! here signs in on the Go app and the reverse. Each call takes a good part of a second: never on an
//! async worker.

use bcrypt::Version;
use sha2::{Digest, Sha256};

const COST: u32 = 12;

/// The hash of no account, for an email that nobody has: the answer must take as long as for one
/// that somebody has (DV-02). Of random bytes that were not kept.
pub const NOBODY: &str = "$2a$12$otxKqS/8RfRrTi/pdIVrm.eEuqV71UW6Uf44rXN9j9PsV/d.neyFK";

/// Limits in bytes: bcrypt reads no more than 72.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadLength {
    Short,
    Long,
}

/// What a new password must be.
pub fn check(password: &str) -> Result<(), BadLength> {
    match password.len() {
        0..8 => Err(BadLength::Short),
        8..=72 => Ok(()),
        _ => Err(BadLength::Long),
    }
}

/// `salt` must be drawn from the operating system for this call. The password was checked with
/// [`check`]: of a longer one only the start would count.
pub fn hash(password: &str, salt: [u8; 16]) -> String {
    let parts = bcrypt::hash_with_salt(password, COST, salt).expect("a cost bcrypt takes");
    parts.format_for_version(Version::TwoA)
}

/// The stored text is not a hash of bcrypt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAHash;

/// Whether `password` is the one of `hash`, of any cost, `$2a$` or `$2b$`. Of one that is too long
/// the first 72 bytes count, as in Go.
pub fn verify(password: &str, hash: &str) -> Result<bool, NotAHash> {
    bcrypt::verify(password, hash).map_err(|_| NotAHash)
}

/// Kept in a session: another one means that the password was changed since the sign-in.
pub fn stamp(hash: &str) -> String {
    let digest = Sha256::digest(hash);
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn lengths_are_in_bytes() {
    for (password, want) in [
        ("1234567".to_owned(), Err(BadLength::Short)),
        ("12345678".to_owned(), Ok(())),
        ("àààà".to_owned(), Ok(())),
        ("a".repeat(72), Ok(())),
        ("à".repeat(36) + "a", Err(BadLength::Long)),
    ] {
        assert_eq!(check(&password), want, "{password}");
    }
}
