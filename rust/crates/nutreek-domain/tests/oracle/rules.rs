//! The vectors of the business rules: shopping, planner week, statistics, premium, reminders,
//! OpenFoodFacts, plugins, recipe pages, photos, versions.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, ToSpan};
use nutreek_domain::ingredient::{self, Facts};
use nutreek_domain::off_sync::{self, Reason};
use nutreek_domain::planner::Refusal;
use nutreek_domain::premium::{Feature, Unreadable, has_feature, is_active, is_owner};
use nutreek_domain::reminders::{self, Kind, MealSlot, Moment, Reminder, WaterState};
use nutreek_domain::shopping::{self, Answer, Merge, Needs, Row, RowKey};
use nutreek_domain::stores::{self, BadAnswer, Measure};
use nutreek_domain::{demo, json, photo, profile, recipe_page, stats, version};

use super::*;

/// Go's zero value when the field is missing.
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn whole(v: &Value) -> i64 {
    v.as_i64().unwrap_or_default()
}

fn measure(v: &Value) -> Option<Measure> {
    Measure::parse(string(v))
}

fn day_of(v: &Value) -> Date {
    text(v)[..10].parse().unwrap()
}

fn seven_days(v: &Value) -> [Vec<Meal>; 7] {
    let days: Vec<_> = list(v).iter().map(meals).collect();
    days.try_into().unwrap()
}

fn auto_row(v: &Value) -> Row {
    let ingredient = ingredient(&v["Ingredient"]);
    Row {
        key: RowKey::Ingredient(int(&v["IngredientID"])),
        id: int(&v["ID"]),
        name: ingredient.name.clone(),
        quantity: Some((float(&v["TotalQuantity"]), Measure::Unit(ingredient.unit))),
        ingredient: Some(ingredient),
        checked: v["Checked"] == true,
        ignored: v["Ignored"] == true,
        category: None,
    }
}

fn manual_row(v: &Value) -> Row {
    Row {
        key: RowKey::Manual(int(&v["ID"])),
        id: int(&v["ID"]),
        name: text(&v["Description"]).to_owned(),
        ingredient: None,
        quantity: measure(&v["Unit"]).map(|unit| (float(&v["Quantity"]), unit)),
        checked: v["Checked"] == true,
        ignored: v["Ignored"] == true,
        category: None,
    }
}

fn list_rows(v: &Value) -> Vec<Row> {
    let auto = list(&v["items"]).iter().map(auto_row);
    auto.chain(list(&v["userItems"]).iter().map(manual_row))
        .collect()
}

#[test]
fn a_generated_list_matches_the_oracle() {
    vectors("db.ShoppingLists.Generate", |i, out| {
        let weeks = list(&i["weeks"]);
        let days: Vec<_> = weeks.iter().map(|w| seven_days(&w["days"])).collect();
        // The rows and the meals have ids of their own, so a person is the same in every week.
        let mut people: Vec<(i64, Person)> = Vec::new();
        for p in weeks.iter().flat_map(|w| list(&w["people"])) {
            let (id, new) = (int(&p["ID"]), person(p));
            match people.iter_mut().find(|(known, _)| *known == id) {
                Some((_, known)) => {
                    known.quantities.extend(new.quantities);
                    known.skipped.extend(new.skipped);
                }
                None => people.push((id, new)),
            }
        }
        let merges = by_id(&i["merges"]).map(|(from, to)| (from, int(to)));
        let got = Needs::new(&days, &people, &merges.collect());
        let want: BTreeMap<_, _> = by_id(&out["items"]).collect();
        let before: HashMap<_, _> = by_id(&i["before"]).collect();
        assert!(got.totals.keys().eq(want.keys()));
        for (id, q) in &got.totals {
            same(*q, &want[id]["quantity"]);
            let was = before.get(id);
            let kept = |w: &&&Value| shopping::stays_checked(float(&w["quantity"]), *q);
            let checked = was.filter(kept).is_some_and(|w| w["checked"] == true);
            assert_eq!(checked, want[id]["checked"]);
            let ignored = was.is_some_and(|w| w["ignored"] == true);
            assert_eq!(ignored, want[id]["ignored"]);
        }
        if people.is_empty() {
            return;
        }
        let want: BTreeMap<_, _> = by_id(&out["shares"]).collect();
        assert!(got.shares.keys().eq(want.keys()));
        for (id, shares) in &got.shares {
            let want: BTreeMap<_, _> = by_id(want[id]).collect();
            assert!(shares.keys().eq(want.keys()));
            for (got, want) in shares.values().zip(want.values()) {
                same(*got, want);
            }
        }
    });
}

