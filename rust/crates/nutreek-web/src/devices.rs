//! The accounts that signed in with this browser, in a cookie (DV-13). Who knows an email can make
//! its password sign-in wait; the browsers of its owner have a count of their own instead.
//!
//! The cookie has an entry for each account, the last one that signed in first. An entry is a random
//! id, the second it ends, the stamp of the password and a MAC of these and the email, so it is worth
//! nothing for another account or after a change of password. Neither the id nor the stamp, the start
//! of a hash of a salted hash, names the account or helps to guess its password.

use std::iter::once;

use axum::http::HeaderMap;
use axum::http::header::SET_COOKIE;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::Mac as _;
use jiff::Timestamp;
use nutreek_store::users::address;

use crate::session::{Keys, random};
use crate::{App, cookies};

const COOKIE: &str = "nutreek_device";
/// A year.
const SECONDS: u32 = 365 * 24 * 3600;
/// A family shares a browser.
const MOST: usize = 5;

/// The parts of an entry: the id, the end, the stamp and the MAC.
const ID: usize = 16;
const HEAD: usize = ID + 8 + 16;
type Entry = [u8; HEAD + 32];

/// What the browser sent: anybody can have made it up.
pub(crate) struct Devices(Vec<Entry>);

/// An entry we made for the email. Its password may be another one since: compare the stamp.
pub(crate) struct Device {
    pub id: [u8; ID],
    pub stamp: String,
}

fn is_for(keys: &Keys, entry: &Entry, address: &str) -> bool {
    let (head, mac) = entry.split_at(HEAD);
    // In constant time. The head has a fixed size: where the email starts is never in doubt.
    keys.mac("device:", [head, address.as_bytes()].concat())
        .is_some_and(|m| m.verify_slice(mac).is_ok())
}

impl Devices {
    pub fn of(headers: &HeaderMap) -> Self {
        let cookie = cookies::get(headers, COOKIE).unwrap_or_default();
        if cookie.split('.').count() > MOST {
            return Self(Vec::new()); // not one of ours
        }
        let entries = cookie.split('.');
        let entries = entries.filter_map(|e| URL_SAFE_NO_PAD.decode(e).ok()?.try_into().ok());
        Self(entries.collect())
    }

    /// Looks at the cookie alone: whether an account has the email makes no difference here.
    pub fn find(&self, keys: &Keys, email: &str, now: Timestamp) -> Option<Device> {
        let address = address(email);
        let entry = self.0.iter().find(|e| is_for(keys, e, &address))?;
        let (id, rest) = entry.split_first_chunk()?;
        let (end, rest) = rest.split_first_chunk()?;
        let stamp = String::from_utf8(rest[..16].to_vec()).ok()?;
        (i64::from_be_bytes(*end) > now.as_second()).then_some(Device { id: *id, stamp })
    }

    /// The cookie after a sign-in to the account of `email`. `None` without a key (only in dev):
    /// anybody could make one there.
    fn with(&self, keys: &Keys, email: &str, stamp: &str, now: Timestamp) -> Option<String> {
        let address = address(email);
        let id: [u8; ID] = random();
        let end = now.as_second() + i64::from(SECONDS);
        let head = [&id[..], &end.to_be_bytes(), stamp.as_bytes()].concat();
        let mac = keys.mac("device:", [&head, address.as_bytes()].concat())?;
        let new = [&head[..], &mac.finalize().into_bytes()].concat();
        let others = self.0.iter().filter(|e| !is_for(keys, e, &address));
        let entries = once(&new[..]).chain(others.map(|e| &e[..])).take(MOST);
        let entries: Vec<_> = entries.map(|e| URL_SAFE_NO_PAD.encode(e)).collect();
        Some(entries.join("."))
    }

    /// For every answer that gives a session.
    pub fn remember(&self, app: &App, res: &mut Response, email: &str, stamp: &str) {
        if let Some(cookie) = self.with(&app.keys, email, stamp, Timestamp::now()) {
            let cookie = cookies::set(COOKIE, &cookie, SECONDS, app.settings.prod);
            res.headers_mut().append(SET_COOKIE, cookie);
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;

    use super::*;

    const STAMP: &str = "0123456789abcdef";

    fn sent(cookie: &str) -> Devices {
        let mut headers = HeaderMap::new();
        let line = format!("{COOKIE}={cookie}").parse().unwrap();
        headers.insert(axum::http::header::COOKIE, line);
        Devices::of(&headers)
    }

    #[test]
    fn only_our_cookies_count() {
        let keys = Keys::new(Some(&[1; 32]));
        let now = Timestamp::now();
        let year = SignedDuration::from_secs(SECONDS.into());
        let knows = |cookie: &str, email: &str, now| {
            let found = sent(cookie).find(&keys, email, now);
            found.is_some_and(|d| d.stamp == STAMP)
        };
        let make = |before: &str, email: &str| {
            let cookie = sent(before).with(&keys, email, STAMP, now);
            cookie.unwrap()
        };
        let ada = make("", "ada@example.com");
        assert!(knows(&ada, " ADA@example.com ", now));
        assert!(!knows(&ada, "bea@example.com", now));
        let last = now + year - SignedDuration::from_secs(1);
        assert!(knows(&ada, "ada@example.com", last));
        assert!(!knows(&ada, "ada@example.com", now + year));
        for i in 0..ada.len() {
            let mut other = ada.clone().into_bytes();
            other[i] = if other[i] == b'A' { b'E' } else { b'A' };
            let other = String::from_utf8(other).unwrap();
            assert!(!knows(&other, "ada@example.com", now), "character {i}");
        }
        for cookie in ["", ".", "x", &ada[1..], &"A".repeat(ada.len())] {
            assert!(!knows(cookie, "ada@example.com", now), "{cookie}");
        }
        // Our own signature, for another use of the key.
        let mut entry = URL_SAFE_NO_PAD.decode(&ada).unwrap();
        let mac = keys.mac("cookie:", [&entry[..HEAD], b"ada@example.com"].concat());
        entry[HEAD..].copy_from_slice(&mac.unwrap().finalize().into_bytes());
        let entry = URL_SAFE_NO_PAD.encode(entry);
        assert!(!knows(&entry, "ada@example.com", now));

        // Another key, and none.
        for keys in [Keys::new(Some(&[2; 32])), Keys::new(None)] {
            let found = sent(&ada).find(&keys, "ada@example.com", now);
            assert!(found.is_none());
        }
        let made = sent("").with(&Keys::new(None), "ada@example.com", STAMP, now);
        assert!(made.is_none());

        // One entry for each account, and the oldest makes room.
        let mut all = make(&ada, "ada@example.com");
        assert_eq!(all.len(), ada.len());
        for i in 1..5 {
            all = make(&all, &format!("{i}@example.com"));
        }
        assert!(knows(&all, "ada@example.com", now));
        let big = format!("{all}.{ada}");
        assert!(!knows(&big, "ada@example.com", now));
        let all = make(&all, "5@example.com");
        assert!(!knows(&all, "ada@example.com", now));
        assert!((1..=5).all(|i| knows(&all, &format!("{i}@example.com"), now)));
    }
}
