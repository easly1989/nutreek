//! The library of ingredients: the list with its search and filters, the form of a new one and of one
//! that is there, moving its uses to another, and the categories of the user.
//!
//! The catalog is one for the installation. Who made an ingredient, or its owner, changes it
//! ([`ingredients::can_edit`]); for the others only the category is theirs to choose.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::num::IntErrorKind;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use nutreek_domain::number::{self, NumberError};
use nutreek_domain::nutrition::Unit;
use nutreek_store::categories::{self, Category};
use nutreek_store::ingredients::{self, Ingredient, Micros, Owner, Source};

use super::account::Me;
use super::quick::{self, IngredientForm, MAX_MACRO};
use super::settings::Sent;
use super::week::picker::{Hit, allergen_name, asked, query_escape, search_in, tag};
use super::week::{Query, said};
use super::*;
use crate::layers::not_found;
use crate::routes::is_owner;

/// The ingredients on a page of the list.
const PAGE: usize = 50;
/// The quantity the picker proposes, as a row can hold.
const MAX_QUANTITY: f64 = 100_000.0;
/// Characters, in the name of a category.
const MAX_CATEGORY: usize = 100;

fn owner(app: &App, user: &User) -> Owner {
    if is_owner(app, user) {
        Owner::User
    } else if app.settings.owner_email.is_empty() {
        Owner::Unset
    } else {
        Owner::Another
    }
}

/// The name of who made an ingredient, for who may not change it.
fn author(c: &Connection, by: Option<i64>) -> Result<String, Error> {
    match by.and_then(UserId::new).map(|by| users::get(c, by)) {
        None | Some(Err(Error::NotFound(_))) => Ok(String::new()),
        Some(user) => Ok(user?.display_name),
    }
}

/// The id and the name of each allergen, in the language of the page.
fn allergens(c: &Connection, lang: Lang) -> Result<Vec<(i64, String)>, Error> {
    let all = categories::allergens(c)?;
    Ok(all.iter().map(|a| (a.id, allergen_name(lang, a))).collect())
}

// ---- the list --------------------------------------------------------------------------------------

/// What the list is narrowed to.
#[derive(Clone, Default)]
struct Filter {
    /// "mine", the ingredients; "off", the products that are none yet; empty for both.
    source: &'static str,
    category: Option<i64>,
    allergen: Option<i64>,
}

impl Filter {
    fn of(query: &Query) -> Self {
        let id = |name| query.get(name).parse().ok().filter(|id| *id > 0);
        Self {
            source: match query.get("src") {
                "mine" => "mine",
                "off" => "off",
                _ => "",
            },
            category: id("category"),
            allergen: id("allergen"),
        }
    }

    fn is_empty(&self) -> bool {
        self.source.is_empty() && self.tags() == 0
    }

    fn has_category(&self, id: &i64) -> bool {
        self.category == Some(*id)
    }

    fn has_allergen(&self, id: &i64) -> bool {
        self.allergen == Some(*id)
    }

    fn tags(&self) -> usize {
        usize::from(self.category.is_some()) + usize::from(self.allergen.is_some())
    }

    /// A product that is no ingredient yet has no category and no allergens.
    fn wants_off(&self) -> bool {
        self.source != "mine" && self.tags() == 0
    }

    fn with_source(&self, source: &'static str) -> Self {
        Self {
            source,
            ..self.clone()
        }
    }

    fn without_tags(&self) -> Self {
        Self {
            source: self.source,
            ..Self::default()
        }
    }

    /// The names in the order Go sorts them.
    fn query(&self, q: &str, page: usize) -> String {
        let id = |id: Option<i64>| id.map(|id| id.to_string());
        let pairs = [
            ("allergen", id(self.allergen)),
            ("category", id(self.category)),
            ("page", (page > 1).then(|| page.to_string())),
            ("q", (!q.is_empty()).then(|| query_escape(q))),
            (
                "src",
                (!self.source.is_empty()).then(|| self.source.to_owned()),
            ),
        ];
        let pairs = pairs
            .into_iter()
            .filter_map(|(name, value)| Some(format!("{name}={}", value?)));
        pairs.collect::<Vec<_>>().join("&")
    }

    fn href(&self, q: &str, page: usize) -> String {
        match self.query(q, page) {
            query if query.is_empty() => "/ingredients".to_owned(),
            query => format!("/ingredients?{query}"),
        }
    }

