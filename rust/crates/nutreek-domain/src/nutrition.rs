//! R-01 and R-02 of specs/macros.md, and the day's adherence (R-03).

use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Macros {
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
}

impl Macros {
    #[must_use]
    pub fn plus(self, o: Self) -> Self {
        Self {
            kcal: self.kcal + o.kcal,
            protein: self.protein + o.protein,
            carbs: self.carbs + o.carbs,
            fat: self.fat + o.fat,
        }
    }

    #[must_use]
    pub fn scale(self, f: f64) -> Self {
        Self {
            kcal: self.kcal * f,
            protein: self.protein * f,
            carbs: self.carbs * f,
            fat: self.fat * f,
        }
    }

    /// The left fold from zero that every total is.
    pub fn total(parts: impl IntoIterator<Item = Self>) -> Self {
        parts.into_iter().fold(Self::default(), Self::plus)
    }

    /// Zero for zero servings or fewer. Not `total / servings`: the last bit can differ.
    #[must_use]
    pub fn per_serving(self, servings: i64) -> Self {
        if servings <= 0 {
            return Self::default();
        }
        self.scale(1.0 / servings as f64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Gram,
    Milliliter,
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Gram => "g",
            Self::Milliliter => "ml",
        })
    }
}

#[derive(Clone, Debug)]
pub struct Ingredient {
    pub name: String,
    pub unit: Unit,
    pub per_100: Macros,
    pub unit_weight_g: Option<f64>,
}

impl Ingredient {
    /// The weight of a piece, when it is known and above zero.
    pub fn piece_weight(&self) -> Option<f64> {
        self.unit_weight_g.filter(|w| *w > 0.0)
    }

    pub fn macros(&self, grams: f64) -> Macros {
        if grams <= 0.0 {
            return Macros::default();
        }
        self.per_100.scale(grams / 100.0)
    }

    /// A quantity in grams or ml. Pieces of an ingredient without a piece weight count as grams
    /// (quirk of Go, kept).
    pub fn grams(&self, quantity: f64, pieces: bool) -> f64 {
        match self.piece_weight() {
            Some(w) if pieces => quantity * w,
            _ => quantity,
        }
    }
}

/// An ingredient row of a recipe.
#[derive(Clone, Debug)]
pub struct RecipeRow {
    pub ingredient: Ingredient,
    pub quantity: f64,
    pub pieces: bool,
}

impl RecipeRow {
    pub fn grams(&self) -> f64 {
        self.ingredient.grams(self.quantity, self.pieces)
    }
}

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: i64,
    pub name: String,
    pub servings: i64,
    pub rows: Vec<RecipeRow>,
}

impl Recipe {
    pub fn macros(&self) -> Macros {
        Macros::total(self.rows.iter().map(|r| r.ingredient.macros(r.grams())))
    }
}

/// What a meal row holds.
#[derive(Clone, Debug)]
pub enum Food {
    Ingredient(Ingredient),
    Recipe {
        recipe: Recipe,
        /// The variations of this occurrence, in absolute grams: they replace the recipe's rows.
        customizations: Option<Vec<(Ingredient, f64)>>,
    },
    /// Neither: the schema forbids it, the oracle's vectors have it.
    Nothing,
}

#[derive(Clone, Debug)]
pub struct MealItem {
    pub id: i64,
    pub food: Food,
    /// Servings of a recipe; grams, ml or pieces of an ingredient.
    pub quantity: f64,
    pub pieces: bool,
    /// The account's owner does not eat this row: it counts for nothing.
    pub owner_skip: bool,
}

impl MealItem {
    pub fn macros(&self) -> Macros {
        if self.owner_skip {
            return Macros::default();
        }
        match &self.food {
            Food::Ingredient(i) => i.macros(i.grams(self.quantity, self.pieces)),
            Food::Recipe {
                customizations: Some(rows),
                ..
            } => Macros::total(rows.iter().map(|(i, grams)| i.macros(*grams))),
            Food::Recipe { recipe, .. } => recipe
                .macros()
                .per_serving(recipe.servings)
                .scale(self.quantity),
            Food::Nothing => Macros::default(),
        }
    }

