# 05 - Formal verification strategy

Status: strategy for owner review. No proof was written or checked; Rattle/AnTT were read from a documentation snapshot (main, fetched 2026-12-20). Where this document says "provable" it means "within what the documented language features suggest"; each family has a spike or a first deliverable that turns the claim into a measurement.
Inputs: audit `domain.md` (rules R-01..R-39, R-08b with "formal proof candidate" notes), `database.md`, `http-ui.md`, architecture in `04-target-architecture.md`.

## 1. Categories and what each claim means

| Category | Meaning | Evidence | Can silently be wrong when |
|----------|---------|----------|---------------------------|
| **proved** | Contract/theorem checked by the Rattle build, release build from a clean cache, no `--unproved`, no axioms beyond the reviewed lock | the build itself | the *specification* is wrong or incomplete; AnTT/Rattle has an open soundness hole (THREAT_MODEL: "dozens of bugs in the front end, foreign code support and contracts", some open and unlisted); stale cache; an FFI axiom is false |
| **tested** | Unit, property, differential (vs Go oracle), fuzz, corpus replay | test run in CI | inputs not covered |
| **assumed** | Relies on an external contract we cannot check (register A-xx in doc 04, section 6) | review of the axiom, helper tests | the external party violates its contract |
| **NYV** (not yet verified) | Unknown or undecided; stated so nobody reads it as covered | an open question | - |

Rules of honesty for this project:
1. A function is labelled **proved** only for the properties in its contract; "proved" never means "equals the Go behaviour". Agreement with Go is **tested** (differential), because the specification is itself a transliteration of Go code and could repeat Go's bugs.
2. Anything that crosses FFI or a process boundary is **assumed**, even if the wrapper around it is proved. A proof relative to an axiom is a conditional proof; the axiom list is printed and kept in `axioms.lock`.
3. The executable that contains foreign code has no whole-program theorem (GUIDE: "no theorem covers the resulting executable"). We say so in release notes.
4. `#[total]` code does no IO. Effectful code is at best `#[never_panics]` with `io` claims, so liveness of the server loop, background jobs, and anything blocking on a socket or SQLite is **not proved**.
5. Constant-time behaviour, performance, and denial of service by slow input are not covered by any Rattle claim found in the docs: **NYV** unless tested.

## 2. Method and conventions

