//! The recipes, their ingredients and their photos.
//!
//! A user sees their own recipes and the public ones that are no draft: any other one of another is as
//! if it did not exist (DV-180). The demo build narrows the public ones to a
//! group of visitors; that condition comes with it (P13).

use std::collections::HashMap;

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::Macros;
use nutreek_domain::replacement;
use nutreek_domain::text::{required, same_fold};
use rusqlite::{Connection, Row, params};
use sha2::{Digest, Sha256};

use crate::error::found;
use crate::ingredients::{self, Ingredient, ingredient};
use crate::row::{all, exec, first, hex, insert, json, macros, number, positive, time, value};
use crate::{Constraint, Error, Result, What, Write};

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub description: Option<String>,
    pub servings: i64,
    pub is_public: bool,
    /// A copy that still has to change to be kept.
    pub is_draft: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub ingredient: Ingredient,
    pub quantity: f64,
    /// "g", "ml" or "pz".
    pub unit: String,
}

#[derive(Clone, Debug)]
pub struct RecipeFull {
    pub recipe: Recipe,
    pub author: String,
    pub items: Vec<Item>,
}

impl RecipeFull {
    /// The macros of all its servings.
    pub fn total(&self) -> Macros {
        let rows = self.items.iter().map(|i| {
            let food = &i.ingredient.food;
            food.macros(food.grams(i.quantity, i.unit == "pz"))
        });
        Macros::total(rows)
    }

    pub fn per_serving(&self) -> Macros {
        self.total().per_serving(self.recipe.servings)
    }

    /// For [`same_content`].
    fn content(&self) -> Vec<(i64, f64, bool)> {
        let items = self.items.iter();
        items
            .map(|i| (i.ingredient.food.id, i.quantity, i.unit == "pz"))
            .collect()
    }
}

/// What a form can set.
#[derive(Clone, Copy, Debug)]
pub struct Values<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub servings: i64,
    pub is_public: bool,
}

/// A place that keeps a recipe from being deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    pub recipe: String,
    /// The day of a meal eaten instead of the plan, YYYY-MM-DD; empty for a nutrition plan.
    pub day: String,
    /// The name of the nutrition plan, and of its meal.
    pub plan: String,
    pub meal: String,
    /// Of another account: the three above are empty.
    pub is_other: bool,
}

fn recipe(r: &Row<'_>) -> rusqlite::Result<Recipe> {
    Ok(Recipe {
        id: r.get(0)?,
        user_id: r.get(1)?,
        name: r.get(2)?,
        description: r.get(3)?,
        servings: r.get(4)?,
        is_public: r.get(5)?,
        is_draft: r.get(6)?,
        created_at: time(r, 7)?,
        updated_at: time(r, 8)?,
    })
}

/// Fails unless the user can put the recipe in a meal: one of theirs, or a public one that is no draft.
pub(crate) fn visible(c: &Connection, user: UserId, id: i64) -> Result<()> {
    let sql =
        "SELECT 1 FROM recipes WHERE id = ? AND (user_id = ? OR is_public = 1 AND is_draft = 0)";
    let row = first(c, sql, [id, user.get()], |_| Ok(()))?;
    row.ok_or(Error::NotFound(What::Recipe))
}

/// Fails unless the recipe is the user's: `Forbidden` for one of another that they can read.
pub fn own(c: &Connection, user: UserId, id: i64) -> Result<()> {
    visible(c, user, id)?;
    let sql = "SELECT user_id = ? FROM recipes WHERE id = ?";
    if value(c, sql, [user.get(), id])? {
        Ok(())
    } else {
        Err(Error::Forbidden(What::Recipe))
    }
}

/// As many as an account may have, and as many ingredients as a recipe may (DV-184).
pub const MAX: i64 = 2000;
pub const MAX_ITEMS: i64 = 200;

fn room(tx: &Write<'_>, user: UserId) -> Result<()> {
    if count(tx, user)? >= MAX {
        return Err(Error::TooMany(What::Recipe));
    }
    Ok(())
}

fn touch(tx: &Write<'_>, id: i64) -> Result<()> {
    let sql = "UPDATE recipes SET updated_at = CURRENT_TIMESTAMP WHERE id = ?";
    exec(tx, sql, [id])?;
    Ok(())
}

