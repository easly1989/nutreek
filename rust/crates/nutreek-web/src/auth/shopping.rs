//! The shopping list: its page, the state and the order of its rows, and the items added by hand
//! (specs/shopping.md). What follows from its rows is in `nutreek_domain::shopping`.

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::HeaderMap;
use axum::http::header::HeaderName;
use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::date::{self, monday_of, parse_day};
use nutreek_domain::number;
use nutreek_domain::nutrition::Unit;
use nutreek_domain::shopping::{self as rules, Row, RowKey};
use nutreek_domain::stores::{Measure, estimate};
use nutreek_domain::text::{lower, same_fold};
use nutreek_store::shopping::{
    self, Flag, Grouping, Have, List, ListFull, Quantity, RowId, UserItem,
};
use nutreek_store::shopping_plan::{self, MergeUndo};
use nutreek_store::{categories, household, stores};
use serde::{Deserialize, Serialize};

use super::account::Me;
use super::settings::Sent;
use super::week::{Query, header, said, today};
use super::*;
use crate::layers::not_found;

/// The past lists the copy sheet offers.
const PAST: u32 = 4;
const SUGGESTIONS: u32 = 6;
/// The rows one order names.
const MAX_ORDER: usize = 2000;
/// In the session: the notice about the prices is closed for this visit.
const NOTICE_CLOSED: &str = "prices_notice_closed";

// ---- what the page shows ---------------------------------------------------------------------------

/// A row of the list.
struct Line {
    row: Row,
    /// Of an ingredient.
    brand: Option<String>,
    /// The quantity of an item added by hand, as it is stored.
    text: String,
    /// The whole pieces to buy.
    pieces: Option<i64>,
    /// An item added by hand with the name of an ingredient of the list.
    duplicate: bool,
    shows_category: bool,
    movable: bool,
    similar: Option<Notice>,
    shares: Vec<Part>,
    price: Option<Price>,
}

impl Borrow<Row> for Line {
    fn borrow(&self) -> &Row {
        &self.row
    }
}

impl Line {
    fn by_hand(&self) -> bool {
        self.row.ingredient.is_none()
    }

    /// Where its forms go.
    fn path(&self) -> String {
        let kind = if self.by_hand() {
            "user-items"
        } else {
            "items"
        };
        format!("/shopping-list/{kind}/{}", self.row.id)
    }

    /// What tells its elements from those of the other rows.
    fn tag(&self) -> String {
        let kind = if self.by_hand() { 'u' } else { 'a' };
        format!("{kind}{}", self.row.id)
    }

    fn category(&self) -> &str {
        self.row.category.as_ref().map_or("", |c| &c.0)
    }

    /// The quantity of an item added by hand, unless it is in pieces.
    fn amount(&self) -> &str {
        if self.pieces.is_some() {
            ""
        } else {
            &self.text
        }
    }

    /// The quantity is free text, from before the units.
    fn is_text(&self) -> bool {
        self.by_hand() && self.row.quantity.is_none() && !self.text.is_empty()
    }

    /// What the editor opens on; 0 for no quantity.
    fn editor(&self) -> (f64, Measure) {
        let none = (0.0, Measure::Unit(Unit::Gram));
        self.row.editor().unwrap_or(none)
    }

    fn in_pieces(&self) -> bool {
        self.editor().1 == Measure::Pieces
    }

    fn unit(&self) -> Measure {
        self.row.quantity.map_or(Measure::Unit(Unit::Gram), |q| q.1)
    }

    fn piece_weight(&self) -> Option<f64> {
        self.row.ingredient.as_ref()?.piece_weight()
    }

    /// Those the editor offers.
    fn units(&self) -> Vec<Measure> {
        let (g, ml) = (Unit::Gram, Unit::Milliliter);
        if self.by_hand() {
            return vec![Measure::Unit(g), Measure::Unit(ml), Measure::Pieces];
        }
        let pieces = self.piece_weight().map(|_| Measure::Pieces);
        std::iter::once(self.unit()).chain(pieces).collect()
    }

    fn editor_path(&self) -> String {
        let action = if self.by_hand() { "edit" } else { "quantity" };
        format!("{}/{action}", self.path())
    }
}

/// Under a row that looks like another one.
struct Notice {
    pair: (RowKey, RowKey),
    other: String,
    quantities: (f64, f64),
    unit: Measure,
    options: Vec<MergeOption>,
}

struct MergeOption {
    keep: RowKey,
    drop: RowKey,
    /// The name kept, when the user has a choice.
    name: Option<String>,
    proposed: bool,
}

impl Notice {
    fn sum(&self) -> f64 {
        self.quantities.0 + self.quantities.1
    }

    fn new(similar: &rules::Similar, rows: &[&Row]) -> Self {
        let (a, b) = (rows[similar.rows.0], rows[similar.rows.1]);
        let option = |keep: &Row, drop: &Row, proposed| MergeOption {
            keep: keep.key,
            drop: drop.key,
            name: similar.has_choice.then(|| keep.name.clone()),
            proposed,
        };
        let first = similar.keep_first;
        let options = match (similar.has_choice, first) {
            (true, _) => vec![option(a, b, first), option(b, a, !first)],
            (false, true) => vec![option(a, b, true)],
            (false, false) => vec![option(b, a, true)],
        };
        Self {
            pair: (a.key, b.key),
            other: b.name.clone(),
            quantities: similar.quantities,
            unit: similar.unit,
            options,
        }
    }
}

/// What a person needs of a row.
struct Part {
    name: String,
    color: usize,
    quantity: f64,
    unit: Unit,
}

/// What a row costs in whole packages of its shop product.
struct Price {
    cents: i64,
    currency: String,
    packs: i64,
    pack: String,
    shop: String,
    available: bool,
}

