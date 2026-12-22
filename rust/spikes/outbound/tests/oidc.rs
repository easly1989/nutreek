//! (b) Sign-in against a mock provider: internal/sso/ssotest in Rust, plus the cases where
//! openidconnect and go-oidc could differ. The tokens are signed by another library.

mod common;

use std::{
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{self as sig, EcdsaKeyPair, Ed25519KeyPair, KeyPair, RsaKeyPair},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use common::{Answer, Request, certificate, dns, serve};
use rsa::{pkcs8::EncodePrivateKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use spike_outbound::{
    egress::Egress,
    oidc::{Config, Identity, exchange, start},
};

static RSA: LazyLock<rsa::RsaPrivateKey> =
    LazyLock::new(|| rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap());

static OTHER_RSA: LazyLock<rsa::RsaPrivateKey> =
    LazyLock::new(|| rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap());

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
struct Shape {
    alg: &'static str,
    /// The algorithms it lists; Null leaves the list out.
    listed: Value,
    /// Added to the claims of the ID token (Null removes one), then to those of userinfo.
    token: Value,
    userinfo: Value,
    /// The client is registered as client_secret_post.
    post_only: bool,
    issuer_slash: bool,
    /// Another RSA key comes first, and the ID token does not say which one signed it.
    two_keys: bool,
    /// Userinfo is a JWT signed with this algorithm.
    signed_userinfo: Option<&'static str>,
    /// Nothing listens at the token address.
    token_down: bool,
}

impl Default for Shape {
    fn default() -> Self {
        let none = json!({});
        Self {
            alg: "RS256",
            listed: json!(["RS256"]),
            token: none.clone(),
            userinfo: none,
            post_only: false,
            issuer_slash: false,
            two_keys: false,
            signed_userinfo: None,
            token_down: false,
        }
    }
}

fn rsa_jwk(key: &rsa::RsaPrivateKey) -> Value {
    json!({"kty": "RSA", "n": B64.encode(key.n().to_bytes_be()), "e": B64.encode(key.e().to_bytes_be())})
}

/// The public key as a JWK, and the signature of `text`.
fn sign(alg: &str, text: &[u8]) -> (Value, Vec<u8>) {
    let rng = SystemRandom::new();
    let rsa_key = || {
        (
            rsa_jwk(&RSA),
            RsaKeyPair::from_pkcs8(RSA.to_pkcs8_der().unwrap().as_bytes()).unwrap(),
        )
    };
    let rsa = |padding: &'static dyn sig::RsaEncoding| {
        let (jwk, key) = rsa_key();
        let mut out = vec![0; key.public_modulus_len()];
        key.sign(padding, &rng, text, &mut out).unwrap();
        (jwk, out)
    };
    let ec = |curve: &str, at: usize| {
        let key = &EC[at];
        let (x, y) =
            key.public_key().as_ref()[1..].split_at((key.public_key().as_ref().len() - 1) / 2);
        let jwk = json!({"kty": "EC", "crv": curve, "x": B64.encode(x), "y": B64.encode(y)});
        (jwk, key.sign(&rng, text).unwrap().as_ref().to_vec())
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
            let jwk =
                json!({"kty": "OKP", "crv": "Ed25519", "x": B64.encode(ED.public_key().as_ref())});
            (jwk, ED.sign(text).as_ref().to_vec())
        }
        "HS256" => {
            let key =
                aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, "s3cret/+ é".as_bytes());
            (
                rsa_key().0,
                aws_lc_rs::hmac::sign(&key, text).as_ref().to_vec(),
            )
        }
        "none" => (rsa_key().0, vec![]),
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
    let (head, claims) = (head.to_string(), claims.to_string());
    let text = format!("{}.{}", B64.encode(head), B64.encode(claims));
    let (_, signature) = sign(alg, text.as_bytes());
    format!("{text}.{}", B64.encode(signature))
}

/// What the browser brought to /authorize.
#[derive(Default)]
struct Session {
    nonce: String,
    challenge: String,
}

