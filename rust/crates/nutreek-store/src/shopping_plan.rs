//! What ties a shopping list to the weeks it covers: working out the needs, and merging two rows. Each
//! is one transaction, the new rows of the list included.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::household::{Person, ratio};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition;
use nutreek_domain::shopping::{
    self as rules, ByHand, Merge, Needs, merge_target, plan_row, stays_checked,
};
use nutreek_domain::stores::Measure;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::row::{all, exec, first, number, some};
use crate::shopping::{
    self, ListFull, MAX_QUANTITY, NewItem, RowKey, Share, UserItem, quantity_text,
};
use crate::{Error, Result, Write, household, users, weeks};

const MERGE: Error = Error::Invalid("merge");

/// The list of the week of `date` as its page shows it: worked out when it has no rows of the meals
/// or now covers other weeks. `weeks` is as in [`shopping::open`].
pub fn show(tx: &Write<'_>, user: UserId, date: Date, weeks: Option<i64>) -> Result<ListFull> {
    let (list, resized) = shopping::open(tx, user, date, weeks)?;
    let full = shopping::load(tx, user, list.id)?;
    if !resized && !full.items.is_empty() {
        return Ok(full);
    }
    generate(tx, user, list.id)?;
    shopping::load(tx, user, list.id)
}

/// Works out again what the meals of the weeks of a list need. A row stays in the cart while its
/// quantity is the same, and set aside by the user whatever it becomes; what was changed by hand
/// stays (DV-51). A week the user never opened needs nothing, and is not made (DV-09).
pub fn generate(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    work_out(tx, user, id, None)
}

/// `split` takes off the row of an ingredient what was changed by hand of another, merged into it
/// before: (merged, into, its changes).
fn work_out(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    split: Option<(i64, i64, ByHand, ByHand)>,
) -> Result<()> {
    let old = shopping::load(tx, user, id)?;
    let owner = users::get(tx, user)?.profile.targets.kcal.unwrap_or(0.0);
    let mut people: Vec<(i64, Person)> = household::list(tx, user)?
        .iter()
        .map(|p| {
            let person = Person {
                ratio: ratio(p.target_kcal, owner),
                quantities: HashMap::new(),
                skipped: Default::default(),
            };
            (p.id, person)
        })
        .collect();
    let mut covered = Vec::new();
    for n in 0..old.list.weeks {
        // Past the last day of the calendar there is no week, not the last one again.
        let Ok(monday) = old.list.monday.checked_add((7 * n).days()) else {
            break;
        };
        let Some(week) = weeks::find(tx, user, monday)? else {
            continue;
        };
        covered.push(weeks::load(tx, user, week.id)?);
        // The rows and the meals of a week are of no other: the changes can stay together.
        let mut changes = household::changes(tx, user, week.id)?;
        for (id, person) in &mut people {
            let quantities = changes.quantities.remove(id);
            person.quantities.extend(quantities.unwrap_or_default());
            let skipped = changes.skipped.remove(id);
            person.skipped.extend(skipped.unwrap_or_default());
        }
    }
    let merges: BTreeMap<i64, i64> = shopping::merges(tx, user, id)?.into_iter().collect();
    let needs = Needs::new(&covered, &people, &merges);

    let mut by_hand: BTreeMap<i64, ByHand> = BTreeMap::new();
    for item in &old.items {
        let row = by_hand.entry(merge_target(&merges, item.ingredient.id));
        let row = row.or_default();
        *row = row.plus(item.by_hand);
    }
    if let Some((merged, into, changes, before_into)) = split {
        // Also from a row that holds nothing by hand: two changes can cancel out. So when the merged
        // row dropped a correction in between, the row kept gets the opposite of `changes`, and
        // the two differences still add up to that of the merged row, unless both reductions were
        // dropped and nothing changed since (DV-51).
        if let Some(row) = by_hand.get_mut(&into) {
            let need_of = |id: &i64| needs.totals.get(id).copied().unwrap_or(0.0);
            let need = need_of(&merged) + need_of(&into);
            let sum = before_into.change + changes.change;
            // The merged row holds no correction because it dropped the two reductions, not because
            // they cancelled out: the row kept gets its own back, not the opposite of the other's.
            let forgotten =
                (row.change - row.typed).abs() < 0.005 && sum < 0.0 && need + sum <= 0.05;
            *row = if forgotten {
                let typed = (row.typed - changes.typed).max(0.0);
                ByHand {
                    change: typed + before_into.change - before_into.typed,
                    typed,
                }
            } else {
                row.minus(changes)
            };
        }
        by_hand.insert(merged, changes);
    }

    let old: HashMap<i64, _> = old.items.iter().map(|i| (i.ingredient.id, i)).collect();
    let ingredients: BTreeSet<i64> = needs.totals.keys().chain(by_hand.keys()).copied().collect();
    let items: Vec<_> = ingredients
        .into_iter()
        .filter_map(|ingredient| {
            let old = old.get(&ingredient);
            let by_hand = by_hand.get(&ingredient).copied().unwrap_or_default();
            let needed = needs.totals.get(&ingredient).copied().unwrap_or(0.0);
            let (quantity, by_hand) = by_hand.row(needed)?;
            Some(NewItem {
                ingredient,
                quantity,
                by_hand,
                checked: old.is_some_and(|i| i.checked && stays_checked(i.quantity, quantity)),
                ignored: old.is_some_and(|i| i.ignored),
            })
        })
        .collect();
    let mut shares = Vec::new();
    // Who needs what is said only of a household.
    if !people.is_empty() {
        for (ingredient, by_person) in &needs.shares {
            shares.extend(by_person.iter().map(|(person, quantity)| Share {
                ingredient: *ingredient,
                person: *person,
                quantity: *quantity,
            }));
        }
    }
    shopping::replace_items(tx, user, id, &items, &shares)
}

