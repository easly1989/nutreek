//! Passkeys, with an authenticator in software that signs with ES256. Its keys are made up.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD as B64};
use nutreek_store::passkeys::{self as store, Passkey};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::account::{say, signed_in};
use super::second_step::{turn_on, with_key};
use super::*;
use crate::Passkeys;

const PAGE: &str = "/settings/sicurezza";
const BEGIN: &str = "/settings/security/passkeys/begin";
const FINISH: &str = "/settings/security/passkeys/finish";
const LOGIN: [&str; 2] = ["/login/passkey/begin", "/login/passkey/finish"];
const ORIGIN: &str = "https://n.example";
/// The flags of an answer: somebody is there, and was verified.
const HERE: u8 = 0x01;
const VERIFIED: u8 = 0x04;

pub(super) fn with() -> Passkeys {
    Passkeys::new(ORIGIN).unwrap()
}

fn on() -> Settings {
    Settings {
        passkeys: Some(with()),
        ..with_key()
    }
}

/// What a test calls it, and what is wrong with the key.
type Wrong = (&'static str, fn(&mut Key));

struct Key {
    key: SigningKey,
    id: Vec<u8>,
    /// The account, as the app named it when the passkey was made.
    handle: Vec<u8>,
    /// What the answers say; each test changes what it is about.
    count: u32,
    flags: u8,
    origin: &'static str,
    format: &'static str,
}

fn key(n: u8) -> Key {
    Key {
        key: SigningKey::from_slice(&[n; 32]).unwrap(),
        id: vec![n; 32],
        handle: Vec::new(),
        count: 0,
        flags: HERE | VERIFIED,
        origin: ORIGIN,
        format: "none",
    }
}

fn challenge(options: &Value) -> &str {
    options["publicKey"]["challenge"].as_str().unwrap()
}

impl Key {
    fn client(&self, kind: &str, challenge: &str) -> Vec<u8> {
        let origin = self.origin;
        let data =
            json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false });
        data.to_string().into_bytes()
    }

    fn data(&self, more: u8) -> Vec<u8> {
        let mut data = Sha256::digest("n.example").to_vec();
        data.push(self.flags | more);
        data.extend(self.count.to_be_bytes());
        data
    }

    fn answer(&self, response: Value) -> Value {
        let id = B64.encode(&self.id);
        json!({ "id": id, "rawId": id, "type": "public-key", "response": response })
    }

    /// Of a registration.
    fn made(&mut self, options: &Value) -> Value {
        let handle = options["publicKey"]["user"]["id"].as_str().unwrap();
        self.handle = B64.decode(handle).unwrap();
        let mut data = self.data(0x40);
        data.extend([0; 16]);
        data.extend((self.id.len() as u16).to_be_bytes());
        data.extend(&self.id);
        let point = self.key.verifying_key().to_sec1_point(false);
        let (x, y) = point.as_bytes()[1..].split_at(32);
        let head: [&[u8]; 4] = [
            &[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32],
            x,
            &[0x22, 0x58, 32],
            y,
        ];
        data.extend(head.concat());
        let mut object = b"\xa3cfmt".to_vec();
        object.push(0x60 + self.format.len() as u8);
        object.extend(self.format.as_bytes());
        object.extend(b"gattStmt\xa0hauthData\x58");
        object.push(data.len() as u8);
        object.extend(data);
        let client = self.client("webauthn.create", challenge(options));
        self.answer(json!({ "attestationObject": B64.encode(object), "clientDataJSON": B64.encode(client) }))
    }

    /// Of a sign-in.
    fn signed(&self, options: &Value) -> Value {
        let data = self.data(0);
        let client = self.client("webauthn.get", challenge(options));
        let signature: Signature = self.key.sign(&[&*data, &Sha256::digest(&client)].concat());
        self.answer(json!({
            "authenticatorData": B64.encode(data),
            "clientDataJSON": B64.encode(client),
            "signature": B64.encode(signature.to_der().as_bytes()),
            "userHandle": B64.encode(&self.handle),
        }))
    }
}

