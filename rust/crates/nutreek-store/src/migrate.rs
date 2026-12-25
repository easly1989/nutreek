//! The schema: a new file gets Go's as its 57 migrations leave it, and both a new file and one of
//! the Go app then get the migrations below, recorded in `schema_meta`.
//!
//! While the Go app can still be put back (Phase A) a migration may only add tables, nullable or
//! constant-default columns and non-unique indexes, and may write only what it added. The rule is
//! `docs/porting-plan/09-data-migration.md` section 2.3; [`rule`] and [`guard`] enforce it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, Authorization};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::pool::{Options, WAIT, configure, connect};
use crate::row::hex;
use crate::{Error, Result, backup, secret};

/// The schema of Go's migration 57 and the rows it seeds. `tests/schema.rs` makes both files from
/// the migrations and fails when they differ.
const BASELINE: &str = include_str!("baseline.sql");
const SEED: &str = include_str!("seed.sql");
const GO_VERSION: i64 = 57;

const META: &str = "CREATE TABLE schema_meta (
    version     INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    applied_at  DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    manifest_id TEXT,
    source_hash TEXT
)";

/// The proof that the file was backed up before its first migration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    /// SHA-256 of the database file when the backup was made, in lowercase hexadecimal.
    pub source_sha256: String,
}

struct Migration {
    name: &'static str,
    sql: &'static str,
}

/// Forward only. The version is the position, from 1; a released one never changes.
const MIGRATIONS: &[Migration] = &[
    Migration {
        // Each is the only way to these rows from their parent (06, OC-03).
        name: "missing_indexes",
        sql: "CREATE INDEX idx_shopping_user_items_list ON shopping_user_items(shopping_list_id);
          CREATE INDEX idx_ingredients_created_by ON ingredients(created_by);
          CREATE INDEX idx_meal_template_slots_template ON meal_template_slots(template_id);",
    },
    Migration {
        // See `secret.rs`.
        name: "secret_check",
        sql: "CREATE TABLE secret_check (id INTEGER PRIMARY KEY CHECK (id = 1), sealed TEXT NOT NULL);",
    },
    Migration {
        // What `total_quantity` would be without the changes made by hand, and how much of it was
        // typed (DV-51). NULL in the rows Go writes, also after a return to it.
        name: "shopping_by_hand",
        sql: "ALTER TABLE shopping_list_items ADD COLUMN base_quantity REAL;
          ALTER TABLE shopping_list_items ADD COLUMN typed_quantity REAL;",
    },
    Migration {
        // See `sessions.rs` and `login_failures.rs`. Times are Unix seconds. An account that is
        // deleted by Go leaves its rows here: no foreign key may bind its table.
        name: "sessions",
        sql: "CREATE TABLE user_sessions (
              token_hash     TEXT PRIMARY KEY,
              user_id        INTEGER,
              password_stamp TEXT NOT NULL DEFAULT '',
              deadline       INTEGER NOT NULL,
              expires_at     INTEGER NOT NULL,
              data           TEXT NOT NULL DEFAULT '{}'
          );
          CREATE INDEX idx_user_sessions_user ON user_sessions(user_id);
          CREATE INDEX idx_user_sessions_expires ON user_sessions(expires_at);
          CREATE TABLE login_failures (
              counter  TEXT PRIMARY KEY,
              failures INTEGER NOT NULL,
              last_at  INTEGER NOT NULL
          );
          CREATE INDEX idx_login_failures_last ON login_failures(last_at);",
    },
    Migration {
        // The accounts that `users::delete` deleted (DV-80).
        name: "retired_user_ids",
        sql: "CREATE TABLE retired_user_ids (id INTEGER PRIMARY KEY);",
    },
];

/// What is in the file before anything is written to it.
struct Found {
    empty: bool,
    /// The last migration of this list, `None` on a file that only Go has written.
    version: Option<i64>,
}

pub(crate) fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?)";
    Ok(conn.query_row(sql, [name], |r| r.get(0))?)
}

