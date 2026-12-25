//! The personal tokens of the API. Only their SHA-256 is kept.

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::error::found;
use crate::row::{all, exec, first, hex, opt_time, time, value};
use crate::{Error, Result, What, Write};

#[derive(Clone, Debug)]
pub struct ApiToken {
    pub id: i64,
    pub name: String,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token))
}

/// The most tokens of an account (DV-82). Those over it from before keep working.
pub const MAX: i64 = 20;

/// Makes a token of `random` bytes from the operating system. It is returned here only.
pub fn create(tx: &Write<'_>, user: UserId, name: &str, random: [u8; 32]) -> Result<String> {
    let sql = "SELECT count(*) FROM api_tokens WHERE user_id = ?";
    if value::<i64>(tx, sql, [user.get()])? >= MAX {
        return Err(Error::TooMany(What::ApiToken));
    }
    let token = format!("nutreek_{}", hex(&random));
    let sql = "INSERT INTO api_tokens (user_id, name, token_hash) VALUES (?, ?, ?)";
    exec(tx, sql, params![user.get(), name, hash(&token)])?;
    Ok(token)
}

/// The newest first.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<ApiToken>> {
    let sql = "SELECT id, name, created_at, last_used_at FROM api_tokens
               WHERE user_id = ? ORDER BY created_at DESC, id DESC";
    all(c, sql, [user.get()], |r| {
        Ok(ApiToken {
            id: r.get(0)?,
            name: r.get(1)?,
            created_at: time(r, 2)?,
            last_used_at: opt_time(r, 3)?,
        })
    })
}

pub fn revoke(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM api_tokens WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [id, user.get()])?, What::ApiToken)
}

pub fn revoke_all(tx: &Write<'_>, user: UserId) -> Result<()> {
    exec(tx, "DELETE FROM api_tokens WHERE user_id = ?", [user.get()])?;
    Ok(())
}

/// The account a token acts for.
pub fn authenticate(c: &Connection, token: &str) -> Result<UserId> {
    let sql = "SELECT user_id FROM api_tokens WHERE token_hash = ?";
    let id = first(c, sql, [hash(token)], |r| r.get(0))?;
    id.and_then(UserId::new)
        .ok_or(Error::NotFound(What::ApiToken))
}

/// Records that the token was used. The request goes on when this fails.
pub fn touch(tx: &Write<'_>, token: &str) -> Result<()> {
    let sql = "UPDATE api_tokens SET last_used_at = CURRENT_TIMESTAMP WHERE token_hash = ?";
    exec(tx, sql, [hash(token)])?;
    Ok(())
}
