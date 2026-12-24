//! An OpenFoodFacts product (R-28), its barcode and its search (R-29), of specs/integrations.md.
//!
//! Every number is read with `str::parse`, which rounds correctly as Go does. serde_json's own
//! `f64` can be off in the last bit unless its `float_roundtrip` feature is on, and refuses the
//! whole document for a number out of range.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::json::Fields;
use crate::number::parse_float;
use crate::text::words;
use crate::url::Url;

const MAX_KCAL: f64 = 900.0;
const MAX_MACROS_G: f64 = 105.0;
const MAX_SERVING_G: f64 = 1000.0;
const KJ_PER_KCAL: f64 = 4.184;

type Raw = Option<Box<RawValue>>;

/// The fields of the JSON object that Nutreek uses.
#[derive(Debug, Default, Deserialize)]
#[serde(try_from = "Fields")]
pub struct RawProduct {
    quantity: String,
    nutriments: HashMap<String, Raw>,
    serving_quantity: Raw,
    serving_quantity_unit: String,
    serving_size: String,
    nutrition_data_per: String,
    nutrition: Raw,
    code: String,
    product_name: String,
    brands: String,
    image_front_small_url: String,
    image_url: String,
    images: Raw,
}

impl TryFrom<Fields> for RawProduct {
    type Error = serde_json::Error;

    fn try_from(f: Fields) -> serde_json::Result<Self> {
        Ok(Self {
            quantity: f.read("quantity")?,
            nutriments: f.read("nutriments")?,
            serving_quantity: f.raw("serving_quantity"),
            serving_quantity_unit: f.read("serving_quantity_unit")?,
            serving_size: f.read("serving_size")?,
            nutrition_data_per: f.read("nutrition_data_per")?,
            nutrition: f.raw("nutrition"),
            code: f.read("code")?,
            product_name: f.read("product_name")?,
            brands: f.read("brands")?,
            image_front_small_url: f.read("image_front_small_url")?,
            image_url: f.read("image_url")?,
            images: f.raw("images"),
        })
    }
}

/// Empty when missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texts {
    pub code: String,
    pub name: String,
    /// The first of its brands.
    pub brand: String,
    /// The size of the package, as written: "6 x 25 g".
    pub quantity: String,
    pub image_url: String,
}

#[derive(Deserialize)]
#[serde(try_from = "Fields")]
struct AggregatedSet {
    per: String,
    nutrients: HashMap<String, Option<Nutrient>>,
}

impl TryFrom<Fields> for AggregatedSet {
    type Error = serde_json::Error;

    fn try_from(f: Fields) -> serde_json::Result<Self> {
        Ok(Self {
            per: f.read("per")?,
            nutrients: f.read("nutrients")?,
        })
    }
}

#[derive(Deserialize)]
#[serde(try_from = "Fields")]
struct Nutrient {
    value: Raw,
    unit: String,
}

impl TryFrom<Fields> for Nutrient {
    type Error = serde_json::Error;

    fn try_from(f: Fields) -> serde_json::Result<Self> {
        Ok(Self {
            value: f.raw("value"),
            unit: f.read("unit")?,
        })
    }
}

/// A picture in one language.
#[derive(Default, Deserialize)]
#[serde(try_from = "Fields")]
struct Picture {
    /// As written.
    revision: String,
    sizes: HashMap<String, Raw>,
}

impl TryFrom<Fields> for Picture {
    type Error = serde_json::Error;

    fn try_from(f: Fields) -> serde_json::Result<Self> {
        Ok(Self {
            revision: f.read::<Revision>("rev")?.0,
            sizes: f.read("sizes")?,
        })
    }
}

/// A number, also in a string, as written. Read through a type so that each one written is checked.
#[derive(Default, Deserialize)]
#[serde(try_from = "Box<RawValue>")]
struct Revision(String);

impl TryFrom<Box<RawValue>> for Revision {
    type Error = serde_json::Error;

    fn try_from(written: Box<RawValue>) -> serde_json::Result<Self> {
        let written = written.get();
        let text = if written.starts_with('"') {
            let text: String = serde_json::from_str(written)?;
            serde_json::from_str::<&RawValue>(&text)?;
            text
        } else {
            written.to_owned()
        };
        if !text.is_empty() && !text.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            || text.ends_with(char::is_whitespace)
        {
            return Err(serde::de::Error::custom("the revision is not a number"));
        }
        Ok(Self(text))
    }
}

/// Per 100 g or ml; 0 when missing.
#[derive(Clone, Copy, Debug)]
pub struct Numbers {
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
    /// The four above are there, plausible and none below 0 (DV-67).
    pub complete: bool,
    pub unit_weight_g: Option<f64>,
    pub serving_g: Option<f64>,
    pub fiber: Option<f64>,
    pub sugars: Option<f64>,
    pub saturated_fat: Option<f64>,
    pub sodium: Option<f64>,
}

