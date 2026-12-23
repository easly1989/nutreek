//! Who has the premium features.

use std::collections::HashMap;

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, Row, params};

use crate::row::{all, exec, first, opt_time, some, stamp, time, value};
use crate::{Result, Write};

#[derive(Clone, Debug)]
pub struct Subscription {
    /// Not revoked; it may have expired.
    pub granted: bool,
    /// "manual", "license" or "payment".
    pub source: String,
    pub license_key: Option<String>,
    pub started_at: Timestamp,
    /// `None` never expires.
    pub expires_at: Option<Timestamp>,
    pub notes: String,
}

impl Subscription {
    pub fn is_active(&self, now: Timestamp) -> bool {
        self.granted && self.expires_at.is_none_or(|t| t > now)
    }
}

fn subscription(r: &Row<'_>) -> rusqlite::Result<(i64, Subscription)> {
    Ok((
        r.get(0)?,
        Subscription {
            granted: r.get(1)?,
            source: r.get(2)?,
            license_key: r.get(3)?,
            started_at: time(r, 4)?,
            expires_at: opt_time(r, 5)?,
            notes: r.get(6)?,
        },
    ))
}

pub fn get(c: &Connection, user: UserId) -> Result<Option<Subscription>> {
    let sql = "SELECT user_id, status = 'active', source, license_key, started_at, expires_at,
                      COALESCE(notes, '') FROM subscriptions WHERE user_id = ?";
    Ok(first(c, sql, [user.get()], subscription)?.map(|(_, s)| s))
}

/// Every subscription by account: for the administrator.
pub fn by_user(c: &Connection) -> Result<HashMap<i64, Subscription>> {
    let sql = "SELECT user_id, status = 'active', source, license_key, started_at, expires_at,
                      COALESCE(notes, '') FROM subscriptions";
    Ok(all(c, sql, [], subscription)?.into_iter().collect())
}

/// Gives the premium features, or gives them again.
pub fn grant(
    tx: &Write<'_>,
    user: UserId,
    source: &str,
    expires_at: Option<Timestamp>,
    license_key: &str,
    notes: &str,
) -> Result<()> {
    exec(
        tx,
        "INSERT INTO subscriptions (user_id, plan, status, source, license_key, expires_at, notes)
         VALUES (?, 'premium', 'active', ?, ?, ?, ?)
         ON CONFLICT (user_id) DO UPDATE SET status = 'active', source = excluded.source,
             license_key = excluded.license_key, expires_at = excluded.expires_at,
             notes = excluded.notes, started_at = CURRENT_TIMESTAMP",
        params![
            user.get(),
            source,
            some(license_key),
            expires_at.map(stamp),
            notes
        ],
    )?;
    Ok(())
}

/// The row stays, as a record.
pub fn revoke(tx: &Write<'_>, user: UserId) -> Result<()> {
    let sql = "UPDATE subscriptions SET status = 'revoked' WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    Ok(())
}

/// Those not revoked, expired ones too.
pub fn count_granted(c: &Connection) -> Result<i64> {
    value(
        c,
        "SELECT count(*) FROM subscriptions WHERE status = 'active'",
        [],
    )
}
