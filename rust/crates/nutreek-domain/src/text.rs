//! Text as Go's `strings` and `unicode` treat it: one character at a time.

use std::sync::LazyLock;

use regex::Regex;

/// `strings.ToLower`: no final sigma, and a character stays one character.
pub fn lower(s: &str) -> String {
    s.chars().map(lower_char).collect()
}

fn lower_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// `unicode.ToUpper`. A character that Rust turns into several (`ß`) stays as it is.
pub(crate) fn upper_char(c: char) -> char {
    // Greek letters with a iota below have a capital of their own, which Rust writes as two.
    let below = match c {
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => 8,
        '\u{1fb3}' | '\u{1fc3}' | '\u{1ff3}' => 9,
        _ => 0,
    };
    if below > 0 {
        return char::from_u32(u32::from(c) + below).unwrap_or(c);
    }
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// `strings.EqualFold`.
pub fn same_fold(a: &str, b: &str) -> bool {
    a.chars().map(fold).eq(b.chars().map(fold))
}

fn fold(c: char) -> char {
    // The Turkish letters fold only with themselves.
    if matches!(c, 'İ' | 'ı') {
        return c;
    }
    lower_char(upper_char(c))
}

/// Trimmed, then cut to `max` characters.
pub fn cut(s: &str, max: usize) -> String {
    s.trim().chars().take(max).collect()
}

/// Trimmed; `None` when it is empty or longer than `max` characters.
pub fn required(s: &str, max: usize) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty() && s.chars().count() <= max).then_some(s)
}

/// Every run of white space becomes one space, the ends are trimmed.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Bytes from outside as text: each byte that is not UTF-8 becomes U+FFFD.
pub fn from_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(chunk.invalid().iter().map(|_| char::REPLACEMENT_CHARACTER));
    }
    out
}

/// The words of letters and digits of a text.
pub fn words(s: &str) -> impl Iterator<Item = &str> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{Nd}]+").unwrap());
    WORD.find_iter(s).map(|m| m.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_character_at_a_time() {
        assert_eq!(lower("ΣΑΣ İSTANBUL"), "σασ istanbul");
        assert!(same_fold("ΣΑΣ", "σας") && same_fold("K", "\u{212a}"));
        assert_eq!(['ᾀ', 'ᾧ', 'ῳ', 'ß'].map(upper_char), ['ᾈ', 'ᾯ', 'ῼ', 'ß']);
        assert!(!same_fold("ı", "I") && !same_fold("ß", "ss"));
        assert_eq!(cut("  àèìò ", 3), "àèì");
        assert_eq!((required(" a ", 1), required("ab", 1)), (Some("a"), None));
        assert_eq!(
            from_bytes(b"caff\xe8 \xe2\x82"),
            "caff\u{fffd} \u{fffd}\u{fffd}"
        );
    }
}