#[test]
fn the_list_shown_matches_the_oracle() {
    vectors("app.similarNames", |i, out| {
        assert_eq!(shopping::similar_names(text(&i["a"]), text(&i["b"])), *out);
    });
    vectors("app.userItemQuantity", |i, out| {
        let got = shopping::manual_pieces(text(&i["text"])).unwrap_or(0);
        assert_eq!(got, out["pieces"]);
    });
    vectors("app.shoppingView", |i, out| {
        let mut rows: Vec<_> = list(&i["items"]).iter().map(auto_row).collect();
        for row in &mut rows {
            let category = &i["categories"][&row.key.to_string()[1..]];
            let name = category["Name"].as_str().map(str::to_owned);
            row.category = name.map(|name| (name, int(&category["SortOrder"])));
        }
        let manual = list(&i["userItems"]).iter().map(|v| &v["Item"]);
        let texts: HashMap<_, _> = manual
            .clone()
            .map(|v| (RowKey::Manual(int(&v["ID"])), string(&v["QuantityText"])))
            .collect();
        rows.extend(manual.map(manual_row));

        let key = |k: &str| RowKey::parse(k).unwrap();
        let order = i["order"].as_object().unwrap().iter();
        let order = order.map(|(k, place)| (key(k), int(place))).collect();
        let grouping = text(&i["grouping"]);
        shopping::sort(&mut rows, (grouping == "custom").then_some(&order));
        let (done, total, percent) = shopping::progress(&rows);
        assert_eq!(done, out["done"]);
        assert_eq!(total, out["total"]);
        assert_eq!(percent, out["percent"]);

        let shares: HashMap<_, BTreeMap<i64, f64>> = by_id(&i["shares"])
            .map(|(id, s)| (id, by_id(s).map(|(p, q)| (p, float(q))).collect()))
            .collect();
        let links: HashMap<_, _> = by_id(&i["links"]).collect();
        let price = |row: &Row| {
            let ingredient = row.ingredient.as_ref()?;
            let link = links
                .get(&ingredient.id)
                .filter(|l| l["HasPrice"] == true)?;
            let size = (float(&link["SizeQty"]), measure(&link["SizeUnit"])?);
            let (need, weight) = (row.quantity?.0, ingredient.unit_weight_g);
            let (cents, packs) = stores::estimate(
                need,
                ingredient.unit,
                weight,
                size,
                int(&link["PriceCents"]),
            )?;
            Some((cents, packs, text(&link["Currency"])))
        };
        let same_row = |row: &Row, want: &Value| {
            assert_eq!(row.key.to_string(), want["key"]);
            let pieces = match row.key {
                RowKey::Ingredient(_) => row.pieces(),
                RowKey::Manual(_) => shopping::manual_pieces(texts[&row.key]),
            };
            assert_eq!(pieces.unwrap_or(0), want["pieces"]);
            let empty = (0.0, shopping::typed_unit(""));
            let (q, unit) = row.editor().unwrap_or(empty);
            same(q, &want["editQty"]);
            assert_eq!(unit.to_string(), want["editUnit"]);
            let price = price(row);
            assert_eq!(price.map(|p| p.0), want["cents"].as_i64());
            assert_eq!(price.map(|p| p.1), want["packs"].as_i64());
            let shares = row.ingredient.as_ref().and_then(|i| shares.get(&i.id));
            let shown = shares.is_some_and(|s| {
                shopping::shares_match(s, row.quantity.unwrap().0) && s.values().any(|q| *q > 0.0)
            });
            assert_eq!(shown, want["shares"]);
        };
        let section = |rows: &[&Row], want: &Value| {
            assert_eq!(rows.len(), list(want).len());
            for (row, want) in rows.iter().zip(list(want)) {
                same_row(row, want);
            }
        };
        let skipped: Vec<_> = rows.iter().filter(|r| r.ignored).collect();
        section(&skipped, &out["skipped"]);
        let counted: Vec<_> = rows.iter().filter(|r| !r.ignored).collect();
        let (cart, to_buy): (Vec<&Row>, Vec<_>) = counted.iter().partition(|r| r.checked);
        section(&cart, &out["cart"]);
        section(&to_buy, &out["rows"]);

        let prices = counted.iter().filter_map(|r| price(r));
        let total = shopping::price_total(prices.map(|(cents, _, currency)| (cents, currency)));
        let (cents, currency, priced) = total.unwrap_or((0, "", 0));
        assert_eq!(cents, out["priceTotal"]);
        assert_eq!(currency, out["priceCurrency"]);
        assert_eq!(priced, out["priced"]);

        if grouping == "category" {
            let got = shopping::by_category(to_buy.iter().copied()).into_iter();
            let got: Vec<_> = got
                .map(|(name, rows)| {
                    let keys: Vec<_> = rows.iter().map(|r| r.key.to_string()).collect();
                    serde_json::json!({"name": name.unwrap_or_default(), "rows": keys})
                })
                .collect();
            assert_eq!(Value::from(got), out["groups"]);
        }

        let apart = i["dismissed"].as_object().unwrap().keys();
        let apart: HashSet<_> = apart
            .map(|pair| {
                let (a, b) = pair.split_once('|').unwrap();
                RowKey::pair(key(b), key(a))
            })
            .collect();
        let usage = by_id(&i["usage"]).map(|(id, n)| (id, int(n))).collect();
        let to_buy: Vec<_> = to_buy.into_iter().cloned().collect();
        let mut found = shopping::similar_rows(&to_buy, &apart, &usage).into_iter();
        for (at, want) in list(&out["rows"]).iter().enumerate() {
            let want = &want["similar"];
            if want.is_null() {
                continue;
            }
            let got = found.next().unwrap();
            let (a, b) = got.rows;
            assert_eq!(a, at);
            assert_eq!(to_buy[a].key.to_string(), want["a"]);
            assert_eq!(to_buy[b].key.to_string(), want["b"]);
            same(got.quantities.0, &want["qa"]);
            same(got.quantities.1, &want["qb"]);
            assert_eq!(got.unit.to_string(), want["unit"]);
            let keep = if got.keep_first { a } else { b };
            assert_eq!(to_buy[keep].key.to_string(), want["keep"]);
            assert_eq!(got.has_choice, want["choice"]);
        }
        assert_eq!(found.next(), None);
    });
    vectors("stores.Estimate", |i, out| {
        let Some(Measure::Unit(unit)) = measure(&i["unit"]) else {
            panic!("not a unit");
        };
        let size = (float(&i["size"]), measure(&i["sizeUnit"]).unwrap());
        let (need, weight) = (float(&i["need"]), Some(float(&i["weight"])));
        let got = stores::estimate(need, unit, weight, size, int(&i["cents"]));
        assert_eq!(got.is_some(), out["ok"]);
        let (total, packs) = got.unwrap_or_default();
        assert_eq!((total, packs), (int(&out["total"]), int(&out["packs"])));
    });
}