impl Browser<'_> {
    /// As `passkey.js` does.
    async fn json(&mut self, path: &str, body: &str) -> (u16, Value) {
        let token = self.form_token().await;
        let page = self
            .send_with("POST", path, ("x-csrf-token", &token), body)
            .await;
        assert!(page.cache.contains(&"no-store".to_owned()), "{path}");
        let json = serde_json::from_str(&page.body);
        (
            page.status,
            json.unwrap_or_else(|_| panic!("{}", page.body)),
        )
    }

    async fn begin(&mut self, path: &str) -> Value {
        let form = json!({ "name": " Phone ", "password": PASSWORD });
        let (status, options) = self.json(path, &form.to_string()).await;
        assert_eq!(status, 200, "{options}");
        options
    }

    async fn add(&mut self, key: &mut Key) -> (u16, Value) {
        let options = self.begin(BEGIN).await;
        self.json(FINISH, &key.made(&options).to_string()).await
    }

    async fn sign_in(&mut self, key: &Key) -> (u16, Value) {
        let options = self.begin(LOGIN[0]).await;
        self.json(LOGIN[1], &key.signed(&options).to_string()).await
    }
}

fn error(text: &str) -> Value {
    json!({ "error": text })
}

fn said(key: &str) -> Value {
    error(&i18n::t(Lang::En, key))
}

fn list(app: &App, user: UserId) -> Vec<Passkey> {
    app.db.read_blocking(|c| store::list(c, user)).unwrap()
}

/// With a passkey of Ada, and her browser.
async fn added(app: &Arc<App>) -> (Key, Browser<'_>) {
    let mut key = key(7);
    let mut browser = signed_in(app).await;
    let done = browser.add(&mut key).await;
    assert_eq!(done, (200, json!({ "redirect": PAGE })));
    (key, browser)
}

fn eve(app: &App) -> UserId {
    let hash = password::hash(PASSWORD, [2; 16]);
    write(app, |tx| users::create(tx, "eve@example.com", &hash, "Eve"))
}

#[test]
fn the_address_of_the_app() {
    let options = |url: &str| {
        let passkeys = Passkeys::new(url).unwrap();
        json!(passkeys.webauthn().start_authentication(&[]).0)["rpId"].clone()
    };
    for url in ["https://N.example:443/a/path/", "https://n.example"] {
        assert_eq!(options(url), "n.example", "{url}");
        let made = format!("{:?}", Passkeys::new(url).unwrap().webauthn());
        assert!(made.contains("\"https://n.example\""), "{made}");
    }
    let made = format!(
        "{:?}",
        Passkeys::new("http://localhost:8080").unwrap().webauthn()
    );
    assert!(made.contains("\"http://localhost:8080\""), "{made}");
    for url in ["http://192.0.2.1", "http://[2001:db8::1]:8080", "n.example"] {
        assert!(Passkeys::new(url).is_err(), "{url}");
    }
}

