//! The Go app's translation catalogs (internal/i18n/locales, go-i18n JSON), embedded.

use std::collections::HashMap;
use std::sync::LazyLock;

use include_dir::{Dir, include_dir};
use serde_json::Value;

use crate::format::Lang;

static LOCALES: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../../internal/i18n/locales");

type Catalog = HashMap<String, Value>;

static IT: LazyLock<Catalog> = LazyLock::new(|| load(Lang::It));
static EN: LazyLock<Catalog> = LazyLock::new(|| load(Lang::En));

/// The catalogs are part of the build: a broken one is a build-time bug, found by any test.
fn load(lang: Lang) -> Catalog {
    let dir = LOCALES.get_dir(lang.code()).expect("a catalog directory");
    dir.files()
        .flat_map(|f| serde_json::from_slice::<Catalog>(f.contents()).expect("a JSON catalog"))
        .collect()
}

/// The text of `key` in `lang`, else in English. `count` picks the plural form: both languages have
/// one for 1 and -1 and one for the rest. Italian has a third, for exact millions, that no text uses.
fn find(lang: Lang, key: &str, count: Option<i64>) -> Option<&'static str> {
    let catalog: &'static Catalog = match lang {
        Lang::It => &IT,
        Lang::En => &EN,
    };
    let form = if count.is_some_and(|n| n.unsigned_abs() == 1) {
        "one"
    } else {
        "other"
    };
    let text = |v: &'static Value| v.as_str().or_else(|| v[form].as_str());
    catalog
        .get(key)
        .and_then(text)
        .or_else(|| EN.get(key).and_then(text))
}

/// The translation of `key`; the key itself when no catalog has it.
pub fn t(lang: Lang, key: &str) -> String {
    find(lang, key, None).unwrap_or(key).to_owned()
}

/// The translation of reference data, else the name stored in the database.
pub fn t_or(lang: Lang, key: &str, stored: &str) -> String {
    find(lang, key, None).unwrap_or(stored).to_owned()
}

/// `t` with its `{{.Name}}` placeholders filled.
pub fn fill(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    substitute(find(lang, key, None).unwrap_or(key), args)
}

/// `fill` in the plural form of `count`, which also fills `{{.Count}}`.
pub fn fill_count(lang: Lang, key: &str, count: i64, args: &[(&str, &str)]) -> String {
    let n = count.to_string();
    let args = [args, &[("Count", n.as_str())]].concat();
    substitute(find(lang, key, Some(count)).unwrap_or(key), &args)
}

/// One pass: a value that looks like a placeholder stays as it is.
fn substitute(text: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{.") {
        let Some((name, tail)) = after.split_once("}}") else {
            break;
        };
        out.push_str(before);
        let value = args.iter().find(|(n, _)| *n == name);
        out.push_str(value.map_or("<no value>", |(_, v)| v));
        rest = tail;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn placeholders_are_filled_once() {
        let one = fill_count(Lang::En, "week.summary", 1, &[("Kcal", "{{.Count}}")]);
        assert_eq!(one, "Average {{.Count}} kcal per day, 1 planned day");
    }

    /// The names between `{{.` and `}}`; anything else between braces is an error.
    fn placeholders(text: &str) -> BTreeSet<&str> {
        let parts = text.split("{{").skip(1);
        let names = parts.map(|p| p.strip_prefix('.').and_then(|p| p.split_once("}}")));
        let names = names.map(|n| n.unwrap_or_else(|| panic!("not a placeholder: {text}")).0);
        names
            .inspect(|n| assert!(n.bytes().all(|b| b.is_ascii_alphanumeric()), "{text}"))
            .collect()
    }

    /// What cmd/i18ncheck asks of the catalogs: files with their own keys, no empty text, and the
    /// same keys, forms and placeholders in both languages.
    #[test]
    fn catalogs_are_complete() {
        let languages: BTreeSet<_> = LOCALES.dirs().filter_map(|d| d.path().to_str()).collect();
        assert_eq!(languages, Lang::ALL.map(Lang::code).into());
        for file in Lang::ALL.map(|l| LOCALES.get_dir(l.code()).unwrap().files()) {
            for file in file {
                let area = file.path().file_stem().unwrap().to_str().unwrap();
                let texts: Catalog = serde_json::from_slice(file.contents()).unwrap();
                for (key, text) in texts {
                    assert!(key.starts_with(&format!("{area}.")), "{key} in {area}");
                    let forms = text
                        .as_object()
                        .map_or(vec![&text], |f| f.values().collect());
                    let full = |v: &&Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
                    assert!(forms.iter().all(full), "{key} has an empty text");
                }
            }
        }
        assert!(IT.keys().collect::<BTreeSet<_>>() == EN.keys().collect());
        for (key, en) in EN.iter() {
            let forms = |v: &'static Value| -> BTreeSet<&str> {
                v.as_object()
                    .into_iter()
                    .flat_map(|f| f.keys().map(String::as_str))
                    .collect()
            };
            assert_eq!(forms(&IT[key]), forms(en), "{key}");
            assert!(
                en.is_string() || forms(en) == BTreeSet::from(["one", "other"]),
                "{key}"
            );
            // Of all the forms together, as Go: "one" may do without the number.
            let names = |v: &'static Value| -> BTreeSet<&str> {
                let forms = v.as_object().map_or(vec![v], |f| f.values().collect());
                forms
                    .into_iter()
                    .flat_map(|t| placeholders(t.as_str().unwrap()))
                    .collect()
            };
            assert_eq!(names(&IT[key]), names(en), "{key}");
        }
    }
}
