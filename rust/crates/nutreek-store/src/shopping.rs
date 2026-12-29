//! The shopping lists: what the meals of some weeks need, and what the user adds by hand.
//!
//! `shopping_plan` works out the needs and merges two rows, with the rows this module gives it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;

use jiff::civil::Date;
use nutreek_domain::date::monday_of;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition;
use nutreek_domain::shopping::ByHand;
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

use crate::error::found;
use crate::ingredients::{food, food_columns};
use crate::row::{
    all, day, exec, first, insert, json, like, lower, number, opt_number, positive, reorder, some,
    unit_text,
};
use crate::{Error, Result, What, Write};

/// In grams or ml.
pub(crate) const MAX_QUANTITY: f64 = 1_000_000.0;
/// The items one copy takes.
const MAX_COPIED: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List {
    pub id: i64,
    pub monday: Date,
    pub weeks: i64,
}

/// A row of a list, as the order and the pairs kept apart name it: `i<ingredient>` or `u<item>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    Ingredient(i64),
    UserItem(i64),
}

impl RowKey {
    /// Only the form it is written in: `i05` is no other name of `i5`.
    pub fn parse(text: &str) -> Option<Self> {
        let (kind, id) = text.split_at_checked(1)?;
        let id = id.parse().ok().filter(|id| *id > 0)?;
        let key = match kind {
            "i" => Self::Ingredient(id),
            "u" => Self::UserItem(id),
            _ => return None,
        };
        (key.to_string() == text).then_some(key)
    }

    /// The two in the order of their text, as a pair is saved.
    pub fn pair(self, other: Self) -> (Self, Self) {
        match self.to_string().cmp(&other.to_string()) {
            Ordering::Greater => (other, self),
            _ => (self, other),
        }
    }
}

impl fmt::Display for RowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ingredient(id) => write!(f, "i{id}"),
            Self::UserItem(id) => write!(f, "u{id}"),
        }
    }
}

/// What the meals need of an ingredient, in its unit.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub ingredient: nutrition::Ingredient,
    pub brand: Option<String>,
    pub quantity: f64,
    /// What of `quantity` is not of the meals.
    pub by_hand: ByHand,
    pub checked: bool,
    /// Set aside: it does not count.
    pub ignored: bool,
}

/// What the user added by hand.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct UserItem {
    pub id: i64,
    pub description: String,
    /// The quantity as it is shown, "200 g"; free text in the old ones.
    pub quantity_text: String,
    /// The quantity and its unit ("g", "ml" or "pz"), when it is a number.
    pub quantity: Option<(f64, String)>,
    pub checked: bool,
    pub ignored: bool,
}

#[derive(Clone, Debug)]
pub struct ListFull {
    pub list: List,
    /// By name.
    pub items: Vec<Item>,
    pub user_items: Vec<UserItem>,
    /// The place of the rows the user moved.
    pub order: HashMap<RowKey, i64>,
    /// The pairs ([`RowKey::pair`]) not to merge.
    pub kept_apart: HashSet<(RowKey, RowKey)>,
}

/// The two kinds of row. Their ids are of two tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowId {
    Item(i64),
    UserItem(i64),
}

/// What to do with the state of a row. A browser that was offline can send `Set` twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Set(bool),
    Toggle,
}

/// How the page groups the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    None,
    Category,
    Custom,
}

/// What the user has at home of a row, before going shopping.
#[derive(Clone, Debug)]
pub enum Have {
    /// All of it: the row is set aside.
    All,
    /// This much, in "g", "ml" or "pz": the row goes down by it.
    Some(f64, String),
    /// Nothing: the row counts.
    Nothing,
}

/// Something the user added by hand before.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub description: String,
    pub quantity: Option<(f64, String)>,
    pub uses: i64,
}

const LIST: Error = Error::NotFound(What::List);
const QUANTITY: Error = Error::Invalid("quantity");

fn list(r: &Row<'_>) -> rusqlite::Result<List> {
    Ok(List {
        id: r.get(0)?,
        monday: day(r, 1)?,
        weeks: r.get(2)?,
    })
}

