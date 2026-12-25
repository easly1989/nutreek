//! The `NUTREEK_*` variables (docs/env-vars.md): Go's names, defaults and refusals
//! (internal/config/config.go). One that is empty is not set. All the errors are given together, and
//! none shows the value of a secret. `Config` has no `Debug`, so that it cannot be printed.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::PathBuf;
use std::time::Duration;

use axum::http::Uri;
use nutreek_domain::id::UserId;
use nutreek_domain::mail::{self, Security};
use nutreek_domain::sealed::SecretBox;
use nutreek_web::Proxies;

pub struct Config {
    pub addr: String,
    pub db_path: PathBuf,
    pub prod: bool,
    /// At least 32 bytes; only in dev it can be missing.
    pub session_key: Option<Vec<u8>>,
    /// The walking skeleton: shows the page of this user, without a sign-in, on a database opened
    /// read only. Refused in prod.
    pub skeleton: Option<UserId>,

    pub off_base_url: String,
    pub off_csv_url: String,
    pub off_delta_url: String,
    pub off_sync_enabled: bool,
    pub off_sync_interval: Duration,
    pub reconcile_enabled: bool,
    pub reconcile_interval: Duration,

    /// New to this app: false closes `/register` (DV-07).
    pub registration_open: bool,
    pub admin_token: String,
    pub owner_email: String,
    pub premium: bool,
    pub update_check: bool,

    pub backup_enabled: bool,
    pub backup_dir: PathBuf,
    pub backup_interval: Duration,
    /// 0 keeps all.
    pub backup_keep: usize,

    pub secret: Option<SecretBox>,
    pub stores_allow_private: bool,

    /// Without a slash at the end.
    pub base_url: Option<String>,
    pub oidc: Option<Oidc>,
    pub smtp: Option<Smtp>,
    pub proxies: Proxies,

    /// Variables that nobody reads: a typing error, as a rule.
    pub unknown: Vec<String>,
}

pub struct Oidc {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub name: String,
    pub auto_create: bool,
}

pub struct Smtp {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub from: String,
    pub security: Security,
}

/// Read by the demo build only.
const DEMO: [&str; 6] = [
    "NUTREEK_DEMO_IDLE",
    "NUTREEK_DEMO_MAX_USERS",
    "NUTREEK_DEMO_STARTS_PER_HOUR",
    "NUTREEK_DEMO_MAX_BODY",
    "NUTREEK_DEMO_MAX_INGREDIENTS",
    "NUTREEK_DEMO_MAX_RECIPES",
];

struct Vars {
    /// Those not read yet.
    left: BTreeMap<String, String>,
    errors: Vec<String>,
}

impl Vars {
    fn get(&mut self, name: &str) -> Option<String> {
        self.left.remove(name).filter(|v| !v.is_empty())
    }

    fn text(&mut self, name: &str, default: &str) -> String {
        self.get(name).unwrap_or_else(|| default.to_owned())
    }

    fn trimmed(&mut self, name: &str) -> Option<String> {
        let value = self.get(name)?.trim().to_owned();
        Some(value).filter(|v| !v.is_empty())
    }

    /// Not for secrets: the error shows the value.
    fn read<T>(&mut self, name: &str, default: T, parse: impl Fn(&str) -> Option<T>) -> T {
        let Some(text) = self.get(name) else {
            return default;
        };
        parse(&text).unwrap_or_else(|| {
            self.error(name, format!("invalid value {text:?}"));
            default
        })
    }

    fn error(&mut self, name: &str, why: impl Display) {
        self.errors.push(format!("{name}: {why}"));
    }
}

