//! R-25 and R-26 of specs/integrations.md: what a store plugin answers, and what a shopping row
//! costs in packages of its product.

use std::collections::HashMap;
use std::fmt;

use serde_json::Value;

use crate::json::{Object, WrongType};
use crate::nutrition::{Macros, Unit};
use crate::text::{cut, upper_char};
use crate::url::Url;

/// The products kept from a search.
const MAX_PRODUCTS: usize = 20;

/// What a package, or a row of the shopping list, is measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    Unit(Unit),
    Pieces,
}

impl Measure {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "g" => Some(Self::Unit(Unit::Gram)),
            "ml" => Some(Self::Unit(Unit::Milliliter)),
            "pz" => Some(Self::Pieces),
            _ => None,
        }
    }
}

impl fmt::Display for Measure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unit(unit) => unit.fmt(f),
            Self::Pieces => f.write_str("pz"),
        }
    }
}

/// The address of a plugin, without the slashes at its end. The token travels with every call, so
/// plain `http` is only for where private addresses are allowed.
pub fn clean_url(raw: &str, allow_private: bool) -> Option<&str> {
    let raw = raw.trim();
    let url = Url::parse(raw).filter(|u| u.https || allow_private)?;
    let bare = !url.has_user && url.query.is_none_or(str::is_empty) && url.fragment.is_empty();
    (url.host.is_some() && bare && raw.len() <= 300).then(|| raw.trim_end_matches('/'))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub size: Option<(f64, Measure)>,
    pub price_cents: Option<i64>,
    pub currency: String,
    pub available: bool,
    pub unit_weight_g: Option<f64>,
    /// Without it the product cannot become an ingredient.
    pub nutrition: Option<Nutrition>,
}

/// Per 100 g or ml.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nutrition {
    pub macros: Macros,
    pub fiber: Option<f64>,
    pub sugars: Option<f64>,
    pub saturated_fat: Option<f64>,
    pub sodium: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadAnswer {
    /// Not what the contract says: nothing of the answer is used.
    Malformed,
    /// No id or name, or not the product asked for.
    BadProduct,
}

impl From<WrongType> for BadAnswer {
    fn from(_: WrongType) -> Self {
        Self::Malformed
    }
}

/// The answer to `/product?id=`.
pub fn product(answer: &Value, id: &str) -> Result<Product, BadAnswer> {
    let product = read_product(answer)?.filter(|p| p.id == id);
    product.ok_or(BadAnswer::BadProduct)
}

/// The answer to `/search`: the first products that can become an ingredient.
pub fn search(answer: &Value) -> Result<Vec<Product>, BadAnswer> {
    let products = Object::new(answer)?.list("products")?.iter();
    let products: Vec<_> = products.map(read_product).collect::<Result<_, _>>()?;
    let usable = products.into_iter().flatten();
    let usable = usable.filter(|p| p.nutrition.is_some());
    Ok(usable.take(MAX_PRODUCTS).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub price_cents: Option<i64>,
    pub available: bool,
}

/// The answer to `/availability`, by product id.
pub fn availability(answer: &Value) -> Result<HashMap<String, Status>, BadAnswer> {
    let read = |v: &Value| {
        let p = Object::new(v)?;
        let status = Status {
            price_cents: cents(p.number("price")?),
            available: p.flag("available")?.unwrap_or(true),
        };
        Ok((p.text("id")?.to_owned(), status))
    };
    let products = Object::new(answer)?.list("products")?;
    products.iter().map(read).collect()
}

/// `None` for a product without an id or a name.
fn read_product(v: &Value) -> Result<Option<Product>, WrongType> {
    let p = Object::new(v)?;
    let size = p.object("size")?;
    let (quantity, measure) = (size.number("quantity")?, Measure::parse(size.text("unit")?));
    let quantity = within(quantity, 1e-3, 1e6);
    let currency = cut(p.text("currency")?, 3);
    let currency: String = currency.chars().map(upper_char).collect();
    let product = Product {
        id: p.text("id")?.trim().to_owned(),
        name: cut(p.text("name")?, 200),
        brand: cut(p.text("brand")?, 100),
        size: quantity.zip(measure),
        price_cents: cents(p.number("price")?),
        currency: if currency.is_empty() {
            "EUR".to_owned()
        } else {
            currency
        },
        available: p.flag("available")?.unwrap_or(true),
        unit_weight_g: within(p.number("unit_weight_g")?, 0.1, 5000.0),
        nutrition: nutrition(p.object("nutrition")?)?,
    };
    let valid = !product.id.is_empty() && product.id.len() <= 200 && !product.name.is_empty();
    Ok(valid.then_some(product))
}

fn nutrition(n: Object) -> Result<Option<Nutrition>, WrongType> {
    let number = |name, max| Ok(within(n.number(name)?, 0.0, max));
    let macros = (
        number("kcal", 1000.0)?,
        number("protein", 100.0)?,
        number("carbs", 100.0)?,
        number("fat", 100.0)?,
    );
    let (fiber, sugars) = (number("fiber", 100.0)?, number("sugars", 100.0)?);
    let (saturated_fat, sodium) = (number("saturated_fat", 100.0)?, number("sodium", 100.0)?);
    let (Some(kcal), Some(protein), Some(carbs), Some(fat)) = macros else {
        return Ok(None);
    };
    Ok(Some(Nutrition {
        macros: Macros {
            kcal,
            protein,
            carbs,
            fat,
        },
        fiber,
        sugars,
        saturated_fat,
        sodium,
    }))
}

fn within(v: Option<f64>, min: f64, max: f64) -> Option<f64> {
    v.filter(|v| (min..=max).contains(v))
}

/// A price in cents; one that is missing, negative or absurd is no price.
fn cents(price: Option<f64>) -> Option<i64> {
    within(price, 0.0, 100_000.0).map(|v| (v * 100.0).round() as i64)
}

/// The cents and the packages it takes to buy `need`, in the ingredient's unit. `None` when it
/// cannot be compared with the package.
pub fn estimate(
    need: f64,
    unit: Unit,
    unit_weight_g: Option<f64>,
    (size, measure): (f64, Measure),
    price_cents: i64,
) -> Option<(i64, i64)> {
    if need <= 0.0 || size <= 0.0 {
        return None;
    }
    let need = match measure {
        Measure::Unit(u) if u == unit => need,
        Measure::Pieces => need / unit_weight_g.filter(|w| *w > 0.0)?,
        Measure::Unit(_) => return None,
    };
    let packs = ((need / size - 1e-9).ceil() as i64).max(1);
    Some((packs.saturating_mul(price_cents), packs))
}
