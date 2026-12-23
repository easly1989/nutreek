//! Numbers typed by users or written in files (specs/formats.md, section 4).

/// Why a number is refused: the forms name the reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberError {
    Empty,
    NotANumber,
    Negative,
}

/// Go's `ParseFloat`, without hexadecimal numbers and underscores (DV-22): "NaN" and "Inf" are read, "-NaN" is not, a finite
/// text too large for an `f64` is an error.
pub(crate) fn parse_float(s: &str) -> Option<f64> {
    let v: f64 = s.parse().ok()?;
    let signed_nan = v.is_nan() && s.starts_with(['+', '-']);
    let too_large = v.is_infinite() && s.contains(|c: char| c.is_ascii_digit());
    (!signed_nan && !too_large).then_some(v)
}

/// A finite number with a comma or a dot (DV-15: no NaN, no infinity). There are no thousands:
/// "1.234" is 1.234 and "1,234.5" is refused. Spaces are refused too: trim where Go does.
pub fn decimal(text: &str) -> Result<f64, NumberError> {
    if text.is_empty() {
        return Err(NumberError::Empty);
    }
    parse_float(&text.replace(',', "."))
        .filter(|v| v.is_finite())
        .ok_or(NumberError::NotANumber)
}

/// `decimal`, 0 or more.
pub fn non_negative(text: &str) -> Result<f64, NumberError> {
    let v = decimal(text)?;
    if v < 0.0 {
        return Err(NumberError::Negative);
    }
    Ok(v)
}

/// How much of a recipe row or of a meal item: grams, millilitres, pieces or servings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantity(f64);

impl Quantity {
    /// Above it, it is a typo.
    const MAX: f64 = 100_000.0;

    pub fn new(v: f64) -> Option<Self> {
        (v > 0.0 && v <= Self::MAX).then_some(Self(v))
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::new(decimal(text.trim()).ok()?)
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers() {
        assert_eq!(non_negative("1,5"), Ok(1.5));
        assert_eq!(non_negative("-0"), Ok(0.0));
        assert_eq!(non_negative("-1"), Err(NumberError::Negative));
        assert_eq!(non_negative(""), Err(NumberError::Empty));
        for text in [
            "NaN",
            "inf",
            "-Infinity",
            "1e400",
            "1,234.5",
            " 1",
            "0x1p4",
            "1_000",
        ] {
            assert_eq!(decimal(text), Err(NumberError::NotANumber), "{text}");
        }
        assert_eq!(Quantity::parse(" 100000 ").map(Quantity::get), Some(1e5));
        for text in ["0", "-1", "100000,1", "", "NaN"] {
            assert_eq!(Quantity::parse(text), None, "{text}");
        }
    }
}