impl Config {
    /// `vars` are the variables of the process; those of other programs are skipped.
    pub fn read(vars: impl IntoIterator<Item = (String, String)>) -> Result<Self, Vec<String>> {
        let ours = |(name, _): &(String, String)| name.starts_with("NUTREEK_");
        let mut v = Vars {
            left: vars.into_iter().filter(ours).collect(),
            errors: Vec::new(),
        };
        for name in DEMO {
            v.left.remove(name);
        }
        let day = Duration::from_secs(24 * 3600);

        let prod = v.read("NUTREEK_ENV", false, |s| match s {
            "dev" => Some(false),
            "prod" => Some(true),
            _ => None,
        });
        let skeleton = v.read("NUTREEK_USER_ID", None, |s| {
            UserId::new(s.parse().ok()?).map(Some)
        });
        if prod && skeleton.is_some() {
            v.error(
                "NUTREEK_USER_ID",
                "it shows a page without sign-in: not in prod",
            );
        }
        // No sign-in there: only this machine, unless asked otherwise.
        let addr = if skeleton.is_some() {
            "127.0.0.1:8080"
        } else {
            ":8080"
        };

        let session_key = match v.get("NUTREEK_SESSION_KEY") {
            Some(text) => match hex(&text) {
                Some(key) if key.len() >= 32 => Some(key),
                _ => {
                    let why = "at least 64 hexadecimal digits required (e.g. openssl rand -hex 32)";
                    v.error("NUTREEK_SESSION_KEY", why);
                    None
                }
            },
            None => {
                if prod {
                    let why = "required in prod (e.g. openssl rand -hex 32)";
                    v.error("NUTREEK_SESSION_KEY", why);
                }
                None
            }
        };
        let secret = v.get("NUTREEK_SECRET_KEY").and_then(|text| {
            let secret = SecretBox::new(&text);
            // The message names the variable, not the value.
            secret.map_err(|e| v.errors.push(e.to_string())).ok()
        });

        let base_url = v.get("NUTREEK_BASE_URL");
        let base_url = base_url.map(|u| u.trim().trim_end_matches('/').to_owned());
        let base_url = base_url.filter(|u| !u.is_empty());
        if base_url.as_deref().is_some_and(|u| !is_web_address(u)) {
            let why = "an absolute http(s) address is required (e.g. https://nutreek.example.com)";
            v.error("NUTREEK_BASE_URL", why);
        }

        let proxies = match v.trimmed("NUTREEK_TRUSTED_PROXIES") {
            None => Proxies::default(),
            Some(raw) => Proxies::parse(&raw).unwrap_or_else(|why| {
                v.error("NUTREEK_TRUSTED_PROXIES", why);
                Proxies::default()
            }),
        };

        let config = Self {
            addr: v.text("NUTREEK_ADDR", addr),
            db_path: v.text("NUTREEK_DB_PATH", "./data/nutreek.db").into(),
            prod,
            session_key,
            skeleton,
            off_base_url: v.text("NUTREEK_OFF_BASE_URL", "https://world.openfoodfacts.org"),
            off_csv_url: v.text(
                "NUTREEK_OFF_CSV_URL",
                "https://static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz",
            ),
            off_delta_url: v.text(
                "NUTREEK_OFF_DELTA_URL",
                "https://static.openfoodfacts.org/data/delta/",
            ),
            off_sync_enabled: v.read("NUTREEK_OFF_SYNC_ENABLED", true, flag),
            off_sync_interval: v.read("NUTREEK_OFF_SYNC_INTERVAL", day, duration),
            reconcile_enabled: v.read("NUTREEK_RECONCILE_ENABLED", true, flag),
            reconcile_interval: v.read("NUTREEK_RECONCILE_INTERVAL", day, duration),
            registration_open: v.read("NUTREEK_REGISTRATION_OPEN", true, flag),
            admin_token: v.text("NUTREEK_ADMIN_TOKEN", ""),
            // A space around it would leave the instance without an owner (DV-62).
            owner_email: v.trimmed("NUTREEK_OWNER_EMAIL").unwrap_or_default(),
            premium: v.read("NUTREEK_PREMIUM_ENABLED", false, flag),
            update_check: v.read("NUTREEK_UPDATE_CHECK", true, flag),
            backup_enabled: v.read("NUTREEK_BACKUP_ENABLED", false, flag),
            backup_dir: v.text("NUTREEK_BACKUP_DIR", "./data/backups").into(),
            backup_interval: v.read("NUTREEK_BACKUP_INTERVAL", day, duration),
            backup_keep: v.read("NUTREEK_BACKUP_KEEP", 7, |s| {
                let n: i64 = s.parse().ok()?;
                Some(usize::try_from(n).unwrap_or(0))
            }),
            secret,
            stores_allow_private: v.read("NUTREEK_STORES_ALLOW_PRIVATE", false, flag),
            oidc: oidc(&mut v, base_url.is_some()),
            smtp: smtp(&mut v, base_url.is_some()),
            base_url,
            proxies,
            unknown: std::mem::take(&mut v.left).into_keys().collect(),
        };
        // Go stops with a panic.
        for (name, enabled, every) in [
            ("BACKUP", config.backup_enabled, config.backup_interval),
            (
                "RECONCILE",
                config.reconcile_enabled,
                config.reconcile_interval,
            ),
        ] {
            if enabled && every.is_zero() {
                v.error(&format!("NUTREEK_{name}_INTERVAL"), "it must be above 0");
            }
        }
        if v.errors.is_empty() {
            Ok(config)
        } else {
            Err(v.errors)
        }
    }
}

fn oidc(v: &mut Vars, base_url: bool) -> Option<Oidc> {
    let issuer = v.trimmed("NUTREEK_OIDC_ISSUER");
    let client_id = v.trimmed("NUTREEK_OIDC_CLIENT_ID").unwrap_or_default();
    let client_secret = v.text("NUTREEK_OIDC_CLIENT_SECRET", "");
    let name = v.text("NUTREEK_OIDC_NAME", "Single sign-on");
    let auto_create = v.read("NUTREEK_OIDC_AUTO_CREATE", false, flag);
    let issuer = issuer?;
    if !base_url {
        let why = "it needs NUTREEK_BASE_URL (the callback address)";
        v.error("NUTREEK_OIDC_ISSUER", why);
    }
    if client_id.is_empty() || client_secret.is_empty() {
        let why = "it needs NUTREEK_OIDC_CLIENT_ID and NUTREEK_OIDC_CLIENT_SECRET";
        v.error("NUTREEK_OIDC_ISSUER", why);
    }
    Some(Oidc {
        issuer,
        client_id,
        client_secret,
        name,
        auto_create,
    })
}

