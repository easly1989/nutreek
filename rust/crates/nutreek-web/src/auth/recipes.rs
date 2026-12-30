//! The recipes: the list with its search and filters, a new one, the page of one with its ingredients,
//! its copy, and deleting one or more.
//!
//! A recipe is of who made it, who alone changes it. The others read the public ones and may copy them;
//! any other recipe of another is for them one that does not exist (DV-180).

use std::collections::HashMap;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::{HeaderMap, HeaderName};
use jiff::civil::Date;
use nutreek_domain::date;
use nutreek_domain::number::Quantity;
use nutreek_domain::nutrition::Macros;
use nutreek_domain::text::lower;
use nutreek_store::Constraint;
use nutreek_store::recipes::{self, Hold, Item, Recipe, RecipeFull};

use super::account::Me;
use super::quick::MAX_NAME;
use super::settings::Sent;
use super::week::food::{import, import_failed};
use super::week::picker::{
    Choices, ReplaceDialog, Results, Target, asked, choices, chosen, search,
};
use super::week::{Query, header, said};
use super::*;
use crate::layers::not_found;

/// Characters.
const MAX_DESCRIPTION: usize = 2000;
/// What no recipe makes (DV-184).
pub(super) const MAX_SERVINGS: i64 = 1000;
/// The bytes of the largest photo the script of the page sends.
const MAX_PHOTO: u32 = 10 << 20;
/// The places a refused deletion names before it only says there are more.
const MAX_HOLDS: usize = 5;
/// What the database calls a nutrition plan nobody named, in any language.
const UNNAMED_PLAN: &str = "Piano Nutrizionista";

/// The two answers to who changes a public recipe of another.
const FORBIDDEN: &str = "recipes.error.forbidden";
const NOT_AUTHOR: &str = "recipes.error.not_author";

/// What is invalid when a form has a unit it does not offer.
const UNIT: &str = "unit of the form";

type Id = Result<Path<i64>, PathRejection>;
type Ids = Result<Path<(i64, i64)>, PathRejection>;

pub(super) fn too_many(lang: Lang) -> String {
    let max = recipes::MAX.to_string();
    i18n::fill(lang, "recipes.error.too_many", &[("Max", &max)])
}

pub(super) fn too_many_servings(lang: Lang) -> String {
    let max = MAX_SERVINGS.to_string();
    i18n::fill(lang, "recipes.error.servings_max", &[("Max", &max)])
}

fn address(recipe: i64) -> String {
    format!("/recipes/{recipe}")
}

/// The page with the focus on the quantity of the row.
fn address_at(recipe: i64, item: i64) -> String {
    format!("/recipes/{recipe}?saved={item}")
}

/// What was done or read, or the answer for a recipe or a row that is not there and for a recipe of
/// another; `why` is what the last one says.
async fn settled<T>(
    app: &App,
    visit: &Visit,
    done: Result<Option<T>, Error>,
    why: &str,
) -> Result<T, Response> {
    match done {
        Err(Error::NotFound(What::Recipe)) => Err(not_found()),
        Err(Error::NotFound(What::Item)) => {
            let why = "recipes.error.item_not_found";
            Err(said(visit, StatusCode::NOT_FOUND, why))
        }
        Err(Error::Forbidden(What::Recipe)) => Err(said(visit, StatusCode::FORBIDDEN, why)),
        done => visit.stood(app, done).await,
    }
}

/// The macros, or none when they are past every number, as the data of Go may hold (DV-188).
fn numbers(m: Macros) -> Macros {
    let all = [m.kcal, m.protein, m.carbs, m.fat];
    if all.iter().all(|v| v.is_finite()) {
        m
    } else {
        Macros::default()
    }
}

// ---- the list --------------------------------------------------------------------------------------

/// The filters, in the order of the page.
const FILTERS: [&str; 4] = ["mine", "others", "used", "public"];

struct Row {
    recipe: Recipe,
    mine: bool,
    /// The rows of planned meals that hold it, for the user's own only.
    uses: i64,
    per_serving: Macros,
    photo: Option<String>,
}

impl Row {
    fn is_in(&self, filter: &str) -> bool {
        match filter {
            "others" => !self.mine,
            "used" => self.mine && self.uses > 0,
            "public" => self.mine && self.recipe.is_public,
            _ => self.mine,
        }
    }
}