fn provider(shape: &Shape, issuer: &str, session: &Mutex<Session>, r: Request) -> Answer {
    let base = issuer.trim_end_matches('/');
    let s = session.lock().unwrap();
    let person = json!({"sub": "u1", "name": "Carlo", "preferred_username": "carlo", "email": "carlo@example.test", "email_verified": true});
    let body = match r.line.as_str() {
        "GET /.well-known/openid-configuration" => merge(
            json!({
                "issuer": issuer, "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"),
                "jwks_uri": format!("{base}/jwks"), "userinfo_endpoint": format!("{base}/userinfo"),
                "response_types_supported": ["code"], "subject_types_supported": ["public"],
            }),
            &if shape.token_down {
                json!({"id_token_signing_alg_values_supported": shape.listed, "token_endpoint": "https://sso.test:1/"})
            } else {
                json!({"id_token_signing_alg_values_supported": shape.listed})
            },
        ),
        "GET /jwks" => {
            let mut keys = vec![
                merge(sign(shape.alg, b"").0, &json!({"kid": "k1", "use": "sig"})),
                merge(sign("ES256", b"").0, &json!({"kid": "k2", "use": "sig"})),
            ];
            if shape.two_keys {
                keys.insert(
                    0,
                    merge(rsa_jwk(&OTHER_RSA), &json!({"kid": "k0", "use": "sig"})),
                );
            }
            json!({"keys": keys})
        }
        "GET /userinfo" if r.header("authorization") == "Bearer access-ok" => {
            let claims = merge(person, &shape.userinfo);
            if let Some(alg) = shape.signed_userinfo {
                return (
                    200,
                    "Content-Type: application/jwt\r\n".into(),
                    jwt(alg, None, &claims),
                );
            }
            claims
        }
        "POST /token" => {
            let text = String::from_utf8(r.body.clone()).unwrap();
            let form = reqwest::Url::parse(&format!("http://x/?{text}")).unwrap();
            let field = |name: &str| {
                form.query_pairs()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default()
            };
            // RFC 6749 2.3.1: id and secret are form-encoded inside the header.
            let basic = format!("Basic {}", STANDARD.encode("nutreek:s3cret%2F%2B+%C3%A9"));
            let known = if shape.post_only {
                field("client_id") == "nutreek" && field("client_secret") == "s3cret/+ é"
            } else {
                r.header("authorization") == basic
            };
            let proof = B64.encode(digest(&SHA256, field("code_verifier").as_bytes()));
            if !known {
                // Not in the words of RFC 6749: Go tries the other way all the same.
                return (401, String::new(), String::new());
            }
            if field("code") != "good"
                || proof != s.challenge
                || field("redirect_uri") != "https://app.test/auth/oidc/callback"
            {
                return (
                    400,
                    "Content-Type: application/json\r\n".into(),
                    r#"{"error":"invalid_grant"}"#.into(),
                );
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let claims = json!({"iss": issuer, "aud": "nutreek", "iat": now, "exp": now + 3600, "nonce": s.nonce});
            let claims = merge(merge(claims, &person), &shape.token);
            let token = jwt(shape.alg, (!shape.two_keys).then_some("k1"), &claims);
            json!({"access_token": "access-ok", "token_type": "Bearer", "expires_in": 3600, "id_token": token})
        }
        _ => return (401, String::new(), String::new()),
    };
    (
        200,
        "Content-Type: application/json\r\n".into(),
        body.to_string(),
    )
}

