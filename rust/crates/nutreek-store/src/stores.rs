//! The shops a user searches for products, and the shop product behind an ingredient.

use std::collections::HashMap;

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::found;
use crate::row::{all, exec, first, insert, json, number, time, value};
use crate::{Error, Result, What, Write};

/// For each account.
pub const MAX_PLUGINS: i64 = 5;

/// How the address of a shop built in the app starts: `builtin://conad`.
const BUILTIN: &str = "builtin://";

#[derive(Clone)]
pub struct Plugin {
    pub id: i64,
    pub name: String,
    pub base_url: String,
    /// Sealed (`nutreek_domain::sealed`); "builtin" for a shop built in the app.
    pub token_sealed: String,
    pub enabled: bool,
}

impl Plugin {
    /// It has no address or token of its own to change.
    pub fn is_builtin(&self) -> bool {
        self.base_url.starts_with(BUILTIN)
    }
}

/// A place a search looks in.
#[derive(Clone)]
pub enum Source {
    OpenFoodFacts { enabled: bool },
    Plugin(Plugin),
}

/// A source in the order the user gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKey {
    OpenFoodFacts,
    Plugin(i64),
}

/// The product an ingredient was made from, with the last known price.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub ingredient_id: i64,
    pub plugin_id: i64,
    pub plugin_name: String,
    pub product: Product,
    pub checked_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub size_quantity: f64,
    pub size_unit: String,
    pub price_cents: Option<i64>,
    pub currency: String,
    pub available: bool,
}

const NOT_FOUND: Error = Error::NotFound(What::Plugin);

fn plugin(r: &Row<'_>) -> rusqlite::Result<Plugin> {
    Ok(Plugin {
        id: r.get(0)?,
        name: r.get(1)?,
        base_url: r.get(2)?,
        token_sealed: r.get(3)?,
        enabled: r.get(4)?,
    })
}

/// In the user's order.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<Plugin>> {
    let sql = "SELECT id, name, base_url, token_sealed, enabled FROM store_plugins
               WHERE user_id = ? ORDER BY position, id";
    all(c, sql, [user.get()], plugin)
}

pub fn get(c: &Connection, user: UserId, id: i64) -> Result<Plugin> {
    let sql = "SELECT id, name, base_url, token_sealed, enabled FROM store_plugins WHERE user_id = ? AND id = ?";
    first(c, sql, [user.get(), id], plugin)?.ok_or(NOT_FOUND)
}

/// Where a search looks, in the user's order.
pub fn sources(c: &Connection, user: UserId) -> Result<Vec<Source>> {
    let sql = "SELECT off_rank, off_enabled FROM users WHERE id = ?";
    let row = first(c, sql, [user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (rank, enabled): (i64, bool) = row.ok_or(Error::NotFound(What::User))?;
    let mut out: Vec<_> = list(c, user)?.into_iter().map(Source::Plugin).collect();
    let rank = usize::try_from(rank).unwrap_or(0).min(out.len());
    out.insert(rank, Source::OpenFoodFacts { enabled });
    Ok(out)
}

fn valid<'a>(name: &'a str, base_url: &str) -> Result<&'a str> {
    let name = name.trim();
    if (1..=60).contains(&name.chars().count()) && !base_url.is_empty() {
        Ok(name)
    } else {
        Err(Error::Invalid("shop"))
    }
}

fn set_off_rank(tx: &Write<'_>, user: UserId, rank: i64) -> Result<()> {
    crate::users::set(tx, user, "UPDATE users SET off_rank = ? WHERE id = ?", rank)
}

