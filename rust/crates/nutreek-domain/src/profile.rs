//! R-05 of specs/profile-tdee.md: the form of the profile.

use crate::body::{Sex, bmi, bmr, can_compute_indices, known_activity_factor};
use crate::number::{decimal, non_negative};
use crate::progress::Targets;

/// The fields as typed, trimmed. All of them may be empty.
#[derive(Clone, Copy, Debug, Default)]
pub struct Form<'a> {
    pub weight_kg: &'a str,
    pub height_cm: &'a str,
    pub birth_year: &'a str,
    pub sex: &'a str,
    pub activity: &'a str,
    pub water_ml: &'a str,
    pub kcal: &'a str,
    pub protein: &'a str,
    pub carbs: &'a str,
    pub fat: &'a str,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub weight_kg: Option<f64>,
    pub height_cm: Option<f64>,
    pub birth_year: Option<i64>,
    pub sex: Option<Sex>,
    pub activity: Option<String>,
    /// `None` keeps the goal there is.
    pub water_ml: Option<i64>,
    pub targets: Targets,
    /// The body mass index and the metabolic rate, once the body is known.
    pub indices: Option<(f64, f64)>,
}

/// `Err` is the key of the message for the first field that is wrong. `year` is the current one.
pub fn read(form: &Form, year: i64) -> Result<Profile, &'static str> {
    let number = |text: &str, min: f64, max: f64, error| {
        let read = |t: &str| decimal(t).ok().filter(|v| (min..=max).contains(v));
        optional(text, read).ok_or(error)
    };
    let whole = |text: &str, min: i64, max: i64, error| {
        let read = |t: &str| t.parse().ok().filter(|v| (min..=max).contains(v));
        optional(text, read).ok_or(error)
    };
    let target = |text, error| optional(text, |t| non_negative(t).ok()).ok_or(error);

    let weight_kg = number(form.weight_kg, 20.0, 300.0, "profile.error.weight")?;
    let height_cm = number(form.height_cm, 100.0, 250.0, "profile.error.height")?;
    let birth_year = whole(form.birth_year, 1900, year - 5, "profile.error.birth_year")?;
    let sex = optional(form.sex, Sex::parse).ok_or("profile.error.sex")?;
    let known = |code: &str| known_activity_factor(code).map(|_| code.to_owned());
    let activity = optional(form.activity, known).ok_or("profile.error.activity")?;
    let targets = Targets {
        kcal: target(form.kcal, "profile.error.target_kcal")?,
        protein: target(form.protein, "profile.error.target_protein")?,
        carbs: target(form.carbs, "profile.error.target_carbs")?,
        fat: target(form.fat, "profile.error.target_fat")?,
    };
    let water_ml = whole(form.water_ml, 250, 10_000, "profile.error.water")?;
    if let Some(error) = impossible(&targets) {
        return Err(error);
    }
    let body = weight_kg.zip(height_cm).zip(birth_year);
    let body = body.filter(|_| can_compute_indices(weight_kg, height_cm, birth_year, sex, year));
    let indices = body.map(|((kg, cm), born)| (bmi(kg, cm), bmr(kg, cm, year - born, sex)));
    Ok(Profile {
        weight_kg,
        height_cm,
        birth_year,
        sex,
        activity,
        water_ml,
        targets,
        indices,
    })
}

/// `Some(None)` for an empty text, `None` for a wrong one.
fn optional<T>(text: &str, read: impl Fn(&str) -> Option<T>) -> Option<Option<T>> {
    if text.is_empty() {
        return Some(None);
    }
    read(text).map(Some)
}