#[tokio::test]
async fn added_and_signed_in_with() {
    let (_dir, app, ada) = site(on());
    let (mut key, mut browser) = added(&app).await;
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(">Phone</b>") && page.body.contains(&say("security.flash.on")));
    assert!(page.body.contains(&say("security.passkey.unused")));
    let [row] = &list(&app, ada)[..] else {
        panic!()
    };
    assert_eq!((&row.user_handle, row.user_handle.len()), (&key.handle, 32));
    let stored: Value = serde_json::from_str(&row.credential).unwrap();
    assert_eq!(stored["attestationType"], "none");
    assert_eq!(stored["flags"]["userVerified"], true);

    // Another device, with a second step to skip; the first use has no count yet.
    turn_on(&app, ada);
    let mut phone = Browser::new(&app);
    assert!(
        phone
            .get("/login")
            .await
            .body
            .contains("data-passkey-login")
    );
    let options = phone.begin(LOGIN[0]).await;
    let before = phone.cookies["nutreek_session"].clone();
    let left = || {
        write(&app, |tx| {
            let sql = "SELECT expires_at - unixepoch() FROM user_sessions ORDER BY rowid DESC";
            Ok(tx.query_row(sql, [], |r| r.get::<_, i64>(0))?)
        })
    };
    assert!((590..=600).contains(&left()), "of nobody: {}", left());
    let done = phone
        .json(LOGIN[1], &key.signed(&options).to_string())
        .await;
    assert!(left() > 6 * 24 * 3600, "of Ada: {}", left());
    assert_eq!(done, (200, json!({ "redirect": "/" })));
    assert_ne!(phone.cookies["nutreek_session"], before);
    assert!(phone.is_in().await && phone.cookies.contains_key("nutreek_device"));

    // Also in the middle of a sign-in with the password, which ends.
    let mut desk = Browser::new(&app);
    let page = desk.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.location, "/login/2fa");
    key.count = 5;
    assert_eq!(desk.sign_in(&key).await.0, 200);
    assert_eq!(desk.get("/login/2fa").await.location, "/login");
    let [row] = &list(&app, ada)[..] else {
        panic!()
    };
    assert_eq!(row.sign_count, 5);
    assert!(row.last_used_at.is_some());
    let mut now: Value = serde_json::from_str(&row.credential).unwrap();
    assert_eq!(now["authenticator"]["signCount"].take(), 5);
    now["authenticator"]
        .as_object_mut()
        .unwrap()
        .remove("signCount");
    assert_eq!(now, stored, "the rest stays");
    let used = say("security.passkey.unused");
    assert!(!desk.get(PAGE).await.body.contains(&used));

    // A copy of the key, which has counted less.
    for count in [5, 3, 0] {
        key.count = count;
        let refused = (401, error("passkey not accepted"));
        assert_eq!(Browser::new(&app).sign_in(&key).await, refused, "{count}");
    }
    assert_eq!(list(&app, ada)[0].sign_count, 5);
}

/// What `passkey.js` and the browser are asked.
#[tokio::test]
async fn the_options() {
    let (_dir, app, _) = site(on());
    let (_, mut browser) = added(&app).await;
    let options = browser.begin(BEGIN).await;
    let ask = &options["publicKey"];
    let who = json!({ "residentKey": "required", "userVerification": "required" });
    assert_eq!(ask["authenticatorSelection"], who);
    assert_eq!(
        (&ask["timeout"], &ask["attestation"]),
        (&json!(300_000), &json!("none"))
    );
    assert_eq!(ask["excludeCredentials"][0]["id"], B64.encode([7; 32]));
    assert_eq!(ask["user"]["name"], "ada@example.com");
    let options = Browser::new(&app).begin(LOGIN[0]).await;
    let ask = &options["publicKey"];
    assert_eq!(ask["userVerification"], "required");
    assert_eq!(
        (&ask["rpId"], &ask["timeout"]),
        (&json!("n.example"), &json!(300_000))
    );
}

#[tokio::test]
async fn refused_sign_ins() {
    let (_dir, app, _) = site(on());
    let (good, _) = added(&app).await;
    let wrong: [Wrong; 7] = [
        ("signature", |k| k.key = key(8).key),
        ("handle", |k| k.handle = vec![9; 32]),
        ("no handle", |k| k.handle.clear()),
        ("unknown", |k| k.id = vec![8; 32]),
        ("not verified", |k| k.flags = HERE),
        ("backup eligible now", |k| k.flags |= 0x08),
        ("origin", |k| k.origin = "https://evil.example"),
    ];
    let refused = (401, error("passkey not accepted"));
    for (what, change) in wrong {
        let mut key = key(7);
        key.handle.clone_from(&good.handle);
        change(&mut key);
        let mut browser = Browser::new(&app);
        assert_eq!(browser.sign_in(&key).await, refused, "{what}");
        assert!(!browser.is_in().await, "{what}");
    }
    let mut browser = Browser::new(&app);
    for change in ["rawId", "type", "response"] {
        let options = browser.begin(LOGIN[0]).await;
        let mut answer = good.signed(&options);
        answer[change] = json!("x");
        let done = browser.json(LOGIN[1], &answer.to_string()).await;
        assert_eq!(done, refused, "{change}");
    }
    let options = browser.begin(LOGIN[0]).await;
    let mut answer = good.signed(&options);
    answer["response"]["userHandle"].take();
    assert_eq!(browser.json(LOGIN[1], &answer.to_string()).await, refused);

    // The same bytes written in another way: only what `passkey.js` sends is read (strict_base64).
    let ways: [fn(&[u8]) -> String; 2] = [|b| URL_SAFE.encode(b), |b| STANDARD_NO_PAD.encode(b)];
    for way in ways {
        // Not every signature is written differently.
        let (mut answer, other) = loop {
            let answer = good.signed(&browser.begin(LOGIN[0]).await);
            let sent = answer["response"]["signature"].as_str().unwrap();
            let other = way(&B64.decode(sent).unwrap());
            if other != sent {
                break (answer, other);
            }
        };
        answer["response"]["signature"] = json!(other);
        let done = browser.json(LOGIN[1], &answer.to_string()).await;
        assert_eq!(done, refused, "{other}");
    }
    assert_eq!(browser.sign_in(&good).await.0, 200, "the key was right");
}

