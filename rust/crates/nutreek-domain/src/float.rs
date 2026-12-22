//! Go's `math.Max` and `math.Min`. Unlike `f64::max` and `f64::min` they keep a NaN.

pub(crate) fn go_max(a: f64, b: f64) -> f64 {
    if a == f64::INFINITY || b == f64::INFINITY {
        f64::INFINITY
    } else if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        // Of the two zeros, the positive one.
        if a.total_cmp(&b).is_gt() { a } else { b }
    }
}

pub(crate) fn go_min(a: f64, b: f64) -> f64 {
    -go_max(-a, -b)
}
