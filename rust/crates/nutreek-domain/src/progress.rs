//! The day's targets: the kcal and macro bars (R-08b) and water (R-39).

use crate::nutrition::Macros;

/// The daily goals of the profile; `None` is not set.
#[derive(Clone, Copy, Debug, Default)]
pub struct Targets {
    pub kcal: Option<f64>,
    pub protein: Option<f64>,
    pub carbs: Option<f64>,
    pub fat: Option<f64>,
}

impl Targets {
    /// The kcal goal raised by the day's workouts. The other goals do not move.
    #[must_use]
    pub fn raised_by(mut self, workout_kcal: f64) -> Self {
        if workout_kcal > 0.0 {
            self.kcal = self.kcal.map(|k| k + workout_kcal);
        }
        self
    }
}

/// One bar. Without a target it only carries the actual value.
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub actual: f64,
    pub target: f64,
    /// Percent of the target, above 100 when over it.
    pub raw: f64,
}

impl Bar {
    fn new(actual: f64, target: Option<f64>) -> Self {
        let target = target.unwrap_or(0.0);
        if target <= 0.0 {
            return Self {
                actual,
                target: 0.0,
                raw: 0.0,
            };
        }
        Self {
            actual,
            target,
            raw: (actual / target) * 100.0,
        }
    }

    pub fn overflow(&self) -> bool {
        self.raw > 100.0
    }

    /// The bar's width. Not f64::min, which would turn NaN into 100.
    pub fn pct(&self) -> f64 {
        if self.overflow() { 100.0 } else { self.raw }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub kcal: Bar,
    pub protein: Bar,
    pub carbs: Bar,
    pub fat: Bar,
}

impl Progress {
    /// `None` when no goal is set.
    pub fn new(actual: Macros, t: Targets) -> Option<Self> {
        if [t.kcal, t.protein, t.carbs, t.fat]
            .iter()
            .all(|v| v.unwrap_or(0.0) == 0.0)
        {
            return None;
        }
        Some(Self {
            kcal: Bar::new(actual.kcal, t.kcal),
            protein: Bar::new(actual.protein, t.protein),
            carbs: Bar::new(actual.carbs, t.carbs),
            fat: Bar::new(actual.fat, t.fat),
        })
    }

    pub fn any_exceeds(&self) -> bool {
        [self.kcal, self.protein, self.carbs, self.fat]
            .iter()
            .any(Bar::overflow)
    }
}

/// The water goal of a profile that has none.
pub const DEFAULT_WATER_TARGET_ML: i64 = 2000;

/// Water drunk in a day against the goal.
#[derive(Clone, Copy, Debug)]
pub struct Water {
    pub ml: i64,
    pub target_ml: i64,
}

impl Water {
    pub fn new(ml: i64, profile_target_ml: i64) -> Self {
        let target_ml = if profile_target_ml > 0 {
            profile_target_ml
        } else {
            DEFAULT_WATER_TARGET_ML
        };
        Self { ml, target_ml }
    }

    pub fn reached(&self) -> bool {
        self.ml >= self.target_ml
    }

    pub fn pct(&self) -> i64 {
        (self.ml.saturating_mul(100) / self.target_ml).min(100)
    }
}

/// Water typed in the diary, in one go. The API takes larger amounts: any in Go, up to 100,000 here.
pub fn is_water(ml: i64) -> bool {
    (1..=3000).contains(&ml)
}
