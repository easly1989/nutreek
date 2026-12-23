//! R-18 and R-19 of specs/household.md: the owner's plan scaled to another person.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::float::{go_max, go_min};
use crate::nutrition::{Food, Macros, Meal, MealItem, meal_total};
use crate::text::required;

/// A person's goal over the owner's; 1 when either is not known.
pub fn ratio(person: f64, base: f64) -> f64 {
    if person <= 0.0 || base <= 0.0 {
        return 1.0;
    }
    person / base
}

/// The rounding step of a row's quantity.
pub fn step(item: &MealItem) -> f64 {
    match item.food {
        Food::Recipe { .. } => 0.25,
        _ if item.pieces => 0.5,
        _ => 5.0,
    }
}

/// The nearest multiple of `step`, at least one step for a quantity above zero.
pub fn round_to(q: f64, step: f64) -> f64 {
    if q <= 0.0 || step <= 0.0 {
        return 0.0;
    }
    go_max((q / step).round(), 1.0) * step
}

#[derive(Clone, Debug)]
pub struct Person {
    pub ratio: f64,
    /// Set by hand, by meal row, in the row's unit; 0 is not eaten.
    pub quantities: HashMap<i64, f64>,
    /// The meals the person does not eat.
    pub skipped: HashSet<i64>,
}

impl Person {
    /// What the person eats of a row of `meal`, in the row's unit.
    pub fn quantity(&self, meal: i64, item: &MealItem) -> f64 {
        if self.skipped.contains(&meal) {
            return 0.0;
        }
        let by_hand = self.quantities.get(&item.id);
        by_hand.copied().unwrap_or_else(|| self.auto(item))
    }

    /// The quantity without one set by hand: rounded, and never above the exact share.
    pub fn auto(&self, item: &MealItem) -> f64 {
        if self.ratio == 1.0 {
            return item.quantity;
        }
        go_min(
            round_to(item.quantity * self.ratio, step(item)),
            item.quantity * go_max(self.ratio, 1.0),
        )
    }

    /// The person's quantity over the owner's.
    pub fn factor(&self, meal: i64, item: &MealItem) -> f64 {
        if item.quantity <= 0.0 {
            return 0.0;
        }
        self.quantity(meal, item) / item.quantity
    }

    /// The row the owner leaves out still counts for the others.
    pub fn item_macros(&self, meal: i64, item: &MealItem) -> Macros {
        item.macros_eaten().scale(self.factor(meal, item))
    }

    /// Cheats have no quantity per person: they scale by the ratio.
    pub fn meal_macros(&self, meal: &Meal) -> Macros {
        if meal.is_reminder || self.skipped.contains(&meal.id) {
            return Macros::default();
        }
        if !meal.cheats.is_empty() {
            return meal_total(&meal.cheats).scale(self.ratio);
        }
        Macros::total(meal.items.iter().map(|i| self.item_macros(meal.id, i)))
    }

    pub fn day_macros(&self, meals: &[Meal]) -> Macros {
        Macros::total(meals.iter().map(|m| self.meal_macros(m)))
    }

    /// Adds to `into` the grams or ml of each ingredient the meals need. A meal with cheats is
    /// already eaten.
    pub fn needs(&self, meals: &[Meal], into: &mut BTreeMap<i64, f64>) {
        let to_cook = |m: &&Meal| m.cheats.is_empty() && !m.is_reminder;
        for meal in meals.iter().filter(to_cook) {
            for item in &meal.items {
                let q = self.quantity(meal.id, item);
                if q <= 0.0 {
                    continue;
                }
                match &item.food {
                    Food::Ingredient(i) => {
                        *into.entry(i.id).or_default() += i.grams(q, item.pieces);
                    }
                    Food::Recipe { recipe, .. } if recipe.servings > 0 => {
                        let scale = q / recipe.servings as f64;
                        for row in &recipe.rows {
                            *into.entry(row.ingredient.id).or_default() += row.grams() * scale;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// The people of a household, besides the owner.
pub const MAX_PEOPLE: usize = 6;

/// The trimmed name of a person that can be saved with this goal.
pub fn person_name(name: &str, target_kcal: f64) -> Option<&str> {
    required(name, 60).filter(|_| (500.0..=6000.0).contains(&target_kcal))
}

/// A quantity typed for a person: `None` when it says no more than the automatic one, which the
/// form shows with two decimals. 0 is not eaten.
pub fn by_hand(typed: f64, auto: f64) -> Option<f64> {
    (typed != round_to(auto, 0.01)).then_some(typed)
}

/// What the owner's part of the form changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OwnerChange {
    Nothing,
    /// Not eaten any more: the quantity stays, for the others to scale from.
    Skip,
    /// The quantity and the unit typed are saved, and the row is eaten unless `skip`.
    Save {
        quantity: f64,
        skip: bool,
    },
}

/// `typed` is `None` for an empty field, `skip` the switch "does not eat it".
pub fn owner_change(
    item: &MealItem,
    typed: Option<f64>,
    skip: bool,
    new_unit: bool,
) -> OwnerChange {
    if typed.is_none() && !skip {
        return OwnerChange::Nothing;
    }
    let quantity = typed.unwrap_or(item.quantity);
    let skip = skip || quantity == 0.0;
    // The form shows two decimals: what rounds to them is not a change.
    let moved = (quantity - item.quantity).abs() >= 0.005;
    if quantity > 0.0 && (moved || new_unit) {
        OwnerChange::Save { quantity, skip }
    } else if skip {
        // A row of 0 is shown as 0 already.
        if item.owner_skip || item.quantity < 0.005 {
            OwnerChange::Nothing
        } else {
            OwnerChange::Skip
        }
    } else if item.owner_skip {
        OwnerChange::Save { quantity, skip }
    } else {
        OwnerChange::Nothing
    }
}

/// The bar of a person's day or meal: how full it is in percent, and whether the day is over the
/// goal by more than 5%.
pub fn bar(kcal: f64, target: f64) -> (i64, bool) {
    if target <= 0.0 {
        return (0, false);
    }
    let pct = ((kcal * 100.0 / target) as i64).min(100);
    (pct, kcal > target * 1.05)
}