pub fn create(tx: &Write<'_>, user: UserId, v: &Values<'_>) -> Result<i64> {
    room(tx, user)?;
    let sql = "INSERT INTO recipes (user_id, name, description, servings, is_public) VALUES (?, ?, ?, ?, ?)";
    let servings = v.servings.max(1);
    let params = params![
        user.get(),
        v.name.trim(),
        v.description,
        servings,
        v.is_public
    ];
    insert(tx, sql, params).map_err(|e| e.taken(What::Recipe))
}

/// A draft is refused: a change of its ingredients keeps it first.
pub fn update(tx: &Write<'_>, user: UserId, id: i64, v: &Values<'_>) -> Result<()> {
    own(tx, user, id)?;
    let full = get(tx, user, id)?;
    if full.recipe.is_draft {
        let same = same_content(tx, user, &full.content(), Some(id))?;
        return Err(Error::Draft(same));
    }
    let sql = "UPDATE recipes SET name = ?, description = ?, servings = ?, is_public = ?,
                   updated_at = CURRENT_TIMESTAMP WHERE id = ?";
    let params = params![
        v.name.trim(),
        v.description,
        v.servings.max(1),
        v.is_public,
        id
    ];
    exec(tx, sql, params).map_err(|e| e.taken(What::Recipe))?;
    Ok(())
}

/// `Held` for a recipe in [`holds`]. The planned meals lose the recipe.
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    own(tx, user, id)?;
    delete_all(tx, user, &[id])?;
    Ok(())
}

/// Deletes those of `ids` that are the user's; returns how many. One that is `Held` keeps them all.
pub fn delete_all(tx: &Write<'_>, user: UserId, ids: &[i64]) -> Result<usize> {
    let holds = holds(tx, user, ids)?;
    if !holds.is_empty() {
        return Err(Error::Held(holds));
    }
    let sql = "DELETE FROM recipes WHERE id IN (SELECT value FROM json_each(?)) AND user_id = ?";
    exec(tx, sql, params![json(ids), user.get()])
}

/// What keeps those of `ids` that are the user's from being deleted.
pub fn holds(c: &Connection, user: UserId, ids: &[i64]) -> Result<Vec<Hold>> {
    let sql = "SELECT rc.name, CASE WHEN wp.user_id = rc.user_id THEN date(wp.week_start, '+' || m.day_of_week || ' days') ELSE '' END,
                      '', '', wp.user_id != rc.user_id
               FROM meal_cheat_items c
               JOIN recipes rc ON rc.id = c.recipe_id
               JOIN meals m ON m.id = c.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
               WHERE rc.user_id = ?1 AND rc.id IN (SELECT value FROM json_each(?2))
               UNION
               SELECT rc.name, '', CASE WHEN np.user_id = rc.user_id THEN np.name ELSE '' END,
                      CASE WHEN np.user_id = rc.user_id THEN t.name ELSE '' END, np.user_id != rc.user_id
               FROM nutritionist_meal_items i
               JOIN recipes rc ON rc.id = i.recipe_id
               JOIN nutritionist_meal_variations v ON v.id = i.variation_id
               JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
               JOIN nutritionist_plans np ON np.id = t.plan_id
               WHERE rc.user_id = ?1 AND rc.id IN (SELECT value FROM json_each(?2))
               ORDER BY 1, 5, 2, 3, 4";
    all(c, sql, params![user.get(), json(ids)], |r| {
        Ok(Hold {
            recipe: r.get(0)?,
            day: r.get(1)?,
            plan: r.get(2)?,
            meal: r.get(3)?,
            is_other: r.get(4)?,
        })
    })
}

/// A recipe with its ingredients: the user's, or a public one.
pub fn get(c: &Connection, user: UserId, id: i64) -> Result<RecipeFull> {
    visible(c, user, id)?;
    let sql = "SELECT r.id, r.user_id, r.name, r.description, r.servings, r.is_public, r.is_draft,
                      r.created_at, r.updated_at, u.display_name
               FROM recipes r JOIN users u ON u.id = r.user_id WHERE r.id = ?";
    let row = first(c, sql, [id], |r| Ok((recipe(r)?, r.get(9)?)))?;
    let (recipe, author) = row.ok_or(Error::NotFound(What::Recipe))?;
    let sql = concat!(
        "SELECT ri.id, ri.quantity, ri.quantity_unit, ",
        ingredients::columns!(),
        " FROM recipe_ingredients ri JOIN ingredients i ON i.id = ri.ingredient_id
          WHERE ri.recipe_id = ? ORDER BY ri.sort_order, ri.id"
    );
    let items = all(c, sql, [id], |r| {
        Ok(Item {
            id: r.get(0)?,
            quantity: number(r, 1)?,
            unit: r.get(2)?,
            ingredient: ingredient(r, 3)?,
        })
    })?;
    Ok(RecipeFull {
        recipe,
        author,
        items,
    })
}

