//! The second step of the sign-in (specs/auth.md, section 8): the codes of an authenticator app (RFC
//! 6238: SHA-1, 6 digits, 30 seconds) and the recovery codes. The random bytes come from outside.

use hmac::{Hmac, KeyInit, Mac};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use sha1::Sha1;

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const PERIOD: i64 = 30;
const DIGITS: usize = 6;

/// How many recovery codes an account gets at a time.
pub const RECOVERY_CODES: usize = 10;
/// Without the letters and digits that look alike.
const RECOVERY: &[u8; 31] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// The secret of an app, as the apps take it.
pub fn secret(bytes: [u8; 20]) -> String {
    let letter = |i: usize| {
        let (byte, bit) = (i * 5 / 8, i * 5 % 8);
        let next = bytes.get(byte + 1).copied().unwrap_or(0);
        let two = u16::from_be_bytes([bytes[byte], next]);
        char::from(BASE32[usize::from(two >> (11 - bit) & 31)])
    };
    (0..32).map(letter).collect()
}

/// The bytes of [`secret`], also as [`format_key`] writes it.
pub fn decode(secret: &str) -> Option<Vec<u8>> {
    let (mut out, mut buffer, mut bits) = (Vec::new(), 0_u32, 0);
    for c in secret.bytes().filter(|c| *c != b' ') {
        let value = BASE32.iter().position(|b| *b == c.to_ascii_uppercase())?;
        buffer = buffer << 5 | value as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out).filter(|key| !key.is_empty())
}

/// In groups of four, for who types it.
pub fn format_key(secret: &str) -> String {
    let groups = secret.as_bytes().chunks(4);
    let groups: Vec<_> = groups.map(String::from_utf8_lossy).collect();
    groups.join(" ")
}

/// What the QR code tells the app.
pub fn uri(email: &str, secret: &str) -> String {
    let mut out = "otpauth://totp/Nutreek:".to_owned();
    for b in email.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~$&+=:@".contains(&b) {
            out.push(b.into());
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out + "?algorithm=SHA1&digits=6&issuer=Nutreek&period=30&secret=" + secret
}

/// The code of one time step.
pub fn code(key: &[u8], step: i64) -> String {
    let mac = Hmac::<Sha1>::new_from_slice(key).expect("a key of any length");
    let sum = mac.chain_update(step.to_be_bytes()).finalize().into_bytes();
    let at = usize::from(sum[19] & 15);
    let number = u32::from_be_bytes([sum[at], sum[at + 1], sum[at + 2], sum[at + 3]]);
    format!("{:06}", (number & 0x7fff_ffff) % 1_000_000)
}

/// The time step of a right code: the present one, or one beside it for a clock that is a little off,
/// but later than `last_step`, the last one used. `now` is in Unix seconds.
pub fn verify(secret: &str, typed: &str, now: i64, last_step: i64) -> Option<i64> {
    let key = decode(secret)?;
    let typed = typed.trim().replace(' ', "");
    if typed.len() != DIGITS {
        return None;
    }
    let present = now / PERIOD;
    let mut found = None;
    // All of them, each to its end: the time does not say which one matched.
    for step in present - 1..=present + 1 {
        let code = code(&key, step);
        let differ = code.bytes().zip(typed.bytes());
        if differ.fold(0, |d, (a, b)| d | (a ^ b)) == 0 && step > last_step {
            found = Some(step);
        }
    }
    found
}

/// Six digits for a mail, every code as likely. `draw` gives random numbers; the few that would favour the
/// first codes are left out.
pub fn email_code(mut draw: impl FnMut() -> u32) -> String {
    const CODES: u32 = 1_000_000;
    const FAIR: u32 = u32::MAX / CODES * CODES;
    loop {
        let number = draw();
        if number < FAIR {
            return format!("{:06}", number % CODES);
        }
    }
}

/// Two groups of five characters. `draw` gives random bytes; those that would favour some
/// characters are left out.
pub fn recovery_code(mut draw: impl FnMut() -> u8) -> String {
    const FAIR: u8 = 248; // 8 * 31
    let mut out = String::new();
    while out.len() < 11 {
        if out.len() == 5 {
            out.push('-');
        }
        let byte = draw();
        if byte < FAIR {
            out.push(RECOVERY[usize::from(byte % 31)].into());
        }
    }
    out
}

/// A recovery code as it was given out, however it is typed: "4KQ7M 2XD9T" too.
pub fn normalize_recovery(typed: &str) -> String {
    let code = typed.to_lowercase().replace([' ', '-'], "");
    match code.split_at_checked(5) {
        Some((a, b)) if b.len() == 5 => format!("{a}-{b}"),
        _ => code,
    }
}

/// `text` as a QR code of level M, black on white; `None` when it is too long for one.
pub fn qr_svg(text: &str) -> Option<String> {
    Some(draw(&qr(text, None)?))
}

fn qr(text: &str, mask: Option<qrcodegen::Mask>) -> Option<QrCode> {
    let segments = QrSegment::make_segments(text);
    let (min, max) = (Version::MIN, Version::MAX);
    QrCode::encode_segments_advanced(&segments, QrCodeEcc::Medium, min, max, mask, false).ok()
}

