//! The binary as an operator runs it (F-049): flags, refusals, backups and the end.

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{PoisonError, RwLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use nutreek_domain::sealed::SecretBox;
use nutreek_store::{Db, Options, users};
use tempfile::TempDir;

const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// Between its start and its program, a new process holds every file this one has open, the lock of
/// a database too: no process is started while a test has a database open that a server will open.
static SPAWNS: RwLock<()> = RwLock::new(());

fn spawn(command: &mut Command) -> Child {
    let _shared = SPAWNS.read().unwrap_or_else(PoisonError::into_inner);
    command.spawn().unwrap()
}

/// Only the variables of the test: not those of who runs it.
fn nutreek(dir: &Path, vars: &[(&str, &str)], args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nutreek"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("NUTREEK_") {
            command.env_remove(name);
        }
    }
    command.current_dir(dir).args(args);
    command.envs(vars.iter().copied());
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).into_owned()
}

/// Runs until it ends by itself.
fn ends(dir: &Path, vars: &[(&str, &str)], args: &[&str]) -> Output {
    spawn(&mut nutreek(dir, vars, args))
        .wait_with_output()
        .unwrap()
}

/// A server that is stopped with the test.
struct Server(Child, String);

impl Server {
    /// Waits until the healthcheck of the binary itself is satisfied.
    fn start(dir: &Path, vars: &[(&str, &str)], args: &[&str]) -> Self {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = free.local_addr().unwrap().to_string();
        drop(free);
        let vars = [vars, &[("NUTREEK_ADDR", &*addr)]].concat();
        let mut server = Self(spawn(&mut nutreek(dir, &vars, args)), addr.clone());
        let start = Instant::now();
        while !server.healthy(dir) {
            assert!(server.0.try_wait().unwrap().is_none(), "it did not start");
            assert!(start.elapsed() < Duration::from_secs(30), "no answer");
            sleep(Duration::from_millis(50));
        }
        server
    }

    fn healthy(&self, dir: &Path) -> bool {
        let addr = [("NUTREEK_ADDR", &*self.1)];
        ends(dir, &addr, &["-healthcheck"]).status.success()
    }