fn look(path: &Path) -> Result<Found> {
    if !path.exists() {
        return Ok(Found {
            empty: true,
            version: None,
        });
    }
    inspect(&untouched(path)?)
}

/// A connection that can undo what a stopped process left half-written, and that leaves a -wal
/// file as it is when it closes: the file of the Go app stays the one of its backup.
fn untouched(path: &Path) -> Result<Connection> {
    let mode = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, mode)?;
    conn.busy_timeout(WAIT)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    Ok(conn)
}

fn inspect(conn: &Connection) -> Result<Found> {
    let sql = "SELECT NOT EXISTS (SELECT 1 FROM sqlite_schema)";
    let empty: bool = conn.query_row(sql, [], |r| r.get(0))?;
    let version = if table_exists(conn, "schema_meta")? {
        Some(conn.query_row("SELECT max(version) FROM schema_meta", [], |r| r.get(0))?)
    } else {
        if !empty {
            check_go_version(conn)?;
        }
        None
    };
    Ok(Found { empty, version })
}

fn check_go_version(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "goose_db_version")? {
        return Err(Error::Refused("this is not a Nutreek database".into()));
    }
    let sql = "SELECT max(version_id) FROM goose_db_version WHERE is_applied";
    let version: Option<i64> = conn.query_row(sql, [], |r| r.get(0))?;
    if version != Some(GO_VERSION) {
        return Err(Error::Refused(format!(
            "the database is at migration {} of the Go app: only {GO_VERSION} can be opened",
            version.unwrap_or(0)
        )));
    }
    Ok(())
}

/// Opens the connection that writes, on a file with the current schema.
pub(crate) fn open(path: &Path, options: &Options) -> Result<Connection> {
    let conn = run(path, options, MIGRATIONS)?;
    // Last: it writes to the file, which until its first migration must stay the one of the
    // manifest. (Go's is in WAL already, a restored backup is not.)
    conn.pragma_update(None, "journal_mode", "WAL")?;
    Ok(conn)
}

fn run(path: &Path, options: &Options, migrations: &[Migration]) -> Result<Connection> {
    let known = migrations.len() as i64;
    let found = look(path)?;
    if found.empty {
        if options.manifest.is_some() {
            return Err(Error::Refused(format!(
                "there is a manifest but no database in {}",
                path.display()
            )));
        }
        return create(path, options, migrations);
    }
    if found.version.is_some_and(|v| v > known) {
        return Err(Error::Refused(
            "the database was written by a newer version of Nutreek".into(),
        ));
    }
    if found.version.is_none() && options.manifest.is_none() {
        return Err(Error::Refused(
            "the first start on a database of the Go app needs the manifest of its backup".into(),
        ));
    }
    if found.version != Some(known) {
        migrate(path, options, migrations)?;
    }
    let conn = connect(path, false, options.synchronous)?;
    if let Some(manifest) = &options.manifest {
        check_stored(&conn, manifest)?;
    }
    Ok(conn)
}

/// Checks, backs up and migrates the file while no other program can use it.
fn migrate(path: &Path, options: &Options, migrations: &[Migration]) -> Result<()> {
    // Unix drops the locks of the process on a file when any handle to it closes: this one is
    // opened before the connection, and is dropped after it.
    let mut file = File::open(path)?;
    // Windows locks are mandatory, and SQLite's cover a page past 1 GiB that could not be read
    // then: the hash is taken before the lock there.
    let early = (cfg!(windows) && options.manifest.is_some())
        .then(|| digest(&mut file))
        .transpose()?;
    let mut conn = lock(path)?;
    let version = inspect(&conn)?.version;
    match (version, &options.manifest) {
        (None, Some(manifest)) => check_source(&conn, &mut file, early, manifest)?,
        (Some(_), Some(manifest)) => check_stored(&conn, manifest)?,
        _ => {}
    }
    // Before anything is written.
    secret::verify(&conn, options)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    configure(&conn, options.synchronous)?;
    for (i, migration) in migrations.iter().enumerate() {
        let next = i as i64 + 1;
        if next <= version.unwrap_or(0) {
            continue;
        }
        // One for each version: a start that fails again and again does not fill the disk.
        let name = format!("nutreek-before-migration-{next:04}.db");
        backup::write(&conn, &options.backup_dir.join(name))?;
        let manifest = options.manifest.as_ref().filter(|_| next == 1);
        apply(&mut conn, next, migration, manifest)?;
    }
    Ok(())
}