/// One sign-in. `change` can alter code, nonce and verifier at the callback.
async fn sign_in(shape: Shape, change: impl Fn(&mut [String; 3])) -> Result<Identity, String> {
    let (root, acceptor) = certificate("sso.test");
    let session = Arc::new(Mutex::new(Session::default()));
    let issuer = Arc::new(Mutex::new(String::new()));
    let (s, i, sh) = (session.clone(), issuer.clone(), shape.clone());
    let mock = serve("127.0.0.1:0", Some(acceptor), move |r| {
        provider(&sh, &i.lock().unwrap().clone(), &s, r)
    })
    .await;
    let slash = if shape.issuer_slash { "/" } else { "" };
    *issuer.lock().unwrap() = format!("https://sso.test:{}{slash}", mock.addr.port());

    let issuer = issuer.lock().unwrap().clone();
    let cfg = Config::load(|name| {
        Some(match name {
            "NUTREEK_BASE_URL" => "https://app.test/".into(),
            "NUTREEK_OIDC_ISSUER" => format!(" {issuer} "),
            "NUTREEK_OIDC_CLIENT_ID" => "nutreek".into(),
            "NUTREEK_OIDC_CLIENT_SECRET" => "s3cret/+ é".into(),
            _ => return None,
        })
    })
    .unwrap();
    // The issuer is set by the operator: a private address is allowed, as in Go.
    let mut egress = Egress::operator(vec![root]);
    let asked = dns(&mut egress, &[&["127.0.0.1"]]);
    let http = egress.http(Duration::from_secs(10), 10).unwrap();
    let begin = start(&cfg, &http).await.map_err(|e| e.to_string())?;

    // The browser.
    let url = reqwest::Url::parse(&begin.url).unwrap();
    let query = |name: &str| {
        url.query_pairs()
            .find(|(n, _)| n == name)
            .unwrap()
            .1
            .into_owned()
    };
    assert_eq!(
        (
            url.path(),
            query("response_type").as_str(),
            query("client_id").as_str()
        ),
        ("/authorize", "code", "nutreek")
    );
    assert_eq!(
        (
            query("scope").as_str(),
            query("code_challenge_method").as_str()
        ),
        ("openid profile email", "S256")
    );
    assert_eq!(
        (query("state"), query("nonce")),
        (begin.state, begin.nonce.clone())
    );
    *session.lock().unwrap() = Session {
        nonce: query("nonce"),
        challenge: query("code_challenge"),
    };

    let mut back = ["good".to_owned(), begin.nonce, begin.verifier];
    change(&mut back);
    let result = exchange(&cfg, &http, &back[0], &back[1], &back[2])
        .await
        .map_err(|e| e.to_string());
    assert!(asked.lock().unwrap().iter().all(|name| name == "sso.test"));
    assert_eq!(
        asked.lock().unwrap().len(),
        mock.hits() + usize::from(shape.token_down), // tried once
        "a connection did not pass the guard"
    );
    if let Ok(identity) = &result {
        assert_eq!(identity.issuer, issuer);
    }
    result
}

async fn plain(shape: Shape) -> Result<Identity, String> {
    sign_in(shape, |_| {}).await
}