fn draw(qr: &QrCode) -> String {
    const QUIET: i32 = 2;
    let size = qr.size() + 2 * QUIET;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" \
         shape-rendering=\"crispEdges\" aria-hidden=\"true\"><rect width=\"100%\" height=\"100%\" \
         fill=\"#fff\"/><path fill=\"#000\" d=\""
    );
    for y in 0..qr.size() {
        for x in (0..qr.size()).filter(|x| qr.get_module(*x, y)) {
            out.push_str(&format!("M{} {}h1v1h-1z", x + QUIET, y + QUIET));
        }
    }
    out + "\"/></svg>"
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    /// "12345678901234567890", of RFC 6238.
    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn the_codes_of_the_rfc() {
        assert_eq!(secret(*b"12345678901234567890"), SECRET);
        assert_eq!(decode(SECRET).unwrap(), b"12345678901234567890");
        for (now, want) in [
            (59, "287082"),
            (1111111109, "081804"),
            (1234567890, "005924"),
            (2000000000, "279037"),
        ] {
            assert_eq!(verify(SECRET, want, now, 0), Some(now / 30), "{now}");
        }
    }

    #[test]
    fn the_steps_around_now_work_once() {
        let (now, present) = (1234567890, 1234567890 / 30);
        let key = decode(SECRET).unwrap();
        for (off, ok) in [(-2, false), (-1, true), (0, true), (1, true), (2, false)] {
            let step = present + off;
            let typed = code(&key, step);
            let want = ok.then_some(step);
            assert_eq!(verify(SECRET, &typed, now, 0), want, "{off}");
            assert_eq!(verify(SECRET, &typed, now, step - 1), want, "{off}");
            assert_eq!(verify(SECRET, &typed, now, step), None, "{off}");
        }
        assert!(verify(SECRET, " 005 924 ", now, 0).is_some());
        assert!(verify(&format_key(SECRET).to_lowercase(), "005924", now, 0).is_some());
        for typed in ["", "00592", "0059240", "è0592", "005925"] {
            assert_eq!(verify(SECRET, typed, now, 0), None, "{typed}");
        }
        for secret in ["", " ", "not base32 !!"] {
            assert_eq!(verify(secret, "005924", now, 0), None, "{secret}");
        }
    }

    #[test]
    fn email_codes() {
        let mut numbers = [u32::MAX, 4_294_000_000, 4_293_000_042].into_iter();
        let code = email_code(|| numbers.next().unwrap());
        assert_eq!(code, "000042", "the last 967296 numbers are left out");
        assert_eq!(email_code(|| 4_293_999_999), "999999");
    }

    #[test]
    fn recovery_codes() {
        let mut bytes = [0, 248, 255, 30, 31, 247, 1, 2, 3, 4, 5, 6].into_iter();
        let code = recovery_code(|| bytes.next().unwrap());
        assert_eq!(code, "a9a9b-cdefg", "248 and 255 are left out");
        for (typed, want) in [
            (" 4KQ7M 2XD9t ", "4kq7m-2xd9t"),
            ("4kq7m-2xd9t", "4kq7m-2xd9t"),
            ("4kq7m2xd9", "4kq7m2xd9"),
            ("aaaaèaaaa", "aaaaèaaaa"),
            ("", ""),
        ] {
            assert_eq!(normalize_recovery(typed), want, "{typed}");
        }
    }

    /// The addresses and the pictures that internal/mfa makes. The two may choose another of the
    /// eight masks, which a reader takes off: one of them must give the picture of Go.
    #[test]
    fn the_qr_code_of_go() {
        for (email, uri_of_go, svg_of_go) in [
            (
                "ada@example.com",
                "Nutreek:ada@example.com?",
                "6f84dd568105b02948cb73755dfae8386dd783800e5b4cd53ac7c3cc0205c166",
            ),
            (
                "a!#$%&'*+-/=?^_`{|}~;,:@è.example",
                "Nutreek:a%21%23$%25&%27%2A+-%2F=%3F%5E_%60%7B%7C%7D~%3B%2C:@%C3%A8.example?",
                "8d1d41a514dce2e5f392b466215789496410af993b9e2e8fe0cec24115dd67cc",
            ),
            (
                "Old <old@example.com>",
                "Nutreek:Old%20%3Cold@example.com%3E?",
                "80ee1132bbcbbb2cd2187d8be76f1a88d0c0d3a7a6aef8ef19d01c9617411e97",
            ),
        ] {
            let uri = uri(email, SECRET);
            let rest = "algorithm=SHA1&digits=6&issuer=Nutreek&period=30&secret=";
            assert_eq!(uri, format!("otpauth://totp/{uri_of_go}{rest}{SECRET}"));
            let masks = (0..8).map(|m| draw(&qr(&uri, Some(qrcodegen::Mask::new(m))).unwrap()));
            let masks: Vec<_> = masks.collect();
            assert!(masks.contains(&qr_svg(&uri).unwrap()));
            let hash = |svg: &String| -> String {
                let hash = Sha256::digest(svg);
                hash.iter().map(|b| format!("{b:02x}")).collect()
            };
            assert!(masks.iter().any(|svg| hash(svg) == svg_of_go), "{email}");
        }
        assert_eq!(qr_svg(&"a".repeat(3000)), None);
    }
}