fn smtp(v: &mut Vars, base_url: bool) -> Option<Smtp> {
    let host = v.trimmed("NUTREEK_SMTP_HOST");
    // Go reads the number always, and the rest only with a host.
    let port = v.read("NUTREEK_SMTP_PORT", 587, |s| s.parse::<i64>().ok());
    let user = v.text("NUTREEK_SMTP_USER", "");
    let password = v.text("NUTREEK_SMTP_PASSWORD", "");
    let from = v.trimmed("NUTREEK_SMTP_FROM").unwrap_or_default();
    let security = v.text("NUTREEK_SMTP_TLS", "starttls").to_lowercase();
    let host = host?;
    if !base_url {
        let why = "it needs NUTREEK_BASE_URL (the links in the emails are built on it)";
        v.error("NUTREEK_SMTP_HOST", why);
    }
    if from.is_empty() {
        let why = "it needs NUTREEK_SMTP_FROM (the sender address)";
        v.error("NUTREEK_SMTP_HOST", why);
    }
    if !mail::is_server(&host, port) {
        v.error("NUTREEK_SMTP_PORT", "a port is between 1 and 65535");
    }
    let security = Security::parse(&security).unwrap_or_else(|| {
        v.error("NUTREEK_SMTP_TLS", "it is starttls, tls or none");
        Security::StartTls
    });
    Some(Smtp {
        host,
        port: u16::try_from(port).unwrap_or_default(),
        user,
        password,
        from,
        security,
    })
}

fn is_web_address(text: &str) -> bool {
    text.parse::<Uri>().is_ok_and(|u| {
        let scheme = u.scheme_str().unwrap_or_default().to_lowercase();
        let authority = u.authority().map_or("", |a| a.as_str());
        // What follows the host is empty, or a colon and digits.
        let address = authority.rsplit('@').next().unwrap_or_default();
        let after_host = match address.split_once(']') {
            Some((_, rest)) => rest,
            None => address.find(':').map_or("", |colon| &address[colon..]),
        };
        let port_is_digits = after_host.is_empty()
            || after_host
                .strip_prefix(':')
                .is_some_and(|port| port.bytes().all(|b| b.is_ascii_digit()));
        matches!(&*scheme, "http" | "https")
            && u.host().is_some_and(|h| !h.is_empty())
            && port_is_digits
            && whole_escapes(authority)
            && whole_escapes(u.path())
    })
}

/// Every `%` has its two hexadecimal digits.
fn whole_escapes(text: &str) -> bool {
    text.split('%').skip(1).all(|after| {
        let digits = after.as_bytes().get(..2);
        digits.is_some_and(|d| d.iter().all(u8::is_ascii_hexdigit))
    })
}

fn hex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: &u8| char::from(*b).to_digit(16);
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let bytes = pairs
        .iter()
        .map(|[a, b]| Some((digit(a)? * 16 + digit(b)?) as u8));
    bytes.collect::<Option<_>>().filter(|_| rest.is_empty())
}

/// Go's `strconv.ParseBool`.
fn flag(text: &str) -> Option<bool> {
    match text {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Some(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Some(false),
        _ => None,
    }
}

/// Go's `time.ParseDuration`: "24h", "1h30m", "1.5s". What is below 0 counts as 0.
fn duration(text: &str) -> Option<Duration> {
    let (negative, mut rest) = match text.strip_prefix(['-', '+']) {
        Some(rest) => (text.starts_with('-'), rest),
        None => (false, text),
    };
    if rest == "0" {
        return Some(Duration::ZERO);
    }
    if rest.is_empty() {
        return None;
    }
    let mut nanos: u128 = 0;
    while !rest.is_empty() {
        let split = |s: &str, inside: fn(char) -> bool| s.find(|c| !inside(c)).unwrap_or(s.len());
        let (number, after) = rest.split_at(split(rest, |c| c.is_ascii_digit() || c == '.'));
        let (unit, after) = after.split_at(split(after, |c| !c.is_ascii_digit() && c != '.'));
        rest = after;
        let unit: u128 = match unit {
            "ns" => 1,
            "us" | "µs" | "μs" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            _ => return None,
        };
        let (whole, part) = number.split_once('.').unwrap_or((number, ""));
        if (whole.is_empty() && part.is_empty()) || part.contains('.') {
            return None;
        }
        let whole: u64 = if whole.is_empty() {
            0
        } else {
            whole.parse().ok()?
        };
        nanos += u128::from(whole) * unit;
        let part = &part[..part.len().min(18)];
        if !part.is_empty() {
            nanos += part.parse::<u128>().ok()? * unit / 10_u128.pow(part.len() as u32);
        }
        if nanos > i64::MAX as u128 {
            return None;
        }
    }
    let nanos = if negative { 0 } else { nanos as u64 };
    Some(Duration::from_nanos(nanos))
}

#[cfg(test)]
mod tests;