/// The recipes the user can put in a meal, but their drafts, by name.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<Recipe>> {
    let sql = "SELECT id, user_id, name, description, servings, is_public, is_draft, created_at, updated_at
               FROM recipes WHERE is_draft = 0 AND (user_id = ? OR is_public = 1) ORDER BY name COLLATE NOCASE";
    all(c, sql, [user.get()], recipe)
}

/// The recipes of the user, with their drafts, by name.
pub(crate) fn owned(c: &Connection, user: UserId) -> Result<Vec<Recipe>> {
    let sql = "SELECT id, user_id, name, description, servings, is_public, is_draft, created_at, updated_at
               FROM recipes WHERE user_id = ? ORDER BY name COLLATE NOCASE, id";
    all(c, sql, [user.get()], recipe)
}

/// The macros of a serving of each recipe of [`list`].
pub fn per_serving(c: &Connection, user: UserId) -> Result<HashMap<i64, Macros>> {
    // Pieces count by their weight, as `Ingredient::grams`.
    macro_rules! sum {
        ($per_100:literal) => {
            concat!(
                "COALESCE(SUM((CASE WHEN ri.quantity_unit = 'pz' AND i.unit_weight_g > 0
                     THEN ri.quantity * i.unit_weight_g ELSE ri.quantity END) * ",
                $per_100,
                "), 0) / 100.0"
            )
        };
    }
    let sql = concat!(
        "SELECT r.id, r.servings, ",
        sum!("i.kcal_per_100"),
        ", ",
        sum!("i.protein_per_100"),
        ", ",
        sum!("i.carbs_per_100"),
        ", ",
        sum!("i.fat_per_100"),
        " FROM recipes r
          LEFT JOIN recipe_ingredients ri ON ri.recipe_id = r.id
          LEFT JOIN ingredients i ON i.id = ri.ingredient_id
          WHERE r.is_draft = 0 AND (r.user_id = ? OR r.is_public = 1)
          GROUP BY r.id, r.servings"
    );
    let rows = all(c, sql, [user.get()], |r| {
        let (id, servings): (i64, i64) = (r.get(0)?, r.get(1)?);
        // A total of huge numbers, as data of Go may hold, is infinite: that recipe has none, the
        // others keep theirs (DV-151).
        for column in 2..6 {
            if !r.get::<_, f64>(column)?.is_finite() {
                return Ok(None);
            }
        }
        Ok(Some((id, macros(r, 2)?.per_serving(servings))))
    })?;
    Ok(rows.into_iter().flatten().collect())
}

/// Adds an ingredient at the end of a recipe.
pub fn add_item(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    ingredient: i64,
    quantity: f64,
    unit: &str,
) -> Result<i64> {
    own(tx, user, id)?;
    let quantity = positive(quantity)?;
    let sql = "SELECT count(*) FROM recipe_ingredients WHERE recipe_id = ?";
    if value::<i64>(tx, sql, [id])? >= MAX_ITEMS {
        return Err(Error::TooMany(What::Item));
    }
    let unit = ingredients::stored_unit(tx, unit, ingredient)?;
    let sql = "INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, quantity_unit, sort_order)
               VALUES (?1, ?2, ?3, ?4,
                       (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM recipe_ingredients WHERE recipe_id = ?1))";
    let item = insert(tx, sql, params![id, ingredient, quantity, unit])?;
    touch(tx, id)?;
    Ok(item)
}

