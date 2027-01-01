//! The week of who is signed in: the page, the card of a day, the meals and the reminders added,
//! moved in time, ordered and removed, and the guided tour. The food of the meals is in `food`, what
//! is searched for it in `picker`; the files that leave and come back are in `files`; the water drunk
//! is in `water`, the workouts in `workout`.

pub(crate) mod files;
pub(crate) mod food;
pub(crate) mod picker;
pub(crate) mod water;
pub(crate) mod workout;

use std::borrow::Cow;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::HeaderMap;
use axum::http::header::HeaderName;
use jiff::civil::Date;
use jiff::{ToSpan, ZonedDateTime};
use nutreek_domain::date::{self, monday_of, parse_day};
use nutreek_store::{household, nutrition_plans, planning, templates, week_page, weeks};

use super::account::Me;
use super::profile::part_unread;
use super::settings::{Sent, pairs};
use super::*;
use crate::layers::not_found;
use crate::page::{DayMutation, EmptyWeek, Household, Today, activity_name};
use crate::routes::has_feature;

/// The parts of the page that open in a dialog.
#[derive(Template)]
#[template(path = "add_dialog.html")]
struct AddDialog {
    f: Frame,
    /// Which form, or the chooser of one.
    kind: &'static str,
    title: &'static str,
    week_start: Date,
    /// 0 is Monday.
    day: i64,
    /// The day the dialog names.
    date: Date,
    /// What the dialog of a workout shows.
    workout: workout::Form,
}

impl AddDialog {
    /// "Lunedì 12 ottobre".
    fn date_text(&self) -> String {
        let (lang, day) = (self.f.lang, self.date.day());
        let weekday = date::weekday(lang, self.date);
        format!("{weekday} {day} {}", date::month(lang, self.date))
    }

    fn activity(&self, code: &str, name: &str) -> String {
        activity_name(self.f.lang, code, name)
    }
}

/// A query as Go reads it: the first value of a name counts.
pub(super) struct Query(Vec<(String, String)>);

impl Query {
    pub(super) fn of(query: &str) -> Self {
        Self(pairs(query.as_bytes()).0)
    }

    pub(super) fn get(&self, name: &str) -> &str {
        let found = self.0.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, value)| value)
    }

    /// The Monday of `?start=`, or of this week.
    fn monday(&self) -> Date {
        let start = parse_day(self.get("start").trim());
        monday_of(start.unwrap_or_else(today))
    }
}

pub(super) fn today() -> Date {
    ZonedDateTime::now().date()
}

/// The day of the week of `monday` that `date` is, 0 to 6.
fn day_of(monday: Date, date: Date) -> Option<i64> {
    (0..7).find(|day: &i64| monday.saturating_add(day.days()) == date)
}

/// A day of the week, as a number.
fn day_number(text: &str) -> Option<i64> {
    text.parse().ok().filter(|day| (0..=6).contains(day))
}

/// The ids of a new order: a list with commas, not empty.
pub(super) fn id_list(text: &str) -> Option<Vec<i64>> {
    let parts = text.split(',').map(str::trim).filter(|p| !p.is_empty());
    let ids: Vec<i64> = parts.map(str::parse).collect::<Result<_, _>>().ok()?;
    (!ids.is_empty()).then_some(ids)
}

pub(super) fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a [u8] {
    headers.get(name).map_or(b"", HeaderValue::as_bytes)
}

fn week_url(monday: Date) -> String {
    format!("/?start={monday}")
}

fn day_url(monday: Date, day: i64) -> String {
    let date = monday.saturating_add(day.days());
    format!("/?start={monday}&day={date}")
}

