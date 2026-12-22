//! The only place that resolves names and opens connections (04 D-04).

use std::{
    future::Future,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

use reqwest::{
    Url,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};
use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};

use crate::{Error, Result, err};

/// `publicOnly` of internal/notify/client.go on `main`, after easly1989/nutreek#394 (DV-17).
const NOT_PUBLIC_V4: [(Ipv4Addr, u32); 10] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(224, 0, 0, 0), 3), // multicast and reserved
];
const NOT_PUBLIC_V6: [(Ipv6Addr, u32); 10] = [
    (Ipv6Addr::UNSPECIFIED, 96), // with ::1 and the IPv4-compatible addresses
    (Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96),
    (Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48),
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64),
    (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8),
];

pub fn blocked_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => (NOT_PUBLIC_V4.iter())
            .any(|(net, len)| (ip.to_bits() ^ net.to_bits()) >> (32 - len) == 0),
        IpAddr::V6(ip) => (NOT_PUBLIC_V6.iter())
            .any(|(net, len)| (ip.to_bits() ^ net.to_bits()) >> (128 - len) == 0),
    }
}

type Lookup = dyn Fn(String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<IpAddr>>> + Send>>
    + Send
    + Sync;

#[derive(Clone)]
pub struct Egress {
    pub blocked: fn(IpAddr) -> bool,
    pub lookup: Arc<Lookup>,
    /// Only for destinations set by the operator: reqwest then reads HTTPS_PROXY.
    env_proxy: bool,
    pub(crate) roots: Vec<CertificateDer<'static>>,
}

impl Egress {
    /// Addresses given by a user: public ones only, never through a proxy.
    pub fn public(roots: Vec<CertificateDer<'static>>) -> Self {
        Self {
            blocked: blocked_ip,
            env_proxy: false,
            ..Self::operator(roots)
        }
    }

    /// Addresses set by the operator: private ones allowed, HTTPS_PROXY honoured.
    pub fn operator(roots: Vec<CertificateDer<'static>>) -> Self {
        Self {
            blocked: |_| false,
            lookup: Arc::new(|host| {
                Box::pin(async move {
                    Ok(tokio::net::lookup_host((host, 0))
                        .await?
                        .map(|a| a.ip())
                        .collect())
                })
            }),
            env_proxy: true,
            roots,
        }
    }

    /// Resolves once and refuses the name if any of its addresses is refused. Whoever
    /// connects must use these addresses, never the name.
    pub async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>> {
        let ips = match host.parse() {
            Ok(ip) => vec![ip],
            Err(_) => (self.lookup)(host.to_owned()).await.map_err(err)?,
        };
        ips.iter().try_for_each(|ip| self.check(*ip))?;
        Ok(ips
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect())
    }

    fn check(&self, ip: IpAddr) -> Result<()> {
        if (self.blocked)(ip) {
            Err(Error(format!("address {ip} is not public")))
        } else {
            Ok(())
        }
    }

    /// reqwest does not call the resolver for a host that is already an address.
    fn check_literal(&self, url: &Url) -> Result<()> {
        let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
        host.parse().map_or(Ok(()), |ip| self.check(ip))
    }

    /// An HTTP client that refuses redirect number `refuse_redirect` (0: returns the first
    /// redirect as the answer).
    pub fn http(&self, timeout: Duration, refuse_redirect: usize) -> Result<Http> {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(self.roots.iter().cloned());
        let tls = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(err)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let guard = self.clone();
        let policy = Policy::custom(move |attempt| {
            if refuse_redirect == 0 {
                return attempt.stop();
            }
            if attempt.previous().len() >= refuse_redirect {
                return attempt.error(Error("too many redirects".into()));
            }
            match guard.check_literal(attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        });
        let mut builder = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .dns_resolver(Arc::new(self.clone()))
            .redirect(policy)
            .timeout(timeout);
        if !self.env_proxy {
            builder = builder.no_proxy();
        }
        Ok(Http {
            guard: self.clone(),
            client: builder.build().map_err(err)?,
        })
    }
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

/// The client is private: every request passes `send`.
pub struct Http {
    guard: Egress,
    client: reqwest::Client,
}

impl Http {
    pub async fn send(&self, request: http::Request<Vec<u8>>) -> Result<http::Response<Vec<u8>>> {
        const MAX_BODY: usize = 1 << 20;
        let text = |e: reqwest::Error| err(e.without_url());
        let request = reqwest::Request::try_from(request).map_err(text)?;
        self.guard.check_literal(request.url())?;
        let mut answer = self.client.execute(request).await.map_err(text)?;
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(text)? {
            if body.len() + chunk.len() > MAX_BODY {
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

/// The CA bundle of the image, as Go uses it (SSL_CERT_FILE and SSL_CERT_DIR included).
pub fn system_roots() -> Vec<CertificateDer<'static>> {
    // An unreadable root is left out: lettre refuses the whole set for one bad certificate.
    let mut store = RootCertStore::empty();
    rustls_native_certs::load_native_certs()
        .certs
        .into_iter()
        .filter(|c| store.add(c.clone()).is_ok())
        .collect()
}
