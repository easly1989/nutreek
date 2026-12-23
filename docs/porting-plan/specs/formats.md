# Spec: number, date and plural formats (OQ-45)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`, `fmt.go` = `internal/web/format.go`, `off/` = `internal/off/`, `T/` = `internal/web/templates/`. The page language is `it` or `en`.

## 1. Server formatters

| Name | Rule | Line |
|---|---|---|
| Separators | `en`: thousands `,` decimal `.`; every other language: `.` and `,` | fmt.go:31-36 |
| `num` | round half **away from zero** to an integer; thousands always grouped; `-` for negatives; no negative zero | :90-102 |
| `dec n` | at most n decimals: the exact binary value rounded to n digits (a tie that is exact in binary goes to the **even** digit); trailing zeros and a bare separator removed; **no grouping**; can print `-0` | :106-113 |
| `delta n` | `|v| < 0.5/10^n` -> `±0`; else `+` or U+2212, then `dec n` of the absolute value | :122-130 |
| `deltaTone` | same zero test -> even; else good or bad | :134-142 |
| `money` | cents; whole part grouped, two decimals; it `1,09 €`, en `€1.09`; `$`, `£` alike; other currency: it `1,09 CHF`, en `CHF 1.09`; sign first | :171-188 |
| `liters` | `dec 2` of ml/1000, then ` l` | `internal/web/render.go:165-167` |
| `ringDash` | percent held to 0..100; `%.1f %.1f` of `pct/100*c` and `c = 2π·44`; always a dot (SVG) | `internal/web/render.go:169-174` |

Run on the oracle (Italian):

| Value | `dec 1` | `dec 2` | `num` |
|---|---|---|---|
| 0.125 | `0,1` | `0,12` | `0` |
| 0.25 | `0,2` | `0,25` | `0` |
| 0.375 | `0,4` | `0,38` | `0` |
| 0.05 | `0,1` | `0,05` | `0` |
| 1.005 | `1` | `1` | `1` |
| 2.5 | `2,5` | `2,5` | `3` |
| 1234.5 | `1234,5` | `1234,5` | `1.235` |
| 1234567.891 | `1234567,9` | `1234567,89` | `1.234.568` |
| -0.04 | `-0` | `-0,04` | `0` |

So two rounding rules live side by side: `num` 2.5 -> 3, but `%.0f` 2.5 -> 2. The port needs both, plus a correct shortest decimal (section 3).

## 2. Call sites in templates

`xN` = N calls on that line. printf writes a dot in every language and rounds like `dec`.

| Template | Calls: lines |
|---|---|
| `T/layouts/base.html` | dec 1: 212 x6 |
| `T/pages/household.html` | dec 2: 37; num: 26, 37; printf `%.0f`: 46 |
| `T/pages/onboarding.html` | num: 84; printf `%.0f`: 77; printf `%.1f`: 77 |
| `T/pages/piano_nutrizionale.html` | dec 1: 218 x2; num: 189, 219 |
| `T/pages/profile.html` | dec 1: 139; num: 143, 147 |
| `T/pages/recipe_edit.html` | dec 2: 60, 69, 83; num: 58, 60, 82, 83, 86, 199, 206 x2, 207 x2, 208 x2, 210; printf `%.1f`: 201, 202, 203 |
| `T/pages/recipes_list.html` | num: 155, 157, 158, 159 |
| `T/pages/shopping_list.html` | dec 1: 154, 220; dec 2: 275, 281, 340; money: 373, 491; num: 154, 220 |
| `T/pages/stats.html` | num: 40, 42, 43, 48 x2, 52, 141, 142, 143, 144; printf `%.0f`: 50, 102, 103, 150 |
| `T/pages/weight.html` | dec 1: 22, 45 |
| `T/partials/add_chooser.html` | num: 71 |
| `T/partials/day_card.html` | dec 1: 363, 400; dec 2: 409, 410; num: 19, 25 x2, 29, 34, 37, 56, 57 x3, 69 x2, 86, 111, 137, 138, 149 x2, 187, 198, 199 x3, 208, 241, 242, 243, 249, 250, 251, 332 x3, 339, 348, 352, 356, 363 x2, 366, 400, 411, 418 x4, 419; printf `%+.0f`: 81; printf `%.0f`: 81, 152; ringDash: 28 |
| `T/partials/day_pill.html` | num: 24; printf `%.0f`: 26 |
| `T/partials/household.html` | dec 2: 24, 41, 44 x2 |
| `T/partials/ingredient_results.html` | dec 1: 62, 63, 64, 70, 71, 72; num: 68 |
| `T/partials/meal_item_customize_form.html` | printf `%.1f`: 33 |
| `T/partials/picker_results.html` | dec 1: 107 x3; dec 2: 140; money: 182; num: 101, 148 x2, 151, 170 x2, 171 |
| `T/partials/recipe_picker_results.html` | num: 22 |
| `T/partials/replace.html` | dec 2: 9; delta 0: 68; delta 1: 69, 70, 71; num: 19, 74 |
| `T/partials/water_widget.html` | liters: 8 x2 |

