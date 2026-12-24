//! What makes the app installable. Both files are at the root: a service worker controls only the
//! paths under its own.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, HeaderName};
use nutreek_domain::i18n::t;
use serde_json::json;

use crate::{api, assets, cookies};

type Answer = ([(HeaderName, &'static str); 3], String);

/// The accents with their colour, as in web/tailwind/input.css.
const ACCENTS: [(&str, &str); 4] = [
    ("bosco", "#2F7A55"),
    ("mare", "#1D6FA5"),
    ("tramonto", "#B4511A"),
    ("grafite", "#3A4150"),
];

/// The colours and the icons follow the theme of the user, which is in cookies.
pub(crate) async fn manifest(headers: HeaderMap) -> Answer {
    // The cookie of the old theme picker, then the two of the present one.
    let (old_dark, old_accent) = match cookies::get(&headers, "theme") {
        Some("ocean") => (false, "mare"),
        Some("sunset") => (false, "tramonto"),
        Some("mono") => (true, "grafite"),
        _ => (false, "bosco"),
    };
    let dark = match cookies::get(&headers, "tema_modo") {
        Some("scuro") => true,
        Some("chiaro" | "sistema") => false,
        _ => old_dark,
    };
    let accent = cookies::get(&headers, "tema_colore").unwrap_or_default();
    let find = |name| ACCENTS.iter().find(|(n, _)| *n == name);
    let (accent, colour) = find(accent).or(find(old_accent)).unwrap_or(&ACCENTS[0]);
    let icon = |kind, size, purpose| {
        json!({
            "src": format!("/static/icons/{kind}-{accent}-{size}.png"),
            "sizes": format!("{size}x{size}"),
            "type": "image/png",
            "purpose": purpose,
        })
    };
    let lang = cookies::lang(&headers);
    let manifest = json!({
        "id": "/",
        "name": "Nutreek",
        "short_name": "Nutreek",
        "description": t(lang, "public.manifest.description"),
        "lang": lang.code(),
        "dir": "ltr",
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "theme_color": colour,
        "background_color": if dark { "#16181C" } else { "#F7F8FA" },
        "icons": [
            icon("icon", 192, "any"),
            icon("icon", 512, "any"),
            icon("maskable", 512, "maskable"),
        ],
    });
    let headers = [
        (CONTENT_TYPE, "application/manifest+json; charset=utf-8"),
        (CACHE_CONTROL, "no-cache"),
        (VARY, "Cookie"),
    ];
    (headers, api::encode(&manifest))
}

pub(crate) async fn service_worker() -> ([(HeaderName, &'static str); 2], String) {
    let headers = [
        (CONTENT_TYPE, "text/javascript; charset=utf-8"),
        (CACHE_CONTROL, "no-cache"),
    ];
    let script = include_str!("sw.js").replacen("{version}", &assets::VERSION, 1);
    (headers, script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_manifest_follows_the_theme() {
        for (cookie, icon, theme, background) in [
            ("", "icon-bosco", "#2F7A55", "#F7F8FA"),
            ("theme=mono", "icon-grafite", "#3A4150", "#16181C"),
            (
                "theme=mono; tema_modo=chiaro; tema_colore=mare",
                "icon-mare",
                "#1D6FA5",
                "#F7F8FA",
            ),
            (
                "tema_modo=scuro; tema_colore=../x",
                "icon-bosco",
                "#2F7A55",
                "#16181C",
            ),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert("cookie", cookie.parse().unwrap());
            let (_, body) = manifest(headers).await;
            let m: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(
                m["icons"][0]["src"],
                format!("/static/icons/{icon}-192.png")
            );
            assert_eq!(m["theme_color"], theme, "{cookie}");
            assert_eq!(m["background_color"], background, "{cookie}");
            assert_ne!(m["description"], "public.manifest.description");
        }
    }

    /// The script is the text of the Go file.
    #[tokio::test]
    async fn the_service_worker_is_the_one_of_go() {
        let go = include_str!("../../../../internal/app/pwa_handlers.go");
        let part = |name: &str| {
            let (_, rest) = go.split_once(&format!("const {name} = `")).unwrap();
            rest.split('`').next().unwrap()
        };
        let cache = format!("\"nutreek-static-{}\"", *assets::VERSION);
        let want = part("serviceWorkerJS").replacen("%q", &cache, 1) + part("pushWorkerJS");
        let (_, script) = service_worker().await;
        // A checkout on Windows may have other line ends.
        assert_eq!(script.replace('\r', ""), want.replace('\r', ""));
    }
}
