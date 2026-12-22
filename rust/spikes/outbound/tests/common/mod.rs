//! Local mocks; nothing here leaves the machine.
#![allow(dead_code)] // each test file uses a part of it

use std::{
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use spike_outbound::egress::Egress;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;

pub struct Request {
    /// "GET /path"
    pub line: String,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v)
    }
}

/// Status, extra header lines, body.
pub type Answer = (u16, String, String);

pub struct Server {
    pub addr: SocketAddr,
    /// Connections accepted, whatever was sent on them.
    pub hits: Arc<AtomicUsize>,
}

impl Server {
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

/// An HTTP/1.1 server with one request per connection.
pub async fn serve(
    bind: &str,
    tls: Option<TlsAcceptor>,
    answer: impl Fn(Request) -> Answer + Send + Sync + 'static,
) -> Server {
    let listener = TcpListener::bind(bind).await.unwrap();
    let server = Server {
        addr: listener.local_addr().unwrap(),
        hits: Arc::default(),
    };
    let (hits, answer) = (server.hits.clone(), Arc::new(answer));
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            hits.fetch_add(1, Ordering::SeqCst);
            let (tls, answer) = (tls.clone(), answer.clone());
            tokio::spawn(async move {
                match tls {
                    None => http(tcp, &*answer).await,
                    Some(tls) => {
                        if let Ok(stream) = tls.accept(tcp).await {
                            http(stream, &*answer).await;
                        }
                    }
                }
            });
        }
    });
    server
}

async fn http(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    answer: &(impl Fn(Request) -> Answer + ?Sized),
) {
    let mut stream = BufReader::new(stream);
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        if line.trim().is_empty() {
            break;
        }
        lines.push(line.trim().to_owned());
    }
    let headers: Vec<_> = (lines[1..].iter())
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.to_lowercase(), v.trim().to_owned()))
        .collect();
    let mut request = Request {
        line: lines[0].trim_end_matches(" HTTP/1.1").to_owned(),
        headers,
        body: Vec::new(),
    };
    request
        .body
        .resize(request.header("content-length").parse().unwrap_or(0), 0);
    stream.read_exact(&mut request.body).await.unwrap();
    let (status, headers, body) = answer(request);
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n",
        body.len()
    );
    let _ = stream.write_all((head + &body).as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// A certificate for `name` that is its own root.
pub fn certificate(name: &str) -> (CertificateDer<'static>, TlsAcceptor) {
    let made = rcgen::generate_simple_self_signed([name.to_owned()]).unwrap();
    let cert = made.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert.clone()], key.into())
    .unwrap();
    (cert, TlsAcceptor::from(Arc::new(config)))
}

/// Replaces DNS: each lookup of any name takes the next answer, the last one repeats.
/// Returns the names asked for.
pub fn dns(egress: &mut Egress, answers: &[&[&str]]) -> Arc<Mutex<Vec<String>>> {
    let answers: Vec<Vec<IpAddr>> = answers
        .iter()
        .map(|a| a.iter().map(|ip| ip.parse().unwrap()).collect())
        .collect();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    egress.lookup = Arc::new(move |name| {
        let mut log = log.lock().unwrap();
        let answer = answers[log.len().min(answers.len() - 1)].clone();
        log.push(name);
        Box::pin(async move { Ok(answer) })
    });
    asked
}
