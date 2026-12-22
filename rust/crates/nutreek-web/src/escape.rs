//! Escaping by context. askama escapes every value for text and quoted attributes only; Go's
//! html/template looks at where the value stands. In a URL, a style or a script the template must
//! name the filter, or an address such as `javascript:` goes through.
//!
//! | Where | Template |
//! |---|---|
//! | the start of a URL attribute (see below) | `{{ v|url }}` |
//! | after the start of a URL, before `?` | `{{ v|url_path }}` |
//! | after `?` or `#` | `{{ v|url_query }}` |
//! | `style` | `{{ v|css }}` |
//! | `<script>` | `{{ v|js|safe }}`, never inside quotes |
//! | an attribute that holds a script value (`data-one`) | `{{ v|js }}` |
//! | inside quotes in a `<script>` | `{{ v }}`, **only for an integer**: there is no filter for text |
//!
//! For Go a URL attribute is one of HTML (`href`, `src`, `action`...), also after `data-`, or any
//! with `src`, `uri` or `url` in its name (`data-search-url`). `hx-get`, `hx-post` and the like are
//! not: Go escapes them as text, so `{{ v }}`, and whoever builds the address encodes its parts.

use std::fmt::Write;

use serde::Serialize;

/// What html/template writes in place of a refused value.
const REFUSED: &str = "ZgotmplZ";

/// A whole URL: without a scheme, or with http, https or mailto.
pub fn url(s: &str) -> String {
    if let Some((scheme, _)) = s.split_once(':')
        && !scheme.contains('/')
        && !["http", "https", "mailto"]
            .iter()
            .any(|ok| scheme.eq_ignore_ascii_case(ok))
    {
        return format!("#{REFUSED}");
    }
    url_path(s)
}

/// A part of a URL that may hold reserved characters and percent escapes.
pub fn url_path(s: &str) -> String {
    let escape = |i: usize| {
        let hex = s.as_bytes().get(i + 1..i + 3);
        hex.is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
    };
    percent(s, |i, b| {
        b"!#$&*+,/:;=?@[]".contains(&b) || b == b'%' && escape(i)
    })
}

/// A value in the query or in the fragment.
pub fn url_query(s: &str) -> String {
    percent(s, |_, _| false)
}

fn percent(s: &str, keep: impl Fn(usize, u8) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, b) in s.bytes().enumerate() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep(i, b) {
            out.push(b.into());
        } else {
            let _ = write!(out, "%{b:02x}");
        }
    }
    out
}

/// A value of a style property: a number, a colour, a word. Stricter than Go in one point: it
/// refuses every backslash, Go decodes CSS escapes first.
pub fn css(s: &str) -> String {
    // As in Go, a "-", a space or a dot does not hide a word.
    let word = s
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric() || *b == b'_');
    let word: Vec<u8> = word.map(|b| b.to_ascii_lowercase()).collect();
    let word = String::from_utf8_lossy(&word);
    let refused = s.contains(|c| "\0\"'()/;@[\\]`{}<>".contains(c))
        || s.contains("--")
        || word.contains("expression")
        || word.contains("mozbinding");
    if refused { REFUSED } else { s }.to_owned()
}

/// A script value: JSON that cannot close the script element. As in Go, a number, a boolean or null
/// has a space on each side, so that it does not join the word beside it.
pub fn js(v: &(impl Serialize + ?Sized)) -> serde_json::Result<String> {
    let mut out = String::new();
    for c in serde_json::to_string(v)?.chars() {
        // Outside strings JSON has none of these.
        if matches!(c, '<' | '>' | '&' | '\u{2028}' | '\u{2029}') {
            let _ = write!(out, "\\u{:04x}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    let word = |c: char| c.is_ascii_alphanumeric();
    if out.starts_with(word) || out.ends_with(word) {
        out = format!(" {out} ");
    }
    Ok(out)
}

/// The functions above for the templates: `use crate::escape::filters;` beside the template.
pub mod filters {
    use askama::{Result, Values};
    use serde::Serialize;
    use std::fmt::Display;

    #[askama::filter_fn]
    pub fn url(v: impl Display, _: &dyn Values) -> Result<String> {
        Ok(super::url(&v.to_string()))
    }

    #[askama::filter_fn]
    pub fn url_path(v: impl Display, _: &dyn Values) -> Result<String> {
        Ok(super::url_path(&v.to_string()))
    }

    #[askama::filter_fn]
    pub fn url_query(v: impl Display, _: &dyn Values) -> Result<String> {
        Ok(super::url_query(&v.to_string()))
    }

    #[askama::filter_fn]
    pub fn css(v: impl Display, _: &dyn Values) -> Result<String> {
        Ok(super::css(&v.to_string()))
    }

    #[askama::filter_fn]
    pub fn js(v: impl Serialize, _: &dyn Values) -> Result<String> {
        super::js(&v).map_err(askama::Error::custom)
    }
}
