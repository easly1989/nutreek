//! The Rust half of rust/roundtrip.py (P04b, check 5). On a database of the Go app:
//!
//!     roundtrip write <file>    checks it, searches it, writes rows; prints the search results
//!     roundtrip verify <file>   checks it again after the Go app has written to it
//!     roundtrip adopt <file>    opens it with the store, as the new app will: the first migration, then
//!                               the pages of every account
//!     roundtrip probe <file>    for a copy of a real database: checks it, writes and removes one
//!                               made-up product, checks it again; prints no data
//!
//! A panic is a failed check.

use std::path::Path;
use std::time::Duration;

use nutreek_domain::id::UserId;
use nutreek_store::*;
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};

/// Words as the user types them. Each finds products of perf/gen or of `write`.
const SEARCHES: [&str; 14] = [
    "pane",
    "PANE",
    "caffe",
    "caffè",
    "creme fraiche",
    "crème fraîche",
    "jalapeno",
    "piu finta",
    "yogurt 500",
    "ricotta light synth",
    "d'oliva dolce",
    "crepe suzette",
    "renamed",
    "nothing at all",
];

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let [_, mode, file] = args.as_slice() else {
        panic!("roundtrip write|verify|adopt|probe <file>");
    };
    if mode == "adopt" {
        return adopt(Path::new(file));
    }
    let mut db = open(file)?;
    match mode.as_str() {
        "write" => {
            check(&db)?;
            write(&mut db)?;
            for q in SEARCHES {
                println!("{q}\t{}", search(&db, q)?.join(" "));
            }
        }
        "probe" => {
            check(&db)?;
            probe(&mut db)?;
        }
        "verify" => {
            let ml: i64 = db.query_row(
                "SELECT sum(amount_ml) FROM water_logs WHERE logged_at = '2020-01-06'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(ml, 333 + 123, "Rust wrote 333 and Go 123");
        }
        _ => panic!("unknown mode {mode}"),
    }
    check(&db)?;
    Ok(())
}

/// Every object of the schema but those that only one of the apps has.
fn schema(c: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let sql = "SELECT name, COALESCE(sql, '') FROM sqlite_schema
               WHERE tbl_name NOT IN ('schema_meta', 'secret_check', 'goose_db_version') ORDER BY type, name";
    let mut stmt = c.prepare(sql)?;
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

fn adopt(file: &Path) -> Result<()> {
    let dir = file.parent().expect("a file is in a directory");
    let mut options = Options::new(dir.join("backups"));
    let hash = Sha256::digest(std::fs::read(file)?);
    options.manifest = Some(Manifest {
        id: "roundtrip".into(),
        source_sha256: hash.iter().map(|b| format!("{b:02x}")).collect(),
    });
    drop(Db::open(file, &options)?);
    options.manifest = None;
    let db = Db::open(file, &options)?;

    let new = Db::open(&dir.join("new.db"), &Options::new(dir))?;
    assert_eq!(
        db.read_blocking(|c| Ok(schema(c)?))?,
        new.read_blocking(|c| Ok(schema(c)?))?
    );
    let (rows, products) = db.read_blocking(|c| {
        let mut rows = 0;
        for account in users::list(c)? {
            let user = UserId::new(account.id).expect("an id");
            let mut weeks_of = c.prepare("SELECT id FROM weekly_plans WHERE user_id = ?")?;
            let ids = weeks_of.query_map([account.id], |r| r.get(0))?;
            for id in ids.collect::<rusqlite::Result<Vec<i64>>>()? {
                rows += weeks::load(c, user, id)?
                    .iter()
                    .map(Vec::len)
                    .sum::<usize>();
            }
            for r in recipes::list(c, user)? {
                rows += recipes::get(c, user, r.id)?.items.len();
            }
            recipes::per_serving(c, user)?;
            recipes::photo_etags(c, user)?;
            for (list, _) in shopping::past_lists(c, user, jiff::civil::Date::MAX, 1000)? {
                rows += shopping::load(c, user, list.id)?.items.len();
            }
            for plan in nutrition_plans::list(c, user)? {
                rows += nutrition_plans::load(c, user, plan.id)?.len();
            }
            rows += weight::last(c, user, 1000)?.len();
            rows += workout::recent(c, user, 1000)?.len();
            rows += passkeys::list(c, user)?.len() + api_tokens::list(c, user)?.len();
            subscriptions::get(c, user)?;
            two_factor::get(c, user)?;
        }
        rows += ingredients::list(c)?.len();
        backup::integrity(c)?;
        Ok((rows, off::search(c, "pane", 20)?.len()))
    })?;
    assert!(rows > 0 && products > 0, "{rows} rows, {products} products");
    eprintln!("the store opens the file: {rows} rows read, integrity_check is clean");
    Ok(())
}

/// The settings of Go's DSN (internal/db/store.go).
fn open(file: &str) -> rusqlite::Result<Connection> {
    // No CREATE: a mistyped path must fail, not give an empty database.
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "NORMAL")?;
    db.pragma_update(None, "foreign_keys", true)?;
    Ok(db)
}

