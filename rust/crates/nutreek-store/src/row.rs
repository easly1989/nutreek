//! Statements and the decoding of rows.

use std::fmt::Write as _;
use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::fmt::strtime;
use nutreek_domain::date::{stored_day, stored_time};
use nutreek_domain::nutrition::{Macros, Unit};
use regex::Regex;
use rusqlite::types::{FromSql, Type};
use rusqlite::{Connection, OptionalExtension, Params, Row};

use crate::{Error, Result};

type Sql<T> = rusqlite::Result<T>;

/// Every row of `sql`.
pub(crate) fn all<T>(
    c: &Connection,
    sql: &str,
    params: impl Params,
    f: impl FnMut(&Row<'_>) -> Sql<T>,
) -> Result<Vec<T>> {
    let mut stmt = c.prepare_cached(sql)?;
    let rows = stmt.query_map(params, f)?;
    Ok(rows.collect::<Sql<_>>()?)
}

/// The first row of `sql`, if there is one.
pub(crate) fn first<T>(
    c: &Connection,
    sql: &str,
    params: impl Params,
    f: impl FnOnce(&Row<'_>) -> Sql<T>,
) -> Result<Option<T>> {
    Ok(c.prepare_cached(sql)?.query_row(params, f).optional()?)
}

/// The only column of the only row of `sql`.
pub(crate) fn value<T: FromSql>(c: &Connection, sql: &str, params: impl Params) -> Result<T> {
    Ok(c.prepare_cached(sql)?.query_row(params, |r| r.get(0))?)
}

/// Runs a write and returns how many rows it changed.
pub(crate) fn exec(c: &Connection, sql: &str, params: impl Params) -> Result<usize> {
    Ok(c.prepare_cached(sql)?.execute(params)?)
}

/// Runs an insert and returns the new id.
pub(crate) fn insert(c: &Connection, sql: &str, params: impl Params) -> Result<i64> {
    Ok(c.prepare_cached(sql)?.insert(params)?)
}

/// `ids` as the one parameter of `IN (SELECT value FROM json_each(?))`: a list of any length, with
/// no limit on the number of variables and one statement to prepare.
pub(crate) fn json(ids: &[i64]) -> String {
    format!("{ids:?}")
}

/// An error that names the column and the row, by its first column.
fn bad(row: &Row<'_>, i: usize, kind: Type, what: &str) -> rusqlite::Error {
    let column = row.as_ref().column_name(i).unwrap_or("?").to_owned();
    let id = row.get_ref(0).ok().and_then(|v| v.as_i64().ok());
    let id = id.map_or_else(|| "?".to_owned(), |id| id.to_string());
    let e = format!("{column} of the row that starts with {id} is not {what}");
    rusqlite::Error::FromSqlConversionFailure(i, kind, e.into())
}

/// A stored number. NaN and infinity are refused (DV-15).
pub(crate) fn number(row: &Row<'_>, i: usize) -> Sql<f64> {
    let v: f64 = row.get(i)?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(bad(row, i, Type::Real, "a finite number"))
    }
}

pub(crate) fn opt_number(row: &Row<'_>, i: usize) -> Sql<Option<f64>> {
    match row.get_ref(i)? {
        rusqlite::types::ValueRef::Null => Ok(None),
        _ => number(row, i).map(Some),
    }
}

pub(crate) fn macros(row: &Row<'_>, first: usize) -> Sql<Macros> {
    Ok(Macros {
        kcal: number(row, first)?,
        protein: number(row, first + 1)?,
        carbs: number(row, first + 2)?,
        fat: number(row, first + 3)?,
    })
}

/// A moment, in any of the forms Go has written.
pub(crate) fn time(row: &Row<'_>, i: usize) -> Sql<Timestamp> {
    let text: String = row.get(i)?;
    stored_time(&text).ok_or_else(|| bad(row, i, Type::Text, "a time"))
}

pub(crate) fn opt_time(row: &Row<'_>, i: usize) -> Sql<Option<Timestamp>> {
    match row.get_ref(i)? {
        rusqlite::types::ValueRef::Null => Ok(None),
        _ => time(row, i).map(Some),
    }
}

/// A day, in any of the forms Go has written.
pub(crate) fn day(row: &Row<'_>, i: usize) -> Sql<Date> {
    let text: String = row.get(i)?;
    stored_day(&text).ok_or_else(|| bad(row, i, Type::Text, "a day"))
}

pub(crate) fn unit(row: &Row<'_>, i: usize) -> Sql<Unit> {
    match row.get_ref(i)?.as_str()? {
        "g" => Ok(Unit::Gram),
        "ml" => Ok(Unit::Milliliter),
        _ => Err(bad(row, i, Type::Text, "a unit")),
    }
}

pub(crate) fn unit_text(unit: Unit) -> &'static str {
    match unit {
        Unit::Gram => "g",
        Unit::Milliliter => "ml",
    }
}

/// The form of `CURRENT_TIMESTAMP`, which compares as text in the order of time.
pub(crate) fn stamp(t: Timestamp) -> String {
    strtime::format("%Y-%m-%d %H:%M:%S", t).expect("a valid format")
}

/// The same for a file name.
pub(crate) fn file_stamp(t: Timestamp) -> String {
    strtime::format("%Y%m%d-%H%M%S", t).expect("a valid format")
}

/// `s` in lower case letter by letter, as Go's `strings.ToLower`: the length in letters stays.
pub(crate) fn lower(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut l = c.to_lowercase();
            // Only the dotted capital I gives two characters.
            if l.len() == 1 {
                l.next().unwrap_or(c)
            } else {
                'i'
            }
        })
        .collect()
}

/// The words of a search: letters and digits, as Go splits it.
pub(crate) fn words(q: &str) -> impl Iterator<Item = &str> {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{Nd}]+").expect("a valid pattern"));
    WORD.find_iter(q).map(|m| m.as_str())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        write!(out, "{b:02x}").expect("a string takes any text");
        out
    })
}

/// A quantity to save: above zero, and finite.
pub(crate) fn positive(quantity: f64) -> Result<f64> {
    if quantity > 0.0 && quantity.is_finite() {
        Ok(quantity)
    } else {
        Err(Error::Invalid("quantity"))
    }
}

/// `text` for a `LIKE ? ESCAPE '\\'` pattern, taken literally.
pub(crate) fn like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// "" is stored as NULL.
pub(crate) fn some(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

/// Gives the rows of `parent` the order of `ids`, which must hold each of them once. `current` lists
/// the rows there are; `update` takes the position, the row and the parent.
pub(crate) fn reorder(
    tx: &crate::Write<'_>,
    current: &str,
    params: impl Params,
    update: &str,
    ids: &[i64],
    parent: i64,
) -> Result<()> {
    same_ids(all(tx, current, params, |r| r.get(0))?, ids)?;
    for (i, id) in ids.iter().enumerate() {
        exec(tx, update, (i as i64, id, parent))?;
    }
    Ok(())
}

pub(crate) fn same_ids(mut have: Vec<i64>, ids: &[i64]) -> Result<()> {
    let mut ids = ids.to_vec();
    have.sort_unstable();
    ids.sort_unstable();
    if have == ids {
        Ok(())
    } else {
        Err(Error::ReorderMismatch)
    }
}