#[tokio::test]
async fn signs_in() {
    let with = |token: Value| Shape {
        token,
        ..Shape::default()
    };
    for (what, shape) in [
        ("email in the token", Shape::default()),
        (
            "email only in userinfo",
            with(json!({"email": null, "email_verified": null, "name": null})),
        ),
        (
            "client_secret_post",
            Shape {
                post_only: true,
                ..Shape::default()
            },
        ),
        (
            "no list of algorithms",
            Shape {
                listed: Value::Null,
                ..Shape::default()
            },
        ),
        (
            "an empty list of algorithms",
            Shape {
                listed: json!([]),
                ..Shape::default()
            },
        ),
        (
            "only HMAC in the list",
            Shape {
                listed: json!(["HS256"]),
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
            "signed userinfo, without iss and aud",
            Shape {
                signed_userinfo: Some("ES256"),
                ..with(json!({"email": null}))
            },
        ),
        (
            "an unknown algorithm in the list",
            Shape {
                listed: json!(["XX1", "RS256"]),
                ..Shape::default()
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
    ] {
        let who = plain(shape).await.unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(
            (&*who.subject, &*who.email, &*who.name),
            ("u1", "carlo@example.test", "Carlo"),
            "{what}"
        );
    }
    let who = plain(with(json!({"name": " "}))).await.unwrap();
    assert_eq!(who.name, "carlo");
    let who = plain(with(json!({"name": null, "preferred_username": null})))
        .await
        .unwrap();
    assert_eq!(who.name, "carlo@example.test");
}

#[tokio::test]
async fn refuses_what_go_refuses() {
    let with = |token: Value| Shape {
        token,
        ..Shape::default()
    };
    let no_email = json!({"email": null, "email_verified": null});
    for (what, shape, want) in [
        (
            "not verified",
            with(json!({"email_verified": false})),
            "no verified email",
        ),
        (
            "verified not said",
            with(json!({"email_verified": null})),
            "no verified email",
        ),
        (
            "verified as text",
            with(json!({"email_verified": "true"})),
            "email_verified",
        ),
        (
            "no email at all",
            Shape {
                userinfo: no_email.clone(),
                ..with(no_email.clone())
            },
            "no verified email",
        ),
        (
            "userinfo of someone else",
            Shape {
                userinfo: json!({"sub": "u2"}),
                ..with(no_email)
            },
            "ubject",
        ),
        (
            "nonce of another sign-in",
            with(json!({"nonce": "another"})),
            "nonce",
        ),
        (
            "another issuer",
            with(json!({"iss": "https://evil.test"})),
            "ssuer",
        ),
        ("another audience", with(json!({"aud": "other"})), "udience"),
        (
            "no answer at the token address",
            Shape {
                token_down: true,
                ..Shape::default()
            },
            "Request failed",
        ),
        ("expired", with(json!({"exp": 1_000_000_000})), "xpired"),
    ] {
        let error = plain(shape).await.expect_err(what);
        assert!(error.contains(want), "{what}: {error}");
    }
    for (at, what) in ["code", "nonce", "verifier"].iter().enumerate() {
        assert!(
            sign_in(Shape::default(), |back| back[at] = "x".repeat(43))
                .await
                .is_err(),
            "{what}"
        );
    }
}

/// TestProviderDownAtStart of internal/sso/sso_test.go.
#[tokio::test]
async fn provider_down_at_start() {
    let cfg = Config {
        issuer: "http://127.0.0.1:1".into(),
        client_id: "x".into(),
        client_secret: "y".into(),
        redirect_url: "https://app.test/auth/oidc/callback".into(),
    };
    let http = Egress::operator(vec![])
        .http(Duration::from_secs(10), 10)
        .unwrap();
    assert!(start(&cfg, &http).await.is_err());
}

/// The ten algorithms Go accepts (04 D-05): nine work, ES512 does not.
#[tokio::test]
async fn algorithms() {
    let shape = |alg: &'static str, listed: Value| Shape {
        alg,
        listed,
        ..Shape::default()
    };
    for alg in [
        "RS256", "RS384", "RS512", "PS256", "PS384", "PS512", "ES256", "ES384", "EdDSA",
    ] {
        plain(shape(alg, json!([alg])))
            .await
            .unwrap_or_else(|e| panic!("{alg}: {e}"));
    }
    let error = plain(shape("ES512", json!(["ES512"]))).await.unwrap_err();
    assert!(
        error.contains("Unsupported signature algorithm: ES512"),
        "{error}"
    );
    // Signed userinfo: HMAC, no signature, and a key the provider does not publish.
    for alg in ["HS256", "none", "ES384"] {
        let shape = Shape {
            signed_userinfo: Some(alg),
            token: json!({"email": null}),
            ..Shape::default()
        };
        let error = plain(shape).await.expect_err(alg);
        assert!(error.contains("invalid signature"), "{alg}: {error}");
    }
    // Refused even when the provider lists them, and an algorithm it does not list is refused.
    for (alg, listed, want) in [
        (
            "HS256",
            json!(["HS256", "RS256"]),
            "algorithm `HS256` is not one of: RS256",
        ),
        ("none", json!(["none", "RS256"]), "No signature found"),
        (
            "ES256",
            json!(["RS256"]),
            "algorithm `ES256` is not one of: RS256",
        ),
    ] {
        let error = plain(shape(alg, listed)).await.expect_err(alg);
        assert!(error.contains(want), "{alg}: {error}");
    }
}
