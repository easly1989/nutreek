//! The identities at the sign-in providers (OIDC) that open an account.

use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};

use crate::row::{exec, first};
use crate::{Error, Result, What, Write};

pub fn user(c: &Connection, issuer: &str, subject: &str) -> Result<UserId> {
    let sql = "SELECT user_id FROM user_identities WHERE issuer = ? AND subject = ?";
    let id = first(c, sql, [issuer, subject], |r| r.get(0))?;
    id.and_then(UserId::new)
        .ok_or(Error::NotFound(What::Identity))
}

/// An identity opens one account, and an account has one identity for each provider: `Taken` for a
/// second one. With [`crate::users::create`] in the same write, a refused identity leaves no account.
pub fn link(tx: &Write<'_>, user: UserId, issuer: &str, subject: &str) -> Result<()> {
    let sql = "INSERT INTO user_identities (user_id, issuer, subject) VALUES (?, ?, ?)";
    exec(tx, sql, params![user.get(), issuer, subject]).map_err(|e| e.taken(What::Identity))?;
    Ok(())
}

pub fn unlink_all(tx: &Write<'_>, user: UserId) -> Result<()> {
    let sql = "DELETE FROM user_identities WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    Ok(())
}
