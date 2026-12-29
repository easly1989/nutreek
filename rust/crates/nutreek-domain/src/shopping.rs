//! R-14 to R-17 of specs/shopping.md, and the total of R-26: the shopping list.

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::float::go_int;
use crate::household::Person;
use crate::number::parse_float;
use crate::nutrition::{Ingredient, Meal, Unit};
use crate::stores::Measure;
use crate::text::{lower, required, same_fold};

/// The most a row can hold, once pieces are turned into its unit.
pub const MAX_QUANTITY: f64 = 1_000_000.0;

/// More rows than these are not a shopping list: no similar ones are looked for.
const MAX_COMPARED: usize = 400;

type Amounts = BTreeMap<i64, f64>;

/// What to buy, by ingredient id, in the ingredient's unit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    pub totals: Amounts,
    /// How much of it each person needs, by person id; 0 is the account's owner.
    pub shares: BTreeMap<i64, Amounts>,
}

impl Needs {
    fn add(&mut self, ingredient: i64, person: i64, q: f64) {
        *self.totals.entry(ingredient).or_default() += q;
        let shares = self.shares.entry(ingredient).or_default();
        *shares.entry(person).or_default() += q;
    }

    /// What the weeks need for the owner and for `people`, by id. A meal with cheats is already
    /// eaten; the variations of a recipe count, as in the calories (DV-52). `merges` are the
    /// ingredients the user counts as another one.
    pub fn new<'a>(
        weeks: impl IntoIterator<Item = &'a [Vec<Meal>; 7]>,
        people: &[(i64, Person)],
        merges: &BTreeMap<i64, i64>,
    ) -> Self {
        let mut out = Self::default();
        for week in weeks {
            out.add_owner(week);
            for (id, person) in people {
                let mut needs = Amounts::new();
                for day in week {
                    person.needs(day, &mut needs);
                }
                for (ingredient, q) in needs {
                    out.add(ingredient, *id, q);
                }
            }
        }
        out.merge(merges);
        out
    }

    fn add_owner(&mut self, week: &[Vec<Meal>; 7]) {
        let meals = week.iter().flatten().filter(|m| m.cheats.is_empty());
        for item in meals.flat_map(|m| &m.items).filter(|i| !i.owner_skip) {
            if let Some(i) = item.ingredient() {
                self.add(i.id, 0, i.grams(item.quantity, item.pieces));
            }
            for (i, grams) in item.scaled_ingredients() {
                self.add(i.id, 0, grams);
            }
        }
    }

    /// In ascending order of the ingredient merged away (DV-16).
    fn merge(&mut self, merges: &BTreeMap<i64, i64>) {
        for from in merges.keys() {
            let to = merge_target(merges, *from);
            if to == *from {
                continue;
            }
            let Some(q) = self.totals.remove(from) else {
                continue;
            };
            *self.totals.entry(to).or_default() += q;
            let moved = self.shares.remove(from).unwrap_or_default();
            let shares = self.shares.entry(to).or_default();
            for (person, q) in moved {
                *shares.entry(person).or_default() += q;
            }
        }
    }
}

/// The end of the chain of merges that starts at `from`: 8 steps after the first, or up to where
/// it would come back to `from`.
pub fn merge_target(merges: &BTreeMap<i64, i64>, from: i64) -> i64 {
    let mut to = merges.get(&from).copied().unwrap_or(from);
    for _ in 0..8 {
        match merges.get(&to) {
            Some(next) if *next != from => to = *next,
            _ => break,
        }
    }
    to
}

/// What the user changed by hand of a row of the meals. It stays when the list is worked out again
/// (DV-51).
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct ByHand {
    /// The row less what the meals need: corrections, what is at home, and `typed`.
    pub change: f64,
    /// What the items typed by hand added. It stays also when the meals need nothing any more.
    pub typed: f64,
}

impl ByHand {
    #[must_use]
    pub fn plus(self, o: Self) -> Self {
        Self {
            change: self.change + o.change,
            typed: self.typed + o.typed,
        }
    }

    #[must_use]
    pub fn minus(self, o: Self) -> Self {
        Self {
            change: self.change - o.change,
            typed: (self.typed - o.typed).max(0.0),
        }
    }

