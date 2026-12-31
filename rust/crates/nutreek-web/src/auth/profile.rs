//! The profile of the user, and the setup of a new account, which asks for the same data in steps.
//!
//! Only the account of the session is read and changed: no field and no address names another.

use nutreek_domain::body::{Sex, activity_factor, bmi_category, protein_weight, tdee};
use nutreek_domain::profile::{self as rules, field};
use nutreek_store::onboarding;
use nutreek_store::templates::{self, Template as MealTemplate};

use super::account::Me;
use super::settings::Sent;
use super::week::{Query, said, today};
use super::*;

/// What the fields hold: what is saved, or what was typed.
#[derive(Default)]
struct Fields {
    weight_kg: String,
    height_cm: String,
    birth_year: String,
    sex: String,
    activity: String,
    water_ml: String,
    kcal: String,
    protein: String,
    carbs: String,
    fat: String,
}

impl Fields {
    fn saved(lang: Lang, user: &User) -> Self {
        let number = |v: Option<f64>| v.map(|v| field(lang, v)).unwrap_or_default();
        let whole = |v: Option<i64>| v.map(|v| v.to_string()).unwrap_or_default();
        let p = &user.profile;
        Self {
            weight_kg: number(p.weight_kg),
            height_cm: number(p.height_cm),
            birth_year: whole(p.birth_year),
            sex: p.sex.clone().unwrap_or_default(),
            activity: p.activity_level.clone().unwrap_or_default(),
            water_ml: whole(Some(user.water_target_ml).filter(|ml| *ml > 0)),
            kcal: number(p.targets.kcal),
            protein: number(p.targets.protein),
            carbs: number(p.targets.carbs),
            fat: number(p.targets.fat),
        }
    }

    fn typed(sent: &Sent) -> Self {
        let get = |name| sent.get(name).trim().to_owned();
        Self {
            weight_kg: get("weight_kg"),
            height_cm: get("height_cm"),
            birth_year: get("birth_year"),
            sex: get("sex"),
            activity: get("activity_level"),
            water_ml: get("water_target_ml"),
            kcal: get("target_kcal"),
            protein: get("target_protein"),
            carbs: get("target_carbs"),
            fat: get("target_fat"),
        }
    }

    fn form(&self) -> rules::Form<'_> {
        rules::Form {
            weight_kg: &self.weight_kg,
            height_cm: &self.height_cm,
            birth_year: &self.birth_year,
            sex: &self.sex,
            activity: &self.activity,
            water_ml: &self.water_ml,
            kcal: &self.kcal,
            protein: &self.protein,
            carbs: &self.carbs,
            fat: &self.fat,
        }
    }
}

/// As the page writes them.
struct Indices {
    bmi: String,
    category: String,
    bmr: String,
    /// Empty without an activity level.
    tdee: String,
}

impl Indices {
    fn new(lang: Lang, (bmi, bmr): (f64, f64), level: Option<&str>) -> Self {
        let needs = level.map(|level| lang.num(tdee(bmr, activity_factor(level))));
        Self {
            bmi: lang.dec(bmi, 1),
            category: i18n::t(lang, &format!("profile.bmi.{}", bmi_category(bmi))),
            bmr: lang.num(bmr),
            tdee: needs.unwrap_or_default(),
        }
    }
}

#[derive(Template)]
#[template(path = "profile.html")]
struct Page {
    f: Frame,
    fields: Fields,
    error: String,
    /// Once the body is known; none beside a form that is refused: the script works them out.
    indices: Option<Indices>,
}

impl Page {
    /// A text on the macros, with the marks that `profile.js` fills.
    fn macros(&self, key: &str) -> String {
        let args = [("Kcal", "{kcal}"), ("Diff", "{diff}")];
        i18n::fill(self.f.lang, key, &args)
    }

    fn tdee(&self) -> &str {
        self.indices.as_ref().map_or("", |i| &i.tdee)
    }
}

/// Fields may be missing from the form: saved without them, the profile would lose what they hold.
pub(super) fn part_unread(visit: &Visit, sent: &Sent) -> Result<(), Response> {
    if sent.part_unread() {
        let why = "week.error.invalid_form";
        return Err(said(visit, StatusCode::BAD_REQUEST, why));
    }
    Ok(())
}

