//! The password hashes of Go and ours, both ways: oracle/password writes the half of Go in
//! password.json and checks ours. The passwords are made up.

use nutreek_domain::password::{NOBODY, NotAHash, hash, stamp, verify};
use serde::Deserialize;

#[derive(Deserialize)]
struct Entry {
    password: String,
    hash: String,
}

#[derive(Deserialize)]
struct Recording {
    go: Vec<Entry>,
    rust: Vec<Entry>,
}

#[test]
fn go_and_rust_know_each_others_passwords() {
    let rec: Recording = serde_json::from_str(include_str!("password.json")).unwrap();
    assert!(!rec.go.is_empty() && !rec.rust.is_empty());
    for e in &rec.go {
        assert_eq!(verify(&e.password, &e.hash), Ok(true), "{:?}", e.password);
        let wrong = format!("x{}", e.password);
        assert_eq!(verify(&wrong, &e.hash), Ok(false), "{wrong:?}");
    }
    // The committed hashes are what this code makes today: Go checks those.
    for (i, e) in rec.rust.iter().enumerate() {
        assert_eq!(hash(&e.password, [i as u8; 16]), e.hash, "{:?}", e.password);
    }
}

#[test]
fn what_is_not_a_hash() {
    for text in [
        "",
        "h",
        "$2a$12$short",
        "$1$12$aaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        assert_eq!(verify("a password", text), Err(NotAHash), "{text}");
    }
    // It must cost what a real one costs, and open to nothing.
    assert!(NOBODY.starts_with("$2a$12$"));
    assert_eq!(verify("", NOBODY), Ok(false));
}

/// As `pwStamp` in internal/app/recovery_handlers.go.
#[test]
fn the_stamp_of_a_hash() {
    assert_eq!(stamp("h").len(), 16);
    assert_ne!(stamp("h"), stamp("i"));
}