impl RawProduct {
    pub fn numbers(&self) -> Numbers {
        let set = self.nutrition.as_ref();
        let set = set.and_then(|n| serde_json::from_str::<Fields>(n.get()).ok());
        let set = set.and_then(|n| n.read::<Option<AggregatedSet>>("aggregated_set").ok()?);
        let set = set.filter(|s| matches!(s.per.as_str(), "100g" | "100ml"));

        // A name without "_100g" holds the value as typed: only good when typed per 100 g.
        let bare = matches!(self.nutrition_data_per.as_str(), "" | "100g" | "100ml");
        let typed = |name: &str| {
            let per_100 = flexible(self.nutriments.get(&format!("{name}_100g")));
            per_100.or_else(|| flexible(self.nutriments.get(name)).filter(|_| bare))
        };
        let grams = |name: &str| {
            let new = set
                .as_ref()
                .and_then(|s| s.nutrients.get(name)?.as_ref()?.grams());
            new.or_else(|| typed(name))
        };
        let kcal = set.as_ref().and_then(AggregatedSet::kcal);
        let kcal = kcal
            .or_else(|| typed("energy-kcal"))
            .or_else(|| typed("energy").map(|kj| kj / KJ_PER_KCAL));
        let macros = [
            kcal,
            grams("proteins"),
            grams("carbohydrates"),
            grams("fat"),
        ];
        let [kcal, protein, carbs, fat] = macros.map(Option::unwrap_or_default);
        let plausible = kcal <= MAX_KCAL && protein + carbs + fat <= MAX_MACROS_G;
        Numbers {
            kcal,
            protein,
            carbs,
            fat,
            complete: plausible && macros.iter().all(|v| v.is_some_and(|v| v >= 0.0)),
            unit_weight_g: unit_weight_g(&self.quantity),
            serving_g: self.serving_g(),
            fiber: grams("fiber"),
            sugars: grams("sugars"),
            saturated_fat: grams("saturated-fat"),
            sodium: grams("sodium"),
        }
    }

    pub fn texts(&self) -> Texts {
        let brand = self.brands.split(',').next().unwrap_or_default();
        let given = [&self.image_front_small_url, &self.image_url];
        let given = given.into_iter().find(|url| !url.is_empty()).cloned();
        let built = || front_image(&self.code, self.images.as_ref()?.get()).ok()?;
        Texts {
            code: self.code.clone(),
            name: self.product_name.clone(),
            brand: brand.trim_matches([' ', '\t']).to_owned(),
            quantity: self.quantity.clone(),
            image_url: given.or_else(built).unwrap_or_default(),
        }
    }

    fn serving_g(&self) -> Option<f64> {
        static SIZE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"([0-9]+(?:[.,][0-9]+)?)[\t\n\f\r ]*(?:[gG]|[mM][lL])(?-u:\b)").unwrap()
        });
        let valid = |v: &f64| *v > 0.0 && *v <= MAX_SERVING_G;
        let unit = self.serving_quantity_unit.trim().to_lowercase();
        let quantity = flexible(Some(&self.serving_quantity));
        quantity
            .filter(|_| matches!(unit.as_str(), "" | "g" | "ml"))
            .filter(valid)
            .or_else(|| decimal(&SIZE.captures(&self.serving_size)?[1]).filter(valid))
    }
}

impl AggregatedSet {
    fn kcal(&self) -> Option<f64> {
        ["energy-kcal", "energy-kj", "energy"]
            .iter()
            .find_map(|name| {
                let n = self.nutrients.get(*name)?.as_ref()?;
                let v = flexible(Some(&n.value))?;
                match n.unit.to_lowercase().as_str() {
                    "kcal" => Some(v),
                    "kj" => Some(v / KJ_PER_KCAL),
                    _ => None,
                }
            })
    }
}

impl Nutrient {
    fn grams(&self) -> Option<f64> {
        let v = flexible(Some(&self.value))?;
        match self.unit.to_lowercase().as_str() {
            "g" => Some(v),
            "mg" => Some(v / 1000.0),
            "µg" | "mcg" => Some(v / 1e6),
            _ => None,
        }
    }
}

/// A number written as a number or as a string. As in Go a string may say "NaN" or "Inf": such a
/// product is never complete.
fn flexible(raw: Option<&Raw>) -> Option<f64> {
    let raw = raw?.as_ref()?.get();
    if raw.starts_with('"') {
        return parse_float(&serde_json::from_str::<String>(raw).ok()?);
    }
    parse_float(raw)
}

