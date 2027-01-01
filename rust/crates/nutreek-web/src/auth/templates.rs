//! The templates of a week: a new one, its page with the meals of each day, and the one in use. Their
//! list is a tab of the nutrition plan, which comes with that page.
//!
//! A template of another is one that does not exist (DV-205).

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::HeaderMap;
use nutreek_domain::date;
use nutreek_store::meal_times;
use nutreek_store::templates::{self, Slot, Template as MealTemplate};

use super::account::Me;
use super::settings::Sent;
use super::week::{header, id_list, said};
use super::*;
use crate::cookies::local_path;
use crate::layers::not_found;

/// Characters of a name, of a template or of a meal.
const MAX_NAME: usize = 200;
const LIST: &str = "/piano-nutrizionale?tab=template";
/// The group of the meals of every day.
const EVERY_DAY: i64 = -1;

type Id = Result<Path<i64>, PathRejection>;

fn address(template: i64) -> String {
    format!("/templates/{template}")
}

/// Why a name is refused, `missing` when it is empty.
fn refused_name(lang: Lang, name: &str, missing: &str) -> Option<String> {
    if name.is_empty() {
        Some(i18n::t(lang, missing))
    } else if name.chars().count() > MAX_NAME {
        Some(at_most(lang, "templates.error.name_too_long", MAX_NAME))
    } else {
        None
    }
}

fn at_most(lang: Lang, key: &str, max: impl ToString) -> String {
    i18n::fill(lang, key, &[("Max", &max.to_string())])
}

/// What was done, or the answer for a template or a meal that is not there.
async fn settled<T>(
    app: &App,
    visit: &Visit,
    done: Result<Option<T>, Error>,
) -> Result<T, Response> {
    match done {
        Err(Error::NotFound(What::Template)) => Err(not_found()),
        Err(Error::NotFound(What::Slot)) => {
            let why = "templates.error.slot_not_found";
            Err(said(visit, StatusCode::NOT_FOUND, why))
        }
        done => visit.stood(app, done).await,
    }
}

/// `GET /templates`.
pub(crate) async fn list() -> Response {
    see_other(LIST)
}

#[derive(Template)]
#[template(path = "template_new.html")]
struct New {
    f: Frame,
    name: String,
    error: String,
}

/// `GET /templates/new`.
pub(crate) async fn new_form(State(app): Shared, visit: Visit) -> Response {
    let page = New {
        f: visit.frame(&app).await,
        name: String::new(),
        error: String::new(),
    };
    visit.page(StatusCode::OK, &page)
}

/// `POST /templates`.
pub(crate) async fn create(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = sent.get("name").trim().to_owned();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, session, id| {
        if let Some(why) = refused_name(lang, &name, "templates.error.name_required") {
            return Ok(Err((name, why)));
        }
        match templates::create(tx, id, &name) {
            Err(Error::TooMany(_)) => {
                let why = at_most(lang, "templates.error.too_many", templates::MAX);
                Ok(Err((name, why)))
            }
            made => {
                sessions::put(tx, session, "flash", "templates.flash.created")?;
                made.map(Ok)
            }
        }
    });
    Ok(match done.await? {
        Ok(template) => see_other(&address(template)),
        Err((name, error)) => {
            let f = visit.frame(&app).await;
            visit.page(StatusCode::UNPROCESSABLE_ENTITY, &New { f, name, error })
        }
    })
}

/// A meal of a template, with the time the user gave its name.
struct Meal {
    slot: Slot,
    time: String,
}

/// The meals of a day, or of every day.
struct Group {
    day: i64,
    label: String,
    meals: Vec<Meal>,
}

/// The form that was refused, as typed, and why.
#[derive(Default)]
struct Refused {
    name: String,
    name_error: String,
    slot_day: Option<String>,
    slot_name: String,
    slot_error: String,
}

#[derive(Template)]
#[template(path = "template_edit.html")]
struct Page {
    f: Frame,
    template: MealTemplate,
    groups: Vec<Group>,
    templates: Vec<MealTemplate>,
    refused: Refused,
}

impl Page {
    fn count(&self, meals: &[Meal]) -> String {
        let count = meals.len() as i64;
        i18n::fill_count(self.f.lang, "templates.edit.meals", count, &[])
    }

    /// The name in its field.
    fn name(&self) -> &str {
        if self.refused.name.is_empty() {
            &self.template.name
        } else {
            &self.refused.name
        }
    }

    /// What the field of a new meal of a day holds: that of the form that was sent, or else of every
    /// day.
    fn typed(&self, day: &i64) -> Option<&str> {
        let sent = self.refused.slot_day.as_deref();
        let here = sent.map_or(*day == EVERY_DAY, |sent| sent == day.to_string());
        here.then_some(&*self.refused.slot_name)
    }
}

async fn show(app: &App, user: &User, visit: &Visit, template: i64, refused: Refused) -> Answer {
    let lang = visit.lang;
    let look = visit.try_look(app, user, move |c, id| {
        let (template, slots) = templates::get(c, id, template)?;
        let times = meal_times::list(c, id)?;
        let mut groups: Vec<_> = (EVERY_DAY..=6)
            .map(|day| Group {
                day,
                label: date::day_name(lang, day),
                meals: Vec::new(),
            })
            .collect();
        for slot in slots {
            let time = meal_times::find(&times, &slot.name);
            let time = time.map(meal_times::MealTime::label).unwrap_or_default();
            if let Some(group) = groups.iter_mut().find(|g| g.day == slot.day) {
                group.meals.push(Meal { slot, time });
            }
        }
        Ok((template, groups, templates::list(c, id)?))
    });
    let (template, groups, templates) = settled(app, visit, look.await).await?;
    let status = if refused.name_error.is_empty() && refused.slot_error.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    let page = Page {
        f: visit.frame(app).await,
        template,
        groups,
        templates,
        refused,
    };
    Ok(visit.page(status, &page))
}