/// What the list shows.
struct Found {
    lang: Lang,
    filter: &'static str,
    query: String,
    rows: Vec<Row>,
    /// How many recipes each of [`FILTERS`] has, whatever is searched for.
    counts: [i64; 4],
    photos: bool,
}

impl Found {
    fn load(
        c: &Connection,
        user: UserId,
        lang: Lang,
        query: &Query,
        photos: bool,
    ) -> Result<Self, Error> {
        let asked = query.get("f");
        let filter = FILTERS.into_iter().find(|f| *f == asked);
        let filter = filter.unwrap_or(FILTERS[0]);
        let query = query.get("q").trim().to_owned();
        let uses = recipes::meal_uses(c, user)?;
        let macros = recipes::per_serving(c, user)?;
        let mut etags = if photos {
            recipes::photo_etags(c, user)?
        } else {
            HashMap::new()
        };
        let all = recipes::list(c, user)?.into_iter().map(|recipe| Row {
            mine: recipe.user_id == user.get(),
            uses: uses.get(&recipe.id).copied().unwrap_or(0),
            per_serving: macros.get(&recipe.id).copied().unwrap_or_default(),
            photo: etags.remove(&recipe.id),
            recipe,
        });
        let mut rows: Vec<_> = all.collect();
        let count = |f| rows.iter().filter(|r| r.is_in(f)).count() as i64;
        let counts = FILTERS.map(count);
        let wanted = lower(&query);
        rows.retain(|r| r.is_in(filter) && lower(&r.recipe.name).contains(&wanted));
        Ok(Self {
            lang,
            filter,
            query,
            rows,
            counts,
            photos,
        })
    }

    /// How many the user has, and how many public ones the others.
    fn summary(&self) -> String {
        let count = |key, n| i18n::fill_count(self.lang, key, n, &[]);
        let [mine, others, ..] = self.counts;
        let mut out = count("recipes.list.mine", mine);
        if others > 0 {
            out += ", ";
            out += &count("recipes.list.others", others);
        }
        out
    }

    /// The name, the label and the count of each filter.
    fn filters(&self) -> impl Iterator<Item = (&'static str, String, i64)> {
        let label = |name| i18n::t(self.lang, &format!("recipes.filter.{name}"));
        let all = FILTERS.into_iter().zip(self.counts);
        all.map(move |(name, count)| (name, label(name), count))
    }

    fn num(&self, v: &f64) -> String {
        self.lang.num(*v)
    }

    /// The line under the name.
    fn detail(&self, row: &Row) -> String {
        let mut out = servings(self.lang, row.recipe.servings);
        for (shown, key) in [
            (row.uses > 0, "recipes.row.in_plan"),
            (row.recipe.is_public, "recipes.row.public"),
        ] {
            if row.mine && shown {
                out += " · ";
                out += &i18n::t(self.lang, key);
            }
        }
        out
    }

    fn delete_text(&self, row: &Row) -> String {
        delete_text(self.lang, &row.recipe.name, row.uses)
    }
}

fn servings(lang: Lang, count: i64) -> String {
    i18n::fill_count(lang, "recipes.servings", count, &[])
}

/// What is asked before a recipe is deleted.
fn delete_text(lang: Lang, name: &str, uses: i64) -> String {
    let mut out = i18n::fill(lang, "recipes.delete.confirm", &[("Name", name)]);
    if uses > 0 {
        out += " ";
        out += &i18n::fill_count(lang, "recipes.delete.used", uses, &[]);
    }
    out + " " + &i18n::t(lang, "recipes.delete.irreversible")
}

#[derive(Template)]
#[template(path = "recipes_list.html")]
struct List {
    f: Frame,
    found: Found,
}

#[derive(Template)]
#[template(path = "recipe_results.html")]
struct ListResults {
    f: Frame,
    found: Found,
}

/// `GET /recipes`; for the search while the user types, the results alone.
pub(crate) async fn list(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let (lang, photos) = (visit.lang, user.show_recipe_photos);
    let look = visit.look(&app, &user, move |c, id| {
        Found::load(c, id, lang, &query, photos)
    });
    let found = look.await?;
    let live = header(&headers, "hx-request") == b"true"
        && header(&headers, "hx-target") == b"recipe-results";
    Ok(if live {
        let f = visit.fragment(&app);
        visit.page(StatusCode::OK, &ListResults { f, found })
    } else {
        let f = visit.frame(&app).await;
        visit.page(StatusCode::OK, &List { f, found })
    })
}