/// A connection that keeps every other one out until it closes. One that is open and does nothing
/// is noticed too, if the file is in WAL mode, as the Go app keeps it.
fn lock(path: &Path) -> Result<Connection> {
    let conn = untouched(path)?;
    // Before the file is read: later it would not look for idle connections.
    conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    match conn
        .execute_batch("BEGIN EXCLUSIVE; COMMIT")
        .map_err(Error::from)
    {
        Ok(()) => Ok(conn),
        Err(Error::Busy) => Err(Error::Refused(
            "another program has the database open: stop it first".into(),
        )),
        Err(e) => Err(e),
    }
}

/// The file must be the one of the backup: nothing was written to it since.
fn check_source(
    conn: &Connection,
    file: &mut File,
    early: Option<String>,
    manifest: &Manifest,
) -> Result<()> {
    // What is committed in the -wal file only; a transaction that a stop cut off does not count.
    let frames: i64 = conn.query_row("PRAGMA wal_checkpoint(NOOP)", [], |r| r.get(1))?;
    if frames > 0 {
        return Err(Error::Refused(
            "the Go app did not close the database: start it, stop it and make the backup again"
                .into(),
        ));
    }
    let hash = match early {
        Some(hash) => hash,
        None => digest(file)?,
    };
    if hash != manifest.source_sha256 {
        return Err(Error::Refused(
            "the database changed since the backup of the manifest".into(),
        ));
    }
    Ok(())
}

fn digest(file: &mut File) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&hash.finalize())),
            n => hash.update(&buffer[..n]),
        }
    }
}

/// After the first migration the file is no longer the one of the backup, so what was stored
/// then is compared. A database this app created has none, and refuses any: it is not the one meant.
fn check_stored(conn: &Connection, manifest: &Manifest) -> Result<()> {
    let sql = "SELECT manifest_id, source_hash FROM schema_meta WHERE version = 1";
    let stored: (Option<String>, Option<String>) =
        conn.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let given = (&manifest.id, &manifest.source_sha256);
    if stored.0.as_ref().zip(stored.1.as_ref()) == Some(given) {
        Ok(())
    } else {
        Err(Error::Refused(
            "the manifest is not the one of this database".into(),
        ))
    }
}

/// A new database, made in one transaction: a stop half-way leaves an empty file.
fn create(path: &Path, options: &Options, migrations: &[Migration]) -> Result<Connection> {
    File::options().create(true).append(true).open(path)?;
    let mut conn = connect(path, false, options.synchronous)?;
    // Before anything is written: afterwards it would need a VACUUM.
    conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(BASELINE)?;
    tx.execute_batch(SEED)?;
    tx.execute_batch(META)?;
    for (i, m) in migrations.iter().enumerate() {
        tx.execute_batch(m.sql)?;
        record(&tx, i as i64 + 1, m, None)?;
    }
    tx.commit()?;
    Ok(conn)
}

fn record(c: &Connection, version: i64, m: &Migration, manifest: Option<&Manifest>) -> Result<()> {
    c.execute(
        "INSERT INTO schema_meta (version, name, manifest_id, source_hash) VALUES (?, ?, ?, ?)",
        params![
            version,
            m.name,
            manifest.map(|m| &m.id),
            manifest.map(|m| &m.source_sha256)
        ],
    )?;
    Ok(())
}

