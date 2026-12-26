//! A provider on this machine, as internal/sso/ssotest, and the cases where `openidconnect` and Go could
//! differ. Another library signs the tokens. The secret is made up.

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeySize;
use aws_lc_rs::signature::{self as sig, EcdsaKeyPair, Ed25519KeyPair, KeyPair, RsaKeyPair};
use aws_lc_rs::{digest, hmac};
use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response as Answer};
use base64::engine::general_purpose::STANDARD;
use url::Url;

use super::*;

const SECRET: &str = "s3cret/+ é";
pub(crate) const HOME: &str = "https://app.test";

static RSA: LazyLock<[RsaKeyPair; 2]> =
    LazyLock::new(|| [0, 1].map(|_| RsaKeyPair::generate(KeySize::Rsa2048).unwrap()));
static EC: LazyLock<[EcdsaKeyPair; 3]> = LazyLock::new(|| {
    [
        &sig::ECDSA_P256_SHA256_FIXED_SIGNING,
        &sig::ECDSA_P384_SHA384_FIXED_SIGNING,
        &sig::ECDSA_P521_SHA512_FIXED_SIGNING,
    ]
    .map(|kind| EcdsaKeyPair::generate(kind).unwrap())
});
static ED: LazyLock<Ed25519KeyPair> = LazyLock::new(|| Ed25519KeyPair::generate().unwrap());

/// How the provider answers. The default is a normal sign-in.
#[derive(Clone)]
pub(crate) struct Shape {
    alg: &'static str,
    /// Added to its description of itself (null removes a field).
    document: Value,
    /// Added to the claims of the ID token, and to those of userinfo.
    pub token: Value,
    pub userinfo: Value,
    /// It takes the secret in the form only.
    post_only: bool,
    issuer_slash: bool,
    /// Another RSA key comes first, and the ID token does not say which one signed it.
    two_keys: bool,
    /// Userinfo is a JWT signed with this algorithm.
    signed_userinfo: Option<&'static str>,
    /// Where it sends who asks for a token.
    token_moved: Option<String>,
    /// How long each answer takes.
    pub slow: Duration,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            alg: "RS256",
            document: json!({}),
            token: json!({}),
            userinfo: json!({}),
            post_only: false,
            issuer_slash: false,
            two_keys: false,
            signed_userinfo: None,
            token_moved: None,
            slow: Duration::ZERO,
        }
    }
}

fn with(token: Value) -> Shape {
    Shape {
        token,
        ..Shape::default()
    }
}

fn encode(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn rsa_jwk(key: &RsaKeyPair) -> Value {
    let key = key.public_key();
    let (n, e) = (key.modulus(), key.exponent());
    json!({"kty": "RSA", "n": encode(n.big_endian_without_leading_zero()),
           "e": encode(e.big_endian_without_leading_zero())})
}

/// The public key as a JWK, and the signature of `text`.
fn sign(alg: &str, text: &[u8]) -> (Value, Vec<u8>) {
    let rng = SystemRandom::new();
    let rsa = |padding: &'static dyn sig::RsaEncoding| {
        let mut out = vec![0; RSA[0].public_modulus_len()];
        RSA[0].sign(padding, &rng, text, &mut out).unwrap();
        (rsa_jwk(&RSA[0]), out)
    };
    let ec = |curve: &str, at: usize| {
        let point = &EC[at].public_key().as_ref()[1..];
        let (x, y) = point.split_at(point.len() / 2);
        let jwk = json!({"kty": "EC", "crv": curve, "x": encode(x), "y": encode(y)});
        (jwk, EC[at].sign(&rng, text).unwrap().as_ref().to_vec())
    };
    match alg {
        "RS256" => rsa(&sig::RSA_PKCS1_SHA256),
        "RS384" => rsa(&sig::RSA_PKCS1_SHA384),
        "RS512" => rsa(&sig::RSA_PKCS1_SHA512),
        "PS256" => rsa(&sig::RSA_PSS_SHA256),
        "PS384" => rsa(&sig::RSA_PSS_SHA384),
        "PS512" => rsa(&sig::RSA_PSS_SHA512),
        "ES256" => ec("P-256", 0),
        "ES384" => ec("P-384", 1),
        "ES512" => ec("P-521", 2),
        "EdDSA" => {
            let x = encode(ED.public_key().as_ref());
            let jwk = json!({"kty": "OKP", "crv": "Ed25519", "x": x});
            (jwk, ED.sign(text).as_ref().to_vec())
        }
        "HS256" => {
            let key = hmac::Key::new(hmac::HMAC_SHA256, SECRET.as_bytes());
            let signature = hmac::sign(&key, text).as_ref().to_vec();
            (rsa_jwk(&RSA[0]), signature)
        }
        "none" => (rsa_jwk(&RSA[0]), Vec::new()),
        _ => panic!("{alg}"),
    }
}

