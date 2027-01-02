//! The nutrition plan: the variations of each meal that the picker suggests and a week is made from. Its
//! meals are those of the template in use. The plan a coach gave is shown in its place, to read only.
//!
//! What a change names must be in the active plan of the user: anything else is not there.

use std::collections::HashMap;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::HeaderMap;
use axum::http::header::LOCATION;
use nutreek_domain::number::Quantity;
use nutreek_domain::nutrition::{Macros, variation_total};
use nutreek_domain::text::lower;
use nutreek_store::nutrition_plans::{self, Food, Item, Variation};
use nutreek_store::planning::plan_item;
use nutreek_store::templates::{self, Template as MealTemplate};
use nutreek_store::{Constraint, FoodId, coach, recipes};

use super::account::Me;
use super::profile::part_unread;
use super::settings::Sent;
use super::week::food::import;
use super::week::picker::{Results, asked, found_recipes, search};
use super::week::{Query, header, said};
use super::*;
use crate::layers::not_found;

const PAGE: &str = "/piano-nutrizionale";
/// Characters of a name, of a meal or of a variation.
const MAX_NAME: usize = 200;
/// Before the name of a meal of the template that the plan does not have yet (DV-219).
const NEW_MEAL: &str = "new:";

type Id = Result<Path<i64>, PathRejection>;

/// A meal of the plan, or one of the template that the plan does not have yet.
struct Meal {
    id: Option<i64>,
    name: String,
    variations: Vec<Variation>,
}

impl Meal {
    /// What the form of a new variation says of its meal.
    fn key(&self) -> String {
        match self.id {
            Some(id) => id.to_string(),
            None => format!("{NEW_MEAL}{}", self.name),
        }
    }
}

#[derive(Template)]
#[template(path = "nutrition_plan.html")]
struct Page {
    f: Frame,
    plan_name: String,
    /// Who gave the plan, when it is that of a coach: it is only read.
    coach: Option<String>,
    templates: Vec<MealTemplate>,
    meals: Vec<Meal>,
    per_serving: HashMap<i64, Macros>,
}

impl Page {
    fn active(&self) -> Option<&MealTemplate> {
        self.templates.iter().find(|t| t.is_active)
    }

    /// The first plan of everybody has the name that the database gives it.
    fn plan_name(&self) -> String {
        if self.plan_name == "Piano Nutrizionista" {
            return self.f.t("coach.plans.default_name");
        }
        self.plan_name.clone()
    }

    fn count(&self, variations: &[Variation]) -> String {
        let count = variations.len() as i64;
        i18n::fill_count(self.f.lang, "plan.variants", count, &[])
    }

    fn title(&self, variation: &Variation) -> String {
        let name = variation.name.clone();
        name.unwrap_or_else(|| self.f.t("plan.main_variant"))
    }

    fn name<'a>(&self, item: &'a Item) -> &'a str {
        match &item.food {
            Food::Recipe { name, .. } => name,
            Food::Ingredient { food, .. } => &food.name,
        }
    }

    fn brief(&self, items: &[Item]) -> String {
        let names: Vec<_> = items.iter().map(|i| self.name(i)).collect();
        names.join(", ")
    }

    fn quantity(&self, item: &Item) -> String {
        let unit = match &item.food {
            Food::Recipe { .. } => self.f.t("plan.servings_short"),
            Food::Ingredient { .. } if item.unit == "pz" => self.f.t("plan.piece"),
            Food::Ingredient { .. } => item.unit.clone(),
        };
        format!("{} {unit}", self.f.lang.dec(item.quantity, 1))
    }

    fn kcal(&self, items: &[Item]) -> String {
        let items: Vec<_> = items.iter().map(plan_item).collect();
        let kcal = variation_total(&items, &self.per_serving).kcal;
        // Past every number, as DV-151.
        self.f.lang.num(if kcal.is_finite() { kcal } else { 0.0 })
    }
}

/// `GET /nutrizionista`: its old address.
pub(crate) async fn old_page() -> Response {
    (StatusCode::FOUND, [(LOCATION, PAGE)]).into_response()
}