/// `GET /templates/{id}`.
pub(crate) async fn open(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    id: Id,
) -> Answer {
    let Ok(Path(template)) = id else {
        return Ok(not_found());
    };
    show(&app, &user, &visit, template, Refused::default()).await
}

/// `POST /templates/{id}`.
pub(crate) async fn rename(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    id: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(template)) = id else {
        return Ok(not_found());
    };
    let name = sent.get("name").trim().to_owned();
    drop(sent); // as in `login`
    if let Some(name_error) = refused_name(visit.lang, &name, "templates.error.name_required") {
        let refused = Refused {
            name,
            name_error,
            ..Refused::default()
        };
        return show(&app, &user, &visit, template, refused).await;
    }
    let done = visit.try_act(&app, &user, move |tx, session, id| {
        templates::rename(tx, id, template, &name)?;
        sessions::put(tx, session, "flash", "templates.flash.renamed")
    });
    settled(&app, &visit, done.await).await?;
    Ok(see_other(&address(template)))
}

/// `POST /templates/{id}/activate`.
pub(crate) async fn activate(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    id: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(template)) = id else {
        return Ok(not_found());
    };
    let next = local_path(sent.get("next"), LIST).to_owned();
    drop(sent); // as in `login`
    let done = visit.try_act(&app, &user, move |tx, session, id| {
        templates::set_active(tx, id, template)?;
        sessions::put(tx, session, "flash", "templates.flash.activated")
    });
    settled(&app, &visit, done.await).await?;
    Ok(see_other(&next))
}

/// `POST /templates/{id}/delete`: one that made a week stays (DV-05).
pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    id: Id,
) -> Answer {
    let Ok(Path(template)) = id else {
        return Ok(not_found());
    };
    let done = visit.try_act(&app, &user, move |tx, session, id| {
        let deleted = templates::delete(tx, id, template)?;
        let said = if deleted { "deleted" } else { "in_use" };
        sessions::put(tx, session, "flash", &format!("templates.flash.{said}"))?;
        Ok(deleted)
    });
    Ok(if settled(&app, &visit, done.await).await? {
        see_other(LIST)
    } else {
        see_other(&address(template))
    })
}

/// `POST /templates/{id}/slots`: a meal for a day, or for every day.
pub(crate) async fn add_slot(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    id: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(template)) = id else {
        return Ok(not_found());
    };
    let slot_day = sent.get("day_of_week").trim().to_owned();
    let slot_name = sent.get("slot_name").trim().to_owned();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let day = slot_day.parse().ok();
    let error = match day.filter(|day| (EVERY_DAY..=6).contains(day)) {
        None => Err(i18n::t(lang, "templates.error.day")),
        Some(day) => match refused_name(lang, &slot_name, "templates.error.meal_name_required") {
            Some(why) => Err(why),
            None => Ok(day),
        },
    };
    let slot_error = match error {
        Err(why) => why,
        Ok(day) => {
            let name = slot_name.clone();
            let done = visit.try_act(&app, &user, move |tx, _, id| {
                match templates::add_slot(tx, id, template, day, &name) {
                    Err(Error::TooMany(_)) => Ok(false),
                    done => done.map(|_| true),
                }
            });
            if settled(&app, &visit, done.await).await? {
                return Ok(see_other(&address(template)));
            }
            at_most(lang, "templates.error.too_many_meals", templates::MAX_SLOTS)
        }
    };
    let refused = Refused {
        slot_day: Some(slot_day),
        slot_name,
        slot_error,
        ..Refused::default()
    };
    show(&app, &user, &visit, template, refused).await
}

/// `POST /templates/{id}/slots/{slotID}/delete`.
pub(crate) async fn delete_slot(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Result<Path<(i64, i64)>, PathRejection>,
) -> Answer {
    let Ok(Path((template, slot))) = ids else {
        return Ok(not_found());
    };
    let done = visit.try_act(&app, &user, move |tx, _, id| {
        templates::remove_slot(tx, id, template, slot)
    });
    settled(&app, &visit, done.await).await?;
    Ok(see_other(&address(template)))
}

/// `POST /templates/{id}/days/{day}/slots/reorder`: the meals of a day, in the order they were
/// dragged to.
pub(crate) async fn reorder(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Result<Path<(i64, String)>, PathRejection>,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path((template, day))) = ids else {
        return Ok(not_found());
    };
    let refused = |status, key| Ok(said(&visit, status, key));
    let day = day.parse().ok();
    let Some(day) = day.filter(|day| (EVERY_DAY..=6).contains(day)) else {
        return refused(StatusCode::BAD_REQUEST, "templates.error.day_of_week");
    };
    let Some(order) = id_list(sent.get("ids")) else {
        return refused(StatusCode::BAD_REQUEST, "templates.error.ids");
    };
    drop(sent); // as in `login`
    let done = visit.try_act(
        &app,
        &user,
        move |tx, _, id| match templates::reorder_slots(tx, id, template, day, &order) {
            Err(Error::ReorderMismatch) => Ok(false),
            done => done.map(|()| true),
        },
    );
    if !settled(&app, &visit, done.await).await? {
        return refused(StatusCode::CONFLICT, "templates.error.order");
    }
    Ok(if header(&headers, "hx-request") == b"true" {
        StatusCode::NO_CONTENT.into_response()
    } else {
        see_other(&address(template))
    })
}