fn merge(mut claims: Value, extra: &Value) -> Value {
    for (name, value) in extra.as_object().unwrap() {
        claims[name] = value.clone();
    }
    claims.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    claims
}

fn jwt(alg: &str, kid: Option<&str>, claims: &Value) -> String {
    let head = merge(json!({"alg": alg, "typ": "JWT"}), &json!({"kid": kid}));
    let text = format!(
        "{}.{}",
        encode(head.to_string()),
        encode(claims.to_string())
    );
    let (_, signature) = sign(alg, text.as_bytes());
    format!("{text}.{}", encode(signature))
}

/// What the browser brought to the provider.
#[derive(Default)]
struct Asked {
    nonce: String,
    challenge: String,
}

struct State {
    shape: Shape,
    asked: Asked,
    issuer: String,
    tokens: usize,
    /// How often for the description of itself.
    described: usize,
}

#[derive(Clone)]
pub(crate) struct Fake(Arc<Mutex<State>>);

impl Fake {
    pub async fn new(shape: Shape) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slash = if shape.issuer_slash { "/" } else { "" };
        let fake = Self(Arc::new(Mutex::new(State {
            shape,
            asked: Asked::default(),
            issuer: format!("http://{}{slash}", listener.local_addr().unwrap()),
            tokens: 0,
            described: 0,
        })));
        let state = fake.clone();
        let answer = async move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let answer = state.answer(&format!("{method} {}", uri.path()), &headers, &body);
            let slow = state.0.lock().unwrap().shape.slow;
            tokio::time::sleep(slow).await;
            answer
        };
        let routes = Router::new().fallback(answer);
        tokio::spawn(async move { axum::serve(listener, routes).await });
        fake
    }

    pub fn change(&self, f: impl FnOnce(&mut Shape)) {
        f(&mut self.0.lock().unwrap().shape);
    }

    /// How often it was asked for a token.
    pub fn tokens(&self) -> usize {
        self.0.lock().unwrap().tokens
    }

    pub fn described(&self) -> usize {
        self.0.lock().unwrap().described
    }

    pub fn provider(&self, auto_create: bool) -> Arc<Provider> {
        provider(&self.0.lock().unwrap().issuer, auto_create)
    }

    /// What a person who signs in there does: `url` is where the app sent the browser. The address the
    /// browser is sent back to, without its host.
    pub fn approve(&self, url: &str) -> String {
        let url = Url::parse(url).unwrap();
        let query = |name: &str| {
            let mut pairs = url.query_pairs();
            pairs.find(|(n, _)| n == name).unwrap().1.into_owned()
        };
        assert_eq!(url.path(), "/authorize");
        for (name, value) in [
            ("response_type", "code"),
            ("client_id", "nutreek"),
            ("scope", "openid profile email"),
            ("code_challenge_method", "S256"),
            ("redirect_uri", "https://app.test/auth/oidc/callback"),
        ] {
            assert_eq!(query(name), value, "{name}");
        }
        self.0.lock().unwrap().asked = Asked {
            nonce: query("nonce"),
            challenge: query("code_challenge"),
        };
        format!("/auth/oidc/callback?code=good&state={}", query("state"))
    }

    fn answer(&self, line: &str, headers: &HeaderMap, body: &[u8]) -> Answer {
        let mut state = self.0.lock().unwrap();
        let State { shape, issuer, .. } = &*state;
        let base = issuer.trim_end_matches('/');
        let sent = headers.get("authorization");
        let sent = sent.map_or("", |v| v.to_str().unwrap());
        let person = json!({"sub": "u1", "name": "Ada", "preferred_username": "ada-l",
                            "email": "ada@example.com", "email_verified": true});
        let key = |key: Value, kid: &str| merge(key, &json!({"kid": kid, "use": "sig"}));
        let body = match line {
            "GET /.well-known/openid-configuration" => {
                let at = |path: &str| format!("{base}/{path}");
                let document = json!({
                    "issuer": issuer, "authorization_endpoint": at("authorize"),
                    "token_endpoint": at("token"), "jwks_uri": at("jwks"),
                    "userinfo_endpoint": at("userinfo"), "response_types_supported": ["code"],
                    "subject_types_supported": ["public"],
                    "id_token_signing_alg_values_supported": [shape.alg],
                });
                let document = merge(document, &shape.document);
                state.described += 1;
                document
            }
            "GET /jwks" => {
                let mut keys = vec![
                    key(sign(shape.alg, b"").0, "k1"),
                    key(sign("ES256", b"").0, "k2"),
                ];
                if shape.two_keys {
                    keys.insert(0, key(rsa_jwk(&RSA[1]), "k0"));
                }
                json!({ "keys": keys })
            }
            "GET /userinfo" if sent == "Bearer access-ok" => {
                let claims = merge(person, &shape.userinfo);
                if let Some(alg) = shape.signed_userinfo {
                    let kind = [("content-type", "application/jwt")];
                    return (kind, jwt(alg, None, &claims)).into_response();
                }
                claims
            }
            "POST /token" => {
                if let Some(to) = shape.token_moved.clone() {
                    state.tokens += 1;
                    let to = [("location", to)];
                    return (StatusCode::TEMPORARY_REDIRECT, to).into_response();
                }
                let form: Vec<_> = form_urlencoded::parse(body).collect();
                let field = |name: &str| {
                    let found = form.iter().find(|(n, _)| n == name);
                    found.map_or("", |(_, value)| value)
                };
                // RFC 6749 2.3.1: id and secret are form-encoded inside the header.
                let basic = format!("Basic {}", STANDARD.encode("nutreek:s3cret%2F%2B+%C3%A9"));
                let known = if shape.post_only {
                    field("client_id") == "nutreek" && field("client_secret") == SECRET
                } else {
                    sent == basic
                };
                let verifier = field("code_verifier").as_bytes();
                let proof = encode(digest::digest(&digest::SHA256, verifier));
                let right = field("code") == "good"
                    && proof == state.asked.challenge
                    && field("redirect_uri") == "https://app.test/auth/oidc/callback";
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                let now = now.as_secs();
                let claims = json!({"iss": issuer, "aud": "nutreek", "iat": now, "exp": now + 3600,
                                    "nonce": state.asked.nonce});
                let claims = merge(merge(claims, &person), &shape.token);
                let kid = (!shape.two_keys).then_some("k1");
                let token = jwt(shape.alg, kid, &claims);
                state.tokens += 1;
                if !known {
                    // Not in the words of RFC 6749: the other way is tried all the same.
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                if !right {
                    let error = json!({"error": "invalid_grant"}).to_string();
                    let kind = [("content-type", "application/json")];
                    return (StatusCode::BAD_REQUEST, kind, error).into_response();
                }
                json!({"access_token": "access-ok", "token_type": "Bearer", "id_token": token})
            }
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        let kind = [("content-type", "application/json")];
        (kind, body.to_string()).into_response()
    }
}

/// With `issuer`, which nobody asks before a sign-in.
pub(crate) fn provider(issuer: &str, auto_create: bool) -> Arc<Provider> {
    let config = Oidc {
        issuer: issuer.into(),
        client_id: "nutreek".into(),
        client_secret: SECRET.into(),
        name: "Casa".into(),
        auto_create,
    };
    let provider = Provider::new(config, HOME, &Egress::operator(vec![]));
    Arc::new(provider.unwrap())
}

/// One sign-in. `change` can alter the code, and what was kept.
async fn sign_in(
    shape: Shape,
    change: impl FnOnce(&mut String, &mut Trip),
) -> std::result::Result<Option<Identity>, String> {
    let fake = Fake::new(shape).await;
    let provider = fake.provider(false);
    let (url, mut trip) = provider.start().await.map_err(|e| e.to_string())?;
    let back = fake.approve(&url);
    assert!(back.ends_with(&format!("&state={}", trip.state)));
    let mut code = "good".to_owned();
    change(&mut code, &mut trip);
    let person = provider.exchange(code, trip).await;
    person.map_err(|e| e.to_string())
}

async fn plain(shape: Shape) -> std::result::Result<Option<Identity>, String> {
    sign_in(shape, |_, _| {}).await
}

#[tokio::test]
async fn who_signs_in() {
    let no_email = json!({"email": null, "email_verified": null, "name": null});
    for (what, shape) in [
        ("email in the token", Shape::default()),
        ("email only in userinfo", with(no_email)),
        (
            "the secret in the form",
            Shape {
                post_only: true,
                ..Shape::default()
            },
        ),
        (
            "no lists at all",
            Shape {
                document: json!({"id_token_signing_alg_values_supported": null,
                    "response_types_supported": null, "subject_types_supported": null}),
                ..Shape::default()
            },
        ),
        (
            "only HMAC in the list",
            Shape {
                document: json!({"id_token_signing_alg_values_supported": ["HS256"]}),
                ..Shape::default()
            },
        ),
        (
            "an unknown algorithm in the list",
            Shape {
                document: json!({"id_token_signing_alg_values_supported": ["XX1", "RS256"]}),
                ..Shape::default()
            },
        ),
        (
            "two keys that fit, no kid",
            Shape {
                two_keys: true,
                ..Shape::default()
            },
        ),
        (
            "signed userinfo",
            Shape {
                signed_userinfo: Some("ES256"),
                ..with(json!({"email": null}))
            },
        ),
        (
            "issuer with a final slash",
            Shape {
                issuer_slash: true,
                ..Shape::default()
            },
        ),
        (
            "another audience too",
            with(json!({"aud": ["nutreek", "account"]})),
        ),
        (
            "updated_at as text",
            with(json!({"updated_at": "2026-01-02T03:04:05.000Z"})),
        ),
        ("spaces around", with(json!({"email": " ada@example.com "}))),
    ] {
        let who = plain(shape).await.unwrap_or_else(|e| panic!("{what}: {e}"));
        let who = who.expect(what);
        let got = (&*who.subject, &*who.email, &*who.name);
        assert_eq!(got, ("u1", "ada@example.com", "Ada"), "{what}");
    }
    for (change, name) in [
        (json!({"name": " "}), "ada-l"),
        (
            json!({"name": null, "preferred_username": null}),
            "ada@example.com",
        ),
    ] {
        let who = plain(with(change)).await.unwrap().unwrap();
        assert_eq!(who.name, name);
    }
}

#[tokio::test]
async fn no_verified_email() {
    let none = json!({"email": null, "email_verified": null});
    for (what, shape) in [
        ("not verified", with(json!({"email_verified": false}))),
        ("not said", with(json!({"email_verified": null}))),
        (
            "no email at all",
            Shape {
                userinfo: none.clone(),
                ..with(none)
            },
        ),
    ] {
        assert_eq!(plain(shape).await, Ok(None), "{what}");
    }
}

#[tokio::test]
async fn what_is_refused() {
    for (what, shape, want) in [
        (
            "verified as text",
            with(json!({"email_verified": "true"})),
            "email_verified",
        ),
        (
            "userinfo of someone else",
            Shape {
                userinfo: json!({"sub": "u2"}),
                ..with(json!({"email": null}))
            },
            "ubject",
        ),
        (
            "the nonce of another sign-in",
            with(json!({"nonce": "another"})),
            "nonce",
        ),
        (
            "another issuer",
            with(json!({"iss": "https://evil.test"})),
            "ssuer",
        ),
        ("another audience", with(json!({"aud": "other"})), "udience"),
        ("expired", with(json!({"exp": 1_000_000_000})), "xpired"),
        ("an empty subject", with(json!({"sub": ""})), "names nobody"),
        (
            "a description of another issuer",
            Shape {
                document: json!({"issuer": "https://evil.test"}),
                ..Shape::default()
            },
            "another issuer",
        ),
    ] {
        let error = plain(shape).await.expect_err(what);
        assert!(error.contains(want), "{what}: {error}");
    }
    let other = || "x".repeat(43);
    type Change = fn(&mut String, &mut Trip, String);
    let changes: [(_, Change); 3] = [
        ("code", |code, _, x| *code = x),
        ("nonce", |_, trip, x| trip.nonce = x),
        ("verifier", |_, trip, x| trip.verifier = x),
    ];
    for (what, change) in changes {
        let done = sign_in(Shape::default(), |code, trip| change(code, trip, other())).await;
        assert!(done.is_err(), "{what}");
    }
}

/// The secret goes the second way only after a no: without an answer the code may be used up. Nor when the
/// no is about the code.
#[tokio::test]
async fn how_often_a_code_is_sent() {
    for (post_only, token, code, want) in [
        (true, json!({}), "good", 2),
        (false, json!({}), "good", 1),
        (false, json!({}), "bad", 1),
        (false, json!({"nonce": "another"}), "good", 1),
    ] {
        let fake = Fake::new(Shape {
            post_only,
            ..with(token)
        })
        .await;
        let provider = fake.provider(false);
        let (url, trip) = provider.start().await.unwrap();
        fake.approve(&url);
        let _ = provider.exchange(code.into(), trip).await;
        assert_eq!(fake.tokens(), want);
    }
}

/// The secret stays with the address that the provider named: a redirect of it is not followed (DV-124).
#[tokio::test]
async fn a_token_address_that_moved() {
    let other = Fake::new(Shape::default()).await;
    let to = format!("{}/token", other.0.lock().unwrap().issuer);
    let fake = Fake::new(Shape {
        token_moved: Some(to),
        ..Shape::default()
    })
    .await;
    let provider = fake.provider(false);
    let (url, trip) = provider.start().await.unwrap();
    fake.approve(&url);
    assert!(provider.exchange("good".into(), trip).await.is_err());
    assert_eq!((fake.tokens(), other.tokens()), (1, 0));
}

/// Anybody can send starts and callbacks: a provider that does not answer holds 8 calls and not more, and
/// one that does gets to all of them (DV-119).
#[tokio::test]
async fn calls_at_once() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", silent.local_addr().unwrap());
    let provider = provider(&issuer, false);
    let mut asking = tokio::task::JoinSet::new();
    for i in 0..20 {
        let provider = provider.clone();
        asking.spawn(async move {
            let trip = Trip {
                state: String::new(),
                nonce: String::new(),
                verifier: String::new(),
            };
            match i % 2 {
                0 => provider.start().await.is_ok(),
                _ => provider.exchange("x".into(), trip).await.is_ok(),
            }
        });
    }
    let calls = AtomicUsize::new(0);
    let count = async {
        let mut open = Vec::new();
        loop {
            open.push(silent.accept().await.unwrap());
            calls.fetch_add(1, Ordering::Relaxed);
        }
    };
    let _ = timeout(Duration::from_secs(1), count).await;
    assert_eq!(calls.into_inner(), 8);

    let fake = Fake::new(Shape::default()).await;
    let provider = fake.provider(false);
    let mut asking = tokio::task::JoinSet::new();
    for _ in 0..20 {
        let provider = provider.clone();
        asking.spawn(async move { provider.start().await.is_ok() });
    }
    assert!(asking.join_all().await.into_iter().all(|ok| ok));
}

