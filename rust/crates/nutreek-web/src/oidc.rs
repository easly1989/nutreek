//! The sign-in provider (specs/auth.md, section 10): authorization code flow with PKCE, on
//! `openidconnect`. Where the crate refuses what the Go app takes, the work is done here
//! (docs/porting-plan/spikes/outbound.md).

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, Request, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openidconnect::core::{
    CoreAuthenticationFlow, CoreClient, CoreIdTokenVerifier, CoreJsonWebKeySet,
    CoreJwsSigningAlgorithm as Alg, CoreProviderMetadata, CoreUserInfoClaims,
};
use openidconnect::{
    AsyncHttpClient, AuthType, AuthorizationCode, ClaimsVerificationError, ClientId, ClientSecret,
    CsrfToken, JsonWebKey, JsonWebKeySet, Nonce, OAuth2TokenResponse, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, SignatureVerificationError as BadSignature,
    TokenResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::egress::{Egress, Error, Http, Result, err};

/// Of one call, and of all those that a page waits for.
const CALL: Duration = Duration::from_secs(10);
const START: Duration = Duration::from_secs(15);
const EXCHANGE: Duration = Duration::from_secs(20);
const MAX_BODY: usize = 1 << 20;
/// How many starts and callbacks ask the provider at once: anybody can send them. The others wait, within
/// the time of the page.
const AT_ONCE: usize = 8;

/// `NUTREEK_OIDC_*`.
#[derive(Clone)]
pub struct Oidc {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// The label of its button.
    pub name: String,
    /// Whether a sign-in may make an account. `NUTREEK_REGISTRATION_OPEN` has no say in it.
    pub auto_create: bool,
}

pub struct Provider {
    pub(crate) config: Oidc,
    callback: String,
    http: Http,
    /// For the call with our secret, which must not go where a redirect leads.
    token: Http,
    slots: Semaphore,
}

/// Who signed in at the provider. Nothing else is kept of its tokens.
#[derive(Debug, PartialEq)]
pub(crate) struct Identity {
    pub issuer: String,
    /// Who the person is there: stable, unlike the email.
    pub subject: String,
    /// Verified by the provider.
    pub email: String,
    pub name: String,
}

/// What the session keeps until the browser comes back.
#[derive(Serialize, Deserialize)]
pub(crate) struct Trip {
    pub state: String,
    nonce: String,
    verifier: String,
}

fn asymmetric(alg: &Alg) -> bool {
    use Alg::{HmacSha256, HmacSha384, HmacSha512, None};
    !matches!(alg, HmacSha256 | HmacSha384 | HmacSha512 | None)
}

/// The payload of a JWT signed with one of `keys`.
fn verify(keys: &CoreJsonWebKeySet, jwt: &[u8]) -> Option<Vec<u8>> {
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).ok();
    let (signed, signature) = std::str::from_utf8(jwt).ok()?.trim().rsplit_once('.')?;
    let (head, payload) = signed.split_once('.')?;
    let head: Value = serde_json::from_slice(&decode(head)?).ok()?;
    let alg: Alg = serde_json::from_value(head["alg"].clone()).ok()?;
    if !asymmetric(&alg) || !head["crit"].is_null() {
        return None;
    }
    let (kid, signature) = (head["kid"].as_str(), decode(signature)?);
    let mut keys = keys.keys().iter();
    let signed_by = |key: &&_| {
        let id = JsonWebKey::key_id(*key).map(|id| id.as_str());
        kid.is_none_or(|kid| id == Some(kid))
            && JsonWebKey::verify_signature(*key, &alg, signed.as_bytes(), &signature).is_ok()
    };
    keys.find(signed_by)?;
    decode(payload)
}

/// The way of the crate to the provider, for one or more calls.
struct Calls<'a> {
    http: &'a Http,
    /// For the calls whose answer may be a JWT. As in Go, a signed one needs a valid signature of the
    /// provider, with any asymmetric algorithm. The crate allows only RS256 there and has no setting for
    /// it, so it gets the content already checked, and other types as JSON.
    keys: Option<&'a CoreJsonWebKeySet>,
    /// Whether the last answer was a no that may be about how the secret was sent.
    refused: AtomicBool,
}

impl<'a> Calls<'a> {
    fn new(http: &'a Http, keys: Option<&'a CoreJsonWebKeySet>) -> Self {
        let refused = AtomicBool::new(false);
        Self {
            http,
            keys,
            refused,
        }
    }
}