printf calls whose text the user sees or sends back:

| Site | Format | Effect |
|---|---|---|
| `T/partials/day_card.html:81` | `%+.0f`, `%.0f` | adherence; "-0" possible; not grouped |
| `T/pages/household.html:46` | `%.0f` in a number field | saving again stores a whole number |
| `T/partials/meal_item_customize_form.html:33` | `%.1f` in a number field | saving again rounds to one decimal |
| `T/pages/stats.html:50` | `%.0f` in a hidden field | the measured TDEE sent back is already rounded |
| `T/pages/onboarding.html:77` | `%.0f`, `%.1f` | data for the page script |
| `T/pages/stats.html:102,103,150`, `T/partials/day_pill.html:26`, `T/partials/day_card.html:152`, `T/pages/recipe_edit.html:201-203` | `%.0f`, `%.1f` | percentages and widths |

## 3. Call sites in Go code

| Site | Format | Where it goes |
|---|---|---|
| `app/stats_view.go:160-207` | `num`, `dec 1` | statistics tiles |
| `app/stats_view.go:106,149`, `app/weight_handlers.go:77` | short date | chart labels |
| `app/ingredients_handlers.go:1293-1317` | shortest decimal, **dot** | ingredient form, all numbers |
| `app/ingredients_handlers.go:201`, `app/shopping_view.go:104` | shortest, dot | store package size, shown to the user |
| `app/shopping_manual.go:58` | shortest, dot | quantity field |
| `db/shopping.go:869` | shortest, dot | **stored** text of a manual item, `1.5 pz` |
| `app/profile_handlers.go:94-99` | integer or one decimal, dot | profile form |
| `app/export_handlers.go:100-105` | quantity `round(q*100)/100` shortest; macros `%.1f` | CSV |
| `app/api_handlers.go:129-131` | `int(f*100+0.5)/100` | API numbers |
| `db/recipes.go:521` | `%d:%.3f%s` | key for finding equal recipes |
| `off/bootstrap.go:180`, `off/dump.go:430` | `%g` shortest; `%.1f` | internal, log |

"Shortest" = the fewest digits that read back to the same double, never an exponent (`'f', -1`).

## 4. Reading numbers

| Reader | Comma | NaN, Inf | Range |
|---|---|---|---|
| `parseNonNegFloat` (`app/ingredients_handlers.go:1540-1556`): ingredients, cheats, variations, household, meal and recipe quantities | yes | refused | >= 0; `parseItemQuantity` adds `> 0` and `<= 100000` |
| Optional micronutrients (`:1528-1537`) | yes | a bad value reads as **missing**, no error | |
| Shopping quantity (`app/shopping_handlers.go:426-436`) | yes | refused | empty = 0; `0 < q <= 100000` |
| Manual item text (`app/shopping_view.go:371-379`) | yes | `Inf` accepted | > 0 |
| Profile weight, height (`app/profile_handlers.go:291-304`) | yes | NaN accepted | 20..300, 100..250 |
| Profile targets (`app/profile_handlers.go:306-319`) | yes | **both**; protein NaN only (`> 400` is refused) | >= 0; with a kcal target the cross checks stop an `Inf` fat, and an `Inf` carbs when all three macros are given |
| Onboarding, all of these (`app/onboarding_handlers.go:134-135,169-172`) | yes | **both** | > 0 or >= 0, no maximum |
| Weight (`app/weight_handlers.go:114`) | yes | NaN accepted | `0 < w < 500` |
| Workout activity (`app/workout_handlers.go:241`) | yes | NaN accepted | 1..2000 |
| Nutrition plan item (`app/nutritionist_handlers.go:459-465`) | yes | **both** pass the form; Inf stored, NaN -> 500 (insert run) | > 0 |
| CSV import (`app/export_handlers.go:197`) | yes | **both** pass the check; Inf stored, NaN fails the insert and the row is skipped silently (insert run) | > 0, no maximum |
| Accept TDEE (`app/tdee_handlers.go:16`) | **no** | NaN accepted | 500..8000 |

- "Comma yes" = every comma becomes a dot, so `1,234.5` is refused and `1.234` is 1.234, never 1234.
- Go's `ParseFloat` also reads `1e3`, `0x1p4`, `+5`, `.5`, `5.`, `inf` / `infinity` / `nan` in any case, and an underscore between digits (`1_000`; run). The new app refuses hexadecimal numbers and underscores (DV-22).
- Number fields that make the browser refuse a comma: `T/pages/household.html:46,71`, `T/partials/add_chooser.html:79,92`, `T/partials/meal_item_customize_form.html:32`. All other quantities are text fields.

