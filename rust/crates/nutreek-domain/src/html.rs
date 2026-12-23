//! `html.UnescapeString` of Go.

use std::collections::HashMap;
use std::sync::LazyLock;

/// The names that browsers also read without a semicolon are not longer than this.
const LONGEST_BARE_NAME: usize = 6;

/// 0x80 to 0x9F, as Windows-1252 means them.
const WINDOWS_1252: [u32; 32] = [
    0x20ac, 0x81, 0x201a, 0x192, 0x201e, 0x2026, 0x2020, 0x2021, 0x2c6, 0x2030, 0x160, 0x2039,
    0x152, 0x8d, 0x17d, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x2dc,
    0x2122, 0x161, 0x203a, 0x153, 0x9d, 0x17e, 0x178,
];

static NAMES: LazyLock<HashMap<&str, String>> = LazyLock::new(|| {
    let lines = include_str!("html_entities.txt").lines().skip(1);
    lines
        .filter_map(|line| {
            let (name, codes) = line.split_once(' ')?;
            let char = |code| char::from_u32(u32::from_str_radix(code, 16).ok()?);
            Some((name, codes.split(' ').filter_map(char).collect()))
        })
        .collect()
});

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (text, read) = number(rest)
            .or_else(|| name(rest))
            .unwrap_or_else(|| ("&".to_owned(), 1));
        out.push_str(&text);
        rest = &rest[read..];
    }
    out + rest
}

/// The character of a `&#224;` or `&#xe0;` at the start of `s`, and the bytes read.
fn number(s: &str) -> Option<(String, usize)> {
    let digits = s.strip_prefix("&#")?;
    let (radix, digits) = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => (16, hex),
        None => (10, digits),
    };
    let start = s.len() - digits.len();
    let count = digits
        .bytes()
        .take_while(|b| char::from(*b).is_digit(radix));
    let count = count.count();
    let end = start + count + usize::from(digits[count..].starts_with(';'));
    // Go counts bytes, not digits: `&#x;` is the character 0, `&#5` at the end is not one.
    if s.len() <= 3 || end <= 3 {
        return None;
    }
    let value = digits[..count].chars().fold(0_u32, |v, d| {
        let digit = d.to_digit(radix).unwrap_or_default();
        v.wrapping_mul(radix).wrapping_add(digit)
    });
    let value = match value {
        0x80..=0x9f => WINDOWS_1252[value as usize - 0x80],
        0 => 0xfffd,
        v => v,
    };
    let c = char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER);
    Some((c.to_string(), end))
}

fn name(s: &str) -> Option<(String, usize)> {
    let count = s[1..].bytes().take_while(u8::is_ascii_alphanumeric).count();
    let end = 1 + count + usize::from(s[1 + count..].starts_with(';'));
    let name = &s[1..end];
    if let Some(text) = NAMES.get(name) {
        return Some((text.clone(), end));
    }
    // The longest beginning that is a name: `&notit;` is `¬it;`.
    let longest = name.len().saturating_sub(1).min(LONGEST_BARE_NAME);
    let bare = (2..=longest)
        .rev()
        .find_map(|n| Some((NAMES.get(&name[..n])?.clone(), n + 1)));
    bare.or_else(|| Some((s[..end].to_owned(), end)))
}
