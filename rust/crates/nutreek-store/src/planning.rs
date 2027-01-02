//! What fills or empties a whole week. Each is one transaction, and one that is refused writes
//! nothing (OQ-60): every check comes before the first write.

use std::collections::HashMap;

use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::date::monday_of;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{Macros, PlanFood, PlanItem};
use nutreek_domain::planner::{self, Refusal};
use rusqlite::Connection;

use crate::nutrition_plans::{self, Food, Item, MealType};
use crate::weeks::{self, NewItem, NewMeal, Week};
use crate::{Error, FoodId, Result, Write, recipes, templates, users};

/// The macros per serving of the recipes a plan uses: those the user can see, then those that `owner`,
/// whose plan it is, can. A coach's private recipes count for the client, and the client's own (DV-48).
/// One that neither can see is absent, and counts for nothing.
fn per_serving(
    c: &Connection,
    user: UserId,
    owner: UserId,
    plan: &[MealType],
) -> Result<HashMap<i64, Macros>> {
    let variations = plan.iter().flat_map(|m| &m.variations);
    let mut out = HashMap::new();
    for item in variations.flat_map(|v| &v.items) {
        let Food::Recipe { id, .. } = item.food else {
            continue;
        };
        if out.contains_key(&id) {
            continue;
        }
        let found = match recipes::get(c, user, id) {
            Err(Error::NotFound(_)) => recipes::get(c, owner, id),
            found => found,
        };
        match found {
            Ok(full) => {
                out.insert(id, full.per_serving());
            }
            Err(Error::NotFound(_) | Error::Forbidden(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// What counts of a row of a plan.
pub fn plan_item(item: &Item) -> PlanItem {
    PlanItem {
        food: Some(match &item.food {
            Food::Recipe { id, .. } => PlanFood::Recipe(*id),
            Food::Ingredient { food, .. } => PlanFood::Ingredient(food.clone()),
        }),
        quantity: item.quantity,
        pieces: item.unit == "pz",
    }
}

fn new_item(item: &Item) -> NewItem {
    NewItem {
        food: match &item.food {
            Food::Recipe { id, .. } => FoodId::Recipe(*id),
            Food::Ingredient { food, .. } => FoodId::Ingredient(food.id),
        },
        quantity: item.quantity,
        unit: item.unit.clone(),
    }
}

/// Whether the week of `date` has no meals; it may not exist yet.
fn is_empty(c: &Connection, user: UserId, date: Date) -> Result<bool> {
    Ok(match weeks::find(c, user, date)? {
        Some(week) => weeks::count_meals(c, user, week.id)? == 0,
        None => true,
    })
}

/// The week of `date`, made when it is missing, with the meals of a template. `NotEmpty` when it has
/// some already.
pub(crate) fn from_template(
    tx: &Write<'_>,
    user: UserId,
    date: Date,
    template: i64,
) -> Result<Week> {
    if !is_empty(tx, user, date)? {
        return Err(Error::NotEmpty);
    }
    templates::own(tx, user, template)?;
    let week = weeks::open(tx, user, date)?;
    weeks::apply_template(tx, user, week.id, template)?;
    Ok(week)
}

/// Fills the empty week of `date` from the plan the user follows, to come near their targets.
/// `NoTarget`, `NotEmpty` or `NothingToPick` when it cannot.
pub fn generate(tx: &Write<'_>, user: UserId, date: Date) -> Result<Week> {
    let targets = users::get(tx, user)?.profile.targets;
    let target = Macros {
        kcal: targets.kcal.unwrap_or(0.0),
        protein: targets.protein.unwrap_or(0.0),
        carbs: targets.carbs.unwrap_or(0.0),
        fat: targets.fat.unwrap_or(0.0),
    };
    let source = nutrition_plans::effective(tx, user)?;
    let plan = match &source {
        Some(plan) => nutrition_plans::load(tx, user, plan.id)?,
        None => Vec::new(),
    };
    let choices: Vec<planner::MealType> = plan
        .iter()
        .map(|meal| {
            let variations = meal.variations.iter();
            let variations = variations.map(|v| (v.id, v.items.iter().map(plan_item).collect()));
            (meal.name.clone(), variations.collect())
        })
        .collect();
    let owner = source.and_then(|plan| UserId::new(plan.user_id));
    let picks = planner::generate_week(
        &choices,
        &per_serving(tx, user, owner.unwrap_or(user), &plan)?,
        target,
        is_empty(tx, user, date)?,
        monday_of(date),
    )
    .map_err(|refusal| match refusal {
        Refusal::NoTarget => Error::NoTarget,
        Refusal::WeekNotEmpty => Error::NotEmpty,
        Refusal::NothingToPick => Error::NothingToPick,
    })?;

    let variations = plan.iter().flat_map(|m| &m.variations);
    let items: HashMap<i64, &[Item]> = variations.map(|v| (v.id, &v.items[..])).collect();
    let mut places = [0; 7];
    let mut meals = Vec::with_capacity(picks.len());
    for pick in picks {
        let place = &mut places[pick.day];
        meals.push(NewMeal {
            day: pick.day as i64,
            name: pick.name,
            sort_order: *place,
            items: items[&pick.variation].iter().map(new_item).collect(),
        });
        *place += 1;
    }
    let week = weeks::open(tx, user, date)?;
    weeks::add_meals(tx, user, week.id, &meals)?;
    record_source(tx, user, week)
}

/// Records the plan the user follows as the one the week was made from.
fn record_source(tx: &Write<'_>, user: UserId, week: Week) -> Result<Week> {
    if let Some(plan) = nutrition_plans::effective(tx, user)? {
        weeks::set_source(tx, user, week.id, plan.id)?;
    }
    Ok(week)
}

/// Fills the empty week of `date` with the meals of a template.
pub fn apply_template(tx: &Write<'_>, user: UserId, date: Date, template: i64) -> Result<Week> {
    let week = from_template(tx, user, date, template)?;
    record_source(tx, user, week)
}

/// Fills the empty week of `date` with the one before; `Empty` when that has no meals.
pub fn copy_previous(tx: &Write<'_>, user: UserId, date: Date) -> Result<Week> {
    if !is_empty(tx, user, date)? {
        return Err(Error::NotEmpty);
    }
    let before = weeks::find(tx, user, monday_of(date).saturating_sub(7.days()))?;
    let before = before.ok_or(Error::Empty)?.id;
    if weeks::count_meals(tx, user, before)? == 0 {
        return Err(Error::Empty);
    }
    let week = weeks::open(tx, user, date)?;
    weeks::copy(tx, user, before, week.id)?;
    Ok(week)
}

/// Deletes every meal of the week of `date`.
pub fn reset(tx: &Write<'_>, user: UserId, date: Date) -> Result<()> {
    match weeks::find(tx, user, date)? {
        Some(week) => weeks::clear(tx, user, week.id),
        None => Ok(()),
    }
}
