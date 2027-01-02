//! The people who share the week of the user, in the settings: each has a name and a calorie goal of
//! their own, and no account.
//!
//! A person of another account answers as one that is not there.

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use nutreek_domain::household::ratio;
use nutreek_domain::number::non_negative;
use nutreek_store::household::{self, MAX_PEOPLE, Person};

use super::account::Me;
use super::profile::part_unread;
use super::settings::Sent;
use super::*;
use crate::layers::not_found;

const PAGE: &str = "/settings/household";

type Id = Result<Path<i64>, PathRejection>;

#[derive(Template)]
#[template(path = "household.html")]
struct Page {
    f: Frame,
    /// The goal of the owner, 0 until there is one.
    goal: f64,
    people: Vec<Person>,
}

impl Page {
    fn can_add(&self) -> bool {
        (self.people.len() as i64) < MAX_PEOPLE
    }

    fn num(&self, kcal: &f64) -> String {
        self.f.lang.num(*kcal)
    }

    /// What the quantities of the owner are multiplied by; only when the owner has a goal.
    fn ratio(&self, person: &Person) -> String {
        self.f.lang.dec(ratio(person.target_kcal, self.goal), 2)
    }
}

/// `GET /settings/household`.
pub(crate) async fn page(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let look = visit.look(&app, &user, |c, id| {
        let goal = users::get(c, id)?.profile.targets.kcal;
        Ok((goal.unwrap_or_default(), household::list(c, id)?))
    });
    let (goal, people) = look.await?;
    let f = visit.frame(&app).await;
    Ok(visit.page(StatusCode::OK, &Page { f, goal, people }))
}

/// Runs a change of a person, and leads back to the page. What is not valid changes nothing.
async fn change(
    app: &App,
    user: &User,
    visit: &Visit,
    f: impl FnOnce(&Write<'_>, UserId) -> Result<(), Error> + Send + 'static,
) -> Answer {
    let done = visit.act(app, user, move |tx, row, id| {
        match f(tx, id) {
            Err(Error::NotFound(What::Person)) => return Ok(false),
            Err(Error::Invalid(_)) => sessions::put(tx, row, "flash", "household.error.invalid")?,
            done => done?,
        }
        Ok(true)
    });
    Ok(if done.await? {
        see_other(PAGE)
    } else {
        not_found()
    })
}

/// The name and the goal of the form. A goal that is not a number is 0, which no person can have.
fn fields(sent: Sent) -> (String, f64) {
    let kcal = non_negative(sent.get("target_kcal").trim());
    (sent.get("name").to_owned(), kcal.unwrap_or_default())
}

/// `POST /settings/household`: a new person.
pub(crate) async fn add(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let (name, kcal) = fields(sent);
    change(&app, &user, &visit, move |tx, id| {
        household::add(tx, id, &name, kcal).map(drop)
    })
    .await
}

/// `POST /settings/household/{id}`.
pub(crate) async fn save(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    person: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(person)) = person else {
        return Ok(not_found());
    };
    part_unread(&visit, &sent)?;
    let (name, kcal) = fields(sent);
    change(&app, &user, &visit, move |tx, id| {
        household::update(tx, id, person, &name, kcal)
    })
    .await
}

/// `POST /settings/household/{id}/delete`: with all that was changed for them.
pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    person: Id,
) -> Answer {
    let Ok(Path(person)) = person else {
        return Ok(not_found());
    };
    change(&app, &user, &visit, move |tx, id| {
        household::delete(tx, id, person)
    })
    .await
}