    /// The row when the meals need `needed`: its quantity and what of it is by hand. `None` for no
    /// row. It never sets a row aside: a reduction that would take all the meals need and what was
    /// typed is dropped. What was typed is never dropped.
    pub fn row(self, needed: f64) -> Option<(f64, Self)> {
        let typed = Self {
            change: self.typed,
            typed: self.typed,
        };
        if needed <= 0.0 {
            return (self.typed > 0.005).then_some((self.typed, typed));
        }
        let q = needed + self.change;
        Some(if self.change >= 0.0 || q > 0.05 {
            (q, self)
        } else {
            (needed + typed.change, typed)
        })
    }
}

/// A row keeps its tick when a new generation leaves its quantity as it was.
pub fn stays_checked(old: f64, new: f64) -> bool {
    (new - old).abs() < 0.01
}

/// The people's shares are shown while they still add up to the row.
pub fn shares_match(shares: &Amounts, total: f64) -> bool {
    let sum = shares.values().fold(0.0, |sum, q| sum + q);
    (sum - total).abs() <= 0.01
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    /// The row of an ingredient of the meals.
    Ingredient(i64),
    /// An item added by hand.
    Manual(i64),
}

impl RowKey {
    /// `i5` or `u5`, and nothing else that means the same.
    pub fn parse(s: &str) -> Option<Self> {
        let (kind, id) = s.split_at_checked(1)?;
        let id: i64 = id.parse().ok().filter(|id| *id > 0)?;
        let key = match kind {
            "i" => Self::Ingredient(id),
            "u" => Self::Manual(id),
            _ => return None,
        };
        (key.to_string() == s).then_some(key)
    }

    /// The two keys of a pair, in the order they are stored in.
    pub fn pair(a: Self, b: Self) -> (Self, Self) {
        if a.to_string() > b.to_string() {
            (b, a)
        } else {
            (a, b)
        }
    }
}

impl fmt::Display for RowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ingredient(id) => write!(f, "i{id}"),
            Self::Manual(id) => write!(f, "u{id}"),
        }
    }
}

/// A row of the list.
#[derive(Clone, Debug)]
pub struct Row {
    pub key: RowKey,
    /// The id of the row itself.
    pub id: i64,
    pub name: String,
    /// The ingredient of a row from the meals.
    pub ingredient: Option<Ingredient>,
    /// `None` for an item added by hand without a number.
    pub quantity: Option<(f64, Measure)>,
    /// In the cart.
    pub checked: bool,
    /// Set aside: not counted.
    pub ignored: bool,
    /// The category's name and place.
    pub category: Option<(String, i64)>,
}

impl Row {
    fn piece_weight(&self) -> Option<f64> {
        self.ingredient.as_ref()?.piece_weight()
    }

    fn total(&self) -> Option<f64> {
        self.quantity.map(|(q, _)| q)
    }

    /// The whole pieces to buy; the residue of a rounding (2.02) does not buy another one.
    pub fn pieces(&self) -> Option<i64> {
        let total = self.total().filter(|q| *q > 0.0)?;
        Some((total / self.piece_weight()? - 0.05).ceil() as i64)
    }

    /// What the quantity editor opens on: pieces when the row is a whole number of them.
    pub fn editor(&self) -> Option<(f64, Measure)> {
        let (total, unit) = self.quantity?;
        let whole = self.piece_weight().and_then(|w| {
            let n = (total / w).round();
            (n >= 1.0 && (total - n * w).abs() < 0.05).then_some(n)
        });
        Some(whole.map_or((total, unit), |n| (n, Measure::Pieces)))
    }

    /// `amount` in the unit of this row.
    fn convert(&self, amount: f64, unit: Measure) -> Option<f64> {
        let ours = self.quantity?.1;
        if ours == unit {
            return Some(amount);
        }
        let weight = self.piece_weight().filter(|_| unit == Measure::Pieces)?;
        Some(amount * weight)
    }
}

/// The whole pieces of an item added by hand, out of its text: "3 pz".
pub fn manual_pieces(text: &str) -> Option<i64> {
    let (number, unit) = text.trim().split_once(' ')?;
    let q = parse_float(&number.replace(',', ".")).filter(|q| *q > 0.0 && unit == "pz")?;
    Some(go_int((q - 0.05).ceil()).max(1))
}

