//! The You page, the index of Settings and its pages but for the account and its security, with the
//! switches and the meal times they post.

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, Request};
use axum::http::HeaderMap;
use axum::http::header::CONTENT_TYPE;
use nutreek_store::meal_times::{self, MealTime};
use nutreek_store::users::Setting;

use super::account::Me;
use super::*;
use crate::cookies::ACCENTS;
use crate::layers::not_found;
use crate::routes::is_owner;

#[derive(Template)]
#[template(path = "settings.html")]
struct Section<'a> {
    f: Frame,
    /// "" is the index.
    section: &'a str,
    title: &'a str,
    user: &'a User,
    times: Vec<MealTime>,
}

impl Section<'_> {
    fn accent_name(&self, accent: &str) -> String {
        self.f.t(&format!("layout.appearance.{accent}"))
    }
}

#[derive(Template)]
#[template(path = "tu.html")]
struct You<'a> {
    f: Frame,
    user: &'a User,
    owner: bool,
}

/// `GET /settings`.
pub(crate) async fn index(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Response {
    let page = Section {
        f: visit.frame(&app).await,
        section: "",
        title: "",
        user: &user,
        times: Vec::new(),
    };
    visit.page(StatusCode::OK, &page)
}

/// The sections that `GET /settings/{section}` leaves here.
pub(super) async fn section(app: &App, user: &User, visit: &Visit, path: &str) -> Answer {
    let (section, title) = match path {
        "/settings/aspetto" => ("aspetto", "settings.page.appearance"),
        "/settings/orari" => ("orari", "meal_times.settings.title"),
        "/settings/elenchi" => ("elenchi", "settings.page.lists"),
        "/settings/app" => ("app", "settings.app.title"),
        _ => return Ok(not_found()),
    };
    let times = match section {
        "orari" => visit.look(app, user, meal_times::list).await?,
        _ => Vec::new(),
    };
    let page = Section {
        f: visit.frame(app).await,
        section,
        title,
        user,
        times,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `GET /tu`.
pub(crate) async fn you(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Response {
    let page = You {
        f: visit.frame(&app).await,
        owner: is_owner(&app, &user),
        user: &user,
    };
    visit.page(StatusCode::OK, &page)
}

/// A form as Go's `ParseForm` reads it.
pub(crate) struct Sent {
    fields: Vec<(String, String)>,
    /// Go answers 400: some of it cannot be read, and the CSRF token came in a header. With the token
    /// in the form Go has read it already, and says nothing.
    unreadable: bool,
    /// Fields may be missing: the body is of another kind, or a pair of the form was left out.
    part_unread: bool,
}

impl Sent {
    /// The first one with that name, empty when there is none.
    pub(super) fn get(&self, name: &str) -> &str {
        self.find(name).unwrap_or_default()
    }

    /// The first one with that name.
    pub(super) fn find(&self, name: &str) -> Option<&str> {
        let found = self.fields.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// Each one, in the order of the form.
    pub(super) fn fields(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fields.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    /// The fields `wanted` names, and nothing else of the form: what a change takes to the database,
    /// which it may wait for.
    pub(super) fn keep(mut self, wanted: impl Fn(&str) -> bool) -> Self {
        self.fields.retain(|(name, _)| wanted(name));
        self.fields.shrink_to_fit();
        self
    }

    /// Fields may be missing from the form.
    pub(super) fn part_unread(&self) -> bool {
        self.part_unread
    }

    /// Go's `ParseForm` fails on it.
    pub(super) fn unreadable(&self) -> bool {
        self.unreadable
    }
}

impl<S: Send + Sync> FromRequest<S> for Sent {
    type Rejection = BytesRejection;

    async fn from_request(req: Request, state: &S) -> Result<Self, BytesRejection> {
        let headers = req.headers();
        let header = |name| headers.get(name).and_then(|v| v.to_str().ok());
        let kind = header(CONTENT_TYPE.as_str()).unwrap_or_default();
        let kind = kind.to_owned();
        let token = header("x-csrf-token").is_some_and(|v| !v.is_empty());
        let query = pairs(req.uri().query().unwrap_or_default().as_bytes()).1;
        let body = Bytes::from_request(req, state).await?;

        let media = kind.split(';').next().unwrap_or_default().trim();
        let form = media.eq_ignore_ascii_case("application/x-www-form-urlencoded");
        let (fields, whole) = if form {
            pairs(&body)
        } else {
            (Vec::new(), kind.is_empty() || !media.is_empty())
        };
        Ok(Self {
            fields,
            unreadable: token && !(whole && query),
            part_unread: (!form && !body.is_empty()) || (form && !whole),
        })
    }
}

/// The pairs, without those with a semicolon or a broken escape, as in Go; and whether none was left
/// out.
pub(super) fn pairs(text: &[u8]) -> (Vec<(String, String)>, bool) {
    let mut fields = Vec::new();
    let mut whole = true;
    for pair in text.split(|&b| b == b'&') {
        let escapes = pair.split(|&b| b == b'%').skip(1);
        let broken = !escapes.into_iter().all(
            |after| matches!(after, [a, b, ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit()),
        );
        if broken || pair.contains(&b';') {
            whole = false;
        } else {
            fields.extend(form_urlencoded::parse(pair).into_owned());
        }
    }
    (fields, whole)
}

/// Saves a switch of Settings: a hidden 0 and, when it is on, a 1 under the same name.
async fn switch(
    app: &App,
    user: &User,
    visit: &Visit,
    sent: Sent,
    name: &str,
    setting: Setting,
) -> Result<(), Response> {
    if sent.unreadable {
        let message = i18n::t(visit.lang, "week.error.invalid_ids");
        return Err(text(StatusCode::BAD_REQUEST, &message));
    }
    let on = sent.fields.iter().any(|(n, v)| n == name && v == "1");
    let save = visit.act(app, user, move |tx, _, id| {
        users::set_setting(tx, id, setting, on)
    });
    save.await
}

pub(crate) async fn keep_awake(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let name = "keep_awake";
    switch(&app, &user, &visit, sent, name, Setting::KeepAwake).await?;
    // The item in the menu of the shopping list: nothing to show.
    if headers.get("hx-request").is_some_and(|v| !v.is_empty()) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    Ok(see_other("/settings/aspetto"))
}

pub(crate) async fn show_meal_times(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = "show_meal_times";
    switch(&app, &user, &visit, sent, name, Setting::ShowMealTimes).await?;
    Ok(see_other("/settings/orari"))
}

pub(crate) async fn recipe_photos(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = "show_recipe_photos";
    switch(&app, &user, &visit, sent, name, Setting::ShowRecipePhotos).await?;
    Ok(see_other("/settings/elenchi"))
}

pub(crate) async fn workouts_in_goal(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = "workouts_in_goal";
    switch(&app, &user, &visit, sent, name, Setting::WorkoutsInGoal).await?;
    Ok(see_other("/settings/elenchi"))
}

/// `POST /settings/meal-times`: what a meal of a name gets when it is made.
pub(crate) async fn save_meal_time(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = sent.get("name").trim().to_owned();
    let start = sent.get("start_time").trim().to_owned();
    let end = sent.get("end_time").trim().to_owned();
    drop(sent); // as in `login`
    let save = visit.act(&app, &user, move |tx, row, id| {
        let refused = if name.chars().count() > 200 {
            "week.flash.name_too_long"
        } else if name.is_empty() {
            "week.flash.meal_name_required" // Go says the time is wrong (DV-127)
        } else {
            match meal_times::set(tx, id, &name, &start, &end) {
                Err(Error::Invalid(_)) => "meal_times.flash.invalid_time",
                done => return done,
            }
        };
        sessions::put(tx, row, "flash", refused)
    });
    save.await?;
    Ok(see_other("/settings/orari"))
}

pub(crate) async fn delete_meal_time(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = sent.get("name").to_owned();
    drop(sent); // as in `login`
    let delete = visit.act(&app, &user, move |tx, _, id| {
        meal_times::delete(tx, id, &name)
    });
    delete.await?;
    Ok(see_other("/settings/orari"))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    /// As Go's `ParseForm`, which the answers in the comments are of.
    #[tokio::test]
    async fn a_form_as_go_reads_it() {
        const FORM: &str = "application/x-www-form-urlencoded; charset=utf-8";
        let read = async |query: &str, kind: &str, token: &str, body: &'static str| {
            let req = Request::post(format!("/x?{query}"))
                .header(CONTENT_TYPE, kind)
                .header("x-csrf-token", token);
            let sent = Sent::from_request(req.body(Body::from(body)).unwrap(), &()).await;
            let sent = sent.unwrap();
            let fields: Vec<_> = sent
                .fields
                .iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect();
            (fields.join(" "), sent.unreadable)
        };
        for (query, kind, body, fields, unreadable) in [
            ("on=1", FORM, "a=0&a=1+%c3%a8", "a=0 a=1 è", false),
            ("", FORM, "a=1&b=%zz&c;d=2&e=%4", "a=1", true),
            ("b=%zz", FORM, "a=1", "a=1", true),
            ("", "application/json", "a=1", "", false),
            ("", "", "a=1", "", false),
            ("", ";;", "a=1", "", true),
        ] {
            let got = read(query, kind, "x", body).await;
            assert_eq!(
                got,
                (fields.to_owned(), unreadable),
                "{query} {kind} {body}"
            );
            // With the token in the form nobody is told.
            assert!(!read(query, kind, "", body).await.1);
        }
    }
}