/// The list of the week `date` is in, made when it is missing. `weeks` changes how many weeks it
/// covers, 4 at most; `None` keeps them. Returns also whether they changed: the items are old then.
pub fn open(tx: &Write<'_>, user: UserId, date: Date, weeks: Option<i64>) -> Result<(List, bool)> {
    let monday = monday_of(date).to_string();
    let weeks = weeks.filter(|w| *w > 0).map(|w| w.min(4));
    let sql =
        "INSERT OR IGNORE INTO shopping_lists (user_id, week_start, week_count) VALUES (?, ?, ?)";
    exec(tx, sql, params![user.get(), monday, weeks.unwrap_or(1)])?;
    let sql = "UPDATE shopping_lists SET week_count = ?1 WHERE user_id = ?2 AND week_start = ?3 AND week_count <> ?1";
    let resized = exec(tx, sql, params![weeks, user.get(), monday])? > 0;
    let sql = "SELECT id, week_start, week_count FROM shopping_lists WHERE user_id = ? AND week_start = ?";
    let row = first(tx, sql, params![user.get(), monday], list)?;
    Ok((row.ok_or(LIST)?, resized))
}

pub fn get(c: &Connection, user: UserId, id: i64) -> Result<List> {
    let sql = "SELECT id, week_start, week_count FROM shopping_lists WHERE id = ? AND user_id = ?";
    first(c, sql, [id, user.get()], list)?.ok_or(LIST)
}

fn user_item(r: &Row<'_>) -> rusqlite::Result<UserItem> {
    Ok(UserItem {
        id: r.get(0)?,
        description: r.get(1)?,
        quantity_text: r.get(2)?,
        quantity: opt_number(r, 3)?.zip(r.get(4)?),
        checked: r.get(5)?,
        ignored: r.get(6)?,
    })
}

fn user_items(c: &Connection, list: i64) -> Result<Vec<UserItem>> {
    let sql =
        "SELECT id, description, COALESCE(quantity_text, ''), quantity, unit, checked, ignored
               FROM shopping_user_items WHERE shopping_list_id = ? ORDER BY sort_order, id";
    all(c, sql, [list], user_item)
}

/// A list with all its rows. The number of queries does not depend on how many there are.
pub fn load(c: &Connection, user: UserId, id: i64) -> Result<ListFull> {
    let list = get(c, user, id)?;
    let sql = concat!(
        "SELECT s.id, s.total_quantity, s.checked, s.ignored,
           COALESCE(s.base_quantity, s.total_quantity), COALESCE(s.typed_quantity, 0.0), i.brand, ",
        food_columns!(),
        " FROM shopping_list_items s JOIN ingredients i ON i.id = s.ingredient_id
          WHERE s.shopping_list_id = ? ORDER BY LOWER(i.name), i.id"
    );
    let items = all(c, sql, [id], |r| {
        let quantity = number(r, 1)?;
        Ok(Item {
            id: r.get(0)?,
            quantity,
            by_hand: ByHand {
                change: quantity - number(r, 4)?,
                typed: number(r, 5)?,
            },
            checked: r.get(2)?,
            ignored: r.get(3)?,
            brand: r.get(6)?,
            ingredient: food(r, 7)?,
        })
    })?;
    // Keys that are not of a row are left out: no row can have them.
    let sql = "SELECT row_key, position FROM shopping_list_order WHERE shopping_list_id = ?";
    let order: Vec<(String, i64)> = all(c, sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let order = order
        .iter()
        .filter_map(|(key, at)| Some((RowKey::parse(key)?, *at)));
    let sql = "SELECT key_a, key_b FROM shopping_similar_dismissed WHERE shopping_list_id = ?";
    let pairs: Vec<(String, String)> = all(c, sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let pairs = pairs
        .iter()
        .filter_map(|(a, b)| Some(RowKey::parse(a)?.pair(RowKey::parse(b)?)));
    Ok(ListFull {
        list,
        items,
        user_items: user_items(c, id)?,
        order: order.collect(),
        kept_apart: pairs.collect(),
    })
}

// ---- the rows of the meals -------------------------------------------------------------------------

/// A row to write in place of those of the meals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewItem {
    pub ingredient: i64,
    pub quantity: f64,
    pub by_hand: ByHand,
    pub checked: bool,
    pub ignored: bool,
}

/// What a person of the household needs of an ingredient; person 0 is the owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Share {
    pub ingredient: i64,
    pub person: i64,
    pub quantity: f64,
}