// ---- merging two rows ------------------------------------------------------------------------------

/// What a merge changed, to put it back: plain data, for the caller to keep between two requests.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct MergeUndo {
    pub list: i64,
    pub merged: Merged,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub enum Merged {
    /// Two ingredients of the meals: the plan uses `to` now.
    Plan {
        from: i64,
        to: i64,
        /// Where `from` pointed before.
        before: Option<i64>,
        /// The ingredients that pointed at `from`, and now at `to`.
        retargeted: Vec<i64>,
        rows: Vec<PlanRow>,
        /// What was changed by hand of the row of `from`.
        by_hand: ByHand,
        /// The same of the row of `to`.
        to_by_hand: ByHand,
    },
    /// An item added by hand went into the row of an ingredient, which grew by `more`.
    IntoIngredient {
        ingredient: i64,
        more: f64,
        dropped: Dropped,
    },
    /// An item added by hand went into another, which had this quantity and text.
    IntoItem {
        item: i64,
        quantity: f64,
        text: String,
        dropped: Dropped,
    },
}

/// A row of the plan before the merge.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct PlanRow {
    pub id: i64,
    pub quantity: f64,
    pub unit: String,
    /// The unit the merge gave it, and how many of these one of the old makes.
    pub merged_unit: String,
    pub factor: f64,
}

/// The item that went.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Dropped {
    pub item: UserItem,
    pub sort_order: i64,
    /// As it is stored.
    pub created_at: String,
}

/// A row as the rules see it: its key, what it weighs and how much there is.
fn rule_row(list: &ListFull, key: RowKey) -> Option<rules::Row> {
    let (key, id, ingredient, quantity) = match key {
        RowKey::Ingredient(id) => {
            let item = list.items.iter().find(|i| i.ingredient.id == id)?;
            let quantity = (item.quantity, Measure::Unit(item.ingredient.unit));
            let ingredient = Some(item.ingredient.clone());
            let key = rules::RowKey::Ingredient(id);
            (key, item.id, ingredient, Some(quantity))
        }
        RowKey::UserItem(id) => {
            let item = list.user_items.iter().find(|i| i.id == id)?;
            let quantity = item.quantity.as_ref();
            let quantity = quantity.and_then(|(q, unit)| Some((*q, Measure::parse(unit)?)));
            (rules::RowKey::Manual(id), id, None, quantity)
        }
    };
    Some(rules::Row {
        key,
        id,
        name: String::new(),
        ingredient,
        quantity,
        checked: false,
        ignored: false,
        category: None,
    })
}