// ---- the details -----------------------------------------------------------------------------------

/// The details of a recipe, as typed.
struct Form {
    name: String,
    description: String,
    servings: String,
    is_public: bool,
}

impl Form {
    /// `Err` when fields may be missing: saved without them, the recipe would lose what they hold.
    fn read(visit: &Visit, sent: &Sent) -> Result<Self, Response> {
        if sent.part_unread() {
            let why = "recipes.error.invalid_form";
            return Err(said(visit, StatusCode::BAD_REQUEST, why));
        }
        let get = |name| sent.get(name).trim().to_owned();
        Ok(Self {
            name: get("name"),
            description: get("description"),
            servings: get("servings"),
            is_public: sent.get("is_public") == "on",
        })
    }

    fn saved(r: &Recipe) -> Self {
        Self {
            name: r.name.clone(),
            description: r.description.clone().unwrap_or_default(),
            servings: r.servings.to_string(),
            is_public: r.is_public,
        }
    }

    /// The values, or the message that refuses them.
    fn check(&self, lang: Lang) -> Result<recipes::Values<'_>, String> {
        let too_long = |key, max: usize| {
            let max = max.to_string();
            Err(i18n::fill(lang, key, &[("Max", &max)]))
        };
        if self.name.is_empty() {
            return Err(i18n::t(lang, "recipes.error.name_required"));
        }
        if self.name.chars().count() > MAX_NAME {
            return too_long("recipes.error.name_too_long", MAX_NAME);
        }
        if self.description.chars().count() > MAX_DESCRIPTION {
            return too_long("recipes.error.description_too_long", MAX_DESCRIPTION);
        }
        let servings = match self.servings.parse::<i64>() {
            Ok(n) if n > MAX_SERVINGS => return Err(too_many_servings(lang)),
            Ok(n) if n > 0 => n,
            _ => return Err(i18n::t(lang, "recipes.error.servings")),
        };
        Ok(recipes::Values {
            name: &self.name,
            description: Some(self.description.as_str()).filter(|d| !d.is_empty()),
            servings,
            is_public: self.is_public,
        })
    }
}

#[derive(Template)]
#[template(path = "recipe_new.html")]
struct New {
    f: Frame,
    form: Form,
    error: String,
}

/// `GET /recipes/new`.
pub(crate) async fn new_form(State(app): Shared, visit: Visit) -> Response {
    let page = New {
        f: visit.frame(&app).await,
        form: Form {
            name: String::new(),
            description: String::new(),
            servings: "1".to_owned(),
            is_public: false,
        },
        error: String::new(),
    };
    visit.page(StatusCode::OK, &page)
}

/// `POST /recipes`.
pub(crate) async fn create(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let form = Form::read(&visit, &sent)?;
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, session, id| {
        let made = match form.check(lang) {
            Ok(values) => recipes::create(tx, id, &values),
            Err(why) => return Ok(Err((form, why))),
        };
        let why = match made {
            Ok(recipe) => {
                sessions::put(tx, session, "flash", "recipes.flash.created")?;
                return Ok(Ok(recipe));
            }
            Err(Error::Taken(What::Recipe)) => i18n::t(lang, "recipes.error.name_taken"),
            Err(Error::TooMany(What::Recipe)) => too_many(lang),
            Err(e) => return Err(e),
        };
        Ok(Err((form, why)))
    });
    Ok(match done.await? {
        Ok(recipe) => see_other(&address(recipe)),
        Err((form, error)) => {
            let f = visit.frame(&app).await;
            visit.page(StatusCode::UNPROCESSABLE_ENTITY, &New { f, form, error })
        }
    })
}

// ---- the page of a recipe --------------------------------------------------------------------------

/// The row whose quantity is being changed, with what was typed; both empty for what is saved.
#[derive(Default)]
struct Editing {
    item: i64,
    quantity: String,
    unit: String,
}

/// What a page of a recipe shows besides the recipe.
#[derive(Default)]
struct Shown {
    /// The details as typed, and why they were refused.
    refused: Option<(Form, String)>,
    /// Why a change of the ingredients was.
    item_error: String,
    editing: Editing,
    /// The row whose quantity has the focus.
    focus: i64,
}