    pub fn recipe(&self) -> Option<&Recipe> {
        match &self.food {
            Food::Recipe { recipe, .. } => Some(recipe),
            _ => None,
        }
    }

    pub fn ingredient(&self) -> Option<&Ingredient> {
        match &self.food {
            Food::Ingredient(i) => Some(i),
            _ => None,
        }
    }

    pub fn name(&self) -> &str {
        match &self.food {
            Food::Ingredient(i) => &i.name,
            Food::Recipe { recipe, .. } => &recipe.name,
            Food::Nothing => "",
        }
    }

    pub fn is_customized(&self) -> bool {
        matches!(
            self.food,
            Food::Recipe {
                customizations: Some(_),
                ..
            }
        )
    }

    /// The weight of a row counted in pieces of a known weight.
    pub fn piece_grams(&self) -> Option<f64> {
        let weight = self.ingredient()?.piece_weight()?;
        self.pieces.then_some(self.quantity * weight)
    }

    /// The ingredients of a recipe row and how much of each is eaten; empty for an ingredient.
    pub fn scaled_ingredients(&self) -> Vec<(&Ingredient, f64)> {
        match &self.food {
            Food::Recipe {
                customizations: Some(rows),
                ..
            } => rows.iter().map(|(i, grams)| (i, *grams)).collect(),
            Food::Recipe { recipe, .. } if recipe.servings > 0 => {
                let scale = self.quantity / recipe.servings as f64;
                let rows = recipe.rows.iter();
                rows.map(|r| (&r.ingredient, r.grams() * scale)).collect()
            }
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Meal {
    pub id: i64,
    pub name: String,
    /// "HH:MM", or empty when the meal has none.
    pub start_time: String,
    pub end_time: String,
    /// A meal with no food (a supplement, a medicine).
    pub is_reminder: bool,
    pub note: String,
    pub items: Vec<MealItem>,
    /// What was eaten instead of `items`, when anything was.
    pub cheats: Vec<MealItem>,
}

impl Meal {
    /// As eaten: the cheats alone when there are any, else the items.
    pub fn macros(&self) -> Macros {
        meal_total(if self.cheats.is_empty() {
            &self.items
        } else {
            &self.cheats
        })
    }

    pub fn time_label(&self) -> String {
        if self.start_time.is_empty() || self.end_time.is_empty() {
            return self.start_time.clone();
        }
        format!("{}–{}", self.start_time, self.end_time)
    }
}

pub fn meal_total(items: &[MealItem]) -> Macros {
    Macros::total(items.iter().map(MealItem::macros))
}

pub fn day_total(meals: &[Meal]) -> Macros {
    Macros::total(meals.iter().map(Meal::macros))
}

/// The fold of the day totals, not of the meals: the last bit can differ.
pub fn week_total(days: &[Vec<Meal>; 7]) -> Macros {
    Macros::total(days.iter().map(|d| day_total(d)))
}

/// How far a day went from its plan.
#[derive(Clone, Copy, Debug)]
pub struct Adherence {
    pub has_cheats: bool,
    pub kcal_diff_pct: f64,
    /// 0 to 100; 100 without cheats.
    pub score: f64,
}

pub fn adherence(meals: &[Meal]) -> Adherence {
    if meals.iter().all(|m| m.cheats.is_empty()) {
        return Adherence {
            has_cheats: false,
            kcal_diff_pct: 0.0,
            score: 100.0,
        };
    }
    let planned = Macros::total(meals.iter().map(|m| meal_total(&m.items))).kcal;
    let actual = day_total(meals).kcal;
    let kcal_diff_pct = if planned != 0.0 {
        (actual - planned) / planned * 100.0
    } else if actual == 0.0 {
        0.0
    } else {
        100.0
    };
    let score = 100.0 - kcal_diff_pct.abs();
    Adherence {
        has_cheats: true,
        kcal_diff_pct,
        // Not f64::max, which would turn NaN into 0; Go's math.Max keeps it.
        score: if score < 0.0 { 0.0 } else { score },
    }
}