/// By name, then id. In the user's own order the rows that have a place come first.
pub fn sort<R: Borrow<Row>>(rows: &mut [R], placed: Option<&HashMap<RowKey, i64>>) {
    rows.sort_by_cached_key(|r| {
        let r: &Row = r.borrow();
        let place = placed.and_then(|p| p.get(&r.key).copied());
        (place.is_none(), place, lower(&r.name), r.id)
    });
}

/// The rows by category, in the order of the categories; those without one last.
pub fn by_category<'a, R: Borrow<Row>>(
    rows: impl IntoIterator<Item = &'a R>,
) -> Vec<(Option<&'a str>, Vec<&'a R>)> {
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|r| {
        let row: &'a Row = (*r).borrow();
        let category = row.category.as_ref();
        (
            category.is_none(),
            category.map(|(name, place)| (*place, name)),
        )
    });
    let name = |r: &&'a R| {
        let row: &'a Row = (*r).borrow();
        row.category.as_ref().map(|c| c.0.as_str())
    };
    let groups = rows.chunk_by(|a, b| name(a) == name(b));
    groups.map(|rows| (name(&rows[0]), rows.to_vec())).collect()
}

/// The rows in the cart, those that count, and the first in percent of the second.
pub fn progress<R: Borrow<Row>>(rows: &[R]) -> (usize, usize, usize) {
    let counted = rows.iter().map(R::borrow).filter(|r| !r.ignored);
    let total = counted.clone().count();
    let done = counted.filter(|r| r.checked).count();
    (done, total, (done * 100).checked_div(total).unwrap_or(0))
}

/// The cents of the rows that have a price, in the first currency met, and how many they are.
pub fn price_total<'a>(
    prices: impl IntoIterator<Item = (i64, &'a str)>,
) -> Option<(i64, &'a str, usize)> {
    let mut prices = prices.into_iter().peekable();
    let currency = prices.peek()?.1;
    let ours = prices.filter(|p| p.1 == currency);
    let (cents, rows) = ours.fold((0_i64, 0), |(sum, n), p| (sum.saturating_add(p.0), n + 1));
    Some((cents, currency, rows))
}

// ---- similar rows ----

const STOPWORDS: [&str; 26] = [
    "di",
    "del",
    "della",
    "dei",
    "al",
    "alla",
    "con",
    "senza",
    "il",
    "la",
    "lo",
    "le",
    "gli",
    "un",
    "una",
    "bio",
    "biologico",
    "the",
    "of",
    "and",
    "with",
    "gr",
    "kg",
    "ml",
    "cl",
    "pz",
];

/// The words that say which product it is: no accents, numbers, sizes in brackets or small words.
fn tokens(name: &str) -> HashSet<String> {
    let mut depth = 0_u32;
    let plain = lower(name);
    let plain = plain.chars().map(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            'à' | 'á' | 'â' | 'ä' => return 'a',
            'è' | 'é' | 'ê' | 'ë' => return 'e',
            'ì' | 'í' | 'î' | 'ï' => return 'i',
            'ò' | 'ó' | 'ô' | 'ö' => return 'o',
            'ù' | 'ú' | 'û' | 'ü' => return 'u',
            'a'..='z' => return c,
            _ => {}
        }
        ' '
    });
    let plain: String = plain.collect();
    let words = plain.split_whitespace();
    let words = words.filter(|w| w.len() > 1 && !STOPWORDS.contains(w));
    words.map(str::to_owned).collect()
}

fn similar_tokens(a: &HashSet<String>, b: &HashSet<String>) -> bool {
    let (short, long) = if a.len() > b.len() { (b, a) } else { (a, b) };
    if short.is_empty() {
        return false;
    }
    let shared = short.intersection(long).count();
    if shared == short.len() {
        return short.len() >= 2 || long.len() == 1;
    }
    let union = short.len() + long.len() - shared;
    shared >= 2 && shared as f64 / union as f64 >= 0.67
}

/// The names look like the same product. One shared word is not enough: "Pasta" and "Pasta
/// integrale" stay apart.
pub fn similar_names(a: &str, b: &str) -> bool {
    similar_tokens(&tokens(a), &tokens(b))
}

/// Two rows that may be the same thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similar {
    /// The places of the rows.
    pub rows: (usize, usize),
    /// Their quantities, in `unit`.
    pub quantities: (f64, f64),
    pub unit: Measure,
    /// The row to keep is the first of the two.
    pub keep_first: bool,
    /// Both come from the meals: the user may keep the other one.
    pub has_choice: bool,
}

