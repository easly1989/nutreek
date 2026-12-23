//! Go's `math/rand` generator, version 1 (specs/planner-adherence.md, R-12). Only for results that
//! must equal the Go app's: it is predictable, never use it for a secret.

use crate::go_rand_table::COOKED;

const LEN: usize = COOKED.len();
const TAP: usize = 273;
const INT32_MAX: i64 = i32::MAX as i64;

/// `rand.New(rand.NewSource(seed))`.
pub struct GoRand {
    tap: usize,
    feed: usize,
    vec: [i64; LEN],
}

impl GoRand {
    pub fn new(seed: i64) -> Self {
        let mut x = seed.rem_euclid(INT32_MAX);
        if x == 0 {
            x = 89_482_311;
        }
        // x[n+1] = 48271 * x[n] mod (2^31 - 1)
        let mut next = || {
            x = x * 48_271 % INT32_MAX;
            x
        };
        for _ in 0..20 {
            next();
        }
        Self {
            tap: 0,
            feed: LEN - TAP,
            vec: COOKED.map(|cooked| (next() << 40) ^ (next() << 20) ^ next() ^ cooked),
        }
    }

    fn int31(&mut self) -> i32 {
        self.tap = self.tap.checked_sub(1).unwrap_or(LEN - 1);
        self.feed = self.feed.checked_sub(1).unwrap_or(LEN - 1);
        let x = self.vec[self.feed].wrapping_add(self.vec[self.tap]);
        self.vec[self.feed] = x;
        // The upper 31 of the lower 63 bits.
        ((x & i64::MAX) >> 32) as i32
    }

    /// A number in `0..n`. `n` is at least 1.
    fn int31n(&mut self, n: i32) -> i32 {
        if n & (n - 1) == 0 {
            return self.int31() & (n - 1);
        }
        let max = (INT32_MAX - (1 << 31) % i64::from(n)) as i32;
        loop {
            let v = self.int31();
            if v <= max {
                return v % n;
            }
        }
    }

    /// `rng.Perm(n)`: the numbers `0..n` shuffled. Also one element consumes a number.
    pub fn perm(&mut self, n: u16) -> Vec<usize> {
        let mut m = Vec::with_capacity(n.into());
        for i in 0..n {
            let j = self.int31n(i32::from(i) + 1) as usize;
            m.push(usize::from(i));
            m.swap(usize::from(i), j);
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::GoRand;

    /// Longer than the planner's vectors. Made with Go 1.27.5; seed 5885 is the first where a draw
    /// is refused.
    #[test]
    fn long_permutations() {
        for (seed, want) in [
            (1, 13_081_585_650_116_246_270),
            (-1, 12_621_986_390_476_338_966),
            (i64::MIN, 17_950_392_920_639_859_228),
            (1_767_571_200, 3_205_180_544_877_045_648),
            (5885, 8_945_111_430_383_310_672),
        ] {
            let sum = |h: u64, v: &usize| h.wrapping_mul(31).wrapping_add(*v as u64);
            assert_eq!(GoRand::new(seed).perm(1000).iter().fold(0, sum), want);
        }
    }
}
