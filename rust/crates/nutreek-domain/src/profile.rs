//! R-05 of specs/profile-tdee.md: the form of the profile.

use crate::body::{Sex, bmi, bmr, can_compute_indices, known_activity_factor};
use crate::format::Lang;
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

/// The most a goal can be: kcal, and grams of carbs or of fat (DV-195). Protein has its own message.
const MAX_KCAL: f64 = 20_000.0;
const MAX_GRAMS: f64 = 5_000.0;
const MAX_PROTEIN: f64 = 400.0;

// The fields, one by one: `None` for a wrong one.

fn weight(text: &str) -> Option<f64> {
    within(text, 20.0, 300.0)
}

fn height(text: &str) -> Option<f64> {
    within(text, 100.0, 250.0)
}

fn birth(text: &str, year: i64) -> Option<i64> {
    text.parse().ok().filter(|v| (1900..=year - 5).contains(v))
}

fn activity(code: &str) -> Option<String> {
    known_activity_factor(code).map(|_| code.to_owned())
}

fn goal(text: &str, max: f64) -> Option<f64> {
    non_negative(text).ok().filter(|v| *v <= max)
}

fn within(text: &str, min: f64, max: f64) -> Option<f64> {
    decimal(text).ok().filter(|v| (min..=max).contains(v))
}

/// `Err` is the key of the message for the first field that is wrong. `year` is the current one.
pub fn read(form: &Form, year: i64) -> Result<Profile, &'static str> {
    let weight_kg = optional(form.weight_kg, weight).ok_or("profile.error.weight")?;
    let height_cm = optional(form.height_cm, height).ok_or("profile.error.height")?;
    let birth_year =
        optional(form.birth_year, |t| birth(t, year)).ok_or("profile.error.birth_year")?;
    let sex = optional(form.sex, Sex::parse).ok_or("profile.error.sex")?;
    let activity = optional(form.activity, activity).ok_or("profile.error.activity")?;
    let target = |text, max, error| optional(text, |t| goal(t, max)).ok_or(error);
    let targets = Targets {
        kcal: target(form.kcal, MAX_KCAL, "profile.error.target_kcal")?,
        protein: target(form.protein, f64::MAX, "profile.error.target_protein")?,
        carbs: target(form.carbs, MAX_GRAMS, "profile.error.target_carbs")?,
        fat: target(form.fat, MAX_GRAMS, "profile.error.target_fat")?,
    };
    let water = |t: &str| t.parse().ok().filter(|v| (250..=10_000).contains(v));
    let water_ml = optional(form.water_ml, water).ok_or("profile.error.water")?;
    if let Some(error) = impossible(&targets) {
        return Err(error);
    }
    Ok(Profile {
        weight_kg,
        height_cm,
        birth_year,
        sex,
        activity,
        water_ml,
        targets,
        indices: indices(weight_kg, height_cm, birth_year, sex, year),
    })
}

/// The body and the activity as the setup of a new account changes them: an empty field empties what is
/// saved, a wrong one leaves it (DV-194). `None`, which changes nothing, when no number can be read, as
/// in Go, and neither the sex nor the activity was sent.
pub fn setup_body(form: &Form, saved: Profile, year: i64) -> Option<Profile> {
    let positive = |text| decimal(text).is_ok_and(|v| v > 0.0);
    let read = positive(form.weight_kg)
        || positive(form.height_cm)
        || form.birth_year.parse::<i64>().is_ok();
    if !read && form.sex.is_empty() && form.activity.is_empty() {
        return None;
    }
    let weight_kg = optional(form.weight_kg, weight).unwrap_or(saved.weight_kg);
    let height_cm = optional(form.height_cm, height).unwrap_or(saved.height_cm);
    let birth_year = optional(form.birth_year, |t| birth(t, year)).unwrap_or(saved.birth_year);
    let sex = optional(form.sex, Sex::parse).unwrap_or(saved.sex);
    Some(Profile {
        weight_kg,
        height_cm,
        birth_year,
        sex,
        activity: optional(form.activity, activity).unwrap_or(saved.activity),
        indices: indices(weight_kg, height_cm, birth_year, sex, year),
        water_ml: None,
        targets: saved.targets,
    })
}

/// The same for the targets.
pub fn setup_targets(form: &Form, saved: Targets) -> Option<Targets> {
    let typed = [form.kcal, form.protein, form.carbs, form.fat];
    if typed.iter().all(|t| non_negative(t).is_err()) {
        return None;
    }
    let read = |text, max, saved| optional(text, |t| goal(t, max)).unwrap_or(saved);
    Some(Targets {
        kcal: read(form.kcal, MAX_KCAL, saved.kcal),
        protein: read(form.protein, MAX_PROTEIN, saved.protein),
        carbs: read(form.carbs, MAX_GRAMS, saved.carbs),
        fat: read(form.fat, MAX_GRAMS, saved.fat),
    })
}

