//! The workouts: their dialog, to add one or to change it, the activities of one's own, "as
//! yesterday" and their removal. Every id is looked up among those of who is signed in.

use nutreek_domain::number::decimal;
use nutreek_store::workout::{self, Activity, Recent};

use super::*;

/// The form of the dialog. `edit_id` is the workout being changed, 0 for a new one.
#[derive(Default)]
pub(super) struct Form {
    pub activities: Vec<Activity>,
    /// Activities and minutes logged lately, to start from.
    pub recents: Vec<Recent>,
    /// The activity picked; 0 picks the first.
    pub activity_id: i64,
    pub minutes: i64,
    /// "HH:MM", or empty.
    pub at_time: String,
    /// Of the profile, for the estimate shown while typing; 0 when unknown.
    pub weight_kg: f64,
    /// The workouts of the day before, for "as yesterday".
    pub yesterday: usize,
    pub edit_id: i64,
}

/// What the form sends of an activity: a positive id.
fn activity_id(text: &str) -> Option<i64> {
    text.trim().parse().ok().filter(|&id| id > 0)
}

fn duration(text: &str) -> Option<i64> {
    let minutes = text.trim().parse().ok();
    minutes.filter(|m| (1..=720).contains(m))
}

/// The time of a workout: empty, or "HH:MM" as the column takes it.
fn at_time(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return Some(String::new());
    }
    let time = date::parse_clock(text)?;
    Some(format!("{:02}:{:02}", time.hour(), time.minute()))
}

fn weekday_of(date: Date) -> i64 {
    date.weekday().to_monday_zero_offset().into()
}

/// The change is done, on the card of `date`.
fn done_on(date: Date) -> (Date, Done) {
    (monday_of(date), Done::Day(weekday_of(date)))
}

/// `POST /allenamento`.
pub(crate) async fn log(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let start = Query::of(&query.unwrap_or_default()).monday();
    let activity = activity_id(sent.get("activity_id"));
    let date = parse_day(sent.get("logged_at").trim());
    let minutes = duration(sent.get("duration_minutes"));
    let at = at_time(sent.get("at_time"));
    let note = sent.get("note").trim().to_owned();
    drop(sent); // as in `login`
    settle(&app, &user, &visit, &headers, move |tx, id| {
        let day = date.and_then(|date| day_of(start, date));
        let refused = |why| Ok((start, Done::refused(why, day)));
        let Some(activity) = activity else {
            return refused("week.flash.select_activity");
        };
        let Some(date) = date else {
            return refused("week.flash.invalid_date");
        };
        let Some(minutes) = minutes else {
            return refused("week.flash.invalid_duration");
        };
        let Some(at) = at else {
            return refused("week.flash.invalid_time");
        };
        let note = Some(note.as_str()).filter(|note| !note.is_empty());
        match workout::log(tx, id, activity, date, minutes, &at, note) {
            Ok(_) => Ok(done_on(date)),
            Err(Error::NotFound(What::Activity)) => refused("week.flash.select_activity"),
            Err(Error::Invalid("note")) => refused("week.flash.name_too_long"),
            Err(e) => Err(e),
        }
    })
    .await
}

/// `POST /allenamento/{id}`: the activity, the minutes and the time.
pub(crate) async fn update(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    log: Result<Path<i64>, PathRejection>,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(log)) = log else {
        return Ok(not_found());
    };
    let activity = activity_id(sent.get("activity_id"));
    let minutes = duration(sent.get("duration_minutes"));
    let at = at_time(sent.get("at_time"));
    drop(sent); // as in `login`
    settle(&app, &user, &visit, &headers, move |tx, id| {
        let date = match workout::get(tx, id, log) {
            Err(Error::NotFound(What::WorkoutLog)) => return Ok((today(), Done::Gone)),
            found => found?.date,
        };
        let refused = |why| Ok((monday_of(date), Done::refused(why, Some(weekday_of(date)))));
        let Some(activity) = activity else {
            return refused("week.flash.select_activity");
        };
        let Some(minutes) = minutes else {
            return refused("week.flash.invalid_duration");
        };
        let Some(at) = at else {
            return refused("week.flash.invalid_time");
        };
        match workout::update(tx, id, log, activity, minutes, &at) {
            Ok(()) => Ok(done_on(date)),
            Err(Error::NotFound(What::Activity)) => refused("week.flash.select_activity"),
            Err(e) => Err(e),
        }
    })
    .await
}

/// `POST /allenamento/{id}/delete`.
pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    log: Result<Path<i64>, PathRejection>,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(log)) = log else {
        return Ok(not_found());
    };
    settle(&app, &user, &visit, &headers, move |tx, id| {
        let date = match workout::get(tx, id, log) {
            Err(Error::NotFound(What::WorkoutLog)) => return Ok((today(), Done::Gone)),
            found => found?.date,
        };
        workout::delete(tx, id, log)?;
        Ok(done_on(date))
    })
    .await
}