/// Reads the week of `monday`, `open` being the day asked for. `fill`: with the ways to fill an
/// empty week, which only the page shows.
async fn read(
    app: &App,
    user: &User,
    visit: &Visit,
    monday: Date,
    open: Option<Date>,
    fill: bool,
) -> Result<Today, Response> {
    let lang = visit.lang;
    let read = visit.look(app, user, move |c, id| {
        let week = week_page(c, id, monday)?;
        let people = household::list(c, id)?;
        let shared = match week.plan.filter(|_| !people.is_empty()) {
            Some(plan) => (
                household::changes(c, id, plan)?,
                household::units(c, id, plan)?,
            ),
            None => Default::default(),
        };
        let base = week.user.targets.kcal.unwrap_or(0.0);
        let name = &week.user.display_name;
        let (changes, units) = shared;
        let shared = Household::new(lang, name, base, &people, changes, &units, &week.meals);
        // A week of reminders only is still to be filled (DV-130).
        let empty = if fill && week.meals.iter().flatten().all(|m| m.is_reminder) {
            let before = monday.saturating_sub(7.days());
            let prev_meals = match weeks::find(c, id, before)? {
                Some(before) => weeks::count_meals(c, id, before.id)?,
                None => 0,
            };
            Some(EmptyWeek {
                templates: templates::list(c, id)?,
                prev_meals,
                generate: nutrition_plans::has_items(c, id)?,
                auto_plan: false,
            })
        } else {
            None
        };
        Ok((week, shared, empty))
    });
    let (week, shared, empty) = read.await?;
    let mut page = Today::new(week, monday, today(), open);
    page.set_household(shared);
    page.empty = empty;
    Ok(page)
}

/// `GET /` of who is signed in.
pub(super) async fn dashboard(app: &App, user: &User, visit: &Visit, query: &str) -> Answer {
    let query = Query::of(query);
    let open = parse_day(query.get("day"));
    let mut page = read(app, user, visit, query.monday(), open, true).await?;
    if let Some(empty) = page.empty.as_mut().filter(|e| e.generate) {
        empty.auto_plan = has_feature(app, Some(user), "auto_plan").await;
    }
    page.f = visit.frame(app).await;
    Ok(visit.page(StatusCode::OK, &page))
}

/// The card of `date`, with its tab and the totals of its week; `also` is another day of the week
/// whose tab is sent too.
async fn card(app: &App, user: &User, visit: &Visit, date: Date, also: Option<i64>) -> Answer {
    let mut page = read(app, user, visit, monday_of(date), Some(date), false).await?;
    page.f = visit.fragment(app);
    page.oob = true;
    page.also = also.and_then(|day| usize::try_from(day).ok());
    Ok(visit.page(StatusCode::OK, &DayMutation(page)))
}

/// `GET /days/{date}`.
pub(crate) async fn day_card(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    date: Result<Path<String>, PathRejection>,
) -> Answer {
    let Some(date) = date.ok().and_then(|Path(date)| parse_day(&date)) else {
        return Ok(not_found());
    };
    card(&app, &user, &visit, date, None).await
}

