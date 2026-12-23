//! R-18 and R-19 of specs/household.md: the owner's plan scaled to another person.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::float::{go_max, go_min};
use crate::nutrition::{Food, Macros, Meal, MealItem, meal_total};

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
