//! What is searched for to put in a meal: the page and the dialog of the picker, its results, and
//! the dialog that replaces the ingredient of a row. The recipes use the last two for their rows.

use std::collections::HashSet;

use nutreek_domain::format;
use nutreek_domain::nutrition::{self, Macros, Unit};
use nutreek_domain::off::{barcode, thumb_url};
use nutreek_domain::replacement::{self, Candidate};
use nutreek_domain::text::lower;
use nutreek_store::categories::{self, Allergen};
use nutreek_store::ingredients::{self, Ingredient, Source};
use nutreek_store::off::Product;
use nutreek_store::stores::{self, Source as Shop};
use nutreek_store::weeks::IngredientRow;
use nutreek_store::{nutrition_plans, off as catalog, recipes};

use super::food::{import, import_failed};
use super::*;
use crate::auth::initial;

const SUGGESTIONS: usize = 8;
/// Where a food goes in the nutrition plan.
const PLAN_ITEMS: &str = "/nutrizionista/items";

/// A row of a search: an ingredient, or a product of OpenFoodFacts that is not one yet.
pub(in crate::auth) struct Hit {
    /// 0 for a product.
    pub id: i64,
    pub barcode: String,
    pub name: String,
    pub brand: String,
    /// Who made the ingredient.
    pub author: Option<i64>,
    /// The size of the pack of a product.
    pub pack: String,
    pub image: Option<String>,
    pub allergens: Vec<String>,
    pub per_100: Macros,
    unit: Unit,
    /// The weight of one piece, 0 when unknown.
    piece: f64,
    /// The serving of OpenFoodFacts, 0 when unknown.
    serving: f64,
    /// The quantity proposed, 0 for none, and whether it counts pieces.
    proposed: f64,
    pieces: bool,
}

impl Hit {
    pub fn of(i: Ingredient) -> Self {
        let off = i.source == Source::OpenFoodFacts;
        let piece = i.food.unit_weight_g.unwrap_or(0.0);
        let usual = i.default_quantity.unwrap_or(0.0);
        let serving = if off { usual } else { 0.0 };
        // Only real data is proposed: the serving of OpenFoodFacts, else what was set by hand,
        // else one piece when it weighs something.
        let proposed = if off {
            serving
        } else if usual > 0.0 {
            usual
        } else if piece > 0.0 {
            1.0
        } else {
            0.0
        };
        Self {
            id: i.food.id,
            barcode: String::new(),
            per_100: i.food.per_100,
            unit: i.food.unit,
            name: i.food.name,
            brand: i.brand.unwrap_or_default(),
            author: i.created_by,
            pack: String::new(),
            image: None,
            allergens: Vec::new(),
            piece,
            serving,
            proposed,
            pieces: !off && piece > 0.0 && proposed <= 10.0,
        }
    }

    fn product(p: Product) -> Self {
        let serving = p.serving_g.unwrap_or(0.0);
        Self {
            id: 0,
            image: thumb_url(&p.image_url),
            pack: p.quantity.trim().to_owned(),
            barcode: p.barcode,
            name: p.name,
            brand: p.brand,
            author: None,
            allergens: Vec::new(),
            per_100: p.per_100,
            unit: Unit::Gram,
            piece: p.unit_weight_g.unwrap_or(0.0),
            serving,
            proposed: serving,
            pieces: false,
        }
    }

    /// What `grams` of it hold.
    fn food(&self) -> nutrition::Ingredient {
        nutrition::Ingredient {
            id: self.id,
            name: self.name.clone(),
            unit: self.unit,
            per_100: self.per_100,
            unit_weight_g: None,
        }
    }
}

pub(in crate::auth) fn allergen_name(lang: Lang, a: &Allergen) -> String {
    if a.code.is_empty() {
        return a.name.clone();
    }
    i18n::t_or(lang, &format!("reference.allergen.{}", a.code), &a.name)
}

/// The allergens of the ingredients among `hits`, in the language of the page.
pub(in crate::auth) fn tag(c: &Connection, lang: Lang, hits: &mut [Hit]) -> Result<(), Error> {
    let ids: Vec<_> = hits.iter().map(|h| h.id).filter(|id| *id != 0).collect();
    let found = categories::allergens_of(c, &ids)?;
    for hit in hits {
        for a in found.get(&hit.id).into_iter().flatten() {
            hit.allergens.push(allergen_name(lang, a));
        }
    }
    Ok(())
}

