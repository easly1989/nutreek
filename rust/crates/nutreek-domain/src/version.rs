//! R-35 of specs/integrations.md: the published versions.

/// `v1.2.3`, with or without a suffix.
fn parse(v: &str) -> Option<[i64; 3]> {
    let numbers = v.strip_prefix('v')?.split(['-', '+']).next()?;
    let mut parts = numbers.split('.').map(|p| p.parse().ok());
    let out = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(out)
}

/// Only the builds of a release follow the published versions.
pub fn is_release(v: &str) -> bool {
    parse(v).is_some()
}

/// `a` is later than `b`: v2.1.0 comes after v2.1.0-rc1.
pub fn is_newer(a: &str, b: &str) -> bool {
    let (Some(x), Some(y)) = (parse(a), parse(b)) else {
        return false;
    };
    let final_version = |v: &str| !v.split('+').next().is_some_and(|v| v.contains('-'));
    (x, final_version(a)) > (y, final_version(b))
}
