//! The food of a meal: rows added, changed, ordered, moved and removed, what was eaten instead, the
//! variations of a recipe and who of the household eats how much.

use std::collections::HashSet;

use nutreek_domain::number::{self, Quantity};
use nutreek_domain::nutrition::{Food, Unit};
use nutreek_store::household::{Eats, ItemForm, ItemRow};
use nutreek_store::ingredients::{self, Micros};
use nutreek_store::weeks::Moved;
use nutreek_store::{Constraint, FoodId, off as catalog, recipes};

use super::*;
use crate::auth::initial;

const NO_ITEM: Done = Done::Error(StatusCode::NOT_FOUND, "week.error.item_not_found");

fn monday_of_query(query: Option<String>) -> Date {
    Query::of(&query.unwrap_or_default()).monday()
}

fn day_of_meal(c: &Connection, user: UserId, meal: i64) -> Result<i64, Error> {
    let date = weeks::meal(c, user, meal)?.1;
    Ok(date.weekday().to_monday_zero_offset().into())
}

/// A row of a meal of the user, with what each person of the household eats of it.
fn row_of(c: &Connection, user: UserId, item: i64) -> Result<ItemRow, Error> {
    let meal = weeks::place(c, user, item)?.meal;
    household::item(c, user, weeks::meal(c, user, meal)?.1, item)
}

fn positive_id(text: &str) -> Option<i64> {
    text.parse().ok().filter(|id| *id > 0)
}

/// The id of the ingredient of a barcode, imported from the local copy of OpenFoodFacts when it is
/// not one yet (DV-138); else the key of why not.
pub(in crate::auth) fn import(
    tx: &Write<'_>,
    user: UserId,
    barcode: &str,
) -> Result<Result<i64, &'static str>, Error> {
    if barcode.starts_with("store:") {
        return Ok(Err("week.reason.store_product"));
    }
    match ingredients::by_barcode(tx, barcode) {
        Err(Error::NotFound(What::Ingredient)) => {}
        found => return Ok(Ok(found?.food.id)),
    }
    let Some(product) = catalog::by_barcode(tx, barcode)? else {
        return Ok(Err("week.reason.off_not_found"));
    };
    if !product.is_complete {
        return Ok(Err("week.reason.off_no_macros"));
    }
    let brand = product.brand.trim();
    let values = ingredients::Values {
        name: &product.name,
        brand: (!brand.is_empty()).then_some(brand),
        unit: Unit::Gram,
        per_100: product.per_100,
        unit_weight_g: product.unit_weight_g,
        default_quantity: product.serving_g,
        micros: Micros::default(),
    };
    let id = ingredients::create_off(tx, Some(user), &product.barcode, &values)?;
    Ok(Ok(id))
}

/// The fields of the picker's form that say what is added, and how much of it.
fn of_the_food(name: &str) -> bool {
    matches!(
        name,
        "kind" | "ref_id" | "ingredient_id" | "barcode" | "quantity" | "qty_unit"
    )
}

/// The fields of the people of the household.
fn of_the_people(name: &str) -> bool {
    name.starts_with("q_") || name.starts_with("skip_")
}

/// What the form of the picker names: a recipe, or an ingredient by its id or by a barcode. `Err` is
/// why it names none.
fn food_of(
    tx: &Write<'_>,
    user: UserId,
    lang: Lang,
    sent: &Sent,
) -> Result<Result<FoodId, Cow<'static, str>>, Error> {
    let why = |key: &'static str| Ok(Err(Cow::Borrowed(key)));
    match sent.get("kind") {
        "recipe" => match positive_id(sent.get("ref_id")) {
            Some(id) => Ok(Ok(FoodId::Recipe(id))),
            None => why("week.flash.select_recipe"),
        },
        "ingredient" => {
            let barcode = sent.get("barcode").trim();
            if barcode.is_empty() {
                let id = match sent.get("ref_id") {
                    "" => sent.get("ingredient_id"),
                    id => id,
                };
                return match positive_id(id) {
                    Some(id) => Ok(Ok(FoodId::Ingredient(id))),
                    None => why("week.flash.select_ingredient"),
                };
            }
            Ok(import(tx, user, barcode)?
                .map(FoodId::Ingredient)
                .map_err(|reason| Cow::Owned(import_failed(lang, reason))))
        }
        _ => why("week.flash.invalid_type"),
    }
}