#[test]
fn changes_of_the_list_match_the_oracle() {
    vectors("db.ShoppingLists.MergeRows", |i, out| {
        let rows = list_rows(i);
        let find = |v: &Value| {
            let key = RowKey::parse(text(v)).unwrap();
            rows.iter().find(|r| r.key == key).unwrap()
        };
        let (keep, drop) = (find(&i["keep"]), find(&i["drop"]));
        let got = shopping::merge(keep, drop);
        assert_eq!(got.is_none(), out["class"] == "invalid");
        let after = &out["after"];
        let (kept, unit) = keep.quantity.unwrap_or((0.0, Measure::Pieces));
        match got {
            None => {}
            Some(Merge::Plan) => {
                let (q, unit) = (float(&i["planQuantity"]), measure(&i["planUnit"]).unwrap());
                let ingredients = keep.ingredient.as_ref().zip(drop.ingredient.as_ref());
                let (keep, drop) = ingredients.unwrap();
                let (q, unit) = match unit {
                    Measure::Pieces => shopping::plan_row(q, keep, drop),
                    unit => (q, unit),
                };
                same(q, &after["planQuantity"]);
                assert_eq!(unit.to_string(), after["planUnit"]);
            }
            Some(Merge::Add(more)) => same(kept + more, &after["quantity"]),
            Some(Merge::Set(q)) => {
                same(q, &after["quantity"]);
                assert_eq!(shopping::quantity_text(q, unit), after["text"]);
            }
        }
    });
    vectors("db.ShoppingLists.ApplyPrecheck", |i, out| {
        let mut rows = list_rows(i);
        let answers = list(&i["choices"]).iter().map(|c| Answer {
            key: string(&c["Key"]),
            state: string(&c["State"]),
            have: float(&c["Have"]),
            unit: string(&c["Unit"]),
        });
        let answers: Vec<_> = answers.collect();
        let got = shopping::check_before_shopping(&rows, &answers);
        assert_eq!(got.is_some(), out["ok"]);
        for change in got.unwrap_or_default() {
            let row = rows.iter_mut().find(|r| r.key == change.key).unwrap();
            row.ignored = change.ignored;
            if let (Some(new), Some((q, _))) = (change.quantity, &mut row.quantity) {
                *q = new;
            }
        }
        let want = list_rows(out);
        assert_eq!(rows.len(), want.len());
        for (got, want) in rows.iter().zip(&want) {
            assert_eq!((got.key, got.ignored), (want.key, want.ignored));
            let bits = |r: &Row| r.quantity.map(|(q, unit)| (q.to_bits(), unit));
            assert_eq!(bits(got), bits(want), "{}", got.key);
        }
    });
}