/// How a change of the week went.
enum Done {
    /// The day of the meal.
    Day(i64),
    /// The whole week was filled or emptied: the message that says so.
    Week(&'static str),
    /// The message that says why not, a key or a text already translated, and the day of what was
    /// asked, when it is known.
    Refused(Cow<'static, str>, Option<i64>),
    /// Why not, in plain text whoever asked.
    Error(StatusCode, &'static str),
    /// The page of the 404.
    Gone,
}

impl Done {
    const NO_MEAL: Self = Self::Error(StatusCode::NOT_FOUND, "week.error.meal_not_found");

    fn refused(why: &'static str, day: Option<i64>) -> Self {
        Self::Refused(Cow::Borrowed(why), day)
    }
}

/// An error in plain text, in the language of the page.
pub(super) fn said(visit: &Visit, status: StatusCode, key: &str) -> Response {
    text(status, &i18n::t(visit.lang, key))
}

/// What a change of the week answers. A request of the queue of the page (`week_queue.js`) painted
/// the change already, and one of HTMX takes the card of the day.
async fn answer(
    app: &App,
    user: &User,
    visit: &Visit,
    headers: &HeaderMap,
    monday: Date,
    done: Done,
) -> Answer {
    let queued = header(headers, "x-week-queue") == b"1";
    let htmx = header(headers, "hx-request") == b"true";
    // Go goes back to the week, without the day that was open (DV-134).
    let back = |day: Option<i64>| day.map_or_else(|| week_url(monday), |day| day_url(monday, day));
    match done {
        Done::Error(status, key) => Ok(said(visit, status, key)),
        Done::Gone => Ok(not_found()),
        Done::Refused(why, _) if queued => Ok(text(StatusCode::UNPROCESSABLE_ENTITY, &why)),
        // With HTMX a redirect would be followed inside the request: the page is loaded again.
        Done::Refused(_, day) if htmx => {
            let to = HeaderName::from_static("hx-redirect");
            Ok((StatusCode::NO_CONTENT, [(to, back(day))]).into_response())
        }
        Done::Refused(_, day) => Ok(see_other(&back(day))),
        Done::Week(_) => Ok(see_other(&week_url(monday))),
        Done::Day(_) if queued => Ok(StatusCode::NO_CONTENT.into_response()),
        Done::Day(day) if htmx => {
            let date = monday.saturating_add(day.days());
            card(app, user, visit, date, None).await
        }
        Done::Day(day) => Ok(see_other(&day_url(monday, day))),
    }
}

/// Runs a change that can be refused, of the week `monday`.
async fn change(
    app: &App,
    user: &User,
    visit: &Visit,
    headers: &HeaderMap,
    monday: Date,
    f: impl FnOnce(&Write<'_>, UserId) -> Result<Done, Error> + Send + 'static,
) -> Answer {
    let f = move |tx: &Write<'_>, id| Ok((monday, f(tx, id)?));
    settle(app, user, visit, headers, f).await
}

/// The same for a change that tells its week, a Monday, with how it went. The message of a refusal
/// is kept for the next page, unless the queue of the page asked.
async fn settle(
    app: &App,
    user: &User,
    visit: &Visit,
    headers: &HeaderMap,
    f: impl FnOnce(&Write<'_>, UserId) -> Result<(Date, Done), Error> + Send + 'static,
) -> Answer {
    let queued = header(headers, "x-week-queue") == b"1";
    let done = visit.act(app, user, move |tx, row, id| {
        let (monday, done) = f(tx, id)?;
        match &done {
            Done::Refused(why, _) if !queued => sessions::put(tx, row, "flash", why)?,
            Done::Week(message) => sessions::put(tx, row, "flash", message)?,
            _ => {}
        }
        Ok((monday, done))
    });
    let (monday, done) = done.await?;
    answer(app, user, visit, headers, monday, done).await
}

/// Why a name cannot be that of a meal.
fn refused_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("week.flash.meal_name_required")
    } else if name.chars().count() > 200 {
        Some("week.flash.name_too_long")
    } else {
        None
    }
}

/// The store refuses a time or a note of the form.
fn refusal(error: Error, day: Option<i64>) -> Result<Done, Error> {
    match error {
        Error::Invalid("time") => Ok(Done::refused("meal_times.flash.invalid_time", day)),
        Error::Invalid("note") => Ok(Done::refused("week.flash.name_too_long", day)),
        e => Err(e),
    }
}

/// What the store made of a meal or a reminder for `day`.
fn added(done: Result<i64, Error>, day: i64) -> Result<Done, Error> {
    done.map_or_else(|e| refusal(e, Some(day)), |_| Ok(Done::Day(day)))
}

/// `POST /meals`.
pub(crate) async fn add_meal(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let monday = parse_day(sent.get("start")).map_or_else(|| query.monday(), monday_of);
    let day = day_number(sent.get("day_of_week").trim());
    let name = sent.get("name").trim().to_owned();
    let start = sent.get("start_time").trim().to_owned();
    let end = sent.get("end_time").trim().to_owned();
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let Some(day) = day else {
            return Ok(Done::refused("week.flash.invalid_day", None));
        };
        if let Some(why) = refused_name(&name) {
            return Ok(Done::refused(why, Some(day)));
        }
        let week = weeks::open(tx, id, monday)?.id;
        let done = weeks::add_meal(tx, id, week, day, &name, &start, &end);
        added(done, day)
    })
    .await
}

/// `POST /reminders`.
pub(crate) async fn add_reminder(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let monday = Query::of(&query.unwrap_or_default()).monday();
    let day = day_number(sent.get("day_of_week").trim());
    let name = sent.get("name").trim().to_owned();
    let note = sent.get("note").to_owned();
    let start = sent.get("start_time").trim().to_owned();
    let end = sent.get("end_time").trim().to_owned();
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let Some(day) = day else {
            return Ok(Done::refused("week.flash.invalid_day", None));
        };
        if let Some(why) = refused_name(&name) {
            return Ok(Done::refused(why, Some(day)));
        }
        let week = weeks::open(tx, id, monday)?.id;
        let done = weeks::add_reminder(tx, id, week, day, &name, &note, &start, &end);
        added(done, day)
    })
    .await
}

