//! The second step of the sign-in: codes of an app, codes by email, recovery codes.

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use nutreek_domain::password;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::row::{all, exec, first, hex, value};
use crate::users::{self, User};
use crate::{Error, Result, What, Write, sessions};

/// Wrong codes in a row that lock the step, and for how many seconds.
const MAX_FAILURES: i64 = 5;
const LOCK_SECONDS: i64 = 300;
/// Seconds between two codes by email.
const EMAIL_CODE_EVERY: i64 = 60;

/// Times are Unix seconds, 0 for never. The default is an account that set nothing.
#[derive(Clone, Default)]
pub struct State {
    /// Sealed (`nutreek_domain::sealed`).
    pub totp_secret: String,
    pub totp_on: bool,
    /// The time step of the last code used.
    pub last_step: i64,
    pub email_on: bool,
    pub email_code_salt: String,
    pub email_code_hash: String,
    pub email_code_expires: i64,
    pub email_code_sent: i64,
    pub failed: i64,
    pub locked_until: i64,
}

impl State {
    pub fn is_on(&self) -> bool {
        self.totp_on || self.email_on
    }

    pub fn is_locked(&self, now: Timestamp) -> bool {
        self.locked_until > now.as_second()
    }

    /// A code went by email less than a minute ago, whatever became of it.
    pub fn was_just_mailed(&self, now: Timestamp) -> bool {
        now.as_second() - self.email_code_sent < EMAIL_CODE_EVERY
    }

    /// The same, and it still works: no other goes yet.
    pub fn has_new_email_code(&self, now: Timestamp) -> bool {
        self.was_just_mailed(now) && self.email_code_expires > now.as_second()
    }

    /// Before the step locks.
    pub fn tries_left(&self) -> i64 {
        (MAX_FAILURES - self.failed).max(0)
    }
}

/// What is kept of an email or recovery code.
pub fn hash_code(salt: &str, code: &str) -> String {
    hex(&Sha256::digest(format!("{salt}:{code}")))
}

/// Compares two hashes in a time that does not say where they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

pub fn get(c: &Connection, user: UserId) -> Result<State> {
    let sql = "SELECT totp_secret, totp_on, last_step, email_on, email_code_salt, email_code_hash,
                      email_code_expires, email_code_sent, failed, locked_until
               FROM user_2fa WHERE user_id = ?";
    let state = first(c, sql, [user.get()], |r| {
        Ok(State {
            totp_secret: r.get(0)?,
            totp_on: r.get(1)?,
            last_step: r.get(2)?,
            email_on: r.get(3)?,
            email_code_salt: r.get(4)?,
            email_code_hash: r.get(5)?,
            email_code_expires: r.get(6)?,
            email_code_sent: r.get(7)?,
            failed: r.get(8)?,
            locked_until: r.get(9)?,
        })
    })?;
    Ok(state.unwrap_or_default())
}

/// Who has to give a code in the session `hash` before they are in. `None` when nobody does: they took
/// too long, or since the password the account is gone, has another one or asks for no code any more.
pub fn waiting(c: &Connection, hash: &str, now: Timestamp) -> Result<Option<(User, State)>> {
    let Some((id, stamp)) = sessions::second_step(c, hash, now)? else {
        return Ok(None);
    };
    let user = match users::get(c, id) {
        Err(Error::NotFound(What::User)) => return Ok(None),
        user => user?,
    };
    let state = get(c, id)?;
    let still = password::stamp(&user.password_hash) == stamp && state.is_on();
    Ok(still.then_some((user, state)))
}

/// Updates the row of the account, made when it is missing.
fn set(tx: &Write<'_>, user: UserId, sql: &str, params: impl rusqlite::Params) -> Result<usize> {
    let make = "INSERT OR IGNORE INTO user_2fa (user_id) VALUES (?)";
    exec(tx, make, [user.get()])?;
    exec(tx, sql, params)
}

/// Keeps the sealed secret of an app that is not confirmed yet.
pub fn set_pending_totp(tx: &Write<'_>, user: UserId, sealed: &str) -> Result<()> {
    let sql = "UPDATE user_2fa SET totp_secret = ?, totp_on = 0, last_step = 0 WHERE user_id = ?";
    set(tx, user, sql, params![sealed, user.get()])?;
    Ok(())
}

/// Turns the app on; `step` is of the code that confirmed it.
pub fn enable_totp(tx: &Write<'_>, user: UserId, step: i64) -> Result<()> {
    let sql = "UPDATE user_2fa SET totp_on = 1, last_step = ?, failed = 0, locked_until = 0
               WHERE user_id = ? AND totp_secret != ''";
    exec(tx, sql, [step, user.get()])?;
    Ok(())
}

pub fn disable_totp(tx: &Write<'_>, user: UserId) -> Result<()> {
    let sql = "UPDATE user_2fa SET totp_secret = '', totp_on = 0, last_step = 0 WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    Ok(())
}

/// Uses up the code of a time step; false when it, or a later one, was used before.
pub fn use_step(tx: &Write<'_>, user: UserId, step: i64) -> Result<bool> {
    let sql = "UPDATE user_2fa SET last_step = ?1 WHERE user_id = ?2 AND last_step < ?1";
    Ok(exec(tx, sql, [step, user.get()])? == 1)
}