impl<'c> AsyncHttpClient<'c> for Calls<'_> {
    type Error = Error;
    // Boxed: with closures the compiler cannot tell that the whole sign-in is `Send`.
    type Future = Pin<Box<dyn Future<Output = Result<Response<Vec<u8>>>> + Send + 'c>>;

    fn call(&'c self, request: Request<Vec<u8>>) -> Self::Future {
        Box::pin(async move {
            self.refused.store(false, Ordering::Relaxed);
            let mut answer = self.http.send(request, MAX_BODY).await?;
            let body: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
            let status = answer.status();
            let refused = match body["error"].as_str() {
                Some(error) => error != "invalid_grant", // that is about the code
                None => status.is_client_error() || status.is_server_error(),
            };
            self.refused.store(refused, Ordering::Relaxed);
            let Some(keys) = self.keys else {
                return Ok(answer);
            };
            let kind = answer.headers().get(CONTENT_TYPE);
            let kind = kind.and_then(|k| k.to_str().ok()).unwrap_or_default();
            let kind = kind.split(';').next().unwrap_or_default().trim();
            if answer.status() == 200 && kind.eq_ignore_ascii_case("application/jwt") {
                let content = verify(keys, answer.body());
                let invalid = || Error("invalid signature of the userinfo answer".into());
                *answer.body_mut() = content.ok_or_else(invalid)?;
            }
            let json = HeaderValue::from_static("application/json");
            answer.headers_mut().insert(CONTENT_TYPE, json);
            Ok(answer)
        })
    }
}