/// Merges the row `drop` of a list into `keep`. Of two ingredients of the meals, the weeks the list
/// covers use the one kept from now on, and the list remembers it for what comes from a recipe.
/// `Invalid` when the two do not add up, or add up to more than a row takes by hand.
pub fn merge(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    keep: RowKey,
    drop: RowKey,
) -> Result<MergeUndo> {
    let list = shopping::load(tx, user, id)?;
    let kept = rule_row(&list, keep).ok_or(MERGE)?;
    let dropped = rule_row(&list, drop).ok_or(MERGE)?;
    let merge = rules::merge(&kept, &dropped).ok_or(MERGE)?;
    let total = match merge {
        Merge::Plan => 0.0, // as much as the meals need
        Merge::Add(more) => kept.quantity.map_or(0.0, |q| q.0) + more,
        Merge::Set(total) => total,
    };
    if total > MAX_QUANTITY {
        return Err(MERGE);
    }
    let merged = match merge {
        Merge::Plan => {
            let (Some(keep), Some(drop)) = (&kept.ingredient, &dropped.ingredient) else {
                return Err(MERGE);
            };
            let merged = merge_ingredients(tx, user, &list, keep, drop)?;
            generate(tx, user, id)?;
            merged
        }
        Merge::Add(more) => {
            let ingredient = kept.ingredient.as_ref().ok_or(MERGE)?;
            shopping::add_typed(tx, kept.id, more)?;
            Merged::IntoIngredient {
                ingredient: ingredient.id,
                more,
                dropped: take(tx, &list, dropped.id)?,
            }
        }
        Merge::Set(total) => {
            let kept = list.user_items.iter().find(|i| i.id == kept.id);
            let kept = kept.ok_or(MERGE)?;
            let (quantity, unit) = kept.quantity.as_ref().ok_or(MERGE)?;
            let sql = "UPDATE shopping_user_items SET quantity = ?, quantity_text = ? WHERE id = ?";
            exec(tx, sql, params![total, quantity_text(total, unit), kept.id])?;
            Merged::IntoItem {
                item: kept.id,
                quantity: *quantity,
                text: kept.quantity_text.clone(),
                dropped: take(tx, &list, dropped.id)?,
            }
        }
    };
    Ok(MergeUndo { list: id, merged })
}

