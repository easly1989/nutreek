//! The accept loop. `axum::serve` has no time limits; these are the ones of DV-11, and a cap on the
//! connections (DV-43).

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::ConnectInfo;
use hyper::body::{Frame, Incoming, SizeHint};
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, Sleep, sleep, sleep_until, timeout};
use tokio_io_timeout::TimeoutStream;
use tower::ServiceExt as _;
use tower_http::timeout::RequestBodyTimeoutLayer;

use crate::Proxies;
use crate::client::{is_local, network};
use crate::log::{Level, log};

/// What a client may take. A handler may take longer.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// From the first byte of a request to the end of its headers.
    pub header: Duration,
    /// Between two pieces of a request body.
    pub body: Duration,
    /// For the whole of it, however steadily it comes.
    pub whole_body: Duration,
    /// Until the client takes the next piece of the answer.
    pub write: Duration,
    /// Between two requests.
    pub idle: Duration,
    /// For the requests that are running when the server stops.
    pub drain: Duration,
    pub connections: usize,
    /// Of a public address, or of an IPv6 /64. Proxies carry everybody's requests: the trusted ones
    /// have no such cap, nor have loopback and private addresses, which may be one nobody listed.
    pub connections_per_address: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            header: Duration::from_secs(10),
            body: Duration::from_secs(30),
            // The biggest photo at 0.7 Mbit/s.
            whole_body: Duration::from_secs(120),
            write: Duration::from_secs(30),
            idle: Duration::from_secs(120),
            drain: Duration::from_secs(10),
            connections: 1024,
            connections_per_address: 128,
        }
    }
}

const MAX_HEADERS: usize = 16 << 10;

/// Serves until `shutdown`, then lets the running requests end. An error when some did not.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    proxies: &Proxies,
    limits: Limits,
    shutdown: impl Future<Output = ()>,
) -> io::Result<()> {
    let app = app.layer(RequestBodyTimeoutLayer::new(limits.body));
    let (stop, stopping) = watch::channel(false);
    // Each connection holds a sender: the channel ends with the last one.
    let (open, mut all_closed) = mpsc::channel::<Infallible>(1);
    let places = Arc::new(Mutex::new(HashMap::new()));
    let mut warned: Option<Instant> = None;
    let mut shutdown = pin!(shutdown);
    loop {
        let (tcp, peer) = tokio::select! {
            () = &mut shutdown => break,
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    // Too many open files, as a rule: they are not freed at once.
                    log(Level::Warn, "accept failed", &[("err", e.to_string().into())]);
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let ip = peer.ip().to_canonical();
        let place = match Place::take(&places, ip, proxies, &limits) {
            Ok(place) => place,
            Err(cap) => {
                if warned.is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
                    warned = Some(Instant::now());
                    let fields = [("cap", cap.into())];
                    log(
                        Level::Warn,
                        "too many connections: some are refused",
                        &fields,
                    );
                }
                continue; // closes it
            }
        };
        let (app, stopping, open) = (app.clone(), stopping.clone(), open.clone());
        tokio::spawn(async move {
            connection(tcp, peer, app, limits, stopping).await;
            drop((place, open));
        });
    }
    drop((listener, open));
    stop.send_replace(true);
    match timeout(limits.drain, all_closed.recv()).await {
        Ok(_) => Ok(()),
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "some requests did not end in time",
        )),
    }
}

type Places = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// One connection in the count of its network.
struct Place(Places, IpAddr);

impl Place {
    /// The error is the cap that is reached.
    fn take(
        places: &Places,
        ip: IpAddr,
        proxies: &Proxies,
        limits: &Limits,
    ) -> Result<Self, &'static str> {
        let only_total = proxies.trusts(ip) || is_local(ip);
        let ip = network(ip);
        let mut open = places.lock().unwrap_or_else(PoisonError::into_inner);
        if open.values().sum::<usize>() >= limits.connections {
            return Err("total");
        }
        let mine = open.entry(ip).or_default();
        if !only_total && *mine >= limits.connections_per_address {
            return Err("address");
        }
        *mine += 1;
        Ok(Self(places.clone(), ip))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match open.get_mut(&self.1) {
            Some(n) if *n > 1 => *n -= 1,
            _ => drop(open.remove(&self.1)),
        }
    }
}

/// hyper has one limit for the headers and for the time between requests. It gets the second; the
/// first needs to know when a request begins. Half a request sent together with the one before it
/// has only the second.
#[derive(Clone, Copy)]
enum Phase {
    /// Headers are being read since then.
    Headers(Instant),
    /// From the end of the headers to the end of the answer.
    Busy,
    Idle,
}