/// Go's `searchPicker`: the ingredients, the ones used first with no text, and with `off` the
/// products of the local copy of OpenFoodFacts. No live lookup and no shops yet (DV-138).
pub(in crate::auth) fn search(
    c: &Connection,
    user: UserId,
    lang: Lang,
    q: &str,
    off: bool,
) -> Result<Vec<Hit>, Error> {
    search_in(c, user, lang, q, off, None)
}

/// The same, a text being searched for among the ingredients of `only` when it is given.
pub(in crate::auth) fn search_in(
    c: &Connection,
    user: UserId,
    lang: Lang,
    q: &str,
    off: bool,
    only: Option<&[i64]>,
) -> Result<Vec<Hit>, Error> {
    // A barcode finds one thing at most.
    if let Some(code) = barcode(q) {
        let mut hits = match ingredients::by_barcode(c, &code) {
            Err(Error::NotFound(What::Ingredient)) => catalog::by_barcode(c, &code)?
                .filter(|p| p.is_complete)
                .map(Hit::product)
                .into_iter()
                .collect(),
            found => vec![Hit::of(found?)],
        };
        tag(c, lang, &mut hits)?;
        return Ok(hits);
    }
    let limit = if q.is_empty() { 50 } else { 20 };
    let local = ingredients::search_in(c, user, q, limit, only)?;
    let shown: HashSet<String> = local.iter().filter_map(|i| i.barcode.clone()).collect();
    let mut hits: Vec<_> = local.into_iter().map(Hit::of).collect();
    let mut products = Vec::new();
    let asked = |s: &Shop| matches!(s, Shop::OpenFoodFacts { enabled: true });
    if off && !q.is_empty() && stores::sources(c, user)?.iter().any(asked) {
        let found = catalog::search(c, q, 20)?;
        let codes: Vec<_> = found.iter().map(|p| p.barcode.clone()).collect();
        let have = ingredients::known_barcodes(c, &codes)?;
        for p in found {
            if shown.contains(&p.barcode) {
                continue;
            }
            // A product that is an ingredient already is shown as that one.
            if have.contains(&p.barcode) {
                hits.push(Hit::of(ingredients::by_barcode(c, &p.barcode)?));
                continue;
            }
            products.push(Hit::product(p));
        }
    }
    tag(c, lang, &mut hits)?;
    hits.append(&mut products);
    Ok(hits)
}

/// `q` as typed, and whether OpenFoodFacts is asked too.
pub(in crate::auth) fn asked(query: &Query) -> (String, bool) {
    let q = query.get("q").trim().to_owned();
    (q, matches!(query.get("off"), "1" | "true"))
}

/// Go's `urlquery`.
pub(in crate::auth) fn query_escape(text: &str) -> String {
    let escaped: String = form_urlencoded::byte_serialize(text.as_bytes()).collect();
    // The two that the rules of a form and Go's tell apart.
    escaped.replace("%7E", "~").replace('*', "%2A")
}

/// What the picker's page and dialog say.
struct Body {
    meal: i64,
    meal_name: String,
    date: Date,
    cheat: bool,
    in_dialog: bool,
}

impl Body {
    fn week_start(&self) -> Date {
        monday_of(self.date)
    }

    /// The fixed part of the query of the results.
    fn extra(&self) -> String {
        let kind = if self.cheat {
            "&as=cheat".to_owned()
        } else {
            format!("&meal_name={}", query_escape(&self.meal_name))
        };
        let dialog = if self.in_dialog { "&dialog=1" } else { "" };
        format!("start={}{kind}{dialog}", self.week_start())
    }

    fn title(&self, lang: Lang) -> String {
        let key = if self.cheat {
            "picker.title_cheat"
        } else {
            "picker.title_add"
        };
        i18n::fill(lang, key, &[("Meal", &self.meal_name)])
    }

    /// "Martedì 13 ottobre".
    fn date_text(&self, lang: Lang) -> String {
        let weekday = date::weekday(lang, self.date);
        let month = date::month(lang, self.date);
        format!("{weekday} {} {month}", self.date.day())
    }
}

