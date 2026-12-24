//! Cookies, and the language of a visitor.

use std::sync::Arc;

use axum::Form;
use axum::extract::State;
use axum::extract::rejection::FormRejection;
use axum::http::header::{ACCEPT_LANGUAGE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use nutreek_domain::format::Lang;

use crate::App;
use crate::layers::{see_other, text};

const LANG: &str = "lang";

/// The first cookie of that name.
pub(crate) fn get<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let lines = headers.get_all(COOKIE).iter();
    lines
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, value)| value.trim_matches('"'))
}

/// A cookie of the whole app that scripts cannot read; an age of 0 deletes it. `value` has only
/// letters, digits and what base64 uses. `Secure` follows the setting and not the request: with a
/// proxy that is not listed as trusted the cookies must stay secure too.
pub(crate) fn set(name: &str, value: &str, max_age: u32, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    let cookie =
        format!("{name}={value}; Path=/; Max-Age={max_age}; HttpOnly{secure}; SameSite=Lax");
    HeaderValue::from_str(&cookie).expect("a value without control characters")
}

/// The language picked on a public page, else the best one for the browser.
pub(crate) fn lang(headers: &HeaderMap) -> Lang {
    get(headers, LANG).and_then(Lang::parse).unwrap_or_else(|| {
        let header = headers.get(ACCEPT_LANGUAGE);
        Lang::from_accept_language(header.and_then(|v| v.to_str().ok()).unwrap_or_default())
    })
}

/// `POST /language` of a visitor: an empty `lang` follows the browser. The account keeps its own
/// when there are sessions (P10).
pub(crate) async fn language(
    State(app): State<Arc<App>>,
    form: Result<Form<Vec<(String, String)>>, FormRejection>,
) -> Response {
    let form = form.map(|Form(fields)| fields).unwrap_or_default();
    let field = |name| form.iter().find(|(n, _)| n == name).map(|(_, v)| &**v);
    let lang = field("lang").unwrap_or_default();
    if !lang.is_empty() && Lang::parse(lang).is_none() {
        return text(StatusCode::BAD_REQUEST, "unsupported language");
    }
    let age = if lang.is_empty() { 0 } else { 365 * 24 * 3600 };
    let cookie = set(LANG, lang, age, app.settings.prod);
    let mut res = see_other(local_path(field("next").unwrap_or_default()));
    res.headers_mut().append(SET_COOKIE, cookie);
    res
}

/// `next` when it is a path of this app, else `/`. Browsers take `/\host` for another site, and
/// drop the control characters of `/\t/host`.
fn local_path(next: &str) -> &str {
    let local = next.starts_with('/')
        && !next.starts_with("//")
        && !next.starts_with("/\\")
        && !next.contains(char::is_control);
    if local { next } else { "/" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_and_written() {
        let mut headers = HeaderMap::new();
        headers.append(
            COOKIE,
            "a=1; lang=xx; lang=it; b=\"2\"; a=3".parse().unwrap(),
        );
        headers.append(COOKIE, "c=4".parse().unwrap());
        headers.insert(ACCEPT_LANGUAGE, "it".parse().unwrap());
        let values = ["a", "b", "c", "d"].map(|name| get(&headers, name));
        assert_eq!(values, [Some("1"), Some("2"), Some("4"), None]);
        assert_eq!(lang(&headers), Lang::It);
        headers.insert(COOKIE, "lang=en".parse().unwrap());
        assert_eq!(lang(&headers), Lang::En);
        assert_eq!(
            set("a", "b", 5, true),
            "a=b; Path=/; Max-Age=5; HttpOnly; Secure; SameSite=Lax"
        );
        assert_eq!(
            set("a", "", 0, false),
            "a=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"
        );
    }

    #[test]
    fn only_paths_of_this_app() {
        assert_eq!(local_path("/recipes?q=a"), "/recipes?q=a");
        for next in [
            "",
            "https://x.example",
            "//x.example",
            "/\\x.example",
            "/\t/x.example",
        ] {
            assert_eq!(local_path(next), "/", "{next:?}");
        }
    }
}