/// The estimate of the whole list.
struct Estimate {
    cents: i64,
    currency: String,
    priced: usize,
    rows: usize,
    shops: String,
}

/// A list the copy sheet offers, with what this one has not.
struct Past {
    list: List,
    /// With whether it starts ticked.
    items: Vec<(UserItem, bool)>,
}

#[derive(Template)]
#[template(path = "shopping_list.html")]
struct Page {
    f: Frame,
    list: List,
    grouping: Grouping,
    /// Every row, in the order of the page.
    lines: Vec<Line>,
    /// The rows in the cart, those that count, and the percent.
    progress: (usize, usize, usize),
    estimate: Option<Estimate>,
    /// Says that the prices are indicative.
    notice: bool,
    past: Vec<Past>,
    /// The check before shopping takes the place of the list.
    check: bool,
    /// Two rows were just merged: a message offers to undo it.
    merged: bool,
}

/// The list alone, for the refresh of its page.
#[derive(Template)]
#[template(path = "shop_list.html")]
struct Refresh(Page);

impl std::ops::Deref for Refresh {
    type Target = Page;

    fn deref(&self) -> &Page {
        &self.0
    }
}

impl Page {
    fn counted(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|l| !l.row.ignored)
    }

    /// Those still to buy.
    fn rows(&self) -> Vec<&Line> {
        self.counted().filter(|l| !l.row.checked).collect()
    }

    /// The closed sections: those set aside and those in the cart.
    fn section(&self, skipped: bool) -> Vec<&Line> {
        let lines = self.lines.iter();
        lines
            .filter(|l| l.row.ignored == skipped && (skipped || l.row.checked))
            .collect()
    }

    fn groups(&self) -> Vec<(Option<&str>, Vec<&Line>)> {
        if self.grouping == Grouping::Category {
            rules::by_category(self.rows())
        } else {
            Vec::new()
        }
    }

    fn week(&self, after: i64) -> Date {
        self.list.monday.saturating_add((7 * after).days())
    }

    fn range(&self, list: &List) -> String {
        date::weeks_range(self.f.lang, list.monday, list.weeks)
    }

    /// `Frame::t` with two placeholders.
    fn fill2<A: fmt::Display, B: fmt::Display>(
        &self,
        key: &str,
        a: &(&str, A),
        b: &(&str, B),
    ) -> String {
        let args = [(a.0, &*a.1.to_string()), (b.0, &*b.1.to_string())];
        i18n::fill(self.f.lang, key, &args)
    }

    fn count(&self, key: &str, n: impl Borrow<usize>) -> String {
        i18n::fill_count(self.f.lang, key, *n.borrow() as i64, &[])
    }

    fn num(&self, v: impl Borrow<f64>) -> String {
        amount(self.f.lang, *v.borrow())
    }

    fn dec(&self, v: &f64) -> String {
        self.f.lang.dec(*v, 2)
    }

    fn money(&self, cents: &i64, currency: &str) -> String {
        self.f.lang.money(*cents, currency)
    }

    fn unit(&self, unit: &Measure) -> String {
        unit_name(&self.f, *unit)
    }

    fn grams(&self, line: &Line) -> String {
        let quantity = line.row.quantity;
        quantity.map_or_else(String::new, |(q, unit)| format!("{} {unit}", self.num(q)))
    }

    fn grouping_name(&self) -> &'static str {
        match self.grouping {
            Grouping::None => "none",
            Grouping::Category => "category",
            Grouping::Custom => "custom",
        }
    }

    /// The first names of a closed section.
    fn preview(&self, lines: &[&Line]) -> String {
        let names = lines.iter().take(3).map(|l| &*l.row.name);
        names.collect::<Vec<_>>().join(", ")
    }

    fn piece_hint(&self, weight: &f64, line: &Line) -> String {
        let weight = self.f.lang.dec(*weight, 2);
        let unit = ("Unit", line.unit());
        self.fill2("shopping.piece_hint", &("Weight", weight), &unit)
    }

    fn packs(&self, price: &Price) -> String {
        let packs = ("Packs", price.packs);
        self.fill2("shopping.prices.row", &packs, &("Pack", &price.pack))
    }

    /// Of an item of a past list.
    fn past_quantity(&self, item: &UserItem) -> String {
        match &item.quantity {
            Some((q, unit)) if *q != 0.0 => {
                format!("{} {}", self.num(q), self.unit(&rules::typed_unit(unit)))
            }
            _ => item.quantity_text.clone(),
        }
    }

    fn pieces(&self, n: &i64) -> String {
        self.f.t1("shopping.pieces", "Pieces", &n.to_string())
    }

    /// The quantity in one piece of text.
    fn quantity(&self, line: &Line) -> String {
        match line.pieces.map(|n| self.pieces(&n)) {
            Some(pieces) if line.by_hand() => pieces,
            Some(pieces) => format!("{pieces} ({})", self.grams(line)),
            None if line.by_hand() => line.text.clone(),
            None => self.grams(line),
        }
    }
}

/// As the list writes a quantity: with a decimal below 10.
fn amount(lang: Lang, v: f64) -> String {
    if v < 10.0 {
        lang.dec(v, 1)
    } else {
        lang.num(v)
    }
}

fn unit_name(f: &Frame, unit: Measure) -> String {
    match unit {
        Measure::Pieces => f.t("shopping.unit_pieces"),
        Measure::Unit(unit) => unit.to_string(),
    }
}

/// The key of a row for the rules.
fn key(key: shopping::RowKey) -> RowKey {
    match key {
        shopping::RowKey::Ingredient(id) => RowKey::Ingredient(id),
        shopping::RowKey::UserItem(id) => RowKey::Manual(id),
    }
}

/// How two texts are compared.
fn folded(text: &str) -> String {
    lower(text.trim())
}

