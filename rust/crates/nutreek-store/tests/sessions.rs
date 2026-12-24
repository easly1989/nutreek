//! Sessions and wrong passwords, at the times the tests choose.

mod common;

use common::{accounts, fresh};
use jiff::{SignedDuration, Timestamp};
use nutreek_store::login_failures::{self, Counter};
use nutreek_store::{Db, Options, sessions, users};

const DAY: i64 = 24 * 3600;

fn at(seconds: i64) -> Timestamp {
    "2026-12-24T10:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_secs(seconds)
}

#[test]
fn a_session_ends_after_7_days_without_use_or_after_30() {
    let (_dir, db) = fresh();
    let (alice, _) = accounts(&db);
    let get = |hash: &'static str, now| {
        let found = db.read_blocking(|c| sessions::get(c, hash, at(now)));
        found.unwrap()
    };
    let refresh = |hash: &'static str, now| {
        let left = db.write_blocking(|tx| sessions::refresh(tx, hash, at(now)));
        left.unwrap()
    };
    for hash in ["idle", "used"] {
        let left = db.write_blocking(|tx| sessions::sign_in(tx, None, hash, alice, "s", at(0)));
        assert_eq!(left.unwrap(), 7 * DAY);
    }
    assert!(get("idle", 7 * DAY - 1).is_some_and(|s| s.user == Some(alice) && s.stamp == "s"));
    assert!(get("idle", 7 * DAY).is_none());
    assert_eq!(refresh("idle", 7 * DAY), None, "it does not come back");

    // A use is written down when the last one is 5 minutes old, not at every request.
    let used = get("used", 0).unwrap();
    assert!(!used.is_stale(at(299)) && used.is_stale(at(300)));
    for day in (6..30).step_by(6) {
        assert_eq!(refresh("used", day * DAY), Some(DAY * (30 - day).min(7)));
    }
    let last = get("used", 30 * DAY - 1).unwrap();
    assert!(
        !last.is_stale(at(30 * DAY - 1)),
        "no use moves the deadline"
    );
    assert!(get("used", 30 * DAY).is_none());

    let gone = db.write_blocking(|tx| sessions::delete_expired(tx, at(29 * DAY)));
    assert_eq!(gone.unwrap(), 1);
    assert!(get("used", 29 * DAY).is_some());
}

#[test]
fn a_sign_in_changes_the_token_and_keeps_the_data() {
    let (_dir, db) = fresh();
    let (alice, bob) = accounts(&db);
    let done = db.write_blocking(|tx| {
        sessions::sign_in(tx, None, "first", alice, "a", at(0))?;
        sessions::put(tx, "first", "flash", "\"perché\"?")?;
        sessions::sign_in(tx, Some("first"), "second", alice, "a", at(DAY))?;
        assert!(
            sessions::get(tx, "first", at(DAY))?.is_none(),
            "the old token is worth nothing"
        );
        let second = sessions::get(tx, "second", at(8 * DAY - 1))?;
        assert_eq!(second.unwrap().user, Some(alice), "the time starts again");
        assert_eq!(
            sessions::take(tx, "second", "flash")?.as_deref(),
            Some("\"perché\"?")
        );
        assert_eq!(sessions::take(tx, "second", "flash")?, None);
        // Data of a session that ended does not come back.
        sessions::put(tx, "second", "flash", "old")?;
        sessions::sign_in(tx, Some("second"), "third", alice, "a", at(20 * DAY))?;
        assert_eq!(sessions::take(tx, "third", "flash")?, None);

        // Neither does that of another account, while that of nobody yet goes on.
        sessions::put(tx, "third", "flash", "of alice")?;
        sessions::sign_in(tx, Some("third"), "fourth", bob, "b", at(20 * DAY))?;
        assert_eq!(sessions::take(tx, "fourth", "flash")?, None);
        sessions::put(tx, "fourth", "flash", "of nobody")?;
        tx.execute("UPDATE user_sessions SET user_id = NULL", [])?;
        sessions::sign_in(tx, Some("fourth"), "third", bob, "b", at(20 * DAY))?;
        sessions::take(tx, "third", "flash")
    });
    assert_eq!(done.unwrap().as_deref(), Some("of nobody"));

    // What happens with it in a transaction that is undone is undone too.
    let undone = db.write_blocking(|tx| {
        sessions::put(tx, "third", "undo", "x")?;
        Err::<(), _>(nutreek_store::Error::Empty)
    });
    undone.unwrap_err();
    let kept = db.write_blocking(|tx| sessions::take(tx, "third", "undo"));
    assert_eq!(kept.unwrap(), None);
}

