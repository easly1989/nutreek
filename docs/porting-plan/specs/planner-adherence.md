# Spec: adherence, replacement ranking, planner (05 s3.3; R-03, R-04, R-12, R-13)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`. Expressions are written as in Go; evaluate left to right, binary64, no FMA.

## R-03 Adherence, week average, streak (`internal/macros/adherence.go`)

**Day score** `ScoreDay(meals)` (`:27-57`):

1. `planned` = sum over meals of `ForMeal(items)`; `actual` = the same with `ForMeal(cheats)` for meals that have cheats. Each meal is summed first, then added.
2. No meal has cheats -> score **100**, both differences 0. Nothing else is compared.
3. `KcalDiffPct = (actual - planned) / planned * 100`. Planned 0: both 0 -> 0, else 100.
4. `ProteinDiffPct` the same way; not part of the score.
5. `score = max(0, 100 - |KcalDiffPct|)`.

Rows the owner skips count zero on both sides. A reminder has no items.

**Week** `ScoreWeek` (`:74-88`): plain mean of the days whose planned macros are not all exactly zero, future days included; none -> 0. A day of planned food with all values 0 is left out.

**Streak** (`:94-103`): from the last day back, count while `score >= 80` (threshold given by `app/stats_handlers.go:158`). Input: planned days of the last 12 weeks up to today; days without a plan are skipped and do not break the streak (`:90-95`).

| Case | Result |
|---|---|
| No meals | 100 for the day, not in the week mean |
| Cheats +25 % or -25 % kcal | 75 |
| Cheats >= +100 % | 0 |
| Score exactly 80 | in the streak |
| Planned 0 kcal, cheat 300 kcal | difference 100, score 0; left out of the week mean unless a planned macro is non-zero |

## R-04 Replacement ranking (`internal/macros/replace.go`, `app/replace_handlers.go`, `db/replace.go`)

**Quantity kept** (`replace.go:14-20`): `Grams(q, unit, old)`; unit `ml` if the row was in ml, else `g` (pieces become grams). When saved, the unit is adapted to the new ingredient (`storedUnit`).

**Distance** (`:36-38`): `|dKcal| + 4*|dProtein| + 4*|dCarbs| + 9*|dFat|`, `d` = candidate at the same weight minus the current row.

**Order** (`:51-74`), stable sort: same category first; smaller distance; name by **byte order** (capitals before lower case). The current ingredient is left out. Input order = the user's catalogue by `name COLLATE NOCASE`, so equal names keep that order. First 8 (`app/replace_handlers.go:24`).

- "Same category" = the category this user gave to the current ingredient; none -> nobody (`db/replace.go:128-147`).
- With a search text: the search order, no ranking and no category mark (`app/replace_handlers.go:96-127`).
- **Save**: choice `ing:<id>` or `off:<barcode>` (imported when chosen). The same ingredient -> nothing written. The row keeps its place. For a meal row, quantities the household set by hand are deleted (`db/replace.go:85-88`), a second statement outside a transaction; `owner_skip` stays.
- For a recipe row: refused when the recipe would become identical to another one of the user; a draft stops being a draft (`app/replace_handlers.go:402-432`).

| Error | Answer |
|---|---|
| Row not an ingredient row of the user | 404 |
| No or bad choice | meal: flash; recipe: 303 back |
| Ingredient gone or not visible | meal: flash; recipe: 303 back |
| Recipe of someone else | 403 |

## R-12 Generator (`internal/planner/generator.go`)

**Week** (`:56-64`): day `d` (0 = Monday) uses seed `seed + d`; days are independent.

**Day** (`:71-117`):

1. `rng = rand.New(rand.NewSource(seed))` from Go `math/rand` (version 1).
2. `slotsLeft` = slots with at least one variation. `remaining = target`.
3. For each such slot, in order:
   1. `share = remaining / float64(slotsLeft)`, each of the 4 fields.
   2. `order = rng.Perm(n)`, also when `n = 1` (it consumes a number).
   3. The first in `order` with the smallest score wins (`<` strict).
   4. `remaining -= chosen`, field by field; may go negative. `slotsLeft--`.

**Score** (`:122-141`), only for targets > 0, in this order, `d = (macro - share) / target`:
`s += 4 * d * d` for kcal, then `s += d * d` for protein, carbs, fat.

**PRNG to reproduce** (`math/rand/rand.go:110-150,178-186,229-242`, Go 1.27.5):

- `Perm(n)`: for `i = 0..n-1`: `j = Intn(i+1); m[i] = m[j]; m[j] = i`.
- `Intn(n)` -> `Int31n(n)`: power of two -> `Int31() & (n-1)`; else `max = 2^31 - 1 - (2^31 mod n)`, draw until `v <= max`, `v % n`. `Int31() = Int63() >> 32`.
- The source is Go's additive lagged Fibonacci (607, 273) with its table of 607 values and seeding `seed mod (2^31 - 1)`.

The random order matters only when two variations have the same score. Generated weeks are stored, so past weeks never depend on it (OQ-34, U-21, U-38).

A non-finite macro makes a score NaN, never the smallest; if all are NaN, the first of `order` is taken.

## R-13 Generate a week (`internal/service/planner_service.go:55-144`, `app/planner_handlers.go`)

1. Targets from the profile, missing = 0. `kcal <= 0` -> `ErrNoTarget`, nothing written.
2. Get **or create** the week's plan.
3. It has a meal that is not a reminder -> `ErrWeekNotEmpty`. Reminders do not block (`db/weekly_plans.go:99-108`).
4. Effective nutrition plan (R-22), created if missing.
5. One slot per meal type that has a variation with items, in `sort_order, id`; the same slots all 7 days. None -> `ErrNoNutritionistPool`.
6. Macros of a variation: R-01 `ForNutritionistVariation`. A recipe the user cannot open counts **0** and is still planned (`:149-170`). With a plan assigned by a coach this includes the coach's private recipes, which the nutrition plan page **does** count (premium-coach.md, R-22), so the generator chooses on lower macros than the page shows. The new app counts them (DV-48).
7. Seed = `weekStart.Unix()`.
8. Insert the meals and items in one transaction, `sort_order` 0.. per day, with the user's default time for the meal name; recipe rows always unit `g`.
9. Separate statement: record the source plan.

| Error | Written before it |
|---|---|
| `ErrNoTarget` | nothing |
| `ErrWeekNotEmpty` | maybe the plan row |
| `ErrNoNutritionistPool` | the plan row, maybe an empty nutrition plan |
| failure at step 9 | the whole week, with no source plan |

Each is a flash and a return to the week.

**Seed and time zone**: with `start` in the form the Monday is parsed as **UTC** midnight; without it, it is **local** midnight (`app/planner_handlers.go:18-23`, `app/helpers.go:48-56`), so the seed differs when the server is not in UTC. The page always sends `start`: use UTC.

Known gap: ingredients in pieces without a unit weight count their number as grams (R-02).

## Open points

1. Decided 2026-12-23 (OQ-34): reproduce the Go PRNG bit for bit (`spikes/planner-random.md`). Tie-breaking is its only effect.
