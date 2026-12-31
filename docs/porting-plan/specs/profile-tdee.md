# Spec: profile, measured TDEE, weight, statistics (05 s3.2; R-05..R-10, R-08b)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`. All numbers are IEEE doubles; keep the written order of operations.

## R-05 Body indices (`internal/profile/profile.go`)

| Function | Exact expression | Line |
|---|---|---|
| BMI | `hm = h/100.0; w/(hm*hm)` | :13-16 |
| BMI category | `< 18.5` underweight, `< 25` normal, `< 30` overweight, else obese (NaN -> obese) | :20-31 |
| BMR | `base = 10*w + 6.25*h - 5*float64(age)`; `M`: `base + 5`; **anything else**: `base - 161` | :35-41 |
| Age | current **local** year - birth year (no month) | :44-46 |
| Factor | sedentary 1.2, light 1.375, moderate 1.55, active 1.725, athlete 1.9, unknown or empty **1.4** (the new app: 1.2, DV-56) | :49-64 |
| TDEE | `bmr * factor` | :67-69 |
| Protein weight | below | :75-85 |
| Can compute | all four present, w, h, year > 0, sex `M`/`F`, `5 <= age <= 130` | :89-101 |

**Protein weight**: `h <= 0`, sex not `M`/`F`, or `BMI < 30` -> `w`. Else `ibw = 50` (`F`: 45.5); `ibw += 0.91*max(0, h-152.4)`; result `ibw + 0.25*(w-ibw)`. The same rule exists in `profile.js` and must stay equal.

Go has two factor tables: the profile page and onboarding use the default **1.4**; the measured-TDEE report uses **1.2** (`internal/service/tdee_service.go:14-20,104`). The profile page shows a TDEE only when an activity level is saved (`app/profile_handlers.go:113-116`), so 1.4 is visible only in onboarding and in the JS preview. The new app has one default, 1.2 (DV-56); `profile.js` too.

BMI and BMR are stored at save time and not refreshed when the year changes. The new app works them out when it reads them, and still stores them for Go (DV-60).

### Profile form (`app/profile_handlers.go:126-287`)

Every failure: 422, page again with the typed text, first failure wins, in this order:

| # | Field | Rule (empty = NULL unless said) |
|---|---|---|
| 1 | weight | > 0, 20..300 |
| 2 | height | > 0, 100..250 |
| 3 | birth year | integer, 1900..current year - 5 |
| 4 | sex | ``, `M`, `F` |
| 5 | activity | `` or one of the five codes |
| 6-9 | target kcal, protein, carbs, fat | >= 0 |
| 10 | water target | integer 250..10000; empty **keeps** the stored value |
| 11 | only if kcal target > 0 | kcal < 800; then `protein*4 > kcal`; then `fat*9 > kcal`; then, with all three present, `protein*4 + carbs*4 + fat*9 > kcal*1.10` |
| 12 | protein | > 400 |

- Float parsing (`:291-320`): all commas become dots, then Go `ParseFloat`: exponents and hexadecimal floats are accepted. `NaN` and `Inf` pass every comparison that does not catch them. Run: NaN weight and kcal -> 303, stored as NULL; `Inf` carbs without a kcal target -> stored as +Inf. DV-15 refuses them at input.
- After the checks BMI and BMR are recomputed, or set to NULL when data is missing.
- The form is refilled by `formatOptFloat` (`:94-99`): integer, or one decimal with a **dot**. Re-saving an untouched form rounds a stored 72.35 to one decimal. Defect: the new app shows the number in full, with a comma in Italian (DV-61).

### Onboarding (`app/onboarding_handlers.go`)

- GET: an onboarded user without `restart=true` -> 303 `/`. `step` outside 1..5 -> 1.
- POST always answers 303 to the next step; every error is ignored.
- Steps 1 and 2 have **no range checks**. A field that does not parse becomes NULL and **overwrites** the stored value, unless all fields of the step are empty, in which case nothing is written (`:140,174`).
- The new app has the limits of the profile form there, and a wrong field keeps the stored value (DV-194, DV-195).
- Step 3 creates a template if the name is 1..200 characters. Step 4 applies a template only if the current week has no meals (creates the plan row either way). Step 5 marks onboarding done.

### Accept the measured TDEE (`app/tdee_handlers.go:11-31`)

`POST`, feature `tdee_adaptive`. Value from a hidden field: `ParseFloat` with a dot only; `< 500` or `> 8000` -> 400. Stored as `math.Round(v)`. The server does not check that the value is the one it proposed. NaN passes the comparisons (read, not run).

## R-08b Macro bars of a day (`profile.go:131-178`)

1. All four targets NULL, or all 0 -> no bars.
2. Per macro: target `<= 0` -> label and actual only. Else `raw = (actual/target)*100`, `pct = min(raw, 100)`, `overflow = raw > 100` (strict).
3. `any_exceeds` = OR of the four.

The kcal target may be raised by workouts first (R-38, macros.md).

## R-06 Estimate from weight and intake (`internal/tdee/estimator.go`)

**One week** (`:31-41`): 0 if average, start or end is exactly 0. Else `((avg*7) - (end-start)*7700) / 7`.