#[derive(Template)]
#[template(path = "meal_item_new.html")]
struct PickerPage {
    f: Frame,
    body: Body,
}

#[derive(Template)]
#[template(path = "meal_picker_dialog.html")]
struct PickerDialog {
    f: Frame,
    body: Body,
}

/// `GET /meals/{mealID}/items/new`: the dialog over the week, a page without scripts.
pub(crate) async fn new_item(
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
    let found = visit.look(&app, &user, move |c, id| match weeks::meal(c, id, meal) {
        Err(Error::NotFound(What::Meal)) => Ok(None),
        found => found.map(Some),
    });
    let Some((meal_name, date)) = found.await? else {
        return Ok(not_found());
    };
    let query = Query::of(&query.unwrap_or_default());
    let body = Body {
        meal,
        meal_name,
        date,
        cheat: query.get("cheat") == "1",
        in_dialog: header(&headers, "hx-request") == b"true",
    };
    Ok(if body.in_dialog {
        let f = visit.fragment(&app);
        visit.page(StatusCode::OK, &PickerDialog { f, body })
    } else {
        let f = visit.frame(&app).await;
        visit.page(StatusCode::OK, &PickerPage { f, body })
    })
}

/// A person of the household in the form of a row.
struct Eater {
    id: i64,
    name: String,
    color: usize,
}

#[derive(Template)]
#[template(path = "picker_results.html")]
pub(in crate::auth) struct Results {
    f: Frame,
    /// Where the form of a row posts.
    action: String,
    /// The rows go in a recipe, on its page.
    in_recipe: bool,
    /// The variation of the nutrition plan the rows go in, 0 for none.
    variation: i64,
    cheat: bool,
    in_dialog: bool,
    query: String,
    /// The barcode searched for, when the text is one.
    code: Option<String>,
    searched_off: bool,
    /// What the nutrition plan has for a meal of this name.
    suggested: Vec<Hit>,
    hits: Vec<Hit>,
    people: Vec<Eater>,
}

#[derive(Template)]
#[template(path = "recipe_picker_results.html")]
pub(in crate::auth) struct Recipes {
    f: Frame,
    /// Where the form of a row posts.
    action: String,
    /// As in [`Results`].
    variation: i64,
    cheat: bool,
    in_dialog: bool,
    query: String,
    recipes: Vec<Found>,
}

/// The id, name, servings, whether it is public and the kcal of a serving.
type Found = (i64, String, i64, bool, f64);

/// What was searched for, and the recipes that the user can add with it in their name.
pub(in crate::auth) struct FoundRecipes(String, Vec<Found>);

pub(in crate::auth) fn found_recipes(
    c: &Connection,
    user: UserId,
    q: String,
) -> Result<FoundRecipes, Error> {
    let kcal = recipes::per_serving(c, user)?;
    let wanted = lower(&q);
    let all = recipes::list(c, user)?.into_iter();
    let found = all.filter(|r| lower(&r.name).contains(&wanted)).map(|r| {
        let kcal = kcal.get(&r.id).map_or(0.0, |m| m.kcal);
        (r.id, r.name, r.servings, r.is_public, kcal)
    });
    Ok(FoundRecipes(q, found.collect()))
}

impl FoundRecipes {
    /// Those for a variation of the nutrition plan.
    pub fn of_plan(self, f: Frame, variation: i64) -> Recipes {
        Recipes {
            f,
            action: PLAN_ITEMS.to_owned(),
            variation,
            cheat: false,
            in_dialog: false,
            query: self.0,
            recipes: self.1,
        }
    }
}

/// The ingredients the nutrition plan has for `meal_name` that match `q`, taken out of `hits`.
fn suggestions(
    c: &Connection,
    user: UserId,
    lang: Lang,
    meal_name: &str,
    q: &str,
    hits: &mut Vec<Hit>,
) -> Result<Vec<Hit>, Error> {
    let q = lower(q);
    let mut out = Vec::new();
    for (food, _) in nutrition_plans::suggested(c, user, meal_name)? {
        // The whole ingredient, which Go does not read (DV-143).
        if lower(&food.name).contains(&q) {
            out.push(Hit::of(ingredients::get(c, food.id)?));
        }
    }
    hits.retain(|h| h.id == 0 || out.iter().all(|s: &Hit| s.id != h.id));
    tag(c, lang, &mut out)?;
    Ok(out)
}

