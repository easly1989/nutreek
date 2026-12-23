//! What the business rules promise for any input: section 3 of docs/porting-plan/05.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use nutreek_domain::nutrition::*;
use nutreek_domain::off_sync::{Delta, pending, pending_after_bootstrap};
use nutreek_domain::planner::{Slot, Variation, generate, generate_day};
use nutreek_domain::premium::{Feature, has_feature, is_active};
use nutreek_domain::replacement::{Candidate, Replacement, rank};
use nutreek_domain::shopping::{Answer, Needs, Row, RowKey, check_before_shopping, typed_unit};
use nutreek_domain::stores::{self, Measure};
use nutreek_domain::tdee::{self, WeighIn, interpolate_weight};
use nutreek_domain::{
    body, demo, household, json, mail, off, photo, recipe_page, version, workout,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

/// Equal but for the rounding of a few additions.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

fn all(m: Macros) -> [f64; 4] {
    [m.kcal, m.protein, m.carbs, m.fat]
}

fn macros() -> impl Strategy<Value = Macros> {
    (0.0..900.0, 0.0..100.0, 0.0..100.0, 0.0..100.0).prop_map(|(kcal, protein, carbs, fat)| {
        Macros {
            kcal,
            protein,
            carbs,
            fat,
        }
    })
}

fn ingredient() -> impl Strategy<Value = Ingredient> {
    let weight = option::of(0.1..500.0);
    (1i64..8, "[a-c]{1,2}", macros(), weight).prop_map(|(id, name, per_100, unit_weight_g)| {
        Ingredient {
            id,
            name,
            unit: Unit::Gram,
            per_100,
            unit_weight_g,
        }
    })
}

fn item() -> impl Strategy<Value = MealItem> {
    let row = (ingredient(), 0.0..500.0, any::<bool>());
    let row = row.prop_map(|(ingredient, quantity, pieces)| RecipeRow {
        ingredient,
        quantity,
        pieces,
    });
    let recipe = (0i64..4, vec(row, 0..3)).prop_map(|(servings, rows)| Food::Recipe {
        recipe: Recipe {
            id: 1,
            name: String::new(),
            servings,
            rows,
        },
        customizations: None,
    });
    let food = prop_oneof![ingredient().prop_map(Food::Ingredient), recipe];
    (food, 0.0..1000.0, any::<bool>(), any::<bool>()).prop_map(
        |(food, quantity, pieces, owner_skip)| MealItem {
            id: 0,
            food,
            quantity,
            pieces,
            owner_skip,
        },
    )
}

fn week() -> impl Strategy<Value = [Vec<Meal>; 7]> {
    let meal = (vec(item(), 0..4), vec(item(), 0..2)).prop_map(|(items, cheats)| Meal {
        id: 0,
        name: String::new(),
        start_time: String::new(),
        end_time: String::new(),
        is_reminder: false,
        note: String::new(),
        items,
        cheats,
    });
    proptest::array::uniform7(vec(meal, 0..3))
}

fn slots() -> impl Strategy<Value = Vec<Slot>> {
    vec(vec(macros(), 0..5), 0..6).prop_map(|slots| {
        let slot = |(at, variations): (usize, Vec<Macros>)| Slot {
            name: at.to_string(),
            variations: (0..)
                .zip(variations)
                .map(|(id, macros)| Variation { id, macros })
                .collect(),
        };
        slots.into_iter().enumerate().map(slot).collect()
    })
}

/// What was picked, as places.
fn places(day: &[nutreek_domain::planner::Selection]) -> Vec<(String, i64)> {
    let place = |s: &nutreek_domain::planner::Selection| (s.slot.to_owned(), s.variation.id);
    day.iter().map(place).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..Default::default() })]

    #[test]
    fn macros_are_sound(week in week(), i in ingredient(), a in 0.0..1e5, b in 0.0..1e5, pieces: bool) {
        prop_assert!(all(week_total(&week)).iter().all(|v| v.is_finite() && *v >= 0.0));
        let [less, more] = [f64::min(a, b), f64::max(a, b)].map(|q| all(i.macros(i.grams(q, pieces))));
        prop_assert!(less.iter().zip(more).all(|(less, more)| *less <= more));
    }

    #[test]
    fn a_workout_burns_a_rounded_amount(per_hour in 0.0..5000.0, minutes in 0i64..1440, kg in 0.0..500.0) {
        let kcal = workout::workout_kcal(per_hour, minutes, kg);
        prop_assert!(kcal.is_finite() && kcal >= 0.0);
        prop_assert_eq!(kcal, (kcal * 10.0).round() / 10.0);
    }

    #[test]
    fn indices_are_finite(kg in 20.0..500.0, cm in 50.0..280.0, birth in 1900i64..2026, code in "[a-z_]{0,8}") {
        let sex = body::Sex::parse("female");
        if body::can_compute_indices(Some(kg), Some(cm), Some(birth), sex, 2026) {
            let bmr = body::bmr(kg, cm, 2026 - birth, sex);
            prop_assert!(body::bmi(kg, cm).is_finite() && bmr.is_finite());
            prop_assert!(body::tdee(bmr, body::activity_factor(&code)).is_finite());
        }
    }

    #[test]
    fn the_estimate_stays_in_the_range_of_its_weeks(weeks in vec((0.0..5000.0, 40.0..150.0, -2.0..2.0), 0..12)) {
        let weeks = weeks.into_iter().map(|(avg_kcal, start_weight, change)| tdee::Week {
            avg_kcal,
            start_weight,
            end_weight: start_weight + change,
        });
        let weeks: Vec<_> = weeks.collect();
        let used = weeks.iter().map(|w| tdee::estimate(*w));
        let used: Vec<_> = used.filter(|t| *t > 500.0 && *t < 8000.0).collect();
        let (mean, confidence) = tdee::estimate_from_history(&weeks);
        prop_assert_eq!(usize::from(confidence), (used.len() * 25).min(100));
        if let (Some(low), Some(high)) = (used.iter().copied().reduce(f64::min), used.iter().copied().reduce(f64::max)) {
            prop_assert!(mean >= low - 1e-6 && mean <= high + 1e-6);
        }
    }

    #[test]
    fn a_weight_stays_between_its_neighbours(logs in vec((0i64..10_000_000, 40.0..150.0), 1..8), at in 0i64..10_000_000) {
        let time = |s| Timestamp::from_second(s).unwrap().to_zoned_datetime(TimeZone::UTC);
        let weigh_ins: Vec<_> = logs.iter().map(|(s, kg)| WeighIn { at: time(*s), kg: *kg }).collect();
        let got = interpolate_weight(&weigh_ins, &time(at));
        // The nearest before and the nearest after, or the only side there is.
        let side = |after: bool| {
            let on_side = logs.iter().filter(move |(s, _)| if after { *s >= at } else { *s <= at });
            let nearest = on_side.clone().map(|(s, _)| (s - at).abs()).min();
            on_side.filter(move |(s, _)| Some((s - at).abs()) == nearest).map(|(_, kg)| *kg)
        };
        // A weight of that day, the first one, comes before the nearest.
        if let Some((_, kg)) = logs.iter().find(|(s, _)| s / 86_400 == at / 86_400) {
            prop_assert_eq!(got, *kg);
            return Ok(());
        }
        let near: Vec<_> = side(false).chain(side(true)).collect();
        let low = near.iter().copied().fold(f64::INFINITY, f64::min);
        let high = near.iter().copied().fold(0.0, f64::max);
        prop_assert!(got >= low - 1e-9 && got <= high + 1e-9, "{} not in {}..{}", got, low, high);
    }

    #[test]
    fn scores_and_streaks_have_limits(week in week(), scores in vec(0.0..=100.0, 0..60), limit in 0.0..100.0) {
        let days: Vec<_> = week.iter().map(|day| adherence(day)).collect();
        prop_assert!(days.iter().all(|d| (0.0..=100.0).contains(&d.score)));
        prop_assert!((0.0..=100.0).contains(&week_score(&days)));
        prop_assert!(streak(&scores, limit) <= scores.len());
    }

    #[test]
    fn replacements_are_in_order(current in macros(), id in 1i64..8, foods in vec((ingredient(), any::<bool>()), 0..12), limit in 0usize..6) {
        let candidates = || foods.iter().map(|(ingredient, same_category)| Candidate { ingredient, same_category: *same_category });
        let all = rank(current, 100.0, id, candidates(), 0);
        prop_assert_eq!(all.len(), foods.iter().filter(|(i, _)| i.id != id).count());
        prop_assert!(all.iter().all(|r| r.candidate.ingredient.id != id));
        let key = |r: &Replacement| (!r.candidate.same_category, r.distance, r.candidate.ingredient.name.clone());
        prop_assert!(all.is_sorted_by_key(key));
        let few = rank(current, 100.0, id, candidates(), limit);
        prop_assert_eq!(few.len(), if limit == 0 { all.len() } else { limit.min(all.len()) });
    }

    #[test]
    fn a_day_has_one_choice_per_slot(slots in slots(), target in macros(), seed: i64) {
        let day = places(&generate_day(&slots, target, seed));
        let usable = slots.iter().filter(|s| !s.variations.is_empty());
        prop_assert!(day.iter().map(|(slot, _)| slot).eq(usable.map(|s| &s.name)));
        for (slot, variation) in &day {
            let slot = slots.iter().find(|s| s.name == *slot).unwrap();
            prop_assert!(slot.variations.iter().any(|v| v.id == *variation));
        }
        prop_assert_eq!(&day, &places(&generate_day(&slots, target, seed)));
        // A day does not depend on what the others hold.
        let alone = generate(&[&[], &slots], target, seed);
        let with_others = generate(&[&slots, &slots], target, seed);
        prop_assert_eq!(places(&alone[1]), places(&with_others[1]));
    }

    #[test]
    fn needs_count_each_row_once(week in week(), ratio in 0.2..5.0) {
        let mut want = BTreeMap::<i64, f64>::new();
        for item in week.iter().flatten().filter(|m| m.cheats.is_empty()).flat_map(|m| &m.items) {
            if item.owner_skip {
                continue;
            }
            if let Some(i) = item.ingredient() {
                *want.entry(i.id).or_default() += i.grams(item.quantity, item.pieces);
            }
            for (i, grams) in item.scaled_ingredients() {
                *want.entry(i.id).or_default() += grams;
            }
        }
        let none = BTreeMap::new();
        let owner = Needs::new([&week], &[], &none);
        prop_assert!(owner.totals.keys().eq(want.keys()));
        prop_assert!(owner.totals.values().zip(want.values()).all(|(a, b)| close(*a, *b)));

        let people = [(5, household::Person { ratio, quantities: HashMap::new(), skipped: HashSet::new() })];
        let both = Needs::new([&week], &people, &none);
        prop_assert_eq!(&both, &Needs::new([&week], &people, &none));
        for (id, total) in &both.totals {
            prop_assert!(close(both.shares[id].values().sum(), *total));
            prop_assert!(*total >= owner.totals.get(id).copied().unwrap_or(0.0));
        }
    }

    /// Also when the merges go round in a loop.
    #[test]
    fn merges_end_and_lose_nothing(week in week(), merges in proptest::collection::btree_map(1i64..8, 1i64..8, 0..8)) {
        let before = Needs::new([&week], &[], &BTreeMap::new());
        let after = Needs::new([&week], &[], &merges);
        prop_assert!(close(before.totals.values().sum(), after.totals.values().sum()));
    }

    #[test]
    fn a_check_never_raises_a_quantity(
        rows in vec((ingredient(), 0.0..2000.0, option::of("g|ml|pz")), 0..5),
        answers in vec(("[iu][1-7]", "have|some|need|other", -1.0..3000.0, "g|ml|pz|"), 0..5),
    ) {
        let rows = rows.into_iter().map(|(i, q, manual)| {
            let id = i.id;
            Row {
                key: if manual.is_some() { RowKey::Manual(id) } else { RowKey::Ingredient(id) },
                id,
                name: i.name.clone(),
                quantity: Some((q, manual.as_deref().map_or(Measure::Unit(i.unit), typed_unit))),
                ingredient: manual.is_none().then_some(i),
                checked: false,
                ignored: false,
                category: None,
            }
        });
        let rows: Vec<_> = rows.collect();
        let answers = answers.iter().map(|(key, state, have, unit)| Answer { key, state, have: *have, unit });
        let answers: Vec<_> = answers.collect();
        for change in check_before_shopping(&rows, &answers).unwrap_or_default() {
            let row = rows.iter().find(|r| r.key == change.key).unwrap();
            if let Some(q) = change.quantity {
                prop_assert!(q > 0.0 && q <= row.quantity.unwrap().0);
            }
        }
    }

    #[test]
    fn packs_are_enough_and_no_more(need in 0.001..1e5, size in 0.1..5000.0, cents in 0i64..100_000) {
        let pack = (size, Measure::Unit(Unit::Gram));
        let (total, packs) = stores::estimate(need, Unit::Gram, None, pack, cents).unwrap();
        prop_assert!(packs >= 1);
        prop_assert_eq!(total, packs * cents);
        let slack = 1e-9 * size + 1e-9 * need;
        prop_assert!(packs as f64 * size >= need - slack);
        prop_assert!(packs == 1 || (packs - 1) as f64 * size < need + slack);
    }

    #[test]
    fn household_portions_are_whole_steps(person in 0.0..6000.0, base in 0.0..6000.0, q in 0.0..5000.0, step in prop_oneof![Just(0.25), Just(0.5), Just(1.0), Just(5.0)]) {
        let ratio = household::ratio(person, base);
        prop_assert!(ratio.is_finite() && (ratio > 0.0 || person <= 0.0));
        let got = household::round_to(q, step);
        prop_assert_eq!(got / step, (got / step).round());
        prop_assert!(got >= step || (q == 0.0 && got == 0.0));
        prop_assert_eq!(household::ratio(0.0, base), 1.0);
        prop_assert_eq!(household::ratio(person, 0.0), 1.0);
    }

    #[test]
    fn the_premium_gate_holds(owner: bool, enabled: bool, premium: bool, active: bool) {
        let feature = Ok(Some(Feature { enabled, premium }));
        prop_assert!(has_feature(false, owner, feature, Some(Ok(active))));
        prop_assert!(enabled || has_feature(true, owner, feature, Some(Ok(active))) == owner);
    }

    #[test]
    fn expired_stays_expired(end in 0i64..4_000_000_000, now in 0i64..4_000_000_000, later in 0i64..4_000_000_000) {
        let [end, now, after] = [end, now, now + later].map(|s| Timestamp::from_second(s).unwrap());
        prop_assert!(is_active("active", Some(end), now) || !is_active("active", Some(end), after));
        prop_assert!(!is_active("active", Some(end), end));
    }

    /// The words are letters and digits inside quotes: nothing typed can be an operator.
    #[test]
    fn a_search_is_only_quoted_words(typed in "(\\PC|[\"*:^()+ -]|NOT|OR|NEAR){0,12}") {
        for word in off::search_query(&typed).iter().flat_map(|q| q.split(' ')) {
            let word = word.strip_prefix('"').and_then(|w| w.strip_suffix("\"*"));
            prop_assert!(word.is_some_and(|w| !w.is_empty() && !w.contains(['"', '*'])));
        }
    }

    #[test]
    fn a_barcode_is_stable(typed in "[ 0-9]{0,15}|[0-9]{8}|[0-9]{12,13}") {
        if let Some(code) = off::barcode(&typed) {
            prop_assert_eq!(off::barcode(&code), Some(code.clone()));
        }
    }

    #[test]
    fn deltas_leave_no_hole(ends in vec((0i64..30, 1i64..8), 0..10), high in 0i64..30) {
        let index = ends.iter().map(|(from, long)| Delta { name: String::new(), from: *from, to: from + long });
        let index: Vec<_> = index.collect();
        if let Some(deltas) = pending(&index, high) {
            let mut reached = high;
            for d in &deltas {
                prop_assert!(d.from <= reached && d.to > reached);
                reached = d.to;
            }
            prop_assert!(index.iter().all(|d| d.to <= reached));
        }
        prop_assert_eq!(pending_after_bootstrap(&index, high).1, pending(&index, high).is_none());
    }

    #[test]
    fn photo_sizes_have_limits(w in 1u32..=u32::MAX, h in 1u32..=u32::MAX, limit in 1u32..=1200, i in 0u32..1200) {
        let (fw, fh) = photo::fit(w, h, limit);
        prop_assert!((1..=limit).contains(&fw) && (1..=limit).contains(&fh));
        let (x, y, side) = photo::crop(w, h);
        prop_assert!(side >= 1 && x + side <= w && y + side <= h);
        let i = i % limit;
        let (from, to) = photo::span(i, limit, w);
        prop_assert!(from < to && to <= w, "{}..{} of {}", from, to, w);
    }

    #[test]
    fn newer_goes_one_way(a in "v[0-2]\\.[0-2]\\.[0-2](-rc[12])?(\\+b)?", b in "v[0-2]\\.[0-2]\\.[0-2](-rc[12])?|\\PC{0,6}") {
        prop_assert!(!(version::is_newer(&a, &b) && version::is_newer(&b, &a)));
        prop_assert!(!version::is_newer(&a, &a));
        prop_assert!(!version::is_release("v1.-2.3"));
    }

    #[test]
    fn the_next_night_is_later(now in 0i64..4_000_000_000) {
        let now = Timestamp::from_second(now).unwrap();
        let next = demo::next_nightly(now).unwrap();
        prop_assert!(next > now && next.duration_since(now) <= SignedDuration::from_hours(24));
        prop_assert_eq!(next.to_zoned_datetime(TimeZone::UTC).hour(), 3);
    }

    #[test]
    fn a_subject_has_one_line(before in "\\PC{0,5}", after in "\\PC{0,5}", end in "\r|\n|\r\n") {
        let subject = format!("{before}{end}{after}");
        prop_assert!(!mail::is_subject(&subject));
    }

    /// Pages, answers and addresses come from anyone.
    #[test]
    fn outside_text_never_panics(
        page in vec(any::<u8>(), 0..60),
        parts in vec("<script type=\"application/ld\\+json\">|</script>|\\{\"@type\":\"Recipe\"|\"recipeYield\":|\"id\":\"x\"|\"name\":|\"price\":|\"size\":|[0-9]{1,4}|1e999|\\[|\\]|\\{|\\}|,|\"|&#?x?[0-9a-z]{0,6};?|\\\\u[dD][89a-f]00|\\PC", 0..25),
        url in "(https?:)?//?(\\PC|[@:/?#%\\[\\]]|%[0-9a-f]{2}|shop|\\.test|images\\.openfoodfacts\\.org/images/){0,8}",
    ) {
        recipe_page::parse(&page);
        let text = parts.concat();
        recipe_page::parse(text.as_bytes());
        recipe_page::parse(format!("<script type=\"application/ld+json\">{text}</script>").as_bytes());
        if let Some(answer) = json::parse(&text) {
            let _ = (stores::product(&answer, "x"), stores::search(&answer), stores::availability(&answer));
        }
        off::thumb_url(&url);
        if let Some(clean) = stores::clean_url(&url, false) {
            prop_assert!(clean.len() >= "https://".len() && clean[..8].eq_ignore_ascii_case("https://"));
            prop_assert_eq!(stores::clean_url(clean, false), Some(clean));
        }
    }
}
