//! R-04 of specs/planner-adherence.md: what to eat in place of an ingredient.

use crate::nutrition::{Ingredient, Macros, Unit};

#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub ingredient: &'a Ingredient,
    /// The user keeps it in the same category as the current ingredient.
    pub same_category: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Replacement<'a> {
    pub candidate: Candidate<'a>,
    /// The row with this ingredient at the same weight.
    pub macros: Macros,
    /// `macros` minus the current row's.
    pub diff: Macros,
    pub distance: f64,
}

/// The quantity and unit of a row after its ingredient is replaced: the same weight, never pieces.
pub fn quantity(quantity: f64, unit: &str, old: Option<&Ingredient>) -> (f64, Unit) {
    let grams = old.map_or(quantity, |old| old.grams(quantity, unit == "pz"));
    let ml = unit == "ml";
    (grams, if ml { Unit::Milliliter } else { Unit::Gram })
}

/// The candidates in the order to suggest them for a row of `grams` with the macros `current`:
/// same category, then nearest, then by name in byte order. A `limit` of 0 is none.
pub fn rank<'a>(
    current: Macros,
    grams: f64,
    current_id: i64,
    candidates: impl IntoIterator<Item = Candidate<'a>>,
    limit: usize,
) -> Vec<Replacement<'a>> {
    let others = candidates.into_iter();
    let others = others.filter(|c| c.ingredient.id != current_id);
    let mut out: Vec<_> = others
        .map(|candidate| {
            let macros = candidate.ingredient.macros(grams);
            let diff = macros.minus(current);
            Replacement {
                candidate,
                macros,
                diff,
                distance: diff.kcal.abs()
                    + 4.0 * diff.protein.abs()
                    + 4.0 * diff.carbs.abs()
                    + 9.0 * diff.fat.abs(),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        let (x, y) = (&a.candidate, &b.candidate);
        let category = y.same_category.cmp(&x.same_category);
        category
            .then(a.distance.total_cmp(&b.distance))
            .then_with(|| x.ingredient.name.cmp(&y.ingredient.name))
    });
    if limit > 0 {
        out.truncate(limit);
    }
    out
}