pub(in crate::auth) fn import_failed(lang: Lang, reason: &str) -> String {
    let reason = i18n::t(lang, reason);
    i18n::fill(lang, "week.flash.off_import_failed", &[("Error", &reason)])
}

/// The message of a food that could not be put in a meal. Go shows the text of the database for an
/// ingredient that does not exist (DV-139).
fn not_added(lang: Lang, key: &str, error: Error) -> Result<Done, Error> {
    let reason = match error {
        // The store tells a meal of another by its week, which would say which ids exist (DV-147).
        Error::NotFound(What::Meal | What::Plan) => "week.reason.meal_not_found",
        Error::NotFound(What::Recipe) => "week.reason.recipe_not_found",
        Error::NotFound(What::Ingredient) | Error::Constraint(Constraint::ForeignKey, _) => {
            "week.reason.ingredient_not_found"
        }
        e => return Err(e),
    };
    let reason = i18n::t(lang, reason);
    let message = i18n::fill(lang, key, &[("Error", &reason)]);
    Ok(Done::Refused(message.into(), None))
}

/// The fields `q_<id>` and `skip_<id>` of the people: empty is the quantity worked out, a number is
/// theirs, the switch is "does not eat it". `None` when a number is wrong.
fn eats(sent: &Sent, people: impl Iterator<Item = i64>) -> Option<Vec<(i64, Eats)>> {
    let mut all = Vec::new();
    for id in people {
        let eats = if sent.get(&format!("skip_{id}")) == "1" {
            Eats::Nothing
        } else {
            match sent.find(&format!("q_{id}")).map(str::trim) {
                None => continue,
                Some("") => Eats::Auto,
                Some(text) => Eats::Quantity(typed(text)?),
            }
        };
        all.push((id, eats));
    }
    Some(all)
}

/// A quantity of a person, 0 too.
fn typed(text: &str) -> Option<f64> {
    number::non_negative(text).ok().filter(|q| *q <= 100_000.0)
}

/// `POST /meals/{mealID}/items`.
pub(crate) async fn add_item(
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
    let monday = monday_of_query(query);
    let lang = visit.lang;
    let sent = sent.keep(|name| of_the_food(name) || of_the_people(name));
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let Some(quantity) = Quantity::parse(sent.get("quantity")) else {
            return Ok(Done::refused("week.flash.invalid_quantity", None));
        };
        let food = match food_of(tx, id, lang, &sent)? {
            Ok(food) => food,
            Err(why) => return Ok(Done::Refused(why, None)),
        };
        let unit = match sent.get("qty_unit").trim() {
            unit @ ("ml" | "pz") => unit,
            _ => "g",
        };
        let people = household::list(tx, id)?;
        let Some(people_eat) = eats(&sent, people.iter().map(|p| p.id)) else {
            return Ok(Done::refused("household.error.quantity", None));
        };
        let item = match weeks::add_item(tx, id, meal, food, quantity.get(), unit) {
            Ok(item) => item,
            Err(e) => return not_added(lang, "week.flash.item_add_failed", e),
        };
        if !people.is_empty() {
            if sent.get("skip_owner") == "1" {
                weeks::set_owner_skip(tx, id, item, true)?;
            }
            let form = ItemForm {
                people: people_eat,
                ..ItemForm::default()
            };
            // A form of another week adds the row all the same, as in Go.
            match household::save_item(tx, id, monday, item, &form) {
                Err(Error::NotFound(What::Item)) => {}
                done => drop(done?),
            }
        }
        Ok(Done::Day(day_of_meal(tx, id, meal)?))
    })
    .await
}