/// `GET /meals/{mealID}/picker`.
pub(crate) async fn results(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    meal: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(meal)) = meal else {
        return Ok(not_found());
    };
    let query = Query::of(&query.unwrap_or_default());
    let kind = match query.get("kind") {
        "" => "ingredient",
        kind => kind,
    }
    .to_owned();
    let cheat = query.get("as") == "cheat";
    let in_dialog = query.get("dialog") == "1";
    let (q, off) = asked(&query);
    let week_start = query.monday();
    let meal_name = query.get("meal_name").trim().to_owned();
    let lang = visit.lang;
    let f = visit.fragment(&app);
    // Go answers for a meal of anybody (DV-144).
    let own = visit.look(&app, &user, move |c, id| match weeks::meal(c, id, meal) {
        Err(Error::NotFound(What::Meal)) => Ok(false),
        found => found.map(|_| true),
    });
    if !own.await? {
        let why = "week.error.meal_not_found";
        return Ok(said(&visit, StatusCode::NOT_FOUND, why));
    }
    match kind.as_str() {
        "ingredient" => {
            let found = visit.look(&app, &user, move |c, id| {
                let mut hits = search(c, id, lang, &q, off)?;
                let suggested = if meal_name.is_empty() || cheat {
                    Vec::new()
                } else {
                    suggestions(c, id, lang, &meal_name, &q, &mut hits)?
                };
                // What was eaten instead counts by the ratio: the rows are not theirs.
                let people = if cheat || weeks::has_cheats(c, id, meal)? {
                    Vec::new()
                } else {
                    household::list(c, id)?
                };
                Ok((q, hits, suggested, people))
            });
            let (q, hits, suggested, people) = found.await?;
            let people = people.into_iter().enumerate().map(|(i, p)| Eater {
                id: p.id,
                name: p.name,
                color: i + 1,
            });
            let page = Results {
                f,
                action: action(meal, week_start, cheat),
                in_recipe: false,
                variation: 0,
                cheat,
                in_dialog,
                code: barcode(&q),
                query: q,
                searched_off: off,
                suggested,
                hits,
                people: people.collect(),
            };
            Ok(visit.page(StatusCode::OK, &page))
        }
        "recipe" => {
            let found = visit.look(&app, &user, move |c, id| found_recipes(c, id, q));
            let FoundRecipes(query, recipes) = found.await?;
            let page = Recipes {
                f,
                action: action(meal, week_start, cheat),
                variation: 0,
                cheat,
                in_dialog,
                query,
                recipes,
            };
            Ok(visit.page(StatusCode::OK, &page))
        }
        _ => {
            let why = "week.error.invalid_kind";
            Ok(said(&visit, StatusCode::BAD_REQUEST, why))
        }
    }
}

impl PickerPage {
    fn title(&self) -> String {
        self.body.title(self.f.lang)
    }

    fn date_text(&self) -> String {
        self.body.date_text(self.f.lang)
    }
}

impl PickerDialog {
    fn title(&self) -> String {
        self.body.title(self.f.lang)
    }

    fn date_text(&self) -> String {
        self.body.date_text(self.f.lang)
    }
}

/// The P / C / F line of a row, on hover.
fn macros_title(lang: Lang, m: &Macros) -> String {
    let [protein, carbs, fat] = [m.protein, m.carbs, m.fat].map(|v| lang.dec(v, 1));
    let args = [("Protein", &*protein), ("Carbs", &*carbs), ("Fat", &*fat)];
    i18n::fill(lang, "week.macros_summary", &args)
}

impl Results {
    /// What was found for a recipe, whose form of a row posts to `action`.
    pub fn of_recipe(f: Frame, action: String, query: String, off: bool, hits: Vec<Hit>) -> Self {
        Self {
            f,
            action,
            in_recipe: true,
            variation: 0,
            cheat: false,
            in_dialog: false,
            code: barcode(&query),
            query,
            searched_off: off,
            suggested: Vec::new(),
            hits,
            people: Vec::new(),
        }
    }