/// Whatever the first answer was, the second one finds nothing.
#[tokio::test]
async fn a_ceremony_works_once() {
    let (_dir, app, ada) = site(on());
    let (good, mut browser) = added(&app).await;
    let mut phone = Browser::new(&app);
    let expired = (401, error("sign-in expired"));
    assert_eq!(phone.json(LOGIN[1], "{}").await, expired, "not begun");
    for first in ["{}".to_owned(), "x".repeat((64 << 10) + 1)] {
        let options = phone.begin(LOGIN[0]).await;
        let answer = good.signed(&options).to_string();
        assert_eq!(phone.json(LOGIN[1], &first).await.0, 401);
        assert_eq!(phone.json(LOGIN[1], &answer).await, expired);
    }
    let options = phone.begin(LOGIN[0]).await;
    let answer = good.signed(&options).to_string();
    phone.form_token().await;
    let mut copy = Browser::new(&app);
    copy.cookies = phone.cookies.clone();
    let (a, b) = tokio::join!(phone.json(LOGIN[1], &answer), copy.json(LOGIN[1], &answer));
    let mut both = [a.0, b.0];
    both.sort_unstable();
    assert_eq!(both, [200, 401]);

    // The same when one is added, with a sign-in begun in between.
    let options = browser.begin(BEGIN).await;
    let answer = key(8).made(&options).to_string();
    browser.begin(LOGIN[0]).await;
    let mut copy = Browser::new(&app);
    copy.cookies = browser.cookies.clone();
    let (a, b) = tokio::join!(browser.json(FINISH, &answer), copy.json(FINISH, &answer));
    let mut both = [a.0, b.0];
    both.sort_unstable();
    assert_eq!(both, [200, 401]);
    assert_eq!(list(&app, ada).len(), 2);
    let options = browser.begin(BEGIN).await;
    assert_eq!(
        browser.json(FINISH, "{}").await,
        (422, said("security.passkey.err_failed"))
    );
    let answer = key(9).made(&options).to_string();
    assert_eq!(browser.json(FINISH, &answer).await, (401, error("expired")));
}

/// The browser still has the cookie of a session that is gone, has expired or has an old password.
#[tokio::test]
async fn after_a_session_that_ended() {
    let (_dir, app, ada) = site(on());
    let (key, _) = added(&app).await;
    let other = password::hash("another made-up one", [2; 16]);
    for how in ["gone", "expired", "password"] {
        let mut browser = signed_in(&app).await;
        write(&app, |tx| match how {
            "gone" => Ok(tx.execute("DELETE FROM user_sessions", []).map(drop)?),
            "expired" => Ok(tx
                .execute("UPDATE user_sessions SET expires_at = 1", [])
                .map(drop)?),
            _ => users::set_password(tx, ada, &other),
        });
        assert!(!browser.is_in().await, "{how}");
        assert_eq!(browser.sign_in(&key).await.0, 200, "{how}");
        assert!(browser.is_in().await, "{how}");
    }
}