    /// The ingredients with the category and the allergen; `None` when neither is asked for.
    fn only(&self, c: &Connection, user: UserId) -> Result<Option<HashSet<i64>>, Error> {
        let category = self
            .category
            .map(|id| categories::ingredients_in(c, user, id));
        let allergen = self.allergen.map(|id| categories::with_allergen(c, id));
        Ok(match (category.transpose()?, allergen.transpose()?) {
            (Some(a), Some(b)) => Some(&a & &b),
            (a, b) => a.or(b),
        })
    }
}

struct Row {
    hit: Hit,
    /// The one of the user, empty for none.
    category: String,
    can_edit: bool,
    /// Who made it, when the user may not change it.
    author: String,
}

/// What a search or a page of the list shows.
struct Found {
    lang: Lang,
    query: String,
    filter: Filter,
    rows: Vec<Row>,
    total: usize,
    page: usize,
    /// 0 for a search.
    pages: usize,
}

impl Found {
    /// With no text the ingredients by name, `page` of them; else the best matches.
    fn load(
        c: &Connection,
        user: UserId,
        (lang, owner): (Lang, Owner),
        (query, off): (String, bool),
        filter: Filter,
        asked: &str,
    ) -> Result<Self, Error> {
        let only = filter.only(c, user)?;
        let (hits, total, page, pages);
        if query.is_empty() {
            let mut all = match filter.source {
                "off" => Vec::new(),
                _ => ingredients::list(c)?,
            };
            if let Some(only) = &only {
                all.retain(|i| only.contains(&i.food.id));
            }
            total = all.len();
            pages = total.div_ceil(PAGE);
            let asked = match asked.parse::<usize>() {
                Err(e) if *e.kind() == IntErrorKind::PosOverflow => pages,
                asked => asked.unwrap_or(1),
            };
            page = asked.clamp(1, pages.max(1));
            let shown = all.into_iter().skip((page - 1) * PAGE).take(PAGE);
            let mut shown: Vec<_> = shown.map(Hit::of).collect();
            tag(c, lang, &mut shown)?;
            hits = shown;
        } else {
            let ids: Option<Vec<_>> = only.as_ref().map(|ids| ids.iter().copied().collect());
            let off = off && filter.wants_off();
            let mut found = search_in(c, user, lang, &query, off, ids.as_deref())?;
            // One found by its barcode was not looked for among them.
            if let Some(only) = &only {
                found.retain(|h| only.contains(&h.id));
            }
            match filter.source {
                "mine" => found.retain(|h| h.id != 0),
                "off" => found.retain(|h| h.id == 0),
                _ => {}
            }
            (total, page, pages) = (found.len(), 1, 0);
            hits = found;
        }

        let ids: Vec<_> = hits.iter().map(|h| h.id).collect();
        let mut given = categories::of_ingredients(c, user, &ids)?;
        let mut authors: HashMap<_, String> = HashMap::new();
        let mut rows = Vec::with_capacity(hits.len());
        for hit in hits {
            let can_edit = ingredients::can_edit(hit.author, user, owner);
            let author = if can_edit || hit.id == 0 {
                String::new()
            } else {
                match authors.entry(hit.author) {
                    Entry::Occupied(known) => known.get().clone(),
                    Entry::Vacant(new) => new.insert(author(c, hit.author)?).clone(),
                }
            };
            rows.push(Row {
                category: given.remove(&hit.id).map_or_else(String::new, |c| c.name),
                can_edit,
                author,
                hit,
            });
        }
        Ok(Self {
            lang,
            query,
            filter,
            rows,
            total,
            page,
            pages,
        })
    }

    /// There are ingredients, or products that are none yet.
    fn has(&self, off: bool) -> bool {
        self.rows.iter().any(|r| (r.hit.id == 0) == off)
    }

    fn count(&self) -> String {
        i18n::fill_count(
            self.lang,
            "ingredients.results.count",
            self.total as i64,
            &[],
        )
    }

    fn position(&self) -> String {
        let args = [
            ("Page", &*self.page.to_string()),
            ("Pages", &self.pages.to_string()),
        ];
        i18n::fill(self.lang, "ingredients.pagination.page", &args)
    }

    fn num(&self, v: &f64) -> String {
        self.lang.num(*v)
    }

    fn dec(&self, v: &f64) -> String {
        self.lang.dec(*v, 1)
    }