#[tokio::test]
async fn a_provider_that_is_down() {
    assert!(provider("http://127.0.0.1:9", false).start().await.is_err());
}

/// The ten algorithms of Go: nine work, ES512 does not (DV-122).
#[tokio::test]
async fn algorithms() {
    let shape = |alg, listed: &[&str]| Shape {
        alg,
        document: json!({"id_token_signing_alg_values_supported": listed}),
        ..Shape::default()
    };
    for alg in [
        "RS256", "RS384", "RS512", "PS256", "PS384", "PS512", "ES256", "ES384", "EdDSA",
    ] {
        let who = plain(shape(alg, &[alg])).await;
        assert!(matches!(who, Ok(Some(_))), "{alg}: {who:?}");
    }
    // Refused even when the provider lists them, and so is one it does not list.
    for (alg, listed, want) in [
        ("ES512", &["ES512"][..], "Unsupported signature algorithm"),
        ("HS256", &["HS256", "RS256"], "is not one of: RS256"),
        ("none", &["none", "RS256"], "No signature found"),
        ("ES256", &["RS256"], "is not one of: RS256"),
    ] {
        let error = plain(shape(alg, listed)).await.expect_err(alg);
        assert!(error.contains(want), "{alg}: {error}");
    }
    // Signed userinfo: HMAC, no signature, and a key the provider does not publish.
    for alg in ["HS256", "none", "ES384"] {
        let shape = Shape {
            signed_userinfo: Some(alg),
            ..with(json!({"email": null}))
        };
        let error = plain(shape).await.expect_err(alg);
        assert!(error.contains("invalid signature"), "{alg}: {error}");
    }
}