/// `POST /meals/{mealID}/cheat/items`: something eaten instead of the meal.
pub(crate) async fn add_cheat(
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
    let monday = monday_of_query(query);
    let lang = visit.lang;
    let sent = sent.keep(of_the_food);
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let wrong = || Done::refused("week.flash.invalid_quantity", None);
        // Held to what a row takes, so that the sum of a day stays a number (DV-150).
        let quantity = number::decimal(sent.get("quantity")).ok();
        let Some(mut quantity) = quantity.and_then(Quantity::new).map(Quantity::get) else {
            return Ok(wrong());
        };
        let food = match food_of(tx, id, lang, &sent)? {
            Ok(food) => food,
            Err(why) => return Ok(Done::Refused(why, None)),
        };
        // What was eaten instead is kept in grams or ml: pieces are weighed now.
        if let FoodId::Ingredient(ingredient) = food
            && sent.get("qty_unit").trim() == "pz"
        {
            match ingredients::get(tx, ingredient) {
                Err(Error::NotFound(What::Ingredient)) => {}
                found => quantity *= found?.food.piece_weight().unwrap_or(1.0),
            }
        }
        if !quantity.is_finite() {
            return Ok(wrong());
        }
        match weeks::add_cheat(tx, id, meal, food, quantity) {
            Ok(_) => Ok(Done::Day(day_of_meal(tx, id, meal)?)),
            Err(e) => not_added(lang, "week.flash.cheat_add_failed", e),
        }
    })
    .await
}

/// `POST /meal-cheat-items/{cheatID}/delete`.
pub(crate) async fn delete_cheat(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    cheat: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(cheat)) = cheat else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let day = match weeks::cheat_day(tx, id, cheat) {
            Err(Error::NotFound(What::Cheat)) => {
                let why = "week.error.cheat_not_found";
                return Ok(Done::Error(StatusCode::NOT_FOUND, why));
            }
            day => day?,
        };
        weeks::remove_cheat(tx, id, cheat)?;
        Ok(Done::Day(day))
    })
    .await
}

/// `POST /meals/{mealID}/cheat/clear`: the meal counts as planned again.
pub(crate) async fn clear_cheats(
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
    let monday = monday_of_query(query);
    let done = visit.act(&app, &user, move |tx, _, id| {
        let day = match day_of_meal(tx, id, meal) {
            Err(Error::NotFound(What::Meal)) => return Ok(None),
            day => day?,
        };
        weeks::clear_cheats(tx, id, meal)?;
        Ok(Some(day))
    });
    match done.await? {
        Some(day) => answer(&app, &user, &visit, &headers, monday, Done::Day(day)).await,
        // No meal of the user's: Go says so of one that does not exist only (DV-140).
        None => Ok(see_other(&week_url(monday))),
    }
}

/// `POST /meal-items/{itemID}`: a new quantity.
pub(crate) async fn update_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    let quantity = Quantity::parse(sent.get("quantity"));
    let unit = sent.get("qty_unit").trim().to_owned();
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let Some(quantity) = quantity else {
            return Ok(Done::refused("week.flash.invalid_quantity", None));
        };
        let unit = unit.as_str();
        if !matches!(unit, "" | "g" | "ml" | "pz") {
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            return Ok(Done::Error(status, "week.flash.invalid_quantity"));
        }
        match weeks::update_item(tx, id, item, quantity.get(), unit) {
            Err(Error::NotFound(What::Item)) => return Ok(NO_ITEM),
            Err(Error::Customized) => {
                let why = "week.error.item_customized";
                return Ok(Done::Error(StatusCode::CONFLICT, why));
            }
            done => done?,
        }
        Ok(Done::Day(weeks::place(tx, id, item)?.day))
    })
    .await
}

/// `POST /meal-items/{itemID}/delete`.
pub(crate) async fn delete_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let day = match weeks::place(tx, id, item) {
            Err(Error::NotFound(What::Item)) => return Ok(NO_ITEM),
            place => place?.day,
        };
        weeks::remove_item(tx, id, item)?;
        Ok(Done::Day(day))
    })
    .await
}

