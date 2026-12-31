//! The golden vectors of oracle/gen (oracle/README.md), bit for bit. By default the committed
//! sample; NUTREEK_VECTORS names the directory of a bigger set.

use std::collections::BTreeMap;
use std::{fs, path::PathBuf};

use jiff::{Timestamp, ZonedDateTime, tz};
use nutreek_domain::address::blocked_ip;
use nutreek_domain::body::{self, Sex};
use nutreek_domain::date;
use nutreek_domain::format::{Lang, delta_tone, ring_dash};
use nutreek_domain::household::{self, Person};
use nutreek_domain::i18n;
use nutreek_domain::number::decimal;
use nutreek_domain::nutrition::*;
use nutreek_domain::off;
use nutreek_domain::planner::{self, Selection, Slot, Variation};
use nutreek_domain::progress::{Bar, Progress, Targets};
use nutreek_domain::replacement::{self, Candidate};
use nutreek_domain::tdee::{self, WeighIn};
use nutreek_domain::workout::workout_kcal;
use serde_json::Value;

#[path = "oracle/rules.rs"]
mod rules;

fn dir() -> PathBuf {
    std::env::var_os("NUTREEK_VECTORS").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../oracle/samples"),
        PathBuf::from,
    )
}

/// Calls `check` with the input and the output of every vector of `function`.
fn vectors(function: &str, check: impl Fn(&Value, &Value)) {
    let path = dir().join(format!("{function}.jsonl"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(!text.is_empty(), "{function}: no vectors");
    for line in text.lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["fn"], function);
        println!("{line}"); // shown when the check below fails
        // An error has no numbers.
        if v["err"].is_null() {
            check(&v["in"], &v["out"]);
        }
    }
}

/// A missing field is Go's zero value.
fn float(v: &Value) -> f64 {
    optional(v).unwrap_or(0.0)
}

