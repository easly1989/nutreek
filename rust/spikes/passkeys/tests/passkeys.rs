//! Passkeys added through the Go app, used to sign in with two Rust libraries. Needs `go`:
//! internal/app/passkey_spike_test.go makes the databases and the signed answers.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use spike_passkeys::Row;
use std::{fs, path::Path, process::Command};
use webauthn_rs::prelude::{PublicKeyCredential, Url, WebauthnBuilder, WebauthnError};

/// What webauthn-rs 0.6.3 and passkey-auth 0.3.2 answer to a sign-in that Go accepts. A version
/// that accepts more turns this red: then the note changes too.
const CASES: [(&str, &str, &str); 15] = [
    ("ES256", "ok", "ok"),
    ("ES256-synced", "ok", "ok"),
    ("ES384", "ok", "ok"),
    ("RS256", "ok", "ok"),
    ("ES512", "AuthenticationFailure", "ok"), // webauthn-rs: parsed, but always answers false
    ("EdDSA", "SshPublicKeyEDUnsupported", "ok"),
    ("RS256-3072", "COSEKeyRSANEInvalid", "ok"), // the CBOR converter takes 2048 bits only
    ("RS384", "COSEKeyInvalidType", "ok"),
    ("RS512", "COSEKeyInvalidType", "ok"),
    ("PS256", "COSEKeyInvalidType", "ok"),
    ("PS384", "COSEKeyInvalidType", "ok"),
    ("PS512", "COSEKeyInvalidType", "ok"),
    (
        "RS256-1024",
        "COSEKeyRSANEInvalid",
        "Cbor(\"rsa: modulus must be an odd 2048-4096 bit",
    ),
    (
        "RS256-4352",
        "COSEKeyRSANEInvalid",
        "Cbor(\"rsa: modulus larger than 4096 bits",
    ),
    ("PS256-longsalt", "COSEKeyInvalidType", "BadSignature"),
];

fn read_row(path: &Path) -> Row {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT user_handle, credential_id, credential, sign_count FROM passkeys",
            [],
            |r| {
                Ok(Row {
                    user_handle: r.get(0)?,
                    credential_id: r.get(1)?,
                    credential: r.get(2)?,
                    sign_count: r.get(3)?,
                })
            },
        )
        .unwrap()
}

/// The new counter and backup state, or the name of the error.
type Outcome = Result<(u32, bool), String>;

/// The sign-ins of one passkey; `refusals`: an answer and the error it must give.
fn check(
    name: &str,
    row: &mut Row,
    answers: &Value,
    verify: impl Fn(&Row, &Value) -> Outcome,
    refusals: &[(&str, &str)],
) {
    let synced = name.ends_with("-synced");
    assert_eq!(
        row.sign_count,
        if synced { 0 } else { 2 },
        "{name}: the count Go stored"
    );
    for (i, answer) in answers["next"].as_array().unwrap().iter().enumerate() {
        let want = if synced { 0 } else { 3 + i as u32 };
        assert_eq!(
            verify(row, answer),
            Ok((want, synced)),
            "{name}: sign-in {i}"
        );
        row.sign_count = want;
    }
    for (answer, want) in refusals {
        if synced && *answer == "stale" {
            continue; // no counter
        }
        let got = verify(row, &answers[answer]).unwrap_err();
        assert!(got.starts_with(want), "{name}: {answer}: {got}");
    }
    let count = if synced { 0 } else { 11 };
    assert_eq!(
        verify(row, &answers["unbacked"]),
        Ok((count, false)),
        "{name}: after the refusals; BS has changed if synced"
    );
}

