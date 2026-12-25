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

/// The bytes of the longest address mail can be sent to (RFC 5321, DV-73).
pub const MAX_ADDRESS: usize = 254;

/// Whether `s` is an address and nothing else, as `ada@example.com`: no name before it, no quotes, no
/// address in digits (DV-69), not too long. Letters of any alphabet are allowed, as in Go.
pub fn is_address(s: &str) -> bool {
    let word = |part: &str| {
        let odd = |c: char| {
            c.is_whitespace() || c.is_control() || c.is_ascii() && "()<>[]:;@\\,\"".contains(c)
        };
        !part.is_empty() && !part.contains(odd)
    };
    s.len() <= MAX_ADDRESS
        && s.split_once('@')
            .is_some_and(|(local, domain)| local.split('.').chain(domain.split('.')).all(word))
}

/// A line break could add headers of its own.
pub fn is_subject(s: &str) -> bool {
    !s.contains(['\r', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for good in [
            "ada@example.com",
            "a.b+c@x",
            "perché@esempio.example",
            "o'neil@x.example",
        ] {
            assert!(is_address(good), "{good}");
        }
        for bad in [
            "",
            "ada",
            "@x",
            "ada@",
            "a@b@c",
            "a..b@x",
            ".a@x",
            "a.@x",
            "a@x.",
            "a b@x",
            "a\u{a0}b@example.com",
            "a\u{85}b@example.com",
            "a@x\n",
            "Ada <ada@example.com>",
            "<ada@example.com>",
            "ada@example.com (Ada)",
            "\"a\"@x",
            "a@[1.2.3.4]",
        ] {
            assert!(!is_address(bad), "{bad:?}");
        }
        // Bytes count, not letters.
        for (letter, most) in [("a", 250), ("è", 125)] {
            let long = |n| format!("{}@x.y", letter.repeat(n));
            assert!(is_address(&long(most)) && !is_address(&long(most + 1)));
        }
    }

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
