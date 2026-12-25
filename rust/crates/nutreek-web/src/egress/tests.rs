//! The guard: addresses, redirects, rebinding, certificates, proxy. Nothing leaves the machine, and
//! nothing here sets a TLS provider for the process: it would hide that the binary has none.

use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{CertificateParams, KeyPair, date_time_ymd};
use rustls::pki_types::PrivatePkcs8KeyDer;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::*;

const LIMIT: Duration = Duration::from_secs(5);

/// Status, extra header lines, body.
type Answer = (u16, String, String);

struct Server {
    addr: SocketAddr,
    /// Connections accepted, whatever was sent on them.
    hits: Arc<AtomicUsize>,
}

impl Server {
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

fn plain(status: u16) -> Answer {
    (status, String::new(), String::new())
}

/// An HTTP/1.1 server with one request per connection. `answer` gets its first line, without the
/// version, and its `Host`.
async fn serve(
    bind: &str,
    tls: Option<TlsAcceptor>,
    answer: impl Fn(&str, &str) -> Answer + Send + Sync + 'static,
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
                    None => respond(tcp, &*answer).await,
                    Some(tls) => {
                        if let Ok(stream) = tls.accept(tcp).await {
                            respond(stream, &*answer).await;
                        }
                    }
                }
            });
        }
    });
    server
}

async fn respond(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    answer: &(impl Fn(&str, &str) -> Answer + ?Sized),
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
    let host = lines.iter().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    let first = lines[0].trim_end_matches(" HTTP/1.1");
    let (status, headers, body) = answer(first, host.unwrap_or_default());
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n",
        body.len()
    );
    let _ = stream.write_all((head + &body).as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// A certificate for `name` that is its own root, valid until the end of `until`.
pub(crate) fn certificate(name: &str, until: i32) -> (CertificateDer<'static>, TlsAcceptor) {
    certificate_with(name, until, &[])
}

fn certificate_with(
    name: &str,
    until: i32,
    protocols: &[&str],
) -> (CertificateDer<'static>, TlsAcceptor) {
    let mut params = CertificateParams::new([name.to_owned()]).unwrap();
    params.not_before = date_time_ymd(2020, 1, 1);
    params.not_after = date_time_ymd(until, 12, 31);
    let key = KeyPair::generate().unwrap();
    let cert = params.self_signed(&key).unwrap().der().clone();
    let key = PrivatePkcs8KeyDer::from(key.serialize_der());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key.into())
        .unwrap();
    config.alpn_protocols = protocols.iter().map(|p| p.as_bytes().to_vec()).collect();
    (cert, TlsAcceptor::from(Arc::new(config)))
}

/// Replaces DNS: each lookup of any name takes the next answer, the last one repeats. Gives the
/// names asked for.
pub(crate) fn dns(egress: &mut Egress, answers: &[&[&str]]) -> Arc<Mutex<Vec<String>>> {
    let answers: Vec<Vec<IpAddr>> = answers
        .iter()
        .map(|a| a.iter().map(|ip| ip.parse().unwrap()).collect())
        .collect();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let names = asked.clone();
    egress.lookup = Arc::new(move |name| {
        let mut names = names.lock().unwrap();
        let answer = answers[names.len().min(answers.len() - 1)].clone();
        names.push(name);
        Box::pin(async move { Ok(answer) })
    });
    asked
}

/// The guard of a user's addresses over any kind of destination.
pub(crate) fn only_public(egress: &mut Egress) {
    egress.blocked = blocked_ip;
}

/// 127.0.0.2 plays a public address, 127.0.0.1 a private one.
fn half_public() -> Egress {
    let mut egress = Egress::public(vec![]);
    egress.blocked = |ip| ip == IpAddr::from([127, 0, 0, 1]);
    egress
}

fn proxied(proxy: &str) -> Egress {
    let mut egress = Egress::operator(vec![]);
    egress.proxy = Arc::new(EnvProxy::read(|name| {
        matches!(name, "HTTP_PROXY" | "HTTPS_PROXY").then(|| proxy.to_owned())
    }));
    egress
}

async fn get(http: &Http, url: &str) -> std::result::Result<u16, String> {
    let request = http::Request::get(url).body(Vec::new()).unwrap();
    let answer = http.send(request, 100).await;
    answer
        .map(|a| a.status().as_u16())
        .map_err(|e| e.to_string())
}