fn optional(v: &Value) -> Option<f64> {
    let hex = v.as_str()?.strip_prefix("0x").unwrap();
    Some(f64::from_bits(u64::from_str_radix(hex, 16).unwrap()))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// The same bits. The sign and payload of a NaN depend on the processor: any NaN equals another.
#[track_caller]
fn same(got: f64, want: &Value) {
    let want = float(want);
    assert!(
        got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(),
        "got {got:?} ({:#x}), want {want:?} ({:#x})",
        got.to_bits(),
        want.to_bits()
    );
}

#[track_caller]
fn same_macros(got: Macros, want: &Value) {
    same(got.kcal, &want["Kcal"]);
    same(got.protein, &want["Protein"]);
    same(got.carbs, &want["Carbs"]);
    same(got.fat, &want["Fat"]);
}

fn macros(v: &Value) -> Macros {
    Macros {
        kcal: float(&v["Kcal"]),
        protein: float(&v["Protein"]),
        carbs: float(&v["Carbs"]),
        fat: float(&v["Fat"]),
    }
}

fn ingredient(v: &Value) -> Ingredient {
    Ingredient {
        id: v["ID"].as_i64().unwrap_or_default(),
        name: v["Name"].as_str().unwrap_or_default().to_owned(),
        unit: if v["Unit"] == "ml" {
            Unit::Milliliter
        } else {
            Unit::Gram
        },
        per_100: Macros {
            kcal: float(&v["KcalPer100"]),
            protein: float(&v["ProteinPer100"]),
            carbs: float(&v["CarbsPer100"]),
            fat: float(&v["FatPer100"]),
        },
        unit_weight_g: optional(&v["UnitWeightG"]),
    }
}

fn recipe(servings: i64, rows: &Value) -> Recipe {
    let row = |r: &Value| RecipeRow {
        ingredient: ingredient(&r["Ingredient"]),
        quantity: float(&r["Quantity"]),
        pieces: r["QuantityUnit"] == "pz",
    };
    Recipe {
        id: 0,
        name: String::new(),
        servings,
        rows: list(rows).iter().map(row).collect(),
    }
}

fn item(v: &Value) -> MealItem {
    let custom = list(&v["Customizations"]);
    let food = if v["Ingredient"].is_object() {
        Food::Ingredient(ingredient(&v["Ingredient"]))
    } else if v["Recipe"].is_object() {
        Food::Recipe {
            recipe: recipe(v["Recipe"]["Servings"].as_i64().unwrap(), &v["RecipeItems"]),
            customizations: (!custom.is_empty()).then(|| {
                let known = custom.iter().filter(|c| c["Ingredient"].is_object());
                known
                    .map(|c| (ingredient(&c["Ingredient"]), float(&c["Quantity"])))
                    .collect()
            }),
        }
    } else {
        Food::Nothing
    };
    MealItem {
        id: v["ID"].as_i64().unwrap(),
        food,
        quantity: float(&v["Quantity"]),
        pieces: v["QuantityUnit"] == "pz",
        owner_skip: v["OwnerSkip"] == true,
    }
}

fn items(v: &Value) -> Vec<MealItem> {
    list(v).iter().map(item).collect()
}

fn meal(v: &Value) -> Meal {
    Meal {
        id: v["ID"].as_i64().unwrap(),
        name: String::new(),
        start_time: String::new(),
        end_time: String::new(),
        is_reminder: v["IsReminder"] == true,
        note: String::new(),
        items: items(&v["Items"]),
        cheats: items(&v["Cheats"]),
    }
}

fn meals(v: &Value) -> Vec<Meal> {
    list(v).iter().map(meal).collect()
}

/// Go leaves the variations of a recipe out of what there is to buy (DV-52): so its answers are for
/// the meals without them.
fn without_variations(meals: &mut [Meal]) {
    for item in meals.iter_mut().flat_map(|m| &mut m.items) {
        if let Food::Recipe { customizations, .. } = &mut item.food {
            *customizations = None;
        }
    }
}

#[test]
fn macros_match_the_oracle() {
    vectors("macros.FromIngredient", |i, out| {
        same_macros(
            ingredient(&i["ingredient"]).macros(float(&i["quantity"])),
            out,
        );
    });
    vectors("macros.Grams", |i, out| {
        // Without an ingredient there is nothing to weigh: the types do not let it be asked.
        if i["ingredient"].is_object() {
            let ing = ingredient(&i["ingredient"]);
            same(ing.grams(float(&i["quantity"]), i["unit"] == "pz"), out);
        }
    });
    vectors("macros.PerServing", |i, out| {
        let servings = i["servings"].as_i64().unwrap();
        same_macros(macros(&i["total"]).per_serving(servings), out);
    });
    // Go's ForRecipe takes rows without a unit; the page only uses ForRecipeItems.
    for function in ["macros.ForRecipe", "macros.ForRecipeItems"] {
        vectors(function, |i, out| {
            same_macros(recipe(1, &i["items"]).macros(), out);
        });
    }
    vectors("macros.ForMealItem", |i, out| {
        same_macros(item(&i["item"]).macros(), out);
    });
    vectors("macros.ForMeal", |i, out| {
        same_macros(meal_total(&items(&i["items"])), out);
    });
    vectors("macros.ForMealEffective", |i, out| {
        same_macros(meal(&i["meal"]).macros(), out);
    });
    vectors("macros.ForDay", |i, out| {
        same_macros(day_total(&meals(&i["meals"])), out);
    });
    vectors("macros.ForWeek", |i, out| {
        let days: Vec<_> = list(&i["days"]).iter().map(meals).collect();
        same_macros(week_total(&days.try_into().unwrap()), out);
    });
    vectors("macros.ScoreDay", |i, out| {
        let got = adherence(&meals(&i["meals"]));
        assert_eq!(got.has_cheats, out["HasCheats"]);
        same_macros(got.planned, &out["PlannedMacros"]);
        same_macros(got.actual, &out["ActualMacros"]);
        same(got.kcal_diff_pct, &out["KcalDiffPct"]);
        same(got.protein_diff_pct, &out["ProteinDiffPct"]);
        same(got.score, &out["Score"]);
    });
    vectors("macros.EnergyShares", |i, out| {
        let got = macros(&i["macros"]).energy_shares();
        same(got[0], &out["Protein"]);
        same(got[1], &out["Carbs"]);
        same(got[2], &out["Fat"]);
    });
    vectors("macros.ForNutritionistVariation", |i, out| {
        let row = |r: &Value| PlanItem {
            food: if r["Ingredient"].is_object() {
                Some(PlanFood::Ingredient(ingredient(&r["Ingredient"])))
            } else {
                r["RecipeID"].as_i64().map(PlanFood::Recipe)
            },
            quantity: float(&r["Quantity"]),
            pieces: r["QuantityUnit"] == "pz",
        };
        let rows: Vec<_> = list(&i["items"]).iter().map(row).collect();
        let recipes = by_id(&i["recipePerServing"]);
        let recipes = recipes.map(|(id, m)| (id, macros(m))).collect();
        same_macros(variation_total(&rows, &recipes), out);
    });
    vectors("macros.ScoreWeek", |i, out| {
        let day = |d: &Value| Adherence {
            has_cheats: false,
            planned: macros(&d["PlannedMacros"]),
            actual: Macros::default(),
            kcal_diff_pct: 0.0,
            protein_diff_pct: 0.0,
            score: float(&d["Score"]),
        };
        let days: Vec<_> = list(&i["days"]).iter().map(day).collect();
        same(week_score(&days), out);
    });
    vectors("macros.Streak", |i, out| {
        let scores: Vec<_> = list(&i["scores"]).iter().map(float).collect();
        assert_eq!(streak(&scores, float(&i["threshold"])) as u64, *out);
    });
}

#[test]
fn replacements_match_the_oracle() {
    vectors("macros.ReplacementQuantity", |i, out| {
        let old = i["old"].is_object().then(|| ingredient(&i["old"]));
        let unit = i["unit"].as_str().unwrap();
        let (got, unit) = replacement::quantity(float(&i["quantity"]), unit, old.as_ref());
        same(got, &out["quantity"]);
        assert_eq!(unit.to_string(), out["unit"]);
    });
    vectors("macros.RankReplacements", |i, out| {
        let known = list(&i["candidates"]).iter().filter(|c| c.is_object());
        let known: Vec<_> = known.map(ingredient).collect();
        let candidates = known.iter().map(|ingredient| Candidate {
            ingredient,
            same_category: i["sameCategory"][ingredient.id.to_string()] == true,
        });
        let limit = i["limit"].as_u64().unwrap() as usize;
        let current_id = i["curID"].as_i64().unwrap();
        let current = macros(&i["cur"]);
        let got = replacement::rank(current, float(&i["grams"]), current_id, candidates, limit);
        assert_eq!(got.len(), list(out).len());
        for (got, want) in got.iter().zip(list(out)) {
            assert_eq!(got.candidate.ingredient.id, want["Ingredient"]["ID"]);
            assert_eq!(got.candidate.same_category, want["SameCategory"]);
            same_macros(got.macros, &want["Macros"]);
            same_macros(got.diff, &want["Diff"]);
            same(got.distance, &want["Distance"]);
        }
    });
}

#[test]
fn body_indices_match_the_oracle() {
    let sex = |v: &Value| Sex::parse(v.as_str().unwrap());
    vectors("profile.BMI", |i, out| {
        same(body::bmi(float(&i["weightKg"]), float(&i["heightCm"])), out);
    });
    vectors("profile.BMICategory", |i, out| {
        assert_eq!(body::bmi_category(float(&i["bmi"])), out);
    });
    vectors("profile.BMR", |i, out| {
        let (kg, cm) = (float(&i["weightKg"]), float(&i["heightCm"]));
        let age = i["age"].as_i64().unwrap();
        same(body::bmr(kg, cm, age, sex(&i["sex"])), out);
    });
    vectors("profile.ActivityFactor", |i, out| {
        let code = i["code"].as_str().unwrap();
        if body::known_activity_factor(code).is_some() {
            same(body::activity_factor(code), out);
        } else {
            // DV-56: 1.4 without a level in Go.
            assert_eq!((float(out), body::activity_factor(code)), (1.4, 1.2));
        }
    });
    vectors("profile.TDEE", |i, out| {
        same(body::tdee(float(&i["bmr"]), float(&i["factor"])), out);
    });
    vectors("profile.ProteinWeight", |i, out| {
        let (kg, cm) = (float(&i["weightKg"]), float(&i["heightCm"]));
        same(body::protein_weight(kg, cm, sex(&i["sex"])), out);
    });
    vectors("profile.CanComputeIndices", |i, out| {
        let (kg, cm) = (optional(&i["weightKg"]), optional(&i["heightCm"]));
        let sex = i["sex"].as_str().and_then(Sex::parse);
        // The vectors only have birth years whose answer does not depend on the current year.
        let got = body::can_compute_indices(kg, cm, i["birthYear"].as_i64(), sex, 2026);
        assert_eq!(got, *out);
    });
}

#[test]
fn estimates_match_the_oracle() {
    let week = |w: &Value| tdee::Week {
        avg_kcal: float(&w["AvgKcal"]),
        start_weight: float(&w["StartWeight"]),
        end_weight: float(&w["EndWeight"]),
    };
    vectors("tdee.Estimate", |i, out| {
        same(tdee::estimate(week(&i["week"])), out);
    });
    vectors("tdee.EstimateFromHistory", |i, out| {
        let weeks: Vec<_> = list(&i["weeks"]).iter().map(week).collect();
        let (got, confidence) = tdee::estimate_from_history(&weeks);
        same(got, &out["tdee"]);
        assert_eq!(confidence, out["confidence"]);
    });
    vectors("tdee.InterpolateWeight", |i, out| {
        let weigh_in = |l: &Value| WeighIn {
            at: moment(&l["MeasuredAt"]),
            kg: float(&l["WeightKg"]),
        };
        let logs: Vec<_> = list(&i["logs"]).iter().map(weigh_in).collect();
        same(tdee::interpolate_weight(&logs, &moment(&i["at"])), out);
    });
}

/// An RFC 3339 time with its own offset, in whole hours.
fn moment(v: &Value) -> ZonedDateTime {
    let text = v.as_str().unwrap();
    let hours = text.get(19..22).map_or(0, |h| h.parse().unwrap());
    let at: Timestamp = text.parse().unwrap();
    at.to_zoned_datetime(tz::offset(hours).to_time_zone())
}

#[test]
fn seeded_plans_match_the_oracle() {
    let slot = |s: &Value| Slot {
        name: s["Name"].as_str().unwrap().to_owned(),
        variations: list(&s["Variations"])
            .iter()
            .map(|v| Variation {
                id: v["ID"].as_i64().unwrap(),
                macros: macros(&v["Macros"]),
            })
            .collect(),
    };
    let slots = |v: &Value| -> Vec<Slot> { list(v).iter().map(slot).collect() };
    let same_day = |got: &[Selection], want: &Value| {
        let want = list(&want["Selections"]);
        assert_eq!(got.len(), want.len());
        for (got, want) in got.iter().zip(want) {
            assert_eq!(got.slot, want["SlotName"]);
            assert_eq!(got.variation.id, want["VariationID"]);
            same_macros(got.variation.macros, &want["Macros"]);
        }
    };
    vectors("planner.GenerateDay", |i, out| {
        let (slots, seed) = (slots(&i["slots"]), i["seed"].as_i64().unwrap());
        same_day(
            &planner::generate_day(&slots, macros(&i["target"]), seed),
            out,
        );
    });
    vectors("planner.Generate", |i, out| {
        let days: Vec<_> = list(&i["daySlots"]).iter().map(slots).collect();
        let days: Vec<_> = days.iter().map(Vec::as_slice).collect();
        let seed = i["seed"].as_i64().unwrap();
        let got = planner::generate(&days, macros(&i["target"]), seed);
        assert_eq!(got.len(), list(out).len());
        for (got, want) in got.iter().zip(list(out)) {
            same_day(got, want);
        }
    });
}

#[test]
fn household_matches_the_oracle() {
    vectors("household.Ratio", |i, out| {
        let got = household::ratio(float(&i["person"]), float(&i["base"]));
        if float(out).is_nan() || float(out) > 1e15 {
            assert_eq!(got, 1.0); // DV-202
        } else {
            same(got, out);
        }
    });
    vectors("household.RoundTo", |i, out| {
        same(household::round_to(float(&i["q"]), float(&i["step"])), out);
    });
    vectors("household.Person.Quantity", |i, out| {
        let (person, meal) = (person(&i["person"]), i["item"]["MealID"].as_i64().unwrap());
        let item = item(&i["item"]);
        same(household::step(&item), &out["step"]);
        same(person.auto(&item), &out["auto"]);
        assert_eq!(person.quantities.contains_key(&item.id), out["manual"]);
        same(person.quantity(meal, &item), &out["quantity"]);
        same(person.factor(meal, &item), &out["factor"]);
        same_macros(person.item_macros(meal, &item), &out["macros"]);
    });
    vectors("household.Person.DayMacros", |i, out| {
        same_macros(person(&i["person"]).day_macros(&meals(&i["meals"])), out);
    });
    vectors("household.Person.Needs", |i, out| {
        let mut got = BTreeMap::new();
        let mut meals = meals(&i["meals"]);
        without_variations(&mut meals);
        person(&i["person"]).needs(&meals, &mut got);
        let want: BTreeMap<_, _> = by_id(out).collect();
        assert!(got.keys().eq(want.keys()));
        for (got, want) in got.values().zip(want.values()) {
            same(*got, want);
        }
    });
}

fn person(v: &Value) -> Person {
    Person {
        ratio: float(&v["Ratio"]),
        quantities: by_id(&v["Quantities"])
            .map(|(id, q)| (id, float(q)))
            .collect(),
        skipped: by_id(&v["Skipped"]).map(|(id, _)| id).collect(),
    }
}

/// The entries of a Go map with ids as keys.
fn by_id(v: &Value) -> impl Iterator<Item = (i64, &Value)> {
    let entries = v.as_object().into_iter().flatten();
    entries.map(|(id, v)| (id.parse().unwrap(), v))
}

#[test]
fn product_numbers_match_the_oracle() {
    let same_optional = |got: Option<f64>, want: &Value| {
        assert_eq!(got.is_some(), want.is_string());
        same(got.unwrap_or_default(), want);
    };
    vectors("off.ParseUnitWeightG", |i, out| {
        same_optional(off::unit_weight_g(i["quantity"].as_str().unwrap()), out);
    });
    #[derive(serde::Deserialize)]
    struct Answer {
        #[serde(default)]
        product: Option<off::RawProduct>,
    }
    vectors("off.Client.GetByBarcode", |i, out| {
        let answer: Answer = serde_json::from_str(i["body"].as_str().unwrap()).unwrap();
        let product = answer.product.unwrap_or_default();
        let got = product.texts();
        let want = |name: &str| out[name].as_str().unwrap_or_default();
        // The lookup puts the code asked for where the product has none.
        assert!(got.code == want("Code") || got.code.is_empty());
        assert_eq!((&*got.name, &*got.brand), (want("Name"), want("Brand")));
        assert_eq!(got.quantity, want("Quantity"));
        assert_eq!(got.image_url, want("ImageURL"));
        let got = product.numbers();
        same(got.kcal, &out["Kcal"]);
        same(got.protein, &out["Protein"]);
        same(got.carbs, &out["Carbs"]);
        same(got.fat, &out["Fat"]);
        // DV-67: a number below 0 is not complete here.
        let numbers = ["Kcal", "Protein", "Carbs", "Fat"];
        let negative = numbers.iter().any(|name| float(&out[*name]) < 0.0);
        assert_eq!(got.complete, !negative && out["HasFullNutrients"] == true);
        same_optional(got.unit_weight_g, &out["UnitWeightG"]);
        same_optional(got.serving_g, &out["ServingG"]);
        same_optional(got.fiber, &out["Fiber"]);
        same_optional(got.sugars, &out["Sugars"]);
        same_optional(got.saturated_fat, &out["SaturatedFat"]);
        same_optional(got.sodium, &out["Sodium"]);
    });
    // What Go cannot decode is refused too: `vectors` leaves the errors out.
    let path = dir().join("off.Client.GetByBarcode.jsonl");
    for line in fs::read_to_string(path).unwrap().lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        if v["err"] == "decode" {
            let body = v["in"]["body"].as_str().unwrap();
            assert!(serde_json::from_str::<Answer>(body).is_err(), "{line}");
        }
    }
}

