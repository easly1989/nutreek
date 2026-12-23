//! The reminders, the devices that get them, the quiet hours and what was sent.

use std::collections::HashSet;

use jiff::tz::TimeZone;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::meal_times::valid_times;
use crate::row::{all, exec, first, lower, value};
use crate::{Error, Result, What, Write};

/// For each account: the server sends to each of them.
pub const MAX_DEVICES: i64 = 10;

/// Those but `Custom` are built in: each user has one of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Water,
    Gym,
    Meals,
    Custom,
}

impl Kind {
    fn text(self) -> &'static str {
        match self {
            Self::Water => "water",
            Self::Gym => "gym",
            Self::Meals => "meals",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    /// 0 for one to add.
    pub id: i64,
    pub user_id: i64,
    pub kind: Kind,
    pub title: String,
    pub enabled: bool,
    /// "HH:MM": the first time for water, the time of the gym or of a custom one.
    pub start: String,
    /// "HH:MM": the last time for water.
    pub end: String,
    /// The minutes between two reminders of water.
    pub every_min: i64,
    /// Bit 0 is Monday, bit 6 Sunday.
    pub days: i64,
    /// The minutes before the time (gym, meals).
    pub lead_min: i64,
    /// Water: not when the goal is reached or some was logged lately.
    pub skip_done: bool,
}

/// A device: what the push service gave it, as text.
#[derive(Clone, PartialEq, Eq)]
pub struct Device {
    pub id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub quiet_on: bool,
    pub quiet_from: String,
    pub quiet_to: String,
    /// The IANA name from the browser; empty until a device is added.
    pub time_zone: String,
}

macro_rules! select {
    ($where:literal) => {
        concat!(
            "SELECT id, user_id, kind, title, enabled, start_time, end_time, every_min, days, lead_min, skip_done
             FROM reminders WHERE ",
            $where,
            " ORDER BY CASE kind WHEN 'water' THEN 0 WHEN 'gym' THEN 1 WHEN 'meals' THEN 2 ELSE 3 END,
                       start_time, id"
        )
    };
}

fn reminder(r: &Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder {
        id: r.get(0)?,
        user_id: r.get(1)?,
        kind: match r.get_ref(2)?.as_str()? {
            "water" => Kind::Water,
            "gym" => Kind::Gym,
            "meals" => Kind::Meals,
            // The CHECK of the table lets no other in.
            _ => Kind::Custom,
        },
        title: r.get(3)?,
        enabled: r.get(4)?,
        start: r.get(5)?,
        end: r.get(6)?,
        every_min: r.get(7)?,
        days: r.get(8)?,
        lead_min: r.get(9)?,
        skip_done: r.get(10)?,
    })
}

/// The reminders of a user, the built-in ones first; those are made, off, when they are missing.
pub fn reminders(tx: &Write<'_>, user: UserId) -> Result<Vec<Reminder>> {
    let sql = "INSERT OR IGNORE INTO reminders (user_id, kind, start_time, days, lead_min, skip_done) VALUES
               (?1, 'water', '08:00', 127, 0, 1), (?1, 'gym', '18:30', 21, 30, 0), (?1, 'meals', '', 127, 10, 0)";
    exec(tx, sql, [user.get()])?;
    all(tx, select!("user_id = ?"), [user.get()], reminder)
}

/// The reminders that are on of every user with a device: for the task that sends them.
pub fn enabled(c: &Connection) -> Result<Vec<Reminder>> {
    let sql = select!("enabled = 1 AND user_id IN (SELECT user_id FROM push_subscriptions)");
    all(c, sql, [], reminder)
}

fn is_valid(r: &Reminder) -> bool {
    let times = |end| valid_times(&r.start, end).is_ok();
    let common = times("")
        && (1..=127).contains(&r.days)
        && (0..=240).contains(&r.lead_min)
        && r.title.trim().chars().count() <= 200;
    common
        && match r.kind {
            Kind::Water => times(&r.end) && (30..=720).contains(&r.every_min),
            Kind::Custom => !r.title.trim().is_empty(),
            Kind::Gym | Kind::Meals => true,
        }
}