    /// What was found for a variation of the nutrition plan.
    pub fn of_plan(f: Frame, variation: i64, query: String, off: bool, hits: Vec<Hit>) -> Self {
        Self {
            in_recipe: false,
            variation,
            ..Self::of_recipe(f, PLAN_ITEMS.to_owned(), query, off, hits)
        }
    }

    /// Some of what was found are ingredients, some products.
    fn has(&self, products: bool) -> bool {
        self.hits.iter().any(|h| (h.id == 0) == products)
    }

    fn initial(&self, name: &str) -> String {
        initial(name)
    }

    fn num(&self, v: &f64) -> String {
        self.f.lang.num(*v)
    }

    fn dec(&self, v: &f64, digits: usize) -> String {
        self.f.lang.dec(*v, digits)
    }

    fn macros_title(&self, m: &Macros) -> String {
        macros_title(self.f.lang, m)
    }

    fn serving(&self, hit: &Hit) -> String {
        let args = [
            ("Serving", &*self.num(&hit.serving)),
            ("Unit", &hit.unit.to_string()),
        ];
        i18n::fill(self.f.lang, "picker.serving", &args)
    }

    fn piece_weight(&self, hit: &Hit) -> String {
        let args = [
            ("Weight", &*self.num(&hit.piece)),
            ("Unit", &hit.unit.to_string()),
        ];
        i18n::fill(self.f.lang, "picker.piece_weight", &args)
    }
}

fn action(meal: i64, week_start: Date, cheat: bool) -> String {
    let cheat = if cheat { "cheat/" } else { "" };
    format!("/meals/{meal}/{cheat}items?start={week_start}")
}

impl Recipes {
    fn num(&self, v: &f64) -> String {
        self.f.lang.num(*v)
    }

    fn servings(&self, count: &i64) -> String {
        i18n::fill_count(self.f.lang, "picker.servings", *count, &[])
    }
}

/// The row being replaced: what it holds, the weight it keeps and its macros now.
pub(in crate::auth) struct Target {
    ingredient: Ingredient,
    quantity: f64,
    unit: Unit,
    macros: Macros,
}

impl Target {
    /// The row that holds `quantity` of `ingredient`, in `unit`.
    pub fn of(ingredient: Ingredient, quantity: f64, unit: &str) -> Self {
        let old = Some(&ingredient.food);
        let (quantity, unit) = replacement::quantity(quantity, unit, old);
        Self {
            macros: ingredient.food.macros(quantity),
            ingredient,
            quantity,
            unit,
        }
    }
}

/// `None` when the row is not an ingredient in a meal of the user.
fn target(
    c: &Connection,
    user: UserId,
    item: i64,
) -> Result<Option<(IngredientRow, Target)>, Error> {
    let row = match weeks::ingredient_row(c, user, item) {
        Err(Error::NotFound(What::Item)) => return Ok(None),
        row => row?,
    };
    let ingredient = ingredients::get(c, row.ingredient_id)?;
    let target = Target::of(ingredient, row.quantity, &row.unit);
    Ok(Some((row, target)))
}

#[derive(Template)]
#[template(path = "replace.html")]
pub(in crate::auth) struct ReplaceDialog {
    f: Frame,
    /// Where the choices come from, and what goes with their query.
    results: String,
    extra: String,
    /// Where the form posts.
    action: String,
    /// Over the week: the answer takes the card of the day.
    in_week: bool,
    /// "in Breakfast", or the name of the recipe.
    context: String,
    name: String,
    brand: String,
    quantity: f64,
    unit: Unit,
    macros: Macros,
}

impl ReplaceDialog {
    /// `at` is where the form of the row posts, `start` the week it is in, if it is in one.
    pub fn of(f: Frame, target: Target, context: String, at: &str, start: Option<Date>) -> Self {
        let extra = start.map(|day| format!("start={day}")).unwrap_or_default();
        Self {
            f,
            results: format!("{at}/results"),
            action: match start {
                Some(_) => format!("{at}?{extra}"),
                None => at.to_owned(),
            },
            extra,
            in_week: start.is_some(),
            context,
            name: target.ingredient.food.name,
            brand: target.ingredient.brand.unwrap_or_default(),
            quantity: target.quantity,
            unit: target.unit,
            macros: target.macros,
        }
    }

