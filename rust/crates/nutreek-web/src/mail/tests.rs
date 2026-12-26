//! A small server takes the mails, in the three modes of `NUTREEK_SMTP_TLS`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rustls::pki_types::CertificateDer;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::*;
use crate::egress::tests::{certificate, dns, only_public};

pub(crate) type Log = Arc<Mutex<String>>;

/// What the server offers beside a sign-in.
const STARTTLS: &str = "250-STARTTLS\r\n";
const UTF8: &str = "250-8BITMIME\r\n250-SMTPUTF8\r\n";

/// Answers one conversation; returns the stream when the client asks for STARTTLS.
async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    greet: bool,
    offer: &str,
    log: &Log,
) -> Option<S> {
    let mut stream = BufReader::new(stream);
    if greet {
        stream.write_all(b"220 mail.test\r\n").await.ok()?;
    }
    let (mut line, mut data) = (String::new(), false);
    while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
        log.lock().unwrap().push_str(&line);
        let answer = match line.trim_end().split(' ').next().unwrap() {
            "." if data => {
                data = false;
                "250 ok\r\n"
            }
            _ if data => "",
            "EHLO" => &format!("250-mail.test\r\n{offer}250 HELP\r\n"),
            "STARTTLS" => {
                stream.write_all(b"220 go\r\n").await.ok()?;
                return Some(stream.into_inner());
            }
            "AUTH" if line.contains(&STANDARD.encode("\0robot\0s3cret")) => "235 ok\r\n",
            "AUTH" => "535 no\r\n",
            "DATA" => {
                data = true;
                "354 go\r\n"
            }
            "RCPT" if line.contains("refused") => "550 no\r\n",
            "QUIT" => "221 bye\r\n",
            _ => "250 ok\r\n",
        };
        stream.write_all(answer.as_bytes()).await.ok()?;
        line.clear();
    }
    None
}

/// Returns the port and what the clients said.
async fn sink(security: Security, offer: &'static str, tls: TlsAcceptor) -> (u16, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    sink_at(listener, security, offer, tls)
}

fn sink_at(
    listener: TcpListener,
    security: Security,
    offer: &'static str,
    tls: TlsAcceptor,
) -> (u16, Log) {
    let (port, log) = (listener.local_addr().unwrap().port(), Log::default());
    let out = log.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            if security == Security::Tls {
                if let Ok(stream) = tls.accept(tcp).await {
                    talk(stream, true, offer, &log).await;
                }
            } else if let Some(tcp) = talk(tcp, true, offer, &log).await
                && let Ok(stream) = tls.accept(tcp).await
            {
                log.lock().unwrap().push_str("<TLS>\r\n");
                talk(stream, false, "", &log).await;
            }
        }
    });
    (port, out)
}

/// The operator's way out, where every name is this machine.
fn way_out(roots: Vec<CertificateDer<'static>>) -> Egress {
    let mut egress = Egress::operator(roots);
    dns(&mut egress, &[&["127.0.0.1"]]);
    egress
}

fn smtp(security: Security, port: u16, host: &str) -> Smtp {
    Smtp {
        host: host.into(),
        port,
        user: "robot".into(),
        password: "s3cret".into(),
        from: "Nutreek è qui <nutreek@example.com>".into(),
        security,
    }
}

/// For the tests of the pages: a server that takes every mail but those to an address with "refused".
pub(crate) async fn working() -> (Arc<Mailer>, Log) {
    let (_, acceptor) = certificate("mail.test", 2999);
    let (port, log) = sink(Security::None, "", acceptor).await;
    (at(port), log)
}

pub(crate) fn at(port: u16) -> Arc<Mailer> {
    let mailer = Mailer::new(smtp(Security::None, port, "localhost"), way_out(vec![]));
    mailer.unwrap().into()
}

/// Nobody listens there.
pub(crate) fn broken() -> Arc<Mailer> {
    at(9)
}