fn check(db: &Connection) -> rusqlite::Result<()> {
    let text = |sql: &str| db.query_row(sql, [], |r| r.get::<_, String>(0));
    let number = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
    assert_eq!(text("PRAGMA integrity_check")?, "ok");
    assert_eq!(number("SELECT count(*) FROM pragma_foreign_key_check")?, 0);
    assert_eq!(text("PRAGMA journal_mode")?, "wal");
    assert_eq!(number("PRAGMA foreign_keys")?, 1);
    // The index and the table agree: 1 also compares with the content of off_products.
    db.execute(
        "INSERT INTO off_products_fts(off_products_fts, rank) VALUES ('integrity-check', 1)",
        [],
    )?;
    assert_eq!(number("SELECT max(version_id) FROM goose_db_version")?, 57);

    // The build options of 09, section 1.1.
    for option in ["ENABLE_FTS5", "OMIT_LOAD_EXTENSION", "DQS=0"] {
        let used = format!("SELECT sqlite_compileoption_used('{option}')");
        assert_eq!(number(&used)?, 1, "SQLite is not built with {option}");
    }
    assert!(text("SELECT \"a string\"").is_err());
    eprintln!(
        "SQLite {}: the file is sound",
        text("SELECT sqlite_version()")?
    );
    Ok(())
}

fn search(db: &Connection, q: &str) -> Result<Vec<String>> {
    let found = off::search(db, q, 20)?;
    Ok(found.into_iter().map(|p| p.barcode).collect())
}

/// An insert, an update and a delete through the triggers of the index, on a row of its own.
fn probe(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO off_products (barcode, product_name, has_full_nutrients, updated_at)
         VALUES ('rust-probe', 'Zzrustprobe', 1, 1767571200)",
        [],
    )?;
    assert_eq!(search(&tx, "zzrustprobe")?, ["rust-probe"]);
    tx.execute(
        "UPDATE off_products SET product_name = 'Zzrustrenamed' WHERE barcode = 'rust-probe'",
        [],
    )?;
    assert_eq!(search(&tx, "zzrustrenamed")?, ["rust-probe"]);
    tx.execute("DELETE FROM off_products WHERE barcode = 'rust-probe'", [])?;
    assert!(search(&tx, "zzrustrenamed")?.is_empty());
    Ok(tx.commit()?)
}

/// Rows in Go's formats: an insert, an update and a delete through the triggers of the index, and
/// text, dates and a number that needs all its digits.
fn write(db: &mut Connection) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let user: i64 = tx.query_row("SELECT min(id) FROM users", [], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100,
             protein_per_100, carbs_per_100, fat_per_100, has_full_nutrients, updated_at)
         VALUES ('2999999999994', 'Crêpe Suzètte', 'RUST', '150 g', 250, 6.5, 30.1, 11, 1, 1767571200)",
        [],
    )?;
    tx.execute(
        "INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100,
             protein_per_100, carbs_per_100, fat_per_100, has_full_nutrients, updated_at)
         VALUES ('2999999999987', 'Olio d''oliva dolce', 'RUST', '1 l', 822, 0, 0, 91.4, 1, 1767571200)",
        [],
    )?;
    // Two products of perf/gen that nobody imported.
    let changed = tx.execute(
        "UPDATE off_products SET product_name = 'Renamed' WHERE barcode = '2000000004000'",
        [],
    )?;
    let deleted = tx.execute(
        "DELETE FROM off_products WHERE barcode = '2000000004001'",
        [],
    )?;
    assert_eq!((changed, deleted), (1, 1));
    tx.execute(
        "INSERT INTO weight_logs (user_id, measured_at, weight_kg, note) VALUES (?, '2020-01-06', ?, ?)",
        params![user, 0.1 + 71.2, "perché \"sì\" 🍝"],
    )?;
    tx.execute(
        "INSERT INTO water_logs (user_id, logged_at, amount_ml) VALUES (?, '2020-01-06', 333)",
        [user],
    )?;
    tx.execute(
        "INSERT INTO recipes (user_id, name, servings) VALUES (?, 'Dal lato Rust', 3)",
        [user],
    )?;
    tx.commit()
}
