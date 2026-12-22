# Plan errata

Statements of the plan documents that the code at `3ed29a0` contradicts, or that this pass settled. Section numbers are those of the current documents. Rows 1 to 7 quote `05` as it was before its rewrite of 2026-12-22, which now follows the code; rows 1, 5 and 6 are also corrected in `10` and `14`. The other rows still stand, and for them this page wins. "Run" = checked by a scratch test against the Go code, not kept in the repository.

## Wrong or incomplete statements

| # | Where | The plan says | The code does | Evidence |
|---|---|---|---|---|
| 1 | 05 s3.7; 10 F-013 | CSRF uses a same-origin **Referer** rule | `Sec-Fetch-Site` and `Origin` are looked at first; Referer is the last fallback | auth.md, section 3 |
| 2 | 05 s3.7 | target: `X-Forwarded-Proto` is used only from a trusted proxy | the header is believed from **any** peer; the difference has no DV id (open: OQ-58) | `internal/app/middleware.go:32-37` |
| 3 | 05 s3.3; `audit/domain.md:214` | 05 sets it as a target for all three planner errors, the audit states it of the Go code for `ErrWeekNotEmpty`: no write | only `ErrNoTarget` comes before a write; the others come after plan rows may have been created; the target has no DV id (open: OQ-60) | planner-adherence.md, R-13 |
| 4 | 05 s3.4; 10 DV-16 | Go adds shopping amounts in map order, for every list | only shares of several people and merged rows go through a map; with neither, the order is fixed and the total must match bit for bit | shopping.md, R-14 |
| 5 | `audit/domain.md` R-35; 05 s3.9; OQ-28 | `v1.-2.3` parses to a negative part | the text is cut at the first `-` before splitting, so it is refused; there is nothing to fix | `internal/updates/updates.go:227-248` |
| 6 | 05 s3.9; OQ-28 | negative servings from a recipe page are a deviation to decide | the parser can return one, but the only caller uses `1` unless the value is > 0; the user never sees it | `internal/app/recipes_handlers.go:275-278` |
| 7 | 05 s3.9; `audit/domain.md` R-32 | name normalisation is documented, not verified | verified; five steps, plus the "aligned" rule | integrations.md, R-32 |
| 8 | 10 DV-05 | covers a used template and a recipe in a nutrition plan | a recipe used in a **cheat meal** fails too (run) | integrations.md, "Deletions" |
| 9 | 10 DV-15 | non-finite values are refused when a row is **read** | several forms accept them as **input**. Both: profile targets (protein only `NaN`), onboarding, nutrition plan quantity, CSV import. `NaN` only: profile weight and height, weight log, workout activity, accepted TDEE. Ingredient, recipe and meal quantities refuse both. SQLite stores `NaN` as NULL (value cleared, or NOT NULL broken) and `Inf` as it is, so with DV-15 alone the port could write a row it then refuses | formats.md, section 4 |
| 10 | `01-current-state-audit.md:174-211` and `audit/domain.md` s6 | U-ids and the numbered list of s6 look like the same list | s6 has 18 points without ids; the ids exist only in doc 01 | README.md, triage |
| 16 | 09 s6.2 | the census shape query prints the smallest and largest value of a shape | that prints stored values, against the counts-only rule; `oracle/census/census.sql` leaves it out | census.sql |
| 17 | 09 s6.2 | one query per column, generated from `PRAGMA table_info` | a static `.sql` file cannot do that; the columns are written out as of migration 0057 | census.sql |
| 18 | 06 s3.3 | the small profile has a few coach links | it has one user and a link needs two, so it has none | `perf/gen` |
| 19 | 06 s3.5 | a report records the dataset seed and hash | password salts are random, so the file hash does not follow from the seed; it has to be taken per produced file | `perf/gen` |
| 20 | 09 s7.2 | every `store_plugins.token_sealed` is a sealed value | the rows of built-in stores (`builtin://…`) hold the literal text `builtin`, which must not be opened | `internal/db/stores.go`, `AddBuiltin` |

## Defects missing from the DEF list

| # | Defect | Effect | Evidence |
|---|---|---|---|
| 11 | Password reset with mail on and OIDC off | the new password is saved, then the request ends in 500; **the second step (run) and the passkeys (read) are not cleared**, although the password has already changed. It hits configuration CF-04 of the test plan | auth.md, section 7 |
| 12 | Shopping list: changing the number of weeks | the page shows the new number of weeks with the **old** quantities until something else regenerates the list (run) | shopping.md, R-14 |
| 13 | Deleting a workout | the user lands on week `0001-01-01`; the htmx form also creates a plan row for it (run) | macros.md, R-38 |
| 14 | Changing the password to one over 72 bytes | 500 instead of a message | auth.md, section 13 |
| 15 | Data export (`/settings/export`) | every workout is exported with the date `0001-01-01` (run) | macros.md, R-38 |

## Now confirmed by running

DEF-02, DEF-03, DEF-04 and the "blocked by cheat items" part of DEF-05 were marked as read only: all four fail as described (integrations.md, "Deletions").
