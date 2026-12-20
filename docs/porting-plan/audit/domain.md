# Nutreek domain and business-logic audit (porting input)

Scope: `internal/domain, service, macros, tdee, planner, profile, household, stores, off, recipeimport, photo, notify, mailer, updates, demo`. Worktree `hermes-porting-audit`, Go module `github.com/amon2126/nutreek`. HTTP/UI (`internal/app`, `web`) and DB (`internal/db`) belong to other audits and are only referenced where a rule lives there.

Method: every rule below was read in source. `go test` on the 13 packages of the scope was run once (all `ok`; macros, tdee, planner, profile, household, notify, off, photo, updates, mailer, recipeimport, stores, demo). `internal/service` and `internal/domain` have no test files. Anything not read or inferred is marked *unverified* or *guess*. Conventions: all money is integer cents; all nutrition is `float64` and unrounded inside the logic packages (rounding only at display); weeks start on Monday (day 0 = Monday); times are `time.Time` with explicit zones only in `notify`.

## 1. Module map

Import graph between internal packages (from `import` statements; `app` and `cmd/nutreek` import everything and are omitted):

```
domain        -> (none)                       pure data types + 4 small functions
macros        -> domain
tdee          -> domain
planner       -> macros
profile       -> macros
household     -> domain, macros
service       -> db, domain, macros, tdee, planner
stores        -> notify (SafeClient only)
off           -> db, domain (reconciler.go; client.go works on *sql.DB)
notify        -> db, i18n
demo          -> domain, profile, db (seed.go); tests also use service, off
recipeimport  -> (none)
photo         -> (none)
mailer        -> (none)
updates       -> (none; reads instance settings through a small interface)
db (other audit) -> domain, household, macros     <-- layering inversion: persistence calls business logic
```

Note for a rewrite: `db` depends on `household` and `macros` (shopping generation and recipe macros are computed inside repositories: `db/shopping.go`, `db/shopping_merge.go`, `db/recipes.go`). The domain logic is therefore not fully isolated from persistence; see section 6.

| Package | LOC (incl. tests) | Responsibility | Main public API |
|---|---|---|---|
| `domain` | 617 | Entities and enums. No behaviour except `Ingredient.PieceWeight`, `Subscription.IsActive`, `Meal.TimeLabel`, `MealItem.IsRecipe/IsIngredient`, `MealItemFull.IsCustomized`, `MealWithItems.HasCheats`, `NutritionistVariation.NameOr`, `WorkoutKcal`, const `ReferenceWeightKg = 70`. Types: `User` (+`RoleUser`,`RoleCoach`), `Ingredient`, `Recipe/RecipeItem/RecipeItemFull/RecipeWithItems`, `WeeklyPlan/Meal/MealItem/MealItemCustomization/MealItemFull/MealWithItems/WeeklyPlanFull`, `NutritionistPlan(+MealType, Variation, Item, *Full)`, `MealTemplate(+Slot)`, `ShoppingList/ShoppingListItem/ShoppingUserItem/ShoppingListFull`, `WeightLog`, `WaterLog`, `WorkoutActivity/WorkoutLog`, `Subscription`, `Feature`, `CoachClient/CoachClientInfo/CoachAssignment/DemoMember`, `APIToken`, `IngredientCategory/AllergenTag`. | types only |
| `macros` | 915 | Macro arithmetic, pieces to grams, adherence score, replacement ranking | `Macros{Kcal,Protein,Carbs,Fat}`, `FromIngredient`, `Grams`, `RecipeItemGrams`, `ForRecipe/ForRecipeItems/PerServing/ForMealItem/ForMeal/ForMealEffective/ForDay/ForWeek/ForNutritionistVariation`, `EnergyShares`, `ScoreDay/ScoreWeek/Streak`, `ReplacementQuantity/ReplacementDistance/DiffOf/RankReplacements` |
| `tdee` | 249 | Adaptive TDEE from weight change and intake | `Estimate`, `EstimateFromHistory`, `InterpolateWeight`, `WeekData` |
| `planner` | 266 | Greedy, seeded weekly-plan generator | `Generate`, `GenerateDay`, `Slot/Variation/DayTarget/GeneratedDay/VariationSelection` |
| `profile` | 328 | BMI/BMR/TDEE formulas, protein reference weight, macro progress bars | `BMI`, `BMICategory`, `BMR`, `AgeFromBirthYear`, `ActivityFactor`, `TDEE`, `ProteinWeight`, `CanComputeIndices`, `BuildMacroProgress` |
| `household` | 270 | People who share the owner's plan: per-person quantity scaling, macros, shopping needs | `Person`, `Ratio`, `Step`, `RoundTo`, `Person.Quantity/Manual/Auto/Factor/ItemMacros/MealMacros/DayMacros/Needs` |
| `service` | 292 | Orchestration over repositories: TDEE report, weekly plan generation | `TDEEService.Report`, `PlannerService.GenerateWeek/EffectivePlanFull`; errors `ErrNoTarget`, `ErrNoNutritionistPool`, `ErrWeekNotEmpty` |
| `stores` | 656 | Client for external grocery store "plugins" (HTTP JSON contract) and built-in in-process stores; price estimate; token encryption | `NewClient`, `CleanURL`, `Client.Search/Product/Availability`, `Estimate`, `NewBox/Seal/Open`, `builtin://` handlers; `ErrBadURL`, `ErrBadProduct` |
| `off` | 3,556 | OpenFoodFacts: live barcode lookup, local FTS5 search, CSV dump + daily delta sync into `off_products`, reconciler, parsing | `Client.SearchByName/GetByBarcode`, `FindByBarcode`, `NormalizeBarcode`, `Syncer.Sync/Bootstrap`, `SyncScheduler.Run`, `Reconciler.Run/RunOnce`, `ThumbURL`, `FrontImageURL`, `ParseUnitWeightG`, `ParseServingG`; errors `ErrNotFound`, `ErrUnavailable`, `ErrSyncInProgress` |
| `recipeimport` | 432 | Import a recipe from a web page via schema.org JSON-LD | `Fetcher.FetchAndParse`, `Parse`, `ParsedRecipe`; `ErrNoRecipe`, `ErrInvalidURL` |
| `photo` | 325 | Re-encode uploaded recipe photos (JPEG/PNG) to bounded JPEG + thumbnail | `Process`; `ErrFormat`, `ErrDimensions`; consts `MaxSide=1200`, `ThumbSide=160`, `MaxPixels=16e6` |
| `notify` | 840 | Reminder scheduler and Web Push sender; SSRF-safe HTTP client; VAPID keys | `Service.Run/Tick/SendTest`, `Due`, `InQuiet`, `WebPush.Send`, `EnsureVAPID`, `SafeClient` |
| `mailer` | 400 | SMTP sender (password recovery) | `New`, `Mailer.Send` |
| `updates` | 406 | Checks GitHub-hosted `versions.json` for a newer release | `Service.Status/SetEnabled/Check/Run`, `IsRelease` |
| `demo` | 2,453 | Public demo mode: throwaway accounts, seed data, idle purge | `LoadConfig`, `Prepare`, `Service.Start/Seen/Purge/Run`, `SeedAccount`, `NextNightly` |

Total about 12,775 LOC (including tests and about 2,400 LOC of demo seed content).

Architecture facts relevant to a port (from `CLAUDE.md`, `docs/*`, code): the plan *is* the intake log (there is no separate "eaten" log; cheats replace planned items of a meal); recipes, ingredients and nutritionist plans are per-user with visibility flags; macros are always computed on the fly from ingredient per-100 values, never stored per meal; `docs/adr/` and `docs/porting-plan/` did not exist in the worktree when this audit started.

## 2. Business rules

Rule numbering: R-01..R-39. R-08b is an extra rule next to R-08. Each rule lists its tests where found; "proof candidate" says whether the rule is a good target for contracts / formal proof.

### R-01 Macro / calorie computation
- **Location**: `internal/macros/macros.go: FromIngredient, Macros.Add/Scale/IsZero/EnergyShares, ForRecipe, ForRecipeItems, PerServing, ForMealItem, ForMeal, ForMealEffective, ForDay, ForWeek, ForNutritionistVariation`; type `domain.Ingredient` (`internal/domain/ingredient.go`).
- **Inputs**: `Ingredient{KcalPer100, ProteinPer100, CarbsPer100, FatPer100 float64, Unit g|ml, UnitWeightG *float64}`, quantity (float64 in g/ml, already converted by R-02), `Recipe.Servings int`, `MealItemFull{Quantity, QuantityUnit, OwnerSkip, Ingredient|Recipe, RecipeItems, Customizations}`, `MealWithItems{Items, Cheats}`.
- **Outputs**: `Macros{Kcal, Protein, Carbs, Fat float64}` (no rounding anywhere in the package: all values are raw float64; rounding is done only when formatting in `web`).
- **Preconditions**: none enforced. Kcal is NOT derived from the macros: it is the stored `KcalPer100` value (so `kcal != 4P+4C+9F` in general; see Section 6).
- **Postconditions**: `FromIngredient(ing, q) = Macros{X_per100 * (q/100)}` for each field; `q <= 0` -> `Macros{}` (so negative quantities never produce negative macros). `Add` and `Scale` are componentwise. `PerServing(total, n) = total * (1/n)`, `n <= 0` -> `Macros{}`.
- **ForMealItem rules** (ordered): (1) `OwnerSkip` -> zero. (2) Ingredient item -> `FromIngredient(ing, Grams(q, unit, ing))`. (3) Recipe item **with customizations** (`len(Customizations) > 0`) -> plain sum over customizations of `FromIngredient(c.Ingredient, c.Quantity)` (c.Quantity are absolute grams, NOT scaled by servings or by item.Quantity; customizations with nil Ingredient are skipped; note customization quantities have no unit field and no `pz` conversion). (4) Recipe item without customizations -> `PerServing(ForRecipeItems(RecipeItems), Recipe.Servings).Scale(item.Quantity)` (quantity = servings, may be fractional). (5) Neither -> zero.
- **Meal/day/week**: `ForMeal` = sum of items. `ForMealEffective` = `ForMeal(Cheats)` if the meal has at least one cheat, else `ForMeal(Items)` (cheats REPLACE the planned items entirely). `ForDay` = sum of effective meals (reminder meals have no items so contribute zero). `ForWeek` = sum of the 7 days.
- **EnergyShares**: `p=4*protein, c=4*carbs, f=9*fat; tot=p+c+f; tot<=0 -> Shares{}; share = x/tot*100` (sum = 100 up to float error; based on grams not on stored kcal).
- **ForNutritionistVariation**: ingredient items via Grams+FromIngredient; recipe items via caller-supplied `recipePerServing[recipeID].Scale(quantity)`; a recipe whose id is missing from the map contributes zero silently.
- **Invariants**: all operations are pure; `Add` commutative/associative up to float rounding; `Scale(0)` = zero; `ForWeek` = sum over days = sum over all effective meals.
- **Errors**: none (no error returns). **Anomalous input**: NaN/Inf propagate; negative ingredient per-100 values are not rejected (negative kcal possible); recipe with `Servings <= 0` yields zero macros (silent); customizations list non-empty but all ingredients nil -> zero.
- **Tests**: `macros_test.go: TestAddAndScale, TestIsZero, TestFromIngredient, TestForRecipeAndPerServing, TestForRecipeEmpty, TestForMealItemIngredient, TestForMealItemRecipe, TestForMealItemRecipeCustomized, TestForDayAndWeek`; `shares_test.go: TestEnergyShares`.
- **Formal proof candidate**: yes. Pure arithmetic with explicit guards; properties: non-negativity given non-negative inputs, additivity (`ForMeal(a++b) = ForMeal(a)+ForMeal(b)`), linearity in quantity (`FromIngredient(ing, k*q) = k*FromIngredient(ing,q)` for q>0), `ForMealEffective` = cheats-replace rule. Float semantics must be pinned in the target language (IEEE-754 double, no fused-multiply-add differences) or switch to exact decimals; tests compare with tolerance (not verified which).

### R-02 Quantity-to-grams conversion (pieces)
- **Location**: `internal/macros/macros.go: Grams, RecipeItemGrams`; `domain.Ingredient.PieceWeight`.
- **Inputs**: quantity, unit string (`g|ml|pz`), `*Ingredient`.
- **Formula**: `unit == "pz" && ing != nil && PieceWeight() > 0 -> quantity * UnitWeightG`; otherwise returns quantity unchanged. `PieceWeight() = UnitWeightG` if non-nil and `> 0`, else 0.
- **Postconditions**: for `g|ml` identity. **Anomalous**: `pz` with no known unit weight is silently treated as grams/ml (1 piece = 1 g!), no error; an unknown unit string behaves as grams.
- **Tests**: `grams_test.go: TestGrams`.
- **Formal proof candidate**: yes (trivial total function). The silent `pz -> g` fallback is a defect candidate: a contract should require `unit == pz ==> PieceWeight > 0` (the UI paths in `db/shopping.go` already refuse this in several places: `UpdateItemQuantity`, `haveInBaseUnit`).

### R-03 Adherence score, week average, streak
- **Location**: `internal/macros/adherence.go: ScoreDay, diffPct, ScoreWeek, Streak`.
- **Inputs**: a day's `[]MealWithItems`; `[]AdherenceScore`; `[]float64` chronological scores; threshold.
- **Algorithm**: `planned = sum ForMeal(m.Items)` over all meals; `actual = sum (ForMeal(m.Cheats) if HasCheats else ForMeal(m.Items))`. If no meal has cheats: `Score = 100` (KcalDiffPct stays 0). Else `KcalDiffPct = diffPct(planned.Kcal, actual.Kcal)`, `ProteinDiffPct` likewise, `Score = max(0, 100 - |KcalDiffPct|)`. `diffPct(p, a)`: `p == 0` -> (`a == 0` ? 0 : 100); else `(a-p)/p*100`.
- **ScoreWeek**: arithmetic mean of `Score` over days whose `PlannedMacros.IsZero()` is false (days with no planned macros are excluded); no such day -> 0 (note: a week with nothing planned gives 0, not 100).
- **Streak(scores, threshold)**: count of trailing elements with `score >= threshold`, scanning from the end and stopping at the first `< threshold`.
- **Postconditions**: `0 <= Score <= 100`; Score is 100 iff no cheats (or the cheat has the same kcal); only kcal counts for the score (protein diff is informational); a cheat that eats LESS than planned also lowers the score (absolute value).
- **Invariants**: `ScoreWeek` in [0,100]; `Streak <= len(scores)`.
- **Errors**: none. **Anomalous**: planned.Kcal == 0 but actual > 0 -> deviation 100 -> Score 0. Days with only reminders have zero planned macros and are excluded from the week.
- **Tests**: `adherence_test.go: TestScoreDayNoCheats, TestScoreDayEmpty, TestScoreDayWithCheat, TestScoreDayCheatClampedToZero, TestScoreWeek, TestStreak`.
- **Formal proof candidate**: yes (bounds, monotonicity of Streak, exclusion rule).

### R-04 Ingredient replacement ranking
- **Location**: `internal/macros/replace.go: ReplacementQuantity, ReplacementDistance, DiffOf, RankReplacements`.
- **Formula**: new row quantity = same weight: `grams = Grams(q, unit, old)`, unit becomes `ml` if the old row was `ml`, else `g` (pieces become grams). `Distance = |dKcal| + 4|dProtein| + 4|dCarbs| + 9|dFat|` where `d = FromIngredient(candidate, grams) - current row macros`. 
- **Ranking**: candidates (nil and `ID == curID` skipped) sorted with `sort.SliceStable` by: same-category first, then smaller Distance, then `Name` ascending (byte-wise string compare, locale-insensitive); truncated to `limit` if `limit > 0`.
- **Tie-breaking**: stable sort preserves input order only for candidates equal in all three keys (identical names).
- **Errors**: none. **Anomalous**: NaN distance would break the strict weak ordering.
- **Tests**: `replace_test.go: TestReplacementQuantity, TestRankReplacements`.
- **Formal proof candidate**: partial (the comparator is a strict weak order given non-NaN distances; the output is a permutation of a filtered input and `len <= limit`).