#[test]
fn weeks_and_statistics_match_the_oracle() {
    let measured = |w: &Value| tdee::Week {
        avg_kcal: float(&w["AvgKcal"]),
        start_weight: float(&w["StartWeight"]),
        end_weight: float(&w["EndWeight"]),
    };
    vectors("service.TDEEService.Report", |i, out| {
        let weeks = list(&i["weeks"]).iter();
        let weeks: Vec<_> = weeks
            .map(|w| (day_of(&w["monday"]), seven_days(&w["days"])))
            .collect();
        let weigh_in = |l: &Value| WeighIn {
            at: moment(&l["MeasuredAt"]),
            kg: float(&l["WeightKg"]),
        };
        let logs: Vec<_> = list(&i["logs"]).iter().map(weigh_in).collect();
        // Read after all the weeks, so that none is unfinished (DV-55).
        let got = tdee::report(
            weeks.iter().map(|(monday, days)| (*monday, days)),
            &logs,
            optional(&i["bmr"]),
            i["activity"].as_str(),
            optional(&i["target"]),
            Date::constant(2100, 1, 1),
        );
        same(got.by_formula, &out["FormulaBasedTDEE"]);
        let want = list(&out["WeeklyData"]);
        assert_eq!(got.weeks.len(), want.len());
        let mut weights_of_go = true;
        for ((monday, got), want) in got.weeks.iter().zip(want) {
            assert_eq!(*monday, day_of(&want["WeekStart"]));
            same(got.avg_kcal, &want["AvgKcal"]);
            // DV-53 and DV-54: the weights are known only between weigh-ins at most a week off the
            // two Mondays, and the second is the one of the next Monday.
            let next = monday.saturating_add(7.days());
            let before = monday.saturating_sub(7.days())..=*monday;
            let after = next..=next.saturating_add(7.days());
            let bracketed = logs.iter().any(|l| before.contains(&l.at.date()))
                && logs.iter().any(|l| after.contains(&l.at.date()));
            let (start, end) = if bracketed {
                let next = next.to_zoned_datetime(TimeZone::UTC).unwrap();
                let end = tdee::interpolate_weight(&logs, &next);
                (float(&want["StartWeight"]), end)
            } else {
                (0.0, 0.0)
            };
            let bits = |a: f64, b: f64| (a.to_bits(), b.to_bits());
            assert_eq!(bits(got.start_weight, got.end_weight), bits(start, end));
            weights_of_go &=
                start == float(&want["StartWeight"]) && end == float(&want["EndWeight"]);
        }
        // With the weights of Go, so is all that follows from them.
        if weights_of_go {
            same(got.estimated, &out["EstimatedTDEE"]);
            assert_eq!(got.confidence, out["Confidence"]);
            same(got.over_target, &out["SuggestionDiff"]);
            assert_eq!(got.estimated > 0.0, out["HasEnoughData"]);
        } else {
            let history: Vec<_> = got.weeks.iter().map(|(_, w)| *w).collect();
            let expected = tdee::estimate_from_history(&history);
            assert_eq!((got.estimated, got.confidence), expected);
            let target = optional(&i["target"]).filter(|_| got.estimated > 0.0);
            let over = target.filter(|t| *t > 0.0).map(|t| got.estimated - t);
            assert_eq!(got.over_target, over.unwrap_or(0.0));
        }
    });
    vectors("service.PlannerService.GenerateWeek", |i, out| {
        let row = |r: &Value| PlanItem {
            food: if r["Ingredient"].is_object() {
                Some(PlanFood::Ingredient(ingredient(&r["Ingredient"])))
            } else {
                r["RecipeID"].as_i64().map(PlanFood::Recipe)
            },
            quantity: float(&r["Quantity"]),
            pieces: r["QuantityUnit"] == "pz",
        };
        let variation = |v: &Value| {
            let rows = list(&v["Items"]).iter().map(row).collect::<Vec<_>>();
            (int(&v["ID"]), rows)
        };
        let kind = |k: &Value| {
            let variations = list(&k["Variations"]).iter().map(variation).collect();
            (text(&k["Name"]).to_owned(), variations)
        };
        let plan: Vec<planner::MealType> = list(&i["plan"]).iter().map(kind).collect();
        let dishes = by_id(&i["dishes"]).map(|(id, dish)| {
            let servings = int(&dish["servings"]);
            let total = recipe(servings, &dish["items"]).macros();
            (id, total.per_serving(servings))
        });
        let got = planner::generate_week(
            &plan,
            &dishes.collect(),
            macros(&i["target"]),
            i["empty"] == true,
            day_of(&i["monday"]),
        );
        let class = got.as_ref().err().map(|e| match e {
            Refusal::NoTarget => "no_target",
            Refusal::WeekNotEmpty => "week_not_empty",
            Refusal::NothingToPick => "no_pool",
        });
        assert_eq!(class, out["class"].as_str());
        let got = got.unwrap_or_default();
        assert_eq!(got.len(), list(&out["meals"]).len());
        // The page writes the rows of the variation, in order.
        let variations = list(&i["plan"]).iter().flat_map(|k| list(&k["Variations"]));
        let variations: HashMap<_, _> = variations.map(|v| (int(&v["ID"]), v)).collect();
        for (at, (meal, want)) in got.iter().zip(list(&out["meals"])).enumerate() {
            assert_eq!(meal.day as i64, int(&want["day"]));
            assert_eq!(meal.name, want["name"]);
            let order = got[..at].iter().filter(|m| m.day == meal.day).count();
            assert_eq!(order as i64, int(&want["order"]));
            let rows = list(&variations[&meal.variation]["Items"]);
            assert_eq!(rows.len(), list(&want["foods"]).len());
            for (row, want) in rows.iter().zip(list(&want["foods"])) {
                assert_eq!(row["RecipeID"].as_i64(), want["recipe"].as_i64());
                assert_eq!(row["IngredientID"].as_i64(), want["ingredient"].as_i64());
                assert_eq!(row["Quantity"], want["quantity"]);
            }
        }
    });
    vectors("app.buildStatsView", |i, out| {
        let week = |w: &Value| stats::Week {
            monday: day_of(&w["Start"]),
            total: macros(&w["Total"]),
            days_logged: int(&w["DaysLogged"]) as usize,
            cheats: int(&w["Cheats"]) as usize,
            // The vectors have past weeks only (DV-58).
            days_passed: 7,
            adherence: (w["Planned"] == true).then(|| float(&w["Adherence"])),
            workouts: int(&w["Workouts"]) as usize,
            workout_kcal: float(&w["WorkoutKcal"]),
            water_ml: int(&w["WaterML"]),
        };
        let weeks: Vec<_> = list(&i["weeks"]).iter().map(week).collect();
        let report = list(&i["report"]).iter();
        let report = tdee::Report {
            estimated: 0.0,
            confidence: 0,
            by_formula: 0.0,
            weeks: report
                .map(|w| (day_of(&w["WeekStart"]), measured(w)))
                .collect(),
            over_target: 0.0,
        };
        let summary = stats::Summary::new(&weeks);
        same(summary.kcal.unwrap_or_default(), &out["avgDayKcal"]);
        let shown = |v: Option<f64>, digits| {
            v.map_or("—".to_owned(), |v| {
                if digits == 0 {
                    Lang::En.num(v)
                } else {
                    Lang::En.dec(v, digits)
                }
            })
        };
        assert_eq!(shown(summary.kcal, 0), out["tiles"][0]);
        // DV-59: Go takes these two means over the weeks with meals, the new app over the weeks
        // from the first record on.
        let recorded = |w: &stats::Week| w.days_logged > 0 || w.workouts > 0 || w.cheats > 0;
        let since = weeks.iter().position(recorded);
        let n = since.map_or(0, |first| weeks.len() - first);
        if n != weeks.iter().filter(|w| w.days_logged > 0).count() {
            let n = n as f64;
            let workouts: usize = weeks.iter().map(|w| w.workouts).sum();
            let cheats: usize = weeks.iter().map(|w| w.cheats).sum();
            assert_eq!(summary.workouts, Some(workouts as f64 / n));
            assert_eq!(summary.cheats, Some(cheats as f64 / n));
        } else {
            assert_eq!(shown(summary.workouts, 1), out["tiles"][2]);
            assert_eq!(shown(summary.cheats, 1), out["tiles"][3]);
        }
        assert_eq!(shown(summary.water_l, 1), out["tiles"][4]);

        let charts = &out["charts"];
        for (at, week) in weeks.iter().enumerate() {
            let row = &out["rows"][weeks.len() - 1 - at];
            same_macros(week.per_day(), &row["PerDay"]);
            let [protein, carbs, fat] = week.energy_per_day();
            same(protein, &charts["Prot"][at]);
            same(carbs, &charts["Carb"][at]);
            same(fat, &charts["Fat"][at]);
            same(week.water_l_per_day(), &charts["Water"][at]);
            let kcal = week.measured_kcal(&report);
            assert_eq!(kcal.is_some(), charts["TDEE"][at].is_string());
            same(kcal.unwrap_or_default(), &charts["TDEE"][at]);
        }
    });
    vectors("app.weightTrend", |i, out| {
        let span = SignedDuration::from_secs(int(&i["seconds"]));
        let got = tdee::weight_trend(lang(i), float(&i["delta"]), span);
        assert_eq!(got, text(out));
    });
    vectors("app.formatOptFloat", |i, out| {
        let v = float(&i["v"]);
        let got = profile::field(Lang::En, v);
        let go: f64 = text(out).parse().unwrap();
        if go == v || go.is_nan() && v.is_nan() {
            assert_eq!(got, text(out));
        } else {
            // DV-61: where Go loses digits, the number is shown in full.
            assert_eq!(got.parse::<f64>().map(f64::to_bits), Ok(v.to_bits()));
        }
    });
    vectors("db.validPerson", |i, out| {
        let got = household::person_name(text(&i["name"]), float(&i["kcal"]));
        assert_eq!(got.is_some(), out["ok"]);
        assert!(got.is_none_or(|name| name == out["name"]));
    });
}