/// Adds a shop as the last source, after OpenFoodFacts too.
pub fn add(
    tx: &Write<'_>,
    user: UserId,
    name: &str,
    base_url: &str,
    token_sealed: &str,
) -> Result<i64> {
    let name = valid(name, base_url)?;
    if token_sealed.is_empty() {
        return Err(Error::Invalid("shop"));
    }
    let sql = "SELECT COUNT(*) FROM store_plugins WHERE user_id = ?";
    let have: i64 = value(tx, sql, [user.get()])?;
    if have >= MAX_PLUGINS {
        return Err(Error::Invalid("shop"));
    }
    let rank: i64 = value(tx, "SELECT off_rank FROM users WHERE id = ?", [user.get()])?;
    let sql = "INSERT INTO store_plugins (user_id, name, base_url, token_sealed, position)
               VALUES (?1, ?2, ?3, ?4, COALESCE((SELECT MAX(position) + 1 FROM store_plugins WHERE user_id = ?1), 0))";
    let id = insert(tx, sql, params![user.get(), name, base_url, token_sealed])
        .map_err(|e| e.taken(What::Plugin))?;
    set_off_rank(tx, user, rank.min(have))?;
    Ok(id)
}

/// Adds a shop built in the app. When it is there already, returns its id.
pub fn add_builtin(tx: &Write<'_>, user: UserId, key: &str, name: &str) -> Result<i64> {
    let base_url = format!("{BUILTIN}{key}");
    let sql = "SELECT id FROM store_plugins WHERE user_id = ? AND base_url = ?";
    match first(tx, sql, params![user.get(), base_url], |r| r.get(0))? {
        Some(id) => Ok(id),
        None => add(tx, user, name, &base_url, "builtin"),
    }
}

/// Changes a shop the user added; the token only when there is a new one.
pub fn update(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    name: &str,
    base_url: &str,
    token_sealed: Option<&str>,
) -> Result<()> {
    let name = valid(name, base_url)?;
    let sql =
        "UPDATE store_plugins SET name = ?, base_url = ?, token_sealed = COALESCE(?, token_sealed)
               WHERE user_id = ? AND id = ? AND base_url NOT LIKE 'builtin://%'";
    let params = params![name, base_url, token_sealed, user.get(), id];
    found(exec(tx, sql, params)?, What::Plugin)
}

pub fn set_enabled(tx: &Write<'_>, user: UserId, id: i64, on: bool) -> Result<()> {
    let sql = "UPDATE store_plugins SET enabled = ? WHERE user_id = ? AND id = ?";
    found(exec(tx, sql, params![on, user.get(), id])?, What::Plugin)
}

pub fn set_off_enabled(tx: &Write<'_>, user: UserId, on: bool) -> Result<()> {
    crate::users::set(
        tx,
        user,
        "UPDATE users SET off_enabled = ? WHERE id = ?",
        on,
    )
}

/// Removes a shop. The ingredients made from its products stay, without the link.
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let at = list(tx, user)?.iter().position(|p| p.id == id);
    let before = at.ok_or(NOT_FOUND)? as i64;
    let sql = "DELETE FROM store_plugins WHERE user_id = ? AND id = ?";
    exec(tx, sql, [user.get(), id])?;
    let sql = "UPDATE users SET off_rank = MAX(0, off_rank - 1) WHERE id = ? AND off_rank > ?";
    exec(tx, sql, [user.get(), before])?;
    Ok(())
}

/// Saves the order of the sources. Unknown ones are ignored and those left out go last: an old page
/// cannot lose one.
pub fn reorder(tx: &Write<'_>, user: UserId, keys: &[SourceKey]) -> Result<()> {
    let mut left: Vec<i64> = list(tx, user)?.iter().map(|p| p.id).collect();
    let mut order = Vec::new();
    let mut rank = None;
    for key in keys {
        match key {
            SourceKey::OpenFoodFacts => {
                rank.get_or_insert(order.len());
            }
            SourceKey::Plugin(id) => {
                if let Some(at) = left.iter().position(|l| l == id) {
                    order.push(left.remove(at));
                }
            }
        }
    }
    order.append(&mut left);
    let sql = "UPDATE store_plugins SET position = ? WHERE user_id = ? AND id = ?";
    for (i, id) in order.iter().enumerate() {
        exec(tx, sql, [i as i64, user.get(), *id])?;
    }
    set_off_rank(tx, user, rank.unwrap_or(order.len()) as i64)
}

pub fn prices_notice_hidden(c: &Connection, user: UserId) -> Result<bool> {
    let sql = "SELECT prices_notice_hidden FROM users WHERE id = ?";
    value(c, sql, [user.get()])
}