    /// Stops it and gives what it logged.
    fn stop(mut self) -> String {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
        let mut log = String::new();
        std::io::Read::read_to_string(self.0.stdout.as_mut().unwrap(), &mut log).unwrap();
        log
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A database with an account and a sealed token that `key` opens.
fn database(key: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("data")).unwrap();
    let sealed = SecretBox::new(key).unwrap().seal("token", [1; 12]).unwrap();
    let path = dir.path().join("data/nutreek.db");
    // Declared before `db`, so that it is released after the database is closed.
    let _alone = SPAWNS.write().unwrap_or_else(PoisonError::into_inner);
    let db = Db::open(&path, &Options::new(dir.path())).unwrap();
    let done = db.write_blocking(|tx| {
        let ada = users::create(tx, "ada@example.com", "", "Ada")?;
        let sql = "INSERT INTO store_plugins (user_id, name, base_url, token_sealed, position)
                   VALUES (?, 'Own', 'https://a.example', ?, 0)";
        tx.execute(sql, (ada.get(), sealed))?;
        Ok(())
    });
    done.unwrap();
    dir
}

#[test]
fn flags() {
    let dir = tempfile::tempdir().unwrap();
    for flag in ["-version", "--version"] {
        let out = ends(dir.path(), &[], &[flag]);
        assert!(out.status.success());
        assert_eq!(text(&out.stdout).trim(), "dev");
    }
    let out = ends(dir.path(), &[], &["-none"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("-allow-unreadable-sealed"));
    let nobody = [("NUTREEK_ADDR", "127.0.0.1:1")];
    let out = ends(dir.path(), &nobody, &["-healthcheck"]);
    assert_eq!(out.status.code(), Some(1));
}

/// Nothing is written before the configuration is read.
#[test]
fn a_wrong_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let missing = [("NUTREEK_ENV", "prod")];
    let out = ends(dir.path(), &missing, &[]);
    assert_eq!(out.status.code(), Some(1));
    let log = text(&out.stdout);
    assert!(log.starts_with("{\"time\":"), "JSON in prod: {log}");
    assert!(
        log.contains("NUTREEK_SESSION_KEY: required in prod"),
        "{log}"
    );

    let bad = [
        ("NUTREEK_SESSION_KEY", "no-key-at-all"),
        ("NUTREEK_BACKUP_KEEP", "x"),
    ];
    let out = ends(dir.path(), &bad, &[]);
    assert_eq!(out.status.code(), Some(1));
    let log = text(&out.stdout);
    assert!(log.contains("NUTREEK_SESSION_KEY") && log.contains("NUTREEK_BACKUP_KEEP"));
    assert!(!log.contains("no-key-at-all"), "{log}");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn the_secret_key() {
    let (right, wrong) = ("a made-up first key", "a made-up second key");
    let dir = database(right);
    let key = |key| [("NUTREEK_SECRET_KEY", key)];
    let out = ends(dir.path(), &key(wrong), &[]);
    assert_eq!(out.status.code(), Some(1));
    let refused = text(&out.stdout);
    assert!(refused.contains("--allow-unreadable-sealed"), "{refused}");
    let out = ends(dir.path(), &[], &[]);
    assert!(text(&out.stdout).contains("set NUTREEK_SECRET_KEY"));

    let checked = "msg=\"sealed secrets checked\" unreadable=";
    let log = Server::start(dir.path(), &key(right), &[]).stop();
    assert!(log.contains(&format!("INFO {checked}0")), "{log}");
    let flag = ["--allow-unreadable-sealed"];
    let let_in = Server::start(dir.path(), &key(wrong), &flag).stop();
    assert!(let_in.contains(&format!("WARN {checked}1")), "{let_in}");
    for log in [refused, log, let_in] {
        assert!(!log.contains(right) && !log.contains(wrong), "{log}");
    }
}

#[test]
fn backups() {
    let dir = database("a made-up first key");
    let vars = [
        ("NUTREEK_SECRET_KEY", "a made-up first key"),
        ("NUTREEK_BACKUP_ENABLED", "true"),
        ("NUTREEK_BACKUP_INTERVAL", "1s"),
        ("NUTREEK_BACKUP_KEEP", "2"),
        ("NUTREEK_ADR", "x"),
    ];
    let server = Server::start(dir.path(), &vars, &[]);
    let backups = dir.path().join("data/backups");
    let files = || {
        let files = fs::read_dir(&backups).into_iter().flatten();
        let files = files.map(|f| f.unwrap().path());
        let mut files: Vec<_> = files.filter(|f| f.extension().unwrap() == "db").collect();
        files.sort();
        files
    };
    let start = Instant::now();
    let mut first = None;
    // Until the first one was deleted.
    while first.is_none() || files().first() == first.as_ref() {
        first = first.or_else(|| files().first().cloned());
        assert!(start.elapsed() < Duration::from_secs(60), "{:?}", files());
        sleep(Duration::from_millis(100));
    }
    let log = server.stop();
    assert!(log.contains("backup done"), "{log}");
    assert!(log.contains("unknown variable") && log.contains("NUTREEK_ADR"));
    let kept = files();
    assert!((2..=3).contains(&kept.len()), "{kept:?}");

    // The copy is a database that opens, with the data and the check of the key.
    let mut options = Options::new(dir.path());
    options.secret = Some(SecretBox::new("a made-up first key").unwrap());
    let db = Db::open(&kept[0], &options).unwrap();
    let ada = db.read_blocking(|c| {
        nutreek_store::backup::integrity(c)?;
        users::by_email(c, "ada@example.com")
    });
    assert_eq!(ada.unwrap().display_name, "Ada");
}

#[test]
fn closed_registration_without_an_account() {
    let line = "registration is closed and there is no account";
    let closed = [("NUTREEK_REGISTRATION_OPEN", "false")];
    let dir = tempfile::tempdir().unwrap();
    let log = Server::start(dir.path(), &closed, &[]).stop();
    assert!(
        log.contains(line) && log.contains("registration_open=false"),
        "{log}"
    );
    let log = Server::start(dir.path(), &[], &[]).stop();
    assert!(
        !log.contains(line) && log.contains("registration_open=true"),
        "{log}"
    );

    let key = "a made-up first key";
    let vars = [closed[0], ("NUTREEK_SECRET_KEY", key)];
    let log = Server::start(database(key).path(), &vars, &[]).stop();
    assert!(!log.contains(line), "{log}");
}

/// Allowed, with one warning for each; and a sender that is no address stops the start.
#[test]
fn private_hosts_of_the_operator() {
    let dir = tempfile::tempdir().unwrap();
    let vars = [
        ("NUTREEK_BASE_URL", "https://nutreek.example.com"),
        ("NUTREEK_OIDC_ISSUER", "http://[fd00::5]:9000/app"),
        ("NUTREEK_OIDC_CLIENT_ID", "app"),
        ("NUTREEK_OIDC_CLIENT_SECRET", "a made-up secret"),
        ("NUTREEK_SMTP_HOST", "192.168.1.5"),
        ("NUTREEK_SMTP_USER", "robot"),
        ("NUTREEK_SMTP_PASSWORD", "a made-up password"),
        ("NUTREEK_SMTP_FROM", "Nutreek <nutreek@example.com>"),
    ];
    let log = Server::start(dir.path(), &vars, &[]).stop();
    for line in [
        "variable=NUTREEK_SMTP_HOST address=192.168.1.5",
        "variable=NUTREEK_OIDC_ISSUER address=fd00::5",
    ] {
        assert_eq!(log.matches(line).count(), 1, "{log}");
    }
    assert!(!log.contains("made-up") && !log.contains("robot"), "{log}");

    let public = [&vars[..4], &[("NUTREEK_SMTP_HOST", "192.0.2.5"), vars[7]]].concat();
    let public: Vec<_> = public
        .into_iter()
        .map(|(n, v)| {
            (
                n,
                if n == "NUTREEK_OIDC_ISSUER" {
                    "https://192.0.2.6"
                } else {
                    v
                },
            )
        })
        .collect();
    let log = Server::start(dir.path(), &public, &[]).stop();
    assert!(!log.contains("private network"), "{log}");

    let bad = [&public[..5], &[("NUTREEK_SMTP_FROM", "nutreek")]].concat();
    let out = ends(dir.path(), &bad, &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stdout).contains("NUTREEK_SMTP_FROM"));
}

/// Windows has no signal that a test can send to one process.
#[cfg(unix)]
#[test]
fn a_signal_stops_it() {
    for signal in ["-TERM", "-INT"] {
        let dir = tempfile::tempdir().unwrap();
        let mut server = Server::start(
            dir.path(),
            &[("NUTREEK_ENV", "prod"), ("NUTREEK_SESSION_KEY", KEY)],
            &[],
        );
        let id = server.0.id().to_string();
        let mut kill = spawn(Command::new("kill").args([signal, &id]));
        assert!(kill.wait().unwrap().success());
        let start = Instant::now();
        while server.0.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(12));
            sleep(Duration::from_millis(20));
        }
        assert!(server.0.wait().unwrap().success());
        let mut log = String::new();
        std::io::Read::read_to_string(server.0.stdout.as_mut().unwrap(), &mut log).unwrap();
        assert!(
            log.contains("shutdown requested") && log.contains("\"msg\":\"bye\""),
            "{log}"
        );
        // The last connection emptied the WAL.
        let wal = fs::metadata(dir.path().join("data/nutreek.db-wal"));
        assert!(wal.map_or(true, |f| f.len() == 0));
    }
}

/// In prod the walking skeleton does not start: it has no sign-in.
#[test]
fn no_skeleton_in_prod() {
    let dir = tempfile::tempdir().unwrap();
    let vars = [
        ("NUTREEK_ENV", "prod"),
        ("NUTREEK_SESSION_KEY", KEY),
        ("NUTREEK_USER_ID", "1"),
    ];
    let out = ends(dir.path(), &vars, &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stdout).contains("NUTREEK_USER_ID"));
}