fn apply(
    conn: &mut Connection,
    version: i64,
    migration: &Migration,
    manifest: Option<&Manifest>,
) -> Result<()> {
    let go = go_tables()?;
    let before = schema(conn)?;
    guard(conn, &go)?;
    let done = (|| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if version == 1 {
            tx.execute_batch(META)?;
        }
        tx.execute_batch(migration.sql)?;
        rule(&tx, &go, &before)?;
        record(&tx, version, migration, manifest)?;
        Ok(tx.commit()?)
    })();
    conn.authorizer(None::<fn(rusqlite::hooks::AuthContext<'_>) -> Authorization>)?;
    done.map_err(|e: Error| {
        let name = migration.name;
        Error::Refused(format!("migration {version} ({name}) was not applied: {e}"))
    })
}

/// The tables of the Go app, its version table included.
fn go_tables() -> Result<HashSet<String>> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(BASELINE)?;
    let mut stmt = conn.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?;
    let names = stmt.query_map([], |r| r.get(0))?;
    let mut names: HashSet<String> = names.collect::<rusqlite::Result<_>>()?;
    names.remove("sqlite_sequence");
    names.insert("goose_db_version".into());
    Ok(names)
}

/// (type, name) -> (table, SQL)
type Schema = BTreeMap<(String, String), (String, String)>;

fn schema(conn: &Connection) -> Result<Schema> {
    let mut stmt =
        conn.prepare("SELECT type, name, tbl_name, COALESCE(sql, '') FROM sqlite_schema")?;
    let rows = stmt.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Makes SQLite refuse every statement that would change a value of a Go table. A column added
/// by the same migration may be filled.
fn guard(conn: &mut Connection, go: &HashSet<String>) -> Result<()> {
    let mut columns: HashMap<String, HashSet<String>> = HashMap::new();
    for table in go {
        let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?)")?;
        let names = stmt.query_map([table], |r| r.get(0))?;
        columns.insert(table.clone(), names.collect::<rusqlite::Result<_>>()?);
    }
    conn.authorizer(Some(move |ctx: rusqlite::hooks::AuthContext<'_>| {
        let refused = match ctx.action {
            AuthAction::Insert { table_name } | AuthAction::Delete { table_name } => {
                columns.contains_key(table_name)
            }
            AuthAction::Update {
                table_name,
                column_name,
            } => columns
                .get(table_name)
                .is_some_and(|c| c.contains(column_name)),
            _ => false,
        };
        if refused {
            Authorization::Deny
        } else {
            Authorization::Allow
        }
    }))?;
    Ok(())
}

/// Compares the schema with the one before the migration (MG-17).
fn rule(conn: &Connection, go: &HashSet<String>, before: &Schema) -> Result<()> {
    let refuse = |what: String| Err(Error::Refused(what));
    let after = schema(conn)?;
    for (key @ (kind, name), (table, old)) in before.iter().filter(|(_, (t, _))| go.contains(t)) {
        match after.get(key) {
            None => return refuse(format!("it removes the {kind} {name} of {table}")),
            Some((_, new)) if new == old => {}
            Some((_, new)) if kind == "table" && only_adds_columns(old, new) => {}
            Some(_) => return refuse(format!("it changes the {kind} {name}")),
        }
    }
    for ((kind, name), (table, sql)) in after.iter().filter(|(k, _)| !before.contains_key(k)) {
        let words = words(sql);
        let bad = match kind.as_str() {
            "index" => go.contains(table) && words.iter().any(|w| w == "UNIQUE"),
            // Anything the text of a trigger names, the table it is on included.
            "trigger" => go.iter().any(|t| words.contains(&t.to_uppercase())),
            "table" => {
                let sql = r#"SELECT "table" FROM pragma_foreign_key_list(?)"#;
                let mut stmt = conn.prepare(sql)?;
                let mut parents = stmt.query([name])?;
                let mut bad = false;
                while let Some(r) = parents.next()? {
                    let parent: String = r.get(0)?;
                    bad |= go.iter().any(|t| t.eq_ignore_ascii_case(&parent));
                }
                bad
            }
            _ => false,
        };
        if bad {
            return refuse(format!("the new {kind} {name} binds a table of the Go app"));
        }
    }
    Ok(())
}