pub fn set_email_on(tx: &Write<'_>, user: UserId, on: bool) -> Result<()> {
    let sql = "UPDATE user_2fa SET email_on = ?, email_code_hash = '', email_code_salt = '',
                   email_code_expires = 0 WHERE user_id = ?";
    set(tx, user, sql, params![on, user.get()])?;
    Ok(())
}

/// Keeps the hash of a code sent by email.
pub fn store_email_code(
    tx: &Write<'_>,
    user: UserId,
    salt: &str,
    code: &str,
    expires_at: Timestamp,
    sent_at: Timestamp,
) -> Result<()> {
    let sql =
        "UPDATE user_2fa SET email_code_salt = ?, email_code_hash = ?, email_code_expires = ?,
                   email_code_sent = ? WHERE user_id = ?";
    let hash = hash_code(salt, code);
    let (expires_at, sent_at) = (expires_at.as_second(), sent_at.as_second());
    set(
        tx,
        user,
        sql,
        params![salt, hash, expires_at, sent_at, user.get()],
    )?;
    Ok(())
}

/// The mail with the code of `salt` failed: another one may go at once. The code itself stays, as the mail
/// may arrive all the same.
pub fn email_code_failed(tx: &Write<'_>, user: UserId, salt: &str) -> Result<()> {
    let sql = "UPDATE user_2fa SET email_code_sent = 0 WHERE user_id = ? AND email_code_salt = ?";
    exec(tx, sql, params![user.get(), salt])?;
    Ok(())
}

/// Uses up the code sent by email; false when it is wrong, used or expired.
pub fn use_email_code(tx: &Write<'_>, user: UserId, code: &str, now: Timestamp) -> Result<bool> {
    let s = get(tx, user)?;
    if s.email_code_hash.is_empty()
        || s.email_code_expires <= now.as_second()
        || !same(&hash_code(&s.email_code_salt, code), &s.email_code_hash)
    {
        return Ok(false);
    }
    let sql =
        "UPDATE user_2fa SET email_code_hash = '', email_code_salt = '', email_code_expires = 0
               WHERE user_id = ?";
    Ok(exec(tx, sql, [user.get()])? == 1)
}

/// Takes one try before the code is looked at; false while the step is locked. The try that reaches
/// the limit locks it. A lock that ended starts the count again.
pub fn reserve(tx: &Write<'_>, user: UserId, now: Timestamp) -> Result<bool> {
    let sql = "UPDATE user_2fa SET
                   failed = CASE WHEN locked_until > 0 THEN 1 ELSE failed + 1 END,
                   locked_until = CASE WHEN locked_until = 0 AND failed + 1 >= ?2 THEN ?3 ELSE 0 END
               WHERE user_id = ?4 AND locked_until <= ?1";
    let now = now.as_second();
    let params = [now, MAX_FAILURES, now + LOCK_SECONDS, user.get()];
    Ok(set(tx, user, sql, params)? == 1)
}

/// After a right code.
pub fn reset_failures(tx: &Write<'_>, user: UserId) -> Result<()> {
    let sql = "UPDATE user_2fa SET failed = 0, locked_until = 0 WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    Ok(())
}

/// Forgets the second step, recovery codes included.
pub fn clear(tx: &Write<'_>, user: UserId) -> Result<()> {
    exec(tx, "DELETE FROM user_2fa WHERE user_id = ?", [user.get()])?;
    replace_recovery_codes(tx, user, &[])
}

/// Keeps new recovery codes instead of the old: pairs of a random salt and the code.
pub fn replace_recovery_codes(
    tx: &Write<'_>,
    user: UserId,
    codes: &[(String, String)],
) -> Result<()> {
    exec(
        tx,
        "DELETE FROM recovery_codes WHERE user_id = ?",
        [user.get()],
    )?;
    let sql = "INSERT INTO recovery_codes (user_id, salt, hash) VALUES (?, ?, ?)";
    for (salt, code) in codes {
        exec(tx, sql, params![user.get(), salt, hash_code(salt, code)])?;
    }
    Ok(())
}

pub fn recovery_codes_left(c: &Connection, user: UserId) -> Result<i64> {
    let sql = "SELECT COUNT(*) FROM recovery_codes WHERE user_id = ? AND used_at IS NULL";
    value(c, sql, [user.get()])
}

/// Uses up a recovery code. All those left are compared: the time does not say which one matched.
pub fn use_recovery_code(tx: &Write<'_>, user: UserId, code: &str, now: Timestamp) -> Result<bool> {
    let sql = "SELECT id, salt, hash FROM recovery_codes WHERE user_id = ? AND used_at IS NULL";
    let left: Vec<(i64, String, String)> = all(tx, sql, [user.get()], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    let mut hit = None;
    for (id, salt, hash) in left {
        if same(&hash_code(&salt, code), &hash) {
            hit = Some(id);
        }
    }
    let Some(id) = hit else { return Ok(false) };
    let sql = "UPDATE recovery_codes SET used_at = ? WHERE id = ?";
    Ok(exec(tx, sql, [now.as_second(), id])? == 1)
}