- **Layering for provability** (doc 04, section 2): `nt_domain`, `nt_text`, `nt_time`, `nt_crypto`, `nt_shared` are pure: default `#![total]`, contracts with `requires`/`ensures`, ghost models where a spec needs history. Effect crates (`nt_app`, `nt_store`, `nt_http`, `nt_web`, `nt_jobs`, `nt_auth`, `nt_integrations`) default `#![never_panics]` with exceptions listed in the ledger (`#[partial]` / `#[unconfined]` need a recorded reason).
- **Dialect**: Rust dialect for the bulk (overflow and bounds panic, floats may be NaN), plain Rattle with explicit contracts for the proof-heavy core. The two interoperate (GUIDE). The pure core uses bounded newtypes so that overflow freedom is a type-invariant, not a per-function proof.
- **Specification style** (pseudo-Rattle; syntax illustrative, taken from the GUIDE's `requires {}` / `ensures {}` / `#[total]` forms, real syntax to be fixed in S3):
  ```
  #[total]
  fn round_half_away(x: f64) -> f64
      requires { x.is_finite() }
      ensures  { result.is_finite() && spec_round_half_away(x) == result }
  ```
  Specs live in a `specs` module per crate, written over exact reals/integers with the float model from AnTT; implementations are checked against them.
- **Panic-freedom as default**: every public function in the request path is `#[never_panics]`; the compiler's list of open goals for overflow/index/NaN is the to-do list.
- **No `mul_add`, no `Iterator::sum` on floats, no generic `Add` on floats** in the domain (REFERENCE: only operators and `sqrt` have the no-NaN postcondition). Use explicit left-to-right operator chains mirroring the Go source.
- **Ledger**: `verification/ledger.tsv` has one row per exported function/rule: `id, rule/feature, crate::fn, claimed (total/never_panics/contract), category per property, test ids, axioms used, owner, notes`. CI fails if a function in the pure crates is missing from the ledger or loses a proved property. The ledger is the single source for status tables in release notes.
- **Release gating** (details doc 04 s.7): proofs on; `proved = False` allow-list unchanged; `*.verdict.axioms` diffed against `axioms.lock`; clean cache; recheck via the bootstrap's independent route where available for the toolchain itself.
- **Order of work** (effort is unknown until S3 measures proof hours): (1) arithmetic families with tiny code and strong properties (R-05, R-18, R-20/21, R-26, R-35), (2) parsers on untrusted input (R-24, R-28, R-29, R-33, HTTP), (3) aggregation (R-14..R-16), (4) planner/RNG, (5) auth/session state machines, (6) migration runner and repository contracts.

## 3. Per business-rule family

Legend for the "Category" column: P proved, T tested, A assumed, N NYV.

### 3.1 Macros, units, activity (R-01, R-02, R-11, R-38, R-39; F-018, F-019, F-026)
Facts: macros are raw `float64` (`Ingredient{KcalPer100, ProteinPer100, ...} -> Macros{Kcal, Protein, Carbs, Fat}`), no rounding in the domain, no validation, NaN/Inf propagate, kcal is stored separately and is not `4P+4C+9F`. Workout kcal `round(kcalPerHour/60*minutes*10)/10` half away from zero. Water default 2000 ml duplicated in 3+ places, no domain range check.

| Property | Cat. | Notes |
|----------|------|-------|
| Every function total, no panic, no overflow for **all** inputs (including NaN/Inf, because the Go code accepts them) | P | Float ops need no overflow proof; the dialect allows NaN. This is the cheap guarantee |
| `Grams(q, unit, ing)`: for `unit in {g, ml}` returns `q`; for `pz` returns `q * unit_weight` iff `unit_weight > 0` (else the Go fallback; confirm with oracle) | P (shape) + T (values vs Go) | Piece rule R-02 edge: `pz` without unit weight |
| Under the **decode precondition** `finite(x) && 0 <= x <= B` for stored nutrients and quantities: all Macros fields finite, `>= 0` | P | `B` = bounds enforced where values enter (HTTP validation / OFF plausibility: kcal <= 900, P+C+F <= 105 per 100 g; user-entered ranges to be read from the handlers: NYV). The decoder rejects non-finite stored values (DV-15) |
| Monotonic in quantity and each nutrient (IEEE multiplication/addition by non-negative operands is monotone) | P if the AnTT float theory exposes monotonic rounding, else T (property test) | Do not claim linearity: float is not linear; claim "within k ulp of real linear" only as T |
| Macros sum over a meal equals Go bit-for-bit | T | Same operation order; differential vectors; order of recipe items fixed by id, document if Go order is DB order |
| Workout kcal: result finite, `result * 10` integral (within the float model), `result >= 0` for non-negative inputs; `|result - kcalPerHour/60*minutes| <= 0.05 + eps` | P (bounds) with `round_half_away` theorem | Range of inputs from handler validation (NYV) |
| Water target default constant defined once; range validation stated | P (constant) / T | Go has no domain validation; HTTP-level range is to be extracted (audit gap) |
| Display rounding of macros (templates) | T | Format functions in section 6.3 |

### 3.2 Profile indices and TDEE (R-05, R-06, R-07, R-08, R-08b, R-09, R-10; F-033..F-035)
| Property | Cat. | Notes |
|----------|------|-------|
| `can_compute_indices(w,h,y,sex,now_year)` is a total decidable predicate: all present, `w,h,y > 0`, sex in {M,F}, `5 <= age <= 130` | P | The clock is a parameter (`now_year`), as audit asks |
| `requires can_compute_indices` => `BMI` finite and `> 0`; `BMR` finite; `TDEE` finite | P | Without the guard `h = 0` yields +Inf in Go: the guard is the contract |
| `BMICategory` boundaries: 18.5 -> normal, 25.0 -> overweight, 30.0 -> obese; NaN -> obese (Go quirk) | P (total mapping, boundary cases) | Replicate NaN behaviour as a documented quirk |
| BMR monotone increasing in weight and height, decreasing in age; `ActivityFactor` table total with default 1.4 here and 1.2 in `TDEEService` (audit anomaly) | P if monotone rounding available, else T; table P | The two defaults stay as is, with a test that names both call sites |
| `ProteinWeight`: `result == kg` unless `cm > 0 && sex in {M,F} && BMI >= 30`; otherwise `IBW + 0.25 (kg - IBW)`, `IBW >= 45.5` | P | Duplicate JS implementation `effectiveProteinWeight` in `profile.js` stays JS: **T** by a shared vector file run through both (Rattle and a Node/JS test) |
| `Estimate(week)`: returns 0 or finite; 0 iff `AvgKcal == 0 || StartWeight == 0 || EndWeight == 0` | P | Zero-as-missing is preserved |
| `EstimateFromHistory`: result in `{0}` or `(500, 8000)` exclusive; confidence in `{0,25,50,75,100}` and equals `min(100, 25*n)`; weights linear `i+1` | P | The doc comment says "exponential": linear weights are the behaviour |
| Weighted mean lies **exactly** in `[min, max]` of the valid estimates | **not provable in floating point** (sum rounding can exceed max by an ulp). Prove: finite and within a stated relative error bound; test exact containment on corpora | An honest example of a property true over the reals and false over `f64` in general |
| `InterpolateWeight`: result between the two neighbouring weights (inclusive), flat extrapolation, same-day shortcut, input order independence | P over an integer-seconds time model; ratio arithmetic in float with a bound; T vs Go | Zone handling (`sameDay` compares calendar fields, log dates at UTC midnight) is NYV until U-26 is closed |
| Statistics aggregation, trend text thresholds (R-09, R-10), daily macro progress bars (R-08b) | P (totality, percent clamps) / T (text selection) | Text strings come from i18n; selection logic proved, wording tested |
| Weight upsert / range reads (R-08) | T (repository) | SQL semantics assumed (A-01) |

### 3.3 Adherence, ranking, planner (R-03, R-04, R-12, R-13; F-022, F-024, F-025)
| Property | Cat. | Notes |
|----------|------|-------|
| Adherence score, week average, streak: bounds (score in its documented range), streak <= days, empty-week behaviour | P | Exact formulas to be pinned from `domain.md` R-03 when writing the spec (not re-read in this pass) |
| Replacement ranking: output is a permutation of candidates, sorted by the documented key, stable | P (permutation, sortedness) / T (ties vs Go) | Sorting with floats needs a no-NaN precondition: decode guarantees it |
| `generate_day`: terminates; one selection per usable slot, in slot order; chosen variation belongs to its slot; skips empty slots; empty input gives empty output | P | Straightforward structural contract |
| `score(m, share, target) >= 0` and equals the Go formula (weight 4 on kcal, only targets `> 0` contribute) | P (non-negativity, no NaN under finite inputs) / T (values) | |
| Chosen variation is an argmin of `score` over the permuted order with first-wins on ties (strict `<`) | P | Needs a spec of "first minimum in sequence" |
| `rng.Perm(n)` returns a permutation of `0..n-1` | P | Ghost multiset equality |
| Determinism: same inputs and seed => same output | P by construction (pure function, no hidden state) | |
| **Bit-exact equality with Go's `math/rand` (legacy source, additive lagged Fibonacci, 607 words, `Perm`) given `seed + d`** | T (differential, large seed range) | Decision: reproduce Go's generator exactly (the 607-word table is a pinned data file extracted from Go's source, license noted). Reason: it turns the planner into a deterministic oracle comparison instead of a statistical one. Fallback if infeasible: property-only tests and a deviation entry |
| Closeness to target (`TestGenerateDayHitsTargetWithinTolerance`) | T (statistical), **not provable** (greedy heuristic) | Explicit non-claim |
| Seed derivation `weekStart.Unix()` | T | Depends on the zone model (U-26) |
| `GenerateWeek` service (R-13): `ErrNoTarget` when `target.Kcal <= 0`, `ErrNoNutritionistPool`, `ErrWeekNotEmpty` each imply **no write** | P as an ordering contract over the port trait (checks precede first mutating call) | Proved against the abstract repository model; the real repository is A-01 |
| Atomicity of generation (`CreateMeals` then `SetSourcePlan`, two separate calls in Go) | Rattle runs both in one write transaction (deviation, improves failure behaviour only). Atomicity itself: A (SQLite) + T (fault-injection test) | |
| Recipes that fail to load count as zero macros without aborting | T | Replicated quirk |

### 3.4 Shopping (R-14..R-17; F-027)
| Property | Cat. | Notes |
|----------|------|-------|
| Weeks `w in 0..week_count-1`, `week_count` clamped to `[1,4]`, week start normalised to Monday (`MondayOf`) | P | Civil-date model in `nt_time` |
| Per-ingredient total equals the multiset sum of contributions: each plan item, recipe item (scaled `Quantity/Servings`), household need contributes exactly once; cheat meals and owner-skipped items contribute zero; `Servings <= 0` contributes zero | P over a **ghost exact model** (contributions as exact rationals) + T on f64 | Float totals are order-dependent. Go adds in map-iteration order (random run to run); Rattle fixes a deterministic order (by ingredient id then insertion), DV-16. Statement of tolerance: `|total - exact| <= n * 2^-52 * sum|terms|`, proved if the float theory permits, else T |
| Conservation: `total == owner + sum(shares)` (household non-empty) | same split: structure P, float equality **not** claimed (the Go code does not guarantee it either); manual edits and merge-undo break it by design until next Generate (audit) | |
| Idempotence: `Generate` twice on unchanged plans yields the same rows | P for the pure aggregation function (it is a function); T for the stored result (sort_order and `checked` rule) | |
| `checked` preserved iff previously checked and `|qty - prev.qty| < 0.01`; `ignored` preserved unconditionally | P | Pure predicate over (prev, new) |
| Merge chain follow: terminates for any acyclic or cyclic graph (8-hop fuel); stops when `next == from` | P (termination, result in chain) | Cycles of length > 2 terminate only by the hop bound: a property worth proving, matching the audit's comment |
| `ApplyPrecheck`: state in `{have, some, need}` else `ErrShoppingPrecheckInvalid` and **no change** (all-or-nothing); "some" never increases the quantity; rows are never deleted; first duplicate key wins; unknown row skipped | P (arithmetic and decision parts: `left <= total` holds in IEEE for `have > 0`), T (transaction rollback, A-01) | Epsilons 0.05 and 0.005, bound `0 < have <= 1_000_000` as in Go |
| Manual items / quantity edits bounds (`<= 1_000_000`, unit in `g/ml/pz`, pz needs unit weight `> 0`) | P | Error type inconsistency (`"descrizione obbligatoria"` text vs sentinel) kept for parity |
| `MergeRows` semantic cases (a)(b)(c) | b, c: P for quantity conservation (c uses `Round((a+b)*1000)/1000`); a: T (rewrites weekly plan rows, destructive) + DB-diff scenario | |
| Store price estimate (R-26): `packs >= 1`, `total == packs * price` (integer), `packs * size >= need - 1e-9`, minimality (`(packs-1) * size < need - 1e-9`), monotone in `need` | P | `int(math.Ceil(x - 1e-9))`: float-to-int cast domain proved so it never saturates (needs `need/size <= 2^31` style bound derived from input bounds) |

### 3.5 Household (R-18, R-19; F-023, F-038)
| Property | Cat. | Notes |
|----------|------|-------|
| `Ratio(person, base) = person/base` or `1` if either `<= 0`; result finite and `> 0` | P | |
| `RoundTo(q, step)`: `0` iff `q <= 0 || step <= 0`; else result `>= step`, is `n * step` for an integer-valued `n >= 1`, and `|result - q| <= step/2` unless raised to the minimum step | P (needs `round_half_away` theorem) | Matches `max(round(q/step),1)*step` |
| `Auto(it)`: `Ratio == 1` (exact float equality) returns `it.Quantity` unrounded; else `min(RoundTo(q*ratio, step), q*max(ratio,1))`; result `>= 0` | P | The exact-equality test is kept; a test names it as fragile |
| `Person.Quantity` order of precedence: skipped meal -> 0; hand-set quantity (0 = not eaten) -> auto | P | |
| `Factor = Quantity/it.Quantity` or 0 if `it.Quantity <= 0` (hand-set values lost, audit anomaly) | P | |
| `MaxPeople = 6`, name 1..60 runes, `500 <= target_kcal <= 6000`, quantity override `0..100000` | P for `valid_person`; capacity invariant `count <= 6` P **at the model level when the check and insert are one write transaction**; the Go race (check then insert) is removed by design | Concurrency of two writers is serialised by SQLite `BEGIN IMMEDIATE` (A-01) |
| Ownership checks (`ownsItem/ownsMeal` through joins) | T (cross-tenant matrix), A (SQL) | |

### 3.6 Premium gating, subscriptions, coach (R-20, R-21, R-22; F-045, F-046)
| Property | Cat. | Notes |
|----------|------|-------|
| `has_feature(cfg, user, key, features, sub, now) -> bool` is a **total pure function** equal to the audit's decision table (ordered rules: premium off -> allow; owner -> allow; list-load error -> allow; found: disabled -> deny; not premium -> allow; no user -> deny; active subscription -> allow; subscription error -> allow; unknown key -> allow) | P: encode the table as a spec and prove the implementation equals it | |
| Invariants: premium disabled => never blocked; kill switch (`!Enabled`) dominates premium (applies to premium users too); owner dominates everything except the premium-off case (same result) | P | Straight consequences of the table |
| Fail-open on DB errors | P as stated behaviour; **flagged** as security-relevant, owner decision D-17(5) | Replicated by default |
| Subscription `is_active(now)`: `Status == "active" && (expires.is_none() || expires > now)`; strict at the instant; **monotone**: inactive by expiry at `t` implies inactive at every `t' >= t` | P | Integer timestamps |
| Feature cache TTL 60 s with invalidation | P for cache state machine (entry age bound), T for concurrency | Multi-process staleness: documented (single process in the Rattle build) |
| Middleware reaction (HTMX -> `HX-Redirect` + 403, HTML -> 303 to `/upgrade?da=<key>`, else JSON 403) | P (mapping total) / T (headers) | |
| Coach link, assigned plan, effective plan resolution (R-22) | P for the resolution function (assigned plan wins else own active plan); T for DB side | R-22 details not re-read: finalise when writing the spec |

### 3.7 Authentication, session, CSRF, rate limit, API tokens (F-005..F-013, F-042, F-043)
Note: authentication flows were not extracted in detail for this document (cross-check with `11-security-and-reliability.md` when specs are written). Not read in detail: password reset token rules, email-code format, recovery-code rules, API-token hash algorithm, WebAuthn and OIDC flows. They are listed as **NYV** until their spec is extracted (open question 9 in doc 04).

| Property | Cat. | Notes |
|----------|------|-------|
| Session validity predicate: `valid(s, now) == (now < created + abs_lifetime) && (now < last_seen + idle_timeout)`; production 30 d / 7 d; demo 24 h / 2 h; `now` monotone => once invalid always invalid; idle extension never exceeds the absolute bound | P | Integer seconds; config values validated `> 0` |
| Session token: 32 random bytes from the RNG, base64url, stored hashed or raw as Go does (NYV) | length/format P; unpredictability **A** (A-09) | |
| Cookie construction: `nutreek_session` always HttpOnly, SameSite=Lax, Path=/, Secure iff production; `csrf_token` always HttpOnly, Lax, Max-Age 12 h; no setter can drop a flag | P by constructor design (the cookie type has no public mutators) | |
| Password change invalidates all other sessions of the user (F-007) | P at the model level (post-state has no other session for that user) / T (DB) | |
| Password hash: bcrypt cost 12 verify of existing `$2a$/$2b$` hashes; wrong password never accepted; hash/verify round trip | **T** (vectors incl. Go-generated hashes, round trip); memory safety P; timing NYV | Verification by functional proof of bcrypt is out of reach for now: stated as such |
| Constant-time comparison of secrets | NYV (no timing model in the docs found); implemented branch-free, tested for functional equality only | |
| Login/registration rate limit: fixed window; `count <= limit` admitted per window; window prune at most once per window; IPv6 bucketed by /64 (mask correctness) | P (arith, bucket function), T (concurrency) | |
| `client_ip(peer, xff, trusted)`: if peer not trusted -> peer; else walk the XFF chain right-to-left until the first untrusted/parsable address; stop at first unparsable entry; result is `peer` or an element of the chain | P | Proxy header sanitation is A-05 |
| **CSRF structural guarantee**: every route with a mutating method carries a `Guard` that is `Csrf`, `Bearer`, or `AdminToken`; no route can be registered without | P (router constructor contract) | DV-01 decides whether Bearer routes are exempt |
| CSRF token check: masked token, cookie vs form field/header; same-origin Referer rule using `X-Forwarded-Proto` only from trusted proxy | P (pure check), T (browser flows) | Implementation re-written, not a port of nosurf: correctness against the Go behaviour is T via the corpus |
| Authorization: every repository call that takes a resource id also takes the authenticated `UserId`; handler cannot obtain `UserId` except from a verified session (`Authenticated<UserId>` newtype with private constructor) | P (type-level) / T (cross-tenant matrix) | Row-level isolation in SQL is A-01 |
| TOTP (RFC 6238): window logic, 6 digits, base32 secret decoding | P (totality, window arithmetic), T (RFC vectors via S8) | HMAC-SHA1/256 correctness T |
| Passkeys / OIDC (state, nonce, PKCE, issuer/audience/expiry checks) | P for the pure checkers over parsed claims, **A** for signature verification (`nt-native`, A-07), T flows against a local test IdP | |
| API token auth: `missing token` / `invalid token` / `internal error` JSON mapping, feature gate `api_access` | P (mapping), T | |
| Admin token endpoints: 404 if `NUTREEK_ADMIN_TOKEN` empty, 403 if wrong, 30/min/IP | P (decision), T | Constant-time compare NYV |

### 3.8 Migrations and persistence (database audit, 57 goose migrations, 56 tables)
The new app does not run the goose migrations on an existing file: that file is already at 57. It has its own forward-only runner with one version table, `schema_meta`; `goose_db_version` is read once and never written (doc 09 s2.3). The 57 files are replayed only to build the baseline snapshot for fresh installs and tests.

| Property | Cat. | Notes |
|----------|------|-------|
| Runner state machine: applies each pending version exactly once in ascending order; records version only after the migration succeeded; on failure the version table is unchanged and the process stops before serving | P at the model level (abstract executor trait) | Real atomicity is A-01 (DDL transactional in SQLite) |
| Phase A rule: a migration that adds a foreign key, unique index, trigger or CHECK on or referencing a Go table, rebuilds or drops one, or updates its rows is refused | T (MG-17 compares schema and values before and after) | The rule is stated once, in doc 09 s2.3 |
| Baseline snapshot = result of goose on the 57 files (all plain SQL, no Go function) | T (built with goose itself, dump compared) | No annotation parser is needed in Rattle |
| Baseline SQL embedded verbatim: its SHA-256 equals the hash generated from the Go repo | T (CI check) | Not proved: it is a build artefact check |
| Schema equivalence: a fresh install of the new app and goose on an empty DB give equal `sqlite_schema` dumps for the Go tables; `foreign_key_check` and `integrity_check` empty on fresh files, no new violation on migrated copies | T | |
| Pre-flight on real data: FK violations from table-rebuild migrations 0008/0025/0039/0050 (audit suspects `foreign_keys` could not be toggled inside goose transactions) | **NYV** until run on a copy | Output decides whether start-up refuses or only reports |
| Migration 0036 (`auto_vacuum=INCREMENTAL` + one-off `VACUUM`) already ran in every existing file; a fresh file sets `auto_vacuum` at creation, so the new app never runs a start-up `VACUUM` | T | |
| Row decoders: total, reject NULL where NOT NULL, NaN/Inf (DV-15), out-of-range enum text | P (totality), T | |
| SQL builders: placeholder-list builder yields exactly `n` `?` for `n >= 1`, chunk size below the variable limit; no user data concatenated in SQL | P (builder contracts); T (lint: no formatted SQL other than through the builders) | |
| FTS match builder (R-29): output consists only of quoted tokens `"tok"*` joined by space, with `"` doubled; tokens are maximal letter/digit runs; empty -> none | P | Injection-safety property in the audit's words |
| Transaction wrapper: exactly one of commit/rollback executed on every path, connection always returned to the pool | P (leveled-mutex usage and drop discipline), A (SQLite) | |

### 3.9 Parsers, validators and pure rules at trust boundaries
| Rule | Property | Cat. |
|------|----------|------|
| R-24 SSRF predicate `blocked_ip(addr)` over the listed ranges (loopback, private, link-local, multicast, unspecified, CGNAT, special-use, IPv6 ULA, IPv4-mapped IPv6) | total; equals a CIDR-table spec; IPv4-mapped IPv6 normalised first (audit gap to check against the Go list in R-23) | P |
| R-24 connect-time enforcement and redirect re-validation (<= 5) | decision logic P; DNS and connect behaviour A-06/A-10; the DNS-rebinding window is **closed by design** (connect by validated IP) but that is an architectural property, not a proof | P + A |
| R-25 `CleanURL` (https, or http only if allowed; no userinfo/query/fragment; <= 300 bytes; trailing slash trimmed) | total, postconditions | P |
| R-25 `wireProduct.product()` validation ranges, `cents` rounding, currency default, NaN rejection | total, ranges as in audit | P; `int(round(price*100))` cast domain proved |
| R-27 sealed token box: `open(seal(t)) == t`; tamper => error | round trip T (needs AES-GCM correctness), memory safety P, key = SHA-256(secret), min secret 16 chars P | T |
| R-28 OFF parsing: `HasFullNutrients` definition, bounds (kcal <= 900, P+C+F <= 105), `ParseUnitWeightG`/`ParseServingG` ranges (`> 0`, `<= 1000`), kJ/4.184 conversion, `ThumbURL` allow-list, `FrontImageURL` format | total; postconditions; lenient JSON: unknown shape never fails the product | P (predicates), T (JSON leniency, differential vs Go on OFF samples) |
| R-29 `NormalizeBarcode` (8/12/13 digits, UPC-A prefix, GS1 mod-10 check) | exact spec, `normalize(x)` idempotent, check-digit theorem | P |
| R-30 `pendingDeltas`, `bootstrapReason` | output chain contiguous, ordered, covers `(high_water, max_to]` or reports a gap; decision table | P; I/O orchestration T/A |
| R-31 `significant_words`, `share_word` | total, stop-word set, length in bytes (replicate) | P; match quality NYV |
| R-32 OFF name normalisation | audit says unverified in code: **NYV** until read; then P for totality + T | |
| R-33 `parseYield` | Go returns negative servings for negative JSON numbers: replicate vs fix is a deviation decision; the contract either way is stated and proved (`result >= 0` after fix). Parse of JSON-LD: total, first recipe found, depth-bounded | P + T |
| R-34 `fit`, `span`: `1 <= w',h' <= limit`, identity inside limit, aspect preserved within rounding; `Width*Height <= 16_000_000` without overflow; thumbnail crop offsets within image | P. Decoding/encoding itself A-07 |
| R-35 `parse_semver`, `newer`: irreflexive, antisymmetric, transitive over comparable versions (prerelease vs release case); `v1.0.0-rc1` vs `rc2` incomparable; parts non-negative after fix (`v1.-2.3` quirk) | P |
| R-36 mailer: no CR/LF reaches any header (subject refused if it contains one; `to`/`from` re-serialised), STARTTLS mode never silently downgrades, ports in `1..65535` | P for header builder; protocol behaviour A-06, T |
| R-37 demo: `NextNightly(now)` is the smallest 03:00 UTC strictly after `now`; purge cutoff `last_seen < now - idle - 1 min`; `Prepare` refuses a DB containing any non-`@demo.invalid` user before writing anything | P (first two, pure) / T (third, effect ordering) |
| R-23 notifications (reminder selection) | audit pass did not extract details here: NYV until spec written | N |
| `Accept-Language` match (English wins), i18n key parity | T (corpus vs Go's `x/text/language`), P (parser total) | |

### 3.10 HTTP layer and HTML output
| Property | Cat. |
|----------|------|
| Request parser: total and `never_panics` on arbitrary byte input; memory bounded by configured header/body limits; rejects (does not guess) duplicate/conflicting `Content-Length`, `Content-Length` with `Transfer-Encoding`, bare CR/LF in header values, invalid methods; header names case-insensitive | P (totality, bounds, rejection spec), T (fuzz, corpus of smuggling cases) |
| Response serializer: no CR/LF in header names/values by construction; `Content-Length` equals body length | P |
| Router: total match function; each registered route matches its example path; static/param precedence as chi | P (totality), T (route table equality and corpus) |
| Escaping: `escape_text/attr/url/js` postconditions (no unescaped metacharacters in the right context); templates can only emit `Html` built from constants and escapes; generated template code passes the compiler | P (functions), P (types prevent raw string insertion), T (DOM parity with Go pages) |
| `limitPhotoBody`: body capped at `maxPhotoBytes + 64 KiB` **before** CSRF parsing reads the multipart | P (ordering in middleware chain as a typed pipeline), T |
| Gzip/Content-Encoding | handled by the proxy: **A-05**; not verified here |
| Server loop liveness, slow-loris resistance, keep-alive handling | NYV (S11), partly A-05 |
| Graceful shutdown | NYV (S15) |

### 3.11 Cryptography (primitives in Rattle)
| Primitive | Memory safety / no panic | Functional correctness | Timing |
|-----------|-------------------------|------------------------|--------|
| SHA-1, SHA-256, HMAC, HKDF | P | T: RFC 4231, FIPS vectors; Go-generated vectors; (full functional proof desirable later) | NYV |
| bcrypt | P | T: published vectors + hashes produced by the Go app | NYV |
| AES-256-GCM | P | T: NIST GCM vectors, interop with sealed tokens written by Go | NYV (table lookups) |
| TOTP | P | T: RFC 6238 | - |
| Base32/64/hex | P, round trip `decode(encode(x)) == x` P | | - |
| ECDSA/RSA/ECDH/Ed25519 (helper) | A-07 | A-07 + T (known-answer, negative tests) | A |

### 3.12 Jobs and long-running state machines
`decide(state, now)` for OFF sync, reconciler, update check, demo purge, notification dispatch: **P** (total, state invariants such as `high_water` advances only after a file is fully applied, never later than now at bootstrap, `ErrSyncInProgress` when the flag is set, one sync at a time). Loops, sleeps, network and DB calls: never_panics at best, effects **A/T**. The audit notes a failed swap leaves `high_water = NULL` and a mix of rows: the recovery path (forces a bootstrap) is **T** by fault injection.

## 4. What stays tested-only on purpose (non-goals of proof)
- Closeness of the greedy planner to the target; recommendation quality; OFF reconciliation match quality.
- Pixel output of image processing; UI layout; Tailwind; client JS.
- Behaviour of SQLite queries as a whole (join correctness, bm25 ranking, FTS tokenizer): A-01, T on a corpus.
- Performance, memory, latency: doc 06.
- Anything that needs wall-clock behaviour of the OS (timeouts, signals) before S11/S15.

## 5. Assumed via FFI and process boundaries (not proved)
Full contracts are in doc 04, section 6. For verification purposes each boundary gets a **contract test suite owned by us** that exercises the assumed behaviour so that a violated assumption is detected rather than silently trusted:

| Boundary | Contract test suite | Axiom/lock |
|----------|--------------------|-----------|
| SQLite (A-01, A-02, A-04) | statement lifetime tests, NULL/blob/text length tests, WAL concurrency, FTS parity with Go on a corpus, `integrity_check` on migrated snapshots | `axioms.lock` entry per imported function |
| `nt-tls` (A-06) | good/bad/expired/self-signed/wrong-name certs, IP pinning check (server name differs from IP), STARTTLS upgrade | RPC schema |
| `nt-native` crypto/image (A-07) | known-answer vectors, negative vectors, fuzzed images, rlimit hits | RPC schema |
| Kernel/CPU, libc, RNG, clock (A-03, A-08, A-09, A-12) | start-up self-checks and docs | - |
| Reverse proxy (A-05) | integration tests through the proxy (headers, compression, XFF) | compose file |
| Helper transport and supervisor (A-06, A-07, A-19) | framed-protocol codec is proved total and fuzzed; kill-and-recover tests for each helper, degraded start, socket permissions (doc 10 FX-helper). Rattle cannot spawn processes (std `process` has no spawn), so start, restart and health are the container supervisor's job (doc 04 D-18) | framed-protocol schema, compose / s6 configuration |

Every axiom added or changed requires a reviewer to read the generated `.verdict.axioms` text; the THREAT_MODEL warns "a clause can assume more than it appears to".

## 6. Numeric and float specification: matching the Go oracle

### 6.1 What the oracle is
The oracle is **the Go app built for amd64 with the default `GOAMD64`**, run through a small vector generator (`oracle/gen`), producing inputs and outputs as bit patterns (`u64` hex) so that comparison is exact. Rattle results must equal the oracle **bit for bit** for every deterministic function, except where the deviation register says otherwise.

Facts to hold fixed (Go side from the Go specification, to be confirmed by experiment in S3 because the compiler behaviour is not in the audit):
1. `float64` arithmetic is IEEE-754 binary64, round-to-nearest-even; same in Rattle (assumption A-15: the compiler does not check the float mode).
2. **Fused multiply-add**: the Go spec allows fusing `x*y + z`; on amd64 the compiler does it only at a higher `GOAMD64` level (v3 and above). Only x86-64 is in scope (arm64 dropped, OQ-01/OQ-02), so the oracle is the amd64 build at the default `GOAMD64`. Rattle never fuses unless asked (`mul_add` is not used). Action: S3 checks the oracle's generated code and vectors for fused shapes (expressions of the form `x*y + z`) and records any shape-dependent difference per function.
3. **Constant expressions**: Go evaluates constant expressions (such as `1.0/3`, or a product of literals) with arbitrary precision and rounds once; Rust/Rattle evaluate in `f64` operation by operation. Do not transcribe constant expressions: the spec file lists each Go constant as a **bit pattern**, generated by the oracle, with a test per constant. Known constants: `7700.0`, `4.184`, `1e-9`, `0.05`, `0.005`, `0.01`, `0.0005`, `1.2/1.375/1.55/1.725/1.9/1.4`, `0.91`, `0.25`, `152.4`, `45.5`, `50`, `18.5/25/30`.
4. **Evaluation order**: transliterate each expression tree exactly (left-to-right, same parenthesisation, same temporary variables). No reassociation, no `sum()` iterator, no compiler-visible algebra.
5. **Float to integer conversion**: Go's `int(f)` of an out-of-range float is implementation-defined; Rattle's `FloatCast` saturates and may use `MaybeNan`. Every such cast in the code base (`int(math.Round(price*100))`, `int(math.Ceil(need/size - 1e-9))`, `parseYield` `int(v)`) gets an explicit precondition range from which the cast is **exact**; the proof obligation is that the argument is within `i32`/`i64` range, and saturation is then unreachable.
6. **NaN/Inf**: the Go code accepts them and propagates (`heightCm = 0` gives +Inf BMI, `BMICategory(NaN)` is "obese"). Rattle domain functions state finite-input contracts where a legitimate caller has validated, and for functions where Go defines behaviour on NaN/Inf that users could trigger (e.g. unvalidated form fields), the function is **total on all f64** and replicates the Go result. Two layers:
   - Boundary (decode of DB/form/JSON): policy decides (reject vs accept); policy differences from Go are DV entries (DV-15).
   - Core: preconditions `finite(x)` where the proof needs them; callers must discharge them, so a violation is a compile-time proof failure, not a run-time surprise.
7. **Operators and NaN in Rattle**: as read from REFERENCE, floating operators and `sqrt` come with no-NaN postconditions (so an operand condition rules out `0/0`, `inf-inf`, `0*inf`); `mul_add`, `hypot`, iterator `sum`, and generic `Add` carry no such guarantee. We therefore (a) avoid those, (b) prove the "no NaN" side conditions as preconditions on the domain functions. To confirm exact wording in S3.

### 6.2 Rounding specification
- `round_half_away(x)` replicates `math.Round`: for finite `x`, the integral float nearest to `x`, ties away from zero; `round(-0.4) = -0` (negative zero preserved, matters only if printed); `|x| >= 2^52` returns `x`; NaN/Inf returned unchanged.
- Spec over the reals: `r = round_half_away(x)` iff `r` is an integer, `|x - r| <= 1/2`, and `|x - r| = 1/2 => |r| > |x|`. Implementation: do **not** use `floor(x + 0.5)` (wrong for `0.49999999999999994` and for large values); use truncate-and-compare or bit manipulation, then prove the real-number spec for `|x| < 2^52` and the identity beyond. The proof depends on AnTT's float theory (the compiler backend ships dozens of float files: `Floats`, `FloatCasts`, `FloatRoundTrip`, ...); effort is a S3 deliverable.
- Derived functions are specified by composition with their **own** float steps, not exact reals: `workout_kcal(k, m) = round_half_away(k/60*m*10)/10`: every intermediate is an `f64` operation in the stated order. The properties we prove are about ranges and the closeness bound; the value equality is by transliteration + differential test.
- `RoundTo(q, step)` uses `round_half_away(q/step)`; theorem `result == n * step` with `n` integral and `n >= 1`.
- `Round((a+b)*1000)/1000` (manual merge) and `cents`: same pattern.
- Epsilons (`1e-9`, `0.05`, `0.005`, `0.01`) are bit-pattern constants.

### 6.3 Display formatting and parsing (not rounding in the domain, but part of observable output)
Go's templates format floats via `strconv`/`fmt` (`%.0f`, `%.1f`, shortest `-1` precision, possibly custom funcs; **inventory of call sites is missing in the audit**, doc 04 open question 7).
- Fixed precision: correct rounding of the **exact** binary value, ties (exactly representable half cases like 0.5, 2.5) to even, as Go's `strconv` does. Implementation by exact big-integer arithmetic. Category: **T** (exhaustive differential on decimals with up to the displayed precision over the UI value ranges, plus random doubles), partial P (never panics, output length bound).
- Shortest round-trip printing (if used): Ryu/Grisu-class algorithm; **T** only (differential on random bit patterns, 10^7 samples planned, edge classes: subnormals, powers of two, boundaries).
- Parsing `ParseFloat`: correct rounding (Eisel-Lemire fast path + exact fallback); grammar includes `inf`, `nan`, hex floats, exponent forms. **T** (round-trip with printer, differential on decimal strings with up to 20 digits, edge cases near halfway) - **not yet verified** for full conformance. User-typed forms with comma decimals are normalised before parsing according to the handler (inventory needed). Reject-vs-accept of `nan`/`inf` input is a boundary policy decision (DV).
- SQLite float storage: bound as 8-byte IEEE, read back bit-exact (A-01); never rely on SQLite's float-to-text conversion (it prints 15 significant digits). NaN becomes NULL in SQLite, `Inf` is stored: decode rejects (DV-15).

### 6.4 Integer arithmetic
All counters, ids, cents and times are fixed-width integers with documented bounds in newtypes; Rust-dialect semantics panic on overflow, so every operation must be proved non-overflowing (this is the main routine proof burden). Money in integer cents; times in `i64` seconds; sizes in `u64`.

## 7. Migrations as a verification target (summary)
See 3.8. Three-layer approach: (1) proved runner model; (2) tested equality of the baseline snapshot with goose on the 57 files, and of old and new values on seeded DBs (MG-17); (3) assumed SQLite DDL semantics, plus a **mandatory dry run on a copy of the owner's database** (read-only copy, owner-approved) producing `foreign_key_check`, `integrity_check`, row-count and data-quality reports.

## 8. Known gaps and risks in this strategy
1. **Spec = Go transliteration.** Defects in the Go behaviour are re-proved faithfully. The deviation register is the only legitimate way to change behaviour. Candidate list from the audit: `parseYield` negative servings; `v1.-2.3` semver; fail-open gating; Recipe import DNS window; merge-cycle termination only by hop bound; `Ratio == 1` float equality.
2. **Proof effort unknown.** S3 measures it on `round_half_away`, `RoundTo`, `workout_kcal`, one full rule. Prioritisation in section 2 is revised with data.
3. **AnTT/Rattle soundness holes** (R-F7): proofs mean "no known error", not "no error". Counter-measures: clean-cache release builds, independent recheck where possible, tests for every proved property that can be tested.
4. **Float theory coverage** may not expose the lemmas needed (monotonicity, error bounds). Then affected properties degrade from P to T and the ledger says so.
5. **Concurrency**: only deadlock freedom (Leveled mutex) and data-race freedom by language design are claimed; functional concurrent correctness is T.
6. **Unread audit parts**: R-03, R-04, R-07, R-09, R-10, R-22, R-23, R-32 contracts above are sketched from titles/summaries and must be re-derived from `domain.md` when specs are written; authentication flows beyond sessions are NYV.
7. **Timing channels and DoS** are outside proofs.

## 9. Summary matrix (what each family ends up with, by target)
| Family | Proved | Tested | Assumed | NYV |
|--------|--------|--------|---------|-----|
| Macros/units | totality, bounds under decode contract, monotonic (if theory allows) | bit-exact values vs Go, display format | float mode | input ranges from handlers |
| TDEE/profile | guards, finiteness, windows, confidence, bounds | bit-exact values, JS parity of protein weight | float mode | time-zone semantics |
| Planner | structure, argmin, permutation, determinism, service ordering | bit-exact RNG and picks vs Go, closeness to target | SQLite atomicity | R-03/R-04 details |
| Shopping | structure, exact-model conservation, checked rule, merge termination, precheck monotone, store estimate | f64 totals vs tolerance, idempotence on DB, merge plan rewrite | SQLite | long-cycle behaviour data |
| Household | all arithmetic contracts, validity, capacity at model level | ownership matrix | SQLite serialisation | - |
| Premium/subscription | whole decision table, monotone expiry | cache concurrency | clock | fail-open policy decision |
| Auth/session | session predicate, cookie flags, client IP, CSRF structure, authorization types | bcrypt/TOTP vectors, flows | RNG, proxy headers, helper crypto | reset/2FA/token specs, timing |
| Migrations | runner model | baseline equals goose, Phase A rule, dry run | SQLite DDL, FTS compat | FK violations in live data |
| Parsers/validators | totality + postconditions | differential on real samples, fuzz | helper codecs | R-23, R-32 |
| HTTP/HTML | parser/serializer/escape/router totality, structural CSRF guard | corpus DOM parity, fuzz | proxy, std sockets | timeouts, shutdown |