## 5. CSV

Export: comma-separated, dot decimals, Italian headers and day names without accents in both languages; the time column only when the user turned it on.
Import (`app/export_handlers.go:109-253`): only rows of type `ingrediente`; exact name, ignoring case, among the first 5 results; unit other than `pz` or `ml` = `g`; the meal must exist.

## 6. Dates and times

| Use | Form |
|---|---|
| Addresses, forms, database days, API | `2006-01-02` |
| Database days read back | may come as `2026-11-04T00:00:00Z`: cut at `T`. One place forgets it (macros.md, R-38) |
| `CURRENT_TIMESTAMP` columns | `2006-01-02 15:04:05`, UTC |
| `subscriptions.expires_at` | Go's own text, `2026-12-31 23:59:59 +0000 UTC` (run). The port must read both forms |
| User export, OFF status | RFC 3339 |
| Export file name | `20060102`, server zone; backups `20060102-150405`, UTC |
| Times of day | `15:04` |
| Week label of the TDEE data | `02/01` (day/month), both languages |

Shown texts (`fmt.go:55-166`; templates in `internal/i18n/locales/<lang>/format.json`):

| Text | it | en |
|---|---|---|
| Week, one month | `12–18 ottobre` | `October 12–18` |
| Week, two months | `29 settembre – 5 ottobre` | `September 29 – October 5` |
| Week, two years | `29 dicembre 2025 – 4 gennaio 2026` | `December 29, 2025 – January 4, 2026` |
| Short date | `12 ott` | `Oct 12` |
| Day | `Lunedì`, `Lun`, `L` | `Monday`, `Mon`, `M` |

- Dash is U+2013; without spaces inside a month, with spaces otherwise. The year shows only when the two ends differ.
- Short forms are the first 3 (day, month) or 1 (day) **characters**, not bytes.
- Months are lower case in Italian, week days upper case. Weeks start on Monday. Unknown day -> `?`.

## 7. Plurals (`internal/i18n/i18n.go:117-146`)

1. Only an argument named `Count` of type int or int64 chooses a form.
2. 32 keys have forms, the same in both catalogs, always `one` and `other`.
3. The form uses the **absolute** value: 1 and -1 -> `one`; 0 and the rest -> `other`.
4. Italian also has a `many` class (exact millions). No key defines it; the library falls back to `other` in the same language (run: `1000000 porzioni`).
5. A key without forms ignores the count (run).
6. The number inside the text is a plain integer: not grouped (`1000000`), unless the caller passes text made by `num`.

Keys: `admin.overview.coaches`, `coach.plans.client_count`, `demo.{band, entry.lifetime, limit.ingredients, limit.recipes, notice.lifetime}`, `ingredients.results.count`, `picker.servings`, `plan.variants`, `recipes.{delete.used, edit.usage, flash.bulk_deleted, flash.bulk_removed, flash.deleted_used, list.mine, list.others, servings}`, `shopping.{copy_n, print_items, suggest_uses}`, `stats.{tile.days_clean, trend.days, trend.weeks, weight.count}`, `templates.edit.meals`, `updates.ago.{days, hours, minutes}`, `week.{copy_desc, flash.imported, summary}`.

Texts that read wrong today and stay for parity: `it/shopping.json:39` (`one` = "voci"), `it/recipes.json:148` ("Rimosse 1 voce").

**Language**: user's choice, else `Accept-Language`, English when nothing matches; Italian only where no request exists (jobs). A key missing in one language shows the English text; missing in both, the key.

## 8. Browser scripts

These files are kept as they are; the server must agree with them.

| Site | Rule |
|---|---|
| `charts.js:24`, `profile.js:61`, `off_sync.js:24` | `toLocaleString`, grouping forced |
| `picker.js:26-27` | pieces to 0.01, grams to 1, no grouping, smallest 0.01 or 1 |
| `picker.js:36,44`, `workout_form.js:33`, `shop_queue.js:544`, `onboarding.html:205` | grouping left to the browser: Italian does **not** group 4 digits (`1234`), the server does (`1.234`) |
| `workout_form.js:32` | preview in whole kcal; the server keeps one decimal |
| `off_sync.js:32-33` | date and time in the browser's zone |
| `picker.js:14`, `profile.js:40`, `onboarding.html:200` | only the **first** comma becomes a dot |

`Math.round` sends halves up (`-2.5` -> `-2`), Go away from zero (`-3`): they differ only on negatives.

## Open points

1. Decided: DV-15 (`NaN` and `Inf` typed in a form, section 4, are refused).
2. The four-digit grouping of `toLocaleString` comes from the locale data of browsers; read, not run.
