//! R-05 to R-07 of specs/profile-tdee.md: body indices.

use crate::float::go_max;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sex {
    Male,
    Female,
}

impl Sex {
    /// As it is stored.
    pub fn code(self) -> &'static str {
        match self {
            Self::Male => "M",
            Self::Female => "F",
        }
    }

    /// `None` for a stored value that is neither: the formulas then have their own answer.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "M" => Some(Self::Male),
            "F" => Some(Self::Female),
            _ => None,
        }
    }
}

pub fn bmi(weight_kg: f64, height_cm: f64) -> f64 {
    let hm = height_cm / 100.0;
    weight_kg / (hm * hm)
}

/// The key of the category's name. NaN is "obese" (quirk of Go, kept).
pub fn bmi_category(bmi: f64) -> &'static str {
    if bmi < 18.5 {
        "underweight"
    } else if bmi < 25.0 {
        "normal"
    } else if bmi < 30.0 {
        "overweight"
    } else {
        "obese"
    }
}

/// Mifflin-St Jeor. An unknown sex counts as female, as in Go.
pub fn bmr(weight_kg: f64, height_cm: f64, age: i64, sex: Option<Sex>) -> f64 {
    let base = 10.0 * weight_kg + 6.25 * height_cm - 5.0 * age as f64;
    if sex == Some(Sex::Male) {
        base + 5.0
    } else {
        base - 161.0
    }
}

/// `None` for a code that is not a level.
pub fn known_activity_factor(code: &str) -> Option<f64> {
    match code {
        "sedentary" => Some(1.2),
        "light" => Some(1.375),
        "moderate" => Some(1.55),
        "active" => Some(1.725),
        "athlete" => Some(1.9),
        _ => None,
    }
}

/// Sedentary without a level, on every page (DV-56).
pub fn activity_factor(code: &str) -> f64 {
    known_activity_factor(code).unwrap_or(1.2)
}

pub fn tdee(bmr: f64, factor: f64) -> f64 {
    bmr * factor
}

/// The weight protein goals are dosed on: with obesity, the adjusted weight.
pub fn protein_weight(weight_kg: f64, height_cm: f64, sex: Option<Sex>) -> f64 {
    let Some(sex) = sex else { return weight_kg };
    if height_cm <= 0.0 || bmi(weight_kg, height_cm) < 30.0 {
        return weight_kg;
    }
    let mut ideal = match sex {
        Sex::Male => 50.0,
        Sex::Female => 45.5,
    };
    ideal += 0.91 * go_max(0.0, height_cm - 152.4);
    ideal + 0.25 * (weight_kg - ideal)
}

/// All the data is there and plausible. `year` is the current one.
pub fn can_compute_indices(
    weight_kg: Option<f64>,
    height_cm: Option<f64>,
    birth_year: Option<i64>,
    sex: Option<Sex>,
    year: i64,
) -> bool {
    let (Some(weight), Some(height), Some(born), Some(_)) = (weight_kg, height_cm, birth_year, sex)
    else {
        return false;
    };
    let missing = weight <= 0.0 || height <= 0.0 || born <= 0;
    !missing && (5..=130).contains(&year.saturating_sub(born))
}

/// A weight of the diary, typed or sent to the API: what the table takes (DV-63).
pub fn is_weight(kg: f64) -> bool {
    kg > 0.0 && kg < 500.0
}

#[test]
fn one_default_activity_level() {
    assert_eq!(activity_factor(""), 1.2);
    assert_eq!(activity_factor("light"), 1.375);
}
