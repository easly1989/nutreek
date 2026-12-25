//! The passkeys (WebAuthn credentials) of the accounts.

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{all, exec, first};
use crate::{Error, Result, What, Write};

/// For each account.
pub const MAX_PASSKEYS: i64 = 10;

#[derive(Clone)]
pub struct Passkey {
    pub id: i64,
    pub user_id: i64,
    /// The same for all the passkeys of an account.
    pub user_handle: Vec<u8>,
    pub credential_id: Vec<u8>,
    pub name: String,
    /// The JSON of go-webauthn's `Credential`.
    pub credential: String,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
    pub sign_count: u32,
}

fn passkey(r: &Row<'_>) -> rusqlite::Result<Passkey> {
    let seconds = |i: usize, s: i64| {
        Timestamp::from_second(s).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(i, s))
    };
    Ok(Passkey {
        id: r.get(0)?,
        user_id: r.get(1)?,
        user_handle: r.get(2)?,
        credential_id: r.get(3)?,
        name: r.get(4)?,
        credential: r.get(5)?,
        created_at: seconds(6, r.get(6)?)?,
        last_used_at: r
            .get::<_, Option<i64>>(7)?
            .map(|s| seconds(7, s))
            .transpose()?,
        sign_count: r.get(8)?,
    })
}

/// The oldest first.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<Passkey>> {
    let sql =
        "SELECT id, user_id, user_handle, credential_id, name, credential, created_at, last_used_at,
                      sign_count
               FROM passkeys WHERE user_id = ? ORDER BY id";
    all(c, sql, [user.get()], passkey)
}

/// The passkey of a sign-in, which comes before the account is known.
pub fn by_credential_id(c: &Connection, credential_id: &[u8]) -> Result<Passkey> {
    let sql =
        "SELECT id, user_id, user_handle, credential_id, name, credential, created_at, last_used_at,
                      sign_count
               FROM passkeys WHERE credential_id = ?";
    first(c, sql, [credential_id], passkey)?.ok_or(Error::NotFound(What::Passkey))
}

/// A passkey to add.
pub struct New<'a> {
    pub user_handle: &'a [u8],
    pub credential_id: &'a [u8],
    pub name: &'a str,
    pub credential: &'a str,
    pub sign_count: u32,
}

pub fn add(tx: &Write<'_>, user: UserId, new: &New<'_>, now: Timestamp) -> Result<()> {
    let sql = "SELECT COUNT(*), COALESCE(MAX(user_handle), x'') FROM passkeys WHERE user_id = ?";
    let row = first(tx, sql, [user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (count, handle): (i64, Vec<u8>) = row.unwrap_or_default();
    if count >= MAX_PASSKEYS {
        return Err(Error::Invalid("passkey: the account has too many"));
    }
    if count > 0 && handle != new.user_handle {
        return Err(Error::Invalid("passkey: another user handle"));
    }
    exec(
        tx,
        "INSERT INTO passkeys (user_id, user_handle, credential_id, name, credential, sign_count, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![
            user.get(),
            new.user_handle,
            new.credential_id,
            new.name,
            new.credential,
            new.sign_count,
            now.as_second()
        ],
    )
    .map_err(|e| e.taken(What::Passkey))?;
    Ok(())
}

/// Records a sign-in. It is false when the count of the authenticator did not go forward: a sign-in
/// at the same time, or a copy of the key. One that keeps no count always sends 0.
pub fn touch(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    credential: &str,
    sign_count: u32,
    now: Timestamp,
) -> Result<bool> {
    let sql =
        "UPDATE passkeys SET credential = ?1, last_used_at = ?2, sign_count = MAX(sign_count, ?3)
               WHERE id = ?4 AND user_id = ?5 AND (?3 = 0 OR sign_count < ?3)";
    let params = params![credential, now.as_second(), sign_count, id, user.get()];
    Ok(exec(tx, sql, params)? == 1)
}

pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM passkeys WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [id, user.get()])?, What::Passkey)
}

pub fn delete_all(tx: &Write<'_>, user: UserId) -> Result<()> {
    exec(tx, "DELETE FROM passkeys WHERE user_id = ?", [user.get()])?;
    Ok(())
}
