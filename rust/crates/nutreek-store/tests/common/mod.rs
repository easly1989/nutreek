#![allow(dead_code)] // each suite uses its part

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_store::{Db, Error, Options, Result, Write, ingredients, users};
use rusqlite::Connection;
use tempfile::TempDir;

/// Runs the "up" half of every goose migration, in order.
pub fn migrated(path: &Path) -> Connection {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../internal/db/migrations");
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "sql"))
        .collect();
    files.sort();
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "synchronous", "OFF").unwrap();
    for file in files {
        let sql = fs::read_to_string(&file).unwrap();
        let up = sql.split("-- +goose Down").next().unwrap();
        conn.execute_batch(up)
            .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    }
    conn
}

pub fn user(id: i64) -> UserId {
    UserId::new(id).unwrap()
}

/// A new database.
pub fn fresh() -> (TempDir, Db) {
    let dir = tempfile::tempdir().unwrap();
    let options = Options::new(dir.path().join("backups"));
    let db = Db::open(&dir.path().join("nutreek.db"), &options).unwrap();
    (dir, db)
}

/// Two accounts.
pub fn accounts(db: &Db) -> (UserId, UserId) {
    db.write_blocking(|tx| {
        let alice = users::create(tx, "alice@x.example", "h", "Alice")?;
        Ok((alice, users::create(tx, "bob@x.example", "h", "Bob")?))
    })
    .unwrap()
}

/// An ingredient in grams, with the weight of a piece or none.
pub fn food(tx: &Write<'_>, author: UserId, name: &str, piece: Option<f64>) -> Result<i64> {
    let values = ingredients::Values {
        name,
        brand: None,
        unit: Unit::Gram,
        per_100: Macros {
            kcal: 100.0,
            protein: 10.0,
            carbs: 5.0,
            fat: 2.0,
        },
        unit_weight_g: piece,
        default_quantity: None,
        micros: Default::default(),
    };
    ingredients::create_local(tx, author, &values)
}

/// The error of `r` as text.
pub fn why<T>(r: Result<T>) -> String {
    r.err()
        .map_or_else(|| "no error".into(), |e: Error| format!("{e:?}"))
}

/// Every row of every table.
pub fn dump(c: &Connection) -> String {
    let mut out = String::new();
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'off_products_fts%' ORDER BY name";
    let mut stmt = c.prepare(sql).unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|t| t.unwrap())
        .collect();
    for table in tables {
        let mut stmt = c.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                write!(out, "{:?} ", row.get_ref(i).unwrap()).unwrap();
            }
            writeln!(out, "{table}").unwrap();
        }
    }
    out
}
