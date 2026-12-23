//! The part of Go's `net/url` that decides whether an address is accepted: an `http` or `https` one
//! with a host.

use std::net::Ipv6Addr;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Url<'a> {
    pub https: bool,
    /// With its port. `None` when it is empty.
    pub host: Option<&'a str>,
    pub has_user: bool,
    path: &'a str,
    /// After the `?`: `Some("")` for an address that ends with it.
    pub query: Option<&'a str>,
    pub fragment: &'a str,
}

impl<'a> Url<'a> {
    /// `None` where Go has an error, or for another scheme.
    pub fn parse(raw: &'a str) -> Option<Self> {
        let (before, fragment) = raw.split_once('#').unwrap_or((raw, ""));
        if before.bytes().any(|b| b.is_ascii_control()) {
            return None;
        }
        let (scheme, rest) = before.split_once(':')?;
        let https = scheme.eq_ignore_ascii_case("https");
        if !https && !scheme.eq_ignore_ascii_case("http") {
            return None;
        }
        let (rest, query) = match rest.split_once('?') {
            Some((rest, query)) => (rest, Some(query)),
            None => (rest, None),
        };
        let (authority, path) = match rest.strip_prefix("//") {
            Some(rest) => rest.split_at(rest.find('/').unwrap_or(rest.len())),
            None => ("", rest),
        };
        let (user, host) = match authority.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, authority),
        };
        if !valid_host(host) || !valid_escapes(path) || !valid_escapes(fragment) {
            return None;
        }
        Some(Self {
            https,
            host: Some(host).filter(|h| !h.is_empty()),
            has_user: user.is_some(),
            path,
            query,
            fragment,
        })
    }

    /// What follows the host, as Go writes it back.
    pub fn path_and_rest(&self) -> String {
        let mut out = escaped(self.path, b"");
        if let Some(query) = self.query {
            out = out + "?" + query;
        }
        if !self.fragment.is_empty() {
            out = out + "#" + &escaped(self.fragment, b"?!()*");
        }
        out
    }

    pub fn path_is_under(&self, prefix: &str) -> bool {
        unescaped(self.path).starts_with(prefix.as_bytes())
    }
}

/// As it was, unless it has a character that must be escaped. `also` are characters that a path
/// escapes and this part does not.
fn escaped(part: &str, also: &[u8]) -> String {
    let plain =
        |b: &u8| b.is_ascii_alphanumeric() || b"-_.~$&+,/:;=@".contains(b) || also.contains(b);
    // Go leaves these alone too, in a part that needs no other change.
    if part.bytes().all(|b| plain(&b) || b"!'()*[]%".contains(&b)) {
        return part.to_owned();
    }
    let mut out = String::with_capacity(part.len());
    for b in unescaped(part) {
        if plain(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn valid_host(host: &str) -> bool {
    let valid_port = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    let allowed =
        |b: u8| !b.is_ascii() || b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=]<>\"%".contains(&b);
    if let Some(rest) = host.strip_prefix('[') {
        let Some((ip, port)) = rest.rsplit_once(']') else {
            return false;
        };
        let port_ok = port.is_empty() || port.strip_prefix(':').is_some_and(valid_port);
        // After `%25` comes the name of a network card.
        let (ip, zone) = ip.split_once("%25").unwrap_or((ip, "0"));
        // It may escape what a host may hold as it is, and the space.
        let in_zone = |b: u8| allowed(b) || b == b':';
        let escapes = zone.split('%').skip(1).map(|rest| rest.get(..2));
        let mut escapes = escapes.map(|c| u8::from_str_radix(c?, 16).ok());
        let zone_ok = !zone.is_empty()
            && valid_escapes(zone)
            && zone.bytes().all(in_zone)
            && escapes
                .all(|b| b.is_some_and(|b| b.is_ascii() && (in_zone(b) || b" [".contains(&b))));
        return port_ok && zone_ok && ip.parse::<Ipv6Addr>().is_ok();
    }
    let (name, port) = host.split_once(':').unwrap_or((host, ""));
    // Only a byte outside ASCII and the percent sign may be escaped.
    let escapes = name.split('%').skip(1);
    let ascii =
        |rest: &str| !rest.starts_with("25") && rest.as_bytes().first().is_none_or(|b| *b < b'8');
    valid_port(port)
        && valid_escapes(name)
        && !escapes.into_iter().any(ascii)
        && name.bytes().all(allowed)
}

fn valid_escapes(s: &str) -> bool {
    s.split('%').skip(1).all(|rest| {
        let code = rest.as_bytes().get(..2);
        code.is_some_and(|c| c.iter().all(u8::is_ascii_hexdigit))
    })
}

fn unescaped(s: &str) -> Vec<u8> {
    let mut parts = s.split('%');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let code = part.get(..2).and_then(|c| u8::from_str_radix(c, 16).ok());
        out.extend(code);
        out.extend_from_slice(&part.as_bytes()[2.min(part.len())..]);
    }
    out
}
