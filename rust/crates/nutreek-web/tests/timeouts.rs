//! Slow clients (S11, DV-11), too many of them, and the end of the server.

use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::routing::{get, post};
use nutreek_web::{Limits, Proxies, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

const LIMIT: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(60);

/// Every limit but the ones of the test is far away.
fn far() -> Limits {
    Limits {
        header: LONG,
        body: LONG,
        whole_body: LONG,
        write: LONG,
        idle: LONG,
        drain: LIMIT * 10,
        connections: 100,
        connections_per_address: 100,
    }
}

struct Server {
    addr: std::net::SocketAddr,
    stop: oneshot::Sender<()>,
    end: JoinHandle<std::io::Result<()>>,
}

async fn start(limits: Limits, proxies: &'static str) -> Server {
    let slow = async || {
        sleep(LIMIT * 3).await;
        "slow"
    };
    let app = Router::new()
        .route("/", get(async || "ok"))
        .route("/upload", post(async |body: Bytes| body.len().to_string()))
        .route("/big", get(async || vec![b'x'; 64 << 20]))
        .route("/slow", get(slow))
        .route("/never", get(std::future::pending::<()>));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel();
    let end = tokio::spawn(async move {
        let proxies = Proxies::parse(proxies).unwrap();
        let stopped = async { drop(stopped.await) };
        serve(listener, app, &proxies, limits, stopped).await
    });
    Server { addr, stop, end }
}

/// Sends `request`, reads the start of the answer if there is to be one, then does nothing: the
/// server must let go of the connection.
async fn released(limits: Limits, request: &str, answer: &str) {
    let server = start(limits, "none").await;
    let mut client = TcpStream::connect(server.addr).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    if !answer.is_empty() {
        let got = read(&mut client).await;
        assert!(got.starts_with(answer), "{got}");
    }
    if request.contains("/big") {
        sleep(LIMIT * 4).await; // the end is behind the bytes that are not read
    } else {
        while !read(&mut client).await.is_empty() {}
    }
    // With the connection closed there is nothing left to wait for.
    let stopping = Instant::now();
    server.stop.send(()).unwrap();
    server.end.await.unwrap().unwrap();
    assert!(
        stopping.elapsed() < LIMIT * 2,
        "still connected: {request:?}"
    );
    drop(client);
}

async fn read(client: &mut TcpStream) -> String {
    let mut buf = vec![0; 1024];
    let read = timeout(LONG / 3, client.read(&mut buf)).await;
    let n = read.expect("no answer").unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

const GET: &str = "GET / HTTP/1.1\r\nHost: x\r\n\r\n";
const HALF: &str = "GET / HTTP/1.1\r\nHost: x\r\n";

fn header() -> Limits {
    let header = LIMIT;
    Limits { header, ..far() }
}

#[tokio::test]
async fn half_a_header() {
    released(header(), HALF, "").await;
    released(header(), "", "").await;
}

/// The limit of the headers holds for the second request too, and not for the time before it.
#[tokio::test]
async fn half_a_header_after_a_request() {
    let server = start(header(), "none").await;
    let mut client = TcpStream::connect(server.addr).await.unwrap();
    for _ in 0..2 {
        client.write_all(GET.as_bytes()).await.unwrap();
        assert!(read(&mut client).await.starts_with("HTTP/1.1 200 OK"));
        sleep(LIMIT * 2).await; // idle
    }
    client.write_all(HALF.as_bytes()).await.unwrap();
    assert_eq!(read(&mut client).await, "", "closed");
}

#[tokio::test]
async fn nothing_after_an_answer() {
    let idle = LIMIT;
    released(Limits { idle, ..far() }, GET, "HTTP/1.1 200 OK").await;
}

#[tokio::test]
async fn half_a_body() {
    let head = "POST /upload HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nhalf";
    let body = LIMIT;
    released(Limits { body, ..header() }, head, "HTTP/1.1 4").await;
}

/// Every piece is in time, and the whole would take for ever.
#[tokio::test]
async fn a_body_in_drops() {
    let limits = Limits {
        body: LIMIT * 2,
        whole_body: LIMIT * 4,
        ..far()
    };
    let server = start(limits, "none").await;
    let client = TcpStream::connect(server.addr).await.unwrap();
    let (mut from, mut to) = client.into_split();
    let head = "POST /upload HTTP/1.1\r\nHost: x\r\nContent-Length: 1000\r\n\r\n";
    to.write_all(head.as_bytes()).await.unwrap();
    let started = Instant::now();
    let drops = tokio::spawn(async move {
        while to.write_all(b"x").await.is_ok() {
            sleep(LIMIT / 3).await;
        }
    });
    let mut buf = [0; 10];
    let n = timeout(LONG / 3, from.read(&mut buf)).await;
    let n = n.expect("no answer").unwrap();
    assert_eq!(&buf[..n], b"HTTP/1.1 4");
    let took = started.elapsed();
    assert!(took >= LIMIT * 3 && took < LIMIT * 12, "{took:?}");
    drops.abort();
}

#[tokio::test]
async fn an_answer_nobody_reads() {
    let write = LIMIT;
    let big = "GET /big HTTP/1.1\r\nHost: x\r\n\r\n";
    released(Limits { write, ..far() }, big, "").await;
}

#[tokio::test]
async fn headers_have_a_size() {
    let server = start(far(), "none").await;
    for (size, want) in [(12 << 10, "HTTP/1.1 200"), (17 << 10, "HTTP/1.1 431")] {
        let mut client = TcpStream::connect(server.addr).await.unwrap();
        let long = "a".repeat(size);
        let request = format!("{HALF}X-Long: {long}\r\n\r\n");
        client.write_all(request.as_bytes()).await.unwrap();
        let got = read(&mut client).await;
        assert!(got.starts_with(want), "{size}: {got}");
    }
}

/// The limits are on the client: a handler may take longer, also when the server is stopping.
#[tokio::test]
async fn a_slow_handler_answers() {
    let all = Limits {
        header: LIMIT,
        body: LIMIT,
        whole_body: LIMIT,
        write: LIMIT,
        idle: LIMIT,
        ..far()
    };
    let server = start(all, "none").await;
    let mut client = TcpStream::connect(server.addr).await.unwrap();
    let request = b"GET /slow HTTP/1.1\r\nHost: x\r\n\r\n";
    client.write_all(request).await.unwrap();
    sleep(LIMIT).await;
    server.stop.send(()).unwrap();
    let mut got = String::new();
    client.read_to_string(&mut got).await.unwrap();
    assert!(got.ends_with("slow"), "{got}");
    server.end.await.unwrap().unwrap();
    assert!(TcpStream::connect(server.addr).await.is_err());
}

#[tokio::test]
async fn the_end_does_not_wait_for_ever() {
    let server = start(far(), "none").await;
    let mut client = TcpStream::connect(server.addr).await.unwrap();
    let request = b"GET /never HTTP/1.1\r\nHost: x\r\n\r\n";
    client.write_all(request).await.unwrap();
    sleep(LIMIT).await;
    let stopping = Instant::now();
    server.stop.send(()).unwrap();
    assert!(server.end.await.unwrap().is_err());
    let took = stopping.elapsed();
    assert!(took >= LIMIT * 9 && took < LIMIT * 30, "{took:?}");
}

#[tokio::test]
async fn too_many_connections() {
    let limits = Limits {
        connections: 3,
        connections_per_address: 2,
        ..far()
    };
    // Loopback has only the total, listed or not.
    for (proxies, allowed) in [("none", 3), ("127.0.0.1", 3)] {
        let server = start(limits, proxies).await;
        let mut open = Vec::new();
        for i in 0..4 {
            let mut client = TcpStream::connect(server.addr).await.unwrap();
            // The one that is closed at once may refuse the bytes.
            let _ = client.write_all(GET.as_bytes()).await;
            let answered = read(&mut client).await.starts_with("HTTP/1.1 200");
            assert_eq!(answered, i < allowed, "{proxies}, connection {i}");
            open.push(client);
        }
        drop(open.remove(0));
        sleep(LIMIT).await;
        let mut client = TcpStream::connect(server.addr).await.unwrap();
        client.write_all(GET.as_bytes()).await.unwrap();
        assert!(read(&mut client).await.starts_with("HTTP/1.1 200"));
    }
}