pub(crate) struct Mail {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// The mails that the server took, the first one first.
pub(crate) fn mails(log: &Log) -> Vec<Mail> {
    let log = log.lock().unwrap().clone();
    let mails = log.split("DATA\r\n").skip(1).map(|rest| {
        let mail = rest.split("\r\n.\r\n").next().unwrap();
        let mut parts = content(&mail.replace("\r\n..", "\r\n.")).into_iter();
        let mut head = parts.next().unwrap().0;
        let mut text = || parts.next().unwrap().1.replace("\r\n", "\n");
        Mail {
            to: head.remove("to").unwrap(),
            subject: head.remove("subject").unwrap(),
            text: text(),
            html: text(),
        }
    });
    mails.collect()
}

async fn send(smtp: Smtp, egress: &Egress) -> std::result::Result<(), String> {
    let mailer = Mailer::new(smtp, egress.clone()).unwrap();
    let sent = mailer.send(LIMIT, "zoe@example.com", "Ciao", "Ciao", "<p>Ciao</p>");
    sent.await.map_err(|e| e.to_string())
}

/// The headers by name, unfolded and decoded.
fn headers(text: &str) -> BTreeMap<String, String> {
    let text = text.replace("\r\n ", " ").replace('"', "");
    let decoded = |value: &str| {
        // The space between two encoded words is not part of the text.
        let value = value.replace("?= =?", "?==?");
        let mut out = String::new();
        let mut rest = &*value;
        while let Some((before, word)) = rest.split_once("=?utf-8?") {
            let (text, after) = word[2..].split_once("?=").unwrap();
            let bytes = if word.starts_with('b') {
                STANDARD.decode(text).unwrap()
            } else {
                unquote(&text.replace('_', " "))
            };
            out = out + before + &String::from_utf8(bytes).unwrap();
            rest = after;
        }
        out + rest
    };
    let lines = text.lines().filter_map(|l| l.split_once(": "));
    lines
        .map(|(name, value)| (name.to_lowercase(), decoded(value)))
        .collect()
}

fn unquote(text: &str) -> Vec<u8> {
    quoted_printable::decode(text, quoted_printable::ParseMode::Strict).unwrap()
}

/// Everything a mail says: its headers, without what is new in each one, and those of its parts with
/// their text.
fn content(mail: &str) -> Vec<(BTreeMap<String, String>, String)> {
    let (head, body) = mail.split_once("\r\n\r\n").unwrap();
    let mut head = headers(head);
    // An address alone is the same with and without its brackets.
    let to = head["to"].trim_matches(['<', '>']).to_owned();
    head.insert("to".into(), to);
    assert!(head.remove("date").unwrap().ends_with(" +0000"));
    let id = head.remove("message-id").unwrap();
    assert!(
        id.starts_with('<') && id.ends_with("@example.com>") && id.len() == 38,
        "{id}"
    );
    let kind = head.remove("content-type").unwrap();
    let boundary = kind
        .strip_prefix("multipart/alternative; boundary=")
        .unwrap();
    let body = format!("\r\n{body}");
    let mut parts: Vec<_> = body.split(&format!("\r\n--{boundary}")).collect();
    assert_eq!(parts.remove(0), "");
    assert_eq!(parts.pop().map(str::trim_end), Some("--"));
    let mut all = vec![(head, String::new())];
    for part in parts {
        let (head, text) = part.split_once("\r\n\r\n").unwrap();
        all.push((headers(head), String::from_utf8(unquote(text)).unwrap()));
    }
    all
}

/// `go.eml` is what the sink of internal/mailer/mailer_test.go got for the same mail.
#[tokio::test]
async fn says_what_go_says() {
    let (_, acceptor) = certificate("mail.test", 2999);
    let (port, log) = sink(Security::None, "", acceptor).await;
    let mailer = Mailer::new(smtp(Security::None, port, "localhost"), way_out(vec![])).unwrap();
    let text = "Ciao Zoë,\n\nperché non reimposti la password? È facile: apri il collegamento qui \
                sotto, che è più lungo di una riga.\n\n\
                https://nutreek.example.com/reset/abc_DEF-123=\n\n\
                .un punto e uno spazio alla fine \n";
    let html = "<!doctype html><html lang=\"it\"><body style=\"margin:0;padding:24px;\
                background:#f7f8fa;font-family:Arial,Helvetica,sans-serif;color:#1f2328\">\
                <p>Ciao Zoë, è più facile così</p></body></html>";
    let subject = "Reimposta la password di Nutreek: è più facile di così, perché basta un clic";
    mailer
        .send(LIMIT, "zoe@example.com", subject, text, html)
        .await
        .unwrap();

    let log = log.lock().unwrap().clone();
    let (commands, mail) = log.split_once("DATA\r\n").unwrap();
    let login = STANDARD.encode("\0robot\0s3cret");
    assert_eq!(
        commands,
        format!(
            "EHLO localhost\r\nAUTH PLAIN {login}\r\nMAIL FROM:<nutreek@example.com>\r\n\
             RCPT TO:<zoe@example.com>\r\n"
        )
    );
    let mail = mail.strip_suffix("\r\n.\r\nQUIT\r\n").unwrap();
    assert!(
        mail.is_ascii() && mail.lines().all(|l| l.len() <= 78),
        "{mail}"
    );
    let mail = mail.replace("\r\n..", "\r\n.");
    let go = include_str!("go.eml").replace('\n', "\r\n");
    assert_eq!(content(&mail), content(&go));
    let said = &content(&mail)[0].0;
    assert_eq!(said["subject"], subject);
}

#[tokio::test]
async fn encrypted() {
    let (root, acceptor) = certificate("mail.test", 2999);
    for security in [Security::StartTls, Security::Tls] {
        let offer = if security == Security::StartTls {
            STARTTLS
        } else {
            ""
        };
        let (port, log) = sink(security, offer, acceptor.clone()).await;
        let egress = way_out(vec![root.clone()]);
        send(smtp(security, port, "mail.test"), &egress)
            .await
            .unwrap();
        let log = log.lock().unwrap().clone();
        let start = if security == Security::StartTls {
            "EHLO localhost\r\nSTARTTLS\r\n<TLS>\r\nEHLO localhost\r\nAUTH PLAIN "
        } else {
            "EHLO localhost\r\nAUTH PLAIN "
        };
        assert!(
            log.starts_with(start) && log.ends_with(".\r\nQUIT\r\n"),
            "{log}"
        );
    }
}

#[tokio::test]
async fn bad_certificates() {
    for security in [Security::StartTls, Security::Tls] {
        for (host, until, known, why) in [
            ("mail.test", 2021, true, "expired"),
            ("other.test", 2999, true, "not valid for name"),
            ("mail.test", 2999, false, "UnknownIssuer"),
        ] {
            let (root, acceptor) = certificate("mail.test", until);
            let (port, log) = sink(security, STARTTLS, acceptor).await;
            let egress = way_out(if known { vec![root] } else { vec![] });
            let error = send(smtp(security, port, host), &egress).await.unwrap_err();
            assert!(
                error.contains("certificate") && error.contains(why),
                "{error}"
            );
            assert!(!log.lock().unwrap().contains("AUTH"));
        }
    }
}

/// STARTTLS that is not offered is no reason to go on in clear, and a password goes in clear only to
/// this machine.
#[tokio::test]
async fn in_clear() {
    let (_, acceptor) = certificate("mail.test", 2999);
    let egress = way_out(vec![]);
    let (port, log) = sink(Security::None, "", acceptor).await;
    let error = send(smtp(Security::StartTls, port, "localhost"), &egress).await;
    assert!(error.unwrap_err().contains("STARTTLS"));
    // By the name of the setting, not by its address.
    let error = send(smtp(Security::None, port, "mail.test"), &egress).await;
    assert!(error.unwrap_err().contains("unencrypted"));
    assert!(!log.lock().unwrap().contains("AUTH"));

    for host in ["localhost", "127.0.0.1"] {
        send(smtp(Security::None, port, host), &egress)
            .await
            .unwrap();
    }
    let mut open = smtp(Security::None, port, "mail.test");
    open.user.clear();
    send(open, &egress).await.unwrap();

    let mut wrong = smtp(Security::None, port, "localhost");
    wrong.password = "an0ther".into();
    let error = send(wrong, &egress).await.unwrap_err();
    assert!(
        error.contains("535") && !error.contains("an0ther"),
        "{error}"
    );
}

/// The mailer dials the addresses of the guard and never resolves the name itself.
#[tokio::test]
async fn only_through_the_guard() {
    let (root, acceptor) = certificate("mail.test", 2999);
    let (port, log) = sink(Security::StartTls, STARTTLS, acceptor).await;
    let mut egress = Egress::operator(vec![root]);
    let asked = dns(&mut egress, &[&["127.0.0.1"], &["127.0.0.9"]]);
    send(smtp(Security::StartTls, port, "mail.test"), &egress)
        .await
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), ["mail.test"]);

    only_public(&mut egress);
    log.lock().unwrap().clear();
    for host in ["mail.test", "127.0.0.1"] {
        let error = send(smtp(Security::StartTls, port, host), &egress).await;
        assert!(error.unwrap_err().contains("is not public"));
    }
    assert!(log.lock().unwrap().is_empty());
}

