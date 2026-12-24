//! What ties a shopping list to the weeks it covers: working out the needs, and merging two rows. Each
//! is one transaction, the new rows of the list included.

use std::collections::{BTreeMap, HashMap};

use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::household::{Person, ratio};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition;
use nutreek_domain::shopping::{self as rules, Merge, Needs, plan_row, stays_checked};
use nutreek_domain::stores::Measure;
use rusqlite::params;

use crate::row::{all, exec, first, number, some};
use crate::shopping::{self, ListFull, NewItem, RowKey, Share, UserItem, quantity_text};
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
/// quantity is the same, and set aside whatever it becomes. A week the user never opened needs
/// nothing, and is not made (DV-09).
pub fn generate(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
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
        let monday = old.list.monday.saturating_add((7 * n).days());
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

    let old: HashMap<i64, _> = old.items.iter().map(|i| (i.ingredient.id, i)).collect();
    let items: Vec<_> = needs
        .totals
        .iter()
        .map(|(ingredient, quantity)| {
            let old = old.get(ingredient);
            NewItem {
                ingredient: *ingredient,
                quantity: *quantity,
                checked: old.is_some_and(|i| i.checked && stays_checked(i.quantity, *quantity)),
                ignored: old.is_some_and(|i| i.ignored),
            }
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
#[derive(Clone, Debug, PartialEq)]
pub struct MergeUndo {
    pub list: i64,
    pub merged: Merged,
}

#[derive(Clone, Debug, PartialEq)]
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
    },
    /// An item added by hand went into the row of an ingredient, which had this quantity.
    IntoIngredient {
        ingredient: i64,
        quantity: f64,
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
#[derive(Clone, Debug, PartialEq)]
pub struct PlanRow {
    pub id: i64,
    pub quantity: f64,
    pub unit: String,
}

/// The item that went.
#[derive(Clone, Debug, PartialEq)]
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
/// `Invalid` when the two do not add up.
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
    let merged = match rules::merge(&kept, &dropped).ok_or(MERGE)? {
        Merge::Plan => {
            let (Some(keep), Some(drop)) = (&kept.ingredient, &dropped.ingredient) else {
                return Err(MERGE);
            };
            let merged = merge_ingredients(tx, user, &list, keep, drop)?;
            generate(tx, user, id)?;
            merged
        }
        Merge::Add(more) => {
            let (Some(ingredient), Some((quantity, _))) = (&kept.ingredient, kept.quantity) else {
                return Err(MERGE);
            };
            let sql =
                "UPDATE shopping_list_items SET total_quantity = total_quantity + ? WHERE id = ?";
            exec(tx, sql, params![more, kept.id])?;
            Merged::IntoIngredient {
                ingredient: ingredient.id,
                quantity,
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

/// Rewrites the rows of the weeks that use `drop`. A meal with cheats is already eaten: it stays.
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
        Ok(PlanRow {
            id: r.get(0)?,
            quantity: number(r, 1)?,
            unit: r.get(2)?,
        })
    })?;
    let sql =
        "UPDATE meal_items SET ingredient_id = ?, quantity = ?, quantity_unit = ? WHERE id = ?";
    for row in &rows {
        let (quantity, unit) = if row.unit == "pz" {
            let (quantity, unit) = plan_row(row.quantity, keep, drop);
            (quantity, unit.to_string())
        } else {
            (row.quantity, row.unit.clone())
        };
        exec(tx, sql, params![keep.id, quantity, unit, row.id])?;
    }
    Ok(Merged::Plan {
        from: drop.id,
        to: keep.id,
        before,
        retargeted,
        rows,
    })
}

/// Puts back what [`merge`] changed in this list. A row of the plan that holds another ingredient by
/// now stays as it is.
pub fn undo_merge(tx: &Write<'_>, user: UserId, id: i64, undo: &MergeUndo) -> Result<()> {
    if undo.list != id {
        return Err(MERGE);
    }
    shopping::get(tx, user, id)?;
    match &undo.merged {
        Merged::Plan {
            from,
            to,
            before,
            retargeted,
            rows,
        } => {
            let sql = "UPDATE meal_items SET ingredient_id = ?, quantity = ?, quantity_unit = ?
                       WHERE id = ? AND ingredient_id = ? AND meal_id IN
                       (SELECT m.id FROM meals m JOIN weekly_plans p ON p.id = m.weekly_plan_id WHERE p.user_id = ?)";
            for row in rows {
                let params = params![from, row.quantity, row.unit, row.id, to, user.get()];
                exec(tx, sql, params)?;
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
            generate(tx, user, id)
        }
        Merged::IntoIngredient {
            ingredient,
            quantity,
            dropped,
        } => {
            // By ingredient: working the list out again changes the ids of its rows.
            let sql = "UPDATE shopping_list_items SET total_quantity = ? WHERE ingredient_id = ? AND shopping_list_id = ?";
            exec(tx, sql, params![quantity, ingredient, id])?;
            put_back(tx, id, dropped)
        }
        Merged::IntoItem {
            item,
            quantity,
            text,
            dropped,
        } => {
            let sql = "UPDATE shopping_user_items SET quantity = ?, quantity_text = ? WHERE id = ? AND shopping_list_id = ?";
            exec(tx, sql, params![quantity, some(text), item, id])?;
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