pub fn update_item(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    item: i64,
    quantity: f64,
    unit: &str,
) -> Result<()> {
    let quantity = positive(quantity)?;
    let sql =
        "SELECT ri.ingredient_id FROM recipe_ingredients ri JOIN recipes r ON r.id = ri.recipe_id
               WHERE ri.id = ? AND ri.recipe_id = ? AND r.user_id = ?";
    let ingredient = first(tx, sql, [item, id, user.get()], |r| r.get(0))?;
    let ingredient = ingredient.ok_or(Error::NotFound(What::Item))?;
    let unit = ingredients::stored_unit(tx, unit, ingredient)?;
    let sql = "UPDATE recipe_ingredients SET quantity = ?, quantity_unit = ? WHERE id = ?";
    exec(tx, sql, params![quantity, unit, item])?;
    touch(tx, id)
}

/// Puts another ingredient in a row, which keeps its place.
pub fn replace_item(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    item: i64,
    ingredient: i64,
    quantity: f64,
    unit: &str,
) -> Result<()> {
    let quantity = positive(quantity)?;
    own(tx, user, id)?;
    ingredients::active(tx, ingredient)?;
    let unit = ingredients::stored_unit(tx, unit, ingredient)?;
    let sql = "UPDATE recipe_ingredients SET ingredient_id = ?, quantity = ?, quantity_unit = ?
               WHERE id = ? AND recipe_id = ?";
    let n = exec(tx, sql, params![ingredient, quantity, unit, item, id])?;
    found(n, What::Item)?;
    touch(tx, id)
}

pub fn remove_item(tx: &Write<'_>, user: UserId, item: i64) -> Result<()> {
    let sql = "DELETE FROM recipe_ingredients
               WHERE id = ? AND recipe_id IN (SELECT id FROM recipes WHERE user_id = ?)";
    found(exec(tx, sql, [item, user.get()])?, What::Item)
}

/// A change of the ingredients of a recipe.
#[derive(Clone, Copy, Debug)]
pub enum Edit<'a> {
    Add {
        ingredient: i64,
        quantity: f64,
        unit: &'a str,
    },
    Update {
        item: i64,
        quantity: f64,
        unit: &'a str,
    },
    /// The new ingredient weighs what the old one did.
    Replace {
        item: i64,
        ingredient: i64,
    },
    Remove {
        item: i64,
    },
}

/// Changes the ingredients of a recipe as its page does: `Same` when that makes it equal to another
/// recipe of the user. A draft that changes is a recipe as the others from then on.
pub fn edit(tx: &Write<'_>, user: UserId, id: i64, change: Edit<'_>) -> Result<()> {
    own(tx, user, id)?;
    let full = get(tx, user, id)?;
    let row = |item| {
        let row = full.items.iter().find(|i| i.id == item);
        row.ok_or(Error::NotFound(What::Item))
    };
    match change {
        Edit::Add {
            ingredient,
            quantity,
            unit,
        } => {
            add_item(tx, user, id, ingredient, quantity, unit)?;
        }
        Edit::Update {
            item,
            quantity,
            unit,
        } => {
            let row = row(item)?;
            let stored = ingredients::stored_unit(tx, unit, row.ingredient.food.id)?;
            if quantity == row.quantity && stored == row.unit {
                return Ok(());
            }
            update_item(tx, user, id, item, quantity, unit)?;
        }
        Edit::Replace { item, ingredient } => {
            let row = row(item)?;
            let old = &row.ingredient.food;
            if old.id == ingredient {
                return Ok(());
            }
            let (quantity, unit) = replacement::quantity(row.quantity, &row.unit, Some(old));
            replace_item(tx, user, id, item, ingredient, quantity, &unit.to_string())?;
        }
        Edit::Remove { item } => {
            row(item)?;
            remove_item(tx, user, item)?;
        }
    }
    let content = get(tx, user, id)?.content();
    if let Some(other) = same_content(tx, user, &content, Some(id))? {
        return Err(Error::Same(other));
    }
    confirm_draft(tx, user, id)
}

/// With the drafts.
pub fn count(c: &Connection, user: UserId) -> Result<i64> {
    let sql = "SELECT count(*) FROM recipes WHERE user_id = ?";
    value(c, sql, [user.get()])
}

/// Whether the user has a recipe with this name, in any case, besides `except`.
pub fn name_exists(c: &Connection, user: UserId, name: &str, except: Option<i64>) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM recipes
               WHERE user_id = ? AND name = ? COLLATE NOCASE AND id IS NOT ?)";
    value(c, sql, params![user.get(), name.trim(), except])
}

