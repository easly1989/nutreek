//! The schema of a new database is the one Go's 57 migrations leave.

mod common;

use std::fmt::Write;
use std::path::Path;

use common::migrated;
use rusqlite::Connection;
use rusqlite::types::ValueRef;

/// Every object of the schema: (type, name, table, SQL).
fn objects(conn: &Connection) -> Vec<[String; 4]> {
    let sql =
        "SELECT type, name, tbl_name, COALESCE(sql, '') FROM sqlite_schema ORDER BY type, name";
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]));
    rows.unwrap().map(Result::unwrap).collect()
}

fn texts(conn: &Connection, sql: &str) -> Vec<String> {
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

/// The statements that make the schema: tables in the order they were made, then the rest.
fn baseline(conn: &Connection) -> String {
    let statements = texts(
        conn,
        "SELECT sql FROM sqlite_schema
         WHERE sql IS NOT NULL AND name <> 'sqlite_sequence' AND name NOT LIKE 'off_products_fts_%'
         ORDER BY type <> 'table', type, rowid",
    );
    let head = "-- Made by tests/schema.rs from internal/db/migrations. Do not edit.\n";
    statements
        .iter()
        .fold(head.to_owned(), |all, s| all + s + ";\n")
}

const SEEDED: [&str; 4] = [
    "allergen_tags",
    "features",
    "off_sync_state",
    "workout_activities",
];

/// The rows the migrations insert.
fn seed(conn: &Connection) -> String {
    let mut out =
        "-- Made by tests/schema.rs from internal/db/migrations. Do not edit.\n".to_owned();
    for table in SEEDED {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .unwrap();
        let columns = stmt.column_names().collect::<Vec<_>>().join(", ");
        let count = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let values = (0..count).map(|i| match row.get_ref(i).unwrap() {
                ValueRef::Null => "NULL".to_owned(),
                ValueRef::Integer(n) => n.to_string(),
                ValueRef::Real(n) => format!("{n:?}"),
                ValueRef::Text(t) => {
                    format!("'{}'", std::str::from_utf8(t).unwrap().replace('\'', "''"))
                }
                ValueRef::Blob(_) => panic!("a blob in {table}"),
            });
            let values: Vec<_> = values.collect();
            writeln!(
                out,
                "INSERT INTO {table} ({columns}) VALUES ({});",
                values.join(", ")
            )
            .unwrap();
        }
    }
    out
}

/// `UPDATE_BASELINE=1 cargo test -p nutreek-store --test schema` writes the files.
#[test]
fn the_snapshot_is_made_of_the_migrations() {
    let dir = tempfile::tempdir().unwrap();
    let go = migrated(&dir.path().join("go.db"));
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (file, want) in [("baseline.sql", baseline(&go)), ("seed.sql", seed(&go))] {
        let file = src.join(file);
        if std::env::var_os("UPDATE_BASELINE").is_some() {
            std::fs::write(&file, &want).unwrap();
        }
        let got = std::fs::read_to_string(&file).unwrap();
        assert!(got == want, "{} is out of date", file.display());
    }
    // Nothing else was seeded.
    for table in texts(
        &go,
        "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE '%fts%'",
    ) {
        let empty = format!("SELECT NOT EXISTS (SELECT 1 FROM {table})");
        let empty: bool = go.query_row(&empty, [], |r| r.get(0)).unwrap();
        assert_eq!(empty, !SEEDED.contains(&table.as_str()), "{table}");
    }
}

#[test]
fn a_new_database_has_the_schema_of_go() {
    let (dir, db) = common::fresh();
    let go = migrated(&dir.path().join("go.db"));
    drop(db);
    let new = Connection::open(dir.path().join("nutreek.db")).unwrap();
    // What the migrations of the new app added is all there is besides.
    let mut got = objects(&new);
    let added = ", base_quantity REAL, typed_quantity REAL"; // DV-51
    let list = got.iter_mut().find(|o| o[1] == "shopping_list_items");
    let sql = &mut list.unwrap()[3];
    assert_eq!(sql.matches(added).count(), 1, "{sql}");
    *sql = sql.replace(added, "");
    got.retain(|[_, name, ..]| {
        ![
            "schema_meta",
            "secret_check",
            "user_sessions",
            "login_failures",
            "retired_user_ids",
            "idx_user_sessions_user",
            "idx_user_sessions_expires",
            "idx_login_failures_last",
            "sqlite_autoindex_user_sessions_1",
            "sqlite_autoindex_login_failures_1",
            "idx_shopping_user_items_list",
            "idx_ingredients_created_by",
            "idx_meal_template_slots_template",
        ]
        .contains(&name.as_str())
    });
    assert_eq!(got, objects(&go));
    assert_eq!(seed(&new), seed(&go));
    for pragma in ["auto_vacuum", "encoding", "page_size", "user_version"] {
        let of = |c: &Connection| {
            texts(
                c,
                &format!("SELECT CAST({pragma} AS TEXT) FROM pragma_{pragma}"),
            )
        };
        assert_eq!(of(&new), of(&go), "{pragma}");
    }
}