    /// The line under the name: where it comes from, its category, its brand.
    fn detail(&self, row: &Row) -> String {
        let by = match row.author.as_str() {
            "" => String::new(),
            name => i18n::fill(self.lang, "ingredients.row.by", &[("Author", name)]),
        };
        let parts = if row.hit.id == 0 {
            ["OpenFoodFacts", &row.hit.brand, &row.hit.pack]
        } else {
            [&*row.category, &by, &row.hit.brand]
        };
        let parts = parts.into_iter().filter(|p| !p.is_empty());
        parts.collect::<Vec<_>>().join(" · ")
    }
}

#[derive(Template)]
#[template(path = "ingredients_list.html")]
struct List {
    f: Frame,
    found: Found,
    categories: Vec<Category>,
    allergens: Vec<(i64, String)>,
}

#[derive(Template)]
#[template(path = "ingredient_results.html")]
struct Results {
    f: Frame,
    found: Found,
}

/// `GET /ingredients`. A search that comes with the address looks in OpenFoodFacts at once.
pub(crate) async fn list(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let who = (visit.lang, owner(&app, &user));
    let look = visit.look(&app, &user, move |c, id| {
        let filter = Filter::of(&query);
        let text = (asked(&query).0, true);
        Ok((
            Found::load(c, id, who, text, filter, query.get("page"))?,
            categories::list(c, id)?,
            allergens(c, who.0)?,
        ))
    });
    let (found, categories, allergens) = look.await?;
    let page = List {
        f: visit.frame(&app).await,
        found,
        categories,
        allergens,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `GET /ingredients/search`: the results alone, while the user types.
pub(crate) async fn search(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let who = (visit.lang, owner(&app, &user));
    let look = visit.look(&app, &user, move |c, id| {
        let filter = Filter::of(&query);
        Found::load(c, id, who, asked(&query), filter, query.get("page"))
    });
    let found = look.await?;
    let f = visit.fragment(&app);
    Ok(visit.page(StatusCode::OK, &Results { f, found }))
}

// ---- the form --------------------------------------------------------------------------------------

/// What the form holds, as typed.
#[derive(Default)]
struct Form {
    main: IngredientForm,
    default_quantity: String,
    category: String,
    fiber: String,
    sugars: String,
    saturated_fat: String,
    sodium: String,
    allergens: HashSet<i64>,
}

/// The values of a form that is right.
struct Values {
    main: quick::Values,
    default_quantity: Option<f64>,
    micros: Micros,
}

impl Form {
    fn typed(sent: &Sent) -> Self {
        let get = |name| sent.get(name).trim().to_owned();
        let allergens = sent.fields().filter(|(name, _)| *name == "allergen_ids");
        Self {
            main: IngredientForm {
                barcode: String::new(),
                name: get("name"),
                brand: get("brand"),
                unit: get("unit"),
                kcal: get("kcal"),
                protein: get("protein"),
                carbs: get("carbs"),
                fat: get("fat"),
                unit_weight_g: get("unit_weight_g"),
            },
            default_quantity: get("default_quantity"),
            category: get("category_id"),
            fiber: get("fiber"),
            sugars: get("sugars"),
            saturated_fat: get("saturated_fat"),
            sodium: get("sodium"),
            allergens: allergens.filter_map(|(_, id)| id.parse().ok()).collect(),
        }
    }

    fn saved(i: &Ingredient, category: String, allergens: HashSet<i64>) -> Self {
        let text = |v: Option<f64>| v.map(|v| v.to_string()).unwrap_or_default();
        let per_100 = i.food.per_100;
        Self {
            main: IngredientForm {
                barcode: String::new(),
                name: i.food.name.clone(),
                brand: i.brand.clone().unwrap_or_default(),
                unit: i.food.unit.to_string(),
                kcal: per_100.kcal.to_string(),
                protein: per_100.protein.to_string(),
                carbs: per_100.carbs.to_string(),
                fat: per_100.fat.to_string(),
                unit_weight_g: text(i.food.unit_weight_g),
            },
            default_quantity: text(i.default_quantity),
            category,
            fiber: text(i.micros.fiber),
            sugars: text(i.micros.sugars),
            saturated_fat: text(i.micros.saturated_fat),
            sodium: text(i.micros.sodium),
            allergens,
        }
    }

    fn has_micros(&self) -> bool {
        let all = [&self.fiber, &self.sugars, &self.saturated_fat, &self.sodium];
        all.iter().any(|v| !v.is_empty())
    }

    /// The values, or the message that refuses them.
    fn check(&self, lang: Lang) -> Result<Values, String> {
        let main = quick::values(&self.main, lang)?;
        let optional = |field: &str, text: &str, max: f64| {
            let reason = match number::non_negative(text) {
                Err(NumberError::Empty) => return Ok(None),
                Ok(v) if v <= max => return Ok(Some(v)),
                Ok(_) => "ingredients.error.too_large",
                Err(NumberError::Negative) => "ingredients.error.negative",
                Err(NumberError::NotANumber) => "ingredients.error.not_a_number",
            };
            let field = i18n::t(lang, &format!("ingredients.form.{field}"));
            let args = [("Field", &*field), ("Reason", &i18n::t(lang, reason))];
            Err(i18n::fill(lang, "ingredients.error.optional", &args))
        };
        let micros = Micros {
            fiber: optional("fiber", &self.fiber, MAX_MACRO)?,
            sugars: optional("sugars", &self.sugars, MAX_MACRO)?,
            saturated_fat: optional("saturated_fat", &self.saturated_fat, MAX_MACRO)?,
            sodium: optional("sodium", &self.sodium, MAX_MACRO)?,
        };
        let usual = optional("default_quantity", &self.default_quantity, MAX_QUANTITY)?;
        Ok(Values {
            main,
            default_quantity: usual.filter(|q| *q > 0.0),
            micros,
        })
    }

    fn values<'a>(&'a self, v: &Values) -> ingredients::Values<'a> {
        let (unit, per_100, unit_weight_g): (Unit, _, _) = v.main;
        ingredients::Values {
            name: &self.main.name,
            brand: Some(self.main.brand.as_str()).filter(|b| !b.is_empty()),
            unit,
            per_100,
            unit_weight_g,
            default_quantity: v.default_quantity,
            micros: v.micros,
        }
    }

    fn allergens(&self) -> Vec<i64> {
        self.allergens.iter().copied().collect()
    }

    /// The category chosen, or none; `None` when it is not one of the user.
    fn category(&self, c: &Connection, user: UserId) -> Result<Option<Option<i64>>, Error> {
        if self.category.is_empty() {
            return Ok(Some(None));
        }
        let Ok(id) = self.category.parse() else {
            return Ok(None);
        };
        let own = categories::list(c, user)?.iter().any(|c| c.id == id);
        Ok(own.then_some(Some(id)))
    }
}