/// The table of internal/notify/client_test.go and the edges of each range, typed in a URL and
/// answered by DNS.
#[tokio::test]
async fn addresses() {
    let refused = "127.0.0.1 ::1 10.0.0.5 192.168.1.10 172.16.0.1 169.254.169.254 100.64.0.1 0.0.0.0 \
        ::ffff:127.0.0.1 fe80::1 64:ff9b:1::1 2001::1 2002:a00:1::1 fec0::1 :: 64:ff9b::a00:1 \
        0.255.255.255 10.255.255.255 100.127.255.255 127.255.255.255 172.31.255.255 192.0.0.255 \
        198.18.0.0 198.19.255.255 224.0.0.1 239.255.255.255 240.0.0.1 255.255.255.255 ::7f00:1 \
        100::1 fc00::1 fdff::1 febf::1 feff::1 ff02::1 ::ffff:10.0.0.1";
    let allowed = "142.250.180.78 2a00:1450::5 1.0.0.0 9.255.255.255 11.0.0.0 100.63.255.255 \
        100.128.0.0 172.15.255.255 172.32.0.0 192.0.1.0 192.167.255.255 198.17.255.255 198.20.0.0 \
        223.255.255.255 64:ff9b:2::1 100:0:0:1::1 2001:1::1 2003::1 ::ffff:1.1.1.1";
    for (list, good) in [(refused, false), (allowed, true)] {
        for ip in list.split_whitespace() {
            let mut egress = Egress::public(vec![]);
            let host = if ip.contains(':') {
                format!("[{ip}]")
            } else {
                ip.into()
            };
            let url = Url::parse(&format!("https://{host}/")).unwrap();
            assert_eq!(egress.check_url(&url).is_ok(), good, "{ip}");
            assert_eq!(egress.resolve(ip, 443).await.is_ok(), good, "{ip}");
            dns(&mut egress, &[&[ip]]);
            assert_eq!(egress.resolve("a.test", 443).await.is_ok(), good, "{ip}");
            // One bad address among good ones is enough (DV-101).
            dns(&mut egress, &[&["93.184.215.14", ip]]);
            assert_eq!(egress.resolve("a.test", 443).await.is_ok(), good, "{ip}");
            let operator = Egress::operator(vec![]);
            assert!(operator.check_url(&url).is_ok(), "{ip}");
        }
    }
    // Go takes the zone off an address; here a URL with one is none.
    assert!(Url::parse("http://[::%25lo]/").is_err());
}

/// Every spelling of a loopback address, on the client itself.
#[tokio::test]
async fn public_only() {
    let mock = serve("127.0.0.1:0", None, |_, _| plain(200)).await;
    let port = mock.addr.port();
    let http = Egress::public(vec![]).http(LIMIT, 5).unwrap();
    for host in "127.0.0.1 2130706433 0x7f.1 127.1 [::1] [::ffff:127.0.0.1] localhost".split(' ') {
        let error = get(&http, &format!("http://{host}:{port}/secret")).await;
        let error = error.unwrap_err();
        assert!(error.contains("is not public"), "{host}: {error}");
        assert!(!error.contains("secret"), "{host}: {error}");
    }
    assert_eq!(mock.hits(), 0);
}

/// The issuer of an operator, on a private network: by address and by name.
#[tokio::test]
async fn an_operator_may_use_private_hosts() {
    let mock = serve("127.0.0.1:0", None, |_, _| plain(200)).await;
    let port = mock.addr.port();
    let mut egress = Egress::operator(vec![]);
    dns(&mut egress, &[&["127.0.0.1"]]);
    let http = egress.http(LIMIT, 10).unwrap();
    for host in ["127.0.0.1", "sso.lan"] {
        let url = format!("http://{host}:{port}/.well-known/openid-configuration");
        assert_eq!(get(&http, &url).await, Ok(200));
    }
}

/// The name is public when checked and private if asked again: it is asked once, and the connection
/// goes to the checked address.
#[tokio::test]
async fn rebinding() {
    let good = serve("127.0.0.2:0", None, |_, host| {
        (200, String::new(), host.into())
    })
    .await;
    let port = good.addr.port();
    let inside = serve(&format!("127.0.0.1:{port}"), None, |_, _| plain(200)).await;
    let mut egress = half_public();
    let asked = dns(&mut egress, &[&["127.0.0.2"], &["127.0.0.1"]]);
    let http = egress.http(LIMIT, 5).unwrap();
    let url = format!("http://rebind.test:{port}/");
    let request = http::Request::get(&url).body(vec![]).unwrap();
    let answer = http.send(request, 100).await.unwrap();
    assert_eq!(answer.body(), format!("rebind.test:{port}").as_bytes());
    let asked = asked.lock().unwrap().len();
    assert_eq!((asked, good.hits(), inside.hits()), (1, 1, 0));
    // The next connection asks again and checks again.
    let error = get(&http, &url).await.unwrap_err();
    assert!(error.contains("is not public"), "{error}");
    assert_eq!(inside.hits(), 0);
}

