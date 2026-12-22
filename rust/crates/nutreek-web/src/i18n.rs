//! The Go app's translation catalogs (internal/i18n/locales, go-i18n JSON), embedded.

use std::collections::HashMap;
use std::sync::LazyLock;

use include_dir::{Dir, include_dir};
use nutreek_domain::format::Lang;
use serde_json::Value;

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

/// The text of `key` in `lang`, else in English. `count` picks the plural form.
fn find(lang: Lang, key: &str, count: Option<usize>) -> Option<&'static str> {
    let catalog: &'static Catalog = match lang {
        Lang::It => &IT,
        Lang::En => &EN,
    };
    let form = if count == Some(1) { "one" } else { "other" };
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
pub fn fill_count(lang: Lang, key: &str, count: usize, args: &[(&str, &str)]) -> String {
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
    use super::*;

    #[test]
    fn plurals_and_placeholders() {
        let one = fill_count(Lang::En, "week.summary", 1, &[("Kcal", "{{.Count}}")]);
        assert_eq!(one, "Average {{.Count}} kcal per day, 1 planned day");
        let two = fill_count(Lang::En, "week.summary", 2, &[("Kcal", "9")]);
        assert_eq!(two, "Average 9 kcal per day, 2 planned days");
        assert_eq!(t(Lang::It, "no.such.key"), "no.such.key");
    }
}
