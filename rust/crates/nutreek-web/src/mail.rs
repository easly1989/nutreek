//! The few mails of the app, through the server of the operator: internal/mailer/mailer.go on `lettre`.
//! Each is sent once; whoever asks gets the error (DV-102 to DV-104 for what differs from Go).

#[cfg(test)]
mod tests;

use std::fmt;
use std::time::Duration;

use lettre::Message;
use lettre::message::header::{
    ContentTransferEncoding, ContentType, Header, HeaderName, HeaderValue,
};
use lettre::message::{Body, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{
    AsyncSmtpConnection, Certificate, CertificateStore, TlsParameters,
};
use lettre::transport::smtp::commands::Auth;
use lettre::transport::smtp::extension::ClientId;
use nutreek_domain::mail::{Security, is_subject};
use tokio::time::{Instant, timeout, timeout_at};

use crate::egress::{Egress, Error, Result, err};

const CONNECT: Duration = Duration::from_secs(15);
const TALK: Duration = Duration::from_secs(30);

/// `NUTREEK_SMTP_*`.
#[derive(Clone)]
pub struct Smtp {
    pub host: String,
    pub port: u16,
    /// Empty: no sign-in.
    pub user: String,
    pub password: String,
    /// `Nutreek <nutreek@example.com>` or only the address.
    pub from: String,
    pub security: Security,
}

/// Without the account.
impl fmt::Debug for Smtp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Smtp")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct AutoSubmitted;

impl Header for AutoSubmitted {
    fn name() -> HeaderName {
        HeaderName::new_from_ascii_str("Auto-Submitted")
    }
    fn parse(_: &str) -> std::result::Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self)
    }
    fn display(&self) -> HeaderValue {
        HeaderValue::new(Self::name(), "auto-generated".into())
    }
}

pub struct Mailer {
    smtp: Smtp,
    from: Mailbox,
    tls: TlsParameters,
    egress: Egress,
}

impl Mailer {
    /// Checks the settings; it makes no connection.
    pub fn new(smtp: Smtp, egress: Egress) -> Result<Self> {
        let from = smtp.from.parse();
        let from = from.map_err(|e| Error(format!("NUTREEK_SMTP_FROM: {}", err(e))))?;
        let mut tls =
            TlsParameters::builder(smtp.host.clone()).certificate_store(CertificateStore::None);
        for root in egress.roots() {
            tls = tls.add_root_certificate(Certificate::from_der(root.to_vec()).map_err(err)?);
        }
        Ok(Self {
            from,
            tls: tls.build_rustls().map_err(err)?,
            smtp,
            egress,
        })
    }

    pub async fn send(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<()> {
        let message = self.build(to, subject, text, html)?;
        timeout(CONNECT + TALK, self.deliver(&message))
            .await
            .unwrap_or_else(|_| Err(Error("the mail server takes too long".into())))
    }

    async fn deliver(&self, message: &Message) -> Result<()> {
        let smtp = &self.smtp;
        let hello = ClientId::Domain("localhost".into()); // the name that net/smtp gives
        let by = Instant::now() + CONNECT;
        // The checked addresses, not the name: `AsyncSmtpTransport` would resolve it again.
        let addrs = timeout_at(by, self.egress.resolve(&smtp.host, smtp.port))
            .await
            .map_err(|_| Error("the name of the mail server does not resolve in time".into()))??;
        let each = by.saturating_duration_since(Instant::now()) / addrs.len().max(1) as u32;
        let tls = (smtp.security == Security::Tls).then(|| self.tls.clone());
        let conn = AsyncSmtpConnection::connect_tokio1(&addrs[..], Some(each), &hello, tls, None);
        let mut conn = conn.await.map_err(err)?;
        if smtp.security == Security::StartTls {
            if !conn.can_starttls() {
                let why = "the server does not offer STARTTLS (set NUTREEK_SMTP_TLS to none for a \
                           relay you trust)";
                return Err(Error(why.into()));
            }
            conn.starttls(self.tls.clone(), &hello).await.map_err(err)?;
        }
        if !smtp.user.is_empty() {
            // `lettre` would send the password in clear text. This machine goes by its name, as in Go.
            if !conn.is_encrypted()
                && !["localhost", "127.0.0.1", "::1"].contains(&smtp.host.as_str())
            {
                return Err(Error("no sign-in over an unencrypted connection".into()));
            }
            let login = Credentials::new(smtp.user.clone(), smtp.password.clone());
            // Also when the server does not say that it takes PLAIN, as in Go.
            let login = Auth::new(Mechanism::Plain, login, None).map_err(err)?;
            let answer = conn.command(login).await.map_err(err)?;
            if !answer.has_code(235) {
                return Err(Error("the server did not finish the sign-in".into()));
            }
        }
        let sent = conn.send(message.envelope(), &message.formatted()).await;
        sent.map_err(err)?;
        conn.quit().await.map_err(err)?;
        Ok(())
    }

    fn build(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<Message> {
        // It could add headers of its own.
        if !is_subject(subject) {
            return Err(Error("line break in the subject".into()));
        }
        let mut id = [0; 12];
        getrandom::fill(&mut id).map_err(err)?;
        let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let part = |kind, body: &str| {
            let encoding = ContentTransferEncoding::QuotedPrintable;
            let body = Body::new_with_encoding(body.to_owned(), encoding)
                .expect("quoted-printable takes any text");
            SinglePart::builder().header(kind).body(body)
        };
        Message::builder()
            .message_id(Some(format!("<{id}@{}>", self.from.email.domain())))
            .from(self.from.clone())
            .to(to.parse().map_err(err)?)
            .subject(subject)
            .date_now()
            .header(AutoSubmitted)
            .multipart(
                MultiPart::alternative()
                    .singlepart(part(ContentType::TEXT_PLAIN, text))
                    .singlepart(part(ContentType::TEXT_HTML, html)),
            )
            .map_err(err)
    }
}
