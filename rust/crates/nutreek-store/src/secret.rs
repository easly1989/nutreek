//! The check of `NUTREEK_SECRET_KEY` at start. The Go app starts with any key and fails later, for
//! each user; here a key that is missing or wrong stops the start (09, section 7.2).

use nutreek_domain::sealed::{SealedError, SecretBox};
use rusqlite::{Connection, OptionalExtension, params};

use crate::pool::Options;
use crate::{Error, Result};

/// What Go seals. A store built in the app holds no token.
const SEALED: &str = "SELECT totp_secret FROM user_2fa WHERE totp_secret <> ''
    UNION ALL SELECT token_sealed FROM store_plugins
    WHERE token_sealed <> '' AND base_url NOT LIKE 'builtin://%'";

fn opens(key: &SecretBox, sealed: &str) -> bool {
    !matches!(key.open(sealed), Err(SealedError::Unreadable))
}

/// The first start with a key seals a value of its own in `secret_check`; the next ones open it,
/// which still tells the key apart when nothing else is sealed any more.
pub(crate) fn check(conn: &Connection, options: &Options) -> Result<()> {
    let refuse = |why: &str| Err(Error::Refused(why.into()));
    let mut stmt = conn.prepare(SEALED)?;
    let stored = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let stored = stored.collect::<rusqlite::Result<Vec<_>>>()?;
    let allow = options.allow_unreadable_sealed;
    let Some(key) = &options.secret else {
        if stored.is_empty() || allow {
            return Ok(());
        }
        return refuse("the database holds sealed secrets: set NUTREEK_SECRET_KEY");
    };
    let sql = "SELECT sealed FROM secret_check WHERE id = 1";
    let own: Option<String> = conn.query_row(sql, [], |r| r.get(0)).optional()?;
    let right = match &own {
        Some(own) => opens(key, own),
        None => stored.is_empty() || stored.iter().any(|s| opens(key, s)),
    };
    if !right && !allow {
        return refuse("NUTREEK_SECRET_KEY is not the key of this database");
    }
    if own.is_none() || !right {
        let nonce = conn.query_row("SELECT randomblob(12)", [], |r| r.get(0))?;
        let sealed = key.seal("nutreek", nonce);
        let sealed = sealed.map_err(|e| Error::Refused(e.to_string()))?;
        let sql = "INSERT OR REPLACE INTO secret_check (id, sealed) VALUES (1, ?)";
        conn.execute(sql, params![sealed])?;
    }
    Ok(())
}