/// `GET /piano-nutrizionale`. It makes neither the plan nor its meals, as Go does (DV-219).
pub(crate) async fn page(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let look = visit.look(&app, &user, |c, id| {
        let plan = nutrition_plans::effective(c, id)?;
        let owner = plan.as_ref().and_then(|p| UserId::new(p.user_id));
        let owner = owner.unwrap_or(id);
        let coach = if owner == id {
            None
        } else {
            coach::assignment(c, id)?.map(|a| a.coach_name)
        };
        let (plan_name, loaded) = match plan {
            Some(plan) => (plan.name, nutrition_plans::load(c, id, plan.id)?),
            None => Default::default(),
        };
        let loaded = loaded.into_iter().map(|m| Meal {
            id: Some(m.id),
            name: m.name,
            variations: m.variations,
        });
        let meals = if coach.is_some() {
            loaded.collect()
        } else {
            // Of two meals with the same name the last, as `nutrition_plans::ensure_meals`.
            let mut by_name: HashMap<_, _> = loaded.map(|m| (lower(&m.name), m)).collect();
            let names = templates::active_meals(c, id)?.unwrap_or_default();
            let meals = names.into_iter().map(|name| {
                let have = by_name.remove(&lower(&name));
                let (id, variations) = have.map_or_else(Default::default, |m| (m.id, m.variations));
                Meal {
                    id,
                    name,
                    variations,
                }
            });
            meals.collect()
        };
        // What the client cannot see counts with the rights of the coach.
        let mut per_serving = recipes::per_serving(c, id)?;
        if owner != id {
            for (recipe, macros) in recipes::per_serving(c, owner)? {
                per_serving.entry(recipe).or_insert(macros);
            }
        }
        Ok((
            plan_name,
            coach,
            templates::list(c, id)?,
            meals,
            per_serving,
        ))
    });
    let (plan_name, coach, templates, meals, per_serving) = look.await?;
    let page = Page {
        f: visit.frame(&app).await,
        plan_name,
        coach,
        templates,
        meals,
        per_serving,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// Runs a change of the plan, and leads back to the page. What is refused leaves as an error, so that
/// nothing stays of it, neither a plan made for it nor a product imported. `Invalid` has the key of its
/// message.
async fn change(
    app: &App,
    user: &User,
    visit: &Visit,
    f: impl FnOnce(&Write<'_>, UserId) -> Result<(), Error> + Send + 'static,
) -> Answer {
    let done = visit.try_act(app, user, move |tx, _, id| f(tx, id)).await;
    let why = match done {
        Err(Error::NotFound(_)) => return Ok(not_found()),
        Err(Error::Invalid(why)) if why.starts_with("plan.error.") => why,
        Err(Error::TooMany(What::MealType)) => "plan.error.too_many_meals",
        Err(Error::TooMany(What::Variation)) => "plan.error.too_many_variants",
        Err(Error::TooMany(What::Item)) => "plan.error.too_many_foods",
        Err(Error::TooMany(What::Plan)) => "plan.error.too_many_plan_foods",
        // There is no such ingredient.
        Err(Error::Constraint(Constraint::ForeignKey, _)) => "plan.error.select_item",
        done => {
            visit.stood(app, done).await?;
            return Ok(see_other(PAGE));
        }
    };
    let tell = visit.act(app, user, move |tx, session, _| {
        sessions::put(tx, session, "flash", why)
    });
    tell.await?;
    Ok(see_other(PAGE))
}

/// The id of the active plan of the user, when there is one.
fn active(c: &Connection, user: UserId) -> Result<i64, Error> {
    let plan = nutrition_plans::find_active(c, user)?;
    plan.map(|p| p.id).ok_or(Error::NotFound(What::Plan))
}

/// The name of a variation as typed: none is the main one.
fn variation_name(sent: &Sent) -> Result<Option<String>, Error> {
    let name = sent.get("name").trim();
    if name.chars().count() > MAX_NAME {
        return Err(Error::Invalid("plan.error.variant_name_long"));
    }
    Ok((!name.is_empty()).then(|| name.to_owned()))
}

fn positive_id(text: &str) -> Option<i64> {
    text.trim().parse().ok().filter(|id| *id > 0)
}

/// `POST /nutrizionista/meal-types`.
pub(crate) async fn add_meal(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let name = sent.get("name").trim().to_owned();
    drop(sent); // as in `login`
    change(&app, &user, &visit, move |tx, id| {
        if name.is_empty() {
            return Err(Error::Invalid("plan.error.meal_type_name"));
        }
        if name.chars().count() > MAX_NAME {
            return Err(Error::Invalid("plan.error.meal_type_name_long"));
        }
        let plan = nutrition_plans::active(tx, id)?.id;
        nutrition_plans::add_meal(tx, id, plan, &name).map(drop)
    })
    .await
}

/// `POST /nutrizionista/meal-types/{id}/delete`: with its variations.
pub(crate) async fn delete_meal(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    meal: Id,
) -> Answer {
    let Ok(Path(meal)) = meal else {
        return Ok(not_found());
    };
    change(&app, &user, &visit, move |tx, id| {
        nutrition_plans::delete_meal(tx, id, active(tx, id)?, meal)
    })
    .await
}

/// `POST /nutrizionista/variations`. For a meal that the plan does not have yet, those of the template
/// in use are made first, in their order.
pub(crate) async fn add_variation(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let sent = sent.keep(|name| matches!(name, "meal_type_id" | "name"));
    change(&app, &user, &visit, move |tx, id| {
        const INVALID: Error = Error::Invalid("plan.error.meal_type_invalid");
        let key = sent.get("meal_type_id");
        let new = key.strip_prefix(NEW_MEAL).map(lower);
        let meal = positive_id(key);
        if new.is_none() && meal.is_none() {
            return Err(INVALID);
        }
        let name = variation_name(&sent)?;
        let plan = nutrition_plans::active(tx, id)?.id;
        let meal = match (new, meal) {
            (Some(new), _) => {
                let names = templates::active_meals(tx, id)?.unwrap_or_default();
                if names.iter().all(|name| lower(name) != new) {
                    return Err(INVALID);
                }
                let meals = nutrition_plans::ensure_meals(tx, id, plan, &names)?;
                meals.get(&new).copied()
            }
            (None, meal) => meal,
        };
        let meal = meal.ok_or(INVALID)?;
        nutrition_plans::add_variation(tx, id, plan, meal, name.as_deref()).map(drop)
    })
    .await
}

/// `POST /nutrizionista/variations/{id}/delete`: with its foods.
pub(crate) async fn delete_variation(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    variation: Id,
) -> Answer {
    let Ok(Path(variation)) = variation else {
        return Ok(not_found());
    };
    change(&app, &user, &visit, move |tx, id| {
        nutrition_plans::delete_variation(tx, id, active(tx, id)?, variation)
    })
    .await
}

/// `POST /nutrizionista/variations/{id}/rename`.
pub(crate) async fn rename_variation(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    variation: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(variation)) = variation else {
        return Ok(not_found());
    };
    part_unread(&visit, &sent)?;
    let sent = sent.keep(|name| name == "name");
    change(&app, &user, &visit, move |tx, id| {
        let name = variation_name(&sent)?;
        let plan = active(tx, id)?;
        nutrition_plans::rename_variation(tx, id, plan, variation, name.as_deref())
    })
    .await
}

/// `POST /nutrizionista/variations/{id}/duplicate`: a copy with the same foods, named after it.
pub(crate) async fn duplicate_variation(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    variation: Id,
) -> Answer {
    let Ok(Path(variation)) = variation else {
        return Ok(not_found());
    };
    let lang = visit.lang;
    change(&app, &user, &visit, move |tx, id| {
        let plan = active(tx, id)?;
        let (_, name) = nutrition_plans::names(tx, id, plan, variation)?;
        let name = name.unwrap_or_else(|| i18n::t(lang, "plan.main_variant"));
        let suffix = format!(" {}", i18n::t(lang, "plan.copy_suffix"));
        let room = MAX_NAME - suffix.chars().count();
        let copy = name.chars().take(room).collect::<String>() + &suffix;
        nutrition_plans::duplicate_variation(tx, id, plan, variation, Some(&copy)).map(drop)
    })
    .await
}

#[derive(Template)]
#[template(path = "plan_food_picker.html")]
struct AddFood {
    f: Frame,
    variation: i64,
    /// The meal, and the variation when it has a name.
    name: String,
}

/// `GET /nutrizionista/variations/{id}/add-food`: the dialog that adds a food. A plain visit goes to the
/// page.
pub(crate) async fn add_food(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    variation: Id,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path(variation)) = variation else {
        return Ok(not_found());
    };
    if header(&headers, "hx-request") != b"true" {
        return Ok(see_other(PAGE));
    }
    let Some((meal, name)) = names(&app, &user, &visit, variation).await? else {
        return Ok(not_found());
    };
    let page = AddFood {
        f: visit.fragment(&app),
        variation,
        name: name.map_or(meal.clone(), |name| format!("{meal} · {name}")),
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// The names of a variation of the active plan, and of its meal.
async fn names(
    app: &App,
    user: &User,
    visit: &Visit,
    variation: i64,
) -> Result<Option<(String, Option<String>)>, Response> {
    let look = visit.look(app, user, move |c, id| {
        let found = active(c, id).and_then(|plan| nutrition_plans::names(c, id, plan, variation));
        match found {
            Err(Error::NotFound(_)) => Ok(None),
            found => found.map(Some),
        }
    });
    look.await
}

/// `GET /nutrizionista/picker`: the ingredients or the recipes that can be added to a variation.
pub(crate) async fn picker(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let refused = |status, key| Ok(said(&visit, status, key));
    let variation = query.get("variation_id").parse().ok();
    let Some(variation) = variation.filter(|id| *id > 0) else {
        return refused(StatusCode::BAD_REQUEST, "plan.error.variation_id");
    };
    // Go answers for a variation of anybody (DV-222).
    if names(&app, &user, &visit, variation).await?.is_none() {
        return refused(StatusCode::NOT_FOUND, "plan.error.variation_invalid");
    }
    let (q, off) = asked(&query);
    let lang = visit.lang;
    let f = visit.fragment(&app);
    match query.get("kind") {
        "" | "ingredient" => {
            let look = visit.look(&app, &user, move |c, id| {
                let hits = search(c, id, lang, &q, off)?;
                Ok((q, hits))
            });
            let (q, hits) = look.await?;
            let page = Results::of_plan(f, variation, q, off, hits);
            Ok(visit.page(StatusCode::OK, &page))
        }
        "recipe" => {
            let look = visit.look(&app, &user, move |c, id| found_recipes(c, id, q));
            let page = look.await?.of_plan(f, variation);
            Ok(visit.page(StatusCode::OK, &page))
        }
        _ => refused(StatusCode::BAD_REQUEST, "plan.error.kind"),
    }
}

/// `POST /nutrizionista/items`: an ingredient, by its id or its barcode, or a recipe in a variation.
pub(crate) async fn add_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let sent = sent.keep(|name| {
        matches!(
            name,
            "variation_id"
                | "quantity"
                | "qty_unit"
                | "unit"
                | "ingredient_id"
                | "ref_id"
                | "recipe_id"
                | "barcode"
        )
    });
    change(&app, &user, &visit, move |tx, id| {
        // The first of two names of a field that is not empty.
        let either = |a, b| match sent.get(a).trim() {
            "" => sent.get(b).trim(),
            text => text,
        };
        let variation = positive_id(sent.get("variation_id"))
            .ok_or(Error::Invalid("plan.error.variation_invalid"))?;
        let unit = match either("qty_unit", "unit") {
            "" => "g",
            unit => unit,
        };
        // The database takes no other unit, which in Go is a 500 (DV-224).
        let quantity = Quantity::parse(sent.get("quantity"))
            .filter(|_| matches!(unit, "g" | "ml" | "pz"))
            .ok_or(Error::Invalid("plan.error.quantity"))?;
        let barcode = sent.get("barcode").trim();
        let ingredient = either("ingredient_id", "ref_id").parse().ok();
        let recipe = sent.get("recipe_id").trim().parse().ok();
        let food = match (barcode, ingredient, recipe) {
            ("", None, Some(recipe)) => FoodId::Recipe(recipe),
            ("", Some(ingredient), None) => FoodId::Ingredient(ingredient),
            (barcode, _, None) if !barcode.is_empty() => FoodId::Ingredient(
                import(tx, id, barcode)?.map_err(|_| Error::Invalid("plan.error.off_import"))?,
            ),
            // Nothing, or a recipe and an ingredient at once.
            _ => return Err(Error::Invalid("plan.error.select_item")),
        };
        let plan = active(tx, id)?;
        nutrition_plans::add_item(tx, id, plan, variation, food, quantity.get(), unit).map(drop)
    })
    .await
}

/// `POST /nutrizionista/items/{id}/delete`.
pub(crate) async fn delete_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Id,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    change(&app, &user, &visit, move |tx, id| {
        nutrition_plans::delete_item(tx, id, active(tx, id)?, item)
    })
    .await
}