fn words(sql: &str) -> Vec<String> {
    let words = sql.split(|c: char| !c.is_alphanumeric() && c != '_');
    words.map(str::to_uppercase).collect()
}

/// `new` is `old` with text put in at one place, and that text holds only columns without a rule
/// and without a default that is computed.
fn only_adds_columns(old: &str, new: &str) -> bool {
    let start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let end = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let Some(added) = new.len().checked_sub(old.len()) else {
        return false;
    };
    if start + end < old.len() {
        return false;
    }
    // The equal parts can overlap: the start decides.
    let Some(added) = new.get(start..start + added) else {
        return false;
    };
    const RULES: [&str; 9] = [
        "CHECK",
        "REFERENCES",
        "UNIQUE",
        "PRIMARY",
        "GENERATED",
        "AS",
        "CURRENT_TIMESTAMP",
        "CURRENT_DATE",
        "CURRENT_TIME",
    ];
    !added.contains('(') && !words(added).iter().any(|w| RULES.contains(&w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as Go leaves it, with a row, and the manifest of its backup.
    fn go_file(dir: &Path) -> (std::path::PathBuf, Options) {
        let path = dir.join("nutreek.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(BASELINE).unwrap();
        conn.execute_batch(SEED).unwrap();
        conn.execute_batch(
            "CREATE TABLE goose_db_version (id INTEGER PRIMARY KEY AUTOINCREMENT,
                version_id INTEGER NOT NULL, is_applied INTEGER NOT NULL, tstamp TIMESTAMP);
             INSERT INTO goose_db_version (version_id, is_applied) VALUES (0, 1), (57, 1);
             INSERT INTO users (id, email, password_hash, display_name) VALUES (7, 'a@example.com', '', 'Ada');",
        )
        .unwrap();
        drop(conn);
        let mut options = Options::new(dir.join("backups"));
        options.manifest = Some(Manifest {
            id: "m1".into(),
            source_sha256: hash(&path),
        });
        (path, options)
    }

    fn hash(path: &Path) -> String {
        let bytes = std::fs::read(path).unwrap();
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn step(sql: &'static str) -> [Migration; 1] {
        [Migration { name: "test", sql }]
    }

    fn refusal(r: Result<Connection>) -> String {
        match r {
            Err(Error::Refused(why)) => why,
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn migrations_that_break_the_phase_a_rule_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (path, options) = go_file(dir.path());
        let before = hash(&path);
        for sql in [
            "CREATE TABLE t (user_id INTEGER REFERENCES users(id))",
            "CREATE TABLE t (user_id INTEGER, FOREIGN KEY (user_id) REFERENCES Users(id))",
            "CREATE UNIQUE INDEX i ON users(lower(email))",
            "CREATE TRIGGER t AFTER INSERT ON users BEGIN SELECT 1; END",
            "CREATE TABLE t (id INTEGER); CREATE TRIGGER g AFTER INSERT ON t BEGIN DELETE FROM users; END",
            "ALTER TABLE users ADD COLUMN x INTEGER CHECK (x > 0)",
            "ALTER TABLE users ADD COLUMN x INTEGER REFERENCES recipes(id)",
            "ALTER TABLE users RENAME COLUMN locale TO language",
            "ALTER TABLE users DROP COLUMN locale",
            "ALTER TABLE users RENAME TO people",
            "DROP TABLE sessions",
            "DROP INDEX idx_meals_plan_day",
            "UPDATE users SET locale = 'it'",
            "DELETE FROM users",
            "INSERT INTO instance_settings VALUES ('a', 'b')",
            "INSERT INTO goose_db_version (version_id, is_applied) VALUES (58, 1)",
        ] {
            let why = refusal(run(&path, &options, &step(sql)));
            assert!(why.contains("(test) was not applied"), "{sql}: {why}");
            let conn = Connection::open(&path).unwrap();
            assert!(!table_exists(&conn, "schema_meta").unwrap(), "{sql}");
            drop(conn);
            assert_eq!(hash(&path), before, "{sql}");
        }
    }

    #[test]
    fn additions_are_applied_once_after_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut options) = go_file(dir.path());
        let steps = [
            Migration {
                name: "add",
                sql: "CREATE TABLE t (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, a TEXT UNIQUE);
                      CREATE TABLE u (t_id INTEGER REFERENCES t(id) ON DELETE CASCADE);
                      CREATE INDEX i ON users(created_at);
                      ALTER TABLE users ADD COLUMN x INTEGER NOT NULL DEFAULT 3;
                      ALTER TABLE weekly_plans ADD COLUMN y TEXT;
                      UPDATE users SET x = id;",
            },
            Migration {
                name: "again",
                sql: "INSERT INTO t (user_id) VALUES (7)",
            },
        ];
        drop(run(&path, &options, &steps[..1]).unwrap());
        // The file is not the one of the manifest any more, and that is fine.
        let conn = run(&path, &options, &steps).unwrap();
        let sql = "SELECT group_concat(name || coalesce(manifest_id, '-'), ' ') FROM schema_meta";
        let got: String = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(got, "addm1 again-");
        let got: (i64, i64) = conn
            .query_row("SELECT x, (SELECT count(*) FROM t) FROM users", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(got, (7, 1));
        drop(conn);

        let backups = std::fs::read_dir(&options.backup_dir).unwrap();
        let mut backups: Vec<_> = backups.map(|f| f.unwrap().path()).collect();
        backups.sort();
        assert_eq!(backups.len(), 2);
        let first = Connection::open(&backups[0]).unwrap();
        assert!(!table_exists(&first, "schema_meta").unwrap());
        // 09, section 14 item 7: a copy keeps the setting.
        let of = |c: &Connection| -> i64 {
            c.query_row("PRAGMA auto_vacuum", [], |r| r.get(0)).unwrap()
        };
        assert_eq!(of(&first), of(&Connection::open(&path).unwrap()));

        options.manifest.as_mut().unwrap().id = "m2".into();
        assert!(refusal(run(&path, &options, &steps)).contains("not the one"));
        options.manifest = None;
        assert!(refusal(run(&path, &options, &steps[..1])).contains("newer"));
        run(&path, &options, &steps).unwrap();
    }

    #[test]
    fn files_that_are_not_ready_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut options) = go_file(dir.path());
        let manifest = options.manifest.take();
        assert!(refusal(open(&path, &options)).contains("needs the manifest"));
        options.manifest = manifest;
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("UPDATE users SET locale = 'en'")
            .unwrap();
        assert!(refusal(open(&path, &options)).contains("changed since"));
        conn.execute_batch("DELETE FROM goose_db_version WHERE version_id = 57")
            .unwrap();
        assert!(refusal(open(&path, &options)).contains("only 57"));
        conn.execute_batch("DROP TABLE goose_db_version").unwrap();
        assert!(refusal(open(&path, &options)).contains("not a Nutreek"));
    }

    /// The database and its journal as they are in the middle of a transaction: what a killed
    /// process leaves.
    fn killed(path: &Path, dir: &Path, journal: &str) -> std::path::PathBuf {
        let mut conn = Connection::open(path).unwrap();
        conn.pragma_update(None, "cache_size", 1).unwrap();
        let tx = conn.transaction().unwrap();
        let mut row = tx
            .prepare("INSERT INTO instance_settings VALUES (?, hex(zeroblob(1000)))")
            .unwrap();
        for i in 0..500 {
            row.execute([i]).unwrap();
        }
        std::fs::create_dir_all(dir).unwrap();
        let copy = dir.join("nutreek.db");
        std::fs::copy(path, &copy).unwrap();
        let name = |p: &Path| format!("{}{journal}", p.display());
        assert!(std::fs::copy(name(path), name(&copy)).unwrap() > 0);
        copy
    }

    #[test]
    fn a_stop_half_way_does_not_block_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut options) = go_file(dir.path());
        for (mode, journal) in [("DELETE", "-journal"), ("WAL", "-wal")] {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "journal_mode", mode).unwrap();
            drop(conn);
            options.manifest.as_mut().unwrap().source_sha256 = hash(&path);
            let copy = killed(&path, &dir.path().join(mode), journal);
            let conn = open(&copy, &options).unwrap();
            let sql = "SELECT count(*) FROM instance_settings";
            let n: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{mode}");
            backup::integrity(&conn).unwrap();
        }
    }

    #[test]
    fn a_manifest_without_its_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (_, mut options) = go_file(dir.path());
        let path = dir.path().join("mistyped.db");
        assert!(refusal(open(&path, &options)).contains("no database in"));
        assert!(!path.exists());
        std::fs::write(&path, "").unwrap();
        assert!(refusal(open(&path, &options)).contains("no database in"));
        // A database this app made has no manifest.
        let manifest = options.manifest.take();
        drop(open(&path, &options).unwrap());
        options.manifest = manifest;
        assert!(refusal(open(&path, &options)).contains("not the one"));
    }

    #[test]
    fn a_start_refused_for_its_key_leaves_the_file_of_go() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut options) = go_file(dir.path());
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO store_plugins (user_id, name, base_url, token_sealed, position)
                 VALUES (7, 'Own', 'https://a.example', 'sealed with another key', 0)",
        )
        .unwrap();
        drop(conn);
        let before = hash(&path);
        options.manifest.as_mut().unwrap().source_sha256 = before.clone();
        assert!(refusal(open(&path, &options)).contains("set NUTREEK_SECRET_KEY"));
        let key = nutreek_domain::sealed::SecretBox::new("a made-up wrong key").unwrap();
        options.secret = Some(key);
        assert!(refusal(open(&path, &options)).contains("1 stay closed"));
        assert_eq!(hash(&path), before);
    }

    #[test]
    fn a_failed_migration_leaves_one_backup() {
        let dir = tempfile::tempdir().unwrap();
        let (path, options) = go_file(dir.path());
        for _ in 0..3 {
            refusal(run(&path, &options, &step("DROP TABLE sessions")));
        }
        assert_eq!(std::fs::read_dir(&options.backup_dir).unwrap().count(), 1);
    }

    #[test]
    fn a_running_go_app_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut options) = go_file(dir.path());
        let go = Connection::open(&path).unwrap();
        go.pragma_update(None, "journal_mode", "WAL").unwrap();
        go.busy_timeout(std::time::Duration::ZERO).unwrap();
        let write = "UPDATE users SET locale = 'en'";
        go.execute_batch(write).unwrap();
        go.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        options.manifest.as_mut().unwrap().source_sha256 = hash(&path);
        assert!(refusal(open(&path, &options)).contains("another program"));

        // Not closed: its last write is in the -wal file only, and stays there.
        go.execute_batch("UPDATE users SET locale = 'it'").unwrap();
        let copy = dir.path().join("copy.db");
        std::fs::copy(&path, &copy).unwrap();
        std::fs::copy(
            dir.path().join("nutreek.db-wal"),
            dir.path().join("copy.db-wal"),
        )
        .unwrap();
        assert!(refusal(open(&copy, &options)).contains("did not close"));
        assert_eq!(
            hash(&copy),
            options.manifest.as_ref().unwrap().source_sha256
        );
        drop(go);

        // While the migration runs nobody else gets in, also after the file was read.
        options.manifest.as_mut().unwrap().source_sha256 = hash(&path);
        let mut file = File::open(&path).unwrap();
        let ours = lock(&path).unwrap();
        check_source(&ours, &mut file, None, options.manifest.as_ref().unwrap()).unwrap();
        let go = Connection::open(&path).unwrap();
        go.busy_timeout(std::time::Duration::ZERO).unwrap();
        assert!(go.execute_batch(write).is_err());
        drop(ours);
        go.execute_batch(write).unwrap();
    }
}