/// It takes the connection and says nothing. The clock runs by itself once it did.
#[tokio::test]
async fn a_silent_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _open = listener.accept().await.unwrap();
        tokio::time::pause();
        std::future::pending::<()>().await;
    });
    let start = Instant::now();
    let error = send(smtp(Security::None, port, "localhost"), &way_out(vec![])).await;
    assert!(error.unwrap_err().contains("too long"));
    assert!((40..50).contains(&start.elapsed().as_secs()));
}

/// Only what comes before the addresses says that the server is down, and only for a while.
#[tokio::test]
async fn when_mail_is_down() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    drop(listener);
    let smtp = smtp(Security::None, at.port(), "localhost");
    let mailer = Mailer::new(smtp, way_out(vec![])).unwrap();
    assert!(!mailer.is_down(), "nobody tried");
    assert!(
        mailer
            .send(LIMIT, "a@example.com", "x", "", "")
            .await
            .is_err()
    );
    assert!(mailer.is_down());

    let (_, acceptor) = certificate("mail.test", 2999);
    let listener = TcpListener::bind(at).await.unwrap();
    sink_at(listener, Security::None, "", acceptor);
    let refused = mailer.send(LIMIT, "refused@example.com", "x", "", "").await;
    assert!(refused.unwrap_err().to_string().contains("550"));
    assert!(
        !mailer.is_down(),
        "the server answers: the address is the reason"
    );

    tokio::time::pause();
    let late = mailer.open(Instant::now() - Duration::from_secs(1)).await;
    assert!(late.is_err() && mailer.is_down(), "it takes too long");
    tokio::time::advance(DOWN - Duration::from_secs(1)).await;
    assert!(mailer.is_down());
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(!mailer.is_down());
}

