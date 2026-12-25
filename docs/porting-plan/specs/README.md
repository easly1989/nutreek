# Behaviour specs (P01)

What the Go application does today, at oracle commit `3ed29a0`, as a contract that can be checked. The code was read; the audit was only a guide. Each claim cites `file:line`.

**Changed since.** The oracle is now `054095b` (`oracle/README.md`); the pages still describe `3ed29a0`, whose lines they cite. Where they show one of these defects, Go now does what the row of `contract/deviations.md` says: account deletion (DV-04), deletion of a recipe in use (DV-05), `NaN` and infinity typed or imported (DV-15), address guard (DV-17), password reset without OIDC (DV-18), weeks of the shopping list (DV-19), date of a workout (DV-20). The demo purge deletes the nutrition plans before the users (easly1989/nutreek#399).

**Words**: *rule* = must hold. *Quirk* = odd, replicate. *Defect* = wrong; see its open point. *DV-nn* = intended difference, defined in `../10-testing-and-parity.md` s2.5. *Run* = seen in a scratch test; everything else was read.
**Short paths**: `app/` = `internal/app/`, `db/` = `internal/db/`; others are defined at the top of each file.

## Files

| File | Family (05) | Rules |
|---|---|---|
| [auth.md](auth.md) | s3.7 | sign-in, sessions, CSRF, limits, reset, second step, passkeys, OIDC, API tokens; R-27 |
| [shopping.md](shopping.md) | s3.4 | R-14..R-17, list side of R-26 |
| [planner-adherence.md](planner-adherence.md) | s3.3 | R-03, R-04, R-12, R-13 |
| [household.md](household.md) | s3.5 | R-18, R-19 |
| [profile-tdee.md](profile-tdee.md) | s3.2 | R-05..R-10, R-08b |
| [premium-coach.md](premium-coach.md) | s3.6 | R-20, R-21, R-22 |
| [macros.md](macros.md) | s3.1 | R-01, R-02, R-11, R-38, R-39 |
| [notifications.md](notifications.md) | s3.9, s3.12 | R-23 |
| [integrations.md](integrations.md) | s3.9, s3.12 | R-24..R-26, R-28..R-37, failing deletions, jobs |
| [formats.md](formats.md) | s6.3, OQ-45 | numbers, dates, plurals |
| [plan-errata.md](plan-errata.md) | - | where the plan and the code disagree |

## Coverage

| Rule | File | Rule | File |
|---|---|---|---|
| R-01, R-02 | macros | R-20, R-21 | premium-coach |
| R-03 *, R-04 * | planner-adherence | R-22 * | premium-coach |
| R-05, R-06 | profile-tdee | R-23 * | notifications |
| R-07 * | profile-tdee | R-24, R-25 | integrations |
| R-08, R-08b | profile-tdee | R-26 | integrations, shopping |
| R-09 *, R-10 * | profile-tdee | R-27 | auth |
| R-11 | macros | R-28..R-31 | integrations |
| R-12, R-13 | planner-adherence | R-32 * | integrations |
| R-14..R-17 | shopping | R-33..R-37 | integrations |
| R-18, R-19 | household | R-38, R-39 | macros |

`*` = not read by the audit (OQ-48), derived here from the code. The sign-in flows beyond sessions, also in OQ-48, are in auth.md: password reset (section 7), email code, authenticator app and recovery codes (8), passkeys (9), OIDC (10), API tokens (12).

**Rules not covered**: none. **Partly**: R-30 (the staging swap and the free-space cleanup are not specified step by step), R-25 (the catalogues of the built-in stores live in an outside module).
**Families not covered**: migrations and repository contracts (05 s3.8, belongs to the schema work), HTTP parsing and HTML output (s3.10), the cryptographic primitives (s3.11; only their use is described), page layout, the full route list (in `../../../contract/`).

## Triage of the unverified items (U-01..U-38, doc 01)

**Closed by reading or running**

| Item | Answer |
|---|---|
| U-01 | decision order in premium-coach.md, R-20 |
| U-02, U-03, U-04 | session keys, mail lookup, envelope, refusals: auth.md, premium-coach.md |
| U-05 | `HX-Redirect`: `app/customize_handlers.go:104,126`, `app/demo_handlers.go:137`, `app/features.go:108`, `app/plan_handlers.go:758`, `app/recipes_handlers.go:902`, `app/shopping_handlers.go:417`. `HX-Trigger`: only `app/quick_handlers.go:128,196`. No `HX-Retarget` or `HX-Reswap` |
| U-06 | no: a folder is embedded (`internal/web/embed.go:11`); without the file the build passes and pages have no style |
| U-07 | the demo end-to-end test calls it (`cmd/nutreek/demo_e2e_test.go:113`); the 503 answer has no test |
| U-08 | 40 variables in the code, 40 in `docs/env-vars.md`; the 41st match is the prefix `NUTREEK_DEMO_` |
| U-11, U-14 | auth.md |
| U-12 | the bypass exists (auth.md); DV-08 decides it |
| U-17 | both factors are used: 1.4 and 1.2 (profile-tdee.md, R-05); the new app has 1.2 only (DV-56) |
| U-20 | exact expressions are pinned in each spec |
| U-21, U-38 | weeks are stored; the random order only breaks ties (planner-adherence.md) |
| U-22 | two of three comments call it a "permissive fallback" (`app/features.go:75,90`), so it is deliberate |
| U-23 | none is atomic; the `LogWeight` id is unreliable on update |
| U-24 | callers in integrations.md, R-29 |
| U-25 | OFF export code read; integrations.md, R-30 |
| U-28 | sex `M`, `F`; five activity levels (`app/profile_handlers.go:41`); sodium in **grams** per 100 (`internal/web/templates/partials/ingredient_fields.html:46`); `instance_settings` keys `vapid_public`, `vapid_private`, `update_check` |
| U-29 | two forms in one table: `2026-12-22 13:02:42` from the database, `2026-12-31 23:59:59 +0000 UTC` from Go (run) |
| U-30 | already closed in doc 01; matches the code |
| U-32 | run: all three fail, plus a recipe in a cheat meal (integrations.md) |
| U-35 | cheat amounts in g or ml, or servings; `quantity_text` is still written (`db/shopping.go:533,801`); workout formula in macros.md, R-38; an ingredient edit rounds nothing |
| U-36 | lists are not split (e.g. `db/weekly_plans.go:345`, `db/stores.go:384`); photo tag = first 8 bytes of SHA-256 |

**Needs the owner** (behaviour is known, the intention is not)

| Item | Question | Default |
|---|---|---|
| U-16 | 6 days of weight against 7 of intake | fixed (DV-54, decided 2026-12-24) |
| U-18 | shopping ignores variations and cheats | variations: fixed (DV-52, decided 2026-12-24); cheats: keep (DV-12) |
| U-19 | what generating a list may change | the rows of the list, and no plan row (DV-09, decided 2026-12-24) |
| U-26 | one time model | server zone for days, user zone for reminders, as today |
| U-33 | the ingredient catalogue is shared | keep |

**Needs a running system**

| Item | What |
|---|---|
| U-09 | browser caching of `/static` |
| U-13 | sign-in timing |
| U-31 | foreign key check on a copy of a real database |
| U-34 | number of queries per page |
| U-37 | connection pool under load |

**Still open**: U-10 (not every handler was read for ownership; the route contract and the two-user tests cover it), U-27 (`CONTEXT.md` and `ARCHITECTURE.md` not read in full; the specs come from code). U-15 is closed: the suites of `internal/app` and `internal/db` were run at the oracle commit (`oracle/notes/s-t6-baseline.md`).

### The 18 points of `audit/domain.md` section 6

They carry no ids there; most are the same questions.

| Point | Item | State |
|---|---|---|
| 1 tests not run | U-15 | closed |
| 2 week of 6 or 7 days, "exponential" | U-16 | closed (DV-54); the weights are linear |
| 3 two factor tables | U-17 | closed |
| 4 shopping against variations and cheats | U-18 | owner |
| 5 what `Generate` changes | U-19 | owner |
| 6 no weight smoothing | none | closed: confirmed, only R-06 interpolation and R-09 text exist |
| 7 float rules | U-20 | closed |
| 8 random generator | U-21, U-38 | closed; OQ-34 decides the port |
| 9 premium opens on errors | U-22 | closed |
| 10 atomicity | U-23 | closed: not atomic |
| 11 barcode normalisation | U-24 | closed |
| 12 OFF export edge cases | U-25 | closed for the rules, see R-30 above |
| 13 built-in stores only skimmed | U-25 | partly: contract closed, catalogues are outside |
| 14 update setting | U-25 | closed: `internal/updates/updates.go:101-107`, `instance_settings` |
| 15 fixed project addresses in the code | none | closed: `internal/updates/updates.go:26`, `cmd/nutreek/main.go:255`, `internal/recipeimport/fetch.go:23`, `internal/off/client.go:21`. They name two different accounts; the port must pick one |
| 16 documents not read in full | U-27 | open |
| 17 time zones | U-26 | owner |
| 18 security rules to specify | none | closed: R-24, R-36, R-37 in integrations.md, R-27 in auth.md section 11 |

## Open points for the owner

| # | Question | Proposal | Spec |
|---|---|---|---|
| 1 | Password reset ends in 500 with mail on and OIDC off; second step and passkeys stay | fixed in Go too: DV-18 (was: fix, new DV) | auth |
| 2 | `X-Forwarded-Proto` believed from anyone | only from trusted proxies, new DV; open: OQ-58 | auth |
| 3 | Password over 72 bytes on change | 422, as in reset (DV-72; OQ-59, decided 2026-12-24) | auth |
| 4 | Changing the number of weeks shows old quantities | fixed in Go too: DV-19 (was: fix, new DV) | shopping |
| 5 | Deleting a workout goes to year 1; the data export dates every workout year 1 | fixed in Go too: DV-20 (was: fix, new DV) | macros |
| 6 | `NaN` and `Inf` typed in forms | refused at input, in Go too: DV-15 (was: refuse at input, extend DV-15) | formats |
| 7 | Recipe used in a cheat meal cannot be deleted | refused, in Go too: DV-05 (was: add to DV-05) | integrations |
| 8 | One address guard for all outgoing calls | done in Go too: DV-17 (was: yes, stricter recipe import, new DV) | integrations |
| 9 | An assigned plan survives the coach's role and premium | keep | premium-coach |
| 10 | Copy Go's random generator bit for bit (OQ-34) | decided 2026-12-23: copy it (OQ-34) | planner-adherence |
