//! The files: a week as CSV, which can come back into the meals of a week, and the data of the user
//! as JSON.

use std::collections::HashSet;
use std::fmt::Display;
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::Multipart;
use axum::extract::multipart::MultipartRejection;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use nutreek_domain::text::{cut, from_bytes};
use nutreek_store::export::{self, Imported, MAX_NAMES, MAX_ROWS, MAX_TIME, Unread};
use tokio::time::timeout;

use super::*;

/// The bytes of a file to import: the 2 MB of the message (DV-210).
const MAX_FILE: usize = 2 << 20;
/// The names a message lists, and the characters of each.
const MAX_LISTED: usize = 20;
const MAX_LISTED_NAME: usize = 60;
/// The longest wait for the import before, which has [`MAX_TIME`]; as long as for the database (DV-211).
const WAIT: Duration = Duration::from_secs(5);

fn download(kind: &'static str, name: impl Display, body: String) -> Response {
    let name = format!("attachment; filename=\"{name}\"");
    let headers = [(CONTENT_TYPE, kind.to_owned()), (CONTENT_DISPOSITION, name)];
    (headers, body).into_response()
}

/// The day in the address.
fn start(visit: &Visit, date: Result<Path<String>, PathRejection>) -> Result<Date, Response> {
    let date = date.ok().and_then(|Path(date)| parse_day(&date));
    date.ok_or_else(|| said(visit, StatusCode::BAD_REQUEST, "week.error.invalid_date"))
}

/// `GET /week/{start}/export`.
pub(crate) async fn export_week(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    date: Result<Path<String>, PathRejection>,
) -> Answer {
    let date = start(&visit, date)?;
    let look = visit.look(&app, &user, move |c, id| export::week_csv(c, id, date));
    let name = format!("nutreek-{date}.csv");
    Ok(download("text/csv; charset=utf-8", name, look.await?))
}

/// `GET /settings/export`.
pub(crate) async fn export_user(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let look = visit.look(&app, &user, |c, id| {
        export::user_json(c, id, Timestamp::now())
    });
    let name = format!("nutreek-export-{}.json", today().strftime("%Y%m%d"));
    let kind = "application/json; charset=utf-8";
    Ok(download(kind, name, look.await?))
}

/// The file of the form, or the message that says why there is none.
async fn sent_file(form: Result<Multipart, MultipartRejection>) -> Result<String, &'static str> {
    const NONE: &str = "week.flash.select_csv";
    let mut form = form.map_err(|_| NONE)?;
    while let Some(mut field) = form.next_field().await.map_err(|_| NONE)? {
        // Without a file chosen a browser sends one with no name.
        let named = field.file_name().is_some_and(|name| !name.is_empty());
        if field.name() != Some("csv_file") || !named {
            continue;
        }
        let mut file = Vec::new();
        while let Some(piece) = field.chunk().await.map_err(|_| NONE)? {
            if file.len() + piece.len() > MAX_FILE {
                return Err("week.flash.file_too_large");
            }
            file.extend_from_slice(&piece);
        }
        return Ok(from_bytes(&file));
    }
    Err(NONE)
}

/// Names from a file, for a message: not all of them, nor whole, when they are many or long.
fn listed(names: &[String]) -> String {
    let short = |name: &String| {
        let mut short = cut(name, MAX_LISTED_NAME);
        if short.len() < name.len() {
            short.push('…');
        }
        short
    };
    let mut shown: Vec<_> = names.iter().take(MAX_LISTED).map(short).collect();
    if names.len() > MAX_LISTED {
        shown.push("…".to_owned());
    }
    shown.join(", ")
}

fn summary(lang: Lang, done: &Imported) -> String {
    let count = done.count as i64;
    let mut out = i18n::fill_count(lang, "week.flash.imported", count, &[]);
    for (names, key) in [
        (&done.missing_meals, "week.flash.meals_not_found"),
        (
            &done.missing_ingredients,
            "week.flash.ingredients_not_found",
        ),
    ] {
        if !names.is_empty() {
            out += " ";
            out += &i18n::fill(lang, key, &[("List", &listed(names))]);
        }
    }
    out
}

/// The ids of who has an import under way.
pub(crate) type Importing = Arc<Mutex<HashSet<i64>>>;

/// The import of a user, until it is dropped.
pub(in crate::auth) struct Import(Importing, i64);

impl Import {
    /// `None` while another of the same user goes on: one alone could take every turn (DV-211).
    pub(in crate::auth) fn start(all: &Importing, user: i64) -> Option<Self> {
        let new = all
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(user);
        new.then(|| Self(all.clone(), user))
    }
}

impl Drop for Import {
    fn drop(&mut self) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(&self.1);
    }
}

/// The message for a file of which nothing is imported.
pub(in crate::auth) fn why_not(lang: Lang, unread: Unread) -> String {
    match unread {
        Unread::NotCsv => i18n::t(lang, "week.flash.invalid_csv"),
        Unread::TooLong => {
            let max = [
                ("Rows", &*MAX_ROWS.to_string()),
                ("Names", &*MAX_NAMES.to_string()),
            ];
            i18n::fill(lang, "week.flash.csv_too_long", &max)
        }
        Unread::TooSlow => i18n::t(lang, "week.flash.csv_too_slow"),
    }
}

/// `POST /week/{start}/import`: the foods of a file, into the meals of the week that have the same
/// names.
pub(crate) async fn import_week(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    date: Result<Path<String>, PathRejection>,
    form: Result<Multipart, MultipartRejection>,
) -> Answer {
    let date = start(&visit, date)?;
    let lang = visit.lang;
    let sent = sent_file(form).await.and_then(|text| {
        let import = Import::start(&app.importing, user.id);
        Ok((text, import.ok_or("week.flash.import_running")?))
    });
    // The import of the user ends with its write, or with the search when nobody waits any more.
    let (file, _import) = match sent {
        Err(why) => (Err(i18n::t(lang, why)), None),
        Ok((text, import)) => {
            // One at a time: the search of each name holds one of the few connections that read. The
            // turn goes with the work, which ends also when nobody waits for the answer any more.
            let turn = timeout(WAIT, app.imports.clone().acquire_owned()).await;
            let Ok(turn) = turn else {
                return Err(visit.failed(&app, &Error::Busy).await);
            };
            let look = visit.look(&app, &user, move |c, id| {
                let _turn = turn;
                let file = export::read_week(c, id, &text, MAX_TIME)?;
                Ok((file.map_err(|e| why_not(lang, e)), Some(import)))
            });
            look.await?
        }
    };
    let save = visit.act(&app, &user, move |tx, session, id| {
        let said = match file {
            Ok(file) => summary(lang, &export::import_week(tx, id, date, &file)?),
            Err(why) => why,
        };
        sessions::put(tx, session, "flash", &said)
    });
    save.await?;
    Ok(see_other(&week_url(date)))
}
