//! (a) A push with keys made by Go, read back as the browser and the push service would.
//! Needs `go` on the PATH.

mod common;

use std::{
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
};
use common::{certificate, dns, serve};
use serde_json::{Value, json};
use spike_outbound::{
    egress::Egress,
    push::{MAX_PAYLOAD, Subscription, Vapid, send},
};

/// The example of RFC 8291, appendix A: `decrypt` reads what another implementation wrote,
/// so below it can judge our own messages.
#[test]
fn decrypts_the_rfc_example() {
    let body = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS\
        6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";
    let device = B64
        .decode("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")
        .unwrap();
    let auth = B64
        .decode("BTBZMqHH6r4Tts7J_aSIgg")
        .unwrap()
        .try_into()
        .unwrap();
    let device = p256::SecretKey::from_slice(&device).unwrap();
    let text = web_push_native::decrypt(B64.decode(body).unwrap(), &device, &auth).unwrap();
    assert_eq!(text, b"When I grow up, I want to be a watermelon");
}

#[tokio::test]
async fn push_with_keys_made_by_go() {
    let out = Command::new("go")
        .args(["run", "tests/push_keys.go"])
        .output()
        .expect("go is needed");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let made: Value = serde_json::from_slice(&out.stdout).unwrap();
    let get = |name: &str| made[name].as_str().unwrap().to_owned();
    let bytes = |name: &str| B64.decode(get(name)).unwrap();
    let keys = Vapid {
        public: get("vapid_public"),
        private: get("vapid_private"),
    };

    let (root, acceptor) = certificate("push.test");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let mock = serve("127.0.0.1:0", Some(acceptor), move |r| {
        let status = r.line.trim_start_matches("POST /send/").parse().unwrap();
        log.lock().unwrap().push(r);
        (status, String::new(), String::new())
    })
    .await;
    let origin = format!("https://push.test:{}", mock.addr.port());
    let sub = |status: u16| Subscription {
        endpoint: format!("{origin}/send/{status}"),
        p256dh: get("p256dh"),
        auth: get("auth"),
    };
    let message = json!({"title": "Acqua è vita", "body": "1200 / 2000 ml", "url": "/", "tag": "nutreek-water"});

    // The real list refuses the mock, without a connection and without telling the endpoint.
    let mut egress = Egress::public(vec![root]);
    dns(&mut egress, &[&["127.0.0.1"]]);
    let http = egress.http(Duration::from_secs(5), 0).unwrap();
    let error = send(&http, &keys, &sub(201), &message)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("is not public") && !error.contains("/send/"),
        "{error}"
    );
    assert_eq!(mock.hits(), 0);

    egress.blocked = |_| false;
    let http = egress.http(Duration::from_secs(5), 0).unwrap();
    assert!(!send(&http, &keys, &sub(201), &message).await.unwrap());
    let request = seen.lock().unwrap().pop().unwrap();

    // The browser.
    assert_eq!(request.header("content-encoding"), "aes128gcm");
    assert_eq!(
        (request.header("ttl"), request.header("urgency")),
        ("3600", "normal")
    );
    assert_eq!(
        request.body.len(),
        4096,
        "as long as every push of the Go app"
    );
    let device = p256::SecretKey::from_slice(&bytes("device_private")).unwrap();
    let auth = bytes("auth").try_into().unwrap();
    let text = web_push_native::decrypt(request.body, &device, &auth).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&text).unwrap(), message);

    // The push service: the signature, checked by another library with the stored public key.
    let header = request
        .headers
        .iter()
        .find(|(n, _)| n == "authorization")
        .unwrap()
        .1
        .clone();
    let (token, key) = header
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    assert_eq!(key, keys.public);
    let (signed, signature) = token.rsplit_once('.').unwrap();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, bytes("vapid_public"))
        .verify(signed.as_bytes(), &B64.decode(signature).unwrap())
        .unwrap();
    let claims: Value =
        serde_json::from_slice(&B64.decode(signed.split_once('.').unwrap().1).unwrap()).unwrap();
    assert_eq!(
        (&claims["aud"], &claims["sub"]),
        (
            &json!(origin),
            &json!("https://github.com/easly1989/nutreek")
        )
    );
    let left = claims["exp"].as_u64().unwrap()
        - SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
    assert!((12 * 3600 - 60..=12 * 3600).contains(&left));

    // Answers, the other base64 spelling, and the size limit.
    for (status, gone) in [
        (200, false),
        (302, false),
        (401, true),
        (403, true),
        (404, true),
        (410, true),
    ] {
        assert_eq!(
            send(&http, &keys, &sub(status), &message).await.unwrap(),
            gone,
            "{status}"
        );
    }
    assert!(send(&http, &keys, &sub(500), &message).await.is_err());
    let padded = Subscription {
        p256dh: STANDARD.encode(bytes("p256dh")),
        auth: STANDARD.encode(bytes("auth")),
        ..sub(201)
    };
    assert!(!send(&http, &keys, &padded, &message).await.unwrap());
    assert!(
        send(&http, &keys, &sub(201), &json!("x".repeat(MAX_PAYLOAD)))
            .await
            .is_err()
    );
}