    fn num(&self, v: &f64) -> String {
        self.f.lang.num(*v)
    }

    fn dec(&self, v: &f64, digits: usize) -> String {
        self.f.lang.dec(*v, digits)
    }

    fn macros_title(&self, m: &Macros) -> String {
        macros_title(self.f.lang, m)
    }

    fn keeps(&self) -> String {
        let args = [
            ("Qty", &*self.dec(&self.quantity, 2)),
            ("Unit", &self.unit.to_string()),
        ];
        i18n::fill(self.f.lang, "replace.keeps", &args)
    }
}

/// `GET /meal-items/{itemID}/replace`.
pub(crate) async fn replace_form(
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
    let monday = Query::of(&query.unwrap_or_default()).monday();
    if header(&headers, "hx-request") != b"true" {
        return Ok(see_other(&week_url(monday)));
    }
    let found = visit.look(&app, &user, move |c, id| target(c, id, item));
    let Some((row, target)) = found.await? else {
        let why = "week.error.item_not_found";
        return Ok(said(&visit, StatusCode::NOT_FOUND, why));
    };
    let context = i18n::fill(visit.lang, "replace.in_meal", &[("Meal", &row.meal_name)]);
    let (f, at) = (visit.fragment(&app), format!("/meal-items/{item}/replace"));
    let page = ReplaceDialog::of(f, target, context, &at, Some(monday));
    Ok(visit.page(StatusCode::OK, &page))
}

/// A suggestion or a result of the dialog.
pub(in crate::auth) struct Choice {
    /// "ing:<id>" or "off:<barcode>".
    value: String,
    name: String,
    /// The brand, and "same category" when it is.
    sub: String,
    macros: Macros,
    diff: Macros,
}

fn choice(target: &Target, hit: Hit, same: Option<String>) -> Choice {
    let macros = hit.food().macros(target.quantity);
    let parts = [Some(hit.brand).filter(|b| !b.is_empty()), same];
    Choice {
        value: match hit.id {
            0 => format!("off:{}", hit.barcode),
            id => format!("ing:{id}"),
        },
        name: hit.name,
        sub: parts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        macros,
        diff: macros.minus(target.macros),
    }
}

/// With no text the ingredients nearest to the row, else a search.
pub(in crate::auth) fn choices(
    c: &Connection,
    user: UserId,
    lang: Lang,
    target: &Target,
    q: &str,
    off: bool,
) -> Result<Vec<Choice>, Error> {
    let current = target.ingredient.food.id;
    if !q.is_empty() {
        let hits = search(c, user, lang, q, off)?.into_iter();
        let others = hits.filter(|h| h.id != current);
        return Ok(others.map(|h| choice(target, h, None)).collect());
    }
    let all = ingredients::list(c)?;
    let same = categories::same_category(c, user, current)?;
    let candidates = all.iter().map(|i| Candidate {
        ingredient: &i.food,
        same_category: same.contains(&i.food.id),
    });
    let ranked = replacement::rank(
        target.macros,
        target.quantity,
        current,
        candidates,
        SUGGESTIONS,
    );
    let mut out = Vec::new();
    for r in ranked {
        let id = r.candidate.ingredient.id;
        let Some(found) = all.iter().find(|i| i.food.id == id) else {
            continue;
        };
        let label = r.candidate.same_category;
        let label = label.then(|| i18n::t(lang, "replace.same_category"));
        out.push(choice(target, Hit::of(found.clone()), label));
    }
    Ok(out)
}

#[derive(Template)]
#[template(path = "replace_results.html")]
pub(in crate::auth) struct Choices {
    pub f: Frame,
    pub query: String,
    pub choices: Vec<Choice>,
}

impl Choices {
    fn num(&self, v: &f64) -> String {
        self.f.lang.num(*v)
    }

    fn delta(&self, v: &f64, digits: i32) -> String {
        self.f.lang.delta(*v, digits)
    }