/// The form and what its fields offer.
struct Fields {
    form: Form,
    categories: Vec<Category>,
    allergens: Vec<(i64, String)>,
    read_only: bool,
}

#[derive(Template)]
#[template(path = "ingredient_new.html")]
struct New {
    f: Frame,
    fields: Fields,
    error: String,
}

#[derive(Template)]
#[template(path = "ingredient_edit.html")]
struct Edit {
    f: Frame,
    id: i64,
    fields: Fields,
    error: String,
    off: bool,
    /// Nothing changed since the import.
    aligned: bool,
    author: String,
    /// The ingredients its uses can move to.
    targets: Vec<(i64, String)>,
}

/// Fields may be missing from the form: saved without them, the ingredient would lose what they hold.
fn part_unread(visit: &Visit, sent: &Sent) -> Result<(), Response> {
    if sent.part_unread() {
        let why = "week.error.invalid_form";
        return Err(said(visit, StatusCode::BAD_REQUEST, why));
    }
    Ok(())
}

async fn new_page(app: &App, user: &User, visit: &Visit, form: Form, error: String) -> Answer {
    let lang = visit.lang;
    let look = visit.look(app, user, move |c, id| {
        Ok(Fields {
            form,
            categories: categories::list(c, id)?,
            allergens: allergens(c, lang)?,
            read_only: false,
        })
    });
    let fields = look.await?;
    let status = if error.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    let f = visit.frame(app).await;
    Ok(visit.page(status, &New { f, fields, error }))
}

/// `GET /ingredients/new`.
pub(crate) async fn new_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    new_page(&app, &user, &visit, Form::default(), String::new()).await
}