#[test]
fn the_gates_match_the_oracle() {
    let expires = |v: &Value| v.as_str().map(|at| at.parse().unwrap());
    vectors("domain.Subscription.IsActive", |i, out| {
        let (sub, now) = (&i["subscription"], text(&i["now"]).parse().unwrap());
        let status = string(&sub["Status"]);
        assert_eq!(is_active(status, expires(&sub["ExpiresAt"]), now), *out);
    });
    vectors("app.HasFeature", |i, out| {
        let now = "2026-03-04T12:00:00Z".parse().unwrap();
        let user = i["userEmail"].as_str();
        let owner = user.is_some_and(|email| is_owner(email, text(&i["ownerEmail"])));
        let feature = &i["feature"];
        let feature = feature.is_object().then(|| Feature {
            enabled: feature["Enabled"] == true,
            premium: feature["IsPremium"] == true,
        });
        let sub = &i["subscription"];
        let active = is_active(string(&sub["Status"]), expires(&sub["ExpiresAt"]), now);
        let read = |table: &str| i["dbError"] != table;
        let got = has_feature(
            i["premiumEnabled"] == true,
            owner,
            read("features").then_some(feature).ok_or(Unreadable),
            user.map(|_| read("subscriptions").then_some(active).ok_or(Unreadable)),
        );
        // DV-31: where Go opens because the database does not answer, this closes.
        let asked = i["premiumEnabled"] == true && !owner;
        let premium = feature.is_some_and(|f| f.enabled && f.premium) && user.is_some();
        let unanswered = asked && (!read("features") || premium && !read("subscriptions"));
        assert_eq!(got, !unanswered && *out == true);
        assert!(!unanswered || *out == true);
    });
}