#[derive(Template)]
#[template(path = "recipe_edit.html")]
struct Page {
    f: Frame,
    full: RecipeFull,
    form: Form,
    error: String,
    item_error: String,
    editing: Editing,
    focus: i64,
    /// The user made it.
    mine: bool,
    total: Macros,
    per_serving: Macros,
    uses: i64,
    photo: Option<String>,
}

impl Page {
    fn num(&self, v: &f64) -> String {
        self.f.lang.num(*v)
    }

    fn dec(&self, v: &f64) -> String {
        self.f.lang.dec(*v, 2)
    }

    fn servings(&self) -> String {
        servings(self.f.lang, self.full.recipe.servings)
    }

    fn is_edited(&self, row: &Item) -> bool {
        self.mine && self.editing.item == row.id
    }

    fn grams(&self, row: &Item) -> f64 {
        row.ingredient.food.grams(row.quantity, row.unit == "pz")
    }

    fn kcal(&self, row: &Item) -> String {
        let m = row.ingredient.food.macros(self.grams(row));
        self.num(&numbers(m).kcal)
    }

    /// "150 g", "2 pz".
    fn quantity(&self, row: &Item) -> String {
        if row.unit == "pz" {
            self.dec(&row.quantity) + " " + &self.f.t("picker.piece")
        } else {
            format!("{} {}", self.num(&row.quantity), row.ingredient.food.unit)
        }
    }

    /// What pieces weigh.
    fn weight(&self, row: &Item) -> String {
        format!(
            "{} {}",
            self.num(&self.grams(row)),
            row.ingredient.food.unit
        )
    }

    /// The quantity in the field of a row.
    fn typed(&self, row: &Item) -> String {
        if self.is_edited(row) && !self.editing.quantity.is_empty() {
            self.editing.quantity.clone()
        } else {
            self.dec(&row.quantity)
        }
    }

    fn in_pieces(&self, row: &Item) -> bool {
        let unit = if self.is_edited(row) && !self.editing.unit.is_empty() {
            &self.editing.unit
        } else {
            &row.unit
        };
        unit == "pz"
    }

    /// The class of the colour, the label, the grams and the share of the energy of each macro.
    fn shares(&self) -> [(&'static str, String, f64, f64); 3] {
        let m = self.per_serving;
        let [protein, carbs, fat] = m.energy_shares();
        [
            ("bg-prot", self.f.t("common.protein"), m.protein, protein),
            ("bg-carb", self.f.t("common.carbs"), m.carbs, carbs),
            ("bg-fat", self.f.t("common.fat"), m.fat, fat),
        ]
    }

    fn usage(&self) -> String {
        i18n::fill_count(self.f.lang, "recipes.edit.usage", self.uses, &[])
    }

    fn delete_text(&self) -> String {
        delete_text(self.f.lang, &self.full.recipe.name, self.uses)
    }

    fn max_photo(&self) -> u32 {
        MAX_PHOTO
    }
}

/// The page, with why a change was refused when one was.
async fn page(app: &App, user: &User, visit: &Visit, recipe: i64, shown: Shown) -> Answer {
    let look = visit.try_look(app, user, move |c, id| {
        let full = recipes::get(c, id, recipe)?;
        let mine = full.recipe.user_id == id.get();
        let uses = if mine {
            recipes::meal_uses(c, id)?.remove(&recipe).unwrap_or(0)
        } else {
            0
        };
        Ok((full, mine, uses, recipes::photo_etag(c, id, recipe)?))
    });
    let (full, mine, uses, photo) = settled(app, visit, look.await, FORBIDDEN).await?;
    let status = if shown.refused.is_some() || !shown.item_error.is_empty() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };
    let saved = || (Form::saved(&full.recipe), String::new());
    let (form, error) = shown.refused.unwrap_or_else(saved);
    let page = Page {
        f: visit.frame(app).await,
        form,
        error,
        item_error: shown.item_error,
        editing: shown.editing,
        focus: shown.focus,
        mine,
        total: numbers(full.total()),
        per_serving: numbers(full.per_serving()),
        uses,
        photo,
        full,
    };
    Ok(visit.page(status, &page))
}

/// `GET /recipes/{id}`. `edit` opens the quantity of a row, `saved` gives it the focus.
pub(crate) async fn open(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let query = Query::of(&query.unwrap_or_default());
    let item = |name| query.get(name).parse().unwrap_or(0);
    let shown = Shown {
        editing: Editing {
            item: item("edit"),
            ..Editing::default()
        },
        focus: item("saved"),
        ..Shown::default()
    };
    page(&app, &user, &visit, recipe, shown).await
}

