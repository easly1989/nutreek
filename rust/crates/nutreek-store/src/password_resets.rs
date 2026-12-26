//! The links to choose a new password. Only the hash of their token is kept.

use jiff::{SignedDuration, Timestamp};
use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};

use crate::row::{exec, first};
use crate::{Error, Result, What, Write};

/// Keeps the link of an account instead of the one it had, and forgets the expired ones. A link
/// younger than `gap` stays and the call is `TooSoon`: asking again and again cannot keep a link from
/// working. `expires_at` is always the same time after the request.
pub fn create(
    tx: &Write<'_>,
    user: UserId,
    token_hash: &str,
    now: Timestamp,
    expires_at: Timestamp,
    gap: SignedDuration,
) -> Result<()> {
    let sql = "SELECT 1 FROM password_resets WHERE user_id = ? AND expires_at > ?";
    let recent = (expires_at - gap).as_second();
    if first(tx, sql, [user.get(), recent], |_| Ok(()))?.is_some() {
        return Err(Error::TooSoon);
    }
    let sql = "DELETE FROM password_resets WHERE user_id = ? OR expires_at < ?";
    exec(tx, sql, [user.get(), now.as_second()])?;
    let sql = "INSERT INTO password_resets (user_id, token_hash, expires_at) VALUES (?, ?, ?)";
    exec(
        tx,
        sql,
        params![user.get(), token_hash, expires_at.as_second()],
    )?;
    Ok(())
}

/// The link of an account works no more.
pub(crate) fn void(tx: &Write<'_>, user: UserId) -> Result<()> {
    let sql = "DELETE FROM password_resets WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    Ok(())
}

/// Whether a link still works. It stays usable.
pub fn is_valid(c: &Connection, token_hash: &str, now: Timestamp) -> Result<bool> {
    let sql = "SELECT 1 FROM password_resets WHERE token_hash = ? AND expires_at > ?";
    let found = first(c, sql, params![token_hash, now.as_second()], |_| Ok(()))?;
    Ok(found.is_some())
}

/// Uses a link up: a second time it is not found.
pub fn consume(tx: &Write<'_>, token_hash: &str, now: Timestamp) -> Result<UserId> {
    let sql =
        "DELETE FROM password_resets WHERE token_hash = ? AND expires_at > ? RETURNING user_id";
    let id = first(tx, sql, params![token_hash, now.as_second()], |r| r.get(0))?;
    id.and_then(UserId::new).ok_or(Error::NotFound(What::Reset))
}
