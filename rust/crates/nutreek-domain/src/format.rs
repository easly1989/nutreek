//! Numbers as the page writes them (specs/formats.md, section 1).

/// A language of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    It,
    En,
}

impl Lang {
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

    pub fn liters(self, ml: i64) -> String {
        self.dec(ml as f64 / 1000.0, 2) + " l"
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
