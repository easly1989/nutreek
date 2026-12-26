//! The binary: configuration, start, jobs and shutdown. The variables are in docs/env-vars.md.
//!
//! With `NUTREEK_USER_ID` it is the walking skeleton (P04a) that `rust/compare.py` needs: the page of
//! that user, for whoever reaches the port. The database is opened read only.
#![forbid(unsafe_code)]

use std::env;
use std::error::Error;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::http::Uri;
use jiff::Timestamp;
use nutreek::config::Config;
use nutreek_store::{Db, Options, Store, backup, login_failures, sessions, users};
use nutreek_web::egress::{Egress, system_roots};
use nutreek_web::log::{self, Level, log};
use nutreek_web::mail::Mailer;
use nutreek_web::oidc::Provider;
use nutreek_web::{Limits, Passkeys, Settings};
use tokio::net::TcpListener;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

const USAGE: &str = "usage: nutreek [flag]
  -healthcheck               ask the running server for /healthz: exit code 0 or 1
  -version                   print the version
  -allow-unreadable-sealed   start although NUTREEK_SECRET_KEY does not open every sealed secret";

/// Set when a release is built, as the Go one with -ldflags.
const VERSION: &str = match option_env!("NUTREEK_VERSION") {
    Some(version) => version,
    None => "dev",
};

fn main() -> ExitCode {
    let mut allow_unreadable_sealed = false;
    let (mut healthcheck, mut version) = (false, false);
    for arg in env::args_os().skip(1) {
        // One dash or two, as in Go.
        let arg = arg.to_string_lossy();
        let name = arg.strip_prefix("--").or(arg.strip_prefix('-'));
        match name {
            Some("healthcheck") => healthcheck = true,
            Some("version") => version = true,
            Some("allow-unreadable-sealed") => allow_unreadable_sealed = true,
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if version {
        println!("{VERSION}");
        return ExitCode::SUCCESS;
    }
    if healthcheck {
        return match ask_health() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("healthcheck: {e}");
                ExitCode::FAILURE
            }
        };
    }

    log::init(env::var("NUTREEK_ENV").is_ok_and(|e| e == "prod"));
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => return fatal(&e),
    };
    let done = runtime.block_on(run(allow_unreadable_sealed));
    // Not for ever: a call to the database that hangs must not keep the process.
    runtime.shutdown_timeout(Duration::from_secs(1));
    match done {
        Ok(()) => {
            log(Level::Info, "bye", &[]);
            ExitCode::SUCCESS
        }
        Err(e) => fatal(&*e),
    }
}

fn fatal(e: &dyn Error) -> ExitCode {
    log(Level::Error, "fatal", &[("err", e.to_string().into())]);
    ExitCode::FAILURE
}

/// For the container, which has no shell and no other program.
fn ask_health() -> Result<(), Box<dyn Error>> {
    const WAIT: Duration = Duration::from_secs(3);
    let addr = env::var("NUTREEK_ADDR").unwrap_or_default();
    let addr = match &*addr {
        "" => "localhost:8080".to_owned(),
        port if port.starts_with(':') => format!("localhost{port}"),
        addr => addr.to_owned(),
    };
    let mut last: Box<dyn Error> = "no address".into();
    for mut to in addr.to_socket_addrs()? {
        // "Every address" is no destination.
        if to.ip().is_unspecified() {
            to.set_ip(if to.is_ipv4() {
                Ipv4Addr::LOCALHOST.into()
            } else {
                Ipv6Addr::LOCALHOST.into()
            });
        }
        let ask = || {
            let mut tcp = TcpStream::connect_timeout(&to, WAIT)?;
            tcp.set_read_timeout(Some(WAIT))?;
            tcp.write_all(
                b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )?;
            let mut status = [0; 12];
            tcp.read_exact(&mut status)?;
            Ok::<_, std::io::Error>(String::from_utf8_lossy(&status).into_owned())
        };
        match ask() {
            Ok(status) if status == "HTTP/1.1 200" => return Ok(()),
            Ok(status) => return Err(status.into()),
            Err(e) => last = e.into(),
        }
    }
    Err(last)
}