async fn connection(
    tcp: TcpStream,
    peer: SocketAddr,
    app: Router,
    limits: Limits,
    mut stopping: watch::Receiver<bool>,
) {
    let _ = tcp.set_nodelay(true);
    let (phase, mut watched) = watch::channel(Phase::Headers(Instant::now()));
    let mut io = TimeoutStream::new(tcp);
    // Not the read timeout: hyper reads while a handler works, to see the client leave.
    io.set_write_timeout(Some(limits.write));
    let io = TokioIo::new(Watched {
        io: Box::pin(io),
        phase: phase.clone(),
    });
    let service = hyper::service::service_fn(move |mut req: hyper::Request<Incoming>| {
        phase.send_replace(Phase::Busy);
        let busy = Busy(phase.clone());
        req.extensions_mut().insert(ConnectInfo(peer));
        let late = Box::pin(sleep(limits.whole_body));
        let answer = app.clone().oneshot(req.map(|body| Timed { body, late }));
        async move {
            let res = answer.await?;
            Ok::<_, Infallible>(res.map(|body| Answer { body, _busy: busy }))
        }
    });
    let mut http = http1::Builder::new();
    http.timer(TokioTimer::new())
        .header_read_timeout(limits.idle)
        .max_buf_size(MAX_HEADERS);
    let mut conn = pin!(http.serve_connection(io, service));
    let mut told = false;
    loop {
        tokio::select! {
            // An error is a client that left or broke the protocol: nothing to do here.
            _ = conn.as_mut() => return,
            () = slow_headers(&mut watched, limits.header) => return,
            _ = stopping.wait_for(|stop| *stop), if !told => {
                conn.as_mut().graceful_shutdown();
                told = true;
            }
        }
    }
}

/// Ends when a client takes longer than `limit` to send the headers of a request.
async fn slow_headers(phase: &mut watch::Receiver<Phase>, limit: Duration) {
    loop {
        let now = *phase.borrow_and_update();
        let late = async {
            match now {
                Phase::Headers(since) => sleep_until(since + limit).await,
                Phase::Busy | Phase::Idle => std::future::pending().await,
            }
        };
        tokio::select! {
            () = late => return,
            changed = phase.changed() => if changed.is_err() {
                return; // the connection is gone
            },
        }
    }
}

/// Ends the phase when it is dropped: with the answer, or with the request if the client leaves.
struct Busy(watch::Sender<Phase>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.send_replace(Phase::Idle);
    }
}

/// The body of a request, which has to be there by a time. What arrived before still counts for a
/// handler that is slow to read it.
struct Timed {
    body: Incoming,
    late: Pin<Box<Sleep>>,
}

impl HttpBody for Timed {
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if let Poll::Ready(frame) = Pin::new(&mut self.body).poll_frame(cx) {
            return Poll::Ready(frame.map(|f| f.map_err(Into::into)));
        }
        ready!(self.late.as_mut().poll(cx));
        let late = io::Error::new(io::ErrorKind::TimedOut, "the body took too long");
        Poll::Ready(Some(Err(late.into())))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

struct Answer {
    body: Body,
    _busy: Busy,
}

impl HttpBody for Answer {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Notices the first byte of a request.
struct Watched {
    io: Pin<Box<TimeoutStream<TcpStream>>>,
    phase: watch::Sender<Phase>,
}

impl AsyncRead for Watched {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(self.io.as_mut().poll_read(cx, buf))?;
        if buf.filled().len() > before {
            self.phase.send_if_modified(|phase| {
                let first = matches!(phase, Phase::Idle);
                if first {
                    *phase = Phase::Headers(Instant::now());
                }
                first
            });
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Watched {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.io.as_mut().poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        self.io.as_mut().poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.io.as_mut().poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.io.as_mut().poll_shutdown(cx)
    }
}

#[test]
fn places_of_a_network() {
    let limits = Limits {
        connections: 5,
        connections_per_address: 2,
        ..Limits::default()
    };
    let proxies = Proxies::parse("2001:db8:9::1").unwrap();
    let places = Places::default();
    let take = |ip: &str| Place::take(&places, ip.parse().unwrap(), &proxies, &limits);
    let first = take("2001:db8::1").ok().unwrap();
    let _second = take("2001:db8::2").ok().unwrap();
    assert_eq!(take("2001:db8::3").err(), Some("address"), "the same /64");
    let other = take("2001:db8:0:1::1").ok().unwrap();
    drop((first, other));
    let _again = take("2001:db8::3").ok().unwrap();
    // What may be a proxy has the total only.
    for ip in ["10.0.0.1", "127.0.0.1", "fd00::1", "2001:db8:9::1"] {
        let three = [take(ip), take(ip), take(ip)];
        assert!(three.iter().all(Result::is_ok), "{ip}");
        assert_eq!(take("192.0.2.1").err(), Some("total"));
    }
    assert_eq!(
        places.lock().unwrap().len(),
        1,
        "the count of a network ends"
    );
}
