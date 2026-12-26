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
/// Of a session of nobody, whatever happens: anybody can have one made (DV-99).
const OPEN: SignedDuration = SignedDuration::from_mins(10);
/// What it must still last to be used again: a ceremony of a passkey.
const CEREMONY: SignedDuration = SignedDuration::from_mins(5);
/// From the right password to the right code.
const SECOND_STEP: SignedDuration = SignedDuration::from_mins(10);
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

/// Whether the session `hash` of `user` still stands and the password is the one with
/// `password_hash`: what a request was let in for may be gone by the time it acts.
pub fn still_in(
    c: &Connection,
    hash: &str,
    user: UserId,
    password_hash: &str,
    now: Timestamp,
) -> Result<bool> {
    let sql = "SELECT 1 FROM user_sessions s JOIN users u ON u.id = s.user_id
               WHERE s.token_hash = ? AND s.expires_at > ? AND u.id = ? AND u.password_hash = ?";
    let of = params![hash, now.as_second(), user.get(), password_hash];
    Ok(first(c, sql, of, |_| Ok(()))?.is_some())
}

/// Starts the session `hash` of an account and gives the seconds it lasts. The one the browser had,
/// `old`, ends: a token known before the sign-in is worth nothing after it. Its data goes on in the
/// new one, but not that of another account (DV-75), a second step that waits for its code (DV-84),
/// the link for a new password that was opened in it (DV-71) nor a sign-in begun with the provider (DV-118).
/// A change of the password does the same (DV-79).
pub fn sign_in(
    tx: &Write<'_>,
    old: Option<&str>,
    hash: &str,
    user: UserId,
    stamp: &str,
    now: Timestamp,
) -> Result<i64> {
    start(tx, old, hash, Some(user), stamp, now, LIFETIME)
}

/// Gives the session `old` of an account the token `hash` and the seconds it still lasts. Nobody proved
/// anything, so its end stays where the sign-in put it. What [`sign_in`] leaves behind does not go on here
/// either. `None`: it had ended.
pub fn rotate(tx: &Write<'_>, old: &str, hash: &str, now: Timestamp) -> Result<Option<i64>> {
    let sql = "UPDATE user_sessions SET token_hash = ?, expires_at = min(deadline, ?),
                   data = json_remove(data, '$.second_step', '$.reset', '$.sso')
               WHERE token_hash = ? AND expires_at > ? RETURNING expires_at";
    let (idle, now) = ((now + IDLE).as_second(), now.as_second());
    let end: Option<i64> = first(tx, sql, params![hash, idle, old, now], |r| r.get(0))?;
    Ok(end.map(|end| end - now))
}

/// Starts the short session `hash` of nobody, for a visitor with something to [`put`] in it, and gives the
/// seconds it lasts. `None`: `old` goes on, as it is of somebody or lasts long enough.
pub fn open(tx: &Write<'_>, old: Option<&str>, hash: &str, now: Timestamp) -> Result<Option<i64>> {
    if let Some(old) = old
        && let Some(session) = get(tx, old, now)?
        && (session.user.is_some() || session.expires >= (now + CEREMONY).as_second())
    {
        return Ok(None);
    }
    start(tx, old, hash, None, "", now, OPEN).map(Some)
}

/// Starts the session `hash` of nobody yet, where `user`, whose password with `stamp` was right, has
/// to give a code: see [`second_step`]. The old one ends as in [`sign_in`], whoever it was of.
pub fn ask_second_step(
    tx: &Write<'_>,
    old: Option<&str>,
    hash: &str,
    user: UserId,
    stamp: &str,
    now: Timestamp,
) -> Result<i64> {
    let seconds = start(tx, old, hash, None, "", now, LIFETIME)?;
    let sql = "UPDATE user_sessions SET data = json_set(data, '$.second_step',
                   json_object('user', ?, 'stamp', ?, 'at', ?)) WHERE token_hash = ?";
    exec(tx, sql, params![user.get(), stamp, now.as_second(), hash])?;
    Ok(seconds)
}