#[tokio::test]
async fn redirects() {
    let inside = serve("127.0.0.1:0", None, |_, _| plain(200)).await;
    let port = inside.addr.port();
    let outside = serve("127.0.0.2:0", None, move |line, _| {
        let to = match line {
            "GET /literal" => format!("http://127.0.0.1:{port}/secret"),
            "GET /name" => format!("http://inside.test:{port}/secret"),
            line => match line.trim_start_matches("GET /").parse::<u32>().unwrap() {
                0 => return plain(200),
                n => format!("/{}", n - 1),
            },
        };
        (302, format!("Location: {to}\r\n"), String::new())
    })
    .await;
    let mut egress = half_public();
    dns(&mut egress, &[&["127.0.0.1"]]);
    let (import, push) = (
        egress.http(LIMIT, 5).unwrap(),
        egress.http(LIMIT, 0).unwrap(),
    );
    let base = format!("http://{}", outside.addr);
    for path in ["literal", "name"] {
        let error = get(&import, &format!("{base}/{path}")).await.unwrap_err();
        assert!(error.contains("is not public"), "{path}: {error}");
        assert!(!error.contains("secret"), "{path}: {error}");
        assert_eq!(get(&push, &format!("{base}/{path}")).await, Ok(302));
    }
    assert_eq!(inside.hits(), 0);
    // Recipe import: four redirects pass, the fifth is refused.
    assert_eq!(get(&import, &format!("{base}/4")).await, Ok(200));
    let error = get(&import, &format!("{base}/5")).await.unwrap_err();
    assert!(error.contains("too many redirects"), "{error}");
}

/// The name of the URL counts, not the address it was dialled at.
#[tokio::test]
async fn certificates() {
    let try_with = async |name: &str, until, known: bool| {
        let (root, acceptor) = certificate("good.test", until);
        let mock = serve("127.0.0.1:0", Some(acceptor), |_, _| plain(200)).await;
        let mut egress = Egress::operator(if known { vec![root] } else { vec![] });
        dns(&mut egress, &[&["127.0.0.1"]]);
        let http = egress.http(LIMIT, 0).unwrap();
        get(&http, &format!("https://{name}:{}/", mock.addr.port())).await
    };
    assert_eq!(try_with("good.test", 2999, true).await, Ok(200));
    for (name, until, known, why) in [
        ("good.test", 2021, true, "expired"),
        ("other.test", 2999, true, "not valid for name"),
        ("good.test", 2999, false, "UnknownIssuer"),
    ] {
        let error = try_with(name, until, known).await.unwrap_err();
        assert!(
            error.contains("certificate") && error.contains(why),
            "{error}"
        );
    }
    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
}

#[tokio::test]
async fn http2_when_the_server_has_it() {
    let (root, acceptor) = certificate_with("good.test", 2999, &["h2", "http/1.1"]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let stream = acceptor
            .accept(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let service = hyper::service::service_fn(|r: http::Request<_>| async move {
            let _: hyper::body::Incoming = r.into_body();
            Ok::<_, std::convert::Infallible>(http::Response::new(String::from("two")))
        });
        let server = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
        server.serve_connection(TokioIo::new(stream), service).await
    });
    let mut egress = Egress::operator(vec![root]);
    dns(&mut egress, &[&["127.0.0.1"]]);
    let http = egress.http(LIMIT, 0).unwrap();
    let request = http::Request::get(format!("https://good.test:{port}/"));
    let answer = http.send(request.body(vec![]).unwrap(), 3).await.unwrap();
    assert_eq!(answer.body(), b"two");
}

#[tokio::test]
async fn limits() {
    let mock = serve("127.0.0.1:0", None, |_, _| {
        (200, String::new(), "12345".into())
    })
    .await;
    let http = Egress::operator(vec![]).http(LIMIT, 0).unwrap();
    let url = format!("http://{}/", mock.addr);
    let up_to = |max| http.send(http::Request::get(&url).body(vec![]).unwrap(), max);
    assert_eq!(up_to(5).await.unwrap().body(), b"12345");
    assert!(up_to(4).await.unwrap_err().0.contains("too large"));

    // It takes the connection and says nothing.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/secret", silent.local_addr().unwrap());
    let http = Egress::operator(vec![])
        .http(Duration::from_millis(100), 0)
        .unwrap();
    let error = get(&http, &url).await.unwrap_err();
    assert!(
        error.contains("timed out") && !error.contains("secret"),
        "{error}"
    );
}

