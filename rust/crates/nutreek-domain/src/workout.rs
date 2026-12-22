//! R-38 of specs/macros.md.

/// The body weight the kcal per hour of the built-in activities are meant for.
const REFERENCE_WEIGHT_KG: f64 = 70.0;

/// The kcal burned by `minutes` of an activity, to one decimal. Weight 0 is unknown: the figure
/// of the list as it is.
pub fn workout_kcal(kcal_per_hour: f64, minutes: i64, weight_kg: f64) -> f64 {
    let mut per_hour = kcal_per_hour;
    if weight_kg > 0.0 {
        per_hour *= weight_kg / REFERENCE_WEIGHT_KG;
    }
    (per_hour / 60.0 * minutes as f64 * 10.0).round() / 10.0
}