/// `POST /recipes/{id}`: the details.
pub(crate) async fn save(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let form = Form::read(&visit, &sent)?;
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.try_act(&app, &user, move |tx, session, id| {
        recipes::own(tx, id, recipe)?;
        let saved = match form.check(lang) {
            Ok(values) => recipes::update(tx, id, recipe, &values),
            Err(why) => return Ok(Some((form, why))),
        };
        let why = match saved {
            Ok(()) => {
                sessions::put(tx, session, "flash", "recipes.flash.updated")?;
                return Ok(None);
            }
            Err(Error::Draft(None)) => i18n::t(lang, "recipes.error.draft"),
            Err(Error::Draft(Some(other))) => {
                i18n::fill(lang, "recipes.error.draft_same", &[("Other", &other)])
            }
            Err(Error::Taken(What::Recipe)) => i18n::t(lang, "recipes.error.name_taken"),
            Err(e) => return Err(e),
        };
        Ok(Some((form, why)))
    });
    let refused = settled(&app, &visit, done.await, FORBIDDEN).await?;
    if refused.is_none() {
        return Ok(see_other(&address(recipe)));
    }
    let shown = Shown {
        refused,
        ..Shown::default()
    };
    page(&app, &user, &visit, recipe, shown).await
}

// ---- its ingredients -------------------------------------------------------------------------------

/// Changes the ingredients of a recipe of the user, and answers with `to`, or with the page that says
/// why not, with `editing` open.
///
/// `f` gives the message of what it refuses, which it does before it writes. What the store refuses may
/// come after a write: it leaves as an error, so that nothing of the change stays, and becomes a
/// message here. `why` is as in [`settled`], `same` the message for a recipe that would be equal to
/// another.
async fn change(
    (app, user, visit): (&App, &User, &Visit),
    recipe: i64,
    (why, same): (&str, &str),
    (to, editing): (String, Editing),
    f: impl FnOnce(&Write<'_>, UserId) -> Result<Option<String>, Error> + Send + 'static,
) -> Answer {
    let lang = visit.lang;
    let done = visit.try_act(app, user, move |tx, _, id| {
        recipes::own(tx, id, recipe)?;
        f(tx, id)
    });
    let refused = |why| Ok(Some(Some(why)));
    let done = match done.await {
        Err(Error::Same(other)) => refused(i18n::fill(lang, same, &[("Other", &other)])),
        Err(Error::TooMany(What::Item)) => {
            let max = recipes::MAX_ITEMS.to_string();
            let key = "recipes.error.too_many_items";
            refused(i18n::fill(lang, key, &[("Max", &max)]))
        }
        Err(Error::Constraint(Constraint::ForeignKey, _)) => {
            refused(i18n::t(lang, "recipes.error.select_ingredient"))
        }
        Err(Error::Invalid(UNIT)) => refused(i18n::t(lang, "recipes.error.quantity")),
        done => done,
    };
    let Some(item_error) = settled(app, visit, done, why).await? else {
        return Ok(see_other(&to));
    };
    let shown = Shown {
        item_error,
        editing,
        ..Shown::default()
    };
    page(app, user, visit, recipe, shown).await
}

/// The unit of a form; `None` for one it does not offer.
fn unit(text: &str) -> Option<&'static str> {
    match text.trim() {
        "" | "g" => Some("g"),
        "ml" => Some("ml"),
        "pz" => Some("pz"),
        _ => None,
    }
}

/// The name of a recipe of the user, and a row of it.
fn row(c: &Connection, user: UserId, recipe: i64, item: i64) -> Result<(String, Item), Error> {
    recipes::own(c, user, recipe)?;
    let full = recipes::get(c, user, recipe)?;
    let row = full.items.into_iter().find(|i| i.id == item);
    let row = row.ok_or(Error::NotFound(What::Item))?;
    Ok((full.recipe.name, row))
}

