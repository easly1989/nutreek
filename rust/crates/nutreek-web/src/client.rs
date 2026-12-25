//! Who sends a request: the address behind the trusted proxies, and how often it may try.

use std::collections::HashMap;
use std::hash::Hash;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

use crate::log::{Level, log};

/// The reverse proxies whose `X-Forwarded-For` and `X-Forwarded-Proto` are believed
/// (`NUTREEK_TRUSTED_PROXIES`). By default only the loopback address: a proxy on the same host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proxies(Option<Vec<(IpAddr, u32)>>);

impl Proxies {
    /// Addresses and ranges between commas, or `none`. A range that holds every address is refused.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut list = Vec::new();
        let mut none = false;
        for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            if part.eq_ignore_ascii_case("none") {
                none = true;
            } else if part.contains('/') {
                list.push(range(part)?);
            } else {
                let ip: IpAddr = part
                    .parse()
                    .map_err(|_| format!("{part:?} is not an address"))?;
                let ip = ip.to_canonical();
                list.push((ip, bits(ip)));
            }
        }
        if none && !list.is_empty() {
            return Err("\"none\" cannot be mixed with addresses".into());
        }
        Ok(Self(Some(list)))
    }

    pub(crate) fn trusts(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        match &self.0 {
            None => ip.is_loopback(),
            Some(list) => list.iter().any(|&(net, len)| match (net, ip) {
                (IpAddr::V4(net), IpAddr::V4(ip)) => {
                    (net.to_bits() ^ ip.to_bits()) >> (32 - len) == 0
                }
                (IpAddr::V6(net), IpAddr::V6(ip)) => {
                    (net.to_bits() ^ ip.to_bits()) >> (128 - len) == 0
                }
                _ => false,
            }),
        }
    }
}

/// For the summary in the log.
impl std::fmt::Display for Proxies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            None => f.write_str("loopback"),
            Some(list) if list.is_empty() => f.write_str("none"),
            Some(list) => {
                let list: Vec<_> = list.iter().map(|(ip, len)| format!("{ip}/{len}")).collect();
                f.write_str(&list.join(","))
            }
        }
    }
}

fn bits(ip: IpAddr) -> u32 {
    if ip.is_ipv4() { 32 } else { 128 }
}

/// The length is at least 1.
fn range(part: &str) -> Result<(IpAddr, u32), String> {
    let bad = || format!("{part:?} is not a range");
    let (ip, len) = part.split_once('/').ok_or_else(bad)?;
    let ip: IpAddr = ip.parse().map_err(|_| bad())?;
    if !len.bytes().all(|b| b.is_ascii_digit()) || (len.len() > 1 && len.starts_with('0')) {
        return Err(bad());
    }
    let mut len: u32 = len.parse().map_err(|_| bad())?;
    if len > bits(ip) {
        return Err(bad());
    }
    let plain = ip.to_canonical();
    if plain.is_ipv4() && ip.is_ipv6() {
        // ::ffff:10.0.0.0/104 is 10.0.0.0/8
        len = len
            .checked_sub(96)
            .ok_or_else(|| format!("{part:?} is too wide"))?;
    }
    if len == 0 {
        return Err(format!("{part:?} would believe every address"));
    }
    Ok((plain, len))
}

/// Set on every request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub ip: IpAddr,
    /// The browser speaks HTTPS to a trusted proxy (DV-40). This server itself has no TLS.
    pub https: bool,
}

impl Client {
    /// `peer` is the other end of the connection. The chain of `X-Forwarded-For` is read from the
    /// right: the first address that is not a proxy was written by our last proxy, so the client
    /// cannot forge it. An entry that is not an address stops the walk. When every address is a
    /// proxy, the first one counts.
    pub(crate) fn new(peer: IpAddr, headers: &HeaderMap, proxies: &Proxies) -> Self {
        let peer = peer.to_canonical();
        if !proxies.trusts(peer) {
            if headers.contains_key("x-forwarded-for") {
                warn_unlisted(peer);
            }
            let https = false;
            return Self { ip: peer, https };
        }
        let https = headers
            .get("x-forwarded-proto")
            .is_some_and(|v| v == "https");
        let mut ip = peer;
        let chain = headers.get_all("x-forwarded-for").iter().rev();
        let chain = chain.flat_map(|v| v.to_str().unwrap_or("?").rsplit(','));
        for part in chain {
            let Ok(part) = part.trim().parse::<IpAddr>() else {
                ip = peer;
                break;
            };
            ip = part.to_canonical();
            if !proxies.trusts(ip) {
                break;
            }
        }
        Self { ip, https }
    }
}

/// An address of this machine or of a private network: maybe a proxy that is not listed.
pub(crate) fn is_local(ip: IpAddr) -> bool {
    ip.is_loopback()
        || match ip {
            IpAddr::V4(ip) => ip.is_private(),
            IpAddr::V6(ip) => ip.is_unique_local(),
        }
}

/// What counts as one client. An IPv6 network owns a /64: a limit must not start again for each of
/// its addresses.
pub(crate) fn network(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() >> 64 << 64)),
        ip => ip,
    }
}

fn warn_unlisted(peer: IpAddr) {
    static ONCE: Once = Once::new();
    if is_local(peer) {
        ONCE.call_once(|| {
            log(
                Level::Warn,
                "X-Forwarded-For arrived from a private address that is not in \
                 NUTREEK_TRUSTED_PROXIES: it is ignored, so every visitor behind it counts as that \
                 address. If this is your reverse proxy, list it in NUTREEK_TRUSTED_PROXIES (and \
                 give its container a fixed address)",
                &[("peer", peer.to_string().into())],
            );
        });
    }
}