/// The rows of planned meals, of any account, that hold each of the user's recipes; recipes without
/// any are absent.
pub fn meal_uses(c: &Connection, user: UserId) -> Result<HashMap<i64, i64>> {
    let sql =
        "SELECT mi.recipe_id, COUNT(*) FROM meal_items mi JOIN recipes r ON r.id = mi.recipe_id
               WHERE r.user_id = ? GROUP BY mi.recipe_id";
    let rows = all(c, sql, [user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.into_iter().collect())
}

/// The name of another recipe of the user with exactly these ingredients, quantities and pieces, in
/// any order; the oldest of more.
///
/// It runs while the writer is held, and an account may have many long recipes that differ in a row: it
/// reads only those as long, a row at a time, and leaves one at the first row that `items` has not.
pub fn same_content(
    c: &Connection,
    user: UserId,
    items: &[(i64, f64, bool)],
    except: Option<i64>,
) -> Result<Option<String>> {
    if items.is_empty() {
        return Ok(None);
    }
    // Two rows are the same with the same ingredient, both in pieces or neither, and the same quantity
    // to three decimals. `kinds` has the kind of each of `items`, `wanted` how many there are of each.
    let key = |(id, quantity, pieces): (i64, f64, bool)| (id, format!("{quantity:.3}"), pieces);
    let mut known = HashMap::new();
    let mut wanted = Vec::new();
    let mut kinds = Vec::new();
    for item in items {
        let kind = *known.entry(key(*item)).or_insert(wanted.len());
        if kind == wanted.len() {
            wanted.push(0);
        }
        wanted[kind] += 1;
        kinds.push(kind);
    }
    let mut recipes = c.prepare_cached(
        "SELECT id FROM recipes WHERE user_id = ? AND id IS NOT ?
             AND (SELECT count(*) FROM recipe_ingredients WHERE recipe_id = recipes.id) = ?
         ORDER BY id",
    )?;
    let mut contents = c.prepare_cached(
        "SELECT ingredient_id, quantity, quantity_unit = 'pz' FROM recipe_ingredients
         WHERE recipe_id = ? ORDER BY id",
    )?;
    let mut recipes = recipes.query(params![user.get(), except, items.len() as i64])?;
    'recipes: while let Some(recipe) = recipes.next()? {
        let recipe: i64 = recipe.get(0)?;
        let mut left = wanted.clone();
        let mut at = 0;
        let mut rows = contents.query([recipe])?;
        while let Some(r) = rows.next()? {
            let row = (r.get(0)?, number(r, 1)?, r.get(2)?);
            // A copy has its rows in the same order: most need no key.
            let kind = if items.get(at) == Some(&row) {
                Some(kinds[at])
            } else {
                known.get(&key(row)).copied()
            };
            let Some(kind) = kind.filter(|kind| left[*kind] > 0) else {
                continue 'recipes;
            };
            left[kind] -= 1;
            at += 1;
        }
        return value(c, "SELECT name FROM recipes WHERE id = ?", [recipe]).map(Some);
    }
    Ok(None)
}

/// Copies a recipe the user can read, with its ingredients and photo, as a private draft of theirs.
/// `Same` when the name is that of the recipe. Go gives the copy the visibility of its source (DV-204).
pub fn duplicate(tx: &Write<'_>, user: UserId, id: i64, name: &str) -> Result<i64> {
    let name = required(name, NAME_MAX).ok_or(Error::Invalid("name"))?;
    let source = get(tx, user, id)?.recipe.name;
    if same_fold(name, &source) {
        return Err(Error::Same(source));
    }
    room(tx, user)?;
    let sql = "INSERT INTO recipes (user_id, name, description, servings, is_public, is_draft)
               SELECT ?, ?, description, servings, 0, 1 FROM recipes WHERE id = ?";
    let copy = insert(tx, sql, params![user.get(), name, id]).map_err(|e| e.taken(What::Recipe))?;
    copy_contents(tx, id, copy)?;
    Ok(copy)
}

fn copy_contents(tx: &Write<'_>, from: i64, to: i64) -> Result<()> {
    let sql = "INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, sort_order, quantity_unit)
               SELECT ?, ingredient_id, quantity, sort_order, quantity_unit
               FROM recipe_ingredients WHERE recipe_id = ?";
    exec(tx, sql, [to, from])?;
    let sql = "INSERT INTO recipe_photos (recipe_id, photo, thumb, etag)
               SELECT ?, photo, thumb, etag FROM recipe_photos WHERE recipe_id = ?";
    exec(tx, sql, [to, from])?;
    Ok(())
}