/// The pairs to offer among the rows to buy, a row in one pair at most. `apart` are the pairs the
/// user keeps apart (`RowKey::pair`); `usage` says how many rows of the plan use an ingredient: the
/// more used one is kept.
pub fn similar_rows<R: Borrow<Row>>(
    rows: &[R],
    apart: &HashSet<(RowKey, RowKey)>,
    usage: &HashMap<i64, i64>,
) -> Vec<Similar> {
    if rows.len() > MAX_COMPARED {
        return Vec::new();
    }
    let tokens: Vec<_> = rows.iter().map(|r| tokens(&r.borrow().name)).collect();
    let mut used = HashSet::new();
    let mut out = Vec::new();
    for i in 0..rows.len() {
        if used.contains(&i) {
            continue;
        }
        let pair = (i + 1..rows.len()).find_map(|j| {
            let (a, b): (&Row, &Row) = (rows[i].borrow(), rows[j].borrow());
            if used.contains(&j)
                || apart.contains(&RowKey::pair(a.key, b.key))
                || !similar_tokens(&tokens[i], &tokens[j])
            {
                return None;
            }
            let (quantities, unit) = in_one_unit(a, b)?;
            let has_choice = a.ingredient.is_some() && b.ingredient.is_some();
            let uses = |r: &Row| r.ingredient.as_ref().and_then(|i| usage.get(&i.id));
            Some(Similar {
                rows: (i, j),
                quantities,
                unit,
                keep_first: if has_choice {
                    uses(a).unwrap_or(&0) >= uses(b).unwrap_or(&0)
                } else {
                    a.ingredient.is_some() || b.ingredient.is_none()
                },
                has_choice,
            })
        });
        if let Some(pair) = pair {
            used.insert(pair.rows.1);
            out.push(pair);
        }
    }
    out
}

fn in_one_unit(a: &Row, b: &Row) -> Option<((f64, f64), Measure)> {
    let ((qa, ua), (qb, ub)) = (a.quantity?, b.quantity?);
    if let Some(qb) = a.convert(qb, ub) {
        return Some(((qa, qb), ua));
    }
    Some(((b.convert(qa, ua)?, qb), ub))
}

// ---- merging two rows ----

/// What merging a row into another does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Merge {
    /// The plan uses the ingredient kept: `plan_row` for each of its rows.
    Plan,
    /// The row kept grows by this much, in its own unit.
    Add(f64),
    /// The item kept holds this quantity.
    Set(f64),
}

/// `None` when the two do not add up, or an item added by hand should take in a row of the meals.
pub fn merge(keep: &Row, drop: &Row) -> Option<Merge> {
    let (kept, unit) = keep.quantity?;
    let (dropped, from) = drop.quantity?;
    match (keep.key, drop.key) {
        (RowKey::Ingredient(k), RowKey::Ingredient(d)) => {
            (k != d && unit == from).then_some(Merge::Plan)
        }
        (RowKey::Ingredient(_), RowKey::Manual(_)) if dropped > 0.0 => {
            keep.convert(dropped, from).map(Merge::Add)
        }
        (RowKey::Manual(k), RowKey::Manual(d)) => {
            let valid = k != d && kept > 0.0 && dropped > 0.0 && unit == from;
            valid.then(|| Merge::Set(((kept + dropped) * 1000.0).round() / 1000.0))
        }
        _ => None,
    }
}

/// A row of the plan in pieces of `drop`, once it holds `keep`: the pieces that weigh the same, or
/// the weight when a piece of `keep` has none.
pub fn plan_row(pieces: f64, keep: &Ingredient, drop: &Ingredient) -> (f64, Measure) {
    match (drop.piece_weight(), keep.piece_weight()) {
        (Some(d), Some(k)) => (pieces * d / k, Measure::Pieces),
        (Some(d), None) => (pieces * d, Measure::Unit(keep.unit)),
        (None, None) => (pieces, Measure::Unit(keep.unit)),
        (None, Some(_)) => (pieces, Measure::Pieces),
    }
}

// ---- the check before shopping ----

