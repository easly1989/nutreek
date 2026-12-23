//! Web Push as internal/notify/notify.go sends it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};

use crate::{Error, Result, egress::Http, err};

/// `instance_settings`: `vapid_public`, `vapid_private`.
pub struct Vapid {
    pub public: String,
    pub private: String,
}

/// A row of `push_subscriptions`.
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

/// The most that fits in Go's record of 4096 bytes, headers included. Every payload is
/// padded to it, so the push service cannot tell messages apart by their length.
pub const MAX_PAYLOAD: usize = 4096 - 86 - 1 - 16;

/// Go accepts both base64 alphabets, with or without padding.
fn decode(text: &str) -> Result<Vec<u8>> {
    B64.decode(
        text.trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_"),
    )
    .map_err(err)
}

/// Returns true when the push service no longer knows the device.
pub async fn send(
    http: &Http,
    keys: &Vapid,
    sub: &Subscription,
    message: &serde_json::Value,
) -> Result<bool> {
    let mut payload = message.to_string().into_bytes();
    if payload.len() > MAX_PAYLOAD {
        return Err(Error("the message is too long".into()));
    }
    // web-push-native has no padding: spaces after the JSON text do the same.
    payload.resize(MAX_PAYLOAD, b' ');
    let device = p256::PublicKey::from_sec1_bytes(&decode(&sub.p256dh)?).map_err(err)?;
    let auth = decode(&sub.auth)?
        .try_into()
        .map_err(|_| Error("auth is not 16 bytes".into()))?;
    let body = web_push_native::encrypt(payload, &device, &auth).map_err(err)?;

    let request = http::Request::post(&sub.endpoint)
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("TTL", "3600")
        .header("Urgency", "normal")
        .header("Authorization", authorization(keys, &sub.endpoint)?)
        .body(body)
        .map_err(err)?;
    match http.send(request).await?.status().as_u16() {
        401 | 403 | 404 | 410 => Ok(true),
        // As Go: a redirect is not followed and counts as sent.
        status if status < 400 => Ok(false),
        status => Err(Error(format!("push service answered {status}"))),
    }
}

/// RFC 8292. Signed here and not with `with_vapid` of web-push-native, which leaves the
/// port out of `aud` and ties the 12 hours of the token to the TTL.
fn authorization(keys: &Vapid, endpoint: &str) -> Result<String> {
    let audience = reqwest::Url::parse(endpoint)
        .map_err(err)?
        .origin()
        .ascii_serialization();
    let expires =
        SystemTime::now().duration_since(UNIX_EPOCH).map_err(err)? + Duration::from_secs(12 * 3600);
    let claims = serde_json::json!({
        "aud": audience, "exp": expires.as_secs(), "sub": "https://github.com/easly1989/nutreek",
    });
    let token = format!(
        "{}.{}",
        B64.encode(r#"{"alg":"ES256","typ":"JWT"}"#),
        B64.encode(claims.to_string())
    );
    let key = SigningKey::from_slice(&decode(&keys.private)?).map_err(err)?;
    let signature: Signature = key.sign(token.as_bytes());
    Ok(format!(
        "vapid t={token}.{}, k={}",
        B64.encode(signature.to_bytes()),
        B64.encode(decode(&keys.public)?)
    ))
}
