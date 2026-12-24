//! CF-config: every variable of docs/env-vars.md with its default, set, empty and wrong.

use super::*;

const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
/// What the variables that depend on others need.
const BASE: [(&str, &str); 5] = [
    ("NUTREEK_BASE_URL", "https://nutreek.example.com/"),
    ("NUTREEK_OIDC_ISSUER", "https://id.example.com"),
    ("NUTREEK_OIDC_CLIENT_ID", "app"),
    ("NUTREEK_OIDC_CLIENT_SECRET", "a made-up secret"),
    ("NUTREEK_SMTP_FROM", "nutreek@example.com"),
];

fn read(vars: &[(&str, &str)]) -> Result<Config, Vec<String>> {
    let own = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    Config::read(vars.iter().map(own))
}

fn error(vars: &[(&str, &str)]) -> String {
    read(vars).err().unwrap_or_default().join("\n")
}

fn secs(n: u64) -> String {
    format!("{:?}", Duration::from_secs(n))
}

/// Name, default, a value, how it is read, and a value that is refused ("" when all are good).
type Row = (
    &'static str,
    String,
    &'static str,
    String,
    &'static str,
    fn(&Config) -> String,
);

fn table() -> Vec<Row> {
    let s = str::to_owned;
    let day = || secs(24 * 3600);
    fn sso(c: &Config) -> &Oidc {
        c.oidc.as_ref().unwrap()
    }
    fn smtp(c: &Config) -> Option<&Smtp> {
        c.smtp.as_ref()
    }
    vec![
        (
            "NUTREEK_ADDR",
            s(":8080"),
            "127.0.0.1:9",
            s("127.0.0.1:9"),
            "",
            |c| c.addr.clone(),
        ),
        (
            "NUTREEK_DB_PATH",
            s("./data/nutreek.db"),
            "/data/a.db",
            s("/data/a.db"),
            "",
            |c| c.db_path.display().to_string(),
        ),
        ("NUTREEK_ENV", s("false"), "dev", s("false"), "Prod", |c| {
            c.prod.to_string()
        }),
        (
            "NUTREEK_SESSION_KEY",
            s("0"),
            KEY,
            s("32"),
            "00112233",
            |c| c.session_key.as_ref().map_or(0, Vec::len).to_string(),
        ),
        (
            "NUTREEK_OFF_BASE_URL",
            s("https://world.openfoodfacts.org"),
            "http://off.example.com",
            s("http://off.example.com"),
            "",
            |c| c.off_base_url.clone(),
        ),
        (
            "NUTREEK_OFF_CSV_URL",
            s("https://static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz"),
            "http://off.example.com/a",
            s("http://off.example.com/a"),
            "",
            |c| c.off_csv_url.clone(),
        ),
        (
            "NUTREEK_OFF_DELTA_URL",
            s("https://static.openfoodfacts.org/data/delta/"),
            "http://off.example.com/d",
            s("http://off.example.com/d"),
            "",
            |c| c.off_delta_url.clone(),
        ),
        (
            "NUTREEK_OFF_SYNC_INTERVAL",
            day(),
            "1h30m",
            secs(5400),
            "24",
            |c| format!("{:?}", c.off_sync_interval),
        ),
        (
            "NUTREEK_OFF_SYNC_ENABLED",
            s("true"),
            "F",
            s("false"),
            "no",
            |c| c.off_sync_enabled.to_string(),
        ),
        (
            "NUTREEK_RECONCILE_INTERVAL",
            day(),
            "90s",
            secs(90),
            "0",
            |c| format!("{:?}", c.reconcile_interval),
        ),
        (
            "NUTREEK_RECONCILE_ENABLED",
            s("true"),
            "0",
            s("false"),
            "off",
            |c| c.reconcile_enabled.to_string(),
        ),
        (
            "NUTREEK_REGISTRATION_OPEN",
            s("true"),
            "false",
            s("false"),
            "closed",
            |c| c.registration_open.to_string(),
        ),
        ("NUTREEK_ADMIN_TOKEN", s(""), " t ", s(" t "), "", |c| {
            c.admin_token.clone()
        }),
        (
            "NUTREEK_OWNER_EMAIL",
            s(""),
            " ada@example.com ",
            s("ada@example.com"),
            "",
            |c| c.owner_email.clone(),
        ),
        (
            "NUTREEK_PREMIUM_ENABLED",
            s("false"),
            "true",
            s("true"),
            "yes",
            |c| c.premium.to_string(),
        ),
        (
            "NUTREEK_BACKUP_ENABLED",
            s("false"),
            "1",
            s("true"),
            "on",
            |c| c.backup_enabled.to_string(),
        ),
        (
            "NUTREEK_BACKUP_DIR",
            s("./data/backups"),
            "/b",
            s("/b"),
            "",
            |c| c.backup_dir.display().to_string(),
        ),
        (
            "NUTREEK_BACKUP_INTERVAL",
            day(),
            "12h",
            secs(43200),
            "1d",
            |c| format!("{:?}", c.backup_interval),
        ),
        ("NUTREEK_BACKUP_KEEP", s("7"), "-1", s("0"), "seven", |c| {
            c.backup_keep.to_string()
        }),
        (
            "NUTREEK_UPDATE_CHECK",
            s("true"),
            "false",
            s("false"),
            "never",
            |c| c.update_check.to_string(),
        ),
        (
            "NUTREEK_SECRET_KEY",
            s("false"),
            "sixteen letters!",
            s("true"),
            "fifteen letters",
            |c| c.secret.is_some().to_string(),
        ),
        (
            "NUTREEK_STORES_ALLOW_PRIVATE",
            s("false"),
            "T",
            s("true"),
            "tRUE",
            |c| c.stores_allow_private.to_string(),
        ),
        (
            "NUTREEK_OIDC_NAME",
            s("Single sign-on"),
            "Home",
            s("Home"),
            "",
            |c| sso(c).name.clone(),
        ),
        (
            "NUTREEK_OIDC_AUTO_CREATE",
            s("false"),
            "true",
            s("true"),
            "2",
            |c| sso(c).auto_create.to_string(),
        ),
        (
            "NUTREEK_SMTP_HOST",
            s(""),
            " mail.example.com ",
            s("mail.example.com"),
            "",
            |c| smtp(c).map(|m| m.host.clone()).unwrap_or_default(),
        ),
        (
            "NUTREEK_TRUSTED_PROXIES",
            s("loopback"),
            "10.0.0.2",
            s("10.0.0.2/32"),
            "0.0.0.0/0",
            |c| c.proxies.to_string(),
        ),
    ]
}

