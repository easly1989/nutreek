//! The sealed values of Go and ours, both ways: oracle/sealed writes the half of Go in sealed.json
//! and opens ours.

use nutreek_domain::sealed::{SealedError, SecretBox};
use serde::Deserialize;

#[derive(Deserialize)]
struct Entry {
    text: String,
    sealed: String,
}

#[derive(Deserialize)]
struct Recording {
    secret: String,
    go: Vec<Entry>,
    rust: Vec<Entry>,
}

#[test]
fn go_and_rust_open_each_other() {
    let rec: Recording = serde_json::from_str(include_str!("sealed.json")).unwrap();
    let sealer = SecretBox::new(&rec.secret).unwrap();
    assert!(!rec.go.is_empty() && !rec.rust.is_empty());
    for e in &rec.go {
        assert_eq!(sealer.open(&e.sealed).as_ref(), Ok(&e.text));
    }
    // The committed texts are what this code seals today: Go opens those.
    for (i, e) in rec.rust.iter().enumerate() {
        let nonce = [i as u8; 12];
        assert_eq!(sealer.seal(&e.text, nonce).as_ref(), Ok(&e.sealed));
        assert_eq!(sealer.open(&e.sealed).as_ref(), Ok(&e.text));
    }

    // Any changed character fails, and so does another key.
    let sealed = &rec.go[2].sealed;
    for i in 0..sealed.len() {
        let mut changed = sealed.clone().into_bytes();
        changed[i] = if changed[i] == b'A' { b'B' } else { b'A' };
        let changed = String::from_utf8(changed).unwrap();
        assert_eq!(sealer.open(&changed), Err(SealedError::Unreadable), "{i}");
    }
    // As in Go, line ends are skipped and the bits after the last byte do not count.
    let empty = &rec.go[0].sealed;
    assert_eq!(
        sealer.open(&empty.replace("==", "\r\n==\n")),
        Ok(String::new())
    );
    let last = empty.trim_end_matches('=');
    let next = char::from(last.as_bytes()[last.len() - 1] + 1);
    let loose = format!("{}{next}==", &last[..last.len() - 1]);
    assert_eq!(sealer.open(&loose), Ok(String::new()));

    let other = SecretBox::new("another key of the tests").unwrap();
    assert_eq!(other.open(sealed), Err(SealedError::Unreadable));
    // Sealed by Go: "caf" and the byte E9.
    let latin1 = "O2KGsF139hEFQGoGldxJraApcS0CPkXGcy90AjtOszE=";
    assert_eq!(other.open(latin1), Err(SealedError::NotText));
    assert_eq!(sealer.open(""), Err(SealedError::Unreadable));
    assert_eq!(
        SecretBox::new("15 characters..").err(),
        Some(SealedError::ShortSecret)
    );
}