### R-05 BMI, BMR, activity factor, TDEE by formula, protein weight, index preconditions
- **Location**: `internal/profile/profile.go: BMI, BMICategory, BMR, AgeFromBirthYear, ActivityFactor, TDEE, ProteinWeight, CanComputeIndices`; persisted in `domain.User.BMI/BMR` (computed "when the profile is updated", handler `internal/app/profile_handlers.go`, other agent).
- **Formulas** (float64, no rounding in the package):
  - `BMI = weightKg / (heightCm/100)^2`. `BMICategory`: `<18.5` underweight; `<25.0` normal; `<30.0` overweight; else obese (boundaries: 18.5 -> normal, 25.0 -> overweight, 30.0 -> obese). NaN falls to "obese".
  - `BMR` (Mifflin-St Jeor) `= 10*kg + 6.25*cm - 5*age + 5` if `sex == "M"`, otherwise `... - 161` (any value other than "M" is treated as female).
  - `AgeFromBirthYear = time.Now().Year() - birthYear` (calendar-year difference, ignores month/day; depends on the system clock).
  - `ActivityFactor(code)`: sedentary 1.2, light 1.375, moderate 1.55, active 1.725, athlete 1.9; unknown/empty -> **1.4**. `TDEE = bmr * factor`.
  - `ProteinWeight(kg, cm, sex)`: returns `kg` unless `cm > 0 && sex in {M,F} && BMI >= 30`; then `IBW = 50 (M) | 45.5 (F)`, `IBW += 0.91 * max(0, cm - 152.4)`, result `IBW + 0.25*(kg - IBW)`. Comment says it mirrors `effectiveProteinWeight` in `profile.js` (a duplicated client-side implementation to keep in sync).
  - `CanComputeIndices(weight, height, birthYear, sex)`: all non-nil; weight, height, birthYear `> 0`; sex in {M,F}; `5 <= age <= 130`.
- **Preconditions**: the BMR/BMI functions themselves have no guards (`heightCm = 0` gives +Inf BMI); callers must gate with `CanComputeIndices`.
- **Postconditions**: BMR is linear increasing in weight and height, decreasing in age.
- **Errors**: none. **Anomalous**: see above; `ActivityFactor` default (1.4) differs from the default used in `service.TDEEService` (1.2; see R-07).
- **Tests**: `profile_test.go: TestBMI, TestBMICategory, TestBMR, TestActivityFactor, TestTDEE, TestProteinWeight`.
- **Formal proof candidate**: yes (pure arithmetic and boundaries; pre/post for `CanComputeIndices => BMI finite and > 0`). Clock dependence of `AgeFromBirthYear` must be modelled as a parameter.