/// `POST /meals/{mealID}/time`.
pub(crate) async fn meal_time(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    meal: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(meal)) = meal else {
        return Ok(not_found());
    };
    let monday = Query::of(&query.unwrap_or_default()).monday();
    let start = sent.get("start_time").trim().to_owned();
    let end = sent.get("end_time").trim().to_owned();
    drop(sent); // as in `login`
    change(
        &app,
        &user,
        &visit,
        &headers,
        monday,
        move |tx, id| match weeks::set_time(tx, id, meal, &start, &end) {
            Ok(day) => Ok(Done::Day(day)),
            Err(Error::NotFound(What::Meal)) => Ok(Done::NO_MEAL),
            Err(e) => {
                let day = match weeks::meal(tx, id, meal) {
                    Err(Error::NotFound(What::Meal)) => None,
                    found => day_of(monday, found?.1),
                };
                refusal(e, day)
            }
        },
    )
    .await
}

/// `POST /meals/{mealID}/delete`.
pub(crate) async fn delete_meal(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    meal: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(meal)) = meal else {
        return Ok(not_found());
    };
    let monday = Query::of(&query.unwrap_or_default()).monday();
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let date = match weeks::meal(tx, id, meal) {
            Err(Error::NotFound(What::Meal)) => return Ok(Done::NO_MEAL),
            found => found?.1,
        };
        weeks::remove_meal(tx, id, meal)?;
        Ok(Done::Day(date.weekday().to_monday_zero_offset().into()))
    })
    .await
}

/// `POST /meals/reorder`: the meals of a day, in the order they were dragged to.
pub(crate) async fn reorder_meals(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let refused = |status, key| Ok(text(status, &i18n::t(visit.lang, key)));
    let Some(day) = day_number(query.get("day_of_week")) else {
        return refused(StatusCode::BAD_REQUEST, "week.error.missing_day");
    };
    let Some(ids) = id_list(sent.get("ids")) else {
        return refused(StatusCode::BAD_REQUEST, "week.error.invalid_ids");
    };
    drop(sent); // as in `login`
    let monday = query.monday();
    let done = visit.act(&app, &user, move |tx, _, id| {
        let week = weeks::open(tx, id, monday)?.id;
        match weeks::reorder_meals(tx, id, week, day, &ids) {
            Err(Error::ReorderMismatch) => Ok(false),
            done => done.map(|()| true),
        }
    });
    if !done.await? {
        return refused(StatusCode::CONFLICT, "week.error.invalid_order");
    }
    answer(&app, &user, &visit, &headers, monday, Done::Day(day)).await
}

