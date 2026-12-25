//! The proxy that the environment asks for, by the rule of Go (golang.org/x/net/http/httpproxy):
//! `HTTP_PROXY`, `HTTPS_PROXY` and `NO_PROXY`, or their lower-case names. Not `ALL_PROXY`, not the
//! settings of Windows, and never for this machine.

use std::net::IpAddr;

use reqwest::Url;
use url::Host;

use super::{Error, Result};

#[derive(Default)]
pub(super) struct EnvProxy {
    http: Option<Url>,
    https: Option<Url>,
    /// Each with its port, empty for any.
    direct: Vec<(Direct, String)>,
}

enum Direct {
    All,
    Range(IpAddr, u32),
    /// The name itself, unless only what is below it counts.
    Name(String, bool),
}

impl EnvProxy {
    /// `get` reads a variable.
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Self {
        let get = |names: [&str; 2]| {
            let mut set = names
                .iter()
                .filter_map(|n| get(n))
                .filter(|v| !v.is_empty());
            set.next().unwrap_or_default()
        };
        let no = get(["NO_PROXY", "no_proxy"]);
        Self {
            http: address(&get(["HTTP_PROXY", "http_proxy"])),
            https: address(&get(["HTTPS_PROXY", "https_proxy"])),
            direct: no.split(',').filter_map(direct).collect(),
        }
    }

    /// The proxy for a request to `url`. One of a kind we do not speak is an error, never a direct
    /// connection.
    pub fn of(&self, url: &Url) -> Result<Option<&Url>> {
        let proxy = match url.scheme() {
            "http" => &self.http,
            "https" => &self.https,
            _ => &None,
        };
        let (Some(proxy), Some(host)) = (proxy, url.host()) else {
            return Ok(None);
        };
        if self.is_direct(&host, url.port_or_known_default()) {
            return Ok(None);
        }
        match proxy.scheme() {
            "http" | "https" | "socks5h" => Ok(Some(proxy)),
            other => Err(Error(format!("a proxy of kind {other:?} is not supported"))),
        }
    }

    fn is_direct(&self, host: &Host<&str>, port: Option<u16>) -> bool {
        let port = port.map_or_else(String::new, |p| p.to_string());
        let ip = match host {
            Host::Domain(_) => None,
            Host::Ipv4(ip) => Some(IpAddr::from(*ip)),
            Host::Ipv6(ip) => Some(IpAddr::from(*ip).to_canonical()),
        };
        let listed = |rule: &Direct| match (rule, host, ip) {
            (Direct::All, ..) => true,
            (Direct::Range(net, len), _, Some(ip)) => holds(*net, *len, ip),
            (Direct::Name(name, below), Host::Domain(host), _) => {
                let rest = host.strip_suffix(name.as_str());
                rest.is_some_and(|rest| rest.ends_with('.') || rest.is_empty() && !below)
            }
            _ => false,
        };
        matches!(host, Host::Domain("localhost"))
            || ip.is_some_and(|ip| ip.is_loopback())
            || (self.direct.iter())
                .any(|(rule, only)| (only.is_empty() || *only == port) && listed(rule))
    }
}

/// A URL, or a host and maybe a port. What cannot be read is no proxy.
fn address(text: &str) -> Option<Url> {
    let parse = |text: &str| Url::parse(text).ok().filter(Url::has_host);
    let mut url = parse(text).or_else(|| parse(&format!("http://{text}")))?;
    if url.scheme() == "socks5" {
        // The proxy resolves the names, as with Go.
        url.set_scheme("socks5h").ok()?;
    }
    Some(url)
}

/// One entry of `NO_PROXY`.
fn direct(entry: &str) -> Option<(Direct, String)> {
    let entry = entry.trim().to_lowercase();
    if entry == "*" {
        return Some((Direct::All, String::new()));
    }
    if let Some((net, len)) = entry.split_once('/')
        && let (Ok(net), Ok(len)) = (net.parse::<IpAddr>(), len.parse())
        && len <= bits(net)
    {
        return Some((Direct::Range(net, len), String::new()));
    }
    let (host, port) = match entry.rsplit_once(':') {
        Some((host, port)) if host.starts_with('[') && host.ends_with(']') => {
            (host.trim_matches(['[', ']']), port)
        }
        Some((host, port)) if !host.contains([':', '[', ']']) => (host, port),
        _ => (&*entry, ""),
    };
    if host.is_empty() {
        return None;
    }
    let rule = match host.parse::<IpAddr>() {
        Ok(ip) => Direct::Range(ip.to_canonical(), bits(ip.to_canonical())),
        Err(_) => {
            let host = host
                .strip_prefix('*')
                .filter(|h| h.starts_with('.'))
                .unwrap_or(host);
            let name = host.strip_prefix('.');
            let below = name.is_some();
            let name = name.unwrap_or(host);
            // As the host of a URL is written.
            let ascii = Host::parse(name).ok().filter(|_| !name.is_ascii());
            Direct::Name(
                ascii.map_or_else(|| name.to_owned(), |h| h.to_string()),
                below,
            )
        }
    };
    Some((rule, port.to_owned()))
}

fn bits(ip: IpAddr) -> u32 {
    if ip.is_ipv4() { 32 } else { 128 }
}

fn holds(net: IpAddr, len: u32, ip: IpAddr) -> bool {
    // A shift by all the bits is none left: everything is inside.
    match (net, ip) {
        (IpAddr::V4(net), IpAddr::V4(ip)) => {
            (net.to_bits() ^ ip.to_bits())
                .checked_shr(32 - len)
                .unwrap_or(0)
                == 0
        }
        (IpAddr::V6(net), IpAddr::V6(ip)) => {
            (net.to_bits() ^ ip.to_bits())
                .checked_shr(128 - len)
                .unwrap_or(0)
                == 0
        }
        _ => false,
    }
}

