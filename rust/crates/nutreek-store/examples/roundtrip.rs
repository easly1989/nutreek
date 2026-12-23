//! The Rust half of rust/roundtrip.py (P04b, check 5). On a database of the Go app:
//!
//!     roundtrip write <file>    checks it, searches it, writes rows; prints the search results
//!     roundtrip verify <file>   checks it again after the Go app has written to it
//!     roundtrip probe <file>    for a copy of a real database: checks it, writes and removes one
//!                               made-up product, checks it again; prints no data
//!
//! A panic is a failed check.

use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};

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

fn main() -> rusqlite::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let [_, mode, file] = args.as_slice() else {
        panic!("roundtrip write|verify|probe <file>");
    };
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
    check(&db)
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

/// The query of `SearchByName` (internal/off/client.go).
fn search(db: &Connection, q: &str) -> rusqlite::Result<Vec<String>> {
    let words = q.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*"));
    let mut stmt = db.prepare(
        "WITH hits AS MATERIALIZED (
             SELECT p.barcode, p.product_name, p.brands,
                    p.kcal_per_100, p.protein_per_100, p.carbs_per_100, p.fat_per_100,
                    bm25(off_products_fts, 0.0, 1.0, 1.0, 0.5) AS rank
             FROM off_products p JOIN off_products_fts fts ON fts.rowid = p.rowid
             WHERE off_products_fts MATCH ? AND p.has_full_nutrients = 1
         )
         SELECT barcode, min(rank) AS rank FROM hits
         GROUP BY lower(product_name), brands, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100
         ORDER BY rank LIMIT 20",
    )?;
    let rows = stmt.query_map([words.collect::<Vec<_>>().join(" ")], |r| r.get(0))?;
    rows.collect()
}

/// An insert, an update and a delete through the triggers of the index, on a row of its own.
fn probe(db: &mut Connection) -> rusqlite::Result<()> {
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
    tx.commit()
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
