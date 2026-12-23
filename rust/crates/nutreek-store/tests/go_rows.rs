//! Rows written by the Go app are read as Go reads them, and stay as they are. `oracle/rows` makes
//! go_rows.json with the repositories of the Go app.

mod common;

use common::{accounts, fresh, user, why};
use jiff::Timestamp;
use jiff::civil::date;
use nutreek_domain::nutrition::Food;
use nutreek_domain::sealed::SecretBox;
use nutreek_store::{
    Db, ingredients, notifications, passkeys, subscriptions, two_factor, users, water, weeks,
    weight,
};
use serde_json::Value;

fn recording() -> (tempfile::TempDir, Db, Value) {
    let rec: Value = serde_json::from_str(include_str!("go_rows.json")).unwrap();
    let (dir, db) = fresh();
    db.write_blocking(|tx| {
        for sql in rec["Inserts"].as_array().unwrap() {
            assert_eq!(tx.execute(sql.as_str().unwrap(), [])?, 1);
        }
        Ok(())
    })
    .unwrap();
    (dir, db, rec["Read"].clone())
}

fn time(v: &Value) -> Option<Timestamp> {
    v.as_str().map(|t| t.parse().unwrap())
}

#[test]
fn accounts_and_secrets() {
    let (_dir, db, go) = recording();
    let ada = user(1);
    db.read_blocking(|c| {
        // An address is looked for as it is typed.
        let u = users::by_email(c, " ADA@x.example ")?;
        let want = &go["User"];
        assert_eq!(u.display_name, want["DisplayName"].as_str().unwrap());
        assert_eq!(u.password_hash, want["PasswordHash"].as_str().unwrap());
        assert_eq!(Some(u.created_at), time(&want["CreatedAt"]));
        assert_eq!(u.water_target_ml, want["WaterTargetML"].as_i64().unwrap());
        assert!(u.is_coach && u.show_recipe_photos && !u.keep_awake);
        assert!(u.profile.weight_kg.is_none() && u.onboarding_completed_at.is_none());

        // The time has a zone and nanoseconds.
        let s = subscriptions::get(c, ada)?.unwrap();
        let want = &go["Subscription"];
        assert_eq!(s.expires_at, time(&want["ExpiresAt"]));
        assert_eq!(Some(s.started_at), time(&want["StartedAt"]));
        let end = s.expires_at.unwrap();
        assert!(s.is_active(end - jiff::SignedDuration::from_nanos(1)) && !s.is_active(end));

        let s = two_factor::get(c, ada)?;
        let want = &go["TwoFactor"];
        assert_eq!(s.totp_secret, want["TOTPSecret"].as_str().unwrap());
        let sealer = SecretBox::new("made-up key of the tests, not a real one").unwrap();
        assert_eq!(sealer.open(&s.totp_secret).unwrap(), "MADE UP TOTP SEED");
        assert!(s.totp_on && !s.email_on);
        assert_eq!(s.last_step, want["LastStep"].as_i64().unwrap());
        assert_eq!(
            s.email_code_expires,
            want["EmailCodeExpires"].as_i64().unwrap()
        );

        let [key] = &passkeys::list(c, ada)?[..] else {
            panic!("not one passkey");
        };
        let want = &go["Passkeys"][0];
        assert_eq!(key.credential, want["Credential"].as_str().unwrap());
        assert_eq!(key.name, want["Name"].as_str().unwrap());
        assert_eq!(
            key.user_handle,
            b"a made-up handle of 32 bytes \x00\x80\xff"
        );
        assert_eq!(key.credential_id, [0, 1, 2, 253, 254, 255]);
        assert_eq!(Some(key.created_at), time(&want["CreatedAt"]));
        assert_eq!(
            passkeys::by_credential_id(c, &key.credential_id)?.id,
            key.id
        );

        let [device] = &notifications::devices(c, ada)?[..] else {
            panic!("not one device");
        };
        let want = &go["Devices"][0];
        for (got, field) in [
            (&device.endpoint, "Endpoint"),
            (&device.p256dh, "P256dh"),
            (&device.auth, "Auth"),
        ] {
            assert_eq!(got, want[field].as_str().unwrap());
        }
        assert_eq!(notifications::settings(c, ada)?.time_zone, "Europe/Rome");
        Ok(())
    })
    .unwrap();
}

#[test]
fn food_and_logs() {
    let (_dir, db, go) = recording();
    let ada = user(1);
    db.read_blocking(|c| {
        let i = ingredients::get(c, 1)?;
        let want = &go["Ingredient"];
        let same = |got: f64, field: &str| {
            assert_eq!(
                got.to_bits(),
                want[field].as_f64().unwrap().to_bits(),
                "{field}"
            );
        };
        same(i.food.per_100.kcal, "KcalPer100");
        same(i.food.per_100.carbs, "CarbsPer100");
        same(i.food.unit_weight_g.unwrap(), "UnitWeightG");
        same(i.micros.sugars.unwrap(), "SugarsPer100");
        assert_eq!((i.micros.fiber, i.created_by), (None, Some(1)));
        assert_eq!(i.barcode.as_deref(), want["OFFBarcode"].as_str());
        assert_eq!(i.last_verified_at, time(&want["LastVerifiedAt"]));

        let logs = weight::last(c, ada, 10)?;
        for (log, want) in logs.iter().zip(go["Weights"].as_array().unwrap()) {
            assert_eq!(log.weight_kg, want["WeightKg"].as_f64().unwrap());
            assert_eq!(log.note.as_deref(), want["Note"].as_str());
            assert!(
                want["MeasuredAt"]
                    .as_str()
                    .unwrap()
                    .starts_with(&log.measured_at.to_string())
            );
        }
        assert_eq!(logs.len(), 2);
        let state = water::state(c, ada, date(2026, 12, 21))?;
        assert_eq!(state, (250, time(&go["WaterLast"])));

        let week = weeks::find(c, ada, date(2026, 12, 27))?.unwrap();
        assert_eq!(week.monday, date(2026, 12, 21));
        let days = weeks::load(c, ada, week.id)?;
        let meal = &days[2][0];
        assert_eq!((&*meal.start_time, &*meal.end_time), ("12:30", "13:15"));
        let item = &meal.items[0];
        assert!(item.pieces && item.quantity == 1.5);
        assert!(matches!(&item.food, Food::Ingredient(i) if i.name == "Uova"));
        Ok(())
    })
    .unwrap();
}

/// The answers of the Go driver for every form a time is stored in.
#[test]
fn stored_times() {
    let (_dir, db) = fresh();
    let (alice, _) = accounts(&db);
    let vectors = include_str!("../../../../oracle/samples/sqlite.time.jsonl");
    let mut read = 0;
    for line in vectors.lines().filter(|l| !l.is_empty()) {
        let v: Value = serde_json::from_str(line).unwrap();
        let text = v["in"]["text"].as_str().unwrap();
        db.write_blocking(|tx| Ok(tx.execute("UPDATE users SET created_at = ?", [text])?))
            .unwrap();
        let got = db.read_blocking(|c| users::get(c, alice));
        match time(&v["out"]) {
            Some(want) => {
                assert_eq!(got.ok().map(|u| u.created_at), Some(want), "{text}");
                read += 1;
            }
            None => {
                let why = why(got);
                assert!(
                    why.contains("created_at of the row that starts with 1"),
                    "{text}: {why}"
                );
            }
        }
    }
    assert!(read > 20, "only {read} times");
}