#[test]
fn a_deleted_account_has_no_session_left() {
    let (_dir, db) = fresh();
    let (alice, bob) = accounts(&db);
    let done = db.write_blocking(|tx| {
        for (hash, user) in [("phone", alice), ("desk", alice), ("other", bob)] {
            sessions::sign_in(tx, None, hash, user, "s", at(0))?;
        }
        assert!(login_failures::begin(
            tx,
            &Counter::email("alice@x.example"),
            at(0)
        )?);
        users::delete(tx, alice)?;
        for (hash, there) in [("phone", false), ("desk", false), ("other", true)] {
            assert_eq!(sessions::get(tx, hash, at(1))?.is_some(), there, "{hash}");
        }
        login_failures::count(tx, &Counter::email("alice@x.example"))
    });
    assert_eq!(done.unwrap(), 0);
}

#[test]
fn wrong_passwords_make_the_next_try_wait() {
    let (dir, db) = fresh();
    let (alice, _) = accounts(&db);
    let may = |db: &Db, email: &str, now| {
        let may =
            db.write_blocking(|tx| login_failures::begin(tx, &Counter::email(email), at(now)));
        may.unwrap()
    };
    for email in ["alice@x.example", "nobody@x.example"] {
        for i in 0..10 {
            assert!(may(&db, email, i), "{email} {i}");
        }
        // The tenth was at 9: a minute, then two. A refused try changes nothing.
        assert!(!may(&db, email, 10) && !may(&db, email, 68) && may(&db, email, 69));
        assert!(!may(&db, email, 69 + 119));
    }
    // The spelling of the address does not matter, another address has its own count.
    assert!(!may(&db, " ALICE@x.example ", 70));
    assert!(may(&db, "bob@x.example", 70));

    // A restart forgets nothing.
    drop(db);
    let options = Options::new(dir.path().join("backups"));
    let db = Db::open(&dir.path().join("nutreek.db"), &options).unwrap();
    assert!(!may(&db, "nobody@x.example", 69 + 119));

    // A new password does, and so does a day without tries.
    let done = db.write_blocking(|tx| users::set_password(tx, alice, "new"));
    done.unwrap();
    assert!(may(&db, "alice@x.example", 71));
    let count = |email: &str| {
        db.read_blocking(|c| login_failures::count(c, &Counter::email(email)))
            .unwrap()
    };
    assert_eq!(
        (count("alice@x.example"), count("nobody@x.example")),
        (1, 11)
    );
    assert!(may(&db, "nobody@x.example", 69 + DAY));
    assert_eq!(count("nobody@x.example"), 1);
    let gone = db.write_blocking(|tx| login_failures::delete_old(tx, at(71 + DAY)));
    assert_eq!(gone.unwrap(), 2, "alice and bob");
    // The clean-up runs every few minutes, and anybody can add rows.
    let plan = db.read_blocking(|c| {
        let sql = "EXPLAIN QUERY PLAN DELETE FROM login_failures WHERE last_at <= 0";
        Ok(c.query_row(sql, [], |r| r.get::<_, String>(3))?)
    });
    let plan = plan.unwrap();
    assert!(plan.contains("idx_login_failures_last"), "{plan}");
}
