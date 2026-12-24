//! One line for each event on the standard output, in the two formats of Go's `slog`: JSON in prod,
//! `key=value` in dev. Callers never pass secrets, tokens or personal data.

use std::io::Write;
use std::sync::OnceLock;

use jiff::Timestamp;
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// Nothing is written before [`init`]: the tests are silent.
static JSON: OnceLock<bool> = OnceLock::new();

/// Sets the format, and logs the panics instead of printing them.
pub fn init(json: bool) {
    let _ = JSON.set(json);
    std::panic::set_hook(Box::new(|info| {
        let what = info.payload_as_str().unwrap_or("?");
        let place = info.location().map(ToString::to_string);
        let fields = [("err", what.into()), ("at", place.into())];
        log(Level::Error, "panic", &fields);
    }));
}

pub fn log(level: Level, msg: &str, fields: &[(&str, Value)]) {
    let Some(json) = JSON.get() else { return };
    let line = line(*json, Timestamp::now(), level, msg, fields);
    // Nobody to tell when the output is closed.
    let _ = std::io::stdout().lock().write_all(line.as_bytes());
}

fn line(json: bool, now: Timestamp, level: Level, msg: &str, fields: &[(&str, Value)]) -> String {
    let level = match level {
        Level::Info => "INFO",
        Level::Warn => "WARN",
        Level::Error => "ERROR",
    };
    let first = [
        ("time", Value::from(now.to_string())),
        ("level", level.into()),
        ("msg", msg.into()),
    ];
    let parts = first.iter().chain(fields).map(|(name, value)| {
        if json {
            return format!("\"{name}\":{value}");
        }
        // Quoted when it could be taken for something else, a second line above all.
        let plain = value.as_str().filter(|s| {
            let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '=');
            !s.is_empty() && !s.contains(odd)
        });
        match plain {
            Some(text) => format!("{name}={text}"),
            None => format!("{name}={value}"),
        }
    });
    let parts: Vec<_> = parts.collect();
    if json {
        format!("{{{}}}\n", parts.join(","))
    } else {
        format!("{}\n", parts.join(" "))
    }
}

#[test]
fn both_formats() {
    let fields = [
        ("path", "/a\nlevel=ERROR".into()),
        ("status", 200.into()),
        ("addr", ":8080".into()),
    ];
    let line = |json| line(json, Timestamp::UNIX_EPOCH, Level::Info, "http", &fields);
    assert_eq!(
        line(false),
        "time=1970-01-01T00:00:00Z level=INFO msg=http path=\"/a\\nlevel=ERROR\" status=200 addr=:8080\n"
    );
    assert_eq!(
        line(true),
        "{\"time\":\"1970-01-01T00:00:00Z\",\"level\":\"INFO\",\"msg\":\"http\",\
         \"path\":\"/a\\nlevel=ERROR\",\"status\":200,\"addr\":\":8080\"}\n"
    );
}
