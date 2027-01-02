//! The statistics: what Go does otherwise. The rest is in `compare.py`.

use jiff::ToSpan;
use nutreek_domain::date::monday_of;
use nutreek_store::{FoodId, weeks, weight};

use super::account::{say, signed_in};
use super::*;

const ACCEPT: &str = "/tdee/accept";

/// The last finished week, 2100 kcal on its Monday, and the same weight at its two ends.
fn measured(app: &App, user: UserId) {
    let this = monday_of(super::super::week::today());
    let monday = this.saturating_sub(7.days());
    write(app, |tx| {
        let sql = "INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100,
                       carbs_per_100, fat_per_100) VALUES (90001, 'local', 'Rice', 'g', 350, 7, 78, 1)";
        tx.execute(sql, [])?;
        let week = weeks::open(tx, user, monday)?.id;
        let meal = weeks::add_meal(tx, user, week, 0, "Lunch", "", "")?;
        weeks::add_item(tx, user, meal, FoodId::Ingredient(90001), 600.0, "g")?;
        for day in [monday, this] {
            weight::log(tx, user, day, 70.0, None)?;
        }
        Ok(())
    });
}

fn goal(app: &App, user: UserId) -> Option<f64> {
    write(app, |tx| users::get(tx, user)).profile.targets.kcal
}

/// Go saves any number between 500 and 8000, also for who has no estimate (DV-215).
#[tokio::test]
async fn only_the_estimate_becomes_the_goal() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let changed = say("stats.tdee.changed");
    for ready in [false, true] {
        if ready {
            measured(&app, ada);
        }
        for kcal in ["1234", "2100.4", "2101"] {
            let page = browser.post(ACCEPT, &[("estimated_tdee", kcal)]).await;
            assert_eq!((page.status, &*page.location), (303, "/stats"), "{kcal}");
            assert!(browser.get("/stats").await.body.contains(&changed));
            assert_eq!(goal(&app, ada), None, "{kcal}, {ready}");
        }
    }
    let page = browser.post(ACCEPT, &[("estimated_tdee", "2100")]).await;
    assert_eq!((page.status, &*page.location), (303, "/stats"));
    assert_eq!(goal(&app, ada), Some(2100.0));
    let body = browser.get("/stats").await.body;
    assert!(body.contains("Calorie goal updated to 2100 kcal/day."));
}

/// DV-216.
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let (_dir, app, ada) = site(Settings::default());
    measured(&app, ada);
    ends_meanwhile(&app, ACCEPT, &[("estimated_tdee", "2100")]).await;
    assert_eq!(goal(&app, ada), None);
}

/// Go shows what it could not read as weeks without meals, water or weigh-ins (DV-217).
#[tokio::test]
async fn what_cannot_be_read_is_an_error() {
    for table in ["water_logs", "weight_logs", "workout_logs"] {
        let (_dir, app, ada) = site(Settings::default());
        measured(&app, ada);
        let mut browser = signed_in(&app).await;
        assert_eq!(browser.get("/stats").await.status, 200);
        write(&app, |tx| {
            Ok(tx.execute_batch(&format!("DROP TABLE {table}"))?)
        });
        assert_eq!(browser.get("/stats").await.status, 500, "{table}");
    }
}
