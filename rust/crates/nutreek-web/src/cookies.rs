//! Cookies, and the language of a visitor.

use std::sync::Arc;

use axum::extract::State;
use axum::extract::rejection::FormRejection;
use axum::http::header::{ACCEPT_LANGUAGE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::{Extension, Form};
use nutreek_domain::format::Lang;
use nutreek_domain::id::UserId;
use nutreek_store::users::{self, User};

use crate::App;
use crate::api::CurrentUser;
use crate::layers::{see_other, text};
use crate::log::{Level, log};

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

/// The accents with their colour, as in web/tailwind/input.css.
pub(crate) const ACCENTS: [(&str, &str); 4] = [
    ("bosco", "#2F7A55"),
    ("mare", "#1D6FA5"),
    ("tramonto", "#B4511A"),
    ("grafite", "#3A4150"),
];

/// The theme of the browser: theme.js writes it in two cookies.
#[derive(Clone, Copy)]
pub(crate) struct Appearance {
    /// "chiaro", "scuro" or "sistema".
    pub mode: &'static str,
    pub accent: &'static str,
    /// Of the accent.
    pub colour: &'static str,
}

impl Appearance {
    pub fn of(headers: &HeaderMap) -> Self {
        // The cookie of the old theme picker, then the two of the present one.
        let (old_mode, old_accent) = match get(headers, "theme") {
            Some("forest") => ("chiaro", "bosco"),
            Some("ocean") => ("chiaro", "mare"),
            Some("sunset") => ("chiaro", "tramonto"),
            Some("mono") => ("scuro", "grafite"),
            _ => ("sistema", "bosco"),
        };
        let mode = get(headers, "tema_modo").unwrap_or_default();
        let mode = ["chiaro", "scuro", "sistema"]
            .into_iter()
            .find(|m| *m == mode);
        let accent = get(headers, "tema_colore").unwrap_or_default();
        let find = |name| ACCENTS.iter().find(|(n, _)| *n == name);
        let (accent, colour) = find(accent).or(find(old_accent)).unwrap_or(&ACCENTS[0]);
        Self {
            mode: mode.unwrap_or(old_mode),
            accent,
            colour,
        }
    }
}

/// The fields of a form.
pub(crate) struct Fields(Vec<(String, String)>);

impl From<Result<Form<Vec<(String, String)>>, FormRejection>> for Fields {
    fn from(form: Result<Form<Vec<(String, String)>>, FormRejection>) -> Self {
        Self(form.map(|Form(fields)| fields).unwrap_or_default())
    }
}

impl Fields {
    /// The first one with that name, empty when there is none.
    pub fn get(&self, name: &str) -> &str {
        let found = self.0.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, value)| value)
    }
}

/// The language of the account, else the one picked on a public page, else the best one for the
/// browser.
pub(crate) fn lang(user: Option<&User>, headers: &HeaderMap) -> Lang {
    let own = user.and_then(|u| Lang::parse(&u.locale));
    let picked = || get(headers, LANG).and_then(Lang::parse);
    own.or_else(picked).unwrap_or_else(|| {
        let header = headers.get(ACCEPT_LANGUAGE);
        Lang::from_accept_language(header.and_then(|v| v.to_str().ok()).unwrap_or_default())
    })
}

/// `POST /language`: an empty `lang` follows the browser. Kept for the account, and in a cookie for
/// the pages before the sign-in.
pub(crate) async fn language(
    State(app): State<Arc<App>>,
    user: Option<Extension<CurrentUser>>,
    form: Result<Form<Vec<(String, String)>>, FormRejection>,
) -> Response {
    let form = Fields::from(form);
    let lang = form.get("lang").to_owned();
    let next = local_path(form.get("next"), "/").to_owned();
    // As in the sign-in: the list of a form is not kept while waiting.
    drop(form);
    if !lang.is_empty() && Lang::parse(&lang).is_none() {
        return text(StatusCode::BAD_REQUEST, "unsupported language");
    }
    if let Some(id) = user.and_then(|Extension(CurrentUser(u))| UserId::new(u.id)) {
        let chosen = lang.clone();
        let done = app.db.write(move |tx| users::set_locale(tx, id, &chosen));
        if let Err(e) = done.await {
            log(Level::Error, "language", &[("err", e.to_string().into())]);
            return text(StatusCode::INTERNAL_SERVER_ERROR, "internal error");
        }
    }
    let age = if lang.is_empty() { 0 } else { 365 * 24 * 3600 };
    let cookie = set(LANG, &lang, age, app.settings.prod);
    let mut res = see_other(&next);
    res.headers_mut().append(SET_COOKIE, cookie);
    res
}

/// `next` when it is a path of this app, else `other`. Browsers take `/\host` for another site, and
/// drop the control characters of `/\t/host`.
pub(crate) fn local_path<'a>(next: &'a str, other: &'a str) -> &'a str {
    let local = next.starts_with('/')
        && !next.starts_with("//")
        && !next.starts_with("/\\")
        && !next.contains(char::is_control);
    if local { next } else { other }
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
        assert_eq!(lang(None, &headers), Lang::It);
        headers.insert(COOKIE, "lang=en".parse().unwrap());
        assert_eq!(lang(None, &headers), Lang::En);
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
    fn the_theme_of_the_browser() {
        for (cookie, mode, accent) in [
            ("", "sistema", "bosco"),
            ("theme=forest", "chiaro", "bosco"),
            ("theme=mono", "scuro", "grafite"),
            ("theme=mono; tema_modo=x; tema_colore=mare", "scuro", "mare"),
            (
                "theme=ocean; tema_modo=sistema; tema_colore=\"><b",
                "sistema",
                "mare",
            ),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(COOKIE, cookie.parse().unwrap());
            let look = Appearance::of(&headers);
            assert_eq!((look.mode, look.accent), (mode, accent), "{cookie}");
        }
    }

    #[test]
    fn only_paths_of_this_app() {
        assert_eq!(local_path("/recipes?q=a", "/"), "/recipes?q=a");
        for next in [
            "",
            "https://x.example",
            "//x.example",
            "/\\x.example",
            "/\t/x.example",
        ] {
            assert_eq!(local_path(next, "/other"), "/other", "{next:?}");
        }
    }
}