#[test]
fn workouts_match_the_oracle() {
    vectors("domain.WorkoutKcal", |i, out| {
        let minutes = i["minutes"].as_i64().unwrap();
        same(
            workout_kcal(float(&i["kcalPerHour"]), minutes, float(&i["weightKg"])),
            out,
        );
    });
}

#[test]
fn targets_match_the_oracle() {
    vectors("profile.BuildMacroProgress", |i, out| {
        let targets = Targets {
            kcal: optional(&i["kcal"]),
            protein: optional(&i["protein"]),
            carbs: optional(&i["carbs"]),
            fat: optional(&i["fat"]),
        };
        let got = Progress::new(macros(&i["actual"]), targets);
        assert_eq!(got.is_some(), out["HasTarget"]);
        let Some(got) = got else { return };
        assert_eq!(got.any_exceeds(), out["AnyExceeds"]);
        let bar = |b: Bar, want: &Value| {
            same(b.actual, &want["Actual"]);
            same(b.target, &want["Target"]);
            same(b.raw, &want["Raw"]);
            same(b.pct(), &want["Pct"]);
            assert_eq!(b.overflow(), want["Overflow"]);
        };
        bar(got.kcal, &out["Kcal"]);
        bar(got.protein, &out["Protein"]);
        bar(got.carbs, &out["Carbs"]);
        bar(got.fat, &out["Fat"]);
    });
}