/// `POST /ingredients`.
pub(crate) async fn create(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let form = Form::typed(&sent);
    drop(sent); // as in `login`
    let values = match form.check(visit.lang) {
        Ok(values) => values,
        Err(why) => return new_page(&app, &user, &visit, form, why).await,
    };
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, row, id| {
        let Some(category) = form.category(tx, id)? else {
            let why = i18n::t(lang, "ingredients.error.category");
            return Ok(Some((form, why)));
        };
        match ingredients::create(tx, id, &form.values(&values), category, &form.allergens()) {
            Err(Error::TooMany(What::Ingredient)) => {
                return Ok(Some((form, quick::too_many_ingredients(lang))));
            }
            made => made?,
        };
        sessions::put(tx, row, "flash", "ingredients.flash.created")?;
        Ok(None)
    });
    if let Some((form, why)) = done.await? {
        return new_page(&app, &user, &visit, form, why).await;
    }
    Ok(see_other("/ingredients"))
}

/// The page of an ingredient, with what was typed and why it was refused, if it was.
async fn edit_page(
    app: &App,
    user: &User,
    visit: &Visit,
    ingredient: i64,
    refused: Option<(Form, String)>,
) -> Answer {
    let (lang, owner) = (visit.lang, owner(app, user));
    let (typed, error) = refused.map_or((None, String::new()), |(form, why)| (Some(form), why));
    let status = if typed.is_none() {
        StatusCode::OK
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    let look = visit.look(app, user, move |c, id| {
        let i = match ingredients::get(c, ingredient) {
            Err(Error::NotFound(What::Ingredient)) => return Ok(None),
            found => found?,
        };
        let read_only = !ingredients::can_edit(i.created_by, id, owner);
        // Of who may not change it only the category was read.
        let (whole, category) = match typed {
            Some(form) if read_only => (None, Some(form.category)),
            form => (form, None),
        };
        let first = whole.is_none() && category.is_none();
        let form = match whole {
            Some(form) => form,
            None => {
                let given = categories::of_ingredients(c, id, &[ingredient])?;
                let given = given.get(&ingredient).map(|c| c.id.to_string());
                let tags = categories::allergens_of(c, &[ingredient])?;
                let tags = tags.into_values().flatten().map(|a| a.id);
                Form::saved(&i, category.or(given).unwrap_or_default(), tags.collect())
            }
        };
        let mut targets = Vec::new();
        if first {
            for other in ingredients::list(c)? {
                if other.food.id != ingredient && other.food.unit == i.food.unit {
                    let brand = other.brand.filter(|b| !b.is_empty());
                    let brand = brand.map(|b| format!(" · {b}")).unwrap_or_default();
                    targets.push((other.food.id, other.food.name + &brand));
                }
            }
        }
        let author = if read_only {
            author(c, i.created_by)?
        } else {
            String::new()
        };
        let fields = Fields {
            form,
            categories: categories::list(c, id)?,
            allergens: allergens(c, lang)?,
            read_only,
        };
        let off = i.source == Source::OpenFoodFacts;
        Ok(Some((fields, off, i.off_aligned, author, targets)))
    });
    let Some((fields, off, aligned, author, targets)) = look.await? else {
        return Ok(not_found());
    };
    let page = Edit {
        f: visit.frame(app).await,
        id: ingredient,
        fields,
        error,
        off,
        aligned,
        author,
        targets,
    };
    Ok(visit.page(status, &page))
}

/// `GET /ingredients/{id}/edit`.
pub(crate) async fn edit_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ingredient: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Ok(Path(ingredient)) = ingredient else {
        return Ok(not_found());
    };
    edit_page(&app, &user, &visit, ingredient, None).await
}

/// `POST /ingredients/{id}`.
pub(crate) async fn save(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    ingredient: Result<Path<i64>, PathRejection>,
    sent: Sent,
) -> Answer {
    enum Done {
        Missing,
        Saved,
        Refused(Box<Form>, String),
    }
    let Ok(Path(ingredient)) = ingredient else {
        return Ok(not_found());
    };
    part_unread(&visit, &sent)?;
    let form = Form::typed(&sent);
    drop(sent); // as in `login`
    let (lang, owner) = (visit.lang, owner(&app, &user));
    let done = visit.act(&app, &user, move |tx, row, id| {
        let author = match ingredients::get(tx, ingredient) {
            Err(Error::NotFound(What::Ingredient)) => return Ok(Done::Missing),
            found => found?.created_by,
        };
        // The other fields of who may not change it do not count, right or wrong.
        let values = if ingredients::can_edit(author, id, owner) {
            match form.check(lang) {
                Ok(values) => Some(values),
                Err(why) => return Ok(Done::Refused(form.into(), why)),
            }
        } else {
            None
        };
        let Some(category) = form.category(tx, id)? else {
            let why = i18n::t(lang, "ingredients.error.category");
            return Ok(Done::Refused(form.into(), why));
        };
        let said = if let Some(values) = values {
            let values = form.values(&values);
            let allergens = form.allergens();
            ingredients::save(tx, id, owner, ingredient, &values, category, &allergens)?;
            "ingredients.flash.updated"
        } else {
            categories::assign(tx, id, ingredient, category)?;
            "ingredients.flash.category_saved"
        };
        sessions::put(tx, row, "flash", said)?;
        Ok(Done::Saved)
    });
    match done.await? {
        Done::Missing => Ok(not_found()),
        Done::Saved => Ok(see_other("/ingredients")),
        Done::Refused(form, why) => {
            edit_page(&app, &user, &visit, ingredient, Some((*form, why))).await
        }
    }
}

