//! The features of the installation, and who has the premium ones.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::{SignedDuration, Timestamp};
use nutreek_domain::id::UserId;
use nutreek_domain::premium::{self, Unreadable, has_feature};
use rusqlite::{Connection, params};

use crate::row::{all, exec};
use crate::{Db, Result, Write, subscriptions};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    pub key: String,
    pub name: String,
    pub description: String,
    pub is_premium: bool,
    pub enabled: bool,
}

pub fn list(c: &Connection) -> Result<Vec<Feature>> {
    let sql = "SELECT key, name, COALESCE(description, ''), is_premium, enabled FROM features
               ORDER BY sort_order, key";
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

/// Turns a feature on or off for everybody. Call [`Gate::forget`] once it is saved.
pub fn set_enabled(tx: &Write<'_>, key: &str, enabled: bool) -> Result<()> {
    let sql = "UPDATE features SET enabled = ? WHERE key = ?";
    exec(tx, sql, params![enabled, key])?;
    Ok(())
}

/// Call [`Gate::forget`] once it is saved.
pub fn set_premium(tx: &Write<'_>, key: &str, premium: bool) -> Result<()> {
    let sql = "UPDATE features SET is_premium = ? WHERE key = ?";
    exec(tx, sql, params![premium, key])?;
    Ok(())
}

type Known = Arc<HashMap<String, premium::Feature>>;

/// Says who has a feature. One for the whole server: it keeps the list of the features for a minute.
pub struct Gate {
    /// `NUTREEK_PREMIUM_ENABLED`: without it everybody has everything.
    premium_enabled: bool,
    known: Mutex<Option<(Timestamp, Known)>>,
}

const KEPT: SignedDuration = SignedDuration::from_secs(60);

impl Gate {
    pub fn new(premium_enabled: bool) -> Self {
        Self {
            premium_enabled,
            known: Mutex::new(None),
        }
    }

    /// The administrator changed a feature: the list is read again.
    pub fn forget(&self) {
        *self.known.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Only a list that was read is kept.
    fn known(&self, c: &Connection, now: Timestamp) -> Result<Known> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, features)) = &*known
            && (*at..*at + KEPT).contains(&now)
        {
            return Ok(Arc::clone(features));
        }
        let features = list(c)?.into_iter().map(|f| {
            let feature = premium::Feature {
                enabled: f.enabled,
                premium: f.is_premium,
            };
            (f.key, feature)
        });
        let features = Arc::new(features.collect());
        *known = Some((now, Arc::clone(&features)));
        Ok(features)
    }

    /// Whether `user`, `None` for a visitor, has the feature. No when the database does not say
    /// (OQ-19). For code that has a connection already; the rest calls [`Self::allows`].
    pub fn has(
        &self,
        c: &Connection,
        user: Option<UserId>,
        is_owner: bool,
        key: &str,
        now: Timestamp,
    ) -> bool {
        // These need no database, and go on without it.
        if !self.premium_enabled || is_owner {
            return true;
        }
        let known = self.known(c, now).map_err(|_| Unreadable);
        let feature = known.map(|features| features.get(key).copied());
        let active = user.map(|user| {
            let subscription = subscriptions::get(c, user).map_err(|_| Unreadable)?;
            Ok(subscription.is_some_and(|s| s.is_active(now)))
        });
        has_feature(true, false, feature, active)
    }

    /// [`Self::has`] from async code. No, too, when no connection is free.
    pub async fn allows(
        self: &Arc<Self>,
        db: &Db,
        user: Option<UserId>,
        is_owner: bool,
        key: &str,
        now: Timestamp,
    ) -> bool {
        if !self.premium_enabled || is_owner {
            return true;
        }
        let (gate, key) = (Arc::clone(self), key.to_owned());
        db.read(move |c| Ok(gate.has(c, user, is_owner, &key, now)))
            .await
            .unwrap_or(false)
    }
}