/// Five minutes, each on its own clock.
#[tokio::test]
async fn a_ceremony_expires() {
    let (_dir, app, ada) = site(on());
    let (good, mut browser) = added(&app).await;
    let age = |key: &str, seconds: i64| {
        write(&app, |tx| {
            let sql = "UPDATE user_sessions SET data = json_set(data, '$.' || ?1,
                replace(data ->> ?1, 'created_at\":' || (data ->> ?1 ->> ?2), 'created_at\":' || ?3))
                WHERE data ->> ?1 IS NOT NULL";
            let path = if key == "passkey_add" {
                "$.state.created_at"
            } else {
                "$.created_at"
            };
            let then = Timestamp::now().as_second() - seconds;
            assert_eq!(tx.execute(sql, (key, path, then))?, 1);
            Ok(())
        });
    };
    for (seconds, status) in [(310, 401), (290, 200)] {
        let mut phone = Browser::new(&app);
        let options = phone.begin(LOGIN[0]).await;
        age("passkey_sign_in", seconds);
        let answer = good.signed(&options).to_string();
        assert_eq!(phone.json(LOGIN[1], &answer).await.0, status);
        let options = browser.begin(BEGIN).await;
        age("passkey_add", seconds);
        let answer = key(8).made(&options).to_string();
        assert_eq!(browser.json(FINISH, &answer).await.0, status);
    }
    assert_eq!(list(&app, ada).len(), 2);
}

/// The library does not ask whose registration it is.
#[tokio::test]
async fn a_registration_of_somebody_else() {
    let (_dir, app, ada) = site(on());
    let eve = eve(&app);
    let expired = (401, error("expired"));
    let mut browser = signed_in(&app).await;
    let answer = key(8).made(&browser.begin(BEGIN).await).to_string();
    let page = browser.login("eve@example.com", PASSWORD).await;
    assert_eq!(page.location, "/");
    assert_eq!(browser.json(FINISH, &answer).await, expired);

    // Also when the session of Eve has it.
    let mut other = signed_in(&app).await;
    let answer = key(8).made(&other.begin(BEGIN).await).to_string();
    write(&app, |tx| {
        let sql = "UPDATE user_sessions SET data = json_set(data, '$.passkey_add',
            (SELECT data ->> 'passkey_add' FROM user_sessions WHERE data ->> 'passkey_add' IS NOT NULL))
            WHERE user_id = ?";
        assert_eq!(tx.execute(sql, [eve.get()])?, 1);
        Ok(())
    });
    assert_eq!(browser.json(FINISH, &answer).await, expired);

    // The account got its handle meanwhile, from another first passkey.
    let new = store::New {
        user_handle: b"another",
        credential_id: b"c",
        name: "Desk",
        credential: "{}",
        sign_count: 0,
    };
    write(&app, |tx| store::add(tx, ada, &new, Timestamp::now()));
    let failed = (422, said("security.passkey.err_failed"));
    assert_eq!(other.json(FINISH, &answer).await, failed);
    assert_eq!((list(&app, ada).len(), list(&app, eve).len()), (1, 0));
}

#[tokio::test]
async fn refused_when_added() {
    let (_dir, app, ada) = site(on());
    let mut browser = signed_in(&app).await;
    let failed = (422, said("security.passkey.err_failed"));
    let wrong: [Wrong; 3] = [
        ("format", |k| k.format = "tpm"),
        ("not verified", |k| k.flags = HERE),
        ("origin", |k| k.origin = "https://evil.example"),
    ];
    for (what, change) in wrong {
        let mut key = key(7);
        change(&mut key);
        assert_eq!(browser.add(&mut key).await, failed, "{what}");
    }
    let options = browser.begin(BEGIN).await;
    let mut answer = key(7).made(&options);
    for id in ["id", "rawId"] {
        answer[id] = json!(B64.encode([6; 32]));
    }
    assert_eq!(
        browser.json(FINISH, &answer.to_string()).await,
        failed,
        "id"
    );
    assert!(list(&app, ada).is_empty());

    // The same passkey again, for another account.
    added(&app).await;
    eve(&app);
    let mut other = Browser::new(&app);
    other.login("eve@example.com", PASSWORD).await;
    assert_eq!(other.add(&mut key(7)).await, (500, error("could not save")));
    assert_eq!(list(&app, ada).len(), 1);
}