/// The rows of a list, in their order, before what depends on the others.
fn lines(list: &ListFull, grouping: Grouping, categories: &Categories) -> Vec<Line> {
    let names: HashSet<_> = list
        .items
        .iter()
        .map(|i| folded(&i.ingredient.name))
        .collect();
    let line = |row: Row, brand, text: String, pieces, duplicate| Line {
        row,
        brand,
        text,
        pieces,
        duplicate,
        shows_category: false,
        movable: false,
        similar: None,
        shares: Vec::new(),
        price: None,
    };
    let items = list.items.iter().map(|i| {
        let row = Row {
            key: RowKey::Ingredient(i.ingredient.id),
            id: i.id,
            name: i.ingredient.name.clone(),
            quantity: Some((i.quantity, Measure::Unit(i.ingredient.unit))),
            ingredient: Some(i.ingredient.clone()),
            checked: i.checked,
            ignored: i.ignored,
            category: categories.get(&i.ingredient.id).cloned(),
        };
        let pieces = row.pieces().filter(|n| *n > 0);
        line(row, i.brand.clone(), String::new(), pieces, false)
    });
    let user_items = list.user_items.iter().map(|i| {
        let quantity = i.quantity.as_ref();
        let row = Row {
            key: RowKey::Manual(i.id),
            id: i.id,
            name: i.description.clone(),
            ingredient: None,
            quantity: quantity.and_then(|(q, unit)| Some((*q, Measure::parse(unit)?))),
            checked: i.checked,
            ignored: i.ignored,
            category: None,
        };
        let pieces = rules::manual_pieces(&i.quantity_text);
        let duplicate = names.contains(&folded(&i.description));
        line(row, None, i.quantity_text.clone(), pieces, duplicate)
    });
    let mut lines: Vec<_> = items.chain(user_items).collect();
    let placed = list.order.iter().map(|(k, place)| (key(*k), *place));
    let custom = grouping == Grouping::Custom;
    let placed: Option<HashMap<_, _>> = custom.then(|| placed.collect());
    rules::sort(&mut lines, placed.as_ref());

    // Next to rows that are all without one a category says nothing. The headings of the groups say
    // it for the rows still to buy.
    let named = lines.iter().any(|l| l.row.category.is_some());
    for l in &mut lines {
        let apart = l.row.checked || l.row.ignored;
        l.shows_category = named && (custom || apart && grouping == Grouping::Category);
        l.movable = custom && !apart;
    }
    lines
}

type Categories = HashMap<i64, (String, i64)>;

/// The notice under each row still to buy that looks like another one.
fn find_similar(lines: &mut [Line], list: &ListFull, usage: &HashMap<i64, i64>) {
    let apart = list.kept_apart.iter();
    let apart = apart.map(|(a, b)| RowKey::pair(key(*a), key(*b))).collect();
    let rows = lines.iter().map(|l| &l.row);
    let rows: Vec<_> = rows.filter(|r| !r.checked && !r.ignored).collect();
    let similar = rules::similar_rows(&rows, &apart, usage);
    let notices = similar.iter().map(|s| Notice::new(s, &rows));
    let mut notices: HashMap<_, _> = notices.map(|n| (n.pair.0, n)).collect();
    for line in lines {
        line.similar = notices.remove(&line.row.key);
    }
}

/// Who needs how much of each row, `people` being the owner and then the others with their ids.
fn share(lines: &mut [Line], people: &[(i64, String)], shares: &[shopping::Share]) {
    let mut by_row: HashMap<i64, BTreeMap<i64, f64>> = HashMap::new();
    for s in shares {
        let row = by_row.entry(s.ingredient).or_default();
        row.insert(s.person, s.quantity);
    }
    for line in lines {
        let (Some(i), Some((total, _))) = (&line.row.ingredient, line.row.quantity) else {
            continue;
        };
        let Some(shares) = by_row.get(&i.id).filter(|s| rules::shares_match(s, total)) else {
            continue;
        };
        let parts = people.iter().enumerate().filter_map(|(color, (id, name))| {
            let quantity = *shares.get(id).filter(|q| **q > 0.0)?;
            Some(Part {
                name: name.clone(),
                color,
                quantity,
                unit: i.unit,
            })
        });
        line.shares = parts.collect();
    }
}

fn set_prices(lines: &mut [Line], links: &HashMap<i64, stores::Link>) {
    for line in lines {
        let (Some(i), Some((total, _))) = (&line.row.ingredient, line.row.quantity) else {
            continue;
        };
        let Some(link) = links.get(&i.id) else {
            continue;
        };
        let p = &link.product;
        let measure = Measure::parse(&p.size_unit);
        let price = p.price_cents.zip(measure).and_then(|(cents, measure)| {
            let size = (p.size_quantity, measure);
            estimate(total, i.unit, i.unit_weight_g, size, cents)
        });
        line.price = price.map(|(cents, packs)| Price {
            cents,
            currency: p.currency.clone(),
            packs,
            pack: format!("{} {}", p.size_quantity, p.size_unit),
            shop: link.plugin_name.clone(),
            available: p.available,
        });
    }
}

fn estimate_all(lines: &[Line]) -> Option<Estimate> {
    let counted = lines.iter().filter(|l| !l.row.ignored && !l.by_hand());
    let prices = counted.clone().filter_map(|l| l.price.as_ref());
    let total = rules::price_total(prices.clone().map(|p| (p.cents, &*p.currency)));
    let (cents, currency, priced) = total?;
    let mut shops: Vec<&str> = Vec::new();
    for p in prices.filter(|p| p.currency == currency) {
        if !shops.contains(&&*p.shop) {
            shops.push(&p.shop);
        }
    }
    Some(Estimate {
        cents,
        currency: currency.to_owned(),
        priced,
        rows: counted.count(),
        shops: shops.join(", "),
    })
}