/// `POST /recipes/{id}/items`: an ingredient, or a product of OpenFoodFacts by its barcode.
pub(crate) async fn add_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let quantity = Quantity::parse(sent.get("quantity"));
    let unit = unit(sent.get("qty_unit"));
    let barcode = sent.get("barcode").trim().to_owned();
    let ingredient: Option<i64> = sent.get("ingredient_id").parse().ok();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let texts = (FORBIDDEN, "recipes.error.identical_on_add");
    let to = (address(recipe), Editing::default());
    change((&app, &user, &visit), recipe, texts, to, move |tx, id| {
        let refused = |key| Ok(Some(i18n::t(lang, key)));
        let Some(quantity) = quantity else {
            return refused("recipes.error.quantity");
        };
        let ingredient = if barcode.is_empty() {
            match ingredient.filter(|id| *id > 0) {
                Some(ingredient) => ingredient,
                None => return refused("recipes.error.select_ingredient"),
            }
        } else {
            match import(tx, id, &barcode)? {
                Ok(ingredient) => ingredient,
                Err(_) => return refused("recipes.error.off_import"),
            }
        };
        // Go looks at it last; as an error, since a product may have been imported.
        let unit = unit.ok_or(Error::Invalid(UNIT))?;
        let add = recipes::Edit::Add {
            ingredient,
            quantity: quantity.get(),
            unit,
        };
        recipes::edit(tx, id, recipe, add).map(|()| None)
    })
    .await
}

/// `POST /recipes/{id}/items/{itemID}`: its quantity.
pub(crate) async fn save_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Ids,
    sent: Sent,
) -> Answer {
    let Ok(Path((recipe, item))) = ids else {
        return Ok(not_found());
    };
    let editing = Editing {
        item,
        quantity: sent.get("quantity").trim().to_owned(),
        unit: sent.get("qty_unit").trim().to_owned(),
    };
    drop(sent); // as in `login`
    let (quantity, unit) = (Quantity::parse(&editing.quantity), unit(&editing.unit));
    let lang = visit.lang;
    let texts = (NOT_AUTHOR, "recipes.error.identical_on_edit");
    let to = (address_at(recipe, item), editing);
    change((&app, &user, &visit), recipe, texts, to, move |tx, id| {
        row(tx, id, recipe, item)?;
        let (Some(quantity), Some(unit)) = (quantity, unit) else {
            return Ok(Some(i18n::t(lang, "recipes.error.quantity")));
        };
        let update = recipes::Edit::Update {
            item,
            quantity: quantity.get(),
            unit,
        };
        recipes::edit(tx, id, recipe, update).map(|()| None)
    })
    .await
}

/// `POST /recipes/{id}/items/{itemID}/delete`.
pub(crate) async fn remove_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Ids,
) -> Answer {
    let Ok(Path((recipe, item))) = ids else {
        return Ok(not_found());
    };
    let texts = (NOT_AUTHOR, "recipes.error.identical_on_remove");
    let to = (address(recipe), Editing::default());
    change((&app, &user, &visit), recipe, texts, to, move |tx, id| {
        recipes::edit(tx, id, recipe, recipes::Edit::Remove { item }).map(|()| None)
    })
    .await
}

/// `GET /recipes/{id}/picker`: what can be added.
pub(crate) async fn picker(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let (q, off) = asked(&Query::of(&query.unwrap_or_default()));
    let lang = visit.lang;
    let look = visit.try_look(&app, &user, move |c, id| {
        recipes::own(c, id, recipe)?;
        let hits = search(c, id, lang, &q, off)?;
        Ok((q, hits))
    });
    let (q, hits) = settled(&app, &visit, look.await, NOT_AUTHOR).await?;
    let action = format!("/recipes/{recipe}/items");
    let page = Results::of_recipe(visit.fragment(&app), action, q, off, hits);
    Ok(visit.page(StatusCode::OK, &page))
}

fn target(row: Item) -> Target {
    Target::of(row.ingredient, row.quantity, &row.unit)
}

/// `GET /recipes/{id}/items/{itemID}/replace`: the dialog.
pub(crate) async fn replace_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Ids,
    headers: HeaderMap,
) -> Answer {
    let Ok(Path((recipe, item))) = ids else {
        return Ok(not_found());
    };
    let look = visit.try_look(&app, &user, move |c, id| row(c, id, recipe, item));
    let (name, row) = settled(&app, &visit, look.await, NOT_AUTHOR).await?;
    if header(&headers, "hx-request") != b"true" {
        return Ok(see_other(&address(recipe)));
    }
    let at = format!("/recipes/{recipe}/items/{item}/replace");
    let page = ReplaceDialog::of(visit.fragment(&app), target(row), name, &at, None);
    Ok(visit.page(StatusCode::OK, &page))
}

