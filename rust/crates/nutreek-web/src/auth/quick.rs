//! An ingredient or an empty recipe made on the fly, from the picker of a meal.

use askama::Template;
use axum::Extension;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use nutreek_domain::format::Lang;
use nutreek_domain::i18n;
use nutreek_domain::number::{self, NumberError};
use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_domain::off::barcode;
use nutreek_store::ingredients::{self, Micros};
use nutreek_store::{Error, What, recipes};

use super::account::Me;
use super::recipes::{MAX_SERVINGS, too_many, too_many_servings};
use super::settings::Sent;
use super::{Frame, Shared, Visit};
use crate::auth::CurrentUser;

/// Of a name, and of a brand (DV-149).
pub(super) const MAX_NAME: usize = 200;
/// What no food reaches, so that the totals of recipes and days stay numbers (DV-150): the kcal and
/// the grams of a macro in 100 g or ml, and the grams of one piece.
const MAX_KCAL: f64 = 10_000.0;
pub(super) const MAX_MACRO: f64 = 1_000.0;
const MAX_PIECE: f64 = 100_000.0;

/// What the ingredient's form holds, as typed, and why it is refused.
#[derive(Default)]
pub(super) struct IngredientForm {
    pub barcode: String,
    pub name: String,
    pub brand: String,
    pub unit: String,
    pub kcal: String,
    pub protein: String,
    pub carbs: String,
    pub fat: String,
    pub unit_weight_g: String,
}

impl IngredientForm {
    /// The unit the values are said to be of.
    pub fn shown_unit(&self) -> &str {
        match self.unit.as_str() {
            "" => "g",
            unit => unit,
        }
    }
}

/// The dialog, and alone the form that replaces itself in it after a refusal.
#[derive(Template)]
#[template(path = "quick_ingredient.html")]
struct IngredientDialog {
    f: Frame,
    title: &'static str,
    form: IngredientForm,
    error: String,
}

#[derive(Template)]
#[template(path = "quick_ingredient_form.html")]
struct IngredientFields {
    f: Frame,
    form: IngredientForm,
    error: String,
}

#[derive(Template)]
#[template(path = "quick_recipe.html")]
struct RecipeDialog {
    f: Frame,
    title: &'static str,
    name: String,
    servings: String,
    error: String,
}

#[derive(Template)]
#[template(path = "quick_recipe_form.html")]
struct RecipeFields {
    f: Frame,
    name: String,
    servings: String,
    error: String,
}

/// The values of the form, or the message that refuses them.
pub(super) fn values(form: &IngredientForm, lang: Lang) -> Result<Values, String> {
    let why = |key: &str| Err(i18n::t(lang, key));
    if form.name.is_empty() {
        return why("ingredients.error.name_required");
    }
    if form.name.chars().count() > MAX_NAME {
        let max = [("Max", &*MAX_NAME.to_string())];
        return Err(i18n::fill(lang, "ingredients.error.name_too_long", &max));
    }
    if form.brand.chars().count() > MAX_NAME {
        let max = [("Max", &*MAX_NAME.to_string())];
        return Err(i18n::fill(lang, "ingredients.error.brand_too_long", &max));
    }
    let unit = match form.unit.as_str() {
        "g" => Unit::Gram,
        "ml" => Unit::Milliliter,
        _ => return why("ingredients.error.unit"),
    };
    let number = |key: &str, text: &str, max: f64| {
        let reason = match number::non_negative(text) {
            Ok(v) if v <= max => return Ok(v),
            Ok(_) => "ingredients.error.too_large",
            Err(NumberError::Empty) => "ingredients.error.missing",
            Err(NumberError::Negative) => "ingredients.error.negative",
            Err(NumberError::NotANumber) => "ingredients.error.not_a_number",
        };
        let reason = i18n::t(lang, reason);
        Err(i18n::fill(lang, key, &[("Reason", &reason)]))
    };
    let per_100 = Macros {
        kcal: number("ingredients.error.kcal", &form.kcal, MAX_KCAL)?,
        protein: number("ingredients.error.protein", &form.protein, MAX_MACRO)?,
        carbs: number("ingredients.error.carbs", &form.carbs, MAX_MACRO)?,
        fat: number("ingredients.error.fat", &form.fat, MAX_MACRO)?,
    };
    // Optional, but text that is not a weight is an error: read as "none" it would turn the rows
    // in pieces into grams.
    let weight = match form.unit_weight_g.as_str() {
        "" => None,
        text => match number::non_negative(text) {
            Ok(w) if w > 0.0 && w <= MAX_PIECE => Some(w),
            _ => return why("ingredients.error.piece_weight"),
        },
    };
    Ok((unit, per_100, weight))
}