async fn run(allow_unreadable_sealed: bool) -> Result<(), Box<dyn Error>> {
    let config = read_config()?;
    // Before the database: a signal while it migrates stops the server after that.
    let shutdown = signal()?;
    if let Some(user) = config.skeleton {
        let why = "NUTREEK_USER_ID is set: no sign-in, never expose the port";
        log(Level::Warn, why, &[]);
        let app = nutreek_web::skeleton(Store::open(&config.db_path)?, user, &config.proxies);
        return serve(&config, app, shutdown).await;
    }

    let passkeys = config.base_url.as_deref().map(Passkeys::new).transpose()?;
    // A setup that does not work stops the start, not the first mail or sign-in.
    let operator = Egress::operator(system_roots());
    let mailer = config.smtp.clone();
    let mailer = mailer.map(|smtp| Mailer::new(smtp, operator.clone()));
    let mailer = mailer.transpose()?;
    let base_url = config.base_url.clone().unwrap_or_default();
    let provider = config.oidc.clone();
    let provider = provider.map(|oidc| Provider::new(oidc, &base_url, &operator));
    let provider = provider.transpose()?;
    let mut options = Options::new(&config.backup_dir);
    options.secret = config.secret.clone();
    options.allow_unreadable_sealed = allow_unreadable_sealed;
    if let Some(dir) = config.db_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let db = Db::open(&config.db_path, &options)?;
    let path = config.db_path.display().to_string();
    log(
        Level::Info,
        "db opened and migrated",
        &[("path", path.into())],
    );
    let closed = db.unreadable_sealed();
    let level = if closed == 0 {
        Level::Info
    } else {
        Level::Warn
    };
    let fields = [("unreadable", closed.into())];
    log(level, "sealed secrets checked", &fields);
    summary(&config);

    if !config.registration_open && db.read_blocking(users::count)? == 0 {
        let why = "registration is closed and there is no account: nobody can sign in. Set \
                   NUTREEK_REGISTRATION_OPEN=true until the first one is made";
        log(Level::Warn, why, &[]);
    }

    let mut jobs = vec![
        tokio::spawn(clean_up(db.clone())),
        tokio::spawn(private_hosts(operator, operator_hosts(&config))),
    ];
    if config.backup_enabled {
        let (dir, keep) = (config.backup_dir.clone(), config.backup_keep);
        let job = back_up(db.clone(), dir, config.backup_interval, keep);
        jobs.push(tokio::spawn(job));
    }
    let settings = Settings {
        prod: config.prod,
        passkeys,
        mail: mailer.map(Arc::new),
        base_url,
        oidc: provider.map(Arc::new),
        registration_closed: !config.registration_open,
        session_key: config.session_key.clone(),
        secret: config.secret.clone(),
        premium: config.premium,
        owner_email: config.owner_email.clone(),
        admin_token: config.admin_token.clone(),
        proxies: config.proxies.clone(),
    };
    let served = serve(&config, nutreek_web::router(db, settings), shutdown).await;
    for job in jobs {
        job.abort();
    }
    served
}

fn read_config() -> Result<Config, String> {
    let mut vars = Vec::new();
    for (name, value) in env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.starts_with("NUTREEK_") {
            let value = value.into_string();
            vars.push((
                name.clone(),
                value.map_err(|_| format!("{name}: not UTF-8"))?,
            ));
        }
    }
    let config = Config::read(vars).map_err(|errors| errors.join("; "))?;
    for name in &config.unknown {
        let fields = [("name", name.as_str().into())];
        log(Level::Warn, "unknown variable: it does nothing", &fields);
    }
    Ok(config)
}

/// What an operator should check, without secrets (11, section 4.4).
fn summary(config: &Config) {
    if config.session_key.is_none() {
        let why = "NUTREEK_SESSION_KEY is not set: the cookies of the sessions are not signed";
        log(Level::Warn, why, &[]);
    }
    let fields = [
        ("env", if config.prod { "prod" } else { "dev" }.into()),
        ("registration_open", config.registration_open.into()),
        ("backups", config.backup_enabled.into()),
        ("session_key", config.session_key.is_some().into()),
        ("secret_key", config.secret.is_some().into()),
        (
            "admin_token",
            (!config.admin_token.trim().is_empty()).into(),
        ),
        ("owner_email", (!config.owner_email.is_empty()).into()),
        ("trusted_proxies", config.proxies.to_string().into()),
        ("passkeys", config.base_url.is_some().into()),
        ("mail", config.smtp.is_some().into()),
        ("oidc", config.oidc.is_some().into()),
        ("premium", config.premium.into()),
    ];
    log(Level::Info, "settings", &fields);
}