/// `POST /meals/{mealID}/items/reorder`: the rows of a meal, in the order they were dragged to.
pub(crate) async fn reorder_items(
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
    let Some(ids) = id_list(sent.get("ids")) else {
        let why = "week.error.invalid_ids";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, why));
    };
    drop(sent); // as in `login`
    let monday = monday_of_query(query);
    change(
        &app,
        &user,
        &visit,
        &headers,
        monday,
        move |tx, id| match weeks::reorder_items(tx, id, meal, &ids) {
            Err(Error::NotFound(What::Meal | What::Plan)) => Ok(Done::Gone),
            Err(Error::ReorderMismatch) => {
                let why = "week.error.invalid_order";
                Ok(Done::Error(StatusCode::CONFLICT, why))
            }
            done => {
                done?;
                Ok(Done::Day(day_of_meal(tx, id, meal)?))
            }
        },
    )
    .await
}

/// `POST /meals/{mealID}/people/{personID}/skip`: a person does not eat a meal, or does again.
pub(crate) async fn skip_meal(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    path: Result<Path<(i64, i64)>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path((meal, person))) = path else {
        return Ok(not_found());
    };
    if sent.unreadable() {
        let why = "week.error.invalid_form";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, why));
    }
    let monday = monday_of_query(query);
    let skip = sent.get("skip") == "1";
    drop(sent); // as in `login`
    change(
        &app,
        &user,
        &visit,
        &headers,
        monday,
        move |tx, id| match household::set_skip(tx, id, person, meal, skip) {
            Err(Error::NotFound(What::Person)) => Ok(Done::Gone),
            done => {
                done?;
                Ok(Done::Day(day_of_meal(tx, id, meal)?))
            }
        },
    )
    .await
}

/// "Move to…" in the menu of a row.
#[derive(Template)]
#[template(path = "move_menu.html")]
struct MoveMenu {
    f: Frame,
    item: i64,
    week_start: Date,
    /// The other meals of the day: id, name and start time.
    meals: Vec<(i64, String, String)>,
    /// The other days: 0 is Monday, and "Martedì 13 ottobre".
    days: Vec<(i64, String)>,
}

/// `GET /meal-items/{itemID}/move`.
pub(crate) async fn move_menu(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    let place = visit.look(&app, &user, move |c, id| match weeks::place(c, id, item) {
        Err(Error::NotFound(What::Item)) => Ok(None),
        place => place.map(Some),
    });
    let Some(place) = place.await? else {
        let why = "week.error.item_not_found";
        return Ok(said(&visit, StatusCode::NOT_FOUND, why));
    };
    let lang = visit.lang;
    let days = (0..7).filter(|day| *day != place.day).map(|day: i64| {
        let date = monday.saturating_add(day.days());
        let weekday = date::weekday(lang, date);
        let month = date::month(lang, date);
        (day, format!("{weekday} {} {month}", date.day()))
    });
    let page = MoveMenu {
        f: visit.fragment(&app),
        item,
        week_start: monday,
        meals: place.others,
        days: days.collect(),
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// Where a row is moved to: a day, or a meal and the order of its rows after the drop.
enum Target {
    Day(i64),
    Meal(i64, Option<Vec<i64>>),
}

impl Target {
    fn read(sent: &Sent) -> Result<Self, &'static str> {
        let day = sent.get("to_day").trim();
        if !day.is_empty() {
            return day_number(day)
                .map(Self::Day)
                .ok_or("week.error.missing_day");
        }
        let meal = positive_id(sent.get("meal_id")).ok_or("week.error.meal_not_found")?;
        let order = match sent.get("ids").trim() {
            "" => None,
            ids => Some(id_list(ids).ok_or("week.error.invalid_ids")?),
        };
        Ok(Self::Meal(meal, order))
    }
}

/// `POST /meal-items/{itemID}/move`.
pub(crate) async fn move_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let target = match Target::read(&sent) {
        Ok(target) => target,
        Err(why) => return Ok(said(&visit, StatusCode::BAD_REQUEST, why)),
    };
    drop(sent); // as in `login`
    let monday = monday_of_query(query);
    let moved = visit.try_act(&app, &user, move |tx, _, id| match target {
        Target::Day(day) => weeks::move_item_to_day(tx, id, item, day),
        Target::Meal(meal, order) => weeks::move_item(tx, id, item, meal, order.as_deref()),
    });
    // The error leaves the closure so that nothing of the move is kept.
    let (status, why) = match moved.await {
        Err(Error::NotFound(What::Item)) => (StatusCode::NOT_FOUND, "week.error.item_not_found"),
        Err(Error::NotFound(What::Meal | What::Plan)) => {
            (StatusCode::NOT_FOUND, "week.error.meal_not_found")
        }
        Err(Error::ReorderMismatch) => (StatusCode::CONFLICT, "week.error.invalid_order"),
        moved => {
            let Moved { from_day, to_day } = visit.stood(&app, moved).await?;
            let queued = header(&headers, "x-week-queue") == b"1";
            let htmx = header(&headers, "hx-request") == b"true";
            // The tab of the day it went to shows its kcal too.
            if htmx && !queued && to_day != from_day {
                let date = monday.saturating_add(from_day.days());
                return card(&app, &user, &visit, date, Some(to_day)).await;
            }
            let done = Done::Day(from_day);
            return answer(&app, &user, &visit, &headers, monday, done).await;
        }
    };
    Ok(said(&visit, status, why))
}