fn lang(i: &Value) -> Lang {
    Lang::parse(i["lang"].as_str().unwrap()).unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap()
}

#[test]
fn shown_numbers_match_the_oracle() {
    vectors("web.num", |i, out| {
        assert_eq!(lang(i).num(float(&i["v"])), text(out));
    });
    vectors("web.dec", |i, out| {
        let digits = i["digits"].as_u64().unwrap() as usize;
        assert_eq!(lang(i).dec(float(&i["v"]), digits), text(out));
    });
    vectors("web.delta", |i, out| {
        let digits = int(&i["digits"]) as i32;
        assert_eq!(lang(i).delta(float(&i["v"]), digits), text(out));
    });
    vectors("web.deltaTone", |i, out| {
        let digits = int(&i["digits"]) as i32;
        let good_up = i["goodUp"] == true;
        assert_eq!(delta_tone(float(&i["v"]), good_up, digits), text(out));
    });
    vectors("web.money", |i, out| {
        let got = lang(i).money(int(&i["cents"]), text(&i["currency"]));
        assert_eq!(got, text(out));
    });
    vectors("web.liters", |i, out| {
        assert_eq!(lang(i).liters(int(&i["ml"])), text(out));
    });
    vectors("web.ringDash", |i, out| {
        assert_eq!(ring_dash(float(&i["pct"])), text(out));
    });
    // Rust's own formatting stands for Go's.
    vectors("strconv.FormatFloat", |i, out| {
        let v = float(&i["v"]);
        assert_eq!(v.to_string(), text(&out["-1"]));
        for digits in [0, 1, 3] {
            assert_eq!(format!("{v:.digits$}"), text(&out[digits.to_string()]));
        }
    });
}

