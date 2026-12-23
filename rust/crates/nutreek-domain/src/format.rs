//! Numbers as the page writes them (specs/formats.md, section 1). The shortest decimal, with a dot,
//! is `to_string`; Go's `%.nf` is `{:.n}`.

/// A language of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    It,
    En,
}

impl Lang {
    /// In the order of the language picker.
    pub const ALL: [Self; 2] = [Self::It, Self::En];

    /// The language with this code, as in the database and in the language cookie.
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    /// The name in the language itself.
    pub fn name(self) -> &'static str {
        match self {
            Self::It => "Italiano",
            Self::En => "English",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::It => "it",
            Self::En => "en",
        }
    }

    /// Thousands and decimal separators.
    fn separators(self) -> (char, &'static str) {
        match self {
            Self::It => ('.', ","),
            Self::En => (',', "."),
        }
    }

    /// A whole number with its thousands grouped; halves go away from zero.
    pub fn num(self, v: f64) -> String {
        let n = v.round() as i64;
        let digits = n.unsigned_abs().to_string();
        let mut out = String::from(if n < 0 { "-" } else { "" });
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(self.separators().0);
            }
            out.push(c);
        }
        out
    }

    /// At most `digits` decimals of the exact binary value, ties to even, no grouping and no
    /// trailing zeros.
    pub fn dec(self, v: f64, digits: usize) -> String {
        let s = format!("{v:.digits$}");
        if !s.contains('.') {
            return s;
        }
        let s = s.trim_end_matches('0').trim_end_matches('.');
        s.replacen('.', self.separators().1, 1)
    }

    /// A difference: "+17", "−1,5" with a real minus sign, "±0" when it rounds to zero.
    pub fn delta(self, v: f64, digits: i32) -> String {
        if rounds_to_zero(v, digits) {
            return "±0".to_owned();
        }
        let sign = if v > 0.0 { '+' } else { '\u{2212}' };
        format!(
            "{sign}{}",
            self.dec(v.abs(), digits.unsigned_abs() as usize)
        )
    }

    /// A price in cents: "1,09 €" and "€1.09"; a currency without a symbol is written with its code.
    pub fn money(self, cents: i64, currency: &str) -> String {
        let sign = if cents < 0 { "-" } else { "" };
        let cents = cents.unsigned_abs();
        let whole = self.num((cents / 100) as f64);
        let amount = format!("{whole}{}{:02}", self.separators().1, cents % 100);
        let symbol = match currency {
            "EUR" => "€",
            "USD" => "$",
            "GBP" => "£",
            code => code,
        };
        match self {
            Self::It => format!("{sign}{amount} {symbol}"),
            Self::En if symbol == currency => format!("{sign}{symbol} {amount}"),
            Self::En => format!("{sign}{symbol}{amount}"),
        }
    }

    pub fn liters(self, ml: i64) -> String {
        self.dec(ml as f64 / 1000.0, 2) + " l"
    }
}

fn rounds_to_zero(v: f64, digits: i32) -> bool {
    v.abs() < 0.5 / 10f64.powi(digits)
}

/// How a difference reads: "good", "bad" or "even". More is good when `good_up` (protein), bad
/// otherwise (energy, carbs, fat).
pub fn delta_tone(v: f64, good_up: bool, digits: i32) -> &'static str {
    if rounds_to_zero(v, digits) {
        "even"
    } else if (v > 0.0) == good_up {
        "good"
    } else {
        "bad"
    }
}

/// The `stroke-dasharray` of the kcal ring, a circle of radius 44. Always a dot: it is SVG.
pub fn ring_dash(pct: f64) -> String {
    const C: f64 = 276.4601535159018; // 2 * pi * 44, rounded once as Go does
    let pct = pct.clamp(0.0, 100.0);
    format!("{:.1} {C:.1}", pct / 100.0 * C)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of specs/formats.md, run on the oracle.
    #[test]
    fn italian_numbers() {
        for (v, dec1, dec2, num) in [
            (0.125, "0,1", "0,12", "0"),
            (0.25, "0,2", "0,25", "0"),
            (0.375, "0,4", "0,38", "0"),
            (0.05, "0,1", "0,05", "0"),
            (1.005, "1", "1", "1"),
            (2.5, "2,5", "2,5", "3"),
            (1234.5, "1234,5", "1234,5", "1.235"),
            (1234567.891, "1234567,9", "1234567,89", "1.234.568"),
            (-0.04, "-0", "-0,04", "0"),
        ] {
            assert_eq!(Lang::It.dec(v, 1), dec1, "dec 1 of {v}");
            assert_eq!(Lang::It.dec(v, 2), dec2, "dec 2 of {v}");
            assert_eq!(Lang::It.num(v), num, "num of {v}");
        }
        assert_eq!(Lang::En.num(-1234.5), "-1,235");
        assert_eq!(Lang::En.dec(1.5, 2), "1.5");
        // printf's %.0f, used for percentages: ties to even, unlike num.
        assert_eq!(format!("{:.0} {:.0}", 2.5, 3.5), "2 4");
    }
}
