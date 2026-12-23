//! The numbers of an OpenFoodFacts product (R-28, internal/off/types.go). Only the numbers: the
//! texts and the picture are for the phase that ports the import.
//!
//! Every number is read with `str::parse`, which rounds correctly as Go does. serde_json's own
//! `f64` can be off in the last bit unless its `float_roundtrip` feature is on, and refuses the
//! whole document for a number out of range.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

const MAX_KCAL: f64 = 900.0;
const MAX_MACROS_G: f64 = 105.0;
const MAX_SERVING_G: f64 = 1000.0;
const KJ_PER_KCAL: f64 = 4.184;

type Raw = Option<Box<RawValue>>;

/// Go leaves a field that is null as it was: empty.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    d: D,
) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// The fields of the JSON object that hold numbers.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RawProduct {
    #[serde(deserialize_with = "or_default")]
    quantity: String,
    #[serde(deserialize_with = "or_default")]
    nutriments: HashMap<String, Raw>,
    serving_quantity: Raw,
    #[serde(deserialize_with = "or_default")]
    serving_quantity_unit: String,
    #[serde(deserialize_with = "or_default")]
    serving_size: String,
    #[serde(deserialize_with = "or_default")]
    nutrition_data_per: String,
    nutrition: Raw,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Nutrition {
    aggregated_set: Option<AggregatedSet>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AggregatedSet {
    #[serde(deserialize_with = "or_default")]
    per: String,
    #[serde(deserialize_with = "or_default")]
    nutrients: HashMap<String, Option<Nutrient>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Nutrient {
    value: Raw,
    #[serde(deserialize_with = "or_default")]
    unit: String,
}

/// Per 100 g or ml; 0 when missing.
#[derive(Clone, Copy, Debug)]
pub struct Numbers {
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
    /// The four above are there and plausible.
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
        let set = set.and_then(|n| serde_json::from_str::<Nutrition>(n.get()).ok());
        let set = set.and_then(|n| n.aggregated_set);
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
            complete: plausible && macros.iter().all(Option::is_some),
            unit_weight_g: unit_weight_g(&self.quantity),
            serving_g: self.serving_g(),
            fiber: grams("fiber"),
            sugars: grams("sugars"),
            saturated_fat: grams("saturated-fat"),
            sodium: grams("sodium"),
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
        return go_float(&serde_json::from_str::<String>(raw).ok()?);
    }
    go_float(raw)
}

/// Go's `ParseFloat` for decimal text: a finite text too large for an `f64` is an error.
fn go_float(s: &str) -> Option<f64> {
    let v: f64 = s.parse().ok()?;
    (v.is_finite() || !s.contains(|c: char| c.is_ascii_digit())).then_some(v)
}

/// A number with a dot or a comma.
fn decimal(s: &str) -> Option<f64> {
    go_float(&s.replace(',', "."))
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