/// `GET /recipes/{id}/items/{itemID}/replace/results`.
pub(crate) async fn replace_results(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Ids,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path((recipe, item))) = ids else {
        return Ok(not_found());
    };
    let (q, off) = asked(&Query::of(&query.unwrap_or_default()));
    let lang = visit.lang;
    let look = visit.try_look(&app, &user, move |c, id| {
        let target = target(row(c, id, recipe, item)?.1);
        let choices = choices(c, id, lang, &target, &q, off)?;
        Ok((q, choices))
    });
    let (query, choices) = settled(&app, &visit, look.await, NOT_AUTHOR).await?;
    let page = Choices {
        f: visit.fragment(&app),
        query,
        choices,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /recipes/{id}/items/{itemID}/replace`: the row keeps its place and its weight.
pub(crate) async fn replace_item(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ids: Ids,
    sent: Sent,
) -> Answer {
    let Ok(Path((recipe, item))) = ids else {
        return Ok(not_found());
    };
    let choice = sent.get("choice").to_owned();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let texts = (NOT_AUTHOR, "replace.identical");
    let to = (address_at(recipe, item), Editing::default());
    change((&app, &user, &visit), recipe, texts, to, move |tx, id| {
        row(tx, id, recipe, item)?;
        let ingredient = match chosen(tx, id, &choice)? {
            Ok(Some(ingredient)) => ingredient,
            // Nothing to put there: the page is shown again.
            Ok(None) => return Ok(None),
            Err(reason) => return Ok(Some(import_failed(lang, reason))),
        };
        let replace = recipes::Edit::Replace { item, ingredient };
        match recipes::edit(tx, id, recipe, replace) {
            // The same for one that is gone, which is refused before anything is written.
            Err(Error::NotFound(What::Ingredient)) => Ok(None),
            done => done.map(|()| None),
        }
    })
    .await
}

// ---- deleting --------------------------------------------------------------------------------------

/// Where the recipes that cannot be deleted are used.
fn held(lang: Lang, holds: &[Hold]) -> String {
    let place = |h: &Hold| {
        if h.is_other {
            return i18n::t(lang, "recipes.flash.held_other");
        }
        if let Ok(day) = h.day.parse::<Date>() {
            let day = format!("{} {}", date::short_date(lang, day), day.year());
            return i18n::fill(lang, "recipes.flash.held_cheat", &[("Date", &day)]);
        }
        let args = [("Meal", h.meal.as_str()), ("Name", &h.plan)];
        let key = if h.plan.is_empty() || h.plan == UNNAMED_PLAN {
            "recipes.flash.held_plan_unnamed"
        } else {
            "recipes.flash.held_plan"
        };
        i18n::fill(lang, key, &args)
    };
    let shown = &holds[..holds.len().min(MAX_HOLDS)];
    let of_each = shown.chunk_by(|a, b| a.recipe == b.recipe).map(|holds| {
        let places: Vec<_> = holds.iter().map(place).collect();
        format!("“{}” ({})", holds[0].recipe, places.join(", "))
    });
    let mut list = of_each.collect::<Vec<_>>().join("; ");
    if holds.len() > MAX_HOLDS {
        list += " …";
    }
    i18n::fill(lang, "recipes.flash.delete_held", &[("List", &list)])
}

/// Deletes those of `ids` that are the user's: how many, and how many rows of planned meals went with
/// them; `Err` is the message for recipes that are held.
fn delete_all(
    tx: &Write<'_>,
    user: UserId,
    lang: Lang,
    ids: &[i64],
) -> Result<Result<(i64, i64), String>, Error> {
    let uses = recipes::meal_uses(tx, user)?;
    match recipes::delete_all(tx, user, ids) {
        Err(Error::Held(holds)) => Ok(Err(held(lang, &holds))),
        deleted => {
            let lost = ids.iter().filter_map(|id| uses.get(id)).sum();
            Ok(Ok((deleted? as i64, lost)))
        }
    }
}

/// `POST /recipes/{id}/delete`.
pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let lang = visit.lang;
    let done = visit.try_act(&app, &user, move |tx, session, id| {
        recipes::own(tx, id, recipe)?;
        let said = match delete_all(tx, id, lang, &[recipe])? {
            Err(held) => held,
            Ok((_, 0)) => "recipes.flash.deleted".to_owned(),
            Ok((_, lost)) => i18n::fill_count(lang, "recipes.flash.deleted_used", lost, &[]),
        };
        sessions::put(tx, session, "flash", &said)
    });
    settled(&app, &visit, done.await, FORBIDDEN).await?;
    Ok(see_other("/recipes"))
}

/// `POST /recipes/bulk-delete`. The recipes of others among those asked for are left out.
pub(crate) async fn delete_many(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    if sent.unreadable() {
        let why = "recipes.error.invalid_form";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, why));
    }
    let ids = sent.fields().filter(|(name, _)| *name == "recipe_id");
    let ids = ids.filter_map(|(_, id)| id.parse().ok().filter(|id| *id > 0));
    let mut ids: Vec<i64> = ids.collect();
    drop(sent); // as in `login`
    ids.sort_unstable();
    ids.dedup();
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, session, id| {
        let said = if ids.is_empty() {
            "recipes.flash.none_selected".to_owned()
        } else {
            match delete_all(tx, id, lang, &ids)? {
                Err(held) => held,
                Ok((0, _)) => "recipes.flash.none_deleted".to_owned(),
                Ok((count, lost)) => {
                    let mut said = i18n::fill_count(lang, "recipes.flash.bulk_deleted", count, &[]);
                    if lost > 0 {
                        said += " ";
                        said += &i18n::fill_count(lang, "recipes.flash.bulk_removed", lost, &[]);
                    }
                    said
                }
            }
        };
        sessions::put(tx, session, "flash", &said)
    });
    done.await?;
    Ok(see_other("/recipes"))
}

// ---- a copy ----------------------------------------------------------------------------------------

/// The dialog, and alone the form that replaces itself in it after a refusal.
#[derive(Template)]
#[template(path = "recipe_duplicate.html")]
struct CopyDialog {
    f: Frame,
    title: &'static str,
    recipe: i64,
    source: String,
    name: String,
    error: String,
}

#[derive(Template)]
#[template(path = "recipe_duplicate_form.html")]
struct CopyFields {
    f: Frame,
    recipe: i64,
    source: String,
    name: String,
    error: String,
}

/// `GET /recipes/{id}/duplicate`.
pub(crate) async fn duplicate_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let look = visit.try_look(&app, &user, move |c, id| {
        Ok(recipes::get(c, id, recipe)?.recipe.name)
    });
    let source = settled(&app, &visit, look.await, FORBIDDEN).await?;
    let page = CopyDialog {
        f: visit.fragment(&app),
        title: "recipes.duplicate.title",
        recipe,
        name: i18n::fill(
            visit.lang,
            "recipes.duplicate.copy_of",
            &[("Name", &source)],
        ),
        source,
        error: String::new(),
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /recipes/{id}/duplicate`. A refusal answers 200: htmx swaps nothing else.
pub(crate) async fn duplicate(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    recipe: Id,
    sent: Sent,
) -> Answer {
    let Ok(Path(recipe)) = recipe else {
        return Ok(not_found());
    };
    let name = sent.get("new_name").trim().to_owned();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.try_act(&app, &user, move |tx, session, id| {
        let source = recipes::get(tx, id, recipe)?.recipe.name;
        let why = if name.is_empty() {
            i18n::t(lang, "recipes.error.copy_name_required")
        } else if name.chars().count() > MAX_NAME {
            let max = MAX_NAME.to_string();
            i18n::fill(lang, "recipes.error.name_too_long", &[("Max", &max)])
        } else {
            match recipes::duplicate(tx, id, recipe, &name) {
                Ok(copy) => {
                    sessions::put(tx, session, "flash", "recipes.flash.duplicated")?;
                    return Ok(Ok(copy));
                }
                Err(Error::Same(_)) => i18n::t(lang, "recipes.error.copy_name_same"),
                Err(Error::Taken(What::Recipe)) => i18n::t(lang, "recipes.error.name_taken"),
                Err(Error::TooMany(What::Recipe)) => too_many(lang),
                Err(e) => return Err(e),
            }
        };
        Ok(Err((source, name, why)))
    });
    Ok(match settled(&app, &visit, done.await, FORBIDDEN).await? {
        Ok(copy) => {
            let to = HeaderName::from_static("hx-redirect");
            (StatusCode::NO_CONTENT, [(to, address(copy))]).into_response()
        }
        Err((source, name, error)) => {
            let page = CopyFields {
                f: visit.fragment(&app),
                recipe,
                source,
                name,
                error,
            };
            visit.page(StatusCode::OK, &page)
        }
    })
}
