//! The people of the household: what Go does otherwise. The rest is in `compare.py`.

use nutreek_store::household::{self, Person};

use super::account::{say, signed_in};
use super::*;

const PAGE: &str = "/settings/household";

fn people(app: &App, user: UserId) -> Vec<Person> {
    write(app, |tx| household::list(tx, user))
}

/// Ada has one person, and so has Bob.
fn two_households(app: &App, ada: UserId) -> (UserId, i64, i64) {
    write(app, |tx| {
        let bob = users::create(tx, "bob@example.com", "x", "Bob")?;
        let mine = household::add(tx, ada, "Luca", 2400.0)?;
        Ok((bob, mine, household::add(tx, bob, "Theirs", 1900.0)?))
    })
}

/// A person of another answers as one that is not there, and stays as it is.
#[tokio::test]
async fn a_person_of_another() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let (bob, mine, theirs) = two_households(&app, ada);
    let good = [("name", "Mine now"), ("target_kcal", "2000")];
    let mut said = Vec::new();
    for id in [theirs, theirs + 100] {
        for (path, form) in [("", &good[..]), ("/delete", &[])] {
            let page = browser.post(&format!("{PAGE}/{id}{path}"), form).await;
            assert_eq!(page.status, 404, "{id}{path}");
            said.push(page.body);
        }
    }
    assert!(said[..2] == said[2..]);
    assert!(!browser.get(PAGE).await.body.contains("Theirs"));
    assert_eq!(people(&app, bob)[0].name, "Theirs");
    assert_eq!(people(&app, ada)[0].id, mine);
}

/// Saved without a field that was not read, a name would be refused as if it had been empty (DV-216).
#[tokio::test]
async fn a_form_not_read_whole() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let (_, mine, _) = two_households(&app, ada);
    let before = people(&app, ada);
    let token = url_query(&browser.form_token().await);
    for path in [PAGE.to_owned(), format!("{PAGE}/{mine}")] {
        let form = format!("csrf_token={token}&name=%G1&target_kcal=2000");
        let page = browser.send("POST", &path, &form).await;
        assert_eq!(
            (page.status, page.body.trim_end()),
            (400, &*say("week.error.invalid_form"))
        );
    }
    assert!(people(&app, ada) == before);
}

/// A goal that is saved can be saved again: in Go the field rounds it, and a browser takes from it only
/// tens (DV-218).
#[tokio::test]
async fn a_goal_is_shown_as_it_is() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    for (typed, shown) in [("2345,5", "2345.5"), ("2429", "2429")] {
        let form = [("name", "Luca"), ("target_kcal", typed)];
        assert_eq!(browser.post(PAGE, &form).await.location, PAGE);
        let field = format!("step=\"any\" value=\"{shown}\"");
        assert!(browser.get(PAGE).await.body.contains(&field), "{typed}");
    }
    // The two people, and the new one.
    let body = browser.get(PAGE).await.body;
    let fields = |step: &str| {
        body.matches(&format!("max=\"6000\" step=\"{step}\""))
            .count()
    };
    assert_eq!((fields("any"), fields("10")), (3, 0));
    let goals: Vec<_> = people(&app, ada).iter().map(|p| p.target_kcal).collect();
    assert_eq!(goals, [2345.5, 2429.0]);
}

/// A change that waits for the database is not made once the session ended (DV-216).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let (_dir, app, ada) = site(Settings::default());
    let (_, mine, _) = two_households(&app, ada);
    let before = people(&app, ada);
    let good = [("name", "Sara"), ("target_kcal", "2000")];
    let one = format!("{PAGE}/{mine}");
    let delete = format!("{one}/delete");
    for (path, form) in [(PAGE, &good[..]), (&one, &good), (&delete, &[])] {
        ends_meanwhile(&app, path, form).await;
    }
    assert!(people(&app, ada) == before);
}