#[test]
fn dates_match_the_oracle() {
    let day = |v: &Value| date::parse_day(text(v)).unwrap();
    let written = |d: Option<jiff::civil::Date>| d.map(|d| d.to_string());
    vectors("time.Parse.day", |i, out| {
        assert_eq!(
            written(date::parse_day(text(&i["text"]))).as_deref(),
            out.as_str()
        );
    });
    vectors("time.Parse.clock", |i, out| {
        let got = date::parse_clock(text(&i["text"]));
        assert_eq!(
            got.map(|t| t.strftime("%H:%M").to_string()).as_deref(),
            out.as_str()
        );
    });
    vectors("sqlite.time", |i, out| {
        let got = date::stored_time(text(&i["text"]));
        assert_eq!(got.map(|t| t.to_string()).as_deref(), out.as_str());
    });
    vectors("db.MondayOf", |i, out| {
        assert_eq!(date::monday_of(day(&i["date"])).to_string(), text(out));
    });
    vectors("web.dayName", |i, out| {
        assert_eq!(date::day_name(lang(i), int(&i["day"])), text(&out["name"]));
        assert_eq!(
            date::day_label(lang(i), int(&i["day"])),
            text(&out["label"])
        );
    });
    vectors("web.ShortDate", |i, out| {
        assert_eq!(date::short_date(lang(i), day(&i["date"])), text(out));
    });
    vectors("web.weeksRange", |i, out| {
        let got = date::weeks_range(lang(i), day(&i["start"]), int(&i["weeks"]));
        assert_eq!(got, text(out));
    });
    assert_eq!(
        written(date::stored_day("2026-11-04T00:00:00Z")).unwrap(),
        "2026-11-04"
    );
}