/// What the copy sheet offers: an item that is in more than one list is ticked in the latest.
fn past(lists: Vec<(List, Vec<UserItem>)>, have: &[UserItem]) -> Vec<Past> {
    let have: HashSet<_> = have.iter().map(|i| folded(&i.description)).collect();
    let mut seen = HashSet::new();
    let lists = lists.into_iter().map(|(list, items)| {
        let items = items.into_iter().filter_map(|i| {
            let text = folded(&i.description);
            if have.contains(&text) {
                return None;
            }
            let ticked = seen.insert(text) && !i.ignored;
            Some((i, ticked))
        });
        let items = items.collect();
        Past { list, items }
    });
    lists.filter(|p| !p.items.is_empty()).collect()
}

/// The page of the week of `monday`, whose frame has the name of the user.
fn read(
    tx: &Connection,
    user: UserId,
    f: Frame,
    list: ListFull,
    notice_closed: bool,
) -> Result<Page, Error> {
    let grouping = shopping::grouping(tx, user)?;
    let ids: Vec<_> = list.items.iter().map(|i| i.ingredient.id).collect();
    let categories = categories::of_ingredients(tx, user, &ids)?.into_iter();
    let categories = categories.map(|(id, c)| (id, (c.name, c.sort_order)));
    let mut lines = lines(&list, grouping, &categories.collect());
    find_similar(&mut lines, &list, &shopping::usage(tx, user, &ids)?);

    let others = household::list(tx, user)?;
    if !others.is_empty() {
        let owner = (0, f.name.clone());
        let people = others.into_iter().map(|p| (p.id, p.name));
        let people: Vec<_> = std::iter::once(owner).chain(people).collect();
        share(
            &mut lines,
            &people,
            &shopping::shares(tx, user, list.list.id)?,
        );
    }
    set_prices(&mut lines, &stores::links(tx, user, &ids)?);
    let estimate = estimate_all(&lines);
    let notice = estimate.is_some() && !notice_closed && !stores::prices_notice_hidden(tx, user)?;
    Ok(Page {
        f,
        list: list.list,
        grouping,
        progress: rules::progress(&lines),
        lines,
        estimate,
        notice,
        past: past(
            shopping::past_lists(tx, user, list.list.monday, PAST)?,
            &list.user_items,
        ),
        check: false,
        merged: false,
    })
}

// ---- the requests ----------------------------------------------------------------------------------

/// The list a request is about, and its address.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    monday: Date,
    weeks: i64,
}

impl Asked {
    /// A wrong week or number counts as none; the form has the last word.
    fn new(query: &Query, sent: Option<&Sent>) -> Self {
        let values = |name| [query.get(name), sent.map_or("", |s| s.get(name))];
        let day = |v: &str| parse_day(v.trim()).map(monday_of);
        // Before the year 0 a day is not stored in a form that is read back.
        let monday = values("week").into_iter().rev();
        let monday = monday.filter_map(day).find(|d| d.year() >= 0);
        let weeks = values("weeks").into_iter().rev();
        let weeks = weeks.filter_map(|v| v.trim().parse().ok());
        Self {
            monday: monday.unwrap_or_else(|| monday_of(today())),
            weeks: weeks.into_iter().find(|n| (1..=4).contains(n)).unwrap_or(1),
        }
    }

    fn of(query: Option<String>, sent: &Sent) -> Self {
        Self::new(&Query::of(&query.unwrap_or_default()), Some(sent))
    }
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { monday, weeks } = self;
        write!(f, "/shopping-list?week={monday}&weeks={weeks}")
    }
}

