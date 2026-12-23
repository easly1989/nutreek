//! The language of a visitor who chose none, from the `Accept-Language` header.
//!
//! Go asks golang.org/x/text; the codes it knows are in `language_codes`, written from its answers.
//! What is left out, and may answer otherwise (DV-23): variants (`ca-valencia`) are not checked, the
//! old tags registered whole (`i-klingon`) are malformed, a region in digits is no country, and a
//! region alone counts only when it speaks English or Italian (`und-IS`, before Latin, does not).
//! Hausa of Cameroon and Sudan, written in Arabic, counts as the rest of it. Weights in hexadecimal
//! are malformed, and "nan" among more than 20 tags may sort otherwise.

use crate::format::Lang;
use crate::language_codes::*;
use crate::number::parse_float;

/// How well a tag fits, the most important first.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Fit {
    /// The language as it is spoken in its main country.
    exact: bool,
    /// The language itself, not one whose readers are taken to know it.
    own: bool,
    /// Between Swiss Italian and British English, the first is closer to what we have.
    near: bool,
    /// English wins what is left.
    english: bool,
}

/// What a tag names. A tag without a language has only a region: `und-IT`.
#[derive(Clone, Copy, PartialEq)]
enum Name {
    Ours(Lang),
    Undefined,
    Other,
}

struct Tag {
    name: Name,
    /// The language of ours it asks for, if any.
    fit: Option<(Lang, Fit)>,
}

const OTHER: Tag = Tag {
    name: Name::Other,
    fit: None,
};

/// Whether `code` is in a list of codes that are all `N` long.
fn listed<const N: usize>(list: &str, code: &str) -> bool {
    let code: Result<&[u8; N], _> = code.as_bytes().try_into();
    code.is_ok_and(|code| list.as_bytes().as_chunks().0.binary_search(code).is_ok())
}

/// `None` when the tag is malformed or has a code that does not exist.
fn parse_tag(tag: &str) -> Option<Tag> {
    let parts: Vec<String> = tag.split(['-', '_']).map(str::to_ascii_uppercase).collect();
    let word =
        |p: &String| matches!(p.len(), 1..=8) && p.bytes().all(|b| b.is_ascii_alphanumeric());
    if !parts.iter().all(word) {
        return None;
    }
    let letter = |p: &String| p.starts_with(|c: char| c.is_ascii_alphabetic());
    let mut parts = parts.iter().peekable();
    let mut language = parts.next()?;
    if language == "X" {
        return parts.next().map(|_| OTHER);
    }
    let known = |l: &str| listed::<2>(LANGUAGES_2, l) || listed::<3>(LANGUAGES_3, l);
    if !known(language) {
        return None;
    }
    while let Some(more_precise) = parts.next_if(|p| p.len() == 3 && letter(p)) {
        if !known(more_precise) {
            return None;
        }
        if more_precise != "UND" {
            language = more_precise;
        }
    }
    let script = parts.next_if(|p| p.len() == 4 && letter(p));
    let region = parts.next_if(|p| matches!(p.len(), 2..=3));
    if script.is_some_and(|s| !listed::<4>(SCRIPTS, s))
        || region.is_some_and(|r| !listed::<2>(REGIONS_2, r) && !listed::<3>(REGIONS_3, r))
    {
        return None;
    }
    while parts.next_if(|p| p.len() >= 4).is_some() {} // variants
    while let Some(extension) = parts.next() {
        let private = extension == "X";
        if extension.len() != 1 || parts.next_if(|p| private || p.len() >= 2).is_none() {
            return None;
        }
        while parts.next_if(|p| private || p.len() >= 2).is_some() {}
    }

    let name = match language.as_str() {
        "IT" | "ITA" => Name::Ours(Lang::It),
        "EN" | "ENG" => Name::Ours(Lang::En),
        "UND" => Name::Undefined,
        _ => Name::Other,
    };
    let in_region = |list, none| region.map_or(none, |r| listed::<2>(list, r));
    let like = |two, three| listed::<2>(two, language) || listed::<3>(three, language);
    let lang = match name {
        _ if script.is_some_and(|s| s != "LATN") => None,
        Name::Ours(lang) => Some(lang),
        Name::Undefined if in_region(ITALIAN_REGIONS, false) => Some(Lang::It),
        // The Latin script alone is English.
        Name::Undefined => in_region(ENGLISH_REGIONS, script.is_some()).then_some(Lang::En),
        Name::Other if like(LIKE_ITALIAN_2, LIKE_ITALIAN_3) => Some(Lang::It),
        Name::Other
            if script.is_none() && region.is_some() && like(OTHER_SCRIPT_2, OTHER_SCRIPT_3) =>
        {
            None
        }
        Name::Other => like(LIKE_ENGLISH_2, LIKE_ENGLISH_3).then_some(Lang::En),
    };
    let fit = lang.map(|lang| {
        let home = if lang == Lang::It { "IT" } else { "US" };
        let own = name == Name::Ours(lang);
        let english = own && lang == Lang::En;
        let fit = Fit {
            exact: name != Name::Other && region.is_none_or(|r| r == home),
            own,
            near: !english || in_region(AMERICAN_REGIONS, true),
            english,
        };
        (lang, fit)
    });
    Some(Tag { name, fit })
}