fn reminder(v: &Value) -> Reminder {
    Reminder {
        id: int(&v["ID"]),
        kind: match text(&v["Kind"]) {
            "water" => Kind::Water,
            "gym" => Kind::Gym,
            "meals" => Kind::Meals,
            _ => Kind::Custom,
        },
        title: string(&v["Title"]).to_owned(),
        enabled: v["Enabled"] == true,
        start: string(&v["Start"]).to_owned(),
        end: string(&v["End"]).to_owned(),
        every_min: int(&v["EveryMin"]),
        days: int(&v["Days"]),
        lead_min: int(&v["LeadMin"]),
        skip_done: v["SkipDone"] == true,
    }
}

#[test]
fn reminders_match_the_oracle() {
    vectors("notify.InQuiet", |i, out| {
        let at = date::parse_clock(text(&i["at"])).unwrap();
        let got = reminders::is_quiet(at, text(&i["from"]), text(&i["to"]));
        assert_eq!(got, *out);
    });
    vectors("db.validReminder", |i, out| {
        assert_eq!(reminder(&i["reminder"]).is_valid(), *out);
    });
    let zones = tz::TimeZoneDatabase::bundled();
    vectors("notify.Due", |i, out| {
        let zone = match text(&i["zone"]) {
            "UTC" => TimeZone::UTC,
            name => zones.get(name).unwrap(),
        };
        let now = Timestamp::from_second(int(&i["now"])).unwrap();
        let meals = list(&i["meals"]).iter().map(|m| MealSlot {
            id: int(&m["ID"]),
            name: text(&m["Name"]).to_owned(),
            start: text(&m["Start"]).to_owned(),
            note: string(&m["Note"]).to_owned(),
        });
        let water = &i["water"];
        let muted = i["muted"].as_object().into_iter().flatten();
        let moment = Moment {
            now: now.to_zoned_datetime(zone),
            window: SignedDuration::from_secs(int(&i["window"])),
            lang: lang(i),
            meals: meals.collect(),
            // Go does not look at them (DV-64).
            meals_tomorrow: Vec::new(),
            muted: muted.map(|(name, _)| name.clone()).collect(),
            water: water.is_object().then(|| WaterState {
                total_ml: whole(&water["Total"]),
                target_ml: whole(&water["Target"]),
                last: water["Last"].as_str().map(|at| at.parse().unwrap()),
            }),
        };
        let got = reminders::due(&reminder(&i["reminder"]), &moment);
        assert_eq!(got.len(), list(out).len());
        for (got, want) in got.iter().zip(list(out)) {
            // DV-65: the key of Go, then the time set.
            let key = text(&want["Key"]);
            let key = match key.split(':').collect::<Vec<_>>()[..] {
                ["gym" | "custom", ..] => format!("{key}:{}", text(&i["reminder"]["Start"])),
                ["meal", id, _] => {
                    let mut meals = list(&i["meals"]).iter();
                    let meal = meals.find(|m| int(&m["ID"]).to_string() == id).unwrap();
                    format!("{key}:{}", text(&meal["Start"]))
                }
                _ => key.to_owned(),
            };
            assert_eq!(got.key, key);
            let want = &want["Message"];
            assert_eq!(got.title, string(&want["Title"]));
            assert_eq!(got.body, string(&want["Body"]));
            assert_eq!(got.tag, string(&want["Tag"]));
        }
    });
    vectors("demo.NextNightly", |i, out| {
        let got = demo::next_nightly(text(&i["now"]).parse().unwrap()).unwrap();
        assert_eq!(got.to_string(), text(out));
    });
}