/// `POST /ingredients/{id}/move`: in the user's weeks, recipes and plan another one takes its place.
pub(crate) async fn move_uses(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    from: Result<Path<i64>, PathRejection>,
    sent: Sent,
) -> Answer {
    let Ok(Path(from)) = from else {
        return Ok(not_found());
    };
    let into: Option<i64> = sent.get("into").parse().ok();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, row, id| {
        let found = |ingredient| match ingredients::get(tx, ingredient) {
            Err(Error::NotFound(What::Ingredient)) => Ok(None),
            found => found.map(Some),
        };
        if found(from)?.is_none() {
            return Ok(false);
        }
        let to = into.map(found).transpose()?.flatten();
        let moved = match &to {
            Some(to) => ingredients::move_uses(tx, id, from, to.food.id),
            None => Err(Error::Invalid("ingredient")),
        };
        let said = match (moved, to) {
            (Ok(uses), Some(to)) => {
                let args = [("Count", &*uses.moved.to_string()), ("Name", &to.food.name)];
                let mut said = i18n::fill(lang, "ingredients.move.done", &args);
                if uses.skipped > 0 {
                    let left = [("Count", &*uses.skipped.to_string())];
                    said += " ";
                    said += &i18n::fill(lang, "ingredients.move.skipped", &left);
                }
                said
            }
            (Err(Error::Invalid(_)), _) => i18n::t(lang, "ingredients.move.invalid"),
            (Err(e), _) => return Err(e),
            (Ok(_), None) => unreachable!("nothing to move to"),
        };
        sessions::put(tx, row, "flash", &said)?;
        Ok(true)
    });
    Ok(if done.await? {
        see_other(&format!("/ingredients/{from}/edit"))
    } else {
        not_found()
    })
}

// ---- the categories --------------------------------------------------------------------------------

/// `POST /ingredients/categories`.
pub(crate) async fn create_category(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let name = sent.get("name").trim().to_owned();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let done = visit.act(&app, &user, move |tx, row, id| {
        let key = |key: &str| Ok(key.to_owned());
        let said = if name.is_empty() || name.chars().count() > MAX_CATEGORY {
            key("ingredients.flash.category_invalid")
        } else {
            match categories::create(tx, id, &name) {
                Ok(_) => key("ingredients.flash.category_created"),
                Err(Error::Taken(What::Category)) => key("ingredients.flash.category_exists"),
                Err(Error::TooMany(What::Category)) => {
                    let max = [("Max", &*categories::MAX.to_string())];
                    Ok(i18n::fill(
                        lang,
                        "ingredients.flash.category_too_many",
                        &max,
                    ))
                }
                Err(e) => Err(e),
            }
        };
        sessions::put(tx, row, "flash", &said?)
    });
    done.await?;
    Ok(see_other("/ingredients"))
}

/// `POST /ingredients/categories/{id}/delete`. Its ingredients stay, without a category.
pub(crate) async fn delete_category(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    category: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Ok(Path(category)) = category else {
        return Ok(not_found());
    };
    let done = visit.act(&app, &user, move |tx, row, id| {
        match categories::delete(tx, id, category) {
            Err(Error::NotFound(What::Category)) => return Ok(false),
            deleted => deleted?,
        }
        sessions::put(tx, row, "flash", "ingredients.flash.category_deleted")?;
        Ok(true)
    });
    Ok(if done.await? {
        see_other("/ingredients")
    } else {
        not_found()
    })
}