#[tokio::test]
async fn the_name_and_the_password() {
    let (_dir, app, ada) = site(on());
    let mut browser = signed_in(&app).await;
    let name = said("security.passkey.err_name");
    let long = "è".repeat(33);
    for given in ["", " \t ", &long] {
        let form = json!({ "name": given, "password": "wrong" }).to_string();
        assert_eq!(
            browser.json(BEGIN, &form).await,
            (422, name.clone()),
            "{given}"
        );
    }
    let huge = json!({ "name": "x", "password": PASSWORD, "more": "x".repeat(64 << 10) });
    for body in ["", "[]", &huge.to_string()] {
        let bad = (400, error("bad request"));
        assert_eq!(browser.json(BEGIN, body).await, bad);
    }
    // Five passwords a minute for a session, the right ones too.
    let password = (403, said("security.flash.err_password"));
    for i in 0..6 {
        let given = if i == 5 { PASSWORD } else { "wrong" };
        let form = json!({ "name": "è".repeat(32), "password": given }).to_string();
        assert_eq!(browser.json(BEGIN, &form).await, password, "{i}");
    }

    let mut browser = signed_in(&app).await;
    for n in 0..10 {
        let new = store::New {
            user_handle: b"handle",
            credential_id: &[n],
            name: "Phone",
            credential: "{}",
            sign_count: 0,
        };
        write(&app, |tx| store::add(tx, ada, &new, Timestamp::now()));
    }
    let form = json!({ "name": "x", "password": PASSWORD }).to_string();
    let many = (422, said("security.passkey.err_many"));
    assert_eq!(browser.json(BEGIN, &form).await, many);
}

#[tokio::test]
async fn removed() {
    let (_dir, app, ada) = site(on());
    let (key, mut browser) = added(&app).await;
    browser.get(PAGE).await; // the message is shown once
    eve(&app);
    let mut other = Browser::new(&app);
    other.login("eve@example.com", PASSWORD).await;
    other.get(PAGE).await;
    let path = format!(
        "/settings/security/passkeys/{}/delete",
        list(&app, ada)[0].id
    );
    let off = say("security.flash.off");
    let right = [("password", PASSWORD)];
    let page = other.post(&path, &right).await;
    assert_eq!((page.status, &*page.location), (303, PAGE));
    assert!(
        !other.get(PAGE).await.body.contains(&off),
        "nothing was removed"
    );

    browser.post(&path, &[("password", "wrong")]).await;
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.flash.err_password")));
    assert_eq!(list(&app, ada).len(), 1);
    assert_eq!(
        browser
            .post("/settings/security/passkeys/x/delete", &right)
            .await
            .status,
        404
    );
    assert_eq!(browser.post(&path, &right).await.location, PAGE);
    assert!(browser.get(PAGE).await.body.contains(&off));
    assert!(list(&app, ada).is_empty());
    assert_eq!(Browser::new(&app).sign_in(&key).await.0, 401);
}

#[tokio::test]
async fn too_many_sign_ins_from_an_address() {
    let (_dir, app, _) = site(on());
    let (key, _) = added(&app).await;
    let mut browser = Browser::new(&app);
    let options = browser.begin(LOGIN[0]).await;
    let ip = [192, 0, 2, 1];
    for _ in 0..20 {
        assert!(app.limits.passkey.allow(ip.into(), Instant::now()));
    }
    let again = |browser: &mut Browser<'_>| {
        browser.ip = [192, 0, 2, 0];
    };
    again(&mut browser);
    let token = browser.form_token().await;
    let header = ("x-csrf-token", &*token);
    let answer = key.signed(&options).to_string();
    let page = browser.send_with("POST", LOGIN[1], header, &answer).await;
    assert_eq!(
        (page.status, page.body.contains("sign-in expired")),
        (401, true)
    );
    again(&mut browser);
    let page = browser.send_with("POST", LOGIN[0], header, "").await;
    assert_eq!(
        (page.status, page.body.contains("too many attempts")),
        (429, true)
    );
}

#[tokio::test]
async fn off_without_an_address() {
    let (_dir, app, _) = site(with_key());
    let mut browser = signed_in(&app).await;
    assert!(!browser.get(PAGE).await.body.contains("passkeys"));
    let mut stranger = Browser::new(&app);
    assert!(
        !stranger
            .get("/login")
            .await
            .body
            .contains("data-passkey-login")
    );
    assert_eq!(stranger.post(LOGIN[0], &[]).await.status, 404);
}