#[test]
fn every_variable() {
    for (name, default, value, want, wrong, get) in table() {
        let with = |value: &str| {
            let mut vars = BASE.to_vec();
            vars.push((name, value));
            vars.iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect::<Vec<_>>()
        };
        let read = |value| Config::read(with(value)).map(|c| get(&c));
        let without = super::tests::read(&BASE).map(|c| get(&c));
        assert_eq!(without, Ok(default.clone()), "{name}");
        assert_eq!(read(""), Ok(default), "{name}: empty is not set");
        assert_eq!(read(value), Ok(want), "{name}");
        if !wrong.is_empty() {
            let errors = read(wrong).unwrap_err();
            assert!(errors.len() == 1 && errors[0].contains(name), "{errors:?}");
        }
    }
}

/// So that a variable added to the document is added here too.
#[test]
fn the_document_and_the_reader_know_the_same_names() {
    let doc = include_str!("../../../../../docs/env-vars.md");
    let names = doc
        .lines()
        .filter_map(|l| l.strip_prefix("| `")?.split('`').next());
    let names: Vec<_> = names.filter(|n| n.starts_with("NUTREEK_")).collect();
    assert!(names.len() > 35, "{names:?}");
    let vars = names.iter().map(|n| ((*n).to_owned(), String::new()));
    let config = Config::read(vars.chain([("NUTREEK_ADR".to_owned(), "x".to_owned())]));
    assert_eq!(config.ok().unwrap().unknown, ["NUTREEK_ADR"]);
}