/// Replaces the rows of the meals and the shares of a list.
pub fn replace_items(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    items: &[NewItem],
    shares: &[Share],
) -> Result<()> {
    get(tx, user, id)?;
    exec(
        tx,
        "DELETE FROM shopping_list_items WHERE shopping_list_id = ?",
        [id],
    )?;
    exec(
        tx,
        "DELETE FROM shopping_list_shares WHERE shopping_list_id = ?",
        [id],
    )?;
    let sql = "INSERT INTO shopping_list_items (shopping_list_id, ingredient_id, total_quantity, base_quantity, typed_quantity,
                                                checked, ignored, sort_order)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?)";
    for (i, item) in items.iter().enumerate() {
        let quantity = positive(item.quantity)?;
        exec(
            tx,
            sql,
            params![
                id,
                item.ingredient,
                quantity,
                quantity - item.by_hand.change,
                item.by_hand.typed,
                item.checked,
                item.ignored,
                i as i64
            ],
        )?;
    }
    let sql =
        "INSERT INTO shopping_list_shares (shopping_list_id, ingredient_id, person_id, quantity)
               VALUES (?, ?, ?, ?)";
    for s in shares {
        exec(tx, sql, params![id, s.ingredient, s.person, s.quantity])?;
    }
    Ok(())
}

/// Empty for an account without a household.
pub fn shares(c: &Connection, user: UserId, id: i64) -> Result<Vec<Share>> {
    let sql = "SELECT s.ingredient_id, s.person_id, s.quantity FROM shopping_list_shares s
               JOIN shopping_lists l ON l.id = s.shopping_list_id
               WHERE l.id = ? AND l.user_id = ? ORDER BY s.ingredient_id, s.person_id";
    all(c, sql, [id, user.get()], |r| {
        Ok(Share {
            ingredient: r.get(0)?,
            person: r.get(1)?,
            quantity: number(r, 2)?,
        })
    })
}

/// The ingredients the user merged in this list: the one that went and the one that stays.
pub fn merges(c: &Connection, user: UserId, id: i64) -> Result<HashMap<i64, i64>> {
    let sql = "SELECT m.from_ingredient_id, m.to_ingredient_id FROM shopping_list_merges m
               JOIN shopping_lists l ON l.id = m.shopping_list_id
               WHERE l.id = ? AND l.user_id = ? AND m.from_ingredient_id <> m.to_ingredient_id";
    let rows = all(c, sql, [id, user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.into_iter().collect())
}

/// How many rows of the weeks of the user use each of `ingredients`; those in none are absent.
pub fn usage(c: &Connection, user: UserId, ingredients: &[i64]) -> Result<HashMap<i64, i64>> {
    let sql = "SELECT mi.ingredient_id, COUNT(*) FROM meal_items mi
               JOIN meals m ON m.id = mi.meal_id JOIN weekly_plans p ON p.id = m.weekly_plan_id
               WHERE p.user_id = ? AND mi.ingredient_id IN (SELECT value FROM json_each(?))
               GROUP BY mi.ingredient_id";
    let rows = all(c, sql, params![user.get(), json(ingredients)], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.into_iter().collect())
}

/// Changes the quantity of a row of the meals. The first change of a row Go wrote takes what it
/// holds for what the meals need. Where they need nothing, all of it is typed.
fn set_total(tx: &Write<'_>, item: i64, quantity: f64) -> Result<()> {
    let sql = "UPDATE shopping_list_items SET
                   base_quantity = COALESCE(base_quantity, total_quantity),
                   typed_quantity = CASE WHEN base_quantity <= 0 THEN ?1 ELSE typed_quantity END,
                   total_quantity = ?1 WHERE id = ?2";
    exec(tx, sql, params![quantity, item])?;
    Ok(())
}

/// Adds to a row of the meals what was typed by hand, or takes it off again when it is below 0.
pub(crate) fn add_typed(tx: &Write<'_>, item: i64, more: f64) -> Result<()> {
    let sql = "UPDATE shopping_list_items SET
                   base_quantity = COALESCE(base_quantity, total_quantity),
                   typed_quantity = MAX(COALESCE(typed_quantity, 0) + ?1, 0),
                   total_quantity = total_quantity + ?1 WHERE id = ?2";
    exec(tx, sql, params![more, item])?;
    Ok(())
}

/// Corrects a row of the meals. The difference stays when the list is worked out again (DV-51).
pub fn set_quantity(
    tx: &Write<'_>,
    user: UserId,
    item: i64,
    quantity: f64,
    unit: &str,
) -> Result<()> {
    let mut quantity = positive(quantity)?;
    match unit {
        "g" | "ml" => {}
        "pz" => {
            let sql = "SELECT i.unit_weight_g FROM shopping_list_items s
                       JOIN ingredients i ON i.id = s.ingredient_id
                       JOIN shopping_lists l ON l.id = s.shopping_list_id WHERE s.id = ? AND l.user_id = ?";
            let weight = first(tx, sql, [item, user.get()], |r| opt_number(r, 0))?;
            let weight = weight.ok_or(Error::NotFound(What::Item))?;
            quantity *= weight.filter(|w| *w > 0.0).ok_or(QUANTITY)?;
        }
        _ => return Err(QUANTITY),
    }
    if quantity > MAX_QUANTITY {
        return Err(QUANTITY);
    }
    let sql =
        "SELECT 1 FROM shopping_list_items s JOIN shopping_lists l ON l.id = s.shopping_list_id
               WHERE s.id = ? AND l.user_id = ?";
    first(tx, sql, [item, user.get()], |_| Ok(()))?.ok_or(Error::NotFound(What::Item))?;
    set_total(tx, item, quantity)
}

// ---- the state and the order of all the rows ------------------------------------------------------

/// Marks a row as in the cart.
pub fn check(tx: &Write<'_>, user: UserId, row: RowId, flag: Flag) -> Result<()> {
    let (sql, id) = match row {
        RowId::Item(id) => (
            "UPDATE shopping_list_items SET checked = COALESCE(?, NOT checked) WHERE id = ?
             AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)",
            id,
        ),
        RowId::UserItem(id) => (
            "UPDATE shopping_user_items SET checked = COALESCE(?, NOT checked) WHERE id = ?
             AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)",
            id,
        ),
    };
    set_flag(tx, user, sql, id, flag)
}