**History** (`:46-71`), weeks oldest first:
1. Keep estimates with `500 < t < 8000` (strict).
2. None -> (0, 0).
3. `sum += v*(i+1)`, `total += (i+1)` over the **kept** weeks; result `sum/total`. Weights are linear; the comment "exponential" is wrong.
4. Confidence = `25*n`, 100 from 4 weeks.

**Weight at a date** (`:77-118`):
1. No logs -> 0.
2. First log, in input order, on the same calendar day (each value read in its own zone) -> its weight.
3. Nearest before (strictly `Before`) and nearest not before; ties keep the first in input order.
4. Only one side -> that weight (flat).
5. Both: `span` and `elapsed` in hours; `span == 0` -> before; `before + (elapsed/span)*(after-before)`.

The new app uses these weights for a week only with a weigh-in on its Monday or at most 7 days before, and one on the Monday after or at most 7 days later (DV-53).

Log dates are UTC midnights and the week start is a **local** midnight, so with a zone offset the fraction moves by offset/span and a daylight-saving change moves it too. Replicate with the same zone in tests.

## R-07 Report (`internal/service/tdee_service.go:39-119`)

1. `n <= 0` -> 12. `from = week_start - 7*(n-1)` days.
2. Logs from `from - 7` days to `week_start + 6` (new app: to `week_start + 7`, for DV-53; the page still shows them up to `+ 6`).
3. For each week, oldest first: get **or create** the plan (the new app creates none, DV-09), load it. An error skips the week silently.
4. `days` = days with at least one meal that is not a reminder. An empty meal counts.
5. Skip the week if `days == 0` or the week's kcal is exactly 0.
6. `avg = kcal/days`; start weight at Monday, end weight at **Sunday**: 6 days of weight against 7 of intake. The new app takes the second weight on the Monday after (DV-54).
7. Days in the future count as eaten if planned. In the new app a week counts only from the Monday after it (DV-55).
8. `formula = BMR * factor` (default 1.2) when BMR > 0.
9. `diff = estimate - target` when both > 0. `has_enough = estimate > 0`.
10. The page offers to accept the estimate only when `diff > 100` or `diff < -100` (`internal/web/templates/pages/stats.html:46`).

## R-08 Weight log (`db/weight.go`, `app/weight_handlers.go:88-133`)

- One row per user and day: insert, or update weight and note (`db/weight.go:27-29`). The id returned on update is SQLite's last insert id and **may belong to another row**; the API returns it (`app/api_handlers.go:228`). Compare it only on insert.
- Web: date ISO, then `0 < w < 500` with comma or dot, else 422. Note without a limit. Future dates accepted. NaN passes and breaks the NOT NULL column -> 500 (run).
- API: `0 < w <= 500`; exactly 500 breaks the DB check -> 500. The new app refuses it with 400 (DV-63).
- Page: latest 365 rows; range `giorni` 30, 90 (default), 365; the chart needs 2 points.
- The profile weight and the log are separate: saving one never updates the other.

## R-09 Trend text (`app/stats_view.go:203-222`)

1. `|delta| < 0.05` -> "steady".
2. Text = `+` or U+2212, `dec(|delta|, 1)`, ` kg`.
3. `d = int(round(hours/24))`. `< 2`: only the text. `< 14`: "in d days". Else "in `int(round(d/7))` weeks" (14 -> 2, 17 -> 2, 18 -> 3).

`delta` = last - first weigh-in of the window.

## R-10 Statistics (`app/stats_handlers.go:31-169`, `app/stats_view.go:80-200`)

12 weeks ending with the current one; opening the page creates the missing plan rows; in the new app it does not (DV-09).

| Item | Rule |
|---|---|
| Logged day | has a meal that is not a reminder |
| Average day | sum of kcal of weeks with meals / sum of logged days |
| Row and macro chart | week total / logged days; chart in kcal: `*4`, `*4`, `*9` |
| Workouts, cheats per week | totals over weeks **with meals** / number of those weeks; a week with workouts but no meals is left out (new app: all the weeks from the first one with meals, workouts or cheats, DV-59) |
| Water per day | `ml/7/1000` per week; tile = mean over weeks with water (new app: the current week over the days passed, DV-58) |
| TDEE chart | `has_enough` and at least 2 weeks with estimate > 0 (no 500..8000 filter here) |
| Weight | logs from Monday of the first week to Sunday; at least 2 for the chart |
| Streak | days with planned macros up to today, in order; R-04 streak with threshold 80 |
| Week adherence | R-03 over 7 days, **future days included** (new app: up to today, DV-57) |
| Per meal name | exact, case-sensitive name; mean of the single-meal scores; future days included (new app: up to today, DV-57) |

Quirks:
- `MeasuredAt.Before(first Monday)` compares a UTC midnight with a local one (`stats_view.go:145`): with a negative UTC offset the first Monday's weigh-in is dropped.
- Meal names are sorted by score descending with an **unstable** sort (`stats_handlers.go:139`): ties may come out in any order. Tests compare ties as sets.
- Every error in the loop is swallowed: the week shows as empty.

## Open points

1. Runtime: accepting `NaN` as TDEE was read, not run.
2. Decided: DV-15 (non-finite numbers typed in a form are refused at input; formats.md, section 4).