/// The answers are those of the `httpproxy` inside Go 1.27.5, which `net/http` uses.
#[cfg(test)]
mod tests {
    use super::*;

    fn of(vars: &[(&str, &str)], url: &str) -> Option<String> {
        let get = |name: &str| {
            let var = vars.iter().find(|(n, _)| *n == name);
            var.map(|(_, value)| (*value).to_owned())
        };
        let proxy = EnvProxy::read(get);
        let of = proxy.of(&Url::parse(url).unwrap()).unwrap();
        of.map(|u| u.as_str().trim_end_matches('/').to_owned())
    }

    #[test]
    fn which_proxy() {
        for (name, value, url, want) in [
            (
                "HTTP_PROXY",
                "proxy.test:3128",
                "http://a.test/",
                Some("http://proxy.test:3128"),
            ),
            (
                "http_proxy",
                "proxy.test:3128",
                "http://a.test/",
                Some("http://proxy.test:3128"),
            ),
            ("HTTP_PROXY", "proxy.test:3128", "https://a.test/", None),
            (
                "HTTPS_PROXY",
                "proxy.test",
                "https://a.test/",
                Some("http://proxy.test"),
            ),
            ("HTTPS_PROXY", "proxy.test", "http://a.test/", None),
            ("ALL_PROXY", "proxy.test", "http://a.test/", None),
            ("HTTP_PROXY", "", "http://a.test/", None),
            (
                "HTTP_PROXY",
                "127.0.0.1:3128",
                "http://a.test/",
                Some("http://127.0.0.1:3128"),
            ),
            (
                "HTTP_PROXY",
                "http://u:p@proxy.test",
                "http://a.test/",
                Some("http://u:p@proxy.test"),
            ),
            // Go says socks5, and lets the proxy resolve the name.
            (
                "HTTP_PROXY",
                "socks5://proxy.test",
                "http://a.test/",
                Some("socks5h://proxy.test"),
            ),
            ("HTTP_PROXY", "p.test", "http://localhost:1/", None),
            ("HTTP_PROXY", "p.test", "http://127.9.9.9/", None),
            ("HTTP_PROXY", "p.test", "http://[::1]/", None),
            ("HTTP_PROXY", "p.test", "http://[::ffff:127.0.0.1]/", None),
            (
                "HTTP_PROXY",
                "p.test",
                "http://localhost./",
                Some("http://p.test"),
            ),
            (
                "HTTP_PROXY",
                "p.test",
                "http://x.localhost/",
                Some("http://p.test"),
            ),
            (
                "HTTP_PROXY",
                "p.test",
                "http://10.0.0.1/",
                Some("http://p.test"),
            ),
        ] {
            assert_eq!(
                of(&[(name, value)], url).as_deref(),
                want,
                "{name}={value} {url}"
            );
        }
        // Both names: the upper-case one counts, as in `net/http`. `httpproxy` v0.61.0 by itself
        // reads the other first.
        let both = [("http_proxy", "b.test"), ("HTTP_PROXY", "a.test")];
        assert_eq!(
            of(&both, "http://t.test/").as_deref(),
            Some("http://a.test")
        );
        let unknown =
            EnvProxy::read(|n| (n == "HTTP_PROXY").then(|| "ftp://u:p@proxy.test".into()));
        let error = unknown
            .of(&Url::parse("http://a.test/").unwrap())
            .unwrap_err();
        assert_eq!(error.0, "a proxy of kind \"ftp\" is not supported");
    }

    #[test]
    fn no_proxy() {
        for (no, host, proxied) in [
            ("foo.test", "foo.test", false),
            ("foo.test", "bar.foo.test", false),
            ("foo.test", "xfoo.test", true),
            (".foo.test", "foo.test", true),
            (".foo.test", "bar.foo.test", false),
            ("*.foo.test", "foo.test", true),
            ("*.foo.test", "bar.foo.test", false),
            (" FOO.test , b.test", "foo.test", false),
            (" FOO.test , b.test", "b.test", false),
            ("foo.test:80", "foo.test", false),
            ("foo.test:81", "foo.test", true),
            ("foo.test:81", "foo.test:81", false),
            ("*", "foo.test", false),
            ("a.test,*", "10.0.0.1", false),
            ("foo.*", "foo.test", true),
            ("10.0.0.1", "10.0.0.1", false),
            ("10.0.0.1:81", "10.0.0.1", true),
            ("10.0.0.1:81", "10.0.0.1:81", false),
            ("10.0.0.0/8", "10.9.9.9", false),
            ("10.0.0.0/8", "11.0.0.1", true),
            ("0.0.0.0/0", "11.0.0.1", false),
            ("10.0.0.0/33", "10.0.0.1", true),
            ("10.0.0.1", "[::ffff:10.0.0.1]", false),
            ("10.0.0.0/8", "[::ffff:10.0.0.1]", false),
            ("fd00::1", "[fd00::1]", false),
            ("[fd00::1]", "[fd00::1]", true),
            ("[fd00::1]:80", "[fd00::1]", false),
            ("[fd00::1]:81", "[fd00::1]", true),
            ("fd00::/8", "[fd12::1]", false),
            ("::/0", "10.0.0.1", true),
            ("10.0.0", "10.0.0.1", true),
            (":80", "foo.test", true),
            ("", "foo.test", true),
            ("perché.test", "xn--perch-fsa.test", false),
        ] {
            let vars = [("HTTP_PROXY", "p.test"), ("NO_PROXY", no)];
            let found = of(&vars, &format!("http://{host}/")).is_some();
            assert_eq!(found, proxied, "NO_PROXY={no} {host}");
        }
    }
}