#[test]
fn versions_and_photos_match_the_oracle() {
    vectors("updates.IsRelease", |i, out| {
        assert_eq!(version::is_release(text(&i["version"])), *out);
    });
    vectors("updates.newer", |i, out| {
        assert_eq!(version::is_newer(text(&i["a"]), text(&i["b"])), *out);
    });
    let side = |v: &Value| u32::try_from(int(v)).unwrap();
    vectors("photo.fit", |i, out| {
        let (w, h) = photo::fit(side(&i["w"]), side(&i["h"]), side(&i["limit"]));
        assert_eq!((w, h), (side(&out[0]), side(&out[1])));
    });
    vectors("photo.span", |i, out| {
        let (from, to) = photo::span(side(&i["i"]), side(&i["n"]), side(&i["m"]));
        assert_eq!((from, to), (side(&out[0]), side(&out[1])));
    });
}

#[test]
fn texts_of_products_match_the_oracle() {
    vectors("off.NormalizeBarcode", |i, out| {
        let got = off::barcode(text(&i["input"]));
        assert_eq!(got.is_some(), out["ok"]);
        assert!(got.is_none_or(|code| code == out["code"]));
    });
    vectors("off.buildFTSMatch", |i, out| {
        let got = off::search_query(text(&i["text"]));
        assert_eq!(got.unwrap_or_default(), text(out));
    });
    vectors("off.ThumbURL", |i, out| {
        let got = off::thumb_url(text(&i["url"]));
        assert_eq!(got.unwrap_or_default(), text(out));
    });
    vectors("off.FrontImageURL", |i, out| {
        let got = off::front_image_url(text(&i["barcode"]), text(&i["lang"]), text(&i["rev"]));
        assert_eq!(got.unwrap_or_default(), text(out));
    });
    vectors("db.NormalizeOFFName", |i, out| {
        assert_eq!(ingredient::imported_name(text(&i["name"])), text(out));
    });
    vectors("db.NormalizeOFFBrand", |i, out| {
        let got = ingredient::imported_brand(text(&i["brand"]));
        assert_eq!(got.as_deref(), out.as_str());
    });
    vectors("off.significantWords", |i, out| {
        let first: Vec<_> = list(out).iter().take(2).map(text).collect();
        let got = ingredient::search_for(text(&i["text"]));
        assert_eq!(got.unwrap_or_default(), first.join(" "));
        for word in list(out) {
            // Every word finds the product, and only with complete numbers.
            let per_100 = Macros::default();
            let name = (text(&i["text"]), "", per_100);
            let word = (text(word), "", per_100);
            assert!(ingredient::is_match(name, word, true));
            assert!(!ingredient::is_match(name, word, false));
        }
    });
    vectors("db.Ingredients.Update", |i, out| {
        let facts = |v: &Value| {
            let i = ingredient(v);
            Facts {
                name: i.name,
                brand: string(&v["Brand"]).to_owned(),
                unit: i.unit,
                per_100: i.per_100,
                unit_weight_g: i.unit_weight_g,
                micros: [
                    "FiberPer100",
                    "SugarsPer100",
                    "SaturatedFatPer100",
                    "SodiumPer100",
                ]
                .map(|name| optional(&v[name])),
            }
        };
        let (old, new) = (facts(&i["old"]), facts(&i["new"]));
        assert_eq!(old.same_as(&new), out["aligned"]);
        let pieces = float(&i["pieces"]);
        let weight = ingredient::pieces_to_weight(pieces, old.unit_weight_g, new.unit_weight_g);
        same(weight.unwrap_or(pieces), &out["quantity"]);
        let unit = weight.map_or("pz".to_owned(), |_| new.unit.to_string());
        assert_eq!(unit, out["unit"]);
    });
}