/// Takes an item added by hand off its list.
fn take(tx: &Write<'_>, list: &ListFull, id: i64) -> Result<Dropped> {
    let item = list.user_items.iter().find(|i| i.id == id).ok_or(MERGE)?;
    let sql = "DELETE FROM shopping_user_items WHERE id = ? RETURNING sort_order, created_at";
    let row = first(tx, sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (sort_order, created_at) = row.ok_or(MERGE)?;
    Ok(Dropped {
        item: item.clone(),
        sort_order,
        created_at,
    })
}

/// Rewrites the rows of the weeks that use `drop`, and what each person eats of them (DV-49). A meal
/// with cheats is already eaten: it stays.
fn merge_ingredients(
    tx: &Write<'_>,
    user: UserId,
    list: &ListFull,
    keep: &nutrition::Ingredient,
    drop: &nutrition::Ingredient,
) -> Result<Merged> {
    let id = list.list.id;
    let sql = "SELECT to_ingredient_id FROM shopping_list_merges WHERE shopping_list_id = ? AND from_ingredient_id = ?";
    let before = first(tx, sql, [id, drop.id], |r| r.get(0))?;
    let sql = "SELECT from_ingredient_id FROM shopping_list_merges
               WHERE shopping_list_id = ? AND to_ingredient_id = ? ORDER BY from_ingredient_id";
    let retargeted = all(tx, sql, [id, drop.id], |r| r.get(0))?;
    let sql = "INSERT OR REPLACE INTO shopping_list_merges (shopping_list_id, from_ingredient_id, to_ingredient_id)
               VALUES (?, ?, ?)";
    exec(tx, sql, [id, drop.id, keep.id])?;
    let sql = "UPDATE shopping_list_merges SET to_ingredient_id = ? WHERE shopping_list_id = ? AND to_ingredient_id = ?";
    exec(tx, sql, [keep.id, id, drop.id])?;

    let last = list
        .list
        .monday
        .saturating_add((7 * (list.list.weeks - 1)).days());
    let sql = "SELECT mi.id, mi.quantity, mi.quantity_unit FROM meal_items mi
               JOIN meals m ON m.id = mi.meal_id
               JOIN weekly_plans p ON p.id = m.weekly_plan_id
               WHERE p.user_id = ? AND mi.ingredient_id = ? AND substr(p.week_start, 1, 10) BETWEEN ? AND ?
                 AND NOT EXISTS (SELECT 1 FROM meal_cheat_items c WHERE c.meal_id = mi.meal_id)
               ORDER BY mi.id";
    let (monday, last) = (list.list.monday.to_string(), last.to_string());
    let rows = all(tx, sql, params![user.get(), drop.id, monday, last], |r| {
        let unit: String = r.get(2)?;
        let (factor, merged_unit) = if unit == "pz" {
            let (factor, unit) = plan_row(1.0, keep, drop);
            (factor, unit.to_string())
        } else {
            (1.0, unit.clone())
        };
        Ok(PlanRow {
            id: r.get(0)?,
            quantity: number(r, 1)?,
            unit,
            merged_unit,
            factor,
        })
    })?;
    let sql =
        "UPDATE meal_items SET ingredient_id = ?, quantity = ?, quantity_unit = ? WHERE id = ?";
    for row in &rows {
        let quantity = if row.unit == "pz" {
            plan_row(row.quantity, keep, drop).0
        } else {
            row.quantity
        };
        exec(tx, sql, params![keep.id, quantity, row.merged_unit, row.id])?;
        household::convert_quantities(tx, row.id, row.factor)?;
    }
    let dropped = list.items.iter().find(|i| i.ingredient.id == drop.id);
    let kept = list.items.iter().find(|i| i.ingredient.id == keep.id);
    Ok(Merged::Plan {
        by_hand: dropped.map(|i| i.by_hand).unwrap_or_default(),
        to_by_hand: kept.map(|i| i.by_hand).unwrap_or_default(),
        from: drop.id,
        to: keep.id,
        before,
        retargeted,
        rows,
    })
}

/// Puts back what [`merge`] changed in this list. A row of the plan that holds another ingredient by
/// now stays as it is. An item typed by hand is taken off the quantity its row has now, so what was
/// changed after the merge stays (DV-50); `Invalid` when the row holds less than that, or counts in
/// another unit. Of two ingredients, `Invalid` when the list does not remember the merge any more,
/// as after an undo. Of an item added by hand a second undo cannot be told from the first: whoever
/// keeps `undo` must drop it in the transaction that runs this.
pub fn undo_merge(tx: &Write<'_>, user: UserId, id: i64, undo: &MergeUndo) -> Result<()> {
    if undo.list != id {
        return Err(MERGE);
    }
    let list = shopping::load(tx, user, id)?;
    match &undo.merged {
        Merged::Plan {
            from,
            to,
            before,
            retargeted,
            rows,
            by_hand,
            to_by_hand,
        } => {
            let sql = "SELECT 1 FROM shopping_list_merges
                       WHERE shopping_list_id = ? AND from_ingredient_id = ? AND to_ingredient_id = ?";
            first(tx, sql, [id, *from, *to], |_| Ok(()))?.ok_or(MERGE)?;
            for row in rows {
                let sql =
                    "SELECT mi.quantity_unit FROM meal_items mi JOIN meals m ON m.id = mi.meal_id
                           JOIN weekly_plans p ON p.id = m.weekly_plan_id
                           WHERE mi.id = ? AND mi.ingredient_id = ? AND p.user_id = ?";
                let unit: Option<String> = first(tx, sql, [row.id, *to, user.get()], |r| r.get(0))?;
                let Some(unit) = unit else {
                    continue;
                };
                let sql = "UPDATE meal_items SET ingredient_id = ?, quantity = ?, quantity_unit = ? WHERE id = ?";
                exec(tx, sql, params![from, row.quantity, row.unit, row.id])?;
                if unit == row.merged_unit {
                    household::convert_quantities(tx, row.id, 1.0 / row.factor)?;
                } else {
                    // Set by hand after the merge, in a unit the row does not have any more.
                    weeks::forget_quantities(tx, row.id)?;
                }
            }
            let sql = "DELETE FROM shopping_list_merges WHERE shopping_list_id = ? AND from_ingredient_id = ?";
            exec(tx, sql, [id, *from])?;
            if let Some(before) = before {
                let sql = "INSERT INTO shopping_list_merges (shopping_list_id, from_ingredient_id, to_ingredient_id)
                           VALUES (?, ?, ?)";
                exec(tx, sql, [id, *from, *before])?;
            }
            let sql = "UPDATE shopping_list_merges SET to_ingredient_id = ?
                       WHERE shopping_list_id = ? AND from_ingredient_id = ?";
            for other in retargeted {
                exec(tx, sql, [*from, id, *other])?;
            }
            let split = (*from, *to, *by_hand, *to_by_hand);
            work_out(tx, user, id, Some(split))
        }
        Merged::IntoIngredient {
            ingredient,
            more,
            dropped,
        } => {
            // By ingredient: working the list out again changes the ids of its rows.
            let mut items = list.items.iter();
            let row = items.find(|i| i.ingredient.id == *ingredient);
            // Without changes by hand it does not hold the item any more.
            if let Some(row) = row.filter(|r| r.by_hand != ByHand::default()) {
                let left = row.quantity - more;
                let needed = row.quantity - row.by_hand.change;
                if left > 0.005 {
                    shopping::add_typed(tx, row.id, -more)?;
                } else if left > -0.005 && needed <= 0.0 {
                    let sql = "DELETE FROM shopping_list_items WHERE id = ?";
                    exec(tx, sql, [row.id])?;
                } else {
                    return Err(MERGE);
                }
            }
            put_back(tx, id, dropped)
        }
        Merged::IntoItem {
            item,
            quantity,
            text,
            dropped,
        } => {
            if let Some(kept) = list.user_items.iter().find(|i| i.id == *item) {
                let (Some((now, unit)), Some((merged, merged_unit))) =
                    (&kept.quantity, &dropped.item.quantity)
                else {
                    return Err(MERGE);
                };
                // Rounded as the merge does.
                let round = |q: f64| (q * 1000.0).round() / 1000.0;
                let left = round(now - merged);
                if unit != merged_unit || left <= 0.0 {
                    return Err(MERGE);
                }
                let (left, text) = if left == round(*quantity) {
                    (*quantity, text.clone())
                } else {
                    (left, quantity_text(left, unit))
                };
                let sql =
                    "UPDATE shopping_user_items SET quantity = ?, quantity_text = ? WHERE id = ?";
                exec(tx, sql, params![left, some(&text), item])?;
            }
            put_back(tx, id, dropped)
        }
    }
}

/// The item gets a new id.
fn put_back(tx: &Write<'_>, list: i64, dropped: &Dropped) -> Result<()> {
    let item = &dropped.item;
    let (quantity, unit) = item.quantity.as_ref().map(|(q, u)| (*q, u)).unzip();
    let sql = "INSERT INTO shopping_user_items (shopping_list_id, description, quantity_text, quantity, unit,
                                                checked, ignored, sort_order, created_at)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)";
    let params = params![
        list,
        item.description,
        some(&item.quantity_text),
        quantity,
        unit,
        item.checked,
        item.ignored,
        dropped.sort_order,
        dropped.created_at
    ];
    exec(tx, sql, params)?;
    Ok(())
}
