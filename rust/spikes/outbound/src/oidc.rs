//! internal/sso/sso.go on openidconnect.

use std::sync::atomic::{AtomicBool, Ordering};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use http::{HeaderValue, header::CONTENT_TYPE};
use openidconnect::{
    AuthType, AuthorizationCode, ClaimsVerificationError, ClientId, ClientSecret, CsrfToken,
    JsonWebKey, JsonWebKeySet, Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, Scope, SignatureVerificationError as BadSignature, TokenResponse,
    core::{
        CoreAuthenticationFlow, CoreClient, CoreIdTokenVerifier, CoreJsonWebKeySet,
        CoreJwsSigningAlgorithm as Alg, CoreProviderMetadata, CoreUserInfoClaims,
    },
};

use crate::{Error, Result, egress::Http, err};

pub struct Config {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_url: String,
}

impl Config {
    /// The variables of internal/config/config.go. `NUTREEK_OIDC_NAME` and
    /// `NUTREEK_OIDC_AUTO_CREATE` are not sent to the provider.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let need = |name| {
            get(name)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| Error(format!("{name} is not set")))
        };
        Ok(Self {
            issuer: need("NUTREEK_OIDC_ISSUER")?.trim().into(),
            client_id: need("NUTREEK_OIDC_CLIENT_ID")?.trim().into(),
            client_secret: need("NUTREEK_OIDC_CLIENT_SECRET")?,
            redirect_url: format!(
                "{}/auth/oidc/callback",
                need("NUTREEK_BASE_URL")?.trim().trim_end_matches('/')
            ),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Identity {
    pub issuer: String,
    pub subject: String,
    pub email: String,
    pub name: String,
}

/// Where the browser goes, and what the session keeps until the callback.
pub struct Start {
    pub url: String,
    pub state: String,
    pub nonce: String,
    pub verifier: String,
}

/// `CoreProviderMetadata::discover_async` refuses a provider that does not list its
/// algorithms; Go then assumes RS256.
async fn discover(cfg: &Config, http: &Http) -> Result<CoreProviderMetadata> {
    let url = format!(
        "{}/.well-known/openid-configuration",
        cfg.issuer.trim_end_matches('/')
    );
    let answer = http
        .send(http::Request::get(url).body(Vec::new()).map_err(err)?)
        .await?;
    if answer.status() != 200 {
        return Err(Error(format!("discovery answered {}", answer.status())));
    }
    let mut doc: serde_json::Value = serde_json::from_slice(answer.body()).map_err(err)?;
    if doc["issuer"] != cfg.issuer {
        return Err(Error("discovery is about another issuer".into()));
    }
    if doc["id_token_signing_alg_values_supported"].is_null() {
        doc["id_token_signing_alg_values_supported"] = serde_json::json!(["RS256"]);
    }
    let doc: CoreProviderMetadata = serde_json::from_value(doc).map_err(err)?;
    let keys = JsonWebKeySet::fetch_async(doc.jwks_uri(), &|r| http.send(r))
        .await
        .map_err(err)?;
    Ok(doc.set_jwks(keys))
}

pub async fn start(cfg: &Config, http: &Http) -> Result<Start> {
    let client = CoreClient::from_provider_metadata(
        discover(cfg, http).await?,
        ClientId::new(cfg.client_id.clone()),
        None,
    )
    .set_redirect_uri(RedirectUrl::new(cfg.redirect_url.clone()).map_err(err)?);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state, nonce) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .add_scopes(["profile", "email"].map(|s| Scope::new(s.into())))
        .set_pkce_challenge(challenge)
        .url();
    Ok(Start {
        url: url.into(),
        state: state.into_secret(),
        nonce: nonce.secret().clone(),
        verifier: verifier.into_secret(),
    })
}

fn asymmetric(alg: &Alg) -> bool {
    !matches!(
        alg,
        Alg::HmacSha256 | Alg::HmacSha384 | Alg::HmacSha512 | Alg::None
    )
}

/// As go-oidc: a signed answer needs a valid signature of the provider, with any asymmetric
/// algorithm, and nothing on issuer or audience; other types are read as JSON. The crate
/// allows only RS256 here and has no setting for it, so it gets the content already checked.
async fn user_info(
    http: &Http,
    keys: &CoreJsonWebKeySet,
    request: http::Request<Vec<u8>>,
) -> Result<http::Response<Vec<u8>>> {
    let mut answer = http.send(request).await?;
    let kind = answer.headers().get(CONTENT_TYPE);
    let kind = kind.and_then(|k| k.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    if answer.status() == 200 && kind.eq_ignore_ascii_case("application/jwt") {
        let payload = verify(keys, answer.body())
            .ok_or_else(|| Error("invalid signature of the userinfo answer".into()))?;
        *answer.body_mut() = payload;
    }
    let json = HeaderValue::from_static("application/json");
    answer.headers_mut().insert(CONTENT_TYPE, json);
    Ok(answer)
}

/// The payload of a JWT signed with one of `keys`.
fn verify(keys: &CoreJsonWebKeySet, jwt: &[u8]) -> Option<Vec<u8>> {
    let (signed, signature) = std::str::from_utf8(jwt).ok()?.trim().rsplit_once('.')?;
    let (head, payload) = signed.split_once('.')?;
    let head: serde_json::Value = serde_json::from_slice(&B64.decode(head).ok()?).ok()?;
    let alg: Alg = serde_json::from_value(head["alg"].clone()).ok()?;
    if !asymmetric(&alg) || !head["crit"].is_null() {
        return None;
    }
    let (kid, signature) = (head["kid"].as_str(), B64.decode(signature).ok()?);
    keys.keys()
        .iter()
        .filter(|key| kid.is_none_or(|kid| key.key_id().is_some_and(|id| **id == kid)))
        .any(|key| (key.verify_signature(&alg, signed.as_bytes(), &signature)).is_ok())
        .then(|| B64.decode(payload).ok())?
}

/// Trades the code for the identity. The keys are read again each time, so a provider that
/// changes them keeps working: the crate itself never reloads them.
pub async fn exchange(
    cfg: &Config,
    http: &Http,
    code: &str,
    nonce: &str,
    verifier: &str,
) -> Result<Identity> {
    let meta = discover(cfg, http).await?;
    // Never HMAC or `none`, whatever the provider lists. The crate alone allows only RS256.
    let mut algorithms: Vec<Alg> = (meta.id_token_signing_alg_values_supported().iter())
        .filter(|a| asymmetric(a))
        .cloned()
        .collect();
    if algorithms.is_empty() {
        algorithms.push(Alg::RsaSsaPkcs1V15Sha256); // as Go
    }
    let (keys, issuer) = (meta.jwks().clone(), meta.issuer().clone());
    let client = CoreClient::from_provider_metadata(
        meta,
        ClientId::new(cfg.client_id.clone()),
        Some(ClientSecret::new(cfg.client_secret.clone())),
    )
    .set_redirect_uri(RedirectUrl::new(cfg.redirect_url.clone()).map_err(err)?);

    // golang.org/x/oauth2 tries the header, then the form: clients registered as
    // client_secret_post work today without a setting. Only when the server refused, in
    // whatever words: after a success or without an answer the code may be used up.
    let refused = AtomicBool::new(false);
    let ask = async |r| {
        let answer = http.send(r).await?;
        let error = serde_json::from_slice::<serde_json::Value>(answer.body())
            .is_ok_and(|body| body["error"].is_string());
        refused.store(error || !answer.status().is_success(), Ordering::Relaxed);
        Ok::<_, Error>(answer)
    };
    let mut token = Err(Error(String::new()));
    for style in [AuthType::BasicAuth, AuthType::RequestBody] {
        refused.store(false, Ordering::Relaxed);
        token = client
            .clone()
            .set_auth_type(style)
            .exchange_code(AuthorizationCode::new(code.into()))
            .map_err(err)?
            .set_pkce_verifier(PkceCodeVerifier::new(verifier.into()))
            .request_async(&ask)
            .await
            .map_err(err);
        if !refused.load(Ordering::Relaxed) {
            break;
        }
    }
    let token = token?;
    let id_token = token
        .id_token()
        .ok_or_else(|| Error("no id_token in the answer".into()))?;
    // As go-oidc, every key that fits is tried: the crate refuses a token without `kid` when
    // the provider has two such keys.
    let nonce = Nonce::new(nonce.into());
    let mut claims = Err(ClaimsVerificationError::SignatureVerification(
        BadSignature::NoMatchingKey,
    ));
    for key in keys.keys() {
        let check = CoreIdTokenVerifier::new_confidential_client(
            ClientId::new(cfg.client_id.clone()),
            ClientSecret::new(cfg.client_secret.clone()),
            issuer.clone(),
            JsonWebKeySet::new(vec![key.clone()]),
        )
        .set_allowed_algs(algorithms.clone())
        // As Go: our id must be in the audience, others may be too.
        .set_other_audience_verifier_fn(|_| true);
        claims = id_token.claims(&check, &nonce);
        if !matches!(
            claims,
            Err(ClaimsVerificationError::SignatureVerification(
                BadSignature::NoMatchingKey
                    | BadSignature::CryptoError(_)
                    | BadSignature::InvalidKey(_)
            ))
        ) {
            break;
        }
    }
    let claims = claims.map_err(err)?;
    let text = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };

    let (mut email, mut verified) = (
        claims.email().map(|e| e.to_string()),
        claims.email_verified(),
    );
    let mut name = text(claims.name().and_then(|n| n.get(None)).map(|n| n.as_str()));
    let mut user = text(claims.preferred_username().map(|n| n.as_str()));
    if email.as_deref().unwrap_or_default().is_empty() {
        let info: CoreUserInfoClaims = client
            .user_info(token.access_token().clone(), Some(claims.subject().clone())) // same person
            .map_err(err)?
            .request_async(&|r| user_info(http, &keys, r))
            .await
            .map_err(err)?;
        (email, verified) = (info.email().map(|e| e.to_string()), info.email_verified());
        name = text(info.name().and_then(|n| n.get(None)).map(|n| n.as_str()));
        user = text(info.preferred_username().map(|n| n.as_str()));
    }
    let email = text(email.as_deref())
        .filter(|_| verified == Some(true))
        .ok_or_else(|| Error("the provider returned no verified email".into()))?;
    Ok(Identity {
        issuer: cfg.issuer.clone(),
        subject: claims.subject().to_string(),
        name: name.or(user).unwrap_or_else(|| email.clone()),
        email,
    })
}