/// Sets a row aside.
pub fn ignore(tx: &Write<'_>, user: UserId, row: RowId, flag: Flag) -> Result<()> {
    let (sql, id) = match row {
        RowId::Item(id) => (
            "UPDATE shopping_list_items SET ignored = COALESCE(?, NOT ignored) WHERE id = ?
             AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)",
            id,
        ),
        RowId::UserItem(id) => (
            "UPDATE shopping_user_items SET ignored = COALESCE(?, NOT ignored) WHERE id = ?
             AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)",
            id,
        ),
    };
    set_flag(tx, user, sql, id, flag)
}

fn set_flag(tx: &Write<'_>, user: UserId, sql: &str, id: i64, flag: Flag) -> Result<()> {
    let on = match flag {
        Flag::Set(on) => Some(on),
        Flag::Toggle => None,
    };
    let what = if sql.contains("shopping_user_items") {
        What::UserItem
    } else {
        What::Item
    };
    found(exec(tx, sql, params![on, id, user.get()])?, what)
}

/// Saves the order of the rows. Those not in `keys`, which the page does not show, follow in the order
/// they had; keys that are not of the list are ignored.
pub fn save_order(tx: &Write<'_>, user: UserId, id: i64, keys: &[RowKey]) -> Result<()> {
    let full = load(tx, user, id)?;
    let items = full
        .items
        .iter()
        .map(|i| RowKey::Ingredient(i.ingredient.id));
    let user_items = full.user_items.iter().map(|i| RowKey::UserItem(i.id));
    let mut left: HashSet<_> = items.chain(user_items).collect();
    let mut order: Vec<_> = keys.iter().copied().filter(|k| left.remove(k)).collect();
    let mut rest: Vec<_> = full
        .order
        .iter()
        .filter(|(k, _)| left.contains(k))
        .collect();
    rest.sort_unstable_by_key(|(_, at)| **at);
    order.extend(rest.into_iter().map(|(k, _)| *k));
    exec(
        tx,
        "DELETE FROM shopping_list_order WHERE shopping_list_id = ?",
        [id],
    )?;
    let sql =
        "INSERT INTO shopping_list_order (shopping_list_id, row_key, position) VALUES (?, ?, ?)";
    for (i, key) in order.iter().enumerate() {
        exec(tx, sql, params![id, key.to_string(), i as i64])?;
    }
    Ok(())
}