/// The dialog of the variations of a recipe in a meal.
#[derive(Template)]
#[template(path = "customize.html")]
struct Customize {
    f: Frame,
    title: &'static str,
    item: i64,
    week_start: Date,
    recipe: String,
    /// The ingredient, its name, how much of it and in what.
    rows: Vec<(i64, String, String, Unit)>,
}

/// `GET /meal-items/{itemID}/customize`.
pub(crate) async fn customize_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    let found = visit.look(&app, &user, move |c, id| {
        let row = match row_of(c, id, item) {
            Err(Error::NotFound(What::Item)) => return Ok(None),
            row => row?,
        };
        let Some(recipe) = row.item.recipe() else {
            return Ok(None);
        };
        // A recipe of another that is private again shows nothing.
        match recipes::get(c, id, recipe.id) {
            Err(Error::NotFound(What::Recipe) | Error::Forbidden(What::Recipe)) => Ok(None),
            found => found.map(|_| Some(row.item)),
        }
    });
    let Some(item) = found.await? else {
        return Ok(not_found());
    };
    let Food::Recipe {
        recipe,
        customizations,
    } = item.food
    else {
        return Ok(not_found());
    };
    let row = |i: &nutreek_domain::nutrition::Ingredient, grams: f64| {
        (i.id, i.name.clone(), format!("{grams:.1}"), i.unit)
    };
    let rows = match &customizations {
        Some(own) => own.iter().map(|(i, grams)| row(i, *grams)).collect(),
        None => {
            let scale = if recipe.servings > 0 {
                item.quantity / recipe.servings as f64
            } else {
                1.0
            };
            let rows = recipe.rows.iter();
            rows.map(|r| row(&r.ingredient, r.grams() * scale))
                .collect()
        }
    };
    let page = Customize {
        f: visit.fragment(&app),
        title: "week.customize",
        item: item.id,
        week_start: monday,
        recipe: recipe.name,
        rows,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// The fields `qty_<ingredient>` of the form above 0, in its order (DV-141).
fn variations(sent: &Sent) -> Vec<(i64, f64)> {
    let mut seen = HashSet::new();
    let fields = sent.fields().filter(|(name, _)| seen.insert(*name));
    fields
        .filter_map(|(name, value)| {
            let ingredient = positive_id(name.strip_prefix("qty_")?)?;
            let grams = Quantity::parse(value)?; // at most what a row takes (DV-150)
            Some((ingredient, grams.get()))
        })
        .collect()
}

/// What a change of the variations answers: the page is loaded again.
fn reload(monday: Date) -> Response {
    let to = HeaderName::from_static("hx-redirect");
    (StatusCode::NO_CONTENT, [(to, week_url(monday))]).into_response()
}

/// `POST /meal-items/{itemID}/customize`.
pub(crate) async fn customize(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    sent: Sent,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    if sent.unreadable() {
        let why = "week.error.invalid_form";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, why));
    }
    let rows = variations(&sent);
    drop(sent); // as in `login`
    let monday = monday_of_query(query);
    let saved = visit.try_act(&app, &user, move |tx, _, id| {
        // Only a recipe has variations (DV-142).
        if row_of(tx, id, item)?.item.recipe().is_none() {
            return Err(Error::NotFound(What::Item));
        }
        weeks::set_variations(tx, id, item, &rows)
    });
    match saved.await {
        Err(Error::NotFound(What::Item)) => Ok(not_found()),
        // An ingredient that does not exist (DV-139).
        Err(Error::Constraint(Constraint::ForeignKey, _)) => {
            let why = "week.error.invalid_form";
            Ok(said(&visit, StatusCode::BAD_REQUEST, why))
        }
        saved => {
            visit.stood(&app, saved).await?;
            Ok(reload(monday))
        }
    }
}