/// `POST /allenamento/copy`: "as yesterday".
pub(crate) async fn copy(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let start = Query::of(&query.unwrap_or_default()).monday();
    let date = parse_day(sent.get("logged_at").trim());
    drop(sent); // as in `login`
    settle(&app, &user, &visit, &headers, move |tx, id| {
        let Some(date) = date else {
            return Ok((start, Done::refused("week.flash.invalid_date", None)));
        };
        workout::copy_day(tx, id, date.saturating_sub(1.day()), date)?;
        Ok(done_on(date))
    })
    .await
}

/// `GET /allenamento/{id}/edit`: the dialog of a workout.
pub(crate) async fn edit_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    log: Result<Path<i64>, PathRejection>,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(log)) = log else {
        return Ok(not_found());
    };
    let found = visit.look(&app, &user, move |c, id| {
        let log = match workout::get(c, id, log) {
            Err(Error::NotFound(What::WorkoutLog)) => return Ok(None),
            found => found?,
        };
        Ok(Some((log, workout::activities(c, id)?)))
    });
    let Some((log, activities)) = found.await? else {
        return Ok(not_found());
    };
    let monday = monday_of(log.date);
    if header(&headers, "hx-request") != b"true" {
        return Ok(see_other(&day_url(monday, weekday_of(log.date))));
    }
    let page = AddDialog {
        f: visit.fragment(&app),
        kind: "workout_form",
        title: "week.edit_workout_title",
        week_start: monday,
        day: weekday_of(log.date),
        date: log.date,
        workout: Form {
            activities,
            activity_id: log.activity_id,
            minutes: log.minutes,
            at_time: log.at_time,
            weight_kg: user.profile.weight_kg.unwrap_or(0.0),
            edit_id: log.id,
            ..Form::default()
        },
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `GET /week/workout`: the dialog of a new workout, with the activity and the minutes of a recent
/// one when the address names them.
pub(crate) async fn add_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let day = asked_day(&query);
    let what = ("workout_form", "week.add_workout_title");
    let mut page = add_dialog(&app, &visit, &headers, query.monday(), day, what)?;
    let yesterday = page.date.saturating_sub(1.day());
    let read = visit.look(&app, &user, move |c, id| {
        let activities = workout::activities(c, id)?;
        let recents = workout::recent(c, id, 3)?;
        let yesterday = workout::range(c, id, yesterday, yesterday)?.len();
        Ok((activities, recents, yesterday))
    });
    let (activities, recents, yesterday) = read.await?;
    page.workout = Form {
        activities,
        recents,
        activity_id: query.get("activity").parse().unwrap_or(0),
        minutes: query.get("minutes").parse().unwrap_or(0),
        weight_kg: user.profile.weight_kg.unwrap_or(0.0),
        yesterday,
        ..Form::default()
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /allenamento/attivita`: an activity of one's own, made from the dialog, which comes back
/// with it picked and with the minutes and the time typed so far.
pub(crate) async fn create_activity(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let start = Query::of(&query.unwrap_or_default()).monday();
    let name = sent.get("new_name").trim().to_owned();
    let kcal = decimal(sent.get("new_kcal").trim()).ok();
    let date = parse_day(sent.get("logged_at").trim());
    let minutes = sent.get("duration_minutes").trim().parse().unwrap_or(0);
    let at = at_time(sent.get("at_time")).unwrap_or_default();
    drop(sent); // as in `login`
    let queued = header(&headers, "x-week-queue") == b"1";
    let made = visit.act(&app, &user, move |tx, row, id| {
        // A number that is none is refused as one out of range.
        let made = workout::create_activity(tx, id, &name, kcal.unwrap_or(0.0));
        let why = match made {
            Ok(activity) => return Ok(Ok((activity, workout::activities(tx, id)?))),
            Err(Error::Invalid("activity")) => "week.flash.invalid_activity",
            Err(Error::Taken(What::Activity)) => "week.flash.activity_exists",
            Err(e) => return Err(e),
        };
        if !queued {
            sessions::put(tx, row, "flash", why)?;
        }
        Ok(Err(why))
    });
    let (activity_id, activities) = match made.await? {
        Ok(made) => made,
        Err(why) => {
            let done = Done::refused(why, date.and_then(|date| day_of(start, date)));
            return answer(&app, &user, &visit, &headers, start, done).await;
        }
    };
    let Some(date) = date.filter(|_| header(&headers, "hx-request") == b"true") else {
        return Ok(see_other(&week_url(start)));
    };
    let page = AddDialog {
        f: visit.fragment(&app),
        kind: "workout_form",
        title: "week.add_workout_title",
        week_start: start,
        day: weekday_of(date),
        date,
        workout: Form {
            activities,
            activity_id,
            minutes,
            at_time: at,
            weight_kg: user.profile.weight_kg.unwrap_or(0.0),
            ..Form::default()
        },
    };
    Ok(visit.page(StatusCode::OK, &page))
}