/// Does not offer to merge two rows again. Nothing is saved of rows the list does not have.
pub fn keep_apart(tx: &Write<'_>, user: UserId, id: i64, a: RowKey, b: RowKey) -> Result<()> {
    let full = load(tx, user, id)?;
    let has = |key: RowKey| match key {
        RowKey::Ingredient(id) => full.items.iter().any(|i| i.ingredient.id == id),
        RowKey::UserItem(id) => full.user_items.iter().any(|i| i.id == id),
    };
    if a == b || !has(a) || !has(b) {
        return Ok(());
    }
    let (a, b) = a.pair(b);
    let sql = "INSERT OR IGNORE INTO shopping_similar_dismissed (shopping_list_id, key_a, key_b) VALUES (?, ?, ?)";
    exec(tx, sql, params![id, a.to_string(), b.to_string()])?;
    Ok(())
}

/// Applies what the user has at home to the rows of a list. Those that are not there any more are
/// skipped; of two answers for a row the first counts. A wrong one changes nothing.
pub fn apply_at_home(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    answers: &[(RowKey, Have)],
) -> Result<()> {
    let full = load(tx, user, id)?;
    let mut seen = HashSet::new();
    for (key, have) in answers {
        if !seen.insert(*key) {
            continue;
        }
        match key {
            RowKey::Ingredient(ingredient) => {
                let mut items = full.items.iter();
                if let Some(item) = items.find(|i| i.ingredient.id == *ingredient) {
                    at_home(tx, item, have)?;
                }
            }
            RowKey::UserItem(user_item) => {
                if let Some(item) = full.user_items.iter().find(|i| i.id == *user_item) {
                    user_item_at_home(tx, item, have)?;
                }
            }
        }
    }
    Ok(())
}

fn at_home(tx: &Write<'_>, item: &Item, have: &Have) -> Result<()> {
    let mut left = None;
    if let Have::Some(quantity, unit) = have {
        if !(*quantity > 0.0 && *quantity <= MAX_QUANTITY) {
            return Err(QUANTITY);
        }
        let have = match unit.trim() {
            "pz" => quantity * item.ingredient.piece_weight().ok_or(QUANTITY)?,
            unit if unit == unit_text(item.ingredient.unit) => *quantity,
            _ => return Err(QUANTITY),
        };
        left = Some(item.quantity - have).filter(|left| *left > 0.05);
    }
    let ignored = !matches!(have, Have::Nothing) && left.is_none();
    if let Some(left) = left {
        set_total(tx, item.id, left)?;
    }
    let sql = "UPDATE shopping_list_items SET ignored = ? WHERE id = ?";
    exec(tx, sql, params![ignored, item.id])?;
    Ok(())
}

fn user_item_at_home(tx: &Write<'_>, item: &UserItem, have: &Have) -> Result<()> {
    let mut left = None;
    if let Have::Some(have, unit) = have {
        let (quantity, own_unit) = item.quantity.as_ref().ok_or(QUANTITY)?;
        if !(*have > 0.0 && *have <= MAX_QUANTITY) || *quantity <= 0.0 || unit != own_unit {
            return Err(QUANTITY);
        }
        left = Some(quantity - have)
            .filter(|left| *left > 0.005)
            .map(|left| (left, quantity_text(left, own_unit)));
    }
    let ignored = !matches!(have, Have::Nothing) && left.is_none();
    let (quantity, text) = left.unzip();
    let sql = "UPDATE shopping_user_items SET ignored = ?, quantity = COALESCE(?, quantity),
                   quantity_text = COALESCE(?, quantity_text) WHERE id = ?";
    exec(tx, sql, params![ignored, quantity, text, item.id])?;
    Ok(())
}

pub fn grouping(c: &Connection, user: UserId) -> Result<Grouping> {
    let sql = "SELECT shopping_group FROM users WHERE id = ?";
    let text: Option<String> = first(c, sql, [user.get()], |r| r.get(0))?;
    // The CHECK of the table lets no other in.
    match text.as_deref() {
        None => Err(Error::NotFound(What::User)),
        Some("category") => Ok(Grouping::Category),
        Some("custom") => Ok(Grouping::Custom),
        Some(_) => Ok(Grouping::None),
    }
}

pub fn set_grouping(tx: &Write<'_>, user: UserId, grouping: Grouping) -> Result<()> {
    let text = match grouping {
        Grouping::None => "none",
        Grouping::Category => "category",
        Grouping::Custom => "custom",
    };
    crate::users::set(
        tx,
        user,
        "UPDATE users SET shopping_group = ? WHERE id = ?",
        text,
    )
}