/// A number with a dot or a comma.
fn decimal(s: &str) -> Option<f64> {
    parse_float(&s.replace(',', "."))
}

/// The weight of one piece, from a pack size such as "150 g" or "6 x 25 g".
pub fn unit_weight_g(quantity: &str) -> Option<f64> {
    static PACK: LazyLock<Regex> = LazyLock::new(|| {
        const S: &str = r"[\t\n\f\r ]*";
        let pack = format!("^{S}(?:[0-9]+{S}(?:[xX]|×){S})?([0-9]+(?:[.,][0-9]+)?){S}[gG]{S}$");
        Regex::new(&pack).unwrap()
    });
    decimal(&PACK.captures(quantity.trim())?[1]).filter(|v| *v > 0.0)
}

/// The only host the pages load the pictures from: the content security policy names it.
const IMAGE_HOST: &str = "images.openfoodfacts.org";

/// The picture of the front among `images`: in Italian, else in English, else in the first other
/// language. An unexpected value anywhere means no picture.
fn front_image(code: &str, images: &str) -> serde_json::Result<Option<String>> {
    let selected: Fields = serde_json::from_str::<Fields>(images)?.read("selected")?;
    let front: HashMap<String, Option<Picture>> = selected.read("front")?;
    let pictures = front.iter().filter_map(|(lang, picture)| {
        let picture = picture.as_ref()?;
        let named = matches!(lang.len(), 2..=3) && lang.bytes().all(|b| b.is_ascii_lowercase());
        let revision = picture.revision.parse::<i64>().ok().filter(|r| *r > 0)?;
        (named && picture.sizes.contains_key("200")).then_some((lang.as_str(), revision))
    });
    let order = |lang: &str| ["it", "en"].iter().position(|l| *l == lang).unwrap_or(2);
    let best = pictures.min_by_key(|(lang, _)| (order(lang), *lang));
    Ok(best.and_then(|(lang, revision)| front_image_url(code, lang, &revision.to_string())))
}

/// The address of the small picture of the front, by the rule of OpenFoodFacts: a barcode shorter
/// than 13 digits is filled with zeros, then cut in four. `None` for a barcode that is not digits.
pub fn front_image_url(barcode: &str, lang: &str, revision: &str) -> Option<String> {
    let barcode = barcode.trim();
    if barcode.is_empty() || !barcode.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let code = format!("{barcode:0>13}");
    let (a, b, c, d) = (&code[..3], &code[3..6], &code[6..9], &code[9..]);
    Some(format!(
        "https://{IMAGE_HOST}/images/products/{a}/{b}/{c}/{d}/front_{lang}.{revision}.200.jpg"
    ))
}

/// The address of a picture that a page may show: old copies name another host. `None` for a
/// picture from anywhere else.
pub fn thumb_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw.trim()).filter(|u| u.https && !u.has_user)?;
    let known = [IMAGE_HOST, "static.openfoodfacts.org"].contains(&url.host?);
    (known && url.path_is_under("/images/"))
        .then(|| format!("https://{IMAGE_HOST}{}", url.path_and_rest()))
}

/// A food barcode typed or read by the camera: EAN-13, EAN-8 or UPC-A, with a right check digit.
/// UPC-A becomes 13 digits, as OpenFoodFacts has it. `None` for anything else: it is a name.
pub fn barcode(text: &str) -> Option<String> {
    let mut code: String = text.split_whitespace().collect();
    if code.len() == 12 {
        code.insert(0, '0');
    }
    if !matches!(code.len(), 8 | 13) || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // From the right the digits weigh 1, 3, 1, ...: with the check digit the sum ends with 0.
    let weighted = code.bytes().rev().zip([1, 3].into_iter().cycle());
    let sum = weighted.fold(0, |sum, (b, weight)| sum + u32::from(b - b'0') * weight);
    (sum % 10 == 0).then_some(code)
}

/// The FTS5 query for what the user typed: every word starts a word of the product. `None` when
/// there is no word.
pub fn search_query(typed: &str) -> Option<String> {
    let words: Vec<_> = words(typed).map(|w| format!("\"{w}\"*")).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_numbers_are_not_complete() {
        let complete = |fat: f64| {
            let json = format!(
                r#"{{"nutriments":{{"energy-kcal_100g":100,"proteins_100g":1,"carbohydrates_100g":2,"fat_100g":{fat}}}}}"#
            );
            let product: RawProduct = serde_json::from_str(&json).unwrap();
            product.numbers().complete
        };
        assert!(complete(0.0) && complete(3.0));
        assert!(!complete(-0.1));
    }
}
