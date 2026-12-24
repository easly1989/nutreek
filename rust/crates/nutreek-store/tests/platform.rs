//! SQLite through the store: connections, transactions, errors, values and backups (10, FX-SQLite).

mod common;

use std::sync::mpsc;
use std::time::Duration;

use common::{fresh, why};
use nutreek_domain::sealed::SecretBox;
use nutreek_store::{Constraint, Db, Error, Options, backup};
use rusqlite::{Connection, params};

fn count(db: &Db, sql: &'static str) -> i64 {
    db.read_blocking(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}

const FEATURES: &str = "SELECT count(*) FROM instance_settings";
const ADD: &str = "INSERT INTO instance_settings (key, value) VALUES (?, 'v')";

#[test]
fn every_connection_has_the_settings() {
    let (_dir, db) = fresh();
    let pragmas =
        "SELECT foreign_keys || journal_mode || synchronous || timeout FROM pragma_foreign_keys,
                   pragma_journal_mode, pragma_synchronous, pragma_busy_timeout";
    // All the readers at once, so that none is asked twice.
    let all = std::sync::Barrier::new(4);
    std::thread::scope(|s| {
        let ask = || {
            db.read_blocking(|c| {
                all.wait();
                assert!(c.execute(ADD, ["r"]).is_err(), "a reader wrote");
                Ok(c.query_row(pragmas, [], |r| r.get::<_, String>(0))?)
            })
        };
        let readers: Vec<_> = (0..4).map(|_| s.spawn(ask)).collect();
        for r in readers {
            assert_eq!(r.join().unwrap().unwrap(), "1wal15000");
        }
    });
    let writer = db.write_blocking(|tx| Ok(tx.query_row(pragmas, [], |r| r.get::<_, String>(0))?));
    assert_eq!(writer.unwrap(), "1wal15000");
}

#[test]
fn a_failed_write_leaves_nothing_and_the_connection_works() {
    let (_dir, db) = fresh();
    let failed = db.write_blocking(|tx| {
        tx.execute(ADD, ["a"])?;
        Err::<(), _>(Error::Invalid("test"))
    });
    assert!(failed.is_err());
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        db.write_blocking(|tx| -> nutreek_store::Result<()> {
            tx.execute(ADD, ["b"])?;
            panic!("in a write");
        })
    }));
    assert!(panicked.is_err());
    assert_eq!(count(&db, FEATURES), 0);
    db.write_blocking(|tx| Ok(tx.execute(ADD, ["c"])?)).unwrap();
    assert_eq!(count(&db, FEATURES), 1);
}

/// The async thread stays free while a call waits, and a panic comes back to the caller.
#[tokio::test]
async fn calls_run_off_the_async_thread() {
    let (_dir, db) = fresh();
    let (release, wait) = mpsc::channel::<i64>();
    let slow = tokio::spawn({
        let db = db.clone();
        async move { db.write(move |_| Ok(wait.recv().unwrap())).await }
    });
    tokio::task::yield_now().await;
    // With one thread, this runs only if the write above does not hold it.
    let n = db.read(|c| Ok(c.query_row(FEATURES, [], |r| r.get::<_, i64>(0))?));
    assert_eq!(n.await.unwrap(), 0);
    release.send(1).unwrap();
    slow.await.unwrap().unwrap();

    let panicked = tokio::spawn({
        let db = db.clone();
        async move {
            db.write(|_| -> nutreek_store::Result<()> { panic!("in a write") })
                .await
        }
    });
    assert!(panicked.await.unwrap_err().is_panic());
    db.write(|tx| Ok(tx.execute(ADD, ["a"])?)).await.unwrap();
}

