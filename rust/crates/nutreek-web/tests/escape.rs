//! Hostile values in every context the Go templates use, against what html/template writes
//! (oracle/escape makes and checks escape.json).

use std::collections::BTreeMap;

use askama::Template;
use nutreek_web::escape::{filters, js};

#[derive(serde::Deserialize)]
struct Fixture {
    /// The value, and what Go writes for it.
    cases: Vec<(String, String)>,
}

/// The fixtures of oracle/escape, in this order.
const CONTEXTS: [&str; 10] = [
    "text",
    "textarea",
    "attribute",
    "url",
    "url_path",
    "url_query",
    "style",
    "script",
    "script_attribute",
    "script_string",
];

#[derive(Template)]
#[template(
    ext = "html",
    source = "{{ v }}@@{{ v }}@@{{ v }}@@{{ v|url }}@@{{ v|url_path }}@@{{ v|url_query }}\
              @@{{ v|css }}@@{{ v|js|safe }}@@{{ v|js }}@@{{ v }}"
)]
struct Contexts<'a> {
    v: &'a str,
}

/// The character references askama and html/template write.
fn decoded(s: &str) -> String {
    let mut out = s.to_owned();
    for (reference, c) in [
        ("&#38;", "&amp;"),
        ("&lt;", "<"),
        ("&#60;", "<"),
        ("&gt;", ">"),
        ("&#62;", ">"),
        ("&#34;", "\""),
        ("&#39;", "'"),
        ("&#43;", "+"),
        // Last: what it uncovers is text.
        ("&amp;", "&"),
    ] {
        out = out.replace(reference, c);
    }
    out
}

#[test]
fn every_context_escapes_as_go() {
    let fixtures: BTreeMap<String, Fixture> =
        serde_json::from_str(include_str!("escape.json")).unwrap();
    assert_eq!(fixtures.len(), CONTEXTS.len() + 1); // and script_json, below
    let mut wrong = Vec::new();
    for (i, name) in CONTEXTS.iter().enumerate() {
        for (value, want) in &fixtures[*name].cases {
            let page = Contexts { v: value }.render().unwrap();
            // In text Go writes U+FFFD for a NUL, askama leaves it: a browser drops it from text
            // and reads it as U+FFFD in an attribute.
            let got = page.split("@@").nth(i).unwrap().replace('\0', "\u{fffd}");
            let closes: &[char] = if *name == "script" {
                &['<', '>']
            } else {
                &['<', '>', '"', '\'']
            };
            // Script text has no character references.
            let same = if *name == "script" {
                got == *want
            } else {
                decoded(&got) == decoded(want)
            };
            if !same || got.contains(closes) {
                wrong.push(format!("{name} {value:?}: got {got:?}, Go {want:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Values that are not text, exactly as Go writes them.
#[test]
fn script_values_are_padded_as_go() {
    let fixtures: BTreeMap<String, Fixture> =
        serde_json::from_str(include_str!("escape.json")).unwrap();
    for (value, want) in &fixtures["script_json"].cases {
        let value: serde_json::Value = serde_json::from_str(value).unwrap();
        assert_eq!(js(&value).unwrap(), *want);
    }
}

/// The data of the charts: the same JSON values, though not always the same digits (1.0 for 1).
#[test]
fn json_in_a_script_stays_in_it() {
    let chart = serde_json::json!({"</script>": [70.0, 71.5], "è & \u{2028}": null});
    let text = js(&chart).unwrap();
    assert!(!text.contains(['<', '&', '\u{2028}']), "{text}");
    let back: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(back, chart);
}
