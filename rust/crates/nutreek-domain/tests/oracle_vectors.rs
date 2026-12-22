//! The golden vectors of oracle/gen (oracle/README.md), bit for bit. By default the committed
//! sample; NUTREEK_VECTORS names the directory of a bigger set.

use std::{fs, path::PathBuf};

use nutreek_domain::nutrition::*;
use nutreek_domain::progress::{Bar, Progress, Targets};
use nutreek_domain::workout::workout_kcal;
use serde_json::Value;

/// Macro functions the Today page does not show: the phase that ports them checks them.
const NOT_ON_THE_PAGE: [&str; 6] = [
    "macros.EnergyShares",
    "macros.ForNutritionistVariation",
    "macros.RankReplacements",
    "macros.ReplacementQuantity",
    "macros.ScoreWeek",
    "macros.Streak",
];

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
        assert!(v["err"].is_null(), "{line}");
        println!("{line}"); // shown when the check below fails
        check(&v["in"], &v["out"]);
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
        name: String::new(),
        unit: Unit::Gram,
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
        id: 0,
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
        id: 0,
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
        same(got.kcal_diff_pct, &out["KcalDiffPct"]);
        same(got.score, &out["Score"]);
    });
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

/// A new macro vector file must be checked above or listed as left for later.
#[test]
fn no_macro_vector_is_forgotten() {
    let source = include_str!("oracle_vectors.rs");
    for entry in fs::read_dir(dir()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let function = name.trim_end_matches(".jsonl");
        if function.starts_with("macros.") && !NOT_ON_THE_PAGE.contains(&function) {
            assert!(
                source.contains(&format!("{function:?}")),
                "{function} is not checked"
            );
        }
    }
}