// ---- the whole week --------------------------------------------------------------------------------

/// Fills or empties the week of the form: `done` is what the next page says, unless `refusal` knows
/// the error.
#[expect(clippy::too_many_arguments, reason = "the parts of one request")]
async fn whole_week(
    app: &App,
    user: &User,
    visit: &Visit,
    query: Option<String>,
    headers: &HeaderMap,
    sent: Sent,
    done: &'static str,
    f: impl FnOnce(&Write<'_>, UserId, Date) -> Result<(), Error> + Send + 'static,
    refusal: fn(&Error) -> Option<&'static str>,
) -> Answer {
    // Without its day a form would fill or empty this week.
    part_unread(visit, &sent)?;
    let query = Query::of(&query.unwrap_or_default());
    let monday = parse_day(sent.get("start")).map_or_else(|| query.monday(), monday_of);
    drop(sent); // as in `login`
    let change = move |tx: &Write<'_>, id| match f(tx, id, monday) {
        Ok(()) => Ok(Done::Week(done)),
        Err(e) => refusal(&e).map(|why| Done::refused(why, None)).ok_or(e),
    };
    self::change(app, user, visit, headers, monday, change).await
}

/// `POST /week/apply-template`.
pub(crate) async fn apply_template(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let template = sent.get("template_id").parse().ok();
    let template = template.filter(|id: &i64| *id > 0);
    let done = "week.flash.template_applied";
    let f = move |tx: &Write<'_>, id, monday| {
        let template = template.ok_or(Error::Invalid("template"))?;
        planning::apply_template(tx, id, monday, template).map(drop)
    };
    whole_week(&app, &user, &visit, query, &headers, sent, done, f, |e| {
        Some(match e {
            Error::Invalid("template") => "week.flash.select_template",
            Error::NotEmpty => "week.flash.has_meals_apply",
            Error::NotFound(What::Template) => "week.flash.template_invalid",
            _ => return None,
        })
    })
    .await
}

/// `POST /week/copy-previous`.
pub(crate) async fn copy_previous(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let done = "week.flash.copied";
    let f = |tx: &Write<'_>, id, monday| planning::copy_previous(tx, id, monday).map(drop);
    whole_week(&app, &user, &visit, query, &headers, sent, done, f, |e| {
        Some(match e {
            Error::NotEmpty => "week.flash.has_meals_copy",
            Error::Empty => "week.flash.previous_empty",
            _ => return None,
        })
    })
    .await
}

/// `POST /week/generate`: from the nutrition plan.
pub(crate) async fn generate(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let done = "week.flash.generated";
    let f = |tx: &Write<'_>, id, monday| planning::generate(tx, id, monday).map(drop);
    whole_week(&app, &user, &visit, query, &headers, sent, done, f, |e| {
        Some(match e {
            Error::NoTarget => "week.flash.no_target",
            Error::NotEmpty => "week.flash.has_meals_generate",
            Error::NothingToPick => "week.flash.no_pool",
            _ => return None,
        })
    })
    .await
}

/// `POST /week/reset`.
pub(crate) async fn reset(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let done = "week.flash.reset";
    whole_week(
        &app,
        &user,
        &visit,
        query,
        &headers,
        sent,
        done,
        planning::reset,
        |_| None,
    )
    .await
}

// ---- the dialogs of a day --------------------------------------------------------------------------

/// A dialog of the day named by `?day=`, or by its date as `?date=`. It is a part of the page: a
/// plain visit goes to the week, on that day.
fn add_dialog(
    app: &App,
    visit: &Visit,
    headers: &HeaderMap,
    monday: Date,
    day: Option<i64>,
    (kind, title): (&'static str, &'static str),
) -> Result<AddDialog, Response> {
    let Some(day) = day else {
        let message = i18n::t(visit.lang, "week.error.missing_day");
        return Err(text(StatusCode::BAD_REQUEST, &message));
    };
    if header(headers, "hx-request") != b"true" {
        return Err(see_other(&day_url(monday, day)));
    }
    Ok(AddDialog {
        f: visit.fragment(app),
        kind,
        title,
        week_start: monday,
        day,
        date: monday.saturating_add(day.days()),
        workout: workout::Form::default(),
    })
}