/// `GET /profile`.
pub(crate) async fn page(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let user = visit.look(&app, &user, users::get).await?;
    let indices = user.profile.indices(today().year().into());
    let level = user.profile.activity_level.as_deref();
    let page = Page {
        f: visit.frame(&app).await,
        fields: Fields::saved(visit.lang, &user),
        error: String::new(),
        indices: indices.map(|i| Indices::new(visit.lang, i, level)),
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /profile`.
pub(crate) async fn save(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let fields = Fields::typed(&sent);
    drop(sent); // as in `login`
    let read = match rules::read(&fields.form(), today().year().into()) {
        Ok(read) => read,
        Err(why) => {
            let page = Page {
                f: visit.frame(&app).await,
                fields,
                error: i18n::t(visit.lang, why),
                indices: None,
            };
            return Ok(visit.page(StatusCode::UNPROCESSABLE_ENTITY, &page));
        }
    };
    let save = visit.act(&app, &user, move |tx, row, id| {
        users::save_profile(tx, id, &read)?;
        sessions::put(tx, row, "flash", "profile.flash.saved")
    });
    save.await?;
    Ok(see_other("/profile"))
}

// ---- the setup -------------------------------------------------------------------------------------

const STEPS: [&str; 5] = [
    "onboarding.steps.physical",
    "onboarding.steps.goals",
    "onboarding.steps.template",
    "onboarding.steps.week",
    "onboarding.steps.done",
];

#[derive(Template)]
#[template(path = "onboarding.html")]
struct Setup {
    f: Frame,
    /// From 1.
    step: usize,
    /// Done again by who has finished it.
    restart: bool,
    fields: Fields,
    /// What a day takes, 0 when it is not known; the weight that protein is dosed on, the same.
    tdee: f64,
    weight: f64,
    /// Only of the step that chooses one.
    templates: Vec<MealTemplate>,
}

impl Setup {
    fn needs(&self) -> String {
        self.f.lang.num(self.tdee)
    }

    fn position(&self) -> String {
        let args = [
            ("Step", &*self.step.to_string()),
            ("Total", &STEPS.len().to_string()),
        ];
        i18n::fill(self.f.lang, "onboarding.step_of", &args)
    }
}

/// `GET /onboarding`: one step of it, for who has not finished it or asks to do it again.
pub(crate) async fn setup(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let restart = query.get("restart") == "true";
    let step = query.get("step").parse().ok();
    let step = step.filter(|n| (1..=STEPS.len()).contains(n)).unwrap_or(1);
    let look = visit.look(&app, &user, move |c, id| {
        let user = users::get(c, id)?;
        if user.onboarding_completed_at.is_some() && !restart {
            return Ok(None);
        }
        let templates = match step {
            4 => templates::list(c, id)?,
            _ => Vec::new(),
        };
        Ok(Some((user, templates)))
    });
    let Some((user, templates)) = look.await? else {
        return Ok(see_other("/"));
    };
    let p = &user.profile;
    let level = p.activity_level.as_deref().unwrap_or_default();
    let needs = p.indices(today().year().into());
    let needs = needs.map(|(_, bmr)| tdee(bmr, activity_factor(level)));
    let sex = p.sex.as_deref().and_then(Sex::parse);
    let weight = p.weight_kg.unwrap_or(0.0);
    let page = Setup {
        f: visit.frame(&app).await,
        step,
        restart,
        fields: Fields::saved(visit.lang, &user),
        tdee: needs.unwrap_or(0.0),
        weight: protein_weight(weight, p.height_cm.unwrap_or(0.0), sex),
        templates,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /onboarding`: saves a step and goes to the next. What is wrong or missing stops nobody.
pub(crate) async fn setup_step(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let step = sent.get("step").parse().unwrap_or(0);
    let restart = match sent.get("restart") {
        "true" => "&restart=true",
        _ => "",
    };
    let fields = Fields::typed(&sent);
    let name = sent.get("template_name").to_owned();
    let template = sent.get("template_id").parse::<i64>();
    drop(sent); // as in `login`
    let next = match step {
        1..5 => step + 1,
        5 => 5,
        _ => return Ok(see_other(&format!("/onboarding?step=1{restart}"))),
    };
    let save = visit.act(&app, &user, move |tx, row, id| match step {
        1 => onboarding::body(tx, id, &fields.form(), today()),
        2 => onboarding::targets(tx, id, &fields.form()),
        3 => onboarding::template(tx, id, &name).map(drop),
        4 => template.map_or(Ok(()), |t| onboarding::first_week(tx, id, t, today())),
        _ => {
            users::set_onboarded(tx, id, true)?;
            sessions::put(tx, row, "flash", "onboarding.flash.done")
        }
    });
    save.await?;
    Ok(match step {
        5 => see_other("/"),
        _ => see_other(&format!("/onboarding?step={next}{restart}")),
    })
}