/// The weight after the `;`, or `None` when it is malformed.
fn weight(text: &str) -> Option<f32> {
    if text.is_empty() {
        return Some(1.0);
    }
    let number = text.strip_prefix('q')?.trim().strip_prefix('=')?.trim();
    // Go takes an underscore between two digits.
    let digit = |p: &str, last: bool| {
        let c = if last {
            p.bytes().last()
        } else {
            p.bytes().next()
        };
        c.is_some_and(|c| c.is_ascii_digit())
    };
    let parts: Vec<&str> = number.split('_').collect();
    if !parts
        .windows(2)
        .all(|p| digit(p[0], true) && digit(p[1], false))
    {
        return None;
    }
    let q = parse_float(&parts.concat())?;
    let single = q as f32;
    (single.is_finite() == q.is_finite()).then_some(single)
}

/// The tags of the header, the most wanted first, or `None` when one is malformed.
fn parse(header: &str) -> Option<Vec<Tag>> {
    if header.matches('-').count() > 1000 {
        return None;
    }
    let mut tags = Vec::new();
    for entry in header.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (tag, q) = entry.split_once(';').unwrap_or((entry, ""));
        let tag = match tag.trim() {
            "*" | "deutsch" | "french" => OTHER,
            "english" => parse_tag("en")?,
            "italian" => parse_tag("it")?,
            tag => parse_tag(tag)?,
        };
        let q = weight(q.trim())?;
        if q > 0.0 || q.is_nan() {
            tags.push((q, tag));
        }
    }
    // As in Go, one whose weight is "nan" stays where it is and no other passes it.
    for tags in tags.split_mut(|t| t.0.is_nan()) {
        tags.sort_by(|a, b| b.0.total_cmp(&a.0));
    }
    Some(tags.into_iter().map(|(_, tag)| tag).collect())
}

impl Lang {
    /// The language that fits best, English when none does.
    pub fn from_accept_language(header: &str) -> Self {
        let tags = parse(header).unwrap_or_default();
        let mut best: Option<(Name, Self, Fit)> = None;
        // Once a language comes for the last time, no other one replaces it.
        let mut settled = false;
        for (i, tag) in tags.iter().enumerate() {
            let Some((lang, fit)) = tag.fit else { continue };
            if settled && best.is_none_or(|b| b.0 != tag.name) {
                continue;
            }
            if tag.name != Name::Other {
                settled = !tags.iter().skip(i + 1).any(|t| t.name == tag.name);
            }
            if best.is_none_or(|b| fit > b.2) {
                best = Some((tag.name, lang, fit));
            }
            if fit.exact {
                break;
            }
        }
        best.map_or(Self::En, |b| b.1)
    }
}
