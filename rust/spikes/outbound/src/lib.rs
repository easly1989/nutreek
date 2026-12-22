//! Spike 6 of P04b: web push, OpenID Connect and SMTP through one guarded egress module.
//! The answer is in docs/porting-plan/spikes/outbound.md.

pub mod egress;
pub mod mail;
pub mod oidc;
pub mod push;

/// One error text; it never carries a URL (a push endpoint is a secret).
#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Wraps any error with the text of its whole chain of causes.
pub fn err(e: impl std::error::Error) -> Error {
    let mut text = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        text = format!("{text}: {c}");
        cause = c.source();
    }
    Error(text)
}