fn filled(text: Option<&str>) -> Option<String> {
    let text = text.unwrap_or_default().trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl Provider {
    /// Calls nobody: a provider that is down must not stop the start. `base_url` is the address of this
    /// app, without a slash at the end.
    pub fn new(config: Oidc, base_url: &str, egress: &Egress) -> Result<Self> {
        Ok(Self {
            config,
            callback: format!("{base_url}/auth/oidc/callback"),
            http: egress.http(CALL, 10)?,
            token: egress.http(CALL, 0)?,
            slots: Semaphore::new(AT_ONCE),
        })
    }

    fn id(&self) -> ClientId {
        ClientId::new(self.config.client_id.clone())
    }

    fn secret(&self) -> ClientSecret {
        ClientSecret::new(self.config.client_secret.clone())
    }

    fn redirect(&self) -> Result<RedirectUrl> {
        RedirectUrl::new(self.callback.clone()).map_err(err)
    }

    /// Does `work` when it is its turn, all within `limit`.
    async fn in_turn<T>(
        &self,
        limit: Duration,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let work = async {
            let _slot = self.slots.acquire().await.map_err(err)?;
            work.await
        };
        timeout(limit, work).await.map_err(err)?
    }

    /// What the provider says of itself, read each time: it may change its addresses and keys. The
    /// crate refuses one that leaves out a list that Go does not look at, or its algorithms.
    async fn discover(&self) -> Result<CoreProviderMetadata> {
        let issuer = &self.config.issuer;
        let base = issuer.trim_end_matches('/');
        let ask = Request::get(format!("{base}/.well-known/openid-configuration"));
        let ask = ask.body(Vec::new()).map_err(err)?;
        let answer = self.http.send(ask, MAX_BODY).await?;
        if answer.status() != 200 {
            return Err(Error(format!("discovery answered {}", answer.status())));
        }
        let mut document: Value = serde_json::from_slice(answer.body()).map_err(err)?;
        if document["issuer"] != **issuer {
            return Err(Error("discovery is about another issuer".into()));
        }
        for (list, usual) in [
            ("id_token_signing_alg_values_supported", "RS256"),
            ("response_types_supported", "code"),
            ("subject_types_supported", "public"),
        ] {
            if document[list].is_null() {
                document[list] = json!([usual]);
            }
        }
        serde_json::from_value(document).map_err(err)
    }

    /// Where the browser goes, and what to keep until it comes back.
    pub(crate) async fn start(&self) -> Result<(String, Trip)> {
        let found = self.in_turn(START, self.discover()).await?;
        let client = CoreClient::from_provider_metadata(found, self.id(), None);
        let client = client.set_redirect_uri(self.redirect()?);
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let code = CoreAuthenticationFlow::AuthorizationCode;
        let (url, state, nonce) = client
            .authorize_url(code, CsrfToken::new_random, Nonce::new_random)
            .add_scopes(["profile", "email"].map(|s| Scope::new(s.into())))
            .set_pkce_challenge(challenge)
            .url();
        let trip = Trip {
            state: state.into_secret(),
            nonce: nonce.secret().clone(),
            verifier: verifier.into_secret(),
        };
        Ok((url.into(), trip))
    }

    /// Trades the code for the person. `None`: the provider gives no verified email.
    pub(crate) async fn exchange(&self, code: String, trip: Trip) -> Result<Option<Identity>> {
        self.in_turn(EXCHANGE, self.identity(code, trip)).await
    }

    async fn identity(&self, code: String, trip: Trip) -> Result<Option<Identity>> {
        let found = self.discover().await?;
        let calls = Calls::new(&self.http, None);
        let keys = JsonWebKeySet::fetch_async(found.jwks_uri(), &calls).await;
        let keys: CoreJsonWebKeySet = keys.map_err(err)?;
        // Never HMAC or `none`, whatever the provider lists. The crate alone allows only RS256.
        let listed = found.id_token_signing_alg_values_supported().iter();
        let mut algorithms: Vec<Alg> = listed.filter(|a| asymmetric(a)).cloned().collect();
        if algorithms.is_empty() {
            algorithms.push(Alg::RsaSsaPkcs1V15Sha256); // as Go
        }
        let issuer = found.issuer().clone();
        let client = CoreClient::from_provider_metadata(found, self.id(), Some(self.secret()));
        let client = client.set_redirect_uri(self.redirect()?);

        // The secret in the header, then in the form: which one the provider wants is no setting.
        // Again only when it refused, in whatever words but those for a bad code: after a success or
        // without an answer the code may be used up.
        let calls = Calls::new(&self.token, None);
        let mut token = Err(Error(String::new()));
        for style in [AuthType::BasicAuth, AuthType::RequestBody] {
            let client = client.clone().set_auth_type(style);
            let request = client.exchange_code(AuthorizationCode::new(code.clone()));
            let request = request.map_err(err)?;
            let request = request.set_pkce_verifier(PkceCodeVerifier::new(trip.verifier.clone()));
            token = request.request_async(&calls).await.map_err(err);
            if !calls.refused.load(Ordering::Relaxed) {
                break;
            }
        }
        let token = token?;
        let id_token = token.id_token();
        let id_token = id_token.ok_or_else(|| Error("no id_token in the answer".into()))?;

        // Every key that fits is tried: the crate refuses a token without `kid` when there are two.
        let nonce = Nonce::new(trip.nonce);
        let none = BadSignature::NoMatchingKey;
        let mut claims = Err(ClaimsVerificationError::SignatureVerification(none));
        for key in keys.keys() {
            let key = JsonWebKeySet::new(vec![key.clone()]);
            let (id, secret) = (self.id(), self.secret());
            let check =
                CoreIdTokenVerifier::new_confidential_client(id, secret, issuer.clone(), key)
                    .set_allowed_algs(algorithms.clone())
                    // Our id must be in the audience; others may be too.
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
        let subject = claims.subject();
        // Everybody would be the same person.
        if subject.is_empty() {
            return Err(Error("the ID token names nobody".into()));
        }

        // `$from` is one of two types with the same claims.
        macro_rules! person {
            ($from:expr) => {{
                let name = $from.name().and_then(|n| n.get(None));
                let user = $from.preferred_username();
                (
                    filled($from.email().map(|e| e.as_str())),
                    $from.email_verified(),
                    filled(name.map(|n| n.as_str())).or(filled(user.map(|n| n.as_str()))),
                )
            }};
        }
        let mut person = person!(claims);
        if person.0.is_none() {
            // The crate checks that it is about the same subject.
            let ask = client.user_info(token.access_token().clone(), Some(subject.clone()));
            let calls = Calls::new(&self.http, Some(&keys));
            let info = ask.map_err(err)?.request_async(&calls).await;
            let info: CoreUserInfoClaims = info.map_err(err)?;
            person = person!(info);
        }
        let (Some(email), Some(true), name) = person else {
            return Ok(None);
        };
        Ok(Some(Identity {
            issuer: self.config.issuer.clone(),
            subject: subject.to_string(),
            name: name.unwrap_or_else(|| email.clone()),
            email,
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests;