// ---- the items added by hand -----------------------------------------------------------------------

/// "200 g"; empty when there is no quantity.
pub(crate) fn quantity_text(quantity: f64, unit: &str) -> String {
    if quantity > 0.0 {
        format!("{quantity} {unit}")
    } else {
        String::new()
    }
}

fn is_unit(unit: &str) -> bool {
    matches!(unit, "g" | "ml" | "pz")
}

/// Adds an item with a quantity as free text, or none.
pub fn add_text_item(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    description: &str,
    quantity: &str,
) -> Result<i64> {
    let description = description.trim();
    if description.is_empty() {
        return Err(Error::Invalid("description"));
    }
    get(tx, user, id)?;
    let sql =
        "INSERT INTO shopping_user_items (shopping_list_id, description, quantity_text, sort_order)
               VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM shopping_user_items
                                    WHERE shopping_list_id = ?1))";
    insert(tx, sql, params![id, description, some(quantity.trim())])
}

/// Adds an item. When it has the name of an ingredient the meals need, and a unit that adds up, its
/// quantity goes to that row instead, unless it is too much for one: true then.
pub fn add_item(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    description: &str,
    quantity: f64,
    unit: &str,
) -> Result<bool> {
    let mut items = load(tx, user, id)?.items;
    put_item(tx, user, id, &mut items, description, quantity, unit)
}

/// [`add_item`] to a list whose rows of the meals are `items`, which it keeps up to date.
fn put_item(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    items: &mut [Item],
    description: &str,
    quantity: f64,
    unit: &str,
) -> Result<bool> {
    let description = description.trim();
    if description.is_empty() {
        return Err(Error::Invalid("description"));
    }
    if quantity.is_nan() || quantity < 0.0 || quantity.is_infinite() || !is_unit(unit) {
        return Err(QUANTITY);
    }
    if quantity > 0.0 {
        let name = lower(description);
        let mut items = items.iter_mut();
        if let Some(item) = items.find(|i| lower(i.ingredient.name.trim()) == name) {
            let i = &item.ingredient;
            let pieces = unit == "pz";
            if unit == unit_text(i.unit) || pieces && i.piece_weight().is_some() {
                let more = i.grams(quantity, pieces);
                if item.quantity + more <= MAX_QUANTITY {
                    add_typed(tx, item.id, more)?;
                    item.quantity += more;
                    return Ok(true);
                }
            }
        }
    }
    let new = add_text_item(tx, user, id, description, &quantity_text(quantity, unit))?;
    if quantity > 0.0 {
        let sql = "UPDATE shopping_user_items SET quantity = ?, unit = ? WHERE id = ?";
        exec(tx, sql, params![quantity, unit, new])?;
    }
    Ok(false)
}

/// The new quantity of an item added by hand.
#[derive(Clone, Copy, Debug)]
pub enum Quantity<'a> {
    /// 0 for none; the unit is "g", "ml" or "pz".
    Number(f64, &'a str),
    /// For the items from before the units.
    Text(&'a str),
}

pub fn update_item(
    tx: &Write<'_>,
    user: UserId,
    item: i64,
    description: &str,
    quantity: Quantity<'_>,
) -> Result<()> {
    let description = description.trim();
    if description.is_empty() {
        return Err(Error::Invalid("description"));
    }
    let (text, number) = match quantity {
        Quantity::Text(text) => (text.trim().to_owned(), None),
        Quantity::Number(q, unit) if q >= 0.0 && q.is_finite() && is_unit(unit) => {
            (quantity_text(q, unit), (q > 0.0).then_some((q, unit)))
        }
        Quantity::Number(..) => return Err(QUANTITY),
    };
    let (number, unit) = number.unzip();
    let sql = "UPDATE shopping_user_items SET description = ?, quantity_text = ?, quantity = ?, unit = ?
               WHERE id = ? AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)";
    let params = params![description, some(&text), number, unit, item, user.get()];
    found(exec(tx, sql, params)?, What::UserItem)
}

pub fn remove_item(tx: &Write<'_>, user: UserId, item: i64) -> Result<()> {
    let sql = "DELETE FROM shopping_user_items WHERE id = ?
               AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)";
    found(exec(tx, sql, [item, user.get()])?, What::UserItem)
}

