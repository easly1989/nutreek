//! The check of `NUTREEK_SECRET_KEY` at start. The Go app starts with any key and fails later, for
//! each user; here a key that is missing or wrong stops the start (09, section 7.2).

use nutreek_domain::sealed::{SealedError, SecretBox};
use rusqlite::{Connection, OptionalExtension, params};

use crate::migrate::table_exists;
use crate::pool::Options;
use crate::{Error, Result};

/// What Go seals. A store built in the app holds no token.
const SEALED: &str = "SELECT totp_secret FROM user_2fa WHERE totp_secret <> ''
    UNION ALL SELECT token_sealed FROM store_plugins
    WHERE token_sealed <> '' AND base_url NOT LIKE 'builtin://%'";

const OVERRIDE: &str = "or start with --allow-unreadable-sealed: the authenticator apps and stores \
                        that stay closed have to be set up again";

fn opens(key: &SecretBox, sealed: &str) -> bool {
    !matches!(key.open(sealed), Err(SealedError::Unreadable))
}

/// Refuses a key that is missing or not the one of the database. Reads only, so that a first
/// start that is refused leaves the file of the Go app as it was. Gives whether `secret_check` has
/// to be written, and how many sealed secrets stay closed.
///
/// A key is the right one when it opens the value of an earlier start, or every sealed secret:
/// the first start wants them all, and putting the right key back after a wrong one was let in
/// works.
pub(crate) fn verify(conn: &Connection, options: &Options) -> Result<(bool, usize)> {
    let mut stmt = conn.prepare(SEALED)?;
    let stored = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let stored = stored.collect::<rusqlite::Result<Vec<_>>>()?;
    let allow = options.allow_unreadable_sealed;
    let Some(key) = &options.secret else {
        if stored.is_empty() || allow {
            return Ok((false, stored.len()));
        }
        return Err(Error::Refused(format!(
            "the database holds sealed secrets: set NUTREEK_SECRET_KEY, {OVERRIDE}"
        )));
    };
    let own: Option<String> = if table_exists(conn, "secret_check")? {
        let sql = "SELECT sealed FROM secret_check WHERE id = 1";
        conn.query_row(sql, [], |r| r.get(0)).optional()?
    } else {
        None
    };
    let closed = stored.iter().filter(|s| !opens(key, s)).count();
    let own_opens = own.as_deref().is_some_and(|own| opens(key, own));
    let all_open = closed == 0 && (own.is_none() || !stored.is_empty());
    if !own_opens && !all_open && !allow {
        return Err(Error::Refused(format!(
            "NUTREEK_SECRET_KEY is not the key of this database: of {} sealed secrets, {closed} \
             stay closed. Set the right key, {OVERRIDE}",
            stored.len()
        )));
    }
    Ok((!own_opens, closed))
}

/// [`verify`], and the first start with a key seals a value of its own in `secret_check`: the next
/// ones open it, which still tells the key apart when nothing else is sealed any more. Gives how
/// many sealed secrets stay closed.
pub(crate) fn check(conn: &Connection, options: &Options) -> Result<usize> {
    let (write, closed) = verify(conn, options)?;
    if let Some(key) = options.secret.as_ref().filter(|_| write) {
        let nonce = conn.query_row("SELECT randomblob(12)", [], |r| r.get(0))?;
        let sealed = key.seal("nutreek", nonce);
        let sealed = sealed.map_err(|e| Error::Refused(e.to_string()))?;
        let sql = "INSERT OR REPLACE INTO secret_check (id, sealed) VALUES (1, ?)";
        conn.execute(sql, params![sealed])?;
    }
    Ok(closed)
}
