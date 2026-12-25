//! Who is signed in, in which browser. The rows of the Go app, in `sessions`, are not read (DV-10).
//! A row is named by a hash of its token: the file gives nobody a way in.
//!
//! `user_id` refers to `users` without a foreign key, which Go's deletion of an account would trip
//! on. So [`crate::users::delete`] deletes the sessions, and after a return to Go and back a row may
//! be left of an account that is gone or has another password: whoever reads one checks its stamp.

use jiff::{SignedDuration, Timestamp};
use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};

use crate::row::{exec, first};
use crate::{Result, Write};

/// From the sign-in, whatever happens.
const LIFETIME: SignedDuration = SignedDuration::from_hours(30 * 24);
/// From the last use.
const IDLE: SignedDuration = SignedDuration::from_hours(7 * 24);
/// The last use is written down at most this often (DV-68).
const REFRESH: SignedDuration = SignedDuration::from_mins(5);

pub struct Session {
    /// `None` when nobody is signed in yet, as between the two steps of a sign-in.
    pub user: Option<UserId>,
    /// `nutreek_domain::password::stamp` of the password the session started with.
    pub stamp: String,
    deadline: i64,
    expires: i64,
}

impl Session {
    /// Whether [`refresh`] is due.
    pub fn is_stale(&self, now: Timestamp) -> bool {
        expiry(self.deadline, now) - self.expires >= REFRESH.as_secs()
    }
}

/// The end of a session used `now`, in Unix seconds. It is valid before that second.
fn expiry(deadline: i64, now: Timestamp) -> i64 {
    deadline.min((now + IDLE).as_second())
}

pub fn get(c: &Connection, hash: &str, now: Timestamp) -> Result<Option<Session>> {
    let sql = "SELECT user_id, password_stamp, deadline, expires_at FROM user_sessions
               WHERE token_hash = ? AND expires_at > ?";
    first(c, sql, params![hash, now.as_second()], |r| {
        Ok(Session {
            user: r.get::<_, Option<i64>>(0)?.and_then(UserId::new),
            stamp: r.get(1)?,
            deadline: r.get(2)?,
            expires: r.get(3)?,
        })
    })
}

/// Starts the session `hash` of an account and gives the seconds it lasts. The one the browser had,
/// `old`, ends: a token known before the sign-in is worth nothing after it. Its data goes on in the
/// new one, but not that of another account (DV-75).
pub fn sign_in(
    tx: &Write<'_>,
    old: Option<&str>,
    hash: &str,
    user: UserId,
    stamp: &str,
    now: Timestamp,
) -> Result<i64> {
    let sql = "DELETE FROM user_sessions WHERE token_hash = ?
               RETURNING iif(expires_at > ? AND ifnull(user_id, ?3) = ?3, data, '{}')";
    let found = params![old, now.as_second(), user.get()];
    let data: Option<String> = first(tx, sql, found, |r| r.get(0))?;
    let deadline = (now + LIFETIME).as_second();
    let expires = expiry(deadline, now);
    let sql = "INSERT INTO user_sessions (token_hash, user_id, password_stamp, deadline, expires_at, data)
               VALUES (?, ?, ?, ?, ?, ?)";
    let data = data.as_deref().unwrap_or("{}");
    exec(
        tx,
        sql,
        params![hash, user.get(), stamp, deadline, expires, data],
    )?;
    Ok(expires - now.as_second())
}

/// Counts a use and gives the seconds the session has left; `None` when it ended meanwhile.
pub fn refresh(tx: &Write<'_>, hash: &str, now: Timestamp) -> Result<Option<i64>> {
    let sql = "UPDATE user_sessions SET expires_at = min(deadline, ?)
               WHERE token_hash = ? AND expires_at > ? RETURNING expires_at";
    let (idle, now) = ((now + IDLE).as_second(), now.as_second());
    let end: Option<i64> = first(tx, sql, params![idle, hash, now], |r| r.get(0))?;
    Ok(end.map(|end| end - now))
}

/// The session goes on after its account changed the password; the others end with the old stamp.
pub fn restamp(tx: &Write<'_>, hash: &str, user: UserId, stamp: &str) -> Result<()> {
    let sql = "UPDATE user_sessions SET password_stamp = ? WHERE token_hash = ? AND user_id = ?";
    exec(tx, sql, params![stamp, hash, user.get()])?;
    Ok(())
}

/// Keeps `value` in a session under `key`, a plain word.
pub fn put(tx: &Write<'_>, hash: &str, key: &str, value: &str) -> Result<()> {
    let sql = "UPDATE user_sessions SET data = json_set(data, '$.' || ?, ?) WHERE token_hash = ?";
    exec(tx, sql, [key, value, hash])?;
    Ok(())
}

/// What [`put`] kept, which is gone afterwards.
pub fn take(tx: &Write<'_>, hash: &str, key: &str) -> Result<Option<String>> {
    let sql = "SELECT json_extract(data, '$.' || ?) FROM user_sessions WHERE token_hash = ?";
    let value: Option<String> = first(tx, sql, [key, hash], |r| r.get(0))?.flatten();
    if value.is_some() {
        let sql =
            "UPDATE user_sessions SET data = json_remove(data, '$.' || ?) WHERE token_hash = ?";
        exec(tx, sql, [key, hash])?;
    }
    Ok(value)
}

pub fn delete(tx: &Write<'_>, hash: &str) -> Result<()> {
    let sql = "DELETE FROM user_sessions WHERE token_hash = ?";
    exec(tx, sql, [hash])?;
    Ok(())
}

pub fn delete_expired(tx: &Write<'_>, now: Timestamp) -> Result<usize> {
    let sql = "DELETE FROM user_sessions WHERE expires_at <= ?";
    exec(tx, sql, [now.as_second()])
}