/// Orders the items added by hand; `ids` holds each of them.
pub fn reorder_items(tx: &Write<'_>, user: UserId, id: i64, ids: &[i64]) -> Result<()> {
    get(tx, user, id)?;
    reorder(
        tx,
        "SELECT id FROM shopping_user_items WHERE shopping_list_id = ?",
        [id],
        "UPDATE shopping_user_items SET sort_order = ? WHERE id = ? AND shopping_list_id = ?",
        ids,
        id,
    )
}

/// What the user added by hand before with a word that starts with `prefix`: the most used first, then
/// the most recent. Texts that differ in the case count as one.
pub fn suggestions(
    c: &Connection,
    user: UserId,
    prefix: &str,
    limit: u32,
) -> Result<Vec<Suggestion>> {
    let prefix = prefix.trim();
    if prefix.is_empty() {
        return Ok(Vec::new());
    }
    // SQLite changes the case of ASCII letters only: the text is looked for as typed too, so that an
    // accented capital finds itself.
    let sql = r"WITH m AS (
                    SELECT i.description, i.quantity, i.unit, i.created_at,
                           ROW_NUMBER() OVER (PARTITION BY lower(i.description) ORDER BY i.created_at DESC, i.id DESC) AS rn,
                           COUNT(*) OVER (PARTITION BY lower(i.description)) AS uses
                    FROM shopping_user_items i JOIN shopping_lists l ON l.id = i.shopping_list_id
                    WHERE l.user_id = ?1
                      AND (lower(i.description) LIKE ?2 || '%' ESCAPE '\' OR lower(i.description) LIKE '% ' || ?2 || '%' ESCAPE '\'
                           OR i.description LIKE ?3 || '%' ESCAPE '\' OR i.description LIKE '% ' || ?3 || '%' ESCAPE '\')
                )
                SELECT description, quantity, unit, uses FROM m WHERE rn = 1
                ORDER BY uses DESC, created_at DESC, description LIMIT ?4";
    let params = params![user.get(), like(&lower(prefix)), like(prefix), limit];
    all(c, sql, params, |r| {
        Ok(Suggestion {
            description: r.get(0)?,
            quantity: opt_number(r, 1)?.zip(r.get(2)?),
            uses: r.get(3)?,
        })
    })
}

/// The lists of the weeks before `date` that have items added by hand, the last first, with them.
pub fn past_lists(
    c: &Connection,
    user: UserId,
    date: Date,
    limit: u32,
) -> Result<Vec<(List, Vec<UserItem>)>> {
    let sql = "SELECT l.id, l.week_start, l.week_count FROM shopping_lists l
               WHERE l.user_id = ? AND l.week_start < ?
                 AND EXISTS (SELECT 1 FROM shopping_user_items i WHERE i.shopping_list_id = l.id)
               ORDER BY l.week_start DESC LIMIT ?";
    let lists = all(c, sql, params![user.get(), date.to_string(), limit], list)?;
    let with_items = lists.into_iter().map(|l| Ok((l, user_items(c, l.id)?)));
    with_items.collect()
}

/// Adds to a list items added by hand to other lists of the user; returns how many. Those that are
/// not there, or whose text the list has, are skipped.
pub fn copy_items(tx: &Write<'_>, user: UserId, id: i64, items: &[i64]) -> Result<usize> {
    let key = |text: &str| lower(text.trim());
    let ListFull {
        user_items,
        items: mut rows,
        ..
    } = load(tx, user, id)?;
    let mut have: HashSet<_> = user_items.iter().map(|i| key(&i.description)).collect();
    let mut items = items[..items.len().min(MAX_COPIED)].to_vec();
    items.sort_unstable();
    let sql = "SELECT i.id, i.description, COALESCE(i.quantity_text, ''), i.quantity, i.unit, i.checked, i.ignored
               FROM shopping_user_items i JOIN shopping_lists l ON l.id = i.shopping_list_id
               WHERE i.id = ? AND l.user_id = ? AND l.id <> ?";
    let mut copied = 0;
    for item in items {
        let Some(item) = first(tx, sql, [item, user.get(), id], user_item)? else {
            continue;
        };
        if !have.insert(key(&item.description)) {
            continue;
        }
        match &item.quantity {
            Some((quantity, unit)) if *quantity > 0.0 => {
                put_item(tx, user, id, &mut rows, &item.description, *quantity, unit)?;
            }
            _ => {
                add_text_item(tx, user, id, &item.description, &item.quantity_text)?;
            }
        }
        copied += 1;
    }
    Ok(copied)
}