#[test]
fn synchronisation_matches_the_oracle() {
    let names =
        |deltas: &[off_sync::Delta]| -> Value { deltas.iter().map(|d| d.name.as_str()).collect() };
    vectors("off.pendingDeltas", |i, out| {
        let (index, high) = (off_sync::index(text(&i["index"])), int(&i["highWater"]));
        assert_eq!(names(&index), out["index"]);
        let got = off_sync::pending(&index, high);
        assert_eq!(got.is_some(), out["ok"]);
        assert_eq!(names(got.as_deref().unwrap_or_default()), out["pending"]);
        let (all, hole) = off_sync::pending_after_bootstrap(&index, high);
        assert_eq!(hole, out["ok"] == false);
        if hole {
            let from_oldest = off_sync::pending(&index, int(&out["oldest"]));
            assert_eq!(all, from_oldest.unwrap_or_default());
        }
    });
    vectors("off.bootstrapReason", |i, out| {
        let now: Timestamp = "2026-03-04T12:00:00Z".parse().unwrap();
        let hours = int(&i["hours"]);
        let state = off_sync::State {
            last_synced: None,
            last_bootstrap: (hours >= 0).then(|| now - SignedDuration::from_hours(hours)),
            high_water: (i["highWater"] == true).then_some(now),
            parser_version: int(&i["version"]),
        };
        let want = match text(out) {
            "" => None,
            "forced" => Some(Reason::Forced),
            "no bootstrap yet" => Some(Reason::NeverDone),
            "parser version changed" => Some(Reason::NewParser),
            _ => Some(Reason::TooOld),
        };
        let got = off_sync::bootstrap_reason(&state, i["forced"] == true, now);
        assert_eq!(got, want);
    });
}

#[test]
fn plugins_match_the_oracle() {
    vectors("stores.CleanURL", |i, out| {
        let got = stores::clean_url(text(&i["url"]), i["private"] == true);
        assert_eq!(got.is_some(), out["ok"]);
        assert_eq!(got.unwrap_or_default(), out["url"]);
    });
    let class = |e: Option<&BadAnswer>| {
        e.map(|e| match e {
            BadAnswer::Malformed => "malformed",
            BadAnswer::BadProduct => "bad_product",
        })
    };
    let answer = |i: &Value| json::parse(text(&i["body"])).ok_or(BadAnswer::Malformed);
    vectors("stores.Client.Product", |i, out| {
        let got = answer(i).and_then(|v| stores::product(&v, text(&i["id"])));
        assert_eq!(class(got.as_ref().err()), out["class"].as_str());
        let (Ok(got), want) = (got, &out["product"]) else {
            return;
        };
        assert_eq!(got.id, want["ID"]);
        assert_eq!(got.name, want["Name"]);
        assert_eq!(got.brand, string(&want["Brand"]));
        assert_eq!(got.currency, want["Currency"]);
        assert_eq!(got.available, want["Available"]);
        assert_eq!(got.price_cents.is_some(), want["HasPrice"]);
        assert_eq!(got.price_cents.unwrap_or(0), want["PriceCents"]);
        let size = got.size.map(|(q, unit)| (q, unit.to_string()));
        let (size, unit) = size.unwrap_or_default();
        same(size, &want["SizeQty"]);
        assert_eq!(unit, string(&want["SizeUnit"]));
        let bits = |v: Option<f64>| v.map(f64::to_bits);
        let same_optional = |got, name| assert_eq!(bits(got), bits(optional(&want[name])));
        same_optional(got.unit_weight_g, "UnitWeightG");
        assert_eq!(got.nutrition.is_some(), want["HasNutrition"]);
        if let Some(n) = got.nutrition {
            same_macros(n.macros, want);
            same_optional(n.fiber, "Fiber");
            same_optional(n.sugars, "Sugars");
            same_optional(n.saturated_fat, "SaturatedFat");
            same_optional(n.sodium, "Sodium");
        }
    });
    vectors("stores.Client.Search", |i, out| {
        let got = answer(i).and_then(|v| stores::search(&v));
        assert_eq!(class(got.as_ref().err()), out["class"].as_str());
        let got = got.unwrap_or_default().into_iter();
        let got: Value = got.map(|p| format!("{}|{}", p.id, p.name)).collect();
        assert_eq!(got, out["products"]);
    });
    vectors("stores.Client.Availability", |i, out| {
        let got = answer(i).and_then(|v| stores::availability(&v)).unwrap();
        let want = out["products"].as_object().unwrap();
        assert_eq!(got.len(), want.len());
        for (id, want) in want {
            assert_eq!(got[id].available, want["Available"]);
            assert_eq!(got[id].price_cents.is_some(), want["HasPrice"]);
            assert_eq!(got[id].price_cents.unwrap_or(0), want["PriceCents"]);
        }
    });
}

#[test]
fn recipe_pages_match_the_oracle() {
    vectors("html.UnescapeString", |i, out| {
        assert_eq!(nutreek_domain::html::unescape(text(&i["text"])), text(out));
    });
    vectors("recipeimport.Parse", |i, out| {
        let got = recipe_page::parse(text(&i["page"]).as_bytes());
        assert_eq!(got.is_some(), out["found"]);
        let (Some(got), want) = (got, &out["recipe"]) else {
            return;
        };
        assert_eq!(got.name, string(&want["Name"]));
        assert_eq!(got.description, string(&want["Description"]));
        assert_eq!(got.servings, want["Servings"]);
        let want: Vec<_> = list(&want["Ingredients"]).iter().map(text).collect();
        assert_eq!(got.ingredients, want);
    });
}
