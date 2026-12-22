//! Slow clients (S11, DV-11). `axum::serve` sets no time limit at all, so P09 needs a loop like
//! `serve` here: hyper's header timeout, tower-http's body timeout, and a limit on stalled writes.

use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::routing::{get, post};
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_io_timeout::TimeoutStream;
use tower_http::timeout::RequestBodyTimeoutLayer;

const LIMIT: Duration = Duration::from_millis(300);

/// Tells `closed` each time a connection ends.
async fn serve(listener: TcpListener, app: Router, closed: mpsc::UnboundedSender<()>) {
    let app = app.layer(RequestBodyTimeoutLayer::new(LIMIT)); // between two pieces of a body
    loop {
        let (tcp, _) = listener.accept().await.unwrap();
        let (app, closed) = (app.clone(), closed.clone());
        tokio::spawn(async move {
            let mut io = TimeoutStream::new(tcp);
            // Not the read timeout: hyper reads while a handler works, to see the client leave.
            io.set_write_timeout(Some(LIMIT));
            let io = TokioIo::new(Box::pin(io));
            let mut http = http1::Builder::new();
            // It also runs between two requests, so it is the idle timeout too.
            http.timer(TokioTimer::new()).header_read_timeout(LIMIT);
            let service = TowerToHyperService::new(app);
            let _ = http.serve_connection(io, service).await;
            let _ = closed.send(());
        });
    }
}

async fn start() -> (std::net::SocketAddr, mpsc::UnboundedReceiver<()>) {
    let slow = async || {
        sleep(LIMIT * 3).await;
        "slow"
    };
    let app = Router::new()
        .route("/", get(async || "ok"))
        .route("/upload", post(async |body: Bytes| body.len().to_string()))
        .route("/big", get(async || vec![b'x'; 64 << 20]))
        .route("/slow", get(slow));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(serve(listener, app, tx));
    (addr, rx)
}

/// Sends `request`, reads the start of the answer if there is to be one, then does nothing: the
/// server must let go of the connection.
async fn released(request: &str, answer: &str) {
    let (addr, mut closed) = start().await;
    let mut client = TcpStream::connect(addr).await.unwrap();
    client.write_all(request.as_bytes()).await.unwrap();
    if !answer.is_empty() {
        let mut buf = vec![0; 1024];
        let read = timeout(Duration::from_secs(20), client.read(&mut buf)).await;
        let n = read.expect("no answer").unwrap();
        let got = String::from_utf8_lossy(&buf[..n]);
        assert!(got.starts_with(answer), "{got}");
    }
    let end = timeout(Duration::from_secs(20), closed.recv()).await;
    assert!(end.is_ok(), "still connected after {request:?}");
    drop(client);
}

#[tokio::test]
async fn half_a_header() {
    released("GET / HTTP/1.1\r\nHost: x\r\n", "").await;
}

#[tokio::test]
async fn nothing_after_an_answer() {
    released("GET / HTTP/1.1\r\nHost: x\r\n\r\n", "HTTP/1.1 200 OK").await;
}

#[tokio::test]
async fn half_a_body() {
    let head = "POST /upload HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nhalf";
    released(head, "HTTP/1.1 4").await;
}

#[tokio::test]
async fn an_answer_nobody_reads() {
    released("GET /big HTTP/1.1\r\nHost: x\r\n\r\n", "").await;
}

/// The limits are on the client: a handler may take longer.
#[tokio::test]
async fn a_slow_handler_answers() {
    let (addr, _closed) = start().await;
    let mut client = TcpStream::connect(addr).await.unwrap();
    let request = b"GET /slow HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
    client.write_all(request).await.unwrap();
    let mut got = String::new();
    client.read_to_string(&mut got).await.unwrap();
    assert!(got.ends_with("slow"), "{got}");
}