pub(super) fn too_many_ingredients(lang: Lang) -> String {
    let max = ingredients::MAX_LOCAL.to_string();
    i18n::fill(lang, "ingredients.error.too_many", &[("Max", &max)])
}

/// The unit, the macros of 100 g or ml and the weight of one piece.
pub(super) type Values = (Unit, Macros, Option<f64>);

/// The header that tells the picker what was made, and modal.js to close the dialog.
fn created(event: &str, id: i64, name: &str) -> Response {
    let mut json = format!("{{\"{event}\":{{\"id\":{id},\"name\":\"");
    for c in name.chars() {
        match c {
            '"' | '\\' => json.extend(['\\', c]),
            '\n' => json.push_str("\\n"),
            '\r' => json.push_str("\\r"),
            '\t' => json.push_str("\\t"),
            // A header cannot hold it.
            '\u{7f}' => json.push_str("\\u007f"),
            c if c < ' ' => {}
            c => json.push(c),
        }
    }
    json.push_str("\"}}");
    let value = HeaderValue::from_bytes(json.as_bytes()).expect("no control characters");
    let trigger = HeaderName::from_static("hx-trigger");
    (StatusCode::NO_CONTENT, [(trigger, value)]).into_response()
}

/// `GET /quick/ingredient`; `barcode` is what the scanner did not find.
pub(crate) async fn ingredient_form(
    State(app): Shared,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Response {
    let query = query.unwrap_or_default();
    let code = form_urlencoded::parse(query.as_bytes()).find(|(name, _)| name == "barcode");
    let page = IngredientDialog {
        f: visit.fragment(&app),
        title: "ingredients.new",
        form: IngredientForm {
            barcode: code.and_then(|(_, v)| barcode(&v)).unwrap_or_default(),
            unit: "g".to_owned(),
            ..IngredientForm::default()
        },
        error: String::new(),
    };
    visit.page(StatusCode::OK, &page)
}

/// `POST /quick/ingredient`. A refusal answers 200: htmx swaps nothing else.
pub(crate) async fn create_ingredient(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Result<Response, Response> {
    let get = |name| sent.get(name).trim().to_owned();
    let form = IngredientForm {
        // A code that is not one is left out: the ingredient is made all the same.
        barcode: barcode(sent.get("barcode")).unwrap_or_default(),
        name: get("name"),
        brand: get("brand"),
        unit: get("unit"),
        kcal: get("kcal"),
        protein: get("protein"),
        carbs: get("carbs"),
        fat: get("fat"),
        unit_weight_g: get("unit_weight_g"),
    };
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, _, id| {
        if !form.barcode.is_empty() {
            match ingredients::by_barcode(tx, &form.barcode) {
                Err(Error::NotFound(What::Ingredient)) => {}
                taken => {
                    let taken = taken?.food.name;
                    let args = [("Code", &*form.barcode), ("Name", &taken)];
                    let why = i18n::fill(lang, "ingredients.quick.barcode_taken", &args);
                    return Ok(Err((form, why)));
                }
            }
        }
        let (unit, per_100, unit_weight_g) = match values(&form, lang) {
            Ok(values) => values,
            Err(why) => return Ok(Err((form, why))),
        };
        let values = ingredients::Values {
            name: &form.name,
            brand: Some(form.brand.as_str()).filter(|b| !b.is_empty()),
            unit,
            per_100,
            unit_weight_g,
            default_quantity: None,
            micros: Micros::default(),
        };
        let made = match ingredients::create_local(tx, id, &values) {
            Err(Error::TooMany(What::Ingredient)) => {
                return Ok(Err((form, too_many_ingredients(lang))));
            }
            made => made?,
        };
        if !form.barcode.is_empty() {
            ingredients::set_local_barcode(tx, made, &form.barcode)?;
        }
        Ok(Ok((made, form.name)))
    });
    Ok(match done.await? {
        Ok((id, name)) => created("ingredient-created", id, &name),
        Err((form, error)) => {
            let f = visit.fragment(&app);
            visit.page(StatusCode::OK, &IngredientFields { f, form, error })
        }
    })
}

/// `GET /quick/recipe`.
pub(crate) async fn recipe_form(State(app): Shared, visit: Visit) -> Response {
    let page = RecipeDialog {
        f: visit.fragment(&app),
        title: "recipes.new",
        name: String::new(),
        servings: "1".to_owned(),
        error: String::new(),
    };
    visit.page(StatusCode::OK, &page)
}

/// `POST /quick/recipe`: a recipe without ingredients.
pub(crate) async fn create_recipe(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Result<Response, Response> {
    let name = sent.get("name").trim().to_owned();
    let servings = sent.get("servings").trim().to_owned();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let refused = |name, servings, error| {
        let page = RecipeFields {
            f: visit.fragment(&app),
            name,
            servings,
            error,
        };
        visit.page(StatusCode::OK, &page)
    };
    if name.is_empty() || name.chars().count() > MAX_NAME {
        let why = i18n::t(lang, "recipes.quick.error.name");
        return Ok(refused(name, servings, why));
    }
    let Some(count) = servings.parse::<i64>().ok().filter(|n| *n > 0) else {
        let why = i18n::t(lang, "recipes.quick.error.servings");
        return Ok(refused(name, servings, why));
    };
    if count > MAX_SERVINGS {
        return Ok(refused(name, servings, too_many_servings(lang)));
    }
    let new = name.clone();
    let done = visit.act(&app, &user, move |tx, _, id| {
        let values = recipes::Values {
            name: &new,
            description: None,
            servings: count,
            is_public: false,
        };
        match recipes::create(tx, id, &values) {
            Err(Error::Taken(What::Recipe)) => Ok(Err(i18n::t(lang, "recipes.error.name_taken"))),
            Err(Error::TooMany(What::Recipe)) => Ok(Err(too_many(lang))),
            made => made.map(Ok),
        }
    });
    Ok(match done.await? {
        Ok(id) => created("recipe-created", id, &name),
        Err(why) => refused(name, servings, why),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_of_the_quick_form_and_the_trigger() {
        let form = |kcal: &str, weight: &str| IngredientForm {
            name: "Pane".to_owned(),
            unit: "g".to_owned(),
            kcal: kcal.to_owned(),
            protein: "1".to_owned(),
            carbs: "2,5".to_owned(),
            fat: "0".to_owned(),
            unit_weight_g: weight.to_owned(),
            ..IngredientForm::default()
        };
        let en = Lang::En;
        let (_, per_100, weight) = values(&form("250", ""), en).unwrap();
        assert_eq!((per_100.kcal, per_100.carbs, weight), (250.0, 2.5, None));
        assert!(values(&form("250", "0"), en).is_err());
        for wrong in ["", "-1", "x", "NaN"] {
            assert!(values(&form(wrong, ""), en).is_err(), "{wrong}");
        }
        // The limits hold at their value and not above it.
        assert!(values(&form("10000", "100000"), en).is_ok());
        assert!(values(&form("10001", ""), en).is_err());
        assert!(values(&form("250", "100001"), en).is_err());
        let mut long = form("250", "");
        long.fat = "1001".to_owned();
        assert!(values(&long, en).is_err());
        long.fat = "1000".to_owned();
        long.brand = "x".repeat(MAX_NAME);
        assert!(values(&long, en).is_ok());
        long.brand.push('x');
        assert!(values(&long, en).is_err());
        let header = created("recipe-created", 3, "a\"b\\\u{1}c\n");
        assert_eq!(
            header.headers()["hx-trigger"],
            r#"{"recipe-created":{"id":3,"name":"a\"b\\c\n"}}"#
        );
    }
}
