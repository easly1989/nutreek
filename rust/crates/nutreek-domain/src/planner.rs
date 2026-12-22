//! R-12 of specs/planner-adherence.md: the plan generator.

use crate::go_rand::GoRand;
use crate::nutrition::Macros;

#[derive(Clone, Debug)]
pub struct Variation {
    pub id: i64,
    pub macros: Macros,
}

/// A meal to fill, with the variations it can be filled with.
#[derive(Clone, Debug)]
pub struct Slot {
    pub name: String,
    pub variations: Vec<Variation>,
}

#[derive(Clone, Copy, Debug)]
pub struct Selection<'a> {
    pub slot: &'a str,
    pub variation: &'a Variation,
}

/// One day after the other, day `d` with seed `seed + d`.
pub fn generate<'a>(days: &[&'a [Slot]], target: Macros, seed: i64) -> Vec<Vec<Selection<'a>>> {
    let days = days.iter().zip(0..);
    days.map(|(slots, d)| generate_day(slots, target, seed.wrapping_add(d)))
        .collect()
}

/// One variation for each slot that has any: the nearest to an equal share of what is left of the
/// target. The random order only decides between equal scores.
pub fn generate_day(slots: &[Slot], target: Macros, seed: i64) -> Vec<Selection<'_>> {
    let mut rng = GoRand::new(seed);
    let usable = slots.iter().filter(|s| !s.variations.is_empty());
    let mut left = usable.clone().count();
    let mut remaining = target;
    let mut out = Vec::with_capacity(left);
    for slot in usable {
        let share = remaining.each(|v| v / left as f64);
        // A plan has a handful of variations: past 65535 the rest is not considered.
        let order = rng.perm(slot.variations.len().try_into().unwrap_or(u16::MAX));
        let mut best = &slot.variations[order[0]];
        let mut best_score = f64::MAX;
        for i in order {
            let variation = &slot.variations[i];
            let score = score(variation.macros, share, target);
            if score < best_score {
                (best, best_score) = (variation, score);
            }
        }
        out.push(Selection {
            slot: &slot.name,
            variation: best,
        });
        remaining = remaining.minus(best.macros);
        left -= 1;
    }
    out
}

/// How far `m` is from the share; targets that are not above zero do not count.
fn score(m: Macros, share: Macros, target: Macros) -> f64 {
    let mut s = 0.0;
    if target.kcal > 0.0 {
        let d = (m.kcal - share.kcal) / target.kcal;
        s += 4.0 * d * d;
    }
    for (m, share, target) in [
        (m.protein, share.protein, target.protein),
        (m.carbs, share.carbs, target.carbs),
        (m.fat, share.fat, target.fat),
    ] {
        if target > 0.0 {
            let d = (m - share) / target;
            s += d * d;
        }
    }
    s
}