#[tokio::test]
async fn addresses() {
    let (_, acceptor) = certificate("mail.test", 2999);
    let (port, log) = sink(Security::None, "", acceptor.clone()).await;
    let with = |port, from: &str| {
        let from = from.into();
        let smtp = smtp(Security::None, port, "localhost");
        Mailer::new(Smtp { from, ..smtp }, way_out(vec![]))
    };
    for from in [
        "nutreek@example.com",
        "<nutreek@example.com>",
        "Nutreek <nutreek@localhost>",
        "\"Casa, Rossi\" <nutreek@example.com>",
        "nutreek@[192.0.2.1]",
    ] {
        assert!(with(port, from).is_ok(), "{from}");
    }
    for from in [
        "",
        "nutreek",
        "a@example.com, b@example.com",
        "a@example.com\r\nBcc: b@example.com",
    ] {
        let error = with(port, from).err().map(|e| e.to_string());
        assert!(error.unwrap().starts_with("NUTREEK_SMTP_FROM: "), "{from}");
    }

    let mailer = with(port, "nutreek@example.com").unwrap();
    for (to, subject) in [
        ("a@example.com", "x\r\nBcc: b@example.com"),
        ("a@example.com\r\nBcc: b@example.com", "x"),
        // The server does not take such an address (DV-104).
        ("perché@example.com", "x"),
    ] {
        assert!(
            mailer.send(LIMIT, to, subject, "", "").await.is_err(),
            "{to} {subject}"
        );
    }
    assert!(!log.lock().unwrap().contains("MAIL"));
    // What Go let in at registration.
    mailer
        .send(LIMIT, "Zoë <zoe@example.com>", "x", "", "")
        .await
        .unwrap();
    assert!(
        log.lock()
            .unwrap()
            .contains("RCPT TO:<zoe@example.com>\r\n")
    );

    let (port, log) = sink(Security::None, UTF8, acceptor).await;
    let mailer = with(port, "nutreek@example.com").unwrap();
    mailer
        .send(LIMIT, "perché@example.com", "x", "", "")
        .await
        .unwrap();
    assert!(
        log.lock()
            .unwrap()
            .contains("RCPT TO:<perché@example.com>\r\n")
    );
}

#[test]
fn the_password_is_not_printed() {
    let text = format!("{:?}", smtp(Security::Tls, 465, "mail.example.com"));
    assert!(text.contains("mail.example.com"), "{text}");
    assert!(
        !text.contains("s3cret") && !text.contains("robot"),
        "{text}"
    );
}