/// `GET /shopping-list`.
pub(crate) async fn show(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    // The page asks again for its list, which may cover other weeks by now.
    let refresh = !header(&headers, "x-shop-refresh").is_empty();
    let Asked { monday, weeks } = Asked::new(&query, None);
    let weeks = (!refresh && !query.get("weeks").is_empty()).then_some(weeks);
    let f = visit.fragment(&app);
    let opened = visit.act(&app, &user, move |tx, session, id| {
        let list = shopping_plan::show(tx, id, monday, weeks)?;
        // Once, and not in a refresh, which the page asks for by itself.
        let merged = !refresh
            && last_merge(tx, session, list.list.id)?.is_some()
            && sessions::take(tx, session, MERGE_NEW)?.is_some();
        let closed = sessions::peek(tx, session, NOTICE_CLOSED)?.is_some();
        Ok((list, merged, closed))
    });
    let (list, merged, closed) = opened.await?;
    // The writer is one for every user: the page, which takes a while on a long list, is read beside it.
    let page = visit.look(&app, &user, move |c, id| read(c, id, f, list, closed));
    let mut page = page.await?;
    page.merged = merged;
    page.check = query.get("check") == "1";
    if refresh {
        return Ok(visit.page(StatusCode::OK, &Refresh(page)));
    }
    page.f = visit.frame(&app).await;
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /shopping-list/generate`.
pub(crate) async fn generate(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    sent: Sent,
) -> Answer {
    let asked = Asked::of(query, &sent);
    drop(sent); // as in `login`
    let save = visit.act(&app, &user, move |tx, session, id| {
        let (list, _) = shopping::open(tx, id, asked.monday, Some(asked.weeks))?;
        shopping_plan::generate(tx, id, list.id)?;
        sessions::put(tx, session, "flash", "shopping.flash.regenerated")
    });
    save.await?;
    Ok(see_other(&asked.to_string()))
}

/// `POST /shopping-list/grouping`: of every list of the user.
pub(crate) async fn group(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    sent: Sent,
) -> Answer {
    let asked = Asked::of(query, &sent);
    let grouping = match sent.get("group") {
        "none" => Grouping::None,
        "category" => Grouping::Category,
        "custom" => Grouping::Custom,
        _ => {
            let status = StatusCode::BAD_REQUEST;
            return Ok(said(&visit, status, "shopping.group_invalid"));
        }
    };
    drop(sent); // as in `login`
    let save = visit.act(&app, &user, move |tx, _, id| {
        shopping::set_grouping(tx, id, grouping)
    });
    save.await?;
    Ok(see_other(&asked.to_string()))
}

/// `POST /shopping-list/prices-notice`: closes the notice for this visit, or for good.
pub(crate) async fn close_notice(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    sent: Sent,
) -> Answer {
    let asked = Asked::of(query, &sent);
    let forever = sent.get("forever") == "1";
    drop(sent); // as in `login`
    let save = visit.act(&app, &user, move |tx, session, id| {
        if forever {
            stores::hide_prices_notice(tx, id)
        } else {
            sessions::put(tx, session, NOTICE_CLOSED, "1")
        }
    });
    save.await?;
    Ok(see_other(&asked.to_string()))
}

/// `POST /shopping-list/{id}/order`: the rows as they were dragged. The page shows them already.
pub(crate) async fn order(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    sent: Sent,
) -> Answer {
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let ids = sent.get("ids");
    if ids.split(',').count() > MAX_ORDER || sent.part_unread() {
        let status = StatusCode::BAD_REQUEST;
        return Ok(said(&visit, status, "week.error.invalid_ids"));
    }
    let keys = ids.split(',').filter_map(shopping::RowKey::parse);
    let keys: Vec<_> = keys.collect();
    drop(sent); // as in `login`
    let save = visit.act(&app, &user, move |tx, _, id| {
        match shopping::save_order(tx, id, list, &keys) {
            Err(Error::NotFound(What::List)) => Ok(false),
            done => done.map(|()| true),
        }
    });
    Ok(if save.await? {
        StatusCode::NO_CONTENT.into_response()
    } else {
        not_found()
    })
}

/// What a form of the list says no with, as the key of a message.
type Refused = &'static str;

/// Runs `f`, and gives the answer when it does not do what was asked: it may refuse with the key of a
/// message, which the page at `again` then shows. `invalid` is the message for an `Error::Invalid`, after
/// which nothing of `f` stays. The queue of the page (`shop_queue.js`) has painted the change already,
/// and drops one that is refused.
async fn attempt(
    app: &App,
    user: &User,
    visit: &Visit,
    headers: &HeaderMap,
    again: String,
    invalid: Option<Refused>,
    f: impl FnOnce(&Write<'_>, &str, UserId) -> Result<Result<(), Refused>, Error> + Send + 'static,
) -> Result<Option<Response>, Response> {
    let queued = !header(headers, "x-shop-queue").is_empty();
    let done = visit.try_act(app, user, move |tx, session, id| {
        let done = f(tx, session, id)?;
        if let Err(why) = done
            && !queued
        {
            sessions::put(tx, session, "flash", why)?;
        }
        Ok(done)
    });
    let done = match (done.await, invalid) {
        (Err(Error::NotFound(What::List)), _) => return Ok(Some(not_found())),
        (Err(Error::NotFound(What::Item | What::UserItem)), _) => {
            let status = StatusCode::NOT_FOUND;
            return Ok(Some(said(visit, status, "shopping.item_not_found")));
        }
        (Err(Error::Invalid(_)), Some(why)) => {
            if !queued {
                let say = move |tx: &Write<'_>, session: &str, _| {
                    sessions::put(tx, session, "flash", why)
                };
                visit.act(app, user, say).await?;
            }
            Err(why)
        }
        (done, _) => visit.stood(app, done).await?,
    };
    Ok(match done {
        Ok(()) => None,
        Err(why) if queued => Some(text(StatusCode::BAD_REQUEST, why)),
        // A redirect would be followed inside the request, and only the list would be taken.
        Err(_) if header(headers, "hx-request") == b"true" => {
            let to = HeaderName::from_static("hx-redirect");
            Some((StatusCode::NO_CONTENT, [(to, again)]).into_response())
        }
        Err(_) => Some(see_other(&again)),
    })
}

/// Runs a change of a row, which `f` may refuse. The queue is told when it is done.
async fn change(
    app: &App,
    user: &User,
    visit: &Visit,
    headers: &HeaderMap,
    back: Asked,
    f: impl FnOnce(&Write<'_>, UserId) -> Result<Result<(), Refused>, Error> + Send + 'static,
) -> Answer {
    let back = back.to_string();
    let f = move |tx: &Write<'_>, _: &str, id| f(tx, id);
    let refused = attempt(app, user, visit, headers, back.clone(), None, f).await?;
    let queued = !header(headers, "x-shop-queue").is_empty();
    Ok(match refused {
        Some(refused) => refused,
        None if queued => StatusCode::NO_CONTENT.into_response(),
        None => see_other(&back),
    })
}

/// A field that is 1 or 0 sets the state, so that a request sent twice does no harm. Without it the
/// state flips, as from the form of a browser without scripts. `None` for anything else, also when
/// the field may be in what was not read.
fn flag(sent: &Sent, name: &str) -> Option<Flag> {
    match sent.get(name) {
        "1" => Some(Flag::Set(true)),
        "0" => Some(Flag::Set(false)),
        "" if !sent.part_unread() => Some(Flag::Toggle),
        _ => None,
    }
}

fn row_id(by_hand: bool, id: i64) -> RowId {
    if by_hand {
        RowId::UserItem(id)
    } else {
        RowId::Item(id)
    }
}

/// `POST /shopping-list/items/{id}/toggle`, and `user-items` for those added by hand.
pub(crate) async fn check<const BY_HAND: bool>(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    row: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(row)) = row else {
        return Ok(not_found());
    };
    let Some(flag) = flag(&sent, "checked") else {
        let message = "shopping: checked must be 0 or 1";
        return Ok(text(StatusCode::BAD_REQUEST, message));
    };
    let back = Asked::of(query, &sent);
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, back, move |tx, id| {
        shopping::check(tx, id, row_id(BY_HAND, row), flag).map(Ok)
    })
    .await
}

/// `POST /shopping-list/items/{id}/ignore`, and `user-items` for those added by hand.
pub(crate) async fn ignore<const BY_HAND: bool>(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    row: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(row)) = row else {
        return Ok(not_found());
    };
    let Some(flag) = flag(&sent, "ignored") else {
        let message = "ignored must be 0 or 1";
        return Ok(text(StatusCode::BAD_REQUEST, message));
    };
    let back = Asked::of(query, &sent);
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, back, move |tx, id| {
        shopping::ignore(tx, id, row_id(BY_HAND, row), flag).map(Ok)
    })
    .await
}

const BAD_QUANTITY: &str = "shopping.flash.quantity_invalid";

/// A quantity typed, 0 when the field is empty.
fn quantity(text: &str) -> Result<f64, &'static str> {
    if text.trim().is_empty() {
        return Ok(0.0);
    }
    let q = number::Quantity::parse(text).ok_or(BAD_QUANTITY)?;
    Ok(q.get())
}

fn description(text: &str) -> Result<String, &'static str> {
    if text.trim().is_empty() {
        return Err("shopping.flash.description_required");
    }
    let text = rules::typed_description(text);
    Ok(text
        .ok_or("shopping.flash.description_too_long")?
        .to_owned())
}

/// `POST /shopping-list/items/{id}/quantity`: corrects what the meals need.
pub(crate) async fn set_quantity(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    row: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(row)) = row else {
        return Ok(not_found());
    };
    let typed = quantity(sent.get("quantity"));
    let typed = typed.and_then(|q| if q > 0.0 { Ok(q) } else { Err(BAD_QUANTITY) });
    let unit = rules::typed_unit(sent.get("qty_unit")).to_string();
    let back = Asked::of(query, &sent);
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, back, move |tx, id| {
        let q = match typed {
            Ok(q) => q,
            Err(why) => return Ok(Err(why)),
        };
        match shopping::set_quantity(tx, id, row, q, &unit) {
            Err(Error::Invalid(_)) => Ok(Err(BAD_QUANTITY)),
            done => done.map(Ok),
        }
    })
    .await
}

/// The new text and quantity of an item added by hand. One from before the units has its quantity
/// as text.
fn edited(sent: &Sent) -> Result<(String, Result<f64, String>), &'static str> {
    let name = description(sent.get("description"))?;
    let quantity = match sent.find("quantity_text").map(str::trim) {
        Some(text) if text.chars().count() > 200 => {
            return Err("shopping.flash.description_too_long");
        }
        Some(text) => Err(text.to_owned()),
        None => Ok(quantity(sent.get("quantity"))?),
    };
    Ok((name, quantity))
}

/// `POST /shopping-list/user-items/{id}/edit`.
pub(crate) async fn edit(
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
    let edited = edited(&sent);
    let unit = rules::typed_unit(sent.get("qty_unit")).to_string();
    let back = Asked::of(query, &sent);
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, back, move |tx, id| {
        let (name, quantity) = match &edited {
            Ok(edited) => edited,
            Err(why) => return Ok(Err(*why)),
        };
        let quantity = match quantity {
            Ok(q) => Quantity::Number(*q, &unit),
            Err(text) => Quantity::Text(text),
        };
        shopping::update_item(tx, id, item, name, quantity).map(Ok)
    })
    .await
}

/// `POST /shopping-list/user-items/{id}/delete`.
pub(crate) async fn delete(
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
    let back = Asked::of(query, &sent);
    drop(sent); // as in `login`
    change(&app, &user, &visit, &headers, back, move |tx, id| {
        shopping::remove_item(tx, id, item).map(Ok)
    })
    .await
}

/// The ids the page gave the items its queue has added, by user, for a day: a request sent again,
/// because its answer came late, adds nothing. In memory: a restart between the two is not covered.
#[derive(Default)]
pub(crate) struct Added(Mutex<HashMap<(UserId, String), Instant>>);

impl Added {
    pub(super) const MAX: usize = 5000;
    const KEPT: Duration = Duration::from_secs(24 * 3600);

    pub(super) fn has(&self, user: UserId, id: &str, now: Instant) -> bool {
        let seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = seen.get(&(user, id.to_owned()));
        at.is_some_and(|at| now.duration_since(*at) < Self::KEPT)
    }

    pub(super) fn put(&self, user: UserId, id: String, now: Instant) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() >= Self::MAX {
            seen.retain(|_, at| now.duration_since(*at) < Self::KEPT);
        }
        if seen.len() >= Self::MAX {
            // Who fills the store loses their own ids, not the others theirs.
            let mut held: HashMap<UserId, usize> = HashMap::new();
            for (user, _) in seen.keys() {
                *held.entry(*user).or_default() += 1;
            }
            if let Some((most, _)) = held.into_iter().max_by_key(|(_, ids)| *ids) {
                seen.retain(|(user, _), _| *user != most);
            }
        }
        seen.insert((user, id), now);
    }

    fn forget(&self, user: UserId, id: String) {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.remove(&(user, id));
    }
}

/// `POST /shopping-list/{id}/user-items`.
pub(crate) async fn add(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let typed = quantity(sent.get("quantity"));
    let typed = typed.and_then(|q| Ok((q, description(sent.get("description"))?)));
    let unit = rules::typed_unit(sent.get("unit")).to_string();
    let cid = sent.get("cid").to_owned();
    if typed.is_ok() && cid.len() > 64 {
        return Ok(text(StatusCode::BAD_REQUEST, "cid too long"));
    }
    let back = Asked::of(query, &sent);
    drop(sent); // as in `login`
    let (site, sent_id) = (app.clone(), cid.clone());
    // An id sent again is of an item saved: a failure of the second send must leave it.
    let kept = Arc::new(AtomicBool::new(false));
    let keep = kept.clone();
    let done = change(&app, &user, &visit, &headers, back, move |tx, id| {
        let (q, name) = match typed {
            Ok(typed) => typed,
            Err(why) => return Ok(Err(why)),
        };
        // There is one writer at a time: the same id sent twice at once waits here for the first.
        if !sent_id.is_empty() && site.added.has(id, &sent_id, Instant::now()) {
            return Ok(Ok(()));
        }
        shopping::add_item(tx, id, list, &name, q, &unit)?;
        if !sent_id.is_empty() {
            site.added.put(id, sent_id, Instant::now());
            keep.store(true, Ordering::Relaxed);
        }
        Ok(Ok(()))
    });
    let done = done.await;
    // It may have been undone after it was remembered.
    if done.is_err()
        && kept.load(Ordering::Relaxed)
        && let Some(id) = UserId::new(user.id)
    {
        app.added.forget(id, cid);
    }
    done
}

/// An item added by hand before.
struct Suggested {
    /// The start of its text, when it is what was typed, and the rest.
    text: (String, String),
    description: String,
    quantity: Option<(f64, String)>,
    uses: i64,
}

#[derive(Template)]
#[template(path = "shop_suggest.html")]
struct Suggest {
    f: Frame,
    items: Vec<Suggested>,
}

impl Suggest {
    fn quantity(&self, (q, unit): &(f64, String)) -> String {
        let unit = unit_name(&self.f, rules::typed_unit(unit));
        format!("{} {unit}", amount(self.f.lang, *q))
    }

    fn uses(&self, n: &i64) -> String {
        i18n::fill_count(self.f.lang, "shopping.suggest_uses", *n, &[])
    }
}

/// `GET /shopping-list/suggest`: what was added by hand before, for what is being typed.
pub(crate) async fn suggest(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let typed = query.get("description").trim().to_owned();
    let length = typed.chars().count();
    let mut items = Vec::new();
    if (2..=200).contains(&length) {
        let find = typed.clone();
        let found = visit.look(&app, &user, move |c, id| {
            shopping::suggestions(c, id, &find, SUGGESTIONS)
        });
        let found = found.await?.into_iter().map(|s| {
            let head: String = s.description.chars().take(length).collect();
            let rest = s.description[head.len()..].to_owned();
            Suggested {
                text: if same_fold(&head, &typed) {
                    (head, rest)
                } else {
                    (String::new(), s.description.clone())
                },
                description: s.description,
                quantity: s.quantity.filter(|(q, _)| *q > 0.0),
                uses: s.uses,
            }
        });
        items = found.collect();
    }
    let f = visit.fragment(&app);
    Ok(visit.page(StatusCode::OK, &Suggest { f, items }))
}

// ---- the forms the queue does not send -------------------------------------------------------------

/// The rows one check before shopping answers about.
const MAX_CHECKED: usize = 500;
/// The items one copy takes.
const MAX_COPIED: usize = 100;
/// In the session: what the last merge changed ([`LastMerge`]), and that its message was not shown yet.
const MERGE: &str = "shop_merge";
const MERGE_NEW: &str = "shop_merge_new";
/// In seconds.
const UNDO_FOR: i64 = 3 * 60;

#[derive(Serialize, Deserialize)]
struct LastMerge {
    undo: MergeUndo,
    /// In Unix seconds.
    at: i64,
}

/// What the last merge changed, when it is of this list and can still be undone.
fn last_merge(tx: &Write<'_>, session: &str, list: i64) -> Result<Option<MergeUndo>, Error> {
    let kept = sessions::peek(tx, session, MERGE)?;
    let last = kept.and_then(|text| serde_json::from_str::<LastMerge>(&text).ok());
    let since = Timestamp::now().as_second() - UNDO_FOR;
    let last = last.filter(|m| m.undo.list == list && m.at >= since);
    Ok(last.map(|m| m.undo))
}

/// `POST /shopping-list/{id}/merge`: two rows that are the same product.
pub(crate) async fn merge(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    const INVALID: Refused = "shopping.flash.merge_invalid";
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let row = |name| shopping::RowKey::parse(sent.get(name));
    let rows = row("keep").zip(row("drop")).filter(|(k, d)| k != d);
    let back = Asked::of(query, &sent).to_string();
    drop(sent); // as in `login`
    let f = move |tx: &Write<'_>, session: &str, id| {
        let Some((keep, drop)) = rows else {
            return Ok(Err(INVALID));
        };
        let undo = shopping_plan::merge(tx, id, list, keep, drop)?;
        let at = Timestamp::now().as_second();
        let last = serde_json::to_string(&LastMerge { undo, at });
        let last = last.map_err(|_| Error::Invalid("merge"))?;
        sessions::put(tx, session, MERGE, &last)?;
        sessions::put(tx, session, MERGE_NEW, "1")?;
        Ok(Ok(()))
    };
    let again = back.clone();
    let refused = attempt(&app, &user, &visit, &headers, again, Some(INVALID), f).await?;
    Ok(refused.unwrap_or_else(|| see_other(&back)))
}

/// `POST /shopping-list/{id}/merge/undo`. What was kept of the merge goes in the transaction that puts
/// it back: of two requests only the first finds it (DV-50).
pub(crate) async fn undo_merge(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    const INVALID: Refused = "shopping.flash.undo_invalid";
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let back = Asked::of(query, &sent).to_string();
    drop(sent); // as in `login`
    let f = move |tx: &Write<'_>, session: &str, id| {
        let Some(undo) = last_merge(tx, session, list)? else {
            return Ok(Err(INVALID));
        };
        sessions::take(tx, session, MERGE)?;
        shopping_plan::undo_merge(tx, id, list, &undo).map(Ok)
    };
    let again = back.clone();
    let refused = attempt(&app, &user, &visit, &headers, again, Some(INVALID), f).await?;
    Ok(refused.unwrap_or_else(|| see_other(&back)))
}

/// `POST /shopping-list/{id}/similar/dismiss`: the two are not offered to be merged again.
pub(crate) async fn keep_apart(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let row = |name| shopping::RowKey::parse(sent.get(name));
    let Some((a, b)) = row("a").zip(row("b")) else {
        let status = StatusCode::BAD_REQUEST;
        return Ok(said(&visit, status, "week.error.invalid_ids"));
    };
    let back = Asked::of(query, &sent).to_string();
    drop(sent); // as in `login`
    let f = move |tx: &Write<'_>, _: &str, id| shopping::keep_apart(tx, id, list, a, b).map(Ok);
    let refused = attempt(&app, &user, &visit, &headers, back.clone(), None, f).await?;
    Ok(refused.unwrap_or_else(|| see_other(&back)))
}

/// `POST /shopping-list/{id}/copy`: items added by hand to other lists.
pub(crate) async fn copy(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let items = sent.fields().filter(|(name, _)| *name == "item");
    let items = items.filter_map(|(_, id)| id.parse().ok().filter(|id| *id > 0));
    let items: Vec<i64> = items.take(MAX_COPIED).collect();
    let back = Asked::of(query, &sent).to_string();
    drop(sent); // as in `login`
    let f = move |tx: &Write<'_>, _: &str, id| {
        if items.is_empty() {
            return Ok(Err("shopping.flash.copy_none"));
        }
        shopping::copy_items(tx, id, list, &items).map(|_| Ok(()))
    };
    let refused = attempt(&app, &user, &visit, &headers, back.clone(), None, f).await?;
    Ok(refused.unwrap_or_else(|| see_other(&back)))
}

/// What the check before shopping says of each row; `None` for a row or an answer there is not, and when
/// some were not read, which must not leave the others to be saved alone. A wrong quantity is 0, which
/// the list refuses unless it has no such row any more.
fn at_home(sent: &Sent) -> Option<Vec<(shopping::RowKey, Have)>> {
    if sent.part_unread() {
        return None;
    }
    let mut fields = HashMap::new();
    for (name, value) in sent.fields() {
        fields.entry(name).or_insert(value);
    }
    let get = |name: String| fields.get(&*name).copied().unwrap_or_default();
    let rows = sent.fields().filter(|(name, _)| *name == "row");
    let answers = rows.take(MAX_CHECKED).map(|(_, row)| {
        let have = match get(format!("st-{row}")) {
            "have" => Have::All,
            "need" => Have::Nothing,
            "some" => {
                let q = quantity(get(format!("have-{row}"))).unwrap_or(0.0);
                Have::Some(q, get(format!("unit-{row}")).to_owned())
            }
            _ => return None,
        };
        Some((shopping::RowKey::parse(row)?, have))
    });
    answers.collect()
}

/// `POST /shopping-list/{id}/precheck`: what the user has at home, before going shopping.
pub(crate) async fn precheck(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    const INVALID: Refused = "shopping.flash.precheck_invalid";
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let back = Asked::of(query, &sent).to_string();
    let again = format!("{back}&check=1");
    let answers = at_home(&sent);
    drop(sent); // as in `login`
    let f = move |tx: &Write<'_>, _: &str, id| {
        shopping::get(tx, id, list)?;
        let Some(answers) = &answers else {
            return Ok(Err(INVALID));
        };
        shopping::apply_at_home(tx, id, list, answers).map(Ok)
    };
    let refused = attempt(&app, &user, &visit, &headers, again, Some(INVALID), f).await?;
    Ok(refused.unwrap_or_else(|| see_other(&back)))
}

/// `POST /shopping-list/{id}/prices`. The shops cannot be asked yet (DV-168): it says so of each one
/// that has a product of the list.
pub(crate) async fn refresh_prices(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    list: Result<Path<i64>, PathRejection>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    sent: Sent,
) -> Answer {
    let Ok(Path(list)) = list else {
        return Ok(not_found());
    };
    let back = Asked::of(query, &sent).to_string();
    drop(sent); // as in `login`
    let lang = visit.lang;
    let f = move |tx: &Write<'_>, session: &str, id| {
        let rows = shopping::load(tx, id, list)?.items;
        let ids: Vec<_> = rows.iter().map(|i| i.ingredient.id).collect();
        let links = stores::links(tx, id, &ids)?;
        let linked: HashSet<_> = links.values().map(|l| l.plugin_id).collect();
        let shops = stores::list(tx, id)?.into_iter();
        let shops = shops.filter(|s| linked.contains(&s.id)).map(|s| s.name);
        let shops: Vec<_> = shops.collect();
        let message = if shops.is_empty() {
            i18n::fill(lang, "stores.prices.updated", &[("Count", "0")])
        } else {
            let names = shops.join(", ");
            i18n::fill(lang, "stores.prices.failed", &[("Names", &names)])
        };
        sessions::put(tx, session, "flash", &message)?;
        Ok(Ok(()))
    };
    let refused = attempt(&app, &user, &visit, &headers, back.clone(), None, f).await?;
    Ok(refused.unwrap_or_else(|| see_other(&back)))
}