/// Saves a reminder: a built-in one by its kind, a custom one by its id.
pub fn save(tx: &Write<'_>, user: UserId, r: &Reminder) -> Result<()> {
    if !is_valid(r) {
        return Err(Error::Invalid("reminder"));
    }
    let title = r.title.trim();
    if r.kind == Kind::Custom {
        if r.id == 0 {
            let sql = "INSERT INTO reminders (user_id, kind, title, enabled, start_time, days)
                       VALUES (?, 'custom', ?, ?, ?, ?)";
            exec(
                tx,
                sql,
                params![user.get(), title, r.enabled, r.start, r.days],
            )?;
            return Ok(());
        }
        let sql = "UPDATE reminders SET title = ?, enabled = ?, start_time = ?, days = ?
                   WHERE id = ? AND user_id = ? AND kind = 'custom'";
        let params = params![title, r.enabled, r.start, r.days, r.id, user.get()];
        return found(exec(tx, sql, params)?, What::Reminder);
    }
    reminders(tx, user)?;
    let sql = "UPDATE reminders SET enabled = ?, start_time = ?, end_time = COALESCE(NULLIF(?, ''), '20:00'),
                   every_min = COALESCE(NULLIF(?, 0), 120), days = ?, lead_min = ?, skip_done = ?
               WHERE user_id = ? AND kind = ?";
    let params = params![
        r.enabled,
        r.start,
        r.end,
        r.every_min,
        r.days,
        r.lead_min,
        r.skip_done,
        user.get(),
        r.kind.text()
    ];
    exec(tx, sql, params)?;
    Ok(())
}

/// Deletes a custom reminder.
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM reminders WHERE id = ? AND user_id = ? AND kind = 'custom'";
    found(exec(tx, sql, [id, user.get()])?, What::Reminder)
}

pub fn settings(c: &Connection, user: UserId) -> Result<Settings> {
    let sql = "SELECT quiet_on, quiet_from, quiet_to, time_zone FROM notification_settings WHERE user_id = ?";
    let saved = first(c, sql, [user.get()], |r| {
        Ok(Settings {
            quiet_on: r.get(0)?,
            quiet_from: r.get(1)?,
            quiet_to: r.get(2)?,
            time_zone: r.get(3)?,
        })
    })?;
    Ok(saved.unwrap_or_else(|| Settings {
        quiet_on: true,
        quiet_from: "22:00".into(),
        quiet_to: "07:00".into(),
        time_zone: String::new(),
    }))
}

/// Two "HH:MM": the first can be later than the second.
pub fn save_quiet(tx: &Write<'_>, user: UserId, on: bool, from: &str, to: &str) -> Result<()> {
    valid_times(from, "")?;
    valid_times(to, "")?;
    let sql = "INSERT INTO notification_settings (user_id, quiet_on, quiet_from, quiet_to) VALUES (?, ?, ?, ?)
               ON CONFLICT (user_id) DO UPDATE SET quiet_on = excluded.quiet_on,
                   quiet_from = excluded.quiet_from, quiet_to = excluded.quiet_to";
    exec(tx, sql, params![user.get(), on, from, to])?;
    Ok(())
}

/// Saves the IANA name of the browser's time zone.
pub fn set_time_zone(tx: &Write<'_>, user: UserId, name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 || TimeZone::get(name).is_err() {
        return Err(Error::Invalid("time zone"));
    }
    let sql = "INSERT INTO notification_settings (user_id, time_zone) VALUES (?, ?)
               ON CONFLICT (user_id) DO UPDATE SET time_zone = excluded.time_zone";
    exec(tx, sql, params![user.get(), name])?;
    Ok(())
}

/// The names, in lower case, of the meals without a reminder.
pub fn muted_meals(c: &Connection, user: UserId) -> Result<HashSet<String>> {
    let sql = "SELECT name FROM notification_meal_mutes WHERE user_id = ?";
    let names: Vec<String> = all(c, sql, [user.get()], |r| r.get(0))?;
    Ok(names.iter().map(|n| lower(n)).collect())
}

