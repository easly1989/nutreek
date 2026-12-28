//! The water drunk: a quick log and its undo, each answered with the widget of the day.

use nutreek_domain::progress::{Water, is_water};
use nutreek_store::water;

use super::*;
use crate::page::{WaterDay, WaterWidget};

/// The day of `date`, today without one.
fn date_of(visit: &Visit, sent: &Sent) -> Result<Date, Response> {
    let invalid = || said(visit, StatusCode::BAD_REQUEST, "week.error.invalid_date");
    match sent.get("date") {
        "" => Ok(today()),
        date => parse_day(date).ok_or_else(invalid),
    }
}

fn widget(app: &App, user: &User, visit: &Visit, date: Date, ml: i64) -> Response {
    let water = Water::new(ml, user.water_target_ml);
    let page = WaterWidget {
        f: visit.fragment(app),
        day: WaterDay { date, water },
    };
    visit.page(StatusCode::OK, &page)
}

/// `POST /water`.
pub(crate) async fn log(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let date = date_of(&visit, &sent)?;
    let ml = sent.get("amount_ml").parse().ok();
    drop(sent); // as in `login`
    let Some(ml) = ml.filter(|&ml| is_water(ml)) else {
        let key = "week.error.invalid_amount";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, key));
    };
    let total = visit.act(&app, &user, move |tx, _, id| {
        water::log(tx, id, date, ml)?;
        water::total(tx, id, date)
    });
    let total = total.await?;
    Ok(widget(&app, &user, &visit, date, total))
}

/// `POST /water/delete-last`: nothing to take back is no error.
pub(crate) async fn delete_last(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    // A date that is not read must not stand for today: the last of another day would go.
    if sent.part_unread() {
        let key = "week.error.invalid_date";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, key));
    }
    let date = date_of(&visit, &sent)?;
    drop(sent); // as in `login`
    let total = visit.act(&app, &user, move |tx, _, id| {
        match water::delete_last(tx, id, date) {
            Ok(()) | Err(Error::NotFound(What::WaterLog)) => water::total(tx, id, date),
            Err(e) => Err(e),
        }
    });
    let total = total.await?;
    Ok(widget(&app, &user, &visit, date, total))
}