/// `POST /meal-items/{itemID}/customize/reset`: the recipe as it is.
pub(crate) async fn customize_reset(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    let saved = visit.try_act(&app, &user, move |tx, _, id| {
        weeks::set_variations(tx, id, item, &[])
    });
    match saved.await {
        Err(Error::NotFound(What::Item)) => Ok(not_found()),
        saved => {
            visit.stood(&app, saved).await?;
            Ok(reload(monday))
        }
    }
}

/// The dialog of who eats how much of a row.
#[derive(Template)]
#[template(path = "household_item.html")]
struct PeopleDialog {
    f: Frame,
    item: i64,
    week_start: Date,
    name: String,
    /// The owner's own row: the quantity, "does not eat it", the unit for who reads it and its
    /// code, "" for a recipe.
    base: f64,
    skip_owner: bool,
    unit: String,
    unit_code: String,
    /// The unit beside pieces, of an ingredient that can be counted in them.
    piece_unit: Option<Unit>,
    /// A recipe with variations has no quantity to set.
    editable: bool,
    people: Vec<Eater>,
}

struct Eater {
    id: i64,
    name: String,
    color: usize,
    auto: f64,
    manual: bool,
    /// What was set by hand, 0 when nothing was.
    hand: f64,
}

/// `GET /meal-items/{itemID}/people`.
pub(crate) async fn people_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let monday = monday_of_query(query);
    if header(&headers, "hx-request") != b"true" {
        return Ok(see_other(&week_url(monday)));
    }
    let row = visit.look(&app, &user, move |c, id| {
        match household::item(c, id, monday, item) {
            Err(Error::NotFound(What::Item)) => Ok(None),
            row => row.map(Some),
        }
    });
    let Some(row) = row.await? else {
        let why = "week.error.item_not_found";
        return Ok(said(&visit, StatusCode::NOT_FOUND, why));
    };
    let lang = visit.lang;
    let pieces = || i18n::t(lang, "picker.piece");
    let (name, unit, unit_code, piece_unit) = match &row.item.food {
        Food::Recipe { recipe, .. } => {
            let unit = i18n::t(lang, "picker.servings_unit");
            (recipe.name.clone(), unit, String::new(), None)
        }
        Food::Ingredient(i) => {
            let unit = match row.unit.as_str() {
                "pz" => pieces(),
                unit => unit.to_owned(),
            };
            let beside = i.piece_weight().map(|_| i.unit);
            (i.name.clone(), unit, row.unit.clone(), beside)
        }
        Food::Nothing => (String::new(), String::new(), row.unit.clone(), None),
    };
    let people = row.people.iter().enumerate().map(|(i, p)| Eater {
        id: p.person.id,
        name: p.person.name.clone(),
        color: i + 1,
        auto: p.auto,
        manual: p.by_hand.is_some(),
        hand: p.by_hand.unwrap_or(0.0),
    });
    let page = PeopleDialog {
        people: people.collect(),
        f: visit.fragment(&app),
        item,
        week_start: monday,
        name,
        base: row.item.quantity,
        skip_owner: row.item.owner_skip,
        unit,
        unit_code,
        piece_unit,
        editable: !row.item.is_customized(),
    };
    Ok(visit.page(StatusCode::OK, &page))
}

