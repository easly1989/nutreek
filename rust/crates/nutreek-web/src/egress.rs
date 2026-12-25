//! The only place that resolves names and opens connections to other machines (04 D-04).
//!
//! Two kinds of destination. [`Egress::public`] is for addresses that a user gives: it reaches
//! public addresses only, and no proxy. [`Egress::operator`] is for those of the configuration: they
//! may be private, and the proxy of the environment counts.

mod proxy;
#[cfg(test)]
pub(crate) mod tests;

use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::http;
use nutreek_domain::address::blocked_ip;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;
use reqwest::{Proxy, Url};
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

use crate::log::{Level, log};
use proxy::EnvProxy;

/// Why a call failed. It never carries a URL: the address of a push service is a secret.
#[derive(Debug)]
pub struct Error(pub(crate) String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// The text of an error and of its causes. Some errors already say their cause.
pub(crate) fn err(e: impl std::error::Error) -> Error {
    let mut text = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        let more = c.to_string();
        if !text.contains(&more) {
            text = format!("{text}: {more}");
        }
        cause = c.source();
    }
    Error(text)
}

type Lookup = dyn Fn(String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<IpAddr>>> + Send>>
    + Send
    + Sync;

#[derive(Clone)]
pub struct Egress {
    blocked: fn(IpAddr) -> bool,
    lookup: Arc<Lookup>,
    proxy: Arc<EnvProxy>,
    roots: Vec<CertificateDer<'static>>,
}

impl Egress {
    /// Addresses given by a user: public ones only, never through a proxy, which would hide the
    /// address from the check.
    pub fn public(roots: Vec<CertificateDer<'static>>) -> Self {
        Self {
            blocked: blocked_ip,
            proxy: Arc::default(),
            ..Self::operator(roots)
        }
    }

    /// Addresses set by the operator: private ones too, through the proxy of the environment.
    pub fn operator(roots: Vec<CertificateDer<'static>>) -> Self {
        Self {
            blocked: |_| false,
            lookup: Arc::new(|host| {
                Box::pin(async move {
                    let found = tokio::net::lookup_host((host, 0)).await?;
                    Ok(found.map(|a| a.ip()).collect())
                })
            }),
            proxy: Arc::new(EnvProxy::read(|name| std::env::var(name).ok())),
            roots,
        }
    }

    pub(crate) fn roots(&self) -> &[CertificateDer<'static>] {
        &self.roots
    }

    /// Resolves once, and refuses the name if any of its addresses is refused (DV-101). Whoever
    /// connects must use these addresses, never the name.
    pub(crate) async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>> {
        let ips = match literal(host) {
            Some(ip) => vec![ip],
            None => (self.lookup)(host.to_owned()).await.map_err(err)?,
        };
        ips.iter().try_for_each(|ip| self.check(*ip))?;
        let addrs = ips.into_iter().map(|ip| SocketAddr::new(ip, port));
        Ok(addrs.collect())
    }

    fn check(&self, ip: IpAddr) -> Result<()> {
        if (self.blocked)(ip) {
            return Err(Error(format!("address {ip} is not public")));
        }
        Ok(())
    }

    /// What `reqwest` does not ask us: it calls no resolver for a host that is already an address,
    /// and goes on without a proxy it does not know.
    fn check_url(&self, url: &Url) -> Result<()> {
        self.proxy.of(url)?;
        literal(url.host_str().unwrap_or_default()).map_or(Ok(()), |ip| self.check(ip))
    }

    /// Says in the log when a host of the configuration is not on the public network: allowed, but
    /// maybe not meant. A name that does not resolve now says nothing.
    pub async fn warn_if_private(&self, variable: &str, host: &str) {
        let addrs = self.resolve(host, 0).await.unwrap_or_default();
        if let Some(addr) = addrs.iter().find(|a| blocked_ip(a.ip())) {
            let fields = [
                ("variable", variable.into()),
                ("address", addr.ip().to_string().into()),
            ];
            let what = "this setting names a host on a private network: it will be used";
            log(Level::Warn, what, &fields);
        }
    }

    /// A client that refuses redirect number `refuse_redirect` (0: the first redirect is the
    /// answer), and gives up after `timeout`, answer included.
    pub fn http(&self, timeout: Duration, refuse_redirect: usize) -> Result<Http> {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(self.roots.iter().cloned());
        // Its provider is named here: nothing sets one for the process.
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(err)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        // `reqwest` leaves a configuration made by others as it is, also without HTTP/2.
        tls.alpn_protocols = vec!["h2".into(), "http/1.1".into()];
        let guard = self.clone();
        let policy = Policy::custom(move |attempt| {
            if refuse_redirect == 0 {
                return attempt.stop();
            }
            if attempt.previous().len() >= refuse_redirect {
                return attempt.error(Error("too many redirects".into()));
            }
            match guard.check_url(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        });
        let proxy = self.proxy.clone();
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .dns_resolver(Arc::new(self.clone()))
            .redirect(policy)
            .timeout(timeout)
            // It would read the environment by itself, ALL_PROXY included.
            .no_proxy()
            .proxy(Proxy::custom(move |url| proxy.of(url).ok()?.cloned()));
        Ok(Http {
            guard: self.clone(),
            client: client.build().map_err(err)?,
        })
    }
}

/// The address a host is, in a URL or by itself.
fn literal(host: &str) -> Option<IpAddr> {
    host.trim_matches(['[', ']']).parse().ok()
}

impl Resolve for Egress {
    fn resolve(&self, name: Name) -> Resolving {
        let guard = self.clone();
        Box::pin(async move {
            let addrs = Egress::resolve(&guard, name.as_str(), 0).await?;
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

/// The client is private: every request passes [`Http::send`].
pub struct Http {
    guard: Egress,
    client: reqwest::Client,
}

impl Http {
    /// An answer longer than `max_body` bytes is an error.
    pub async fn send(
        &self,
        request: http::Request<Vec<u8>>,
        max_body: usize,
    ) -> Result<http::Response<Vec<u8>>> {
        let text = |e: reqwest::Error| err(e.without_url());
        let request = reqwest::Request::try_from(request).map_err(text)?;
        self.guard.check_url(request.url())?;
        let mut answer = self.client.execute(request).await.map_err(text)?;
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(text)? {
            if body.len() + chunk.len() > max_body {
                return Err(Error("the answer is too large".into()));
            }
            body.extend_from_slice(&chunk);
        }
        let mut out = http::Response::new(body);
        *out.status_mut() = answer.status();
        *out.headers_mut() = std::mem::take(answer.headers_mut());
        Ok(out)
    }
}

/// The CA bundle of the system, as Go uses it (`SSL_CERT_FILE` and `SSL_CERT_DIR` included).
pub fn system_roots() -> Vec<CertificateDer<'static>> {
    // One that cannot be read is left out: `lettre` refuses the whole set for it.
    let mut store = RootCertStore::empty();
    let found = rustls_native_certs::load_native_certs().certs.into_iter();
    found.filter(|c| store.add(c.clone()).is_ok()).collect()
}