#[test]
fn typed_numbers_match_the_oracle() {
    vectors("strconv.ParseFloat", |i, out| {
        let typed = text(&i["text"]);
        let want = float(&out["value"]);
        // Refused here, read by Go: NaN and infinities (DV-15), hexadecimal numbers and
        // underscores (DV-22).
        let read = out["ok"] == true && want.is_finite() && !typed.contains(['x', 'X', '_']);
        assert_eq!(
            decimal(typed).ok().map(f64::to_bits),
            read.then(|| want.to_bits())
        );
    });
}

#[test]
fn translations_match_the_oracle() {
    let names = ["Name", "Kcal", "Range", "Date", "Value", "Servings"];
    let values = names.map(|n| (n, format!("{{{{.Count}}}} <{n}>")));
    let args: Vec<_> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
    vectors("i18n.T", |i, out| {
        let (lang, key) = (lang(i), text(&i["key"]));
        let got = match i["count"].as_i64() {
            Some(count) => i18n::fill_count(lang, key, count, &args),
            None => i18n::fill(lang, key, &args),
        };
        assert_eq!(got, text(out));
    });
    // DV-23: a variant that does not exist, a region in digits, tags registered whole,
    // Latin after a region whose language is taken for English or after Hausa in Arabic script,
    // weights in hexadecimal.
    let other = [
        ("it-variant", "it"),
        ("it-variant,it", "it"),
        ("it-380,en,it-CH", "en"),
        ("und-IS,la", "it"),
        ("ha-SD,la", "en"),
        ("it;q=0x1p-1", "en"),
        ("i-klingon,it", "en"),
    ];
    vectors("i18n.Match", |i, out| {
        let header = text(&i["header"]);
        let ours = other.iter().find(|(h, _)| *h == header);
        let want = ours.map_or(text(out), |(_, want)| want);
        assert_eq!(Lang::from_accept_language(header).code(), want);
    });
}

#[test]
fn refused_addresses_match_the_oracle() {
    vectors("notify.publicOnly", |i, out| {
        assert_eq!(blocked_ip(text(&i["ip"]).parse().unwrap()), out["blocked"]);
    });
}

/// A new vector file must be checked above.
#[test]
fn no_vector_is_forgotten() {
    let source = concat!(
        include_str!("oracle_vectors.rs"),
        include_str!("oracle/rules.rs")
    );
    for entry in fs::read_dir(dir()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let function = name.trim_end_matches(".jsonl");
        assert!(
            source.contains(&format!("{function:?}")),
            "{function} is not checked"
        );
    }
}