#[test]
fn what_depends_on_other_variables() {
    assert!(error(&[("NUTREEK_ENV", "prod")]).contains("NUTREEK_SESSION_KEY: required in prod"));
    let prod = read(&[("NUTREEK_ENV", "prod"), ("NUTREEK_SESSION_KEY", KEY)]);
    assert!(prod.ok().unwrap().prod);

    let config = read(&BASE).ok().unwrap();
    let base = config.base_url.as_deref();
    assert_eq!(base, Some("https://nutreek.example.com"));
    assert!(config.smtp.is_none());
    for good in [
        "http://[2001:db8::1]:8080",
        "https://a.example:8443/%7Eada",
        "http://a.example",
    ] {
        assert!(read(&[("NUTREEK_BASE_URL", good)]).is_ok(), "{good}");
    }
    for bad in [
        "nutreek.example.com",
        "ftp://a.example",
        "https://",
        "/app",
        "https://example.com:abc",
        "https://[2001:db8::1]:abc",
        "https://[2001:db8::1]abc",
        "https://a.example/%zz",
        "https://a.example/%7",
    ] {
        assert!(
            error(&[("NUTREEK_BASE_URL", bad)]).contains("absolute http(s)"),
            "{bad}"
        );
    }

    let oidc = error(&[("NUTREEK_OIDC_ISSUER", "https://id.example.com")]);
    assert!(oidc.contains("NUTREEK_BASE_URL") && oidc.contains("NUTREEK_OIDC_CLIENT_SECRET"));
    let host = ("NUTREEK_SMTP_HOST", "mail.example.com");
    let smtp = error(&[host]);
    assert!(smtp.contains("NUTREEK_BASE_URL") && smtp.contains("NUTREEK_SMTP_FROM"));

    let smtp = |more: &[(&str, &str)]| read(&[&BASE[..], &[host], more].concat());
    let mail = smtp(&[("NUTREEK_SMTP_TLS", "TLS"), ("NUTREEK_SMTP_PORT", "465")]);
    let mail = mail.ok().unwrap().smtp.unwrap();
    assert_eq!((mail.security, mail.port), (Security::Tls, 465));
    let mail = smtp(&[]).ok().unwrap().smtp.unwrap();
    assert_eq!((mail.security, mail.port), (Security::StartTls, 587));
    assert!(smtp(&[("NUTREEK_SMTP_TLS", "ssl")]).is_err());
    for port in ["0", "65536", "smtp"] {
        assert!(smtp(&[("NUTREEK_SMTP_PORT", port)]).is_err(), "{port}");
    }

    let backup = [
        ("NUTREEK_BACKUP_INTERVAL", "0"),
        ("NUTREEK_BACKUP_ENABLED", "true"),
    ];
    assert!(error(&backup).contains("above 0"));
    assert!(read(&backup[..1]).is_ok(), "nobody uses it");
}

#[test]
fn the_skeleton_is_for_this_machine() {
    let user = ("NUTREEK_USER_ID", "1");
    assert_eq!(read(&[user]).ok().unwrap().addr, "127.0.0.1:8080");
    let prod = [user, ("NUTREEK_ENV", "prod"), ("NUTREEK_SESSION_KEY", KEY)];
    assert!(error(&prod).contains("NUTREEK_USER_ID"));
    assert!(error(&[("NUTREEK_USER_ID", "0")]).contains("NUTREEK_USER_ID"));
}

#[test]
fn all_the_errors_and_no_secret() {
    let secrets = [
        ("NUTREEK_SESSION_KEY", "not hexadecimal"),
        ("NUTREEK_SECRET_KEY", "too short"),
        ("NUTREEK_BACKUP_KEEP", "x"),
    ];
    let errors = read(&secrets).err().unwrap();
    assert_eq!(errors.len(), 3, "{errors:?}");
    let errors = errors.join("\n");
    assert!(!errors.contains("not hexadecimal") && !errors.contains("too short"));
}

#[test]
fn durations_as_go() {
    let ms = |n| Some(Duration::from_millis(n));
    for (text, want) in [
        ("0", ms(0)),
        ("1.5s", ms(1500)),
        (".5s", ms(500)),
        ("1.s", ms(1000)),
        ("+1h1m1s1ms", ms(3_661_001)),
        ("2000us", ms(2)),
        ("-1h", ms(0)),
        ("", None),
        ("-", None),
        ("1", None),
        (".s", None),
        ("1.1.1s", None),
        ("1 h", None),
        ("h", None),
        ("3000000h", None),
        ("99999999999999999999h", None),
    ] {
        assert_eq!(duration(text), want, "{text:?}");
    }
}