/// The dialog of `add_dialog` that needs nothing from the database.
fn dialog(
    app: &App,
    visit: &Visit,
    headers: &HeaderMap,
    monday: Date,
    day: Option<i64>,
    what: (&'static str, &'static str),
) -> Response {
    match add_dialog(app, visit, headers, monday, day, what) {
        Ok(page) => visit.page(StatusCode::OK, &page),
        Err(answer) => answer,
    }
}

/// The day of the request of the chooser and of the form of a meal.
fn asked_day(query: &Query) -> Option<i64> {
    // The button of the page names the day shown by its date: only the browser knows it.
    match query.get("date") {
        "" => day_number(query.get("day")),
        date => parse_day(date).and_then(|d| day_of(query.monday(), d)),
    }
}

/// `GET /week/add`: what to add to a day.
pub(crate) async fn add_chooser(
    State(app): Shared,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let query = Query::of(&query.unwrap_or_default());
    let day = asked_day(&query);
    let what = ("add_chooser", "week.add_title");
    dialog(&app, &visit, &headers, query.monday(), day, what)
}

/// `GET /week/meal`.
pub(crate) async fn meal_form(
    State(app): Shared,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let query = Query::of(&query.unwrap_or_default());
    let day = asked_day(&query);
    let what = ("meal_form", "week.add_meal_title");
    dialog(&app, &visit, &headers, query.monday(), day, what)
}

/// `GET /week/reminder`, which takes `?day=` only.
pub(crate) async fn reminder_form(
    State(app): Shared,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let query = Query::of(&query.unwrap_or_default());
    let day = day_number(query.get("day"));
    let what = ("reminder_form", "meal_times.reminder_title");
    dialog(&app, &visit, &headers, query.monday(), day, what)
}

/// `POST /tour/dismiss`, which `tour.js` sends when the tour ends.
pub(crate) async fn dismiss_tour(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let save = visit.act(&app, &user, |tx, _, id| {
        users::set_tour_dismissed(tx, id, true)
    });
    save.await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `POST /tour/restart`.
pub(crate) async fn restart_tour(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let save = visit.act(&app, &user, |tx, row, id| {
        users::set_tour_dismissed(tx, id, false)?;
        sessions::put(tx, row, "flash", "tour.flash.restarted")
    });
    save.await?;
    Ok(see_other("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_and_the_order_of_a_request() {
        let query = Query::of("start=%202026-11-04&day=2&day=5");
        let monday = query.monday();
        assert_eq!(monday.to_string(), "2026-11-02");
        assert_eq!(asked_day(&query), Some(2));
        for (date, day) in [
            ("2026-11-02", Some(0)),
            ("2026-11-08", Some(6)),
            ("2026-11-01", None),
            ("2026-11-09", None),
            ("x", None),
        ] {
            let query = Query::of(&format!("start=2026-11-02&day=1&date={date}"));
            assert_eq!(asked_day(&query), day, "{date}");
        }
        // Without `start` the days of this week are counted on the calendar (DV-129).
        let monday = monday_of(today());
        for (after, day) in [(0, Some(0)), (6, Some(6)), (7, None), (-1, None)] {
            let date = monday.saturating_add(i64::from(after).days());
            let query = Query::of(&format!("date={date}"));
            assert_eq!(asked_day(&query), day, "{date}");
        }
        assert_eq!(id_list(" 3, 1,,2 "), Some(vec![3, 1, 2]));
        assert_eq!(id_list(""), None);
        assert_eq!(id_list(","), None);
        assert_eq!(id_list("1,x"), None);
    }
}
