//! internal/mailer/mailer.go on lettre.

use std::time::Duration;

use lettre::{
    Message,
    message::{
        Body, Mailbox, MultiPart, SinglePart,
        header::{ContentTransferEncoding, ContentType, Header, HeaderName, HeaderValue},
    },
    transport::smtp::{
        authentication::{Credentials, Mechanism},
        client::{AsyncSmtpConnection, Certificate, CertificateStore, TlsParameters},
        extension::ClientId,
    },
};
use p256::elliptic_curve::Generate;

use crate::{Error, Result, egress::Egress, err};

#[derive(Clone, Copy, PartialEq)]
pub enum Tls {
    StartTls,
    Implicit,
    None,
}

/// `NUTREEK_SMTP_*`.
pub struct Mailer {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub from: String,
    pub tls: Tls,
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

impl Mailer {
    /// 15 s to connect and 30 s for the conversation, as Go; here as one limit on the whole.
    pub async fn send(
        &self,
        egress: &Egress,
        to: &str,
        subject: &str,
        text: &str,
        html: &str,
    ) -> Result<()> {
        let message = self.build(to, subject, text, html)?;
        tokio::time::timeout(Duration::from_secs(45), self.deliver(egress, &message))
            .await
            .map_err(err)?
    }

    async fn deliver(&self, egress: &Egress, message: &Message) -> Result<()> {
        let mut tls =
            TlsParameters::builder(self.host.clone()).certificate_store(CertificateStore::None);
        for root in &egress.roots {
            tls = tls.add_root_certificate(Certificate::from_der(root.to_vec()).map_err(err)?);
        }
        let tls = tls.build_rustls().map_err(err)?;
        let hello = ClientId::Domain("localhost".into()); // the name net/smtp gives
        // The checked addresses, not the name: `AsyncSmtpTransport` would resolve it again.
        let addrs = egress.resolve(&self.host, self.port).await?;
        let mut conn = AsyncSmtpConnection::connect_tokio1(
            &addrs[..],
            Some(Duration::from_secs(15)),
            &hello,
            (self.tls == Tls::Implicit).then(|| tls.clone()),
            None,
        )
        .await
        .map_err(err)?;
        if self.tls == Tls::StartTls {
            conn.starttls(tls, &hello).await.map_err(err)?; // fails when it is not offered
        }
        if !self.user.is_empty() {
            // lettre would send the password in clear text; Go's PlainAuth does not.
            if !conn.is_encrypted()
                && !["localhost", "127.0.0.1", "::1"].contains(&self.host.as_str())
            {
                return Err(Error("no sign-in over an unencrypted connection".into()));
            }
            let login = Credentials::new(self.user.clone(), self.password.clone());
            conn.auth(&[Mechanism::Plain], &login).await.map_err(err)?;
        }
        conn.send(message.envelope(), &message.formatted())
            .await
            .map_err(err)?;
        conn.quit().await.map_err(err)?;
        Ok(())
    }

    fn build(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<Message> {
        if subject.contains(['\r', '\n']) {
            return Err(Error("line break in the subject".into()));
        }
        let from: Mailbox = self.from.parse().map_err(err)?;
        let id: String = <[u8; 12]>::generate()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let part = |kind, body: &str| {
            let encoding = ContentTransferEncoding::QuotedPrintable;
            let body = Body::new_with_encoding(body.to_owned(), encoding)
                .expect("quoted-printable takes any text");
            SinglePart::builder().header(kind).body(body)
        };
        Message::builder()
            .message_id(Some(format!("<{id}@{}>", from.email.domain())))
            .from(from)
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