/// At most `max` requests of an address, or of another key, in a window, which starts with its first
/// one.
pub(crate) struct Limiter<K = IpAddr> {
    max: u32,
    window: Duration,
    seen: Mutex<Seen<K>>,
}

struct Seen<K> {
    pruned: Instant,
    by_key: HashMap<K, (u32, Instant)>,
}

impl Limiter {
    pub fn allow(&self, ip: IpAddr, now: Instant) -> bool {
        self.count(network(ip), now)
    }
}

impl<K: Eq + Hash> Limiter<K> {
    pub fn new(max: u32, window: Duration) -> Self {
        let seen = Mutex::new(Seen {
            pruned: Instant::now(),
            by_key: HashMap::new(),
        });
        Self { max, window, seen }
    }

    pub fn count(&self, key: K, now: Instant) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let old = |first: Instant| now.duration_since(first) > self.window;
        if now.duration_since(seen.pruned) >= self.window {
            seen.by_key.retain(|_, (_, first)| !old(*first));
            seen.pruned = now;
        }
        let (count, first) = seen.by_key.entry(key).or_insert((0, now));
        if old(*first) {
            (*count, *first) = (0, now);
        }
        *count += 1;
        *count <= self.max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_proxies() {
        let list = |raw| Proxies::parse(raw).map(|p| p.to_string());
        for (raw, want) in [
            (
                "10.0.0.5, 172.18.0.0/16,,fd00::/8",
                "10.0.0.5/32,172.18.0.0/16,fd00::/8",
            ),
            ("::ffff:10.0.0.0/104", "10.0.0.0/8"),
            ("::ffff:10.0.0.5", "10.0.0.5/32"),
            ("None", "none"),
        ] {
            assert_eq!(list(raw).as_deref(), Ok(want), "{raw}");
        }
        for (raw, why) in [
            ("0.0.0.0/0", "every address"),
            ("::/0", "every address"),
            ("::ffff:0:0/95", "too wide"),
            ("none,10.0.0.1", "mixed"),
            ("10.0.0.0/33", "not a range"),
            ("10.0.0.0/+8", "not a range"),
            ("10.0.0.0/08", "not a range"),
            ("10.0.0.0/", "not a range"),
            ("proxy", "not an address"),
        ] {
            assert!(list(raw).unwrap_err().contains(why), "{raw}");
        }
        assert_eq!(Proxies::default().to_string(), "loopback");
    }

    #[test]
    fn the_address_behind_the_proxies() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let listed = Proxies::parse("10.0.0.0/24").unwrap();
        let nobody = Proxies::parse("none").unwrap();
        for (proxies, peer, chain, want, https) in [
            // no proxy: the headers are the client's own words
            (
                &Proxies::default(),
                "203.0.113.9",
                &["1.1.1.1"][..],
                "203.0.113.9",
                false,
            ),
            (&nobody, "127.0.0.1", &["1.1.1.1"], "127.0.0.1", false),
            (&listed, "127.0.0.1", &["1.1.1.1"], "127.0.0.1", false),
            (
                &Proxies::default(),
                "::ffff:127.0.0.1",
                &["198.51.100.1"],
                "198.51.100.1",
                true,
            ),
            // forged on the left
            (
                &listed,
                "10.0.0.2",
                &["1.1.1.1, 198.51.100.1, 10.0.0.3"],
                "198.51.100.1",
                true,
            ),
            (
                &listed,
                "10.0.0.2",
                &["1.1.1.1", "198.51.100.1"],
                "198.51.100.1",
                true,
            ),
            (
                &listed,
                "10.0.0.2",
                &["198.51.100.1, unknown"],
                "10.0.0.2",
                true,
            ),
            (&listed, "10.0.0.2", &["198.51.100.1:80"], "10.0.0.2", true),
            (
                &listed,
                "10.0.0.2",
                &["10.0.0.9,10.0.0.8"],
                "10.0.0.9",
                true,
            ),
            (&listed, "10.0.0.2", &[], "10.0.0.2", true),
        ] {
            let mut headers = HeaderMap::new();
            headers.append("x-forwarded-proto", "https".parse().unwrap());
            for v in chain {
                headers.append("x-forwarded-for", v.parse().unwrap());
            }
            let got = Client::new(ip(peer), &headers, proxies);
            let ip = ip(want);
            assert_eq!(got, Client { ip, https }, "{peer} {chain:?}");
        }
    }

    #[test]
    fn a_fixed_window_for_each_address() {
        let minute = Duration::from_secs(60);
        let limiter = Limiter::new(2, minute);
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let start = Instant::now();
        let ask = |a: &str, after: Duration| limiter.allow(ip(a), start + after);
        assert!(ask("2001:db8::1", Duration::ZERO) && ask("2001:db8::2", minute / 2));
        assert!(!ask("2001:db8::3", minute), "the same /64");
        assert!(ask("2001:db8:0:1::1", minute));
        assert!(ask("2001:db8::1", minute + Duration::from_millis(1)));
        assert!(ask("192.0.2.1", minute * 4));
        assert_eq!(limiter.seen.lock().unwrap().by_key.len(), 1);
    }
}
