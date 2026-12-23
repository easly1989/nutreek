//! What belongs to the installation: its settings and the features it offers.

use rusqlite::{Connection, params};

use crate::row::{all, exec, first};
use crate::{Result, Write};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    pub key: String,
    pub name: String,
    pub description: String,
    pub is_premium: bool,
    pub enabled: bool,
}

/// `None` when it was never set.
pub fn setting(c: &Connection, key: &str) -> Result<Option<String>> {
    let sql = "SELECT value FROM instance_settings WHERE key = ?";
    first(c, sql, [key], |r| r.get(0))
}

pub fn set_setting(tx: &Write<'_>, key: &str, value: &str) -> Result<()> {
    let sql = "INSERT INTO instance_settings (key, value) VALUES (?, ?)
               ON CONFLICT (key) DO UPDATE SET value = excluded.value";
    exec(tx, sql, [key, value])?;
    Ok(())
}

pub fn features(c: &Connection) -> Result<Vec<Feature>> {
    let sql = "SELECT key, name, COALESCE(description, ''), is_premium, enabled
               FROM features ORDER BY sort_order, key";
    all(c, sql, [], |r| {
        Ok(Feature {
            key: r.get(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            is_premium: r.get(3)?,
            enabled: r.get(4)?,
        })
    })
}

pub fn set_feature_enabled(tx: &Write<'_>, key: &str, on: bool) -> Result<()> {
    let sql = "UPDATE features SET enabled = ? WHERE key = ?";
    exec(tx, sql, params![on, key])?;
    Ok(())
}

pub fn set_feature_premium(tx: &Write<'_>, key: &str, on: bool) -> Result<()> {
    let sql = "UPDATE features SET is_premium = ? WHERE key = ?";
    exec(tx, sql, params![on, key])?;
    Ok(())
}