async fn serve(
    config: &Config,
    app: axum::Router,
    shutdown: impl Future<Output = ()>,
) -> Result<(), Box<dyn Error>> {
    let listener = listen(&config.addr).await?;
    let fields = [
        ("addr", listener.local_addr()?.to_string().into()),
        ("version", VERSION.into()),
    ];
    log(Level::Info, "nutreek listening", &fields);
    let limits = Limits::default();
    Ok(nutreek_web::serve(listener, app, &config.proxies, limits, shutdown).await?)
}

/// ":8080" is every address, IPv6 included where one socket can take both.
async fn listen(addr: &str) -> std::io::Result<TcpListener> {
    if !addr.starts_with(':') {
        return TcpListener::bind(addr).await;
    }
    if !cfg!(windows)
        && let Ok(listener) = TcpListener::bind(format!("[::]{addr}")).await
    {
        return Ok(listener);
    }
    TcpListener::bind(format!("0.0.0.0{addr}")).await
}

/// Ends when the process is asked to stop.
fn signal() -> std::io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    #[cfg(unix)]
    let mut int = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    #[cfg(windows)]
    let mut int = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        #[cfg(unix)]
        tokio::select! {
            _ = int.recv() => {}
            _ = term.recv() => {}
        }
        #[cfg(windows)]
        int.recv().await;
        log(Level::Info, "shutdown requested", &[]);
    })
}

/// The hosts that the operator set, with the variable of each.
fn operator_hosts(config: &Config) -> Vec<(&'static str, String)> {
    let mail = config.smtp.as_ref().map(|s| s.host.clone());
    let issuer = config.oidc.as_ref().and_then(|o| {
        let issuer = o.issuer.parse::<Uri>().ok()?;
        issuer.host().map(str::to_owned)
    });
    let hosts = [("NUTREEK_SMTP_HOST", mail), ("NUTREEK_OIDC_ISSUER", issuer)];
    let set = hosts
        .into_iter()
        .filter_map(|(name, host)| Some((name, host?)));
    set.collect()
}

/// One warning for each that is on a private network. Apart from the start, which must not wait for
/// the DNS.
async fn private_hosts(operator: Egress, hosts: Vec<(&'static str, String)>) {
    for (name, host) in hosts {
        operator.warn_if_private(name, &host).await;
    }
}

/// Deletes the sessions that ended and the wrong passwords of a day ago, every 5 minutes as Go.
async fn clean_up(db: Db) {
    let every = Duration::from_secs(5 * 60);
    let mut ticks = interval_at(Instant::now() + every, every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        ticks.tick().await;
        let done = db.write(|tx| {
            let now = Timestamp::now();
            sessions::delete_expired(tx, now)?;
            login_failures::delete_old(tx, now)
        });
        if let Err(e) = done.await {
            let fields = [("err", e.to_string().into())];
            log(Level::Error, "expired sessions stay", &fields);
        }
    }
}

/// A backup every `every`, the first one after that time, and then the oldest ones go. One that
/// fails is logged and deletes nothing.
async fn back_up(db: Db, dir: impl AsRef<Path>, every: Duration, keep: usize) {
    let dir = dir.as_ref();
    let mut ticks = interval_at(Instant::now() + every, every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        ticks.tick().await;
        let (db, dest) = (db.clone(), backup::file_name(dir, Timestamp::now()));
        let file = dest.display().to_string();
        let dir = dir.to_owned();
        let work = move || {
            db.backup_blocking(&dest)?;
            backup::prune(&dir, keep)
        };
        let done = match tokio::task::spawn_blocking(work).await {
            Ok(done) => done.map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        match done {
            Ok(()) => log(Level::Info, "backup done", &[("dest", file.into())]),
            Err(e) => {
                let fields = [("err", e.into()), ("dest", file.into())];
                log(Level::Error, "backup failed", &fields);
            }
        }
    }
}
