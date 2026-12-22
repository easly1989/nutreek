//! (c) SMTP against a small local server, in the three modes of `NUTREEK_SMTP_TLS`.

mod common;

use std::sync::{Arc, Mutex};

use base64::{Engine, engine::general_purpose::STANDARD};
use common::{certificate, dns};
use rustls::pki_types::CertificateDer;
use spike_outbound::{
    egress::Egress,
    mail::{Mailer, Tls},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;

type Log = Arc<Mutex<String>>;

/// Answers one conversation; returns the stream when the client asks for STARTTLS.
async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    greet: bool,
    starttls: bool,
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
            "EHLO" if starttls => "250-mail.test\r\n250-STARTTLS\r\n250 AUTH PLAIN\r\n",
            "EHLO" => "250-mail.test\r\n250 AUTH PLAIN LOGIN\r\n",
            "STARTTLS" => {
                stream.write_all(b"220 go\r\n").await.ok()?;
                return Some(stream.into_inner());
            }
            "AUTH" => "235 ok\r\n",
            "DATA" => {
                data = true;
                "354 go\r\n"
            }
            "QUIT" => "221 bye\r\n",
            _ => "250 ok\r\n",
        };
        stream.write_all(answer.as_bytes()).await.ok()?;
        line.clear();
    }
    None
}

/// Returns the port and what the clients said.
async fn smtp(mode: Tls, offer_starttls: bool, tls: TlsAcceptor) -> (u16, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (port, log) = (listener.local_addr().unwrap().port(), Log::default());
    let out = log.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            if mode == Tls::Implicit {
                if let Ok(stream) = tls.accept(tcp).await {
                    talk(stream, true, false, &log).await;
                }
            } else if let Some(tcp) = talk(tcp, true, offer_starttls, &log).await
                && let Ok(stream) = tls.accept(tcp).await
            {
                log.lock().unwrap().push_str("<TLS>\r\n");
                talk(stream, false, false, &log).await;
            }
        }
    });
    (port, out)
}

fn egress_with(roots: Vec<CertificateDer<'static>>) -> Egress {
    let mut egress = Egress::operator(roots);
    dns(&mut egress, &[&["127.0.0.1"]]);
    egress
}

fn mailer(tls: Tls, port: u16, host: &str) -> Mailer {
    let from = "Nutreek <nutreek@example.test>".into();
    Mailer {
        host: host.into(),
        port,
        user: "robot".into(),
        password: "s3cret".into(),
        from,
        tls,
    }
}

async fn send(mailer: &Mailer, egress: &Egress) -> Result<(), String> {
    let (text, html) = ("Ciao è qui\r\n.solo un punto", "<p>Ciao è qui</p>");
    let sent = mailer
        .send(
            egress,
            "Zoë <zoe@example.test>",
            "Reimposta la password è facile",
            text,
            html,
        )
        .await;
    sent.map_err(|e| e.to_string())
}

#[tokio::test]
async fn delivers_over_tls() {
    let (root, acceptor) = certificate("mail.test");
    for mode in [Tls::StartTls, Tls::Implicit] {
        let (port, log) = smtp(mode, true, acceptor.clone()).await;
        send(
            &mailer(mode, port, "mail.test"),
            &egress_with(vec![root.clone()]),
        )
        .await
        .unwrap();
        let log = log.lock().unwrap().clone();
        if mode == Tls::StartTls {
            assert!(
                log.starts_with(
                    "EHLO localhost\r\nSTARTTLS\r\n<TLS>\r\nEHLO localhost\r\nAUTH PLAIN "
                ),
                "{log}"
            );
        }
        assert!(log.contains(&format!(
            "AUTH PLAIN {}\r\n",
            STANDARD.encode("\0robot\0s3cret")
        )));
        for part in [
            "MAIL FROM:<nutreek@example.test>",
            "RCPT TO:<zoe@example.test>",
            "From: Nutreek <nutreek@example.test>\r\n",
            "Message-ID: <",
            "@example.test>\r\n",
            "Date: ",
            "MIME-Version: 1.0\r\n",
            "Auto-Submitted: auto-generated\r\n",
            "Content-Type: multipart/alternative;",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "Content-Transfer-Encoding: quoted-printable\r\n",
            "Ciao =C3=A8 qui\r\n..solo un punto",
            "<p>Ciao =C3=A8 qui</p>",
        ] {
            assert!(log.contains(part), "{part:?} is missing in\n{log}");
        }
        assert!(log.is_ascii() && log.ends_with("QUIT\r\n"));
    }
}

#[tokio::test]
async fn refuses_what_go_refuses() {
    let (root, acceptor) = certificate("mail.test");
    let egress = egress_with(vec![root]);

    // STARTTLS not offered: no fallback, and no password in clear text.
    let (port, log) = smtp(Tls::StartTls, false, acceptor.clone()).await;
    assert!(
        send(&mailer(Tls::StartTls, port, "mail.test"), &egress)
            .await
            .unwrap_err()
            .contains("STARTTLS")
    );
    assert!(!log.lock().unwrap().contains("AUTH"));

    // A certificate for another name, and one of an unknown authority.
    for mode in [Tls::StartTls, Tls::Implicit] {
        let (port, log) = smtp(mode, true, acceptor.clone()).await;
        let error = send(&mailer(mode, port, "other.test"), &egress)
            .await
            .unwrap_err();
        assert!(error.contains("certificate"), "{error}");
        let unknown = egress_with(vec![]);
        let error = send(&mailer(mode, port, "mail.test"), &unknown)
            .await
            .unwrap_err();
        assert!(error.contains("certificate"), "{error}");
        assert!(!log.lock().unwrap().contains("AUTH"));
    }

    // No encryption: sign-in only to the same machine, sending without sign-in anywhere.
    let (port, log) = smtp(Tls::None, false, acceptor).await;
    assert!(
        send(&mailer(Tls::None, port, "mail.test"), &egress)
            .await
            .unwrap_err()
            .contains("unencrypted")
    );
    assert!(!log.lock().unwrap().contains("AUTH"));
    send(&mailer(Tls::None, port, "localhost"), &egress)
        .await
        .unwrap();
    send(
        &Mailer {
            user: String::new(),
            ..mailer(Tls::None, port, "mail.test")
        },
        &egress,
    )
    .await
    .unwrap();

    let open = mailer(Tls::None, port, "localhost");
    assert!(
        open.send(
            &egress,
            "a@example.test",
            "x\r\nBcc: b@example.test",
            "",
            ""
        )
        .await
        .is_err()
    );
}

/// The mailer connects to the addresses of the guard and never resolves the name itself.
#[tokio::test]
async fn connects_only_through_the_guard() {
    let (root, acceptor) = certificate("mail.test");
    let (port, log) = smtp(Tls::StartTls, true, acceptor).await;
    let mut egress = Egress::operator(vec![root]);
    let asked = dns(&mut egress, &[&["127.0.0.1"], &["127.0.0.9"]]);
    send(&mailer(Tls::StartTls, port, "mail.test"), &egress)
        .await
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), ["mail.test"]);

    egress.blocked = spike_outbound::egress::blocked_ip;
    log.lock().unwrap().clear();
    for host in ["mail.test", "127.0.0.1"] {
        assert!(
            send(&mailer(Tls::StartTls, port, host), &egress)
                .await
                .unwrap_err()
                .contains("is not public")
        );
    }
    assert!(log.lock().unwrap().is_empty());
}
