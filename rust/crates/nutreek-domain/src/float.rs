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

/// Go's `int(v)` on amd64: what does not fit is the smallest number.
pub fn go_int(v: f64) -> i64 {
    let limit = 2_f64.powi(63);
    if v >= -limit && v < limit {
        v as i64
    } else {
        i64::MIN
    }
}