/// Goals that no food can meet together.
fn impossible(t: &Targets) -> Option<&'static str> {
    if let Some(kcal) = t.kcal.filter(|k| *k > 0.0) {
        if kcal < 800.0 {
            return Some("profile.error.kcal_low");
        }
        if t.protein.is_some_and(|p| p * 4.0 > kcal) {
            return Some("profile.error.protein_over");
        }
        if t.fat.is_some_and(|f| f * 9.0 > kcal) {
            return Some("profile.error.fat_over");
        }
        if let (Some(p), Some(c), Some(f)) = (t.protein, t.carbs, t.fat)
            && p * 4.0 + c * 4.0 + f * 9.0 > kcal * 1.10
        {
            return Some("profile.error.macro_sum");
        }
    }
    let high = t.protein.is_some_and(|p| p > 400.0);
    high.then_some("profile.error.protein_high")
}

/// A number as the form shows it again: whole, or with one decimal.
pub fn field(v: f64) -> String {
    if v.fract() == 0.0 {
        return format!("{}", v as i64);
    }
    format!("{v:.1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Form = Form {
        weight_kg: "80,5",
        height_cm: "180",
        birth_year: "1990",
        sex: "M",
        activity: "light",
        water_ml: "",
        kcal: "2000",
        protein: "150",
        carbs: "200",
        fat: "60",
    };

    /// The limits of internal/app/profile_handlers.go.
    #[test]
    fn every_limit() {
        let check = |form: Form| read(&form, 2026).err();
        assert_eq!((check(FULL), check(Form::default())), (None, None));
        macro_rules! cases {
            ($($field:ident $good:expr, $bad:expr, $error:expr;)*) => {$(
                for value in $good {
                    assert_eq!(check(Form { $field: value, ..Form::default() }), None, "{value}");
                }
                for value in $bad {
                    let error = concat!("profile.error.", $error);
                    let got = check(Form { $field: value, ..Form::default() });
                    assert_eq!(got, Some(error), "{} {value}", stringify!($field));
                }
            )*};
        }
        cases! {
            weight_kg ["20", "300", "20,5"], ["19.9", "300.1", "0", "-1", "x", "NaN"], "weight";
            height_cm ["100", "250"], ["99.9", "250.1", "inf"], "height";
            birth_year ["1900", "2021"], ["1899", "2022", "1990.5"], "birth_year";
            sex ["F"], ["m", "X"], "sex";
            activity ["athlete"], ["Light", "none"], "activity";
            kcal ["0", "800"], ["-1", "x"], "target_kcal";
            protein ["0", "400"], ["-1"], "target_protein";
            carbs ["0"], ["-0,1"], "target_carbs";
            fat ["0"], ["1e999"], "target_fat";
            water_ml ["250", "10000"], ["249", "10001", "1.5"], "water";
        }
        let with = |kcal, protein, carbs, fat| {
            let form = Form {
                kcal,
                protein,
                carbs,
                fat,
                ..Form::default()
            };
            check(form).map(|e| e.trim_start_matches("profile.error."))
        };
        assert_eq!(with("799.9", "", "", ""), Some("kcal_low"));
        assert_eq!(with("1000", "250", "", ""), None);
        assert_eq!(with("1000", "250.1", "", ""), Some("protein_over"));
        assert_eq!(with("900", "", "", "100"), None);
        assert_eq!(with("900", "", "", "100.1"), Some("fat_over"));
        assert_eq!(with("1000", "100", "100", "33"), None);
        assert_eq!(with("1000", "100", "100", "34"), Some("macro_sum"));
        assert_eq!(with("1000", "100", "", "34"), None);
        assert_eq!(with("", "400.1", "", ""), Some("protein_high"));
        assert_eq!(with("0", "400.1", "", ""), Some("protein_high"));
        // The fields are read in the order of the page.
        assert_eq!(
            check(Form {
                weight_kg: "x",
                sex: "x",
                ..FULL
            }),
            Some("profile.error.weight")
        );
    }

    #[test]
    fn indices_need_the_whole_body() {
        let indices = |form: Form| read(&form, 2026).unwrap().indices;
        assert_eq!(indices(FULL), Some((bmi(80.5, 180.0), 1755.0)));
        assert_eq!(indices(Form { sex: "", ..FULL }), None);
        assert_eq!(
            (field(80.0), field(80.25), field(-0.0)),
            ("80".into(), "80.2".into(), "0".into())
        );
    }
}