impl PeopleDialog {
    fn initial(&self, name: &str) -> String {
        initial(name)
    }

    fn dec(&self, v: &f64) -> String {
        self.f.lang.dec(*v, 2)
    }

    /// "Auto: 120 g".
    fn auto_text(&self, quantity: &f64) -> String {
        let args = [("Qty", &*self.dec(quantity)), ("Unit", &self.unit)];
        i18n::fill(self.f.lang, "household.item.auto", &args)
    }
}

/// `POST /meal-items/{itemID}/people`.
pub(crate) async fn people(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    if sent.unreadable() {
        let why = "week.error.invalid_form";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, why));
    }
    let monday = monday_of_query(query);
    let sent = sent.keep(|name| of_the_people(name) || name == "qty_unit");
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let row = match household::item(tx, id, monday, item) {
            Err(Error::NotFound(What::Item)) => return Ok(NO_ITEM),
            row => row?,
        };
        let wrong = || Done::refused("household.error.quantity", None);
        let Some(people) = eats(&sent, row.people.iter().map(|p| p.person.id)) else {
            return Ok(wrong());
        };
        let mut form = ItemForm {
            people,
            ..ItemForm::default()
        };
        // The owner's own row: a number is the quantity, the switch or 0 is "does not eat it",
        // empty leaves it.
        let text = sent.find("q_owner").unwrap_or_default().trim();
        let skip = sent.get("skip_owner") == "1";
        if (!text.is_empty() || skip) && !row.item.is_customized() {
            if !text.is_empty() {
                let Some(quantity) = typed(text) else {
                    return Ok(wrong());
                };
                form.owner = Some(quantity);
            }
            let unit = match sent.get("qty_unit").trim() {
                "" => row.unit.as_str(),
                unit => unit,
            };
            if !matches!(unit, "g" | "ml" | "pz") {
                let status = StatusCode::UNPROCESSABLE_ENTITY;
                return Ok(Done::Error(status, "week.flash.invalid_quantity"));
            }
            form.skip_owner = skip;
            form.unit = Some(unit);
        }
        Ok(Done::Day(household::save_item(
            tx, id, monday, item, &form,
        )?))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_fields_of_the_variations_and_of_the_people() {
        use axum::extract::FromRequest;

        let body =
            "kind=x&qty_7=2&qty_3=1,5&qty_7=9&qty_4=0&qty_x=1&qty_5=&q_1=+&q_2=0&skip_3=1&q_3=9";
        let request = axum::http::Request::post("/")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(axum::body::Body::from(body))
            .unwrap();
        let sent = Sent::from_request(request, &()).await.unwrap();
        let sent = sent.keep(|name| of_the_people(name) || name.starts_with("qty_"));
        assert!(sent.fields().all(|(name, _)| name != "kind"));
        // The order of the form, and the first field of a name.
        assert_eq!(variations(&sent), [(7, 2.0), (3, 1.5)]);
        let people = eats(&sent, [1, 2, 3, 4].into_iter()).unwrap();
        let want = [
            (1, Eats::Auto),
            (2, Eats::Quantity(0.0)),
            (3, Eats::Nothing),
        ];
        assert_eq!(people, want);
        assert_eq!(typed("100000"), Some(100_000.0));
        assert_eq!(typed("100001"), None);
        assert_eq!(typed("-1"), None);
    }
}
