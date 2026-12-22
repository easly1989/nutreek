# Spec: macros, water, workouts (05 s3.1; R-01, R-02, R-11, R-38, R-39)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`. IEEE doubles, no fused multiply-add, no intermediate rounding.

## R-01 Aggregation (`internal/macros/macros.go`)

| Function | Rule | Line |
|---|---|---|
| Add | field by field | :18-25 |
| Scale | each field `* f` | :28-35 |
| From ingredient | `q <= 0` -> zero; else `factor = q/100.0`, then `per100 * factor` (**not** `per100*q/100`) | :62-73 |
| Recipe total | left fold from zero, rows in order, each through R-02 | :151-157 |
| Per serving | `servings <= 0` -> zero; else `total * (1.0/float64(servings))` (**not** `total/servings`) | :94-99 |
| Meal | left fold over items | :181-187 |
| Meal as eaten | if the meal has cheats: only the cheats; else the items | :192-197 |
| Day, week | left folds; a week is the fold of **day totals** | :201-216 |

**Meal item** (`:111-132`), first match wins:

1. `owner_skip` -> zero.
2. Ingredient -> from ingredient with `Grams(quantity, unit)`.
3. Recipe with customizations -> fold of the customizations' **absolute** grams. Not scaled by servings, not by the item quantity; a piece unit does not exist here; rows without an ingredient are skipped.
4. Recipe -> per serving `* quantity` (quantity = servings).
5. Neither -> zero.

**Nutrition-plan variation** (`:165-178`): ingredient rows as above; recipe rows from a map of per-serving macros given by the caller; a recipe missing from the map counts zero.

Properties: a negative quantity gives zero; negative per-100 values pass through; NaN quantity is not `<= 0`, so it spreads. Real distributivity does not hold in floats: assert with an epsilon, or replay the exact order.

**Energy shares** (`:50-57`): `p*4, c*4, f*9`; `tot = p + c + f`; `tot <= 0` -> zeros; each `x/tot*100` in that order.

## R-02 Pieces (`macros.go:137-147`)

`Grams(q, unit, ing)`: unit is `pz` **and** the piece weight is > 0 -> `q * weight`; else `q` unchanged. So a row in pieces whose ingredient has no weight counts as `q` grams. Quirk, replicate.

- Cheat items carry no unit (`meal_cheat_items` has no such column): grams or ml for an ingredient, servings for a recipe.
- When an ingredient loses its piece weight, rows in pieces are converted to grams first (R-32, integrations.md).

## R-39 Water (`app/water_handlers.go`, `db/water*.go`)

| Path | Rule |
|---|---|
| Web log | integer, `1..3000` ml, else 400 (`:24`) |
| API log | integer > 0, no maximum |
| Date | ISO; empty = today (server zone); invalid -> 400 |
| Undo | deletes the day's last entry; nothing to delete is not an error, and a DB error is ignored too (`:43`) |
| Target | profile value if > 0, else 2000 (`app/plan_handlers.go:332-337`) |

## R-11 Recipe nutrition and portions

- Per serving = R-01 recipe total, then "per serving"; `n` planned servings = per serving `* n`; fractions allowed.
- Servings: whole number > 0, no maximum (`app/recipes_handlers.go:333`). `<= 0` would give zero macros, never a division by zero.
- Row and item quantity: `0 < q <= 100000`, comma or dot (`app/validation.go:18-25`).
- The shopping list uses the base rows and ignores customizations (R-14, DV-12), so eaten and bought amounts differ on purpose.

## R-38 Workouts and goal raise (`internal/domain/workout.go:23-28`, `db/workout.go`, `app/workout_handlers.go`)

**kcal**: `if weight > 0 { perHour *= weight/70 }`; result `math.Round(perHour/60*float64(minutes)*10)/10`, half away from zero, one decimal. The parenthesised `weight/70` is computed first. Weight is the profile weight at that moment (0 when unknown).

| Rule | Value |
|---|---|
| Minutes | integer 1..720 (web, `:44`); API: > 0 only, more than 720 -> 500 from the DB check |
| Time | empty or `HH:MM`, stored normalised (`9:05` -> `09:05`) |
| Date | ISO, no bounds |
| Activity | built-in, or the user's own; another user's -> "select an activity" |
| Own activity | name 1..60 characters; kcal per hour 1..2000, comma or dot; duplicate name -> flash (`:242-251`). NaN passes the comparisons, then breaks the NOT NULL column (run) -> 500 |
| Edit | kcal computed again with today's weight (`db/workout.go:225`) |
| Copy yesterday | copies the **stored** kcal, note and time (`db/workout.go:243-254`); pressing twice duplicates |
| Sum of a range | SQL `SUM`, both ends included |

Validation failures are a flash and a redirect to the week, never a 4xx.

**Goal raised by workouts** (`app/plan_handlers.go:319-328`): only if the user turned it on, has a kcal target and the day's workout kcal are > 0: `target + workout_kcal`. Protein, carbs and fat targets do not move. The raised target feeds the bars (R-08b) only; adherence and shopping ignore it.

### Defect: deleting a workout loses the week (run)

`handleWorkoutLogDelete` reads `logged_at` as text and parses it as `2006-01-02` (`app/workout_handlers.go:87-97`). The driver returns `2026-11-04T00:00:00Z`; the parse fails, the error is ignored and the date is year 1.

- Plain form: 303 to `/?start=0001-01-01&day=0001-01-01`.
- HTMX: 200 with the wrong day's card, and an empty plan row for week `0001-01-01` is created.
- The workout itself **is** deleted.

`ListWorkoutLogs` has the same parse (`db/workout.go:142`), and `GET /settings/export` writes its result: **every exported workout has `"LoggedAt":"0001-01-01T00:00:00Z"`**, so its date is lost (`app/settings_handlers.go:209,232`; run). `GetWorkoutLog` cuts the text to 10 characters and is right (`:215-218`). No DV id exists: see Open points.

## Open points

1. Owner: fix the redirect after deleting a workout in the port (recommended: go to the workout's own week) and give it a DV id; the same DV should give the export the real workout date. OQ-28 says replicate defects, but this one writes a junk row.