/// The body mass index and the metabolic rate at the age reached in `year`, once the body is known. None
/// for a body that Go saved without limits and that makes them infinite: saved, they could not be read
/// again (DV-15).
pub fn indices(
    weight_kg: Option<f64>,
    height_cm: Option<f64>,
    birth_year: Option<i64>,
    sex: Option<Sex>,
    year: i64,
) -> Option<(f64, f64)> {
    if !can_compute_indices(weight_kg, height_cm, birth_year, sex, year) {
        return None;
    }
    let (kg, cm) = weight_kg.zip(height_cm)?;
    let (bmi, bmr) = (bmi(kg, cm), bmr(kg, cm, year - birth_year?, sex));
    (bmi.is_finite() && bmr.is_finite()).then_some((bmi, bmr))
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
    let high = t.protein.is_some_and(|p| p > MAX_PROTEIN);
    high.then_some("profile.error.protein_high")
}

/// A number as the form shows it again: in full, so that saving it untouched changes nothing
/// (DV-61).
pub fn field(lang: Lang, v: f64) -> String {
    // Adding 0 makes -0 a 0.
    let text = (v + 0.0).to_string();
    match lang {
        Lang::It => text.replace('.', ","),
        Lang::En => text,
    }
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
            kcal ["0", "800", "20000"], ["-1", "x", "20000.1"], "target_kcal";
            protein ["0", "400"], ["-1"], "target_protein";
            carbs ["0", "5000"], ["-0,1", "5000.1"], "target_carbs";
            fat ["0", "5000"], ["1e999", "5000.1"], "target_fat";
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
        // As Go may have saved them.
        for (kg, cm) in [(1e308, 180.0), (80.0, 1e-200)] {
            let of = super::indices(Some(kg), Some(cm), Some(1990), Some(Sex::Male), 2026);
            assert_eq!(of, None, "{kg} {cm}");
        }
    }

    /// What the setup of an account does with a field that is empty, wrong or past a limit.
    #[test]
    fn a_wrong_field_of_the_setup_leaves_what_is_saved() {
        let saved = || read(&FULL, 2026).unwrap();
        assert!(setup_body(&Form::default(), saved(), 2026).is_none());
        let wrong = Form {
            weight_kg: "1e308",
            height_cm: "1,80",
            birth_year: "90",
            sex: "Q",
            activity: "nope",
            ..Form::default()
        };
        let got = setup_body(&wrong, saved(), 2026).unwrap();
        assert_eq!(format!("{got:?}"), format!("{:?}", saved()));
        let height = Form {
            height_cm: "170",
            ..Form::default()
        };
        let got = setup_body(&height, saved(), 2026).unwrap();
        assert_eq!((got.weight_kg, got.height_cm), (None, Some(170.0)));
        assert_eq!((got.activity, got.indices), (None, None));

        let goals = |kcal, protein, carbs, fat| {
            let form = Form {
                kcal,
                protein,
                carbs,
                fat,
                ..Form::default()
            };
            setup_targets(&form, saved().targets).map(|t| [t.kcal, t.protein, t.carbs, t.fat])
        };
        assert_eq!(goals("", "", "", ""), None);
        // Nothing that Go can read: it saves nothing, and the empty fields empty nothing.
        assert_eq!(goals("x", "", "-1", ""), None);
        for (weight_kg, birth_year) in [("x", ""), ("0", "1990.5"), ("-1", ""), ("NaN", "x")] {
            let form = Form {
                weight_kg,
                birth_year,
                ..Form::default()
            };
            assert!(setup_body(&form, saved(), 2026).is_none(), "{weight_kg}");
        }
        let kept = [2000.0, 150.0, 200.0, 60.0].map(Some);
        assert_eq!(goals("20001", "401", "5001", "NaN"), Some(kept));
        let mixed = [Some(20_000.0), kept[1], None, kept[3]];
        assert_eq!(goals("20000", "-1", "", "x"), Some(mixed));
    }

    #[test]
    fn a_number_is_shown_in_full() {
        let shown = [80.0, 72.25, -0.0].map(|v| field(Lang::En, v));
        assert_eq!(shown, ["80", "72.25", "0"]);
        let saved = field(Lang::It, 72.25);
        assert_eq!(saved, "72,25");
        let form = Form {
            weight_kg: &saved,
            ..Form::default()
        };
        assert_eq!(read(&form, 2026).unwrap().weight_kg, Some(72.25));
    }
}