#[test]
fn a_second_writer_is_busy_and_a_reader_is_not() {
    let (dir, db) = fresh();
    let path = dir.path().join("nutreek.db");
    // Another program that writes: the lock file is a rule of this one only.
    let other = Connection::open(&path).unwrap();
    other.busy_timeout(Duration::ZERO).unwrap();
    db.write_blocking(|tx| {
        tx.execute(ADD, ["a"])?;
        assert_eq!(
            count(&db, FEATURES),
            0,
            "a reader sees only what is committed"
        );
        let busy = other.execute(ADD, ["b"]).unwrap_err();
        assert!(matches!(Error::from(busy), Error::Busy));
        Ok(())
    })
    .unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(matches!(db.write_blocking(|_| Ok(())), Err(Error::Busy)));
    other.execute_batch("COMMIT").unwrap();
    db.write_blocking(|_| Ok(())).unwrap();
}

#[test]
fn one_process_opens_the_file() {
    let (dir, db) = fresh();
    let path = dir.path().join("nutreek.db");
    let options = Options::new(dir.path().join("backups"));
    let clone = db.clone();
    drop(db);
    assert!(why(Db::open(&path, &options)).contains("in use by another process"));
    // The same file by another name.
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let other = dir.path().join("sub/../nutreek.db");
    assert!(why(Db::open(&other, &options)).contains("in use by another process"));
    drop(clone);
    Db::open(&path, &options).unwrap();
}

/// A statement that stays open keeps SQLite from closing its connection, and then the -wal file stays.
#[test]
fn no_statement_stays_open() {
    let (dir, db) = fresh();
    let use_statements = |c: &Connection| {
        // More than a connection keeps.
        for i in 0..400 {
            c.prepare_cached(&format!("SELECT {i}"))?
                .query_row([], |_| Ok(()))?;
        }
        // Left after the first row, by the caller and by an error.
        let all = "SELECT key FROM features";
        let mut stmt = c.prepare_cached(all)?;
        assert!(stmt.query([])?.next()?.is_some());
        let mut stmt = c.prepare(all)?;
        let numbers = stmt.query_map([], |r| r.get::<_, i64>(0))?;
        assert!(numbers.collect::<rusqlite::Result<Vec<_>>>().is_err());
        Ok(())
    };
    db.write_blocking(|tx| {
        tx.execute(ADD, ["a"])?;
        assert!(tx.execute(ADD, ["a"]).is_err());
        use_statements(tx)
    })
    .unwrap();
    db.read_blocking(use_statements).unwrap();
    let wal = dir.path().join("nutreek.db-wal");
    assert!(wal.metadata().unwrap().len() > 0);
    drop(db);
    assert!(!wal.exists());
}