pub fn hide_prices_notice(tx: &Write<'_>, user: UserId) -> Result<()> {
    let sql = "UPDATE users SET prices_notice_hidden = ? WHERE id = ?";
    crate::users::set(tx, user, sql, true)
}

/// Records the product an ingredient was made from.
pub fn save_link(
    tx: &Write<'_>,
    user: UserId,
    ingredient: i64,
    plugin: i64,
    p: &Product,
) -> Result<()> {
    let sql = "INSERT INTO ingredient_store_products (user_id, ingredient_id, plugin_id, product_id, product_name,
                   size_qty, size_unit, price_cents, currency, available)
               SELECT ?1, ?2, id, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM store_plugins WHERE id = ?3 AND user_id = ?1
               ON CONFLICT (user_id, ingredient_id) DO UPDATE SET plugin_id = excluded.plugin_id,
                   product_id = excluded.product_id, product_name = excluded.product_name,
                   size_qty = excluded.size_qty, size_unit = excluded.size_unit,
                   price_cents = excluded.price_cents, currency = excluded.currency,
                   available = excluded.available, checked_at = CURRENT_TIMESTAMP";
    let params = params![
        user.get(),
        ingredient,
        plugin,
        p.id,
        p.name,
        p.size_quantity,
        p.size_unit,
        p.price_cents,
        p.currency,
        p.available
    ];
    exec(tx, sql, params).map_err(|e| e.taken(What::Product))?;
    Ok(())
}

/// The ingredient made from a product, if there is one.
pub fn linked_ingredient(
    c: &Connection,
    user: UserId,
    plugin: i64,
    product: &str,
) -> Result<Option<i64>> {
    let sql = "SELECT ingredient_id FROM ingredient_store_products
               WHERE user_id = ? AND plugin_id = ? AND product_id = ?";
    let mut stmt = c.prepare_cached(sql)?;
    let id = stmt.query_row(params![user.get(), plugin, product], |r| r.get(0));
    Ok(id.optional()?)
}

macro_rules! select_link {
    ($rest:literal) => {
        concat!(
            "SELECT l.ingredient_id, l.plugin_id, p.name, l.product_id, l.product_name, l.size_qty, l.size_unit,
                    l.price_cents, l.currency, l.available, l.checked_at
             FROM ingredient_store_products l JOIN store_plugins p ON p.id = l.plugin_id WHERE l.user_id = ? AND ",
            $rest
        )
    };
}

fn link(r: &Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        ingredient_id: r.get(0)?,
        plugin_id: r.get(1)?,
        plugin_name: r.get(2)?,
        product: Product {
            id: r.get(3)?,
            name: r.get(4)?,
            size_quantity: number(r, 5)?,
            size_unit: r.get(6)?,
            price_cents: r.get(7)?,
            currency: r.get(8)?,
            available: r.get(9)?,
        },
        checked_at: time(r, 10)?,
    })
}

/// The links of the user's ingredients; those without one are absent.
pub fn links(c: &Connection, user: UserId, ingredients: &[i64]) -> Result<HashMap<i64, Link>> {
    let sql = select_link!("l.ingredient_id IN (SELECT value FROM json_each(?))");
    let rows = all(c, sql, params![user.get(), json(ingredients)], link)?;
    Ok(rows.into_iter().map(|l| (l.ingredient_id, l)).collect())
}

/// Every link of a shop, to ask it for the prices.
pub fn links_of_plugin(c: &Connection, user: UserId, plugin: i64) -> Result<Vec<Link>> {
    all(
        c,
        select_link!("l.plugin_id = ?"),
        [user.get(), plugin],
        link,
    )
}

/// Saves the price and availability a shop gives now.
pub fn set_price(
    tx: &Write<'_>,
    user: UserId,
    plugin: i64,
    product: &str,
    price_cents: Option<i64>,
    available: bool,
) -> Result<()> {
    let sql = "UPDATE ingredient_store_products SET price_cents = ?, available = ?, checked_at = CURRENT_TIMESTAMP
               WHERE user_id = ? AND plugin_id = ? AND product_id = ?";
    exec(
        tx,
        sql,
        params![price_cents, available, user.get(), plugin, product],
    )?;
    Ok(())
}
