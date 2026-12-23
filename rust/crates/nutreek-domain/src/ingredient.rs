//! R-31 and R-32 of specs/integrations.md: the names of imported ingredients, their product on
//! OpenFoodFacts and whether they still say what it says.

use std::sync::LazyLock;

use regex::Regex;

use crate::nutrition::{Macros, Unit};
use crate::text::{collapse, lower, same_fold, upper_char};

/// The name of a product as an ingredient: single spaces, no punctuation at the end, not all in
/// capitals, the first letter upper case, 200 characters at most.
pub fn imported_name(name: &str) -> String {
    static LETTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}").unwrap());
    static LOWER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Ll}").unwrap());
    let name = collapse(name);
    let mut name = name
        .trim_end_matches([' ', ',', ';', ':', '-', '.'])
        .to_owned();
    if LETTER.find_iter(&name).count() >= 4 && !LOWER.is_match(&name) {
        name = lower(&name);
    }
    let mut chars = name.chars();
    let first = chars.next().map(upper_char);
    first.into_iter().chain(chars).take(200).collect()
}

/// The first of the brands; `None` when nothing is left.
pub fn imported_brand(brands: &str) -> Option<String> {
    let first = collapse(brands.split(',').next()?);
    (!first.is_empty()).then_some(first)
}

/// The words worth comparing: 4 bytes or more. Of Go's list of small words only "della" is as long
/// as that.
fn significant_words(name: &str) -> Vec<String> {
    let name = lower(name);
    let words = name.split([' ', '\t', ',', '.', '-', '/', '(']);
    let words = words.map(str::trim).filter(|w| w.len() >= 4);
    words.filter(|w| *w != "della").map(str::to_owned).collect()
}

/// What to search for to find the product of an ingredient made by hand: its first two words.
/// `None` when it has none to compare.
pub fn search_for(name: &str) -> Option<String> {
    let words = significant_words(name);
    let first: Vec<_> = words.into_iter().take(2).collect();
    (!first.is_empty()).then(|| first.join(" "))
}

/// A product found, by name and brand, is the same food as the ingredient: its numbers are
/// complete, a word is in both names, and the brand is the same when both have one.
pub fn is_match(ingredient: (&str, &str), product: (&str, &str), complete: bool) -> bool {
    let words = significant_words(ingredient.0);
    let found = significant_words(product.0);
    let (ours, theirs) = (ingredient.1.trim(), product.1.trim());
    let same_brand = ours.is_empty() || theirs.is_empty() || same_fold(ours, theirs);
    complete && same_brand && found.iter().any(|w| words.contains(w))
}

/// What OpenFoodFacts says of an ingredient.
#[derive(Clone, Debug)]
pub struct Facts {
    pub name: String,
    pub brand: String,
    pub unit: Unit,
    pub per_100: Macros,
    pub unit_weight_g: Option<f64>,
    /// Fiber, sugars, saturated fat and sodium.
    pub micros: [Option<f64>; 4],
}

impl Facts {
    /// An edit that leaves everything as it was, but for what the form rounds.
    pub fn same_as(&self, edited: &Self) -> bool {
        let near = |a: f64, b: f64, by: f64| (a - b).abs() < by;
        let same = |a: Option<f64>, b: Option<f64>, by| match (a, b) {
            (Some(a), Some(b)) => near(a, b, by),
            (a, b) => a.is_none() && b.is_none(),
        };
        let (a, b) = (self.per_100, edited.per_100);
        let mut micros = self.micros.iter().zip(edited.micros);
        self.name == edited.name.trim()
            && self.brand == edited.brand
            && self.unit == edited.unit
            && near(a.kcal, b.kcal, 0.01)
            && near(a.protein, b.protein, 0.01)
            && near(a.carbs, b.carbs, 0.01)
            && near(a.fat, b.fat, 0.01)
            && same(self.unit_weight_g, edited.unit_weight_g, 0.01)
            && micros.all(|(a, b)| same(*a, b, 0.0005))
    }
}

/// A quantity in pieces of an ingredient that loses the weight of a piece, as weight; `None` leaves
/// it as it is.
pub fn pieces_to_weight(pieces: f64, old: Option<f64>, new: Option<f64>) -> Option<f64> {
    let lost = old.filter(|w| *w > 0.0 && new.is_none_or(|n| n <= 0.0));
    lost.map(|w| pieces * w)
}