/// The -wal file is written back and removed when the app stops.
#[test]
fn closing_empties_the_wal() {
    let (dir, db) = fresh();
    db.write_blocking(|tx| Ok(tx.execute(ADD, ["a"])?)).unwrap();
    count(&db, FEATURES);
    let wal = dir.path().join("nutreek.db-wal");
    assert!(wal.metadata().unwrap().len() > 0);
    drop(db);
    assert!(!wal.exists());
    // The file alone is the database.
    let copy = dir.path().join("copy.db");
    std::fs::copy(dir.path().join("nutreek.db"), &copy).unwrap();
    let n: i64 = Connection::open(copy)
        .unwrap()
        .query_row(FEATURES, [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn broken_rules_have_their_name() {
    let (_dir, db) = fresh();
    for (sql, want) in [
        (
            "INSERT INTO features SELECT * FROM features LIMIT 1",
            Constraint::Unique,
        ),
        (
            "INSERT INTO water_logs (user_id, logged_at, amount_ml) VALUES (99, '2026-01-01', 1)",
            Constraint::ForeignKey,
        ),
        (
            "INSERT INTO weekly_plans (user_id, week_start) VALUES (1, NULL)",
            Constraint::NotNull,
        ),
        (
            "INSERT INTO shopping_lists (user_id, week_start, week_count) VALUES (1, '2026-01-05', 9)",
            Constraint::Check,
        ),
    ] {
        let got = db.write_blocking(|tx| Ok(tx.execute(sql, [])?));
        assert!(
            matches!(&got, Err(Error::Constraint(c, _)) if *c == want),
            "{sql}: {got:?}"
        );
    }
}

#[test]
fn values_come_back_as_they_were() {
    let (_dir, db) = fresh();
    db.write_blocking(|tx| {
        tx.execute_batch("CREATE TEMP TABLE v (x)")?;
        let one = "INSERT INTO v VALUES (?) RETURNING x";
        for n in [i64::MIN, -1, 0, (1 << 53) + 1, i64::MAX] {
            assert_eq!(tx.query_row(one, [n], |r| r.get::<_, i64>(0))?, n);
        }
        for x in [0.1 + 0.2, -0.0, 5e-324, f64::MAX, 1.0 / 3.0] {
            let got: f64 = tx.query_row(one, [x], |r| r.get(0))?;
            assert_eq!(got.to_bits(), x.to_bits(), "{x}");
        }
        let blob: Vec<u8> = (0..=255).collect();
        for b in [&blob[..], &[]] {
            assert_eq!(tx.query_row(one, [b], |r| r.get::<_, Vec<u8>>(0))?, b);
        }
        for s in ["", "perch\u{e9} \u{1f35d} \0 end"] {
            assert_eq!(tx.query_row(one, [s], |r| r.get::<_, String>(0))?, s);
        }
        let kinds: String = tx.query_row(
            "SELECT typeof(?1) || typeof(?2) || typeof(?3)",
            params![None::<&str>, "", &[] as &[u8]],
            |r| r.get(0),
        )?;
        assert_eq!(kinds, "nulltextblob");
        // Text that is not UTF-8 is an error, and not changed silently.
        let bad = tx.query_row("SELECT CAST(x'636166e9' AS TEXT)", [], |r| {
            r.get::<_, String>(0)
        });
        assert!(
            matches!(bad, Err(rusqlite::Error::Utf8Error(..))),
            "{bad:?}"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_backup_is_a_whole_database_and_the_old_ones_go() {
    let (dir, db) = fresh();
    db.write_blocking(|tx| Ok(tx.execute(ADD, ["a"])?)).unwrap();
    let backups = dir.path().join("backups");
    let names = [
        "2026-01-01T00:00:00Z",
        "2026-01-02T00:00:00Z",
        "2026-01-03T00:00:00Z",
    ]
    .map(|t| backup::file_name(&backups, t.parse().unwrap()));
    // One is made while a write is open: it has what was committed.
    db.write_blocking(|tx| {
        tx.execute(ADD, ["b"])?;
        names.iter().try_for_each(|n| db.backup_blocking(n))
    })
    .unwrap();
    db.backup_blocking(&names[0]).unwrap(); // the same name again: the new copy stays
    for (name, rows) in [(&names[0], 2), (&names[1], 1)] {
        let copy = Connection::open(name).unwrap();
        backup::integrity(&copy).unwrap();
        let got: i64 = copy.query_row(FEATURES, [], |r| r.get(0)).unwrap();
        assert_eq!(got, rows, "{}", name.display());
    }

    let other = backups.join("mine.db");
    std::fs::write(&other, "").unwrap();
    let parts = ["nutreek-backup-1.db.part", "nutreek-backup-2.db.part"].map(|p| backups.join(p));
    for (part, hours) in parts.iter().zip([2, 0]) {
        let old = std::time::SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = std::fs::File::create(part).unwrap();
        file.set_modified(old).unwrap();
    }
    backup::prune(&backups, 2).unwrap();
    assert_eq!(parts.each_ref().map(|p| p.exists()), [false, true]);
    assert_eq!(names.each_ref().map(|n| n.exists()), [false, true, true]);
    assert!(other.exists(), "only the files of the app are removed");
}

#[test]
fn a_secret_key_that_is_not_the_one_of_the_database_stops_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nutreek.db");
    let key = |k: &str| Some(SecretBox::new(k).unwrap());
    let (first, second) = ("a made-up first key", "a made-up second key");
    let mut options = Options::new(dir.path().join("backups"));
    let db = Db::open(&path, &options).unwrap();
    db.write_blocking(|tx| {
        tx.execute_batch(
            "INSERT INTO users (id, email, password_hash, display_name)
                 VALUES (1, 'a@example.com', '', 'Ada');
             INSERT INTO store_plugins (user_id, name, base_url, token_sealed, position)
                 VALUES (1, 'Built in', 'builtin://a', 'builtin', 0);",
        )?;
        Ok(())
    })
    .unwrap();
    drop(db);
    // A store built in the app holds no secret.
    let db = Db::open(&path, &options).unwrap();
    let sealed = key(first).unwrap().seal("token", [1; 12]).unwrap();
    db.write_blocking(|tx| {
        let sql = "INSERT INTO store_plugins (user_id, name, base_url, token_sealed, position)
                   VALUES (1, 'Own', 'https://a.example', ?, 1)";
        tx.execute(sql, [&sealed])?;
        Ok(())
    })
    .unwrap();
    drop(db);

    let refused = why(Db::open(&path, &options));
    assert!(refused.contains("set NUTREEK_SECRET_KEY"));
    assert!(refused.contains("--allow-unreadable-sealed"));
    options.allow_unreadable_sealed = true;
    assert_eq!(Db::open(&path, &options).unwrap().unreadable_sealed(), 1);
    options.allow_unreadable_sealed = false;
    options.secret = key(second);
    assert!(why(Db::open(&path, &options)).contains("not the key"));
    options.secret = key(first);
    let db = Db::open(&path, &options).unwrap();
    db.write_blocking(|tx| Ok(tx.execute_batch("DELETE FROM store_plugins")?))
        .unwrap();
    drop(db);
    // Nothing else is sealed now: the value of the first start still tells.
    options.secret = key(second);
    assert!(why(Db::open(&path, &options)).contains("not the key"));
    options.allow_unreadable_sealed = true;
    drop(Db::open(&path, &options).unwrap());
    options.allow_unreadable_sealed = false;
    drop(Db::open(&path, &options).unwrap());
    options.secret = key(first);
    assert!(why(Db::open(&path, &options)).contains("not the key"));
}

#[test]
fn every_sealed_secret_has_a_say_on_the_first_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nutreek.db");
    let key = |k: &str| Some(SecretBox::new(k).unwrap());
    let (old, current, typo) = (
        "a made-up old key!",
        "a made-up new key!",
        "a made-up typo key",
    );
    let mut options = Options::new(dir.path().join("backups"));
    let db = Db::open(&path, &options).unwrap();
    let sealed = |k: &str, n: u8| key(k).unwrap().seal("token", [n; 12]).unwrap();
    let rows = [sealed(old, 1), sealed(current, 2)];
    db.write_blocking(|tx| {
        tx.execute_batch(
            "INSERT INTO users (id, email, password_hash, display_name)
                 VALUES (1, 'a@example.com', '', 'Ada');",
        )?;
        for token in &rows {
            let sql = "INSERT INTO store_plugins (user_id, name, base_url, token_sealed, position)
                       VALUES (1, 'Own', 'https://a.example', ?, 0)";
            tx.execute(sql, [token])?;
        }
        Ok(())
    })
    .unwrap();
    drop(db);

    for k in [old, current] {
        options.secret = key(k);
        assert!(why(Db::open(&path, &options)).contains("of 2 sealed secrets, 1 stay closed"));
    }
    options.secret = key(current);
    options.allow_unreadable_sealed = true;
    let db = Db::open(&path, &options).unwrap();
    assert_eq!(db.unreadable_sealed(), 1);
    db.write_blocking(|tx| {
        Ok(tx.execute_batch(
            "DELETE FROM store_plugins WHERE id = (SELECT min(id) FROM store_plugins)",
        )?)
    })
    .unwrap();
    drop(db);
    // A mistyped key let in by mistake does not shut the right one out.
    options.secret = key(typo);
    drop(Db::open(&path, &options).unwrap());
    options.allow_unreadable_sealed = false;
    options.secret = key(current);
    drop(Db::open(&path, &options).unwrap());
    options.secret = key(typo);
    assert!(why(Db::open(&path, &options)).contains("not the key"));
}