### R-06 Adaptive TDEE estimator (single week + history + weight interpolation)
- **Location**: `internal/tdee/estimator.go: Estimate, EstimateFromHistory, InterpolateWeight, WeekData`.
- **Constants**: `kcalPerKg = 7700.0`; sanity window `500 < tdee < 8000` (exclusive); confidence `= 25 * n` for `n < 4` valid weeks, `100` for `n >= 4`.
- **Estimate(week)**: returns `0` if `AvgKcal == 0 || StartWeight == 0 || EndWeight == 0` (zero is the "missing" sentinel, so a legitimate 0 can't be represented); else `tdee = (AvgKcal*7 - (EndWeight - StartWeight)*7700) / 7`.
- **EstimateFromHistory(weeks oldest->newest)**: keep `Estimate(w)` values with `500 < t < 8000`; none -> `(0, 0)`; else weighted mean with linear weights `w_i = i+1` (i = index among valid weeks, so the newest valid week has weight n): `sum(v_i * (i+1)) / sum(i+1)`. (The doc comment says "exponential average" but the weights are linear: documentation mismatch.)
- **InterpolateWeight(logs, at)**: logs need not be sorted. Empty -> 0. A log on the same calendar day (`Date()` of each value, in each value's own location) -> its weight. Else nearest log strictly before `at` (`Before`) and nearest at-or-after (`!Before`); only one side -> that side's weight (flat extrapolation); both -> linear interpolation by hours `before + (elapsed/span)*(after-before)`, span == 0 -> before weight.
- **Invariants**: result of `Estimate` is 0 or finite; confidence in {0,25,50,75,100}.
- **Errors**: none (zero sentinels). **Anomalous**: a weight of exactly 0 is treated as absent; time zones: log dates come from `parseWeightDate` (UTC midnight) while `at` comes from the caller's week start; `sameDay` compares calendar fields without converting zones.
- **Tests**: `estimator_test.go: TestEstimate_Stable, TestEstimate_Deficit, TestEstimate_Surplus, TestEstimate_MissingData, TestEstimateFromHistory_Confidence, TestEstimateFromHistory_SanityFilter, TestInterpolateWeight, TestInterpolateWeight_Empty`.
- **Formal proof candidate**: yes (pure; properties: weighted mean lies within [min,max] of valid values; confidence bounds; interpolation bounded by the neighbours' weights; sign relations deficit/surplus).

### R-07 TDEE report service (data assembly)
- **Location**: `internal/service/tdee_service.go: TDEEService.Report`, `activityMultipliers`; consumer `internal/app/stats_view.go`, profile handlers.
- **Inputs**: user, `numWeeks` (<= 0 -> 12), `weekStart` (a Monday supplied by the caller).
- **Algorithm**: window `from = weekStart - 7*(numWeeks-1)` days, `to = weekStart + 6`; weight logs loaded for `[from-7d, to]`. For each week `i = numWeeks-1 .. 0` (oldest first): `GetOrCreateForWeek` + `LoadFull` (errors -> the week is silently skipped; also *creates empty plan rows* for weeks without one). `weekMacros = macros.ForWeek(days)` (cheats count as eaten); `daysLogged` = days with at least one non-reminder meal; skip the week if `daysLogged == 0 || weekMacros.Kcal == 0`; `avgKcal = weekKcal / daysLogged`; `StartWeight = InterpolateWeight(logs, weekStart)`, `EndWeight = InterpolateWeight(logs, weekStart + 6 days)`.
- **Report**: `EstimatedTDEE, Confidence` from R-06; `HasEnoughData = EstimatedTDEE > 0`; `FormulaBasedTDEE = BMR * mult` if `user.BMR > 0` with `mult` from `activityMultipliers` (same five values as profile) and a default of **1.2** when level is nil/unknown; `SuggestionDiff = EstimatedTDEE - TargetKcal` when both `> 0`, else 0.
- **Anomalous/inconsistency**: (1) the planned intake is used as "eaten" intake (no actual-intake log exists: the plan is the log) and weeks are weighted equally per logged day; (2) weight delta spans 6 days (Mon->Sun) but is multiplied as one week of 7*... i.e. `Estimate` divides by 7 days: ~14% overestimate of per-day weight change (*my observation, not documented*); (3) default factors differ from `profile.ActivityFactor` (1.2 vs 1.4); (4) multipliers duplicated in two packages; (5) per-week DB errors swallowed.
- **Tests**: none for `internal/service` (no `_test.go` files in the package).
- **Formal proof candidate**: partly: the pure parts (window arithmetic, filtering rule, `SuggestionDiff`) yes; the DB assembly no.

### R-08 Weight log upsert and range reads
- **Location**: `internal/db/weight.go: WeightLogs.LogWeight, ListWeightLogs, ForRange, DeleteWeightLog, parseWeightDate`; type `internal/domain/weight.go: WeightLog` (ID, UserID, MeasuredAt, WeightKg, Note *string, CreatedAt).
- **Inputs**: userID, date (time.Time, only the `YYYY-MM-DD` part is used), weightKg float64, optional note.
- **Outputs**: row id; lists of `WeightLog`.
- **Preconditions**: none enforced in Go (no range check on weightKg here; any CHECK constraint is in the DB layer, which is covered by another agent). *Unverified*: whether handlers validate range.
- **Postconditions**: at most one row per (user_id, measured_at): `INSERT ... ON CONFLICT(user_id, measured_at) DO UPDATE SET weight_kg, note` (the last write of the day wins, note is overwritten even with NULL). `ForRange` returns logs with `from <= measured_at <= to` (inclusive, compared as ISO date strings) sorted ASC. `ListWeightLogs` is sorted DESC and limited by `limit`.
- **Invariants**: one weigh-in per user per calendar day.
- **Formula/algorithm**: date key = `date.Format("2006-01-02")` (time zone of the passed value, no conversion). `parseWeightDate` strips anything after `T` and parses with layout `2006-01-02` (error ignored: an unparsable string yields the zero time).
- **Errors**: `ErrWeightLogNotFound` when `DeleteWeightLog` affects 0 rows (id AND user_id must match, so deleting another user's log is "not found"). Other errors are wrapped with `%w`.
- **Anomalous input**: `LogWeight` returns `LastInsertId()` which, on the UPDATE branch of an upsert in SQLite, is not guaranteed to be the id of the updated row (*guess/risk*: it can return the previous insert id of the connection). Unparsable date strings silently become `0001-01-01`.
- **Tests**: not located in this pass (`internal/db` is another agent's scope).
- **Formal proof candidate**: no for the DB calls; yes for the invariant "one log per (user, day)" as a model-level property (set semantic: `log(u,d,w)` = map update).

### R-08b Daily macro progress bars
- **Location**: `internal/profile/profile.go: BuildMacroProgress`.
- **Algorithm**: all four targets nil, or all `<= 0`/nil -> `MacroProgress{}` (`HasTarget=false`). Else per bar: target `<= 0` -> bar with only `Actual` (Pct=0, Raw=0, no overflow); else `Raw = actual/target*100`, `Pct = min(Raw, 100)`, `Overflow = Raw > 100` (strict). `AnyExceeds` = any overflow. Labels are i18n keys `common.calories|protein|carbs|fat`.
- **Tests**: `TestBuildMacroProgress`. **Proof candidate**: yes (`0 <= Pct <= 100`, `Overflow <=> Raw>100`).

### R-09 Weight trend text (stats tile)
- **Location**: `internal/app/stats_view.go: weightTrend, buildStatsView` (the only "trend" computation found; there is no moving average in the code, see Section 6).
- **Inputs**: `delta = last.WeightKg - weights[0].WeightKg` (kg, first and last weigh-in inside the window of the displayed weeks), `span = last.MeasuredAt - weights[0].MeasuredAt`.
- **Outputs**: localized string.
- **Preconditions**: `len(weights) >= 2` (else the tile says "one weigh-in"/"no weigh-in").
- **Formula**: `|delta| < 0.05` -> "steady" text (i18n `stats.trend.steady`). Else sign = "−" (U+2212) if delta<0 else "+"; value = `FormatDec(|delta|, 1 decimal) + " kg"`. `d = int(math.Round(span.Hours()/24))`; `d < 2` -> only the signed value; `2 <= d < 14` -> "<delta> in d days"; `d >= 14` -> "<delta> in round(d/7) weeks" (`int(math.Round(float64(d)/7))`). Go `math.Round` rounds half away from zero.
- **Weights window**: only weigh-ins with `MeasuredAt >= Weeks[0].Start` (week start of the oldest displayed week) are kept; `HasWeight = len(weights) >= 2` (chart shown).
- **Errors**: none. **Anomalous input**: unsorted `Weights` would give a wrong delta (input must be ascending; `ForRange` guarantees it).
- **Tests**: *not located* (look for `stats_view_test.go` in `internal/app`; not verified).
- **Formal proof candidate**: partially: the bucket function (delta, days) -> category is a pure total function; the rounding of FormatDec depends on i18n/web formatting (out of scope). Low value.

### R-10 Statistics page aggregation
- **Location**: `internal/app/stats_view.go: buildStatsView` (input assembled in `internal/app/stats_handlers.go`, not re-read in detail).
- **Inputs**: `statsInput{Weeks []statsWeek (oldest first), Weights, TDEE *service.TDEEReport, TargetKcal, WaterTargetML, StreakDays}`; `statsWeek{Total macros.Macros, DaysLogged, WorkoutKcal, Workouts, Cheats, WaterML, Adherence 0-100, Planned}`.
- **Outputs**: `statsView` (tiles, rows newest first, chart series).
- **Formulas** (all float64, no rounding in the model; rounding only in `FormatNum/FormatDec`):
  - per-day averages of a week: `Total.X / DaysLogged` (only if DaysLogged>0).
  - chart macro series in kcal: `protein*4`, `carbs*4`, `fat*9` (Atwater factors, per day average).
  - Average day kcal tile = `sum(Total.Kcal of weeks with DaysLogged>0) / sum(DaysLogged)`; shown only if days>0.
  - workouts/week tile = `sum(workouts)/weeksWithMeals`; workout kcal avg = `workoutKcal/weeksWithMeals`; cheats/week = `cheats/weeksWithMeals` (weeksWithMeals = weeks with DaysLogged>0).
  - water per day (l) for a week = `WaterML/7/1000` (always divides by 7, even for a partial/current week); water tile = mean over weeks with `WaterML>0`.
  - TDEE series: `tdeeByWeek[weekStart "2006-01-02"] = wd.EstimatedKcal()` if `>0`; `HasTDEEChart = TDEE!=nil && HasEnoughData && points>=2`.
  - Adherence series only for weeks with `Planned`.
- **Invariants**: series lengths all equal `len(Weeks)`; TDEE/Adherence use `*float64` (nil = gap).
- **Errors**: none (pure). **Anomalous**: weeks without data produce 0 in the macro/workout/cheat/water series (not gaps).
- **Tests**: *not located*.
- **Formal proof candidate**: yes for "averages are well-defined (no division by zero)" (guards present on every division: `days>0`, `weeksWithMeals>0`, `waterWeeks>0`).

### R-11 Recipe nutrition aggregation and portions
- **Location**: `internal/macros/macros.go: ForRecipeItems, PerServing, ForMealItem`; `internal/domain/recipe.go` (`Recipe.Servings int`, `RecipeItem{Quantity, QuantityUnit}`); recipe CRUD/duplication in `internal/db` (other agent).
- **Rules**: recipe total = sum over rows of `FromIngredient(row.Ingredient, Grams(row.Quantity, row.QuantityUnit, &row.Ingredient))`; per serving = total / Servings; a planned recipe item of `Quantity = n` servings counts `n * perServing`. Fractions of a serving are allowed (float64). A meal-item *customization* replaces the whole recipe for that occurrence with absolute quantities (see R-01 point 3).
- **Domain facts**: `Recipe.IsDraft` — drafts created by Duplicate are hidden from lists/plans and promoted on the first content change; `IsPublic` — visible to others.
- **Preconditions**: `Servings >= 1` expected (DB CHECK unknown to this audit); code tolerates `<= 0` by returning zero (macros) or skipping (shopping, R-14).
- **Inconsistency**: shopping list ignores customizations (uses base `RecipeItems`) whereas macros use customizations; so shopping quantity != eaten quantity for customized recipe items (see Section 6).
- **Tests**: `TestForRecipeAndPerServing, TestForRecipeEmpty, TestForMealItemRecipe, TestForMealItemRecipeCustomized`.
- **Formal proof candidate**: yes (same as R-01; add invariant `perServing * servings = total`, up to float error, for `servings >= 1`).

### R-12 Weekly plan generator (greedy, seeded)
- **Location**: `internal/planner/generator.go: Generate, GenerateDay, score`.
- **Inputs**: `daySlots [][]Slot` (index = day, 0 = Monday; `Slot{Name, Variations []Variation{ID, Name, Macros}}`), `DayTarget{Kcal, Protein, Carbs, Fat}`, `seed int64`.
- **Outputs**: `[]GeneratedDay{DayOfWeek, Selections []VariationSelection{SlotName, VariationID, Macros}}`, one per input day.
- **Preconditions**: none enforced in the package (the service refuses `target.Kcal <= 0`, see R-13). Slots with zero variations are skipped.
- **Randomness**: day `d` uses `rand.New(rand.NewSource(seed + d))` (Go `math/rand`, the legacy additive lagged-Fibonacci source). The generator is deterministic for a given seed. The seed passed by the service is `weekStart.Unix()` (so it depends on the time zone of the `weekStart` value).
- **Algorithm (per day)**: `slotsLeft = #slots with >=1 variation`; `remaining = target`. For each usable slot in order: `share = remaining / slotsLeft` (componentwise); `order = rng.Perm(len(variations))` (one Perm call per usable slot, consuming the RNG stream); iterate in that order and choose the variation with the strictly smallest `score` (so among ties the FIRST in the shuffled order wins, i.e. the random tie-break); then `remaining -= chosen.Macros` (may go negative), `slotsLeft--`.
- **Score**: `score(m, share, target) = 4*((m.Kcal-share.Kcal)/target.Kcal)^2 [if target.Kcal>0] + ((m.Protein-share.Protein)/target.Protein)^2 [if >0] + same for Carbs and Fat` (only targets `> 0` contribute; kcal weight 4; normalized by the full daily target, not the remaining one).
- **Postconditions**: one selection per usable slot, in slot order; chosen variation belongs to that slot; same inputs give identical outputs. No guarantee of hitting the target (greedy, no backtracking, no global optimum).
- **Errors**: none. **Anomalous**: all slots without variations -> empty selections; all targets 0 -> all scores 0, so the choice is the first element of the random permutation (pure random).
- **Porting note**: bit-for-bit reproducing existing plans requires Go's exact `rand.NewSource` + `Perm` algorithm; otherwise only the property "deterministic per seed" can be kept. No test depends on specific picked ids across seeds (*to be verified*).
- **Tests**: `generator_test.go: TestGenerateDayHitsTargetWithinTolerance, TestGenerateDeterministic, TestGenerateDaySingleVariationForced, TestGenerateDaySkipsEmptySlots, TestGenerateDayKcalOnlyTarget, TestGenerateEmptyDaySlots`.
- **Formal proof candidate**: partial. Provable: termination, structural postconditions (one choice per usable slot, membership), score non-negativity, argmin property over the permuted order. Not provable: closeness to target (heuristic; only statistically tested).

### R-13 Planner service (generate a week from the nutritionist plan)
- **Location**: `internal/service/planner_service.go: PlannerService.GenerateWeek, EffectivePlanFull, recipePerServing`.
- **Errors (sentinels)**: `ErrNoTarget` (`target.Kcal <= 0`), `ErrNoNutritionistPool` (no meal type with a non-empty variation), `ErrWeekNotEmpty` (week already has meals), plus wrapped DB errors.
- **Algorithm**: (1) refuse if no kcal target; (2) `GetOrCreateForWeek(user, weekStart)` (creates the plan row); (3) refuse if `HasMeals(plan)`; (4) resolve the *effective nutrition plan*: if the user has a coach assignment with `AssignedPlanID` -> that plan (`LoadPlanFullByID`), else the user's own active plan (`LoadPlanFull`, created if missing); (5) per-serving macros of each referenced recipe (`recipePerServing`: `PerServing(ForRecipeItems(items), servings)`; a recipe that fails to load counts as zero macros and does NOT stop generation); (6) every meal type becomes a slot; variations with zero items are dropped; a meal type with no variations is dropped; (7) the same slots on all 7 days; `planner.Generate(daySlots, target, weekStart.Unix())`; (8) each selection becomes a meal (name = meal type name, `SortOrder` = position in the day) with a copy of the variation's items (`RecipeID|IngredientID, Quantity, QuantityUnit`) and is inserted with `CreateMeals`; (9) `SetSourcePlan(plan.ID, full.ID)` records which nutrition plan generated the week ("historical freeze").
- **Preconditions**: `weekStart` a Monday (not checked here). The target is passed by the caller (the service itself does not read the user's targets).
- **Invariants**: generation is all-or-nothing only if `CreateMeals` is transactional (*unverified*, DB agent); `SetSourcePlan` is a separate call after `CreateMeals` (not atomic with it as written).
- **Anomalous**: meal-level `StartTime/EndTime/IsReminder/Note` of the nutrition plan are not copied (only name and items). Variation macros ignore `OwnerSkip` and customizations (not applicable).
- **Tests**: none in `internal/service`.
- **Formal proof candidate**: no for the service (DB orchestration); precondition/postcondition contracts are still worth writing (`ErrWeekNotEmpty` => no write).

### R-14 Shopping list generation (aggregation)
- **Location**: `internal/db/shopping.go: ShoppingLists.Generate, GetOrCreateList`; helpers `macros.Grams`, `macros.RecipeItemGrams`, `household.Person.Needs/Ratio`.
- **Inputs**: `listID`, `userID`; list row (week_start, week_count); the user's plans for weeks `week_start + 7*w` (w in 0..week_count-1), household people.
- **Outputs**: rows in `shopping_list_items(ingredient_id, total_quantity, checked, ignored, sort_order)` and `shopping_list_shares(ingredient_id, person_id, quantity)`.
- **Preconditions**: list belongs to user (else `ErrShoppingListNotFound`; non-owner is deliberately indistinguishable from missing). `GetOrCreateList` clamps `weekCount` into [1,4], normalizes `weekStart` to Monday (`MondayOf`), `INSERT OR IGNORE` then `UPDATE week_count` if different (so changing the dropdown mutates the existing row).
- **Algorithm**:
  1. For each week: `GetOrCreateForWeek` (this *creates an empty plan row* as a side effect of generation) then `LoadFull`.
  2. For each day 0..6, each meal: skip the whole meal if `HasCheats()` (cheats already eaten, nothing to buy; NB: the cheat items themselves are not added either). Skip items with `OwnerSkip`.
  3. Ingredient item: `total[ing] += macros.Grams(Quantity, QuantityUnit, ingredient)` (pieces converted to g/ml via unit weight).
  4. Recipe item (only if `Recipe.Servings > 0`): `scale = Quantity / Servings`; for each recipe item `total[ing] += RecipeItemGrams(ri) * scale`. A recipe with `Customizations` is expanded via `it.RecipeItems` as loaded (see Unclear points on whether customisations are applied here: the loop uses `RecipeItems`, not `Customizations`).
  5. Household (if people>0): for each person `Person{ID, Ratio: household.Ratio(p.TargetKcal, ownerTarget), Quantities, Skipped}`; `Needs(day meals, need)` summed over the 7 days; added to totals and to `shares[ing][person.ID]`; owner is person id 0. (See R-18.)
  6. Merges: `shopping_list_merges(from->to)`: follow chain up to 8 hops, stop if `next == from`; totals and shares of `from` are moved to `to`.
  7. Persist in a tx: DELETE all items and shares of the list, INSERT one item per ingredient with `sort_order = iteration index` of a Go **map** (non-deterministic order; display sorts alphabetically in `LoadFull`).
  8. `checked` preserved only if previous row was checked and `|qty - prev.qty| < 0.01`; `ignored` preserved unconditionally.
- **Postconditions**: one item per ingredient id with `total_quantity = sum`; items contain only ingredients actually needed; `shares` rows only if the household is non-empty.
- **Invariants**: total_quantity of an item = sum of its shares (when household non-empty; owner share = id 0). Note: merge undo / manual quantity edits (`UpdateItemQuantity`) break this equality until the next Generate.
- **Errors**: `ErrShoppingListNotFound`; wrapped DB errors.
- **Anomalous**: `Recipe.Servings <= 0` silently contributes nothing; unit `pz` without unit weight (see R-02). Float accumulation order depends on map iteration only inside need-maps (order of additions of floats differs run to run: tiny float non-determinism in totals).
- **Tests**: *not enumerated in this pass* (`internal/db/shopping_test.go` probably; unverified).
- **Formal proof candidate**: yes (partial): conservation (sum of shares = total), idempotence of Generate when plans unchanged, `checked` preservation rule, merge chain termination (bounded by 8 hops; note cycles A->B->A are cut by the `next == from` check but a longer cycle A->B->C->B would only terminate by the 8-hop bound).

### R-15 Pre-shopping check ("do I already have it")
- **Location**: `internal/db/shopping_precheck.go: ApplyPrecheck, haveInBaseUnit`.
- **Inputs**: `[]PrecheckChoice{Key «i<ingredientID>»|«u<userItemID>», State have|some|need, Have float, Unit g|ml|pz}`.
- **Preconditions**: key parses (`ParseRowKey`), state one of three, else `ErrShoppingPrecheckInvalid` and the whole transaction rolls back (all-or-nothing). Duplicated keys: the first wins. Unknown row (list changed): silently skipped.
- **Algorithm**: `have` -> ignored=true, quantity untouched. `need` -> ignored=false. `some`: auto row: `haveBase = Have` if unit==ingredient base unit, or `Have*pieceWeight` if unit=="pz" (needs pieceWeight>0); `left = TotalQuantity - haveBase`; if `left > 0.05` then quantity=left, ignored=false(unchanged to `State==have`=false) else ignored=true. Manual row (needs numeric Quantity>0, Unit non-empty, `c.Unit == it.Unit`, `0 < Have <= 1_000_000`): `left = Quantity - Have`; `left > 0.005` -> quantity=left and `quantity_text = formatManualQuantity(left, unit)`; else ignored=true.
- **Constants**: `maxShoppingQuantity = 1_000_000`; epsilons 0.05 (auto, g/ml) and 0.005 (manual).
- **Invariants**: rows never deleted; a "some" answer never increases the quantity.
- **Errors**: `ErrShoppingPrecheckInvalid`, `ErrShoppingListNotFound`.
- **Anomalous**: Have == 0 or > 1e6 invalid. Subsequent `Generate` overwrites the reduced `total_quantity` with the plan's quantity (only `ignored` is preserved) so a "some" reduction is lost on regeneration (see Section 6).
- **Tests**: not enumerated.  **Proof candidate**: yes (small, pure arithmetic + all-or-nothing).

### R-16 Shopping list row merge and undo
- **Location**: `internal/db/shopping_merge.go: MergeRows, mergeIngredients` (+ undo, lines 220-317 not read in detail).
- **Inputs**: `keepKey`, `dropKey` (row keys `i<id>`/`u<id>`).
- **Cases**: (a) auto+auto: allowed only if both ingredients have the same `Unit`; records a merge `drop->keep` in `shopping_list_merges` and rewrites the plan rows of the covered weeks that use `drop` (meals with cheats untouched; quantities in pieces keep their weight: converted to pieces of keep, or grams if keep has no piece weight), then `Generate`. (b) auto+manual: manual quantity must be >0 and unit == ingredient unit or `pz` with piece weight>0; `total_quantity += macros.Grams(q, unit, ingredient)`, manual item deleted. (c) manual+manual: same unit, both quantities >0, `sum = Round((a+b)*1000)/1000`, text regenerated, drop deleted.
- **Errors**: `ErrShoppingMergeInvalid` (same row, unparsable key, unit mismatch, missing row).
- **Returns** a `MergeUndo{Kind plan|manual-auto|manual-manual,...}` to restore.
- **Anomalous**: merging auto rows *rewrites the user's weekly plan* (meal_items), a destructive side effect on plan data, undone only by the undo record.
- **Proof candidate**: partially (quantity conservation in cases b/c; case a depends on plan rewrite semantics). Tests: not enumerated.

### R-17 Manual shopping items and quantity edits
- **Location**: `internal/db/shopping.go: AddManualItem, UpdateItemQuantity, UpdateUserItem, formatManualQuantity`.
- **Rules**: description trimmed, empty -> error (`"descrizione obbligatoria"` in AddManualItem, `ErrShoppingDescriptionRequired` in UpdateUserItem; inconsistent error types). unit must be g|ml|pz, `quantity >= 0` (0 = no quantity) else `ErrShoppingQuantityInvalid`. If quantity>0 and description equals (case-insensitive via `strings.EqualFold`, trimmed) the name of an auto row's ingredient and units are compatible (pz needs piece weight; otherwise unit==ingredient unit) the quantity is added to that row (`+ macros.Grams(...)`) and `merged=true`; otherwise a user item with text `formatManualQuantity` ("200 g"/"3 pz", empty if q<=0).
- `UpdateItemQuantity(itemID, userID, quantity, unit)`: `quantity>0`, unit in g/ml/pz; `pz` multiplied by `unit_weight_g` (must be >0); result `<= 1_000_000`; ownership via subselect; 0 rows -> `ErrShoppingItemNotFound`. Regenerating the list recomputes from meals.
- **Tests**: not enumerated. **Proof candidate**: no (CRUD) except the bound checks.

### R-18 Household scaling of quantities and macros
- **Location**: `internal/household/household.go: Ratio, Step, RoundTo, Person.Quantity/Manual/Auto/Factor/ItemMacros/MealMacros/DayMacros/Needs`; persistence rules in R-19; consumers `db/shopping.go: Generate`, UI in `internal/app` (other agent). Doc: `docs/household.md`.
- **Constants**: rounding steps `StepGrams = 5.0` (g and ml), `StepPieces = 0.5` (items with `QuantityUnit == "pz"`), `StepServings = 0.25` (any recipe item; checked first).
- **Formulas**:
  - `Ratio(person, base) = person/base`, or `1` if either `<= 0`.
  - `RoundTo(q, step) = 0` if `q <= 0 || step <= 0`; else `max(round(q/step), 1) * step` (`math.Round`: half away from zero; never rounds a positive quantity to 0).
  - `Person.Auto(it)`: if `Ratio == 1` (exact float equality) -> `it.Quantity` (unrounded); else `min(RoundTo(it.Quantity*Ratio, Step(it)), it.Quantity*max(Ratio, 1))` (a person never gets more than the owner when the ratio is < 1, nor more than `Quantity*Ratio` rounded up when > 1... precisely the cap is `Quantity*max(Ratio,1)`).
  - `Person.Quantity(it)`: 0 if the person skips the meal (`Skipped[it.MealID]`); else a hand-set `Quantities[it.ID]` if present (0 means not eaten); else `Auto`.
  - `Factor = Quantity(it)/it.Quantity` (0 if `it.Quantity <= 0`); `ItemMacros = ForMealItem(it with OwnerSkip=false).Scale(Factor)` (macros are linear in quantity; for customised recipe items this scaling is still linear, consistent).
  - `MealMacros`: zero for reminder or skipped meal; with cheats `ForMeal(Cheats).Scale(Ratio)` (cheats have no per-person quantity, so the person's cheat = owner's cheat times the ratio and hand-set quantities do not apply); otherwise sum of `ItemMacros` over `Items`.
  - `Needs(meals, into)`: skips meals with cheats or reminders; per item `q = Quantity(it)`, skip `q <= 0`; ingredient items add `Grams(q, unit, ing)`; recipe items (`Servings > 0`) add `RecipeItemGrams(ri) * q/Servings` per recipe row. Note: recipe customizations are ignored here (same as owner's shopping).
- **Owner**: the owner is not a `Person`; `OwnerSkip` on a row makes owner macros zero (R-01) but leaves the base quantity as the reference for others.
- **Invariants**: person quantity `>= 0`; for `Ratio >= 1`, Auto is `>= RoundTo` result... (not proven); `Ratio == 1` gives exactly the owner's quantity.
- **Errors**: none (pure). **Anomalous**: `it.Quantity <= 0` -> Factor 0 even if the person has a hand-set quantity (their quantity cannot be honoured when the owner base is 0); float `Ratio == 1` equality test is fragile (e.g. 2000.0/2000.0 is exact, but a ratio like 0.1+0.2-style computations would not be).
- **Tests**: `household_test.go: TestQuantity, TestOwnerSkipLeavesTheOthersAlone, TestMacrosAndNeeds`.
- **Formal proof candidate**: yes (pure arithmetic: RoundTo bounds `RoundTo(q,s) >= s` for q>0 and is a multiple of s; Auto cap; Factor linearity).

### R-19 Household people (account-level repository rules)
- **Location**: `internal/db/household.go: Household.Add/Update/Delete/Week/SetQuantity/ClearQuantity/SetSkip, validPerson`.
- **Constants**: `MaxPeople = 6` (besides the owner). Name: trimmed, 1..60 runes. `target_kcal` in [500, 6000] inclusive. Per-person quantity override `0 <= qty <= 100000` (0 = not eaten).
- **Errors**: `ErrInvalidPerson` (bad name/goal, seventh person, quantity out of range - the same sentinel is reused), `ErrPersonNotFound` (person or meal item not owned by the user, or 0 rows affected).
- **Ownership**: `ownsItem/ownsMeal` verify person.user_id, plan.user_id both equal the user via COUNT(*) joins.
- **Delete**: person row, then shares of that person in the user's shopping lists (tx). Other tables (item quantities, skips) presumably cascade (*unverified: migration 0047*).
- **sort_order** of new person = current count (can collide after deleting a middle person; listing orders by `sort_order, id`).
- **Proof candidate**: yes for validity predicate `validPerson` and the capacity invariant `count <= 6` (but the check-then-insert is not atomic: race can exceed 6 under concurrent adds; see Section 6).

### R-20 Premium gating (feature access)
- **Location**: `internal/app/features.go: HasFeature, requireFeature, featuresFromCache, invalidateFeatureCache`; `internal/db/features.go` (List/SetEnabled/SetPremium; 64 LOC); `internal/domain/feature.go`; config `internal/config/config.go: PremiumEnabled, OwnerEmail`; doc `docs/premium-features.md`.
- **Inputs**: user (may be nil), feature key.
- **Decision table (evaluated in order)**:
  1. `Cfg.PremiumEnabled == false` -> allow.
  2. `isOwner(u)` -> allow (definition not re-read here; `OwnerEmail` from env `NUTREEK_OWNER_EMAIL`).
  3. feature list load error -> **allow** (fail-open).
  4. feature found: `!Enabled` -> deny (kill switch, also for premium users); `!IsPremium` -> allow; `u == nil` -> deny; else `Subscriptions.IsActive(userID)`; DB error -> **allow** (fail-open); else the boolean.
  5. unknown key -> allow.
- **Cache**: package-global `featureCache` (RWMutex, TTL 60 s, double-checked locking), invalidated on admin toggles; so toggles by another process/replica take up to 60 s.
- **Middleware reaction**: HTMX request -> `HX-Redirect: /upgrade?da=<key>` with status 403; Accept contains `text/html` -> 303 to `/upgrade?da=<key>`; else 403 JSON `{"error":"feature not available on your plan"}`.
- **Invariants**: with premium disabled nobody is ever blocked; kill switch dominates premium; owner dominates everything except `PremiumEnabled=false` (same result).
- **Proof candidate**: yes (pure decision function; truth table above; fail-open properties). Tests: `internal/app/*_test.go` use `a.Cfg.PremiumEnabled` (i18n_*_test) but no dedicated gating test located (*unverified*).

### R-21 Subscription activity
- **Location**: `internal/domain/subscription.go: Subscription.IsActive`; `internal/db/subscriptions.go: Grant, Revoke, IsActive, GetByUser, CountActive, MapByUser`.
- **Formula**: `IsActive(now) = s != nil && Status == "active" && (ExpiresAt == nil || ExpiresAt.After(now))` (strict: at the exact expiry instant it is inactive). Repo `IsActive` uses `time.Now()`; `ErrSubscriptionNotFound` -> false, nil.
- **Grant** (upsert by `user_id` UNIQUE): plan always `'premium'`, status `'active'`, source, license key (empty -> NULL), expires_at, notes; `started_at = CURRENT_TIMESTAMP` reset on each grant. **Revoke**: status = `'revoked'` (row kept; doesn't error if no row). `CountActive` counts `status='active'` ignoring expiry (indicative only).
- **Values**: Source in {manual, license (future), payment (future)}; Status values seen in code: `active`, `revoked` (the earlier summary's "expired/cancelled" was not confirmed in this file). Expired subscriptions are never rewritten: expiry is only evaluated at read time; no scheduled job found for subscriptions (the earlier hypothesis of `DeleteExpired` is wrong: no such method).
- **Proof candidate**: yes (trivial pure predicate; time-monotonic: once inactive by expiry it stays inactive as `now` grows).

### R-22 Coach mode (coach -> client link, assigned plan, effective plan)
- **Location**: `internal/db/coach.go: CoachRepository.AddClient, RemoveClient, ListClients, AssignPlan, UnassignPlan, GetAssignment`; `internal/domain/coach.go: CoachClient, CoachClientInfo, CoachAssignment`; resolution in `internal/service/planner_service.go: EffectivePlanFull` (R-13); role gate in `internal/domain/user.go` (`RoleCoach`, `RoleUser`; see R-20 and the HTTP agent for the handler checks).
- **Inputs**: coachID, clientID, planID (a plan of the coach's library: `nutritionist_plans.user_id = coachID`).
- **Outputs**: relationship rows `coach_clients(id, coach_id, client_id, assigned_plan_id NULL, assigned_at)`; client-side view `CoachAssignment{CoachID, CoachName, AssignedPlanID}` or `nil` when the client has no coach.
- **Preconditions (code-enforced)**: a client has at most one coach (`UNIQUE(client_id)` -> `isUniqueViolation` -> `ErrClientHasCoach`). `AssignPlan` is one UPDATE `WHERE coach_id=? AND client_id=? AND EXISTS(plan id=? AND user_id=coachID)`: it only succeeds if the client is the coach's AND the plan belongs to the coach. Whether the caller really has role `coach`, and whether `AddClient` forbids coach == client, is NOT checked in this repository (*to be checked in `internal/app`, other agent*).
- **Postconditions**: `AssignPlan` sets `assigned_plan_id` and `assigned_at = CURRENT_TIMESTAMP`; `UnassignPlan` sets `assigned_plan_id = NULL` (does not touch `assigned_at`); `RemoveClient` deletes the link.
- **Effect on the client's plan generation**: effective plan = coach-assigned plan if `AssignedPlanID != nil`, else the client's own active plan (created if missing). Weeks generated record `source_plan_id` (`SetSourcePlan`), so history keeps the plan that produced it ("historical freeze").
- **Errors**: `ErrCoachClientNotFound` (0 rows affected by Remove/Assign/Unassign: indistinguishable between "not your client" and "plan not yours"), `ErrClientHasCoach`.
- **Anomalous**: `ListClients` orders by `display_name, id` and returns `assigned_plan_name` as `''` when none. `GetAssignment` returns `(nil, nil)` for no coach (nil-pointer contract: callers must nil-check). If the coach's plan is later deleted, FK behaviour (SET NULL vs cascade) is defined by the migration (*not read*; DB agent).
- **Tests**: `internal/db/coach_test.go: TestNutritionistPlans_LibraryAndActive, TestCoachRepository_ClientsAndAssignment, TestNutritionistPlans_AssignedPlanSuggestions, TestUsers_UpdateRole`; `internal/app/demo_coach_test.go`; no tests in `internal/service` for `EffectivePlanFull`.
- **Formal proof candidate**: yes for the state machine {no coach, coach without plan, coach with plan} and the invariants "<= 1 coach per client", "assigned plan belongs to the link's coach" (at assignment time only; not an invariant over time if plans are re-owned or deleted).

### R-23 Notifications (reminders as Web Push)
- **Location**: `internal/notify/notify.go: Service.Run, Tick, tickUser, push, SendTest, Due, due, InQuiet, minutes, atMin, at, EnsureVAPID, WebPush.Send`; `internal/notify/client.go: SafeClient, publicOnly`; repository `internal/db` (`Notifications`, `Reminder`, `PushSub`, `MealSlot`; other agent); doc `docs/notifications.md` (not re-read in detail).
- **Trigger**: `Service.Run` ticks every `time.Minute` until ctx ends; each tick calls `Tick(ctx, now)`; every 60th tick (i % 60 == 0, including the very first) it calls `Notifications.ForgetOldSent` (cleanup of the dedupe table).
- **Reminder kinds** (`db.Kind*`): `water`, `gym`, `meals`, `custom`. A reminder has `Enabled, Days mask (OnDay(0=Mon..6=Sun)), Start, End "HH:MM", EveryMin, LeadMin, SkipDone, Title`.
- **Per-user pipeline** (`tickUser`): load settings (`TimeZone`, `QuietOn/From/To`); location = `time.LoadLocation(tz)` or UTC if empty/invalid; `local = now.In(loc)`; if `QuietOn && InQuiet(local, from, to)` -> nothing; load user (locale, `WaterTargetML`; empty locale -> `i18n.Default`); load subscriptions, none -> nothing; lazily load today's meals with a time (`Plans.MealSlots On`) plus muted meal names, and water state (`Water.StateOn`: total ml, last log time; target = user's `WaterTargetML` if `>0` else 2000).
- **Due rule** (pure `Due(r, in)`): `due(now, moment, window) = !moment.After(now) && moment.After(now - window)` i.e. `now - window < moment <= now`. Default `Window = 2 minutes` when unset or `<= 0` (so a tick up to 2 min late still fires).
  - water: needs `Enabled` and today in the day mask; suppressed if `SkipDone` and (`Total >= Target` or last water log less than 1 hour ago); slots `start, start+EveryMin, ... <= end` (minutes from midnight; `EveryMin <= 0` produces nothing); dedupe key `water:<date>:<HH:MM>`; body "done/target" only if water state is known.
  - gym: for today and tomorrow (`off` 0..1) if that session day is selected and `atMin(session, start - LeadMin)` is due; key `gym:<session date>`; this lets a session just after midnight be announced the evening before.
  - meals: only if today in mask; for each of today's timed meals (not in `Muted` by lower-cased name) due at `start - LeadMin`; key `meal:<id>:<date>`; body is the meal's note + start or "at <start>".
  - custom: today in mask and due at `Start`; key `custom:<id>:<date>`.
  - Wall-clock built with `time.Date(y,m,d,0,mins,...,loc)` (DST-safe: 08:00 stays 08:00).
- **Quiet hours**: `InQuiet(local, from, to)`: minutes since midnight `m`; `f == t` -> false; `f < t` -> `f <= m < t`; else (wraps midnight) `m >= f || m < t`. `minutes()` parses with `Sscanf("%d:%d")`; a parse error returns 0 (so an invalid time silently means 00:00). No range check (e.g. "25:99" is accepted).
- **Exactly-once**: `MarkSent(userID, key)` returns `first`; only the first caller sends (so a duplicate tick, or two instances, send once; but a failed push is NOT retried because the key is already marked).
- **Push** (`push`): sends concurrently to all of the user's devices (goroutine per sub, `WaitGroup`), result `n` = devices reached without error; a device reported `gone` is deleted (`DeleteSub`); the first other error is returned (logged as warning). `WebPush.Send`: payload JSON `Message{title, body, url, tag, icon}` with `Icon = /static/icons/icon-bosco-192.png`; VAPID-signed; `TTL = 3600 s`, `UrgencyNormal`; status 404/410/401/403 => gone (subscription deleted); other status `>= 400` => error `push service answered N`; transport errors are rewritten to avoid logging the secret endpoint URL; body read capped at 4096 bytes.
- **VAPID**: `EnsureVAPID` reads `vapid_public`/`vapid_private` from `instance_settings`; if either is missing/empty it generates a new pair (`webpush.GenerateVAPIDKeys`) and stores private then public (not atomic: a crash between the writes is repaired on the next start because both must be present).
- **SSRF guard** (`SafeClient(timeout)`): dial-time `Control` hook rejects loopback, private (RFC1918/ULA), link-local, multicast, unspecified, CGNAT `100.64.0.0/10`, `0.0.0.0/8, 192.0.0.0/24, 198.18.0.0/15, 240.0.0.0/4, ::/96, 64:ff9b::/96, 100::/64`; IPv4-mapped IPv6 unmapped first; redirects never followed; no proxy; `TLSHandshakeTimeout = timeout`, `MaxIdleConnsPerHost = 2`, idle 1 min. Also used by `internal/stores`.
- **Errors**: no exported sentinels; per-user failures are logged and do not stop other users (`Tick` always returns nil error unless `Enabled()` fails).
- **Anomalous**: `Tick` iterates a Go map of users: order unspecified; the `Window` only covers lateness, a server down for > 2 min loses reminders (no catch-up); a reminder at `01:30` on a DST-skipped hour resolves to the normalized time of `time.Date`.
- **Tests**: `internal/notify/notify_test.go` (224 LOC) and `webpush_test.go` (77 LOC); function names not enumerated in this pass.
- **Formal proof candidate**: yes for `due`, `InQuiet`, `Due` key uniqueness (pure, given a clock and zone model) and the at-most-once-per-key property (depends on DB atomicity of `MarkSent`); no for the push I/O.

### R-24 Outbound-request SSRF guards (three different implementations)
- **Location**: (a) `internal/notify/client.go: SafeClient, publicOnly` (dial-time check, used by Web Push and by `internal/stores`); (b) `internal/recipeimport/fetch.go: validatePublicURL, isBlockedIP` (resolve-then-fetch); (c) `internal/stores` plugin client (see R-25, uses `SafeClient`, `NUTREEK_STORES_ALLOW_PRIVATE` opt-out in `internal/config/config.go`).
- **(a)** blocks at connect time (after DNS) loopback, private, link-local, multicast, unspecified, CGNAT and other special ranges (list in R-23); never follows redirects.
- **(b)** `FetchAndParse`: `url.Parse(TrimSpace(raw))`; scheme must be `http` or `https`; non-empty host; `net.LookupIP(host)` and reject if ANY address `IsLoopback || IsPrivate || IsLinkLocalUnicast || IsLinkLocalMulticast || IsUnspecified`; redirects allowed up to 5 (`len(via) >= 5` -> error "troppi redirect") with `validatePublicURL` on each target. Timeout 10 s (`DefaultTimeout`), body capped by `io.LimitReader(5 MiB)`, status must be 200, headers `User-Agent: NutreekRecipeImporter/1.0 (+https://github.com/easly1989/nutreek)`, `Accept: text/html,application/xhtml+xml`.
- **Weaknesses (verified by reading, not by exploitation)**: (b) validates the address in a separate lookup, then the HTTP client resolves again at dial time => DNS-rebinding window (TOCTOU); (b) does not block CGNAT `100.64/10`, `169.254.169.254` is covered via link-local unicast, IPv6 ULA is covered by `IsPrivate`; (b) lets `http` through; (b) an unresolvable host returns a wrapped lookup error (not `ErrInvalidURL`). In a rewrite use design (a) everywhere.
- **Tests**: `internal/notify/client_test.go: TestPublicOnly`; `internal/recipeimport/recipeimport_test.go: TestValidatePublicURLScheme, TestValidatePublicURLBlocksLoopback`; `internal/stores/stores_test.go: TestPluginContract`.
- **Formal proof candidate**: yes for the IP classification predicate (`blocked(ip)` over the listed CIDRs); no for the DNS race.

### R-25 Store plugin client (contract + validation)
- **Location**: `internal/stores/stores.go: NewClient, CleanURL, Search, Product, Availability, get, fetch, wireProduct.product, ok, opt, cents, cut`; `internal/stores/builtin.go`; doc `docs/store-plugins.md`.
- **Endpoints**: `GET {base}/search?q=`, `/product?id=`, `/availability?id=A&id=B`; header `Authorization: Bearer <token>`, `Accept: application/json`. Built-in stores `builtin://<id>` are served in-process by `http.Handler` (panic recovered -> error).
- **Limits**: timeout 6 s; response body max 1 MiB (`maxBody=1<<20`, read +1 to detect overflow, error if exceeded); `maxProducts = 20` kept from search; `maxIDs = 20` per availability request (batched in chunks of 20). Redirects never followed (public client from `notify.SafeClient`, private-allowed client sets `ErrUseLastResponse`).
- **URL rule** (`CleanURL`): trim; must parse; scheme `https`, or `http` only if `allowPrivate`; host non-empty; no userinfo, query or fragment; `len(raw) <= 300`; trailing `/` trimmed; else `ErrBadURL`.
- **Product validation** (`wireProduct.product`): id trimmed non-empty and `<=200` bytes, name non-empty (cut to 200 runes), brand cut 100; currency upper-cased cut 3, default `EUR`; size unit in g|ml|pz and `1e-3 <= qty <= 1e6` else size dropped; price -> cents (`int(math.Round(price*100))`, valid range [0,100000] else HasPrice=false); `unit_weight_g` valid if in [0.1, 5000]; nutrition requires kcal, protein, carbs, fat all present with ranges kcal [0,1000], macros [0,100] per 100 g; optional fiber/sugars/saturated_fat/sodium in [0,100] else nil; NaN rejected. `Available` defaults true when absent.
- **Search**: invalid products or products without nutrition silently dropped. **Product(id)**: the returned `ID` must equal the requested id else `ErrBadProduct`. **Availability**: unknown ids absent from the map; error aborts the whole call.
- **Errors**: `ErrBadURL`, `ErrBadProduct`, wrapped `stores: <path>: ...`, `stores: <path> answered <status>` for non-200.
- **Anomalous**: `Availability` and `Search` do not retry; no caching in this package (callers may cache).
- **Tests**: not enumerated (`internal/stores/*_test.go` exist per LOC counts: 656 total vs 300+63+60+22 source).
- **Proof candidate**: yes for `product()` validation ranges and `cents` (pure).

### R-26 Store price estimate
- **Location**: `internal/stores/estimate.go: Estimate`.
- **Inputs**: `need` (needUnit g|ml), `unitWeightG`, package `size` in `sizeUnit` (g|ml|pz), `priceCents`.
- **Formula**: if `need<=0 || size<=0` -> not ok. Units comparable if `needUnit==sizeUnit`, or `sizeUnit=="pz" && unitWeightG>0` (then `need /= unitWeightG`). `packs = max(1, int(math.Ceil(need/size - 1e-9)))`; `total = packs*priceCents`.
- **Postconditions**: `packs >= 1`, `total = packs*price` (integer cents), epsilon 1e-9 avoids over-buying on float noise. Uses whole packs only.
- **Errors**: via `ok=false`. **Proof candidate**: yes (monotone in need; `packs*size >= need - eps`; minimality).

### R-27 Plugin token encryption (Box)
- **Location**: `internal/stores/secret.go: NewBox, Seal, Open`.
- **Algorithm**: key = SHA-256(secret) (no KDF salt/iterations); AES-256-GCM; random 12-byte nonce (crypto/rand) prepended to ciphertext; base64 StdEncoding. `MinSecretLen = 16` characters else error.
- **Errors**: messages only (no sentinel): "token not readable" (bad base64/too short) or "not readable with this key".
- **Postconditions**: `Open(Seal(t)) == t`; tampering or different key -> error.
- **Proof candidate**: round-trip property yes (against a verified crypto library); crypto primitives no (use library).

### R-28 OpenFoodFacts product parsing and plausibility
- **Location**: `internal/off/types.go: rawProduct.toProduct, aggregatedSet.grams/kcal, flexFloat, ParseUnitWeightG, ParseServingG, frontImageURL, FrontImageURL, ThumbURL, firstBrand`; CSV mapping `internal/off/bootstrap.go: csvProduct, csvNumber`; dump shape `internal/off/dump.go: dumpProduct.toProduct`.
- **Inputs**: raw OFF JSON (API v2 product, JSONL dump/delta line) or a CSV row; nutrients per 100 g / 100 ml.
- **Outputs**: `Product{Code, Name, Brand, Quantity, Kcal, Protein, Carbs, Fat, HasFullNutrients, ImageURL, UnitWeightG *float64, ServingG *float64, Fiber, Sugars, SaturatedFat, Sodium *float64}`.
- **Algorithm**:
  1. Image: `image_front_small_url`, else `image_url`, else built from `images.selected.front` (language order it, en, then the rest alphabetically; language must match `^[a-z]{2,3}$`; requires a `200` size and numeric `rev > 0`; barcode left-padded with `0` to 13 digits and split `NNN/NNN/NNN/rest`; host `images.openfoodfacts.org`).
  2. Nutrient lookup `grams(name)`: key `<name>_100g` in `nutriments`; if absent and `nutrition_data_per` is empty/`100g`/`100ml` also the bare key. Values may be JSON numbers or numeric strings (`flexFloat`); `null` = missing, not 0.
  3. kcal: `energy-kcal`; else `energy` (kJ) `/ 4.184`. If the dump's `nutrition.aggregated_set` has `per` in {`100g`,`100ml`} it takes priority per nutrient (unit g, mg `/1000`, µg|mcg `/1e6`; energy kcal as is, kJ `/4.184`), falling back to `nutriments` for nutrients missing from it.
  4. `HasFullNutrients = kcalPresent && proteinPresent && carbsPresent && fatPresent && kcal <= 900 && (protein+carbs+fat) <= 105` (constants `maxKcalPer100 = 900`, `maxMacrosPer100 = 105`). Missing values are stored as 0 but the flag is false.
  5. Optional: fiber, sugars, saturated-fat, sodium (grams, no plausibility check).
  6. `ParseUnitWeightG(quantity)`: regexes `^\s*\d+\s*[x×]\s*(\d+([.,]\d+)?)\s*g\s*$` (N x M g -> M) tried first, then `^\s*(\d+([.,]\d+)?)\s*g\s*$`; comma decimal -> dot; result must be `> 0`; otherwise nil (ml, kg, "1 L" give nil).
  7. `ParseServingG(serving_quantity, unit, serving_size)`: if unit in {"", g, ml} and serving_quantity parses -> accept if `0 < v <= 1000` (`maxServingG`); else the first `(\d+([.,]\d+)?)\s*(g|ml)\b` in `serving_size` accepted under the same bound; else nil. (If the quantity is out of range the code falls through to `serving_size`.)
  8. `Brand = first element of the comma-separated brands`, space/tab trimmed.
  9. `ThumbURL(raw)`: only `https`, no userinfo, no port; host `images.openfoodfacts.org` with path starting `/images/`, or `static.openfoodfacts.org` (rewritten to the images host); anything else -> "" (CSP `img-src` alignment, see `internal/app/router.go` other agent).
- **CSV mapping**: columns read: code, last_modified_t, product_name, brands, quantity, countries_tags, serving_quantity, serving_size, image_small_url plus `energy-kcal_100g, energy_100g, proteins_100g, carbohydrates_100g, fat_100g, fiber_100g, sugars_100g, saturated-fat_100g, sodium_100g`; `csvNumber` keeps finite floats only.
- **Postconditions**: `HasFullNutrients => kcal in [?,900] and P+C+F <= 105` (no lower bound check: negative values pass). `UnitWeightG`, `ServingG` are nil or positive.
- **Errors**: none (lenient parsing); invalid JSON sub-objects (`nutrition`, `images`) are ignored rather than discarding the product.
- **Anomalous**: kcal vs macros are not cross-checked (e.g. kcal 0 with macros > 0 passes). Items with `Name == ""` are never imported (and in deltas mean "delete").
- **Tests**: `internal/off/*_test.go`: `client_test.go, format_test.go, thumb_test.go, barcode_test.go, serving_test.go, dump_test.go, reconciler_test.go` (function names not enumerated).
- **Formal proof candidate**: yes for the pure parsing/validation predicates (bounds, `HasFullNutrients` definition, `ParseUnitWeightG/ServingG` ranges, `FrontImageURL` format); JSON leniency itself is better covered by property tests.

### R-29 OFF local search (FTS5) and barcode lookup
- **Location**: `internal/off/client.go: Client.SearchByName, buildFTSMatch, tokenizeWords, GetByBarcode, do`; `internal/off/barcode.go: NormalizeBarcode, FindByBarcode, localByBarcode`; doc `docs/off-strategy.md`.
- **SearchByName(q)**: trim; empty -> nil; no DB -> error; tokens = maximal runs of Unicode letters/digits; each token -> `"<token with " doubled>"*` joined by space (FTS5 implicit AND, prefix match); no tokens -> nil. SQL: materialized CTE over `off_products JOIN off_products_fts` with `MATCH ? AND has_full_nutrients = 1`, `bm25(off_products_fts, 0.0, 1.0, 1.0, 0.5)` (weights: ?, name 1, brand 1, quantity 0.5), then `GROUP BY lower(product_name), brands, kcal, protein, carbs, fat` taking `min(rank)`, `ORDER BY rank LIMIT MaxResults` (default 20). `UnitWeightG` derived with `ParseUnitWeightG(quantity)`. Only importable products (all four macros) are returned.
- **NormalizeBarcode(s)**: remove all whitespace; length 8 or 13 accepted, 12 (UPC-A) -> prefix `0`; otherwise (`""`, false); digits only; check digit: GS1 mod-10, weights 3/1 alternating from the right starting with the digit before the check digit: `(10 - sum%10)%10 == last digit`.
- **FindByBarcode(code, live)**: local `off_products` first (DB nil -> treated as missing); a local product is returned if `HasFullNutrients || !live`; with `live=false` and no local row -> `ErrNotFound`; otherwise `GetByBarcode`: live GET `{BaseURL}/api/v2/product/{code}.json`, headers `User-Agent: Nutreek/0.1 (+https://github.com/amon2126/nutreek)`, `Accept: application/json`; 404 or `status == 0` -> `ErrNotFound`; non-2xx -> error with first 512 bytes; network/decode errors wrapped; `FindByBarcode` wraps non-NotFound failures as `ErrUnavailable` (`fmt.Errorf("%w: %w", ErrUnavailable, err)`). Empty code -> error "barcode vuoto". (Note: `FindByBarcode` does not call `NormalizeBarcode`; the caller must.)
- **Constants**: HTTP timeout `DefaultTimeout = 10 s` (live barcode only); default `BaseURL = https://world.openfoodfacts.org`; no retry; no caching beyond the local table (live results are not written to `off_products`: they are imported as ingredients by the caller, `Ingredients.CreateOFF`).
- **Errors**: `ErrNotFound` ("prodotto OFF non trovato"), `ErrUnavailable` ("OpenFoodFacts non raggiungibile").
- **Tests**: `barcode_test.go`, `client_test.go`, `serving_test.go`.
- **Formal proof candidate**: `NormalizeBarcode` yes (checksum predicate, UPC-A extension); `buildFTSMatch` yes (output only contains quoted tokens, injection-safe property); SQL ranking no.

### R-30 OFF dump sync (bootstrap, delta, swap, guards)
- **Location**: `internal/off/dump.go: Syncer.Sync/Bootstrap/run/doSync, bootstrapReason, flushBatch, scanJSONL, LoadState, markAttempt/markSuccess/markError`; `internal/off/bootstrap.go: bootstrap, swap, vacuum`; `internal/off/delta.go: fetchIndex, pendingDeltas, oldestFrom, applyDelta`; `internal/off/sync_scheduler.go: SyncScheduler.Run/checkAndRun`.
- **State** (`off_sync_state`, singleton id=1): `last_synced_at, last_attempt_at, last_error, products_count, parser_version, last_bootstrap_at, last_delta_at, high_water` (unix seconds).
- **Constants**: `ParserVersion = 2`; `bootstrapMaxAge = 30 d`; `dumpBatchSize = 1000` rows per transaction; `swapChunk = 5000`, `swapPause = 100 ms`; guards `maxMalformedPct = 1`, `minStagedPct = 80` (applies only when current > `minGuardedCount = 1000`); `scannerBufferMax = 4 MiB`; `vacuumChunk = 2000` pages; HTTP timeout 30 min for downloads; delta index read limited to 1 MiB; country filter tag `en:italy`; CSV URL `https://static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz`; delta folder `https://static.openfoodfacts.org/data/delta/` (`index.txt`, files `openfoodfacts_products_<from>_<to>.json.gz`).
- **Decision (`bootstrapReason`)**: bootstrap if forced; `high_water == NULL`; `parser_version != ParserVersion`; `last_bootstrap_at` null or older than 30 days. Otherwise fetch the index and compute `pendingDeltas(index, highWater)`; if the chain has a gap or does not reach back to the high-water mark -> bootstrap.
- **`pendingDeltas`**: sort by `from`; walk with `reach = highWater`; skip deltas with `to <= reach`; if `from > reach` -> `(nil, false)`; else append and `reach = to`. Index lines must match the regex and have `from < to`.
- **Bootstrap**: clear `off_products_staging`; stream gz CSV (tab, lazy quotes, variable fields); header must contain every required column else error; per record: wrong field count -> malformed++; track max `last_modified_t` over ALL countries; keep rows whose `countries_tags` (comma-split) contains `en:italy`, with non-empty code and name; flush every 1000 into staging. After reading: fail if `malformed*100 > scanned*1`; fail if `imported == 0 || highWater == 0`; `highWater = min(highWater, now)`; `swap`.
- **Swap**: refuse if `current > 1000 && staged*100 < current*80`; set `high_water = NULL` first (so an interrupted swap forces a new bootstrap); delete the products absent from staging in chunks of 5000 with pauses; upsert staging into `off_products` in rowid ranges of 5000 (only rows whose columns differ, `IS NOT` row-value comparison, so unchanged rows are untouched and FTS triggers do not fire); then write `high_water, last_bootstrap_at, parser_version` and clear staging. `vacuum` runs incremental_vacuum in 2000-page steps (best effort, failure only logged).
- **Delta**: each file is applied via `scanJSONL` (malformed JSON lines silently skipped); an Italian product with a name is upserted; otherwise (not Italian or nameless) `Product{Code}` which `flushBatch` deletes; after the whole file `high_water = d.to`, `last_delta_at = now`. Idempotent (re-apply is safe). When the CSV is older than every delta the code applies all deltas anyway from `oldestFrom(index)` and logs that changes in between are missing.
- **Concurrency**: `Syncer.mu` + `syncing` flag; a second call returns `ErrSyncInProgress` ("sync OFF gia' in corso") with no queueing (admin endpoint answers 409; other agent).
- **Scheduling**: `SyncScheduler.Run` runs `checkAndRun` immediately, then every 1 h; a sync starts only if `last_synced_at` is nil or older than `Interval` (default 24 h; env `NUTREEK_OFF_SYNC_INTERVAL` per the comment) or `parser_version != ParserVersion`. Failures are logged (`markError` stores `last_error`); `ErrSyncInProgress` is silent.
- **Failure behaviour**: a failed download/parse leaves the existing products; a failure in the middle of a swap leaves a mix of rows and `high_water = NULL`; the 5 s `busy_timeout` of other writers is protected by the chunking.
- **Invariants**: `high_water` is never later than `now` at bootstrap time; `high_water` advances only after a file is fully applied; `off_products` rows are Italian, named, keyed by barcode.
- **Tests**: `dump_test.go`, `format_test.go`, `thumb_test.go`, `serving_test.go` (sync paths with a fake HTTP server; contents not enumerated).
- **Formal proof candidate**: yes for `pendingDeltas` (output chain contiguous, ordered, covers `(highWater, max to]` or reports a gap) and `bootstrapReason` (pure); the rest is I/O orchestration, model as state machine.

### R-31 OFF reconciler (local ingredient -> OFF match)
- **Location**: `internal/off/reconciler.go: Reconciler.RunOnce, Run, findBestMatch, significantWords, shareWord, upsertOFF`.
- **Parameters**: `MaxBatch` default 50, `MinAge` default 7 days, loop `interval` default 24 h (first run after one interval, not immediately).
- **Algorithm**: `LocalsToReconcile(max, now-minAge)` (ingredients not verified recently; DB agent). For each: significant words = lowercase words split on space, tab, `,`, `.`, `-`, `/`, `(`; length (bytes) `>= 4`; not in the stop-word set {di, del, della, il, lo, la, dop, igp, bio, doc, stg, con, per, the, and}. No significant word -> no match. Seed query = first two significant words (or the single one); `SearchByName(seed)`; choose the FIRST result (rank order) with `HasFullNutrients`, sharing at least one significant word with the local name, and with equal brand (case-insensitive) when both brands are non-empty.
- **Outcomes**: search error -> `Errors++`, ingredient untouched (retried sooner); no match -> `TouchVerified` (not retried for MinAge); match -> `CreateOFF(...)` (unit defaults to `g`; if `ErrBarcodeAlreadyUsed` reuse the existing ingredient id) then `MarkSuperseded(local, offID)`.
- **Anomalous**: matching ignores nutrient values entirely (a name-only match may replace an ingredient whose macros are very different; with "superseded" semantics defined by DB/other agent); `len(w) < 4` counts bytes, not runes.
- **Tests**: `reconciler_test.go`. **Proof candidate**: partially (`significantWords`, `shareWord` pure); the correctness of a match is heuristic.

### R-32 OFF-imported name normalization and "aligned" flag (documented, implemented in DB layer)
- **Location**: `internal/db/ingredient_normalize.go: NormalizeOFFName, NormalizeOFFBrand` (not read; summarized from `docs/off-strategy.md`); `ingredients.off_aligned`.
- **Rules (doc)**: collapse whitespace; strip trailing `, ; : - .`; ALL CAPS (4+ letters) -> lowercase; first letter uppercased; cut to 200 runes; brand list keeps the first brand; nutrients/barcode untouched. `off_aligned` set by `CreateOFF`, cleared by `Ingredients.Update` when a value differs by more than 0.01 (0.0005 for micronutrients). **Unverified in code in this pass.**

### R-33 Recipe import from a web page (schema.org/Recipe JSON-LD)
- **Location**: `internal/recipeimport/recipeimport.go: Parse, decodeLD, findRecipeNode, typeIncludes, fromRecipeNode, firstString, stringSlice, parseYield`; `internal/recipeimport/fetch.go: Fetcher.FetchAndParse` (R-24).
- **Inputs**: HTML bytes. **Outputs**: `ParsedRecipe{Name, Description string, Servings int, Ingredients []string}` (free text lines; the user maps them to DB ingredients by hand: no automatic ingredient matching, no quantity parsing).
- **Algorithm**: regex `(?is)<script[^>]*type\s*=\s*["']application/ld+json["'][^>]*>(.*?)</script>` finds all blocks (none -> `ErrNoRecipe`). For each block in document order: `strings.TrimSpace`, `json.Unmarshal`; if that fails retry after `html.UnescapeString`; undecodable blocks are skipped. `findRecipeNode` walks object / array / `@graph` depth-first and returns the first node whose `@type` (string or array) equals `Recipe` (`strings.EqualFold`). Only the FIRST recipe found is returned; no recipe in any block -> `ErrNoRecipe`.
- **Fields**: `name`, `description`: string or array (first non-blank string), `TrimSpace`. Ingredients: `recipeIngredient`, else legacy `ingredients`; string or array of strings, trimmed, blanks dropped (non-string array items dropped). Servings `parseYield(recipeYield)`: JSON number -> `int(v)` (truncation: 4.9 -> 4; negative numbers stay negative, e.g. -3 -> -3: *no lower bound check, a risk*); string -> first run of digits `\d+` via `Atoi`; array -> first element with `n > 0`; otherwise 0 (unknown). Quantities with fractions in a string ("1.5 servings") yield `1`; ranges "4-6" yield `4`.
- **Errors**: `ErrNoRecipe`, `ErrInvalidURL` (scheme/host/blocked IP), wrapped fetch errors, "la pagina ha risposto N" for non-200.
- **Anomalous**: HTML not UTF-8 is not transcoded (`io.ReadAll` bytes used as is); `Name` may be empty; microdata (`itemprop`) is NOT supported; a recipe inside a JSON-LD block that fails to parse is ignored silently.
- **Tests**: `recipeimport_test.go: TestParseSingleRecipeObject, TestParseGraphArray, TestParseTopLevelArray, TestParseHTMLEscapedJSON, TestParseNoRecipe, TestValidatePublicURLScheme, TestValidatePublicURLBlocksLoopback` (no test for `parseYield` edge cases or fetch limits).
- **Formal proof candidate**: partially (`parseYield` postcondition `result >= 0` currently FALSE for negative JSON numbers; a contract would force a fix: this is a good example). `Parse` is total and pure.

### R-34 Recipe photo processing
- **Location**: `internal/photo/photo.go: Process, fit, resize, span, encode`; storage and size rules in `internal/db` + `internal/app/recipe_photo*.go` (other agents).
- **Inputs**: raw bytes, ctx. **Outputs**: `photo` JPEG (long side <= `MaxSide = 1200`), `thumb` JPEG (`ThumbSide = 160` square, center crop), both quality `82`.
- **Preconditions/limits**: `image.DecodeConfig` must succeed and format must be `jpeg` or `png` (else `ErrFormat`); `Width > 0`, `Height > 0` and `Width*Height <= MaxPixels = 16_000_000` (else `ErrDimensions`) — checked from the header BEFORE decoding. A global one-slot semaphore (`slot`, capacity 1) serialises decoding; waiting is abortable by ctx (returns `ctx.Err()`). A decode error after a good header -> `ErrFormat`.
- **Algorithm**: `fit(w,h,limit)`: if both sides `<= limit` unchanged (no upscaling); else if `w >= h`: `(limit, max(1, (h*limit + w/2)/w))` (integer rounding to nearest, half up) else `(max(1,(w*limit + h/2)/h), limit)`. `resize` = box filter: destination pixel (dx,dy) averages the source rectangle `[i*m/n, (i+1)*m/n)` (integer division; when empty uses one pixel, so enlarging repeats pixels), summing 16-bit premultiplied RGBA; alpha is composited over WHITE: `c' = (sum_c + (0xffff*n - sum_alpha)) / n >> 8`, alpha forced to `0xff`. Thumbnail: `side = min(w,h)` of the resized image, offset `((w-side)/2, (h-side)/2)`, resized to 160x160 (so a photo smaller than 160 px is enlarged). Both encoded with `image/jpeg` at quality 82. Re-encoding drops EXIF/GPS and all metadata (privacy property stated in the package doc).
- **Anomalous**: EXIF orientation is not applied (it is discarded; phone photos may appear rotated: *guess, not tested*); 16-bit PNG / progressive JPEG memory up to 100-200 MB per decode (comment in code), serialised by `slot`; the multiplication `Width*Height` is `int` (fine on 64-bit; would overflow on 32-bit only above the limit anyway). Animated formats other than png/jpeg refused (GIF/WebP -> `ErrFormat`).
- **Tests**: `photo_test.go: TestProcessJPEG, TestProcessPNG, TestProcessRefuses, TestProcessWaitsForItsTurn, TestResizeAverages, TestFit`.
- **Formal proof candidate**: yes for `fit` (postcondition `1 <= w' <= limit`, `1 <= h' <= limit`, ratio preserved within rounding, identity when inside) and `span` (non-empty range inside `[0, m]`); the JPEG codec is not.

### R-35 Update check (new release notification for the owner)
- **Location**: `internal/updates/updates.go: Service.Status/SetEnabled/Check/fetch/Run, IsRelease, parseSemver, newer, prerelease`; wired in `cmd/nutreek/main.go` (`go a.Updates.Run(ctx, logger)`, only if `a.Updates != nil`; dropped in demo builds).
- **Active rule**: `Status.Active() = Allowed && Enabled && Release` where `Allowed` = env `NUTREEK_UPDATE_CHECK` (default true), `Enabled` = instance setting `update_check` (absent = on; value `"0"` = off, anything else on), `Release` = build version parses as semver `vX.Y.Z`. Dev and `latest-<sha>` builds never check.
- **Version rules**: `parseSemver`: must start with `v`; cut at the first `-` or `+`; exactly 3 dot-separated parts, each `strconv.Atoi` (so `v1.2` -> nil, negative parts like `v1.-2.3` parse as -2: *unlikely edge*). `newer(a,b)`: false if either does not parse; compare major, minor, patch numerically; if equal numbers: `true` iff `a` has no prerelease suffix and `b` has one (`v2.1.0` newer than `v2.1.0-rc1`). Two prereleases with the same numbers are never newer than each other; `+build` metadata ignored.
- **I/O**: GET `DefaultURL = https://raw.githubusercontent.com/easly1989/nutreek/site-data/versions.json`, client timeout 15 s, no auth, no retry, no custom headers, body decoded as `{"stable":{"version":"vX.Y.Z","published":RFC3339}}`; `list.Stable.Version` must be a release else error "no release is published". Result kept only in memory (`Service.last`, mutex-protected): lost on restart. Errors are generalized strings ("could not reach GitHub", "GitHub answered N", "the list of versions could not be read"). Release link `https://github.com/easly1989/nutreek/releases/tag/<latest>`.
- **Schedule**: first check 1 minute after start, then every 24 h (`time.NewTicker`), until ctx ends. `SetEnabled(true)` runs a check immediately; `SetEnabled(false)` only stores the choice. Nothing is sent to GitHub except the plain GET (no version, no id).
- **Postconditions**: `Status` never triggers I/O; `Available = newer(latest, current)` only when `last.err == nil`.
- **Errors**: none exported. **Failure behaviour**: logged (error if settings read fails; warning if no answer), previous result is overwritten with the error (a failed check hides an earlier success: `Status` shows `Err` and no `Latest`).
- **Tests**: `updates_test.go: TestIsRelease, TestNewer, TestSeesANewerRelease, TestOffMeansNoRequest, TestFailedCheckIsReported`.
- **Formal proof candidate**: yes for `parseSemver`/`newer` (strict partial order on versions: irreflexive, antisymmetric, transitive — transitivity with prerelease handling should be checked; `v1.0.0-rc1` vs `v1.0.0-rc2` incomparable).

### R-36 Mailer (SMTP password-recovery mail)
- **Location**: `internal/mailer/mailer.go: New, Mailer.Send, dial, build`; config in `internal/config/config.go` (`NUTREEK_SMTP_HOST/PORT(587)/USER/PASSWORD/FROM/TLS`, `NUTREEK_BASE_URL` required together with SMTP: see `config_oidc_test.go: TestLoadSMTP`); callers in `internal/app` (recovery flow, other agent).
- **Preconditions (`New`)**: host non-empty; `0 < port <= 65535`; TLS mode in {`starttls` (default, port 587), `tls` (implicit, 465), `none`}; `From` parsed by `net/mail.ParseAddress`. No connection is made in `New`.
- **`Send(ctx, to, subject, text, html)`**: recipient parsed with `mail.ParseAddress`; subject containing CR or LF is refused (header injection); builds `multipart/alternative` with `text/plain` and `text/html`, each UTF-8 quoted-printable; random 12-byte hex boundary and Message-ID `<hex@domain-of-From>` (`nutreek.invalid` fallback); headers `Auto-Submitted: auto-generated`, `Date` UTC RFC1123Z, Subject Q-encoded. Dial: TCP timeout 15 s; connection deadline = min(now+30 s, ctx deadline); TLS 1.2 minimum with `ServerName = host`; STARTTLS mode REQUIRES the server to advertise STARTTLS (else error), never silently downgrades. If `User != ""` uses `smtp.PlainAuth` (net/smtp refuses PLAIN over an unencrypted non-localhost connection). Sequence MAIL FROM, RCPT TO, DATA, QUIT. One message per connection; no retry, no queue.
- **Errors**: all wrapped strings prefixed `mailer:`; no sentinels. **Anomalous**: the `to` display name is passed through `mail.Address.String()` (RFC 2047 encoded by the library); `html` and `text` are not sanitised here (callers build them from templates).
- **Tests**: `mailer_test.go: TestSendBuildsAMultipartMessage, TestSendRefusesHeaderInjection, TestStartTLSIsRequiredWhenAsked, TestNewChecksTheSettings`.
- **Formal proof candidate**: partially: contract "no CR/LF can reach a header" (subject checked; `to` and `from` are re-serialised by the parser) is a good property to state.

### R-37 Public demo (throwaway accounts, seed data, purge)
- **Location**: `internal/demo/demo.go: LoadConfig, Prepare, Service.Start/Candidates/Group/IdleHours, createUser, pickCode`; `internal/demo/seed.go: seed, products, SeedAccount`; `internal/demo/purge.go: Service.Seen/Purge/Run, NextNightly, deleteUnused`; wiring `cmd/nutreek/demo_on.go` (only the demo build imports the package) and `applyDemo` in `cmd/nutreek/main.go` (disables backups, updates, notifications in demo).
- **Config** (env, defaults): `NUTREEK_DEMO_IDLE` 2 h (duration > 0), `MAX_USERS` 200, `STARTS_PER_HOUR` 10 (per address), `MAX_BODY` 1 MiB, `MAX_INGREDIENTS` 300 (per user), `MAX_RECIPES` 100 (per user); invalid or non-positive values are startup errors. The limits are enforced in `internal/app` (other agent: `demo_lockdown_test.go`).
- **`Prepare`**: refuses a database that has any user whose email does not end with `@demo.invalid` (the demo DELETES users, so it must never meet real data) BEFORE writing anything; creates `demo_meta, demo_groups, demo_members` (outside goose migrations on purpose), marks `demo=1`, seeds the shared demo OFF products in one transaction.
- **`Start(lang, as)`** (one transaction, rolled back on any error): `lang` outside {`en`,`it`} -> `en`; creates a group; names are a shuffled list (`math/rand/v2`, unseeded: non-deterministic); `as` in {plan (default), coach, client}. Plan: one visitor with a full profile (`persona`: 72 kg, 172 cm, age 34, F, moderate, 2100 kcal / P140 / C230 / F70), onboarding and tour already done, history of `historyWeeks = 12` weeks, own plan. Coach / client: 4 people [coach (78 kg, 181, 41, M, active, 2600 kcal), steady client (64 kg, 165, 29, F, light, 1800), struggling client (88 kg, 178, 47, M, sedentary, 2000), steady client]; the first two are linked to the coach with `assigned_plan_id = library[i]` and their weeks get `source_plan_id` set; the 4th is left free to add. Users get email `demo-<16 hex>@demo.invalid`, `password_hash = '!'` (never matches bcrypt), `bmi = profile.BMI`, `bmr = profile.BMR(…, profile.AgeFromBirthYear(birthYear), sex)` (R-05). Cheat histories: `fewCheats`, `manyCheats` by persona.
- **`Seen`**: updates `demo_groups.last_seen_at` (UTC `YYYY-MM-DD HH:MM:SS`, SQLite text format) at most once per minute per user (in-memory map).
- **`Purge(all)`**: in ONE transaction: groups idle longer than `Idle + 1 minute` (`last_seen_at < now - Idle - seenEvery`), or all groups and all `@demo.invalid` users when `all`; for the users' ingredients (`created_by IN users`): set `created_by = NULL`, delete users (cascade), then `deleteUnused` repeats passes deleting ingredients that no FK (and no `nutritionist_meal_items` row, checked by hand because it is `ON DELETE SET NULL`) still references, until a pass makes no progress; delete groups; if `all` also `DELETE FROM sessions`. Returns the number of groups.
- **Schedule** (`Run`): purge idle once at start, then every `5 min`; every night at `PurgeHourUTC = 3` (UTC) purge everything (`NextNightly`: today 03:00 UTC if still in the future, else tomorrow).
- **Failure handling**: errors logged (suppressed when ctx cancelled); the next tick retries. `Start` failing leaves nothing (transaction).
- **Invariants**: every demo user has an `@demo.invalid` email and belongs to exactly one group; no real user can exist in a demo database.
- **Tests**: `demo_test.go: TestPrepare, TestStart, TestStartGroups, TestWords, TestLoadConfig, TestLoadConfigLimits`; `seed_test.go: TestSeedWords, TestSeedLanguages, TestSeedFillsThePages, TestStartIsFast, TestSeedAccount`; `purge_test.go: TestPurgeIdle, TestPurgeKeepsSharedIngredient, TestPurgeAll, TestNextNightly, TestSeen`; app-level `demo_*_test.go`.
- **Porting note**: the demo build relies on a package that is excluded at compile time (build tag/`demo_on.go`, `TestDemoAbsentFromNormalBuild`); a rewrite should keep demo code out of the production binary or gate it by an explicit flag. The seed data (`textEN`, `textIT`, plans, recipes) is ~2,400 LOC and is content, not logic.
- **Formal proof candidate**: partial: `NextNightly` (result is the smallest 03:00 UTC strictly after `now`), the purge cutoff arithmetic, the "Prepare refuses foreign users" precondition. Seed content no.

### R-38 Workout energy and daily goal raise
- **Location**: `internal/domain/workout.go: WorkoutKcal, ReferenceWeightKg`; `internal/db/workout.go` (line ~72: looks up `kcal_per_hour` of the activity and the user's weight, calls `WorkoutKcal`); `internal/app/plan_handlers.go: goalKcalFor` (other agent's file, rule lives there).
- **Formula**: `WorkoutKcal(kcalPerHour, minutes, weightKg)`: if `weightKg > 0` then `kcalPerHour *= weightKg/70`; result `= round(kcalPerHour/60*minutes*10)/10` (`math.Round`, half away from zero, one decimal). Weight 0 or negative means "unknown": the list figure is used as is (it is calibrated for 70 kg). `minutes` is not range checked here.
- **Daily goal**: `goalKcalFor(user, workoutKcal)`: `nil` user -> nil; if `TargetKcal == nil || !WorkoutsInGoal || workoutKcal <= 0` -> `TargetKcal` unchanged; else a NEW value `TargetKcal + workoutKcal` (the profile value is never modified). Only kcal goal is raised; protein/carbs/fat targets are not.
- **Errors**: `ErrActivityNotFound` (db). **Anomalous**: workout kcal stored at log time (`KcalBurned`), so later weight changes do not recompute old logs.
- **Tests**: `internal/app/goal_kcal_test.go: TestGoalKcalFor`; no direct test of `WorkoutKcal` located (`internal/domain` has no tests).
- **Formal proof candidate**: yes (pure, monotone in minutes and weight; rounding to 0.1).

### R-39 Water target
- **Location**: `internal/domain/user.go: User.WaterTargetML` (default 2000, never NULL); `internal/app/plan_handlers.go: waterTargetFor` (falls back to 2000 ml when the user is nil or the value is unset); `internal/notify/notify.go` (R-23: target = `WaterTargetML` if `> 0`, else 2000); stats `WaterML/7/1000` (R-10).
- **Rule**: hydration target is a per-user integer in ml; `<= 0` is treated as 2000 by every consumer (the constant 2000 is duplicated in at least three places). Range validation of the setting is in the HTTP layer (not read).
- **Tests**: `internal/notify/notify_test.go` covers the notify use. **Proof candidate**: no (constant default).

## 3. Background jobs and scheduled work

All jobs are goroutines started in `cmd/nutreek/main.go` (lines ~245-300) and stop when the root context is cancelled (SIGINT/SIGTERM). There is no external scheduler, no job queue and no persisted job table; state that must survive restarts lives in `instance_settings` / `off_sync_state` / `notifications_sent`-style tables (DB audit).

| Job | Code | Trigger / frequency | What it does | Failure handling |
|---|---|---|---|---|
| Reminder ticker | `notify.Service.Run/Tick` (R-23) | every 1 minute; started only if VAPID keys could be ensured; NOT started in demo | per user: reminders due in the last 2 min -> Web Push; every 60th tick also `ForgetOldSent` | per-user errors logged, others continue; a failed push is not retried (key already marked); a missed window (> 2 min down) is lost |
| Update check | `updates.Service.Run` (R-35) | first check about 1 min after start, then every 24 h; only if `NUTREEK_UPDATE_CHECK` and the instance setting allow it and the build is a release | GET `versions.json` from GitHub, stores the answer in memory | result replaced by the error text, logged; next attempt in 24 h; dropped in demo |
| OFF sync scheduler | `off.SyncScheduler.Run` (R-30) | runs a check immediately at start, then hourly; a sync starts if `last_synced_at` is nil or older than `NUTREEK_OFF_SYNC_INTERVAL` (24 h) or `parser_version != 2`; disabled by `NUTREEK_OFF_SYNC_ENABLED=false` | bootstrap from CSV dump (monthly or when deltas cannot bridge) or apply daily delta files | error stored in `off_sync_state.last_error`, logged; old products kept; retried at next hourly check (so a persistent failure is retried hourly: no back-off); `ErrSyncInProgress` is silent |
| OFF reconciler | `off.Reconciler.Run` (R-31) | every `NUTREEK_RECONCILE_INTERVAL` (24 h; first run after one interval, not at start); disabled by `NUTREEK_RECONCILE_ENABLED=false` | up to 50 local ingredients not verified for 7 days are matched against the OFF table and superseded or touched | search errors counted, ingredient retried next run |
| Demo purge | `demo.Service.Run` (R-37) | at start, then every 5 min (idle groups); every night 03:00 UTC (everything) | deletes idle demo accounts, groups, orphan ingredients | logged; retried next tick; only exists in the demo build |
| Backup scheduler | `cmd/nutreek/main.go: runBackupScheduler` | `NUTREEK_BACKUP_ENABLED` (default false), interval 24 h, keep 7 | SQLite backup file | *other audit*; switched off in demo |
| Seen-tracking in demo | `demo.Service.Seen` | on each demo request, DB write at most once a minute per user | bumps `last_seen_at` | n/a |

Not a job but time-dependent: feature cache TTL 60 s (R-20); subscription expiry evaluated at read time (R-21); `AgeFromBirthYear` uses the system clock (R-05); photo decoding is serialised by a one-slot semaphore (R-34).

Single-instance assumptions: the OFF syncer guards concurrency with an in-process mutex only; the notify exactly-once guarantee relies on `MarkSent` (DB uniqueness) and so also holds across two instances; the feature cache is per process (up to 60 s stale after an admin toggle on another replica).

## 4. External integrations

| Integration | Code | Endpoint | Auth | Timeout / retries | Caching | If unavailable |
|---|---|---|---|---|---|---|
| OpenFoodFacts live product | `off/client.go: GetByBarcode` | `GET {NUTREEK_OFF_BASE_URL=https://world.openfoodfacts.org}/api/v2/product/{code}.json` | none; `User-Agent: Nutreek/0.1 (+https://github.com/amon2126/nutreek)` | 10 s, no retry | none (local `off_products` is consulted first; live results are not stored) | `FindByBarcode` returns `ErrUnavailable`; UI shows an error; local table search still works |
| OFF CSV dump | `off/bootstrap.go` | `NUTREEK_OFF_CSV_URL` (`static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz`) | none | 30 min client timeout, streamed, no retry within the run | result lives in `off_products` | sync fails, previous data kept; search quality degrades with age |
| OFF delta | `off/delta.go` | `NUTREEK_OFF_DELTA_URL` (`.../data/delta/`): `index.txt` (<= 1 MiB) and `openfoodfacts_products_<from>_<to>.json.gz` | none | as above | `high_water` in `off_sync_state` | as above |
| OFF images | `off/types.go: FrontImageURL, ThumbURL` | `images.openfoodfacts.org` (hot-linked by the browser; only host/path shapes validated server-side) | none | browser | browser | image missing |
| GitHub release list | `updates` | `https://raw.githubusercontent.com/easly1989/nutreek/site-data/versions.json` | none | 15 s, no retry | in memory | status shows error; no feature depends on it |
| Browser push services (FCM, Mozilla, Apple...) | `notify/notify.go: WebPush.Send` | the subscription endpoint stored per device | VAPID (ES256 JWT with instance keys); subscriber `https://github.com/easly1989/nutreek` | 5 s client (`SafeClient(5s)`), no retry, TTL 3600 s | none | device not notified; 404/410/401/403 delete the subscription |
| SMTP | `mailer` | `NUTREEK_SMTP_HOST:PORT` (587 default) | optional PLAIN user/password; STARTTLS (default) / implicit TLS / none | dial 15 s, whole session 30 s or ctx, no retry, no queue | none | password recovery unavailable (the handler is only active when a mailer exists); send errors surface to the HTTP layer |
| Store plugins | `stores` | operator-configured base URL: `/search`, `/product`, `/availability` | per-plugin Bearer token, stored AES-GCM sealed with a key derived from `NUTREEK_SECRET_KEY` | 6 s, body <= 1 MiB, no redirects, no retry | none in package | search in that store fails; shopping list still works |
| Recipe web pages | `recipeimport/fetch.go` | any public http(s) URL typed by the user | none | 10 s, <= 5 redirects, body <= 5 MiB | none | import fails with an error message |
| OIDC / WebAuthn | `internal/sso`, passkeys | *other audits* | | | | |

Secrets handled in the scope: VAPID private key (plain in `instance_settings`), plugin tokens (sealed), SMTP password (env, never logged: *not verified*). Required env for the scope: `NUTREEK_SECRET_KEY` (>= 16 chars, global config), `NUTREEK_OWNER_EMAIL`, `NUTREEK_PREMIUM_ENABLED`, `NUTREEK_UPDATE_CHECK`, `NUTREEK_OFF_*`, `NUTREEK_RECONCILE_*`, `NUTREEK_STORES_ALLOW_PRIVATE`, `NUTREEK_SMTP_*`, `NUTREEK_BASE_URL`, `NUTREEK_DEMO_*`.

## 5. Feature entries

### F-DOM-01 Macro and calorie computation
- **Description**: kcal/protein/carbs/fat of ingredients, recipes (per serving), meal items, meals, days, weeks; cheat meals replace planned items.
- **Code**: `internal/macros/macros.go`; rules R-01, R-02, R-11.
- **Data touched**: reads ingredients (`*_per100`, `unit_weight_g`), recipe items, meal items, customizations, cheats; writes nothing.
- **Edge cases**: pieces without unit weight count as grams; recipe with servings <= 0 gives zero; customizations override a recipe; kcal not derived from macros; negative per-100 values accepted.
- **Tests**: `macros_test.go`, `grams_test.go`, `shares_test.go`.
- **Issues**: silent `pz -> g` fallback; shopping ignores customizations while macros honour them; floating point, no rounding policy.

### F-DOM-02 Piece (unit weight) support
- **Description**: ingredients can be counted in pieces (`pz`) when `unit_weight_g > 0`; OFF import derives it from the product quantity text.
- **Code**: `domain.Ingredient.PieceWeight`, `macros.Grams`, `off.ParseUnitWeightG`; R-02, R-28.
- **Data touched**: `ingredients.unit_weight_g`.
- **Edge cases**: removing unit weight while pieces are in use is handled in the DB layer (`TestUnitWeightRemovedKeepsPieces`); "6 x 25 g" -> 25; "1 L" -> none.
- **Tests**: `grams_test.go`, `off/serving_test.go`, `db/unit_weight_test.go`.
- **Issues**: customization quantities have no unit field (no pieces).

### F-DOM-03 Adherence score, streaks, ingredient swap ranking
- **Description**: daily adherence (100 minus kcal deviation caused by cheats), weekly average, streak of days above a threshold; ranking of replacement ingredients with the same macros.
- **Code**: `macros/adherence.go`, `macros/replace.go`; R-03, R-04.
- **Data touched**: read-only.
- **Edge cases**: a week with nothing planned scores 0 (not 100); a day with zero planned kcal but cheats scores 0.
- **Tests**: `adherence_test.go`, `replace_test.go`.
- **Issues**: only kcal drives the score; "ScoreWeek" excludes days without planned macros.

### F-DOM-04 Body indices and calorie formula (BMI, BMR, TDEE by formula)
- **Description**: BMI + category, Mifflin-St Jeor BMR, activity multiplier TDEE, protein reference weight for obese users, availability gate.
- **Code**: `profile/profile.go`; R-05; indices saved in `users.bmi/bmr` by the profile handler.
- **Data touched**: `users.weight_kg/height_cm/birth_year/sex/activity_level/bmi/bmr`.
- **Edge cases**: unknown activity -> 1.4 here but 1.2 in `service`; sex other than M treated as F; age by calendar year only.
- **Tests**: `profile_test.go`.
- **Issues**: two TDEE multiplier tables and two defaults; JS twin of `ProteinWeight`.

### F-DOM-05 Adaptive TDEE
- **Description**: estimates real maintenance calories from average planned intake and weight change over weeks; confidence 25/50/75/100.
- **Code**: `tdee/estimator.go`, `service/tdee_service.go`; R-06, R-07; shown on stats and profile pages.
- **Data touched**: reads weekly plans (creating empty plan rows as a side effect), weight logs, user BMR/target.
- **Edge cases**: needs >= 1 logged day and two interpolated weights; values outside (500, 8000) discarded.
- **Tests**: `tdee/estimator_test.go` (8); none for the service; `app/onboarding_tdee_test.go`.
- **Issues**: intake = plan, not a diary; 6-day weight delta divided as 7 days (my observation); doc says exponential but weights are linear; side-effect row creation on read.

### F-DOM-06 Weight tracking and trend text
- **Description**: one weigh-in per day (upsert), list/range reads, delete; stats tile gives the change over the displayed weeks in words.
- **Code**: `db/weight.go`, `app/stats_view.go: weightTrend`; R-08, R-09.
- **Data touched**: `weight_logs(user_id, measured_at, weight_kg, note)`.
- **Edge cases**: second entry same day overwrites; unparsable stored date becomes year 1; threshold 0.05 kg for "steady".
- **Tests**: weight repository tests not located; `app/stats_view_test.go` exists (contents not read).
- **Issues**: **no moving average / smoothing exists anywhere in the code** (searched); "trend" is first-vs-last delta only; `LogWeight` returns `LastInsertId` which is unreliable on upsert-update.

### F-DOM-07 Statistics page
- **Description**: weekly averages of kcal/macros, workouts, cheats, water, adherence, weight, TDEE series.
- **Code**: `app/stats_view.go`, `stats_handlers.go`; R-10.
- **Data touched**: read-only over plans, workouts, water, weight.
- **Edge cases**: division guards on every average; water always `/7`.
- **Tests**: `app/stats_view_test.go`, `i18n_stats_test.go`.
- **Issues**: empty weeks produce zeros, not gaps, except TDEE/adherence.

### F-DOM-08 Weekly plan generation from the nutritionist plan
- **Description**: fills an empty week by picking, per day and slot, the variation closest to the per-slot share of the daily target.
- **Code**: `planner/generator.go`, `service/planner_service.go`; R-12, R-13.
- **Data touched**: creates plan row, meals, meal items; sets `source_plan_id`.
- **Edge cases**: refuses when no kcal target, no variations, or week not empty.
- **Tests**: `planner/generator_test.go` (6); `db/planner_db_test.go`; none for service.
- **Issues**: greedy, not optimal; seed is `weekStart.Unix()` (zone dependent); uses Go's PRNG sequence; creation and `SetSourcePlan` not shown atomic.

### F-DOM-09 Recipes: nutrition, portions, photos, import
- **Description**: recipe totals, per serving, fractional servings in meals; photo upload re-encoded; import from URL.
- **Code**: `macros`, `photo/photo.go`, `recipeimport/*`; R-11, R-33, R-34, R-24.
- **Data touched**: `recipes`, `recipe_items`, `recipe_photos` (DB audit).
- **Edge cases**: servings 0; photos > 16 Mpx refused before decoding; import returns only text lines.
- **Tests**: `photo_test.go`, `recipeimport_test.go`, `db/recipe_*_test.go`.
- **Issues**: `parseYield` can return negative; EXIF orientation dropped (guess: rotated photos); SSRF check has a DNS-rebinding window.

### F-DOM-10 Shopping list
- **Description**: aggregates ingredient grams over 1-4 weeks, with household shares, merges, manual items, pre-shopping check, ignore/check state, undo.
- **Code**: `db/shopping.go`, `shopping_merge.go`, `shopping_manual.go`, `shopping_precheck.go`, `shopping_undo.go`; R-14, R-15, R-16, R-17.
- **Data touched**: `shopping_lists`, `shopping_list_items`, `shopping_list_shares`, `shopping_list_merges`, `shopping_user_items`; rewrites plan rows on auto merge.
- **Edge cases**: meals with cheats are skipped; list week count clamped 1..4; precheck is all-or-nothing; checked flag kept only if quantity unchanged (< 0.01).
- **Tests**: `db/shopping_test.go`, `shopping_merge_test.go`, `shopping_undo_test.go`, `shopping_precheck_test.go`, `shopping_manual_test.go`, `household_test.go`, `unit_weight_test.go`, `app/shopping_*_test.go`.
- **Issues**: generation mutates (creates plan rows); merge rewrites meal items; "some" reduction lost at regeneration; non-deterministic sort_order from map iteration; customizations ignored.

### F-DOM-11 Household (shared plan with people)
- **Description**: up to 6 extra people with their own kcal target; quantities scaled by ratio and rounded to steps; per-person overrides and skipped meals; shopping shares.
- **Code**: `household/household.go`, `db/household.go`; R-18, R-19; `docs/household.md`.
- **Data touched**: `household_people`, per-person quantities/skips, `shopping_list_shares`.
- **Edge cases**: ratio exactly 1 gives unrounded owner quantity; cheats scaled by ratio; owner is not a person.
- **Tests**: `household/household_test.go`, `db/household_test.go`, `app/household_handlers_test.go`.
- **Issues**: max-6 check not atomic; same sentinel for several errors.

### F-DOM-12 Coach mode
- **Description**: coach role manages clients, assigns library plans; clients get the plan as effective nutrition plan.
- **Code**: `db/coach.go`, `domain/coach.go`, `service.EffectivePlanFull`; R-22.
- **Data touched**: `coach_clients`, `nutritionist_plans`, `weekly_plans.source_plan_id`, `users.role`.
- **Edge cases**: one coach per client; assignment only of the coach's own plan.
- **Tests**: `db/coach_test.go`, `app/demo_coach_test.go`, `app/nutritionist_ownership_test.go`.
- **Issues**: role/permission checks are in handlers; `ErrCoachClientNotFound` conflates two causes.

### F-DOM-13 Premium gating and subscriptions
- **Description**: feature flags with kill switch and premium flag; instance-level master switch; owner bypass; subscription expiry.
- **Code**: `app/features.go`, `db/features.go`, `db/subscriptions.go`, `domain/subscription.go`; R-20, R-21; `docs/premium-features.md`.
- **Data touched**: `features`, `subscriptions`.
- **Edge cases**: fail-open on any error; unknown key allowed; 60 s cache.
- **Tests**: `db/subscriptions_test.go` (4), `app/require_feature_test.go`.
- **Issues**: fail-open on DB error is a business decision to confirm; no gating truth-table test.

### F-DOM-14 Reminders and Web Push
- **Description**: water, gym, meal and custom reminders delivered as Web Push in the user's time zone with quiet hours, exactly once.
- **Code**: `notify/*`; R-23, R-24.
- **Data touched**: reminder settings, push subscriptions, sent-keys, instance VAPID keys.
- **Edge cases**: DST, midnight lookahead for gym, wrap-around quiet hours, invalid time strings read as 00:00.
- **Tests**: `notify_test.go` (`TestDueDSTAndMidnight, TestInQuiet, TestDue, TestTick`), `webpush_test.go`, `client_test.go`.
- **Issues**: no catch-up; failed push never retried; "HH:MM" parsing without validation.

### F-DOM-15 OpenFoodFacts product database
- **Description**: local Italian OFF subset (FTS5 search), live barcode lookup, daily sync, import as ingredients, reconciliation of local ingredients.
- **Code**: `off/*`; R-28..R-32; `docs/off-strategy.md`.
- **Data touched**: `off_products`, `off_products_fts`, `off_products_staging`, `off_sync_state`, `ingredients` (create/supersede).
- **Edge cases**: plausibility limits; delete on delta for non-Italian/nameless; swap guard 80%; interrupted swap forces bootstrap.
- **Tests**: `dump_test.go` (12), `client_test.go` (8), `barcode_test.go` (5), `format_test.go` (8), `serving_test.go`, `thumb_test.go`, `reconciler_test.go` (2).
- **Issues**: reconciler matches by name only; `FindByBarcode` does not normalise; hourly retry without back-off.

### F-DOM-16 Store plugins and price estimate
- **Description**: connect external stores via a small HTTP contract; search products, see availability, estimate shopping cost in whole packs.
- **Code**: `stores/*`, `db/stores.go` (other audit); R-25, R-26, R-27; `docs/store-plugins.md`.
- **Data touched**: plugin rows with sealed tokens; imported ingredients.
- **Edge cases**: size/price/nutrition validation ranges; private hosts blocked unless opted in; built-in stores in-process.
- **Tests**: `stores/stores_test.go`, `builtin_test.go`, `db/stores_test.go`, `app/stores_*_test.go`.
- **Issues**: no KDF for the key; no retries/caching; invalid products silently dropped.

### F-DOM-17 Workouts and daily goal
- **Description**: log activities with kcal scaled to body weight; optionally add burned kcal to the day's goal.
- **Code**: `domain/workout.go`, `db/workout.go`, `app/plan_handlers.go: goalKcalFor`; R-38.
- **Data touched**: `workout_activities`, `workout_logs`.
- **Edge cases**: unknown weight uses the 70 kg figure; rounding to 0.1.
- **Tests**: `app/goal_kcal_test.go`.
- **Issues**: no tests for `WorkoutKcal` itself.

### F-DOM-18 Water tracking target
- **Description**: per-user ml target (default 2000) used by the dashboard widget, stats and reminders.
- **Code**: `domain.User.WaterTargetML`, `app/plan_handlers.go`, `notify`; R-39.
- **Data touched**: `users.water_target_ml`, `water_logs`.
- **Edge cases**: `<= 0` -> 2000; stats divide weekly total by 7.
- **Tests**: part of notify tests.
- **Issues**: constant duplicated.

### F-DOM-19 Recipe import from URL
- **Description**: user pastes a recipe page URL; name, description, servings and ingredient lines are prefilled from JSON-LD.
- **Code**: `recipeimport`; R-33, R-24.
- **Data touched**: none until the user saves.
- **Edge cases**: HTML-escaped JSON retried; `@graph`; first recipe only.
- **Tests**: 7 in `recipeimport_test.go`.
- **Issues**: see F-DOM-09; ingredients are not matched to the catalog.

### F-DOM-20 Recipe photos
- **Description**: upload JPEG/PNG, stored re-encoded (max 1200 px, 160 px square thumbnail), metadata stripped.
- **Code**: `photo/photo.go`; R-34; handlers `app/recipe_photo_handlers.go`.
- **Data touched**: `recipe_photos` (blobs; DB audit).
- **Edge cases**: pixel cap 16 Mpx, format whitelist, memory serialisation, transparency over white.
- **Tests**: 6 in `photo_test.go`, `app/recipe_photo_test.go`.
- **Issues**: EXIF orientation not applied (guess).

### F-DOM-21 Update notification for the owner
- **Description**: owner sees a banner if a newer release is published.
- **Code**: `updates/updates.go`, `app/updates_handlers.go`; R-35.
- **Data touched**: instance setting `update_check`.
- **Edge cases**: dev builds never check; prerelease ordering.
- **Tests**: 5 in `updates_test.go`, `app/updates_test.go`.
- **Issues**: failed check hides earlier success; result not persisted.

### F-DOM-22 Password-recovery mail
- **Description**: SMTP sender used by the recovery flow (optional feature, off without SMTP config).
- **Code**: `mailer/mailer.go`; R-36; flow in `app/recovery_handlers.go`.
- **Data touched**: none in package.
- **Edge cases**: header injection refused; STARTTLS mandatory when asked.
- **Tests**: 4 in `mailer_test.go`; `app/recovery_test.go`.
- **Issues**: no retry/queue; one connection per mail.

### F-DOM-23 Public demo mode
- **Description**: separate build/flag where visitors get a throwaway seeded account (single user, coach, or client view), purged when idle.
- **Code**: `demo/*`, `cmd/nutreek/demo_on.go`; R-37.
- **Data touched**: `demo_meta`, `demo_groups`, `demo_members`, users, plans, ingredients, sessions.
- **Edge cases**: refuses a database with real users; shared ingredients kept; nightly full purge.
- **Tests**: `demo_test.go`, `seed_test.go`, `purge_test.go`, `app/demo_*_test.go`.
- **Issues**: seed content is large and bilingual; random names unseeded.

### F-DOM-24 Ingredient catalog normalisation and OFF alignment
- **Description**: names/brands from OFF are normalised on import; `off_aligned` flag tells whether an ingredient may be refreshed from OFF.
- **Code**: `db/ingredient_normalize.go`, `db/ingredients.go`; R-32.
- **Data touched**: `ingredients`.
- **Edge cases**: ALL-CAPS names lowercased only if >= 4 letters and none lowercase; trailing punctuation stripped; 200 runes.
- **Tests**: `db/ingredient_normalize_test.go`, `db/ingredients_used_test.go: TestOFFAlignedFlag`.
- **Issues**: logic lives in the DB package.

## 6. Unverified or unclear points

1. **Tests not run for DB/app**: only the 13 scope packages were run (all pass). `internal/service` and `internal/domain` have no tests; R-07, R-13, R-22 (effective plan), R-20 (gating truth table) are only covered indirectly via app tests, if at all.
2. **TDEE week delta**: `Estimate` divides by 7 days but the weight span (Monday to Sunday interpolation) is 6 days; this is my arithmetic reading, no document confirms intent. Also the doc comment says "exponential" while weights are linear.
3. **Two TDEE multiplier tables and defaults** (`profile.ActivityFactor` default 1.4, `service.activityMultipliers` default 1.2): which is canonical is a product decision.
4. **Shopping vs. macros inconsistency** for customized recipe items (shopping and household `Needs` use base recipe rows; macros use customizations). Unclear if intended. Also cheats: meals with cheats contribute nothing to the shopping list, including the cheat food.
5. **Shopping `Generate` side effects**: creates empty plan rows, rewrites plan rows on auto merge, regenerates and discards the "some" precheck reductions. Which of these are intended must be decided before specifying contracts.
6. **No weight smoothing**: the task asked for "trends"; the code only has the first-vs-last delta text (R-09) and the TDEE interpolation. No moving average exists (searched).
7. **Float semantics**: everything is IEEE double without rounding; tests tolerances were not enumerated. A port with exact decimals changes results at the last digits; `RoundTo`, `math.Round` (half away from zero) and `Ratio == 1` float equality must be reproduced explicitly.
8. **PRNG reproducibility**: the generator uses Go `math/rand` seeded with `weekStart.Unix()`; exact reproduction of existing generated weeks needs the same algorithm; whether any user-visible behaviour depends on that is unverified (plans are stored, so likely not).
9. **Fail-open gating** (R-20): DB errors allow access; intentional? Not documented in `docs/premium-features.md` (read: no mention).
10. **Atomicity not verified** (DB audit): `CreateMeals` + `SetSourcePlan`; max 6 household people check-then-insert; `LogWeight` returned id on upsert-update.
11. **`FindByBarcode` does not normalise** the barcode (callers must call `NormalizeBarcode`); caller behaviour is in `internal/app` (other audit).
12. **OFF details summarised from reading, constants verified, behaviour for CSV edge cases only through tests I did not step through**: e.g. exact column list, `scanner` behaviour on over-long lines (4 MiB cap).
13. **R-25..R-27 text** (store plugins) was written from `stores.go/estimate.go/secret.go`; `builtin.go` internals (the in-process stores' catalogues) were only skimmed.
14. **`updates` settings access**: which interface reads/writes the `update_check` setting was not re-read in this final pass; the rule text relies on the earlier read.
15. **Repository naming**: the module path is `github.com/amon2126/nutreek` but the code hard-codes `github.com/easly1989/nutreek` in the update URL, the web-push subscriber and the recipe importer User-Agent, and `amon2126/nutreek` in the OFF User-Agent. Likely a rename; a rewrite should centralise these.
16. **Docs not fully read**: `CONTEXT.md`, `docs/ARCHITECTURE.md` (first 200 lines only), `docs/notifications.md`; `docs/adr/` does not exist. Rules were verified in code, not copied from docs.
17. **Time zones**: weights are dated by plain calendar day (UTC midnight when parsed), plans by Monday date strings, notifications by the user's IANA zone; the planner seed and TDEE interpolation depend on the zone of the `weekStart` value. A single time model is needed in the port.
18. **Security-relevant business rules** worth special contracts: SSRF guards (R-24, DNS rebinding in recipe import), mailer header injection (R-36), plugin token sealing (R-27, no KDF), demo database guard (R-37).