/// Replaces the names of the meals without a reminder. Empty and too long ones are left out.
pub fn set_muted_meals(tx: &Write<'_>, user: UserId, names: &[&str]) -> Result<()> {
    let sql = "DELETE FROM notification_meal_mutes WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    let sql = "INSERT OR IGNORE INTO notification_meal_mutes (user_id, name) VALUES (?, ?)";
    for name in names.iter().map(|n| n.trim()) {
        if (1..=200).contains(&name.chars().count()) {
            exec(tx, sql, params![user.get(), name])?;
        }
    }
    Ok(())
}

/// An https address with a host and no credentials. The sender also refuses private addresses, when it
/// connects.
fn is_endpoint(url: &str) -> bool {
    let Some(rest) = url
        .get(8..)
        .filter(|_| url[..8].eq_ignore_ascii_case("https://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    url.len() <= 2000
        && !host.is_empty()
        && !host.starts_with(':')
        && !host.contains(['@', '\\'])
        && !url.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// Adds a device. One that comes back gets its new keys, and goes to the user who signed in on it.
pub fn add_device(
    tx: &Write<'_>,
    user: UserId,
    endpoint: &str,
    p256dh: &str,
    auth: &str,
    user_agent: &str,
) -> Result<()> {
    if p256dh.is_empty() || auth.is_empty() || !is_endpoint(endpoint) {
        return Err(Error::Invalid("device"));
    }
    let sql = "SELECT COUNT(*) FROM push_subscriptions WHERE user_id = ? AND endpoint <> ?";
    let others: i64 = value(tx, sql, params![user.get(), endpoint])?;
    if others >= MAX_DEVICES {
        return Err(Error::Invalid("device: the account has too many"));
    }
    let user_agent = &user_agent[..user_agent.floor_char_boundary(300)];
    let sql = "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, user_agent) VALUES (?, ?, ?, ?, ?)
               ON CONFLICT (endpoint) DO UPDATE SET user_id = excluded.user_id, p256dh = excluded.p256dh,
                   auth = excluded.auth, user_agent = excluded.user_agent";
    exec(
        tx,
        sql,
        params![user.get(), endpoint, p256dh, auth, user_agent],
    )?;
    Ok(())
}

pub fn devices(c: &Connection, user: UserId) -> Result<Vec<Device>> {
    let sql =
        "SELECT id, endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = ? ORDER BY id";
    all(c, sql, [user.get()], |r| {
        Ok(Device {
            id: r.get(0)?,
            endpoint: r.get(1)?,
            p256dh: r.get(2)?,
            auth: r.get(3)?,
        })
    })
}

/// Also for a device the push service says is gone.
pub fn delete_device(tx: &Write<'_>, user: UserId, endpoint: &str) -> Result<()> {
    let sql = "DELETE FROM push_subscriptions WHERE user_id = ? AND endpoint = ?";
    exec(tx, sql, params![user.get(), endpoint])?;
    Ok(())
}

/// Records that `key` is sent; false when it was before, so that a reminder goes out once.
pub fn mark_sent(tx: &Write<'_>, user: UserId, key: &str) -> Result<bool> {
    let sql = "INSERT OR IGNORE INTO notification_log (user_id, key) VALUES (?, ?)";
    Ok(exec(tx, sql, params![user.get(), key])? == 1)
}

/// Forgets what was sent more than two days ago.
pub fn forget_old_sent(tx: &Write<'_>) -> Result<()> {
    let sql = "DELETE FROM notification_log WHERE sent_at < datetime('now', '-2 days')";
    exec(tx, sql, [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_endpoint;

    #[test]
    fn a_device_has_a_public_looking_https_address() {
        for ok in [
            "https://push.example/send/abc",
            "HTTPS://push.example:8443?x=1",
            "https://[2001:db8::1]/x",
        ] {
            assert!(is_endpoint(ok), "{ok}");
        }
        let long = format!("https://push.example/{}", "a".repeat(2000));
        for bad in [
            "",
            "http://push.example/",
            "https://",
            "https:///x",
            "https://:443/x",
            "https://user:pass@push.example/",
            "https://push.example/a b",
            "https://èèèè",
            &long,
        ] {
            assert_eq!(is_endpoint(bad), bad == "https://èèèè", "{bad}");
        }
    }
}
