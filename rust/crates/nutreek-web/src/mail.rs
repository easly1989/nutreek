//! The few mails of the app, through the server of the operator: internal/mailer/mailer.go on `lettre`.
//! Each is sent once; whoever asks gets the error (DV-102 to DV-104 for what differs from Go).

#[cfg(test)]
pub(crate) mod tests;

use std::fmt;
use std::sync::{Mutex, PoisonError};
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
use tokio::time::{Instant, timeout_at};

use crate::egress::{Egress, Error, Result, err};

const CONNECT: Duration = Duration::from_secs(15);
/// For a whole mail that nobody waits for.
pub(crate) const LIMIT: Duration = Duration::from_secs(45);
/// How long a failure counts when nothing is sent after it.
const DOWN: Duration = Duration::from_secs(15 * 60);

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

fn too_long() -> Error {
    Error("the mail server takes too long".into())
}

pub struct Mailer {
    smtp: Smtp,
    from: Mailbox,
    tls: TlsParameters,
    egress: Egress,
    /// When the server last did not get as far as the sign-in, unless it did since then.
    failed: Mutex<Option<Instant>>,
}

/// A server that is ready for a mail: connected, encrypted and signed in, as the settings say.
pub(crate) struct Line(AsyncSmtpConnection);

impl Line {
    pub async fn send(mut self, message: &Message) -> Result<()> {
        let sent = self.0.send(message.envelope(), &message.formatted()).await;
        sent.map_err(err)?;
        self.close().await;
        Ok(())
    }

    /// The server has taken the mail, or was not given any: what it says now changes nothing.
    pub async fn close(mut self) {
        let _ = self.0.quit().await;
    }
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
            failed: Mutex::default(),
        })
    }

    /// All of it within `limit`. Given here, and not put around it: a server that is too slow has to be
    /// remembered.
    pub async fn send(
        &self,
        limit: Duration,
        to: &str,
        subject: &str,
        text: &str,
        html: &str,
    ) -> Result<()> {
        let message = self.build(to, subject, text, html)?;
        let by = Instant::now() + limit;
        let line = self.open(by).await?;
        let sent = timeout_at(by, line.send(&message)).await;
        sent.unwrap_or_else(|_| Err(too_long()))
    }

    /// Everything that comes before the addresses of a mail, so nothing here depends on one. It is
    /// remembered whether it worked, see [`Self::is_down`].
    pub(crate) async fn open(&self, by: Instant) -> Result<Line> {
        let opened = timeout_at(by, self.connect()).await;
        let opened = opened.unwrap_or_else(|_| Err(too_long()));
        let failed = opened.is_err().then(Instant::now);
        *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = failed;
        opened
    }

    /// The last [`Self::open`] failed, less than 15 minutes ago.
    pub(crate) fn is_down(&self) -> bool {
        let failed = *self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        failed.is_some_and(|at| at.elapsed() < DOWN)
    }

    async fn connect(&self) -> Result<Line> {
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
        Ok(Line(conn))
    }

    pub(crate) fn build(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<Message> {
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