#[tokio::test]
async fn through_the_proxy() {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = lines.clone();
    let proxy = serve("127.0.0.1:0", None, move |line, _| {
        seen.lock().unwrap().push(line.to_owned());
        plain(418)
    })
    .await;
    let http = proxied(&proxy.addr.to_string()).http(LIMIT, 0).unwrap();
    assert_eq!(get(&http, "http://target.test/a").await, Ok(418));
    assert!(get(&http, "https://target.test/").await.is_err()); // it refuses the tunnel
    assert_eq!(
        *lines.lock().unwrap(),
        ["GET http://target.test/a", "CONNECT target.test:443"]
    );

    // SOCKS: the proxy gets the name.
    let socks = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = socks.local_addr().unwrap();
    let name = tokio::spawn(async move {
        let mut tcp = socks.accept().await.unwrap().0;
        let mut hello = [0; 3];
        tcp.read_exact(&mut hello).await.unwrap();
        tcp.write_all(&[5, 0]).await.unwrap();
        let mut ask = [0; 5 + 11];
        tcp.read_exact(&mut ask).await.unwrap();
        String::from_utf8_lossy(&ask[5..]).into_owned()
    });
    let http = proxied(&format!("socks5://{addr}")).http(LIMIT, 0).unwrap();
    assert!(get(&http, "http://target.test/").await.is_err());
    assert_eq!(name.await.unwrap(), "target.test");

    let http = proxied("ftp://proxy.test").http(LIMIT, 0).unwrap();
    let error = get(&http, "http://target.test/").await.unwrap_err();
    assert!(error.contains("not supported"), "{error}");
}

/// DV-106: the login of the proxy does not follow a redirect to another host.
#[tokio::test]
async fn the_login_of_the_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let logins = tokio::spawn(async move {
        let mut logins = Vec::new();
        for answer in ["302 Found\r\nLocation: http://other.test/", "200 OK"] {
            let mut tcp = listener.accept().await.unwrap().0;
            let mut head = [0; 1024];
            let n = tcp.read(&mut head).await.unwrap();
            let head = String::from_utf8_lossy(&head[..n]).to_lowercase();
            logins.push(head.contains("proxy-authorization: basic "));
            let answer =
                format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            tcp.write_all(answer.as_bytes()).await.unwrap();
        }
        logins
    });
    let http = proxied(&format!("http://u:p@{addr}"))
        .http(LIMIT, 5)
        .unwrap();
    assert_eq!(get(&http, "http://target.test/").await, Ok(200));
    assert_eq!(logins.await.unwrap(), [true, false]);
}

/// The variables of a real process: this test starts itself again with them.
#[tokio::test]
async fn the_proxy_of_the_environment() {
    const TARGET: &str = "NUTREEK_TEST_TARGET";
    if let Ok(target) = std::env::var(TARGET) {
        let port = target.rsplit(':').next().unwrap();
        for mut egress in [Egress::public(vec![]), Egress::operator(vec![])] {
            egress.blocked = |_| false;
            dns(&mut egress, &[&["127.0.0.1"]]);
            let http = egress.http(LIMIT, 0).unwrap();
            for host in ["target.test", "127.0.0.1", "localhost"] {
                let answer = get(&http, &format!("http://{host}:{port}/")).await;
                println!("<{}>", answer.unwrap());
            }
        }
        return;
    }
    let proxy = serve("127.0.0.1:0", None, |_, _| plain(418)).await;
    let target = serve("127.0.0.1:0", None, |_, _| plain(200)).await;
    let run = async |names: &'static [&str]| {
        let (proxy, target) = (proxy.addr.to_string(), target.addr.to_string());
        let child = tokio::task::spawn_blocking(move || {
            let mut child = Command::new(std::env::current_exe().unwrap());
            let test = "egress::tests::the_proxy_of_the_environment";
            child
                .args(["--exact", test, "--nocapture"])
                .env(TARGET, target);
            for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
                child.env_remove(name).env_remove(name.to_lowercase());
            }
            child
                .envs(names.iter().map(|n| (n, &proxy)))
                .output()
                .unwrap()
        });
        let child = child.await.unwrap();
        assert!(child.status.success(), "{child:?}");
        let out = String::from_utf8(child.stdout).unwrap();
        let answers = out.split('<').skip(1).map(|s| s[..3].to_owned());
        answers.collect::<Vec<_>>().join(" ")
    };
    let all = &["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"];
    assert_eq!(run(all).await, "200 200 200 418 200 200");
    assert_eq!(run(&["ALL_PROXY"]).await, "200 200 200 200 200 200");
}
