# Spec: household (05 s3.5; R-18, R-19)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`, `hh` = `internal/household/household.go`.

## R-18 Scaling

1. **Ratio** (`hh:25-30`): `person / base`; either `<= 0` -> 1. `base` = the owner's `target_kcal`, 0 when not set.
2. **Step** (`hh:33-41`): recipe 0.25 servings; pieces 0.5; else 5 (g or ml).
3. **RoundTo(q, step)** (`hh:45-50`): `q <= 0` or `step <= 0` -> 0; else `max(round(q/step), 1) * step`, half away from zero.
4. **Automatic quantity** (`hh:81-88`): `ratio == 1` exactly -> the owner's quantity, not rounded; else `min(RoundTo(q * ratio, step), q * max(ratio, 1))`.
5. **Quantity** (`hh:63-71`): meal skipped -> 0; set by hand (0 included) -> that; else automatic.
6. **Factor** (`hh:92-97`): `quantity / owner quantity`, 0 when the owner's is `<= 0`.
7. **Item macros** (`hh:100-103`): the row's macros with `owner_skip` ignored, times the factor.
8. **Meal macros** (`hh:108-120`): reminder or skipped -> 0; with cheats -> `ForMeal(cheats)` times the **ratio**; else the sum of items.
9. **Needs for the shopping list** (`hh:134-155`): as R-14 with the person's quantities: reminders, meals with cheats and quantities `<= 0` skipped; `scale = q / float64(servings)`; base recipe rows, not variations. A row the owner skips still counts for the others.

| Owner | Ratio | Unit | Result |
|---|---|---|---|
| 100 | 0.72 | g | 70 |
| 3 | 0.5 | g | `min(5, 3)` = 3 |
| 3 | 2 | g | `min(5, 6)` = 5 |
| 1 | 1.2 | pz | `min(1, 1.2)` = 1 |
| 1 | 0.3 | recipe | 0.25 |

(Computed from the rule, not run.)

**Day bars** (`app/household_view.go:26-37,71-79`): percent = `int(kcal * 100 / target)`, truncated, at most 100, no lower limit; over goal when `kcal > target * 1.05`. The owner's bar uses the profile goal, without the workout raise of R-38.

## R-19 People and changes (`db/household.go`, `app/household_handlers.go`)

| Rule | Value |
|---|---|
| Name | trimmed, 1-60 characters (`:65-69`) |
| Goal | 500-6000 kcal, inclusive; an unreadable number reads as 0 and is refused |
| People | at most 6 besides the owner, counted before the insert, not in a transaction |
| Order | `sort_order` = number of people when added, then id; after a deletion two people can share it |
| Not the user's | not found, 404 |
| Invalid | flash, 303 |

- **Delete** removes the person, their changes (cascade) and their shares on the lists, in one transaction (`:105-121`).
- **Set a quantity** (`:218-229`): 0 to 100000; person and row must belong to the user; upsert. The form also stops at the limit of a row quantity.
- Typed value equal to `RoundTo(auto, 0.01)` -> stored as automatic, i.e. the hand-set row is deleted (`app/household_handlers.go:259-260`).
- **Dialog save** (`:299-407`): all numbers are read first; one bad -> nothing saved. Then the owner's quantity, then the people's, each its own statement.
  - Owner's number changed when `|new - old| >= 0.005` or the unit changed.
  - 0 sets `owner_skip` and keeps the base. "Does not eat it" (`skip_owner=1`) with a **changed** number saves the number first, then the skip (`:352-364`): the base moves and the others scale from it. With the same or an empty number only the skip is set.
  - Switch off and an unchanged number on a skipped row: the owner eats it again (`:369-370`). An empty number leaves the skip as it is.
  - The row is read again after the owner's change, so the "equal to the automatic quantity" test for the others uses the **new** base (`:376-401`).
  - A change of unit drops all hand-set quantities; from the same form only "does not eat it" is kept.
  - A recipe with variations has no owner quantity to set.
  - The row is looked for only in the week of `start`, default the current one (`householdItem`, `:145-176`). A row of another week -> 404, and the plan row of the week looked at is created if missing.
  - A meal with cheats has no people columns: only the owner's part is saved, the others' fields are ignored.
- Hand-set quantities are deleted when the row changes unit (`db/weekly_plans.go:764-768`) or ingredient (`db/replace.go:85-88`), and kept when only the number changes.
- "Copy previous week" copies hand-set quantities and skipped meals; cheats are not copied (`db/weekly_plans.go:446-462`).

## Open points

None that need the owner. The limit of 6 can be passed by two requests at the same instant; the rewrite should count inside the transaction (same visible rule).