/// The longest name the app can save again.
const NAME_MAX: usize = 200;

/// Gives `user` a private copy of a recipe their meals use, with " (2)", " (3)", ... after a name they
/// have already. They could never read the description or the photo of a private one: they get neither.
pub(crate) fn copy_to(tx: &Write<'_>, id: i64, user: i64, name: &str) -> Result<i64> {
    let sql = "INSERT INTO recipes (user_id, name, description, servings, is_public, is_draft, created_at, updated_at)
               SELECT ?, ?, CASE WHEN is_public = 1 THEN description END, servings, 0, is_draft, created_at, updated_at
               FROM recipes WHERE id = ?";
    let mut new_name = name.to_owned();
    let mut n = 2;
    let copy = loop {
        match insert(tx, sql, params![user, new_name, id]) {
            Err(Error::Constraint(Constraint::Unique, _)) => {
                let suffix = format!(" ({n})");
                let kept = name.chars().take(NAME_MAX - suffix.len());
                new_name = kept.chain(suffix.chars()).collect();
                n += 1;
            }
            other => break other?,
        }
    };
    copy_contents(tx, id, copy)?;
    let sql = "DELETE FROM recipe_photos WHERE recipe_id = ?
               AND (SELECT is_public FROM recipes WHERE id = ?) = 0";
    exec(tx, sql, [copy, id])?;
    Ok(copy)
}

/// Keeps a draft: it is a recipe as the others from now on.
pub fn confirm_draft(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "UPDATE recipes SET is_draft = 0, updated_at = CURRENT_TIMESTAMP
               WHERE id = ? AND user_id = ? AND is_draft = 1";
    exec(tx, sql, [id, user.get()])?;
    Ok(())
}

/// Saves the photo and its small version, both JPEG.
pub fn set_photo(tx: &Write<'_>, user: UserId, id: i64, photo: &[u8], thumb: &[u8]) -> Result<()> {
    own(tx, user, id)?;
    let etag = hex(&Sha256::digest(photo)[..8]);
    let sql = "INSERT INTO recipe_photos (recipe_id, photo, thumb, etag) VALUES (?, ?, ?, ?)
               ON CONFLICT (recipe_id) DO UPDATE SET photo = excluded.photo, thumb = excluded.thumb,
                   etag = excluded.etag, updated_at = CURRENT_TIMESTAMP";
    exec(tx, sql, params![id, photo, thumb, etag])?;
    Ok(())
}

pub fn delete_photo(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    own(tx, user, id)?;
    exec(tx, "DELETE FROM recipe_photos WHERE recipe_id = ?", [id])?;
    Ok(())
}

/// The photo, or its small version, and its ETag. The recipe must be one the user can read.
pub fn photo(c: &Connection, user: UserId, id: i64, thumb: bool) -> Result<(Vec<u8>, String)> {
    let sql = "SELECT iif(?, p.thumb, p.photo), p.etag FROM recipe_photos p JOIN recipes r ON r.id = p.recipe_id
               WHERE p.recipe_id = ? AND (r.user_id = ? OR r.is_public = 1 AND r.is_draft = 0)";
    let photo = first(c, sql, params![thumb, id, user.get()], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    photo.ok_or(Error::NotFound(What::Photo))
}

/// The ETag of the photo of a recipe the user can read, if it has one.
pub fn photo_etag(c: &Connection, user: UserId, id: i64) -> Result<Option<String>> {
    visible(c, user, id)?;
    let sql = "SELECT etag FROM recipe_photos WHERE recipe_id = ?";
    first(c, sql, [id], |r| r.get(0))
}

/// The ETags of the photos of the recipes of [`list`]; those without a photo are absent.
pub fn photo_etags(c: &Connection, user: UserId) -> Result<HashMap<i64, String>> {
    let sql = "SELECT p.recipe_id, p.etag FROM recipe_photos p JOIN recipes r ON r.id = p.recipe_id
               WHERE r.is_draft = 0 AND (r.user_id = ? OR r.is_public = 1)";
    let rows = all(c, sql, [user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.into_iter().collect())
}
