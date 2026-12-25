//! Wrong passwords in a row (DV-13), for an email or for a browser that signed in before. They
//! survive a restart.

use jiff::{SignedDuration, Timestamp};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::row::{exec, first, hex};
use crate::users::address;
use crate::{Result, Write};

/// Tries before the first wait.
const FREE: i64 = 10;
/// After that long without a try they are forgotten: anybody can add rows here.
const FORGET: SignedDuration = SignedDuration::from_hours(24);

/// The seconds to wait after `failures`: a minute after the tenth, then twice as much each time, up
/// to a quarter of an hour. Each wait ends by itself, but who knows the email can start the next one
/// with a wrong password every time, and so keep its password sign-in closed for the browsers that
/// never signed in to the account: a risk the owner accepted (DV-13).
fn wait(failures: i64) -> i64 {
    match failures - FREE {
        ..0 => 0,
        over => (60 << over.min(4)).min(15 * 60),
    }
}

/// What tries are counted for.
pub struct Counter(String);

impl Counter {
    /// Whether an account has it or not: that must not show. Only a hash is kept: people type a
    /// password there too.
    pub fn email(email: &str) -> Self {
        Self(hex(&Sha256::digest(address(email))))
    }

    /// One account in one browser, by the random id in its cookie. No email has such a key.
    pub fn device(id: &[u8]) -> Self {
        Self(format!("device:{}", hex(id)))
    }
}

/// Whether a password may be tried now. It counts as a wrong one until [`clear`], so that
/// many tries at once cannot pass the limit together. A try that is refused does not count.
pub fn begin(tx: &Write<'_>, counter: &Counter, now: Timestamp) -> Result<bool> {
    let sql = "SELECT failures, last_at FROM login_failures WHERE counter = ? AND last_at > ?";
    let since = (now - FORGET).as_second();
    let row: Option<(i64, i64)> = first(tx, sql, params![counter.0, since], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    let (failures, last) = row.unwrap_or_default();
    // Not before `last` either: a clock that was put back must not make anybody wait.
    if (last..last + wait(failures)).contains(&now.as_second()) {
        return Ok(false);
    }
    let sql = "INSERT OR REPLACE INTO login_failures (counter, failures, last_at) VALUES (?, ?, ?)";
    exec(tx, sql, params![counter.0, failures + 1, now.as_second()])?;
    Ok(true)
}

/// The right password was given, or a new one was set.
pub fn clear(tx: &Write<'_>, counter: &Counter) -> Result<()> {
    let sql = "DELETE FROM login_failures WHERE counter = ?";
    exec(tx, sql, [&counter.0])?;
    Ok(())
}

pub fn delete_old(tx: &Write<'_>, now: Timestamp) -> Result<usize> {
    let sql = "DELETE FROM login_failures WHERE last_at <= ?";
    exec(tx, sql, [(now - FORGET).as_second()])
}

/// How many are counted now.
pub fn count(c: &Connection, counter: &Counter) -> Result<i64> {
    let sql = "SELECT failures FROM login_failures WHERE counter = ?";
    Ok(first(c, sql, [&counter.0], |r| r.get(0))?.unwrap_or(0))
}

#[test]
fn the_wait_doubles_up_to_a_quarter_of_an_hour() {
    let waits = [0, 9, 10, 11, 12, 13, 14, 15, 1000].map(wait);
    assert_eq!(waits, [0, 0, 60, 120, 240, 480, 900, 900, 900]);
}