/// The answer about a row, as it was sent.
#[derive(Clone, Copy, Debug)]
pub struct Answer<'a> {
    pub key: &'a str,
    /// `have`, `some` or `need`.
    pub state: &'a str,
    /// With `some`: how much there is at home, and its unit.
    pub have: f64,
    pub unit: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Checked {
    pub key: RowKey,
    pub ignored: bool,
    /// The new quantity; `None` leaves the old one.
    pub quantity: Option<f64>,
}

/// What the answers change, `None` when one is invalid: then nothing is saved. The first answer
/// about a row counts; a row that is gone from the list is skipped.
pub fn check_before_shopping(rows: &[Row], answers: &[Answer]) -> Option<Vec<Checked>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for a in answers.iter().filter(|a| seen.insert(a.key)) {
        let key = RowKey::parse(a.key)?;
        if !matches!(a.state, "have" | "some" | "need") {
            return None;
        }
        let Some(row) = rows.iter().find(|r| r.key == key) else {
            continue;
        };
        let left = if a.state == "some" {
            Some(left_to_buy(row, a)?)
        } else {
            None
        };
        out.push(Checked {
            key,
            ignored: a.state == "have" || left == Some(None),
            quantity: left.flatten(),
        });
    }
    Some(out)
}

/// The rest once what is at home is taken off, `Some(None)` when that covers it all.
fn left_to_buy(row: &Row, a: &Answer) -> Option<Option<f64>> {
    let total = row
        .total()
        .filter(|_| a.have > 0.0 && a.have <= MAX_QUANTITY)?;
    let (have, enough) = match row.key {
        RowKey::Ingredient(_) => (row.convert(a.have, Measure::parse(a.unit.trim())?)?, 0.05),
        RowKey::Manual(_) => {
            let same = row.quantity?.1 == Measure::parse(a.unit)?;
            ((same && total > 0.0).then_some(a.have)?, 0.005)
        }
    };
    let left = total - have;
    Some((left > enough).then_some(left))
}

// ---- items added by hand, and corrections ----

/// The unit of a form: grams unless it says otherwise.
pub fn typed_unit(s: &str) -> Measure {
    Measure::parse(s).unwrap_or(Measure::Unit(Unit::Gram))
}

/// The text of an item, 1 to 200 characters.
pub fn typed_description(s: &str) -> Option<&str> {
    required(s, 200)
}

/// "200 g", "3 pz": always with a dot. Empty without a quantity.
pub fn quantity_text(q: f64, unit: Measure) -> String {
    if q <= 0.0 {
        return String::new();
    }
    format!("{q} {unit}")
}

/// The quantity of a row from the meals corrected by hand, in the ingredient's unit.
pub fn correction(q: f64, unit: Measure, ingredient: &Ingredient) -> Option<f64> {
    let q = match unit {
        Measure::Pieces => q * ingredient.piece_weight()?,
        Measure::Unit(_) => q,
    };
    (q > 0.0 && q <= MAX_QUANTITY).then_some(q)
}

/// The row of the meals that takes in an item typed by hand, and how much it grows: the first with
/// the same name, if the units add up. `None` makes it an item of its own.
pub fn absorbed_by(
    rows: &[Row],
    description: &str,
    q: f64,
    unit: Measure,
) -> Option<(RowKey, f64)> {
    if q <= 0.0 {
        return None;
    }
    let row = rows
        .iter()
        .find(|r| r.ingredient.is_some() && same_fold(r.name.trim(), description.trim()))?;
    Some((row.key, row.convert(q, unit)?))
}

/// The new order of the rows: those named, once each, then the others that had a place. Keys that
/// are not of the list are left out.
pub fn new_order(named: &[&str], rows: &[Row], old: &HashMap<RowKey, i64>) -> Vec<RowKey> {
    let known: HashSet<_> = rows.iter().map(|r| r.key).collect();
    let mut seen = HashSet::new();
    let named = named.iter().filter_map(|k| RowKey::parse(k));
    let mut out: Vec<_> = named
        .filter(|k| known.contains(k) && seen.insert(*k))
        .collect();
    let rest = old
        .iter()
        .filter(|(k, _)| known.contains(k) && !seen.contains(k));
    let mut rest: Vec<_> = rest.map(|(key, place)| (*place, *key)).collect();
    rest.sort_by_key(|(place, _)| *place);
    out.extend(rest.into_iter().map(|(_, key)| key));
    out
}
