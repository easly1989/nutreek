//! R-36 of specs/integrations.md: what is checked before a mail is sent.

/// How the connection to the mail server is secured (`NUTREEK_SMTP_TLS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    /// STARTTLS on a plain connection. A server that does not offer it is an error, never a
    /// connection in clear.
    StartTls,
    /// TLS from the first byte.
    Tls,
    /// None: a relay on the same machine or network.
    None,
}

impl Security {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "starttls" => Some(Self::StartTls),
            "tls" => Some(Self::Tls),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

pub fn is_server(host: &str, port: i64) -> bool {
    !host.is_empty() && (1..=65535).contains(&port)
}

/// A line break could add headers of its own.
pub fn is_subject(s: &str) -> bool {
    !s.contains(['\r', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_subjects() {
        assert_eq!(Security::parse("starttls"), Some(Security::StartTls));
        assert_eq!(
            (Security::parse("STARTTLS"), Security::parse("")),
            (None, None)
        );
        assert!(is_server("mail.example.test", 65535));
        for (host, port) in [("", 25), ("h", 0), ("h", -1), ("h", 65536)] {
            assert!(!is_server(host, port), "{host} {port}");
        }
        assert!(is_subject("Reimposta la password"));
        assert!(
            !is_subject("a\r\nBcc: x@example.test") && !is_subject("a\nb") && !is_subject("a\rb")
        );
    }
}