/// Who has to give a code in the session `hash`, and the stamp of the password they gave. `None` also
/// when they took too long. [`crate::two_factor::waiting`] checks the two.
pub(crate) fn second_step(
    c: &Connection,
    hash: &str,
    now: Timestamp,
) -> Result<Option<(UserId, String)>> {
    let sql = "SELECT data ->> '$.second_step.user', data ->> '$.second_step.stamp'
               FROM user_sessions WHERE token_hash = ? AND expires_at > ? AND user_id IS NULL
                   AND data ->> '$.second_step.at' >= ?";
    let since = (now - SECOND_STEP).as_second();
    let found = first(c, sql, params![hash, now.as_second(), since], |r| {
        Ok((r.get::<_, i64>(0)?, r.get(1)?))
    })?;
    Ok(found.and_then(|(user, stamp)| Some((UserId::new(user)?, stamp))))
}

fn start(
    tx: &Write<'_>,
    old: Option<&str>,
    hash: &str,
    user: Option<UserId>,
    stamp: &str,
    now: Timestamp,
    lifetime: SignedDuration,
) -> Result<i64> {
    let user = user.map(UserId::get);
    let sql = "DELETE FROM user_sessions WHERE token_hash = ?
               RETURNING iif(expires_at > ? AND (user_id IS NULL OR user_id = ?),
                             json_remove(data, '$.second_step', '$.reset', '$.sso'), '{}')";
    let found = params![old, now.as_second(), user];
    let data: Option<String> = first(tx, sql, found, |r| r.get(0))?;
    let deadline = (now + lifetime).as_second();
    let expires = expiry(deadline, now);
    let sql = "INSERT INTO user_sessions (token_hash, user_id, password_stamp, deadline, expires_at, data)
               VALUES (?, ?, ?, ?, ?, ?)";
    let data = data.as_deref().unwrap_or("{}");
    exec(tx, sql, params![hash, user, stamp, deadline, expires, data])?;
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

/// Keeps `value` in a session under `key`: a plain word, or two with a dot for a part of another value.
pub fn put(tx: &Write<'_>, hash: &str, key: &str, value: &str) -> Result<()> {
    let sql = "UPDATE user_sessions SET data = json_set(data, '$.' || ?, ?) WHERE token_hash = ?";
    exec(tx, sql, [key, value, hash])?;
    Ok(())
}

/// What [`put`] kept.
pub fn peek(c: &Connection, hash: &str, key: &str) -> Result<Option<String>> {
    let sql = "SELECT json_extract(data, '$.' || ?) FROM user_sessions WHERE token_hash = ?";
    Ok(first(c, sql, [key, hash], |r| r.get(0))?.flatten())
}

/// The same, which is gone afterwards.
pub fn take(tx: &Write<'_>, hash: &str, key: &str) -> Result<Option<String>> {
    let value = peek(tx, hash, key)?;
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

/// Ends the trip to the sign-in provider that took the place of the session `old`, and says whether there
/// was one: `nutreek-web` keeps that hash with the trip, and when it was asked for. One asked for after
/// `begun` stays, and does not count. So a session has one trip after it at most: another one would
/// outlive a sign-in, which ends only the session of its browser.
pub fn end_trip_after(tx: &Write<'_>, old: &str, begun: i64) -> Result<bool> {
    let sql = "DELETE FROM user_sessions
               WHERE user_id IS NULL AND data ->> '$.sso' ->> '$.Trip.after' = ?
                   AND data ->> '$.sso' ->> '$.Trip.begun' <= ?";
    Ok(exec(tx, sql, params![old, begun])? > 0)
}

/// Ends every session of an account but `hash`.
pub fn delete_others(tx: &Write<'_>, user: UserId, hash: &str) -> Result<()> {
    let sql = "DELETE FROM user_sessions WHERE user_id = ? AND token_hash <> ?";
    exec(tx, sql, params![user.get(), hash])?;
    Ok(())
}

pub fn delete_expired(tx: &Write<'_>, now: Timestamp) -> Result<usize> {
    let sql = "DELETE FROM user_sessions WHERE expires_at <= ?";
    exec(tx, sql, [now.as_second()])
}