    /// The colour of a difference; `good_up` when more of it is good.
    fn tone(&self, v: &f64, good_up: bool, digits: i32) -> &'static str {
        match format::delta_tone(*v, good_up, digits) {
            "good" => "text-accent",
            "bad" => "text-danger",
            _ => "text-muted",
        }
    }

    fn confirm(&self, name: &str) -> String {
        i18n::fill(self.f.lang, "replace.confirm_with", &[("Name", name)])
    }

    fn count(&self) -> String {
        let count = self.choices.len().to_string();
        i18n::fill(self.f.lang, "replace.count", &[("Count", &count)])
    }
}

/// `GET /meal-items/{itemID}/replace/results`.
pub(crate) async fn replace_results(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    item: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
) -> Answer {
    let Ok(Path(item)) = item else {
        return Ok(not_found());
    };
    let (q, off) = asked(&Query::of(&query.unwrap_or_default()));
    let lang = visit.lang;
    let found = visit.look(&app, &user, move |c, id| {
        let Some((_, target)) = target(c, id, item)? else {
            return Ok(None);
        };
        let choices = choices(c, id, lang, &target, &q, off)?;
        Ok(Some((q, choices)))
    });
    let Some((query, choices)) = found.await? else {
        let why = "week.error.item_not_found";
        return Ok(said(&visit, StatusCode::NOT_FOUND, why));
    };
    let page = Choices {
        f: visit.fragment(&app),
        query,
        choices,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// What the dialog's form chose: an ingredient, or a product to import.
enum Chosen<'a> {
    Ingredient(i64),
    Product(&'a str),
}

impl<'a> Chosen<'a> {
    fn read(text: &'a str) -> Option<Self> {
        match text.split_once(':')? {
            ("ing", id) => id.parse().ok().filter(|id| *id > 0).map(Self::Ingredient),
            ("off", code) if !code.trim().is_empty() => Some(Self::Product(code.trim())),
            _ => None,
        }
    }
}

/// The ingredient the dialog's form chose, imported when it was a product; `None` when it names
/// nothing, `Err` is the key of why the product could not be imported.
pub(in crate::auth) fn chosen(
    tx: &Write<'_>,
    user: UserId,
    choice: &str,
) -> Result<Result<Option<i64>, &'static str>, Error> {
    Ok(match Chosen::read(choice) {
        None => Ok(None),
        Some(Chosen::Ingredient(id)) => Ok(Some(id)),
        Some(Chosen::Product(code)) => import(tx, user, code)?.map(Some),
    })
}

/// `POST /meal-items/{itemID}/replace`: the row keeps its place and its weight.
pub(crate) async fn replace(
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
    let monday = Query::of(&query.unwrap_or_default()).monday();
    let lang = visit.lang;
    let choice = sent.get("choice").to_owned();
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, monday, move |tx, id| {
        let why = "week.error.item_not_found";
        let Some((row, target)) = target(tx, id, item)? else {
            return Ok(Done::Error(StatusCode::NOT_FOUND, why));
        };
        let unchosen = || Done::refused("week.flash.select_ingredient", None);
        let new = match chosen(tx, id, &choice)? {
            Ok(Some(new)) => new,
            Ok(None) => return Ok(unchosen()),
            Err(reason) => {
                let message = import_failed(lang, reason);
                return Ok(Done::Refused(message.into(), None));
            }
        };
        if new != target.ingredient.food.id {
            let unit = target.unit.to_string();
            match weeks::replace_ingredient(tx, id, item, new, target.quantity, &unit) {
                Err(Error::NotFound(What::Ingredient)) => return Ok(unchosen()),
                done => done?,
            }
        }
        Ok(Done::Day(row.day))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_meal_in_a_query_and_the_choice_of_a_replacement() {
        assert_eq!(
            query_escape("Caffè & tè ~*+"),
            "Caff%C3%A8+%26+t%C3%A8+~%2A%2B"
        );
        assert!(matches!(Chosen::read("ing:7"), Some(Chosen::Ingredient(7))));
        assert!(matches!(
            Chosen::read("off: 8 "),
            Some(Chosen::Product("8"))
        ));
        for wrong in ["", "ing:0", "ing:x", "off: ", "7", "store:1"] {
            assert!(Chosen::read(wrong).is_none(), "{wrong}");
        }
    }
}