#[test]
fn go_passkeys_sign_in() {
    let origin = Url::parse("https://n.test").unwrap();
    let wa = WebauthnBuilder::new("n.test", &origin)
        .unwrap()
        .build()
        .unwrap();
    let (options, state) = wa.start_discoverable_authentication().unwrap();
    let challenge = options.public_key.challenge.to_vec();

    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("go");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).unwrap();
    let go = Command::new("go")
        .args([
            "test",
            "-tags",
            "spike",
            "./internal/app",
            "-run",
            "^TestSpikePasskeys$",
            "-count=1",
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."))
        .env("CGO_ENABLED", "0") // as the app is built; CC may name the musl compiler
        .env("SPIKE_OUT", &out)
        .env("SPIKE_CHALLENGE", URL_SAFE_NO_PAD.encode(&challenge))
        .status()
        .expect("go is on the PATH");
    assert!(go.success());

    let pa = passkey_auth::Webauthn::new("n.test", "Nutreek", "https://n.test")
        .require_user_verification(true)
        .require_user_handle(true)
        .authenticator_attachment(passkey_auth::Attachment::Any);
    // Now and not before Go ran: this state expires after five minutes.
    let (_, mut pa_state) = pa.start_authentication(&[]);
    pa_state.challenge = passkey_auth::Challenge(challenge);

    let webauthn_rs = |row: &Row, answer: &Value| -> Outcome {
        let answer: PublicKeyCredential = serde_json::from_value(answer.clone()).unwrap();
        // The library's own lookup wants a UUID; the Go handle is 32 random bytes. So the
        // caller finds the row by credential id and compares the handle, as the Go app does.
        assert!(matches!(
            wa.identify_discoverable_authentication(&answer),
            Err(WebauthnError::InvalidUserUniqueId)
        ));
        assert_eq!(answer.get_user_unique_id(), Some(&row.user_handle[..]));
        row.to_webauthn_rs()
            .and_then(|c| wa.finish_discoverable_authentication_v2(&answer, state.clone(), &c))
            .map(|r| (r.counter(), r.backup_state()))
            .map_err(|e| format!("{e:?}"))
    };
    let passkey_auth = |row: &Row, answer: &Value| -> Outcome {
        let mut flat = answer["response"].clone();
        flat["id"] = json!(answer["id"]);
        let mut state = pa_state.clone();
        state.user_handle = Some(row.user_handle.clone());
        pa.finish_authentication(
            &state,
            &serde_json::from_value(flat).unwrap(),
            &row.to_passkey_auth(),
        )
        .map(|r| (r.new_counter, r.backup_state))
        .map_err(|e| format!("{e:?}"))
    };

    for (name, want, pa_want) in CASES {
        let db = out.join(format!("{name}.db"));
        let answers = fs::read(out.join(format!("{name}.json"))).unwrap();
        let mut answers: Value = serde_json::from_slice(&answers).unwrap();
        for (answer, handle) in [("no_handle", Value::Null), ("bad_handle", json!("AAAA"))] {
            answers[answer] = answers["unbacked"].clone(); // correct but for the handle, which is not signed
            answers[answer]["response"]["userHandle"] = handle;
        }
        if want == "ok" {
            let refusals = [
                ("stale", "CredentialPossibleCompromise"),
                ("be_changed", "CredentialBackupEligibilityInconsistent"),
                ("wrong_key", "AuthenticationFailure"),
            ];
            check(name, &mut read_row(&db), &answers, webauthn_rs, &refusals);
        } else {
            assert_eq!(
                webauthn_rs(&read_row(&db), &answers["next"][0]),
                Err(want.into()),
                "{name}"
            );
        }
        if pa_want == "ok" {
            let refusals = [
                ("stale", "CounterReplay"),
                ("be_changed", "BackupEligibilityChanged"),
                ("wrong_key", "BadSignature"),
                ("bad_challenge", "ChallengeMismatch"),
                ("bad_origin", "OriginMismatch"),
                ("bad_rp", "RpIdHashMismatch"),
                ("no_uv", "UserNotVerified"),
                ("no_up", "UserNotPresent"),
                ("no_handle", "UserHandleMismatch"),
                ("bad_handle", "UserHandleMismatch"),
            ];
            check(name, &mut read_row(&db), &answers, passkey_auth, &refusals);
        } else {
            let got = passkey_auth(&read_row(&db), &answers["next"][0]).unwrap_err();
            assert!(got.starts_with(pa_want), "{name}: {got}");
        }
        println!("{name}: webauthn-rs {want}, passkey-auth {pa_want}");
    }
}
