# 12 - Implementation roadmap

Status: draft, needs owner review. Adapted on 2026-12-22 to the Rust decision (`15-decision-rust.md`, which wins over this page). No calendar dates: there is one maintainer and no measured pace yet. Sizes are S (days of focused work), M (a few weeks), L (a couple of months), XL (several months), as ordering aids only. "Parallel" below means "independent, can be interleaved", not "staffed in parallel".

Premise (owner decision, not re-argued): the rewrite is in Rust, feature parity is mandatory before cutover, the Go app stays the oracle, at the commit pinned in `oracle/README.md`. Risk ids `RK-nn` are in `13-risk-register.md`, open questions `OQ-nn` in `14-open-questions.md`. "Check n" means item n of the list "To verify early" in `15`.

## 1. Principles

1. **A running slice first.** The first milestone (MS-0) is one real page, served from a real file and compared with the oracle, before any broad work.
2. **Gates are explicit.** MS-0 and MS-1 can change the stack choices of `15` or the scope. A check that fails goes to the owner with options; the phases it feeds wait for the answer.
3. **The oracle drives everything.** The parity harness (P15) grows with every phase; no feature is done without its tests.
4. **One change at a time.** Parity before redesign, redesign before new features (OQ-09); data moves at cutover and nothing else changes.
5. **Correctness comes from types, golden vectors, property tests and the parity harness.** Every phase brings its own tests; CI runs `cargo fmt`, `clippy -D warnings`, `cargo test` and `cargo deny` from the first Rust commit.

## 2. Phase summary

| Id | Phase | Size | Depends on | Runs in parallel with | Doc 04 milestone |
|----|-------|------|-----------|-----------------------|------------------|
| P00 | Audit | S, **done** | - | - | input |
| P01 | Specs, contracts and oracle tooling | M, **done** | P00 | P02, P03 | M0 (part) |
| P02 | Architecture review and decision freeze | S, **in progress** | P00 | P01, P03 | M0 (part) |
| P03 | Design system and prototypes | M | P00 | everything up to P19 | (not in 04) |
| P04a | Walking skeleton (MS-0) | S | P01, P02 | P03 | M0 |
| P04b | Spikes (MS-1) | M | P04a | P03, P05 | M0 |
| P05 | Core foundations (dates, text, formats, sealed values, address guard) | M | P04a | P03, P04b | M1 |
| P06 | Nutrition logic (domain rules) | L | P01, P04b (checks 3, 4), P05 | P07, P09, P13a | M1 |
| P07 | Persistence | L | P04b (check 5), P05 | P06, P09, P13a | M2 |
| P08 | Application services | L | P06, P07 | P09, P10, P13a | M4 |
| P09 | HTTP server, router and API | M | P05 | P04b, P06, P07, P13a | M3 |
| P10 | Authentication and sessions | L | P04b (checks 1, 6), P05, P07, P09, P13a | P08, P13, P14 | M3, M5 |
| P11 | Web frontend: parity UI (SSR, i18n, templates; reproduces the current DOM and flows) | XL | P08, P09, P10 | P13, P14 | M3-M5 |
| P12 | Mobile and PWA | M | P11 | P13, P14 | M6 |
| P13a | Outbound base: guarded HTTP client, mailer | S | P05 | P04b, P06, P07, P08, P09 | M3 |
| P13 | Integrations (everything else) | L | P08, P09, P13a | P10, P11, P12, P14 | M5, M6 |
| P14 | Data migration (tool and first verified real copy) | L | P07; census run by the owner | P08-P13 | M7 |
| P15 | Parity tests (continuous) | XL | P01 (harness), then every feature phase | all | all |
| P16 | Benchmarks | M | Go baseline: P01; Rust runs: P09 | all after P09 | all (s9 of doc 06) |
| P17 | Hardening | M | P10, P13, P14 | P15 | M7 |
| P18 | Release candidate (with the dry runs that need the whole app) | M | P12, P14, P15, P16, P17 | - | M7 |
| P19 | Cutover and rollback | M | P18 | - | M7 |
| P20 | Redesign skin: direction A "Calma" (07, 08), after cutover; P03 gates P20, not P11 (OQ-09 decided 2026-12-20) | M | P19, P03 | - | after M7 |
| P21 | Phase B of the migration: forward-only data hardening (09 s2.2). By default it runs **before** P20 (ids are not an order) | M | P19 (Phase A closed) | - (never in one release with P20) | after M7 |

**Sizes changed by the Rust decision** (judgement, not measured):

| Phase | Before | Now | What went away |
|---|---|---|---|
| P04 | L | S + M | toolchain build, helper prototypes, most spikes |
| P05 | L | M | hand-written crypto, JSON, multipart, CSV, inflate and QR code: crates do them |
| P06 | XL | L | proof work; the rules and their vectors stay |
| P09 | L | M | hand-written HTTP parser, worker pool, router |
| P10 | XL | L | hand-written TOTP, CBOR/COSE, JWT; the flows and their test matrix stay |
| P13a | M | S | TLS and signature services and their protocol |
| P13 | XL | L | service sandboxing and packaging, hand-written push encryption and image service |
| P17 | L | M | review of foreign-code contracts, separate builds of helper libraries |

The others keep their size, because their bulk is not the language: P07 is the SQL of 56 tables, P11 about 100 templates and 237 routes, P14 the gates and dry runs, P15 the scenarios.

## 3. Milestones and reconciliation with doc 04 (M0-M7)

| New | Name | Reached when | Doc 04 |
|-----|------|--------------|--------|
| MS-0 | **Walking skeleton** | P04a: the Rust binary serves the Today page from a `perf/gen` file and its numbers equal the oracle's (section 4) | inside M0 |
| MS-1 | **Spikes complete** | P04b: the six checks of `15` have a written answer; the stack table is confirmed or changed with the owner | M0 gate |
| MS-2 | Domain rules | P05 and P06 for P0 rules: golden vectors bit-exact, or the difference is in the deviation register | M1 |
| MS-3 | Persistence | Opens a copy of a real-shape snapshot, repository suites green | M2 |
| MS-4 | Server and shell | Login, session, CSRF, rate limit, i18n, static, `/healthz`, layout | M3 |
| MS-5 | P0 features | G4-G11 parity rows green | M4 |
| MS-6 | P1 features | P1 parity rows green | M5 |
| MS-7 | P2 features, PWA, integrations | P2 rows green or waived (OQ-35) | M6 |
| MS-8 | Release candidate | 50/50 parity, deviation register signed, reproducible image by digest | start of M7 |
| MS-9 | Cutover and rollback window closed | Phase A closed (doc 09 s2.2) | end of M7 |
| MS-10 | Redesign released | P20: direction A on every page, behaviour unchanged | after M7 |
| MS-11 | Phase B done | P21: constraints in the schema, secrets re-sealed, MG-11 green; by default reached before MS-10 | after M7 |

## 4. The walking skeleton (P04a, MS-0)

**Slice:** the read-only **Today page** (`GET /`) for one fixed synthetic user, served by a Rust binary from a SQLite file made by `perf/gen`, compared with the Go oracle on the same data.

Scope (everything is deliberately small):
- The Cargo workspace of `15` in `rust/`: `nutreek-domain`, `nutreek-store`, `nutreek-web`, `nutreek`; the pinned `rust-toolchain.toml`; a CI job with the four checks of `15`, for amd64 and arm64.
- `nutreek-domain`: only the rules the page shows: macros and kcal per meal and per day, workout kcal, targets, rounding.
- `nutreek-store`: opens the file read-only (`mode=ro`) and has only the queries of the page. The page never creates a plan row, unlike Go, so the week shown must exist in the file (it does: `perf/gen` plans the current week).
- `nutreek-web`: `GET /` and `GET /healthz`, with an `askama` template that keeps the Go markup, classes and CSS. No sign-in: the user id comes from the configuration, so the container port is published on the host's loopback address only.
- Static musl binary in a distroless image, for both architectures (OQ-01).

Not in it: writes, login, sessions, CSRF, HTMX fragments, other pages, outbound calls.

The comparison:

```bash
day=$(date -u +%F)     # both apps then need no fake clock (oracle/notes/s-t2-clock.md)
go run ./perf/gen --seed 1 --profile small --now "$day" --out <dir>/perf.db --secrets <dir outside the repo>/users.tsv
```

Each app gets its own copy of the file, because the Go app writes (its session, for one). Go is the image pinned in `oracle/README.md`, and the script signs in as `oracle/smoke/smoke.sh` does. Both run in UTC; a run that crosses midnight is repeated.

Acceptance:
1. The container serves `/` for the synthetic user, and `/healthz` answers as in Go.
2. One script starts both apps and compares the texts of the page: kcal and macros per meal and per day, targets, what is left. **All equal.** A difference stops MS-0 until it is fixed or the owner has accepted it in `contract/deviations.md`.
3. The macro and workout vectors of `oracle/gen` pass in `cargo test`, **bit for bit** on the `f64` values. The page shows only rounded numbers, so this is where raw values are compared.
4. The checksum of the Rust app's file is the same before and after the run.
5. A short report with measured numbers: hours spent, build time, image size, memory, p50 latency (no thresholds).

Done when all five hold and the owner has seen the page. The DOM differences found on the page are input for check 2.

## 5. Dependency graph

```mermaid
flowchart TD
    P00[P00 Audit - done]
    P01[P01 Specs, contracts, oracle tooling - done]
    P02[P02 Architecture review, decision freeze - in progress]
    P03[P03 Design system and prototypes]
    P04a[P04a Walking skeleton - MS-0]
    P04b[P04b Spikes - MS-1]
    P05[P05 Core foundations]
    P06[P06 Nutrition logic]
    P07[P07 Persistence]
    P08[P08 Application services]
    P09[P09 HTTP server and API]
    P10[P10 Auth and sessions]
    P11[P11 Web frontend]
    P12[P12 Mobile and PWA]
    P13a[P13a Outbound base: HTTP client, mailer]
    P13[P13 Integrations]
    P14[P14 Data migration]
    P15[P15 Parity tests - continuous]
    P16[P16 Benchmarks]
    P17[P17 Hardening]
    P18[P18 Release candidate]
    P19[P19 Cutover and rollback]
    P20[P20 Redesign, direction A]
    P21[P21 Phase B, data hardening]

    P00 --> P01
    P00 --> P02
    P00 --> P03
    P01 --> P04a
    P02 --> P04a
    P04a --> P04b
    P04a --> P05
    P04b --> P06
    P01 --> P06
    P05 --> P06
    P05 --> P07
    P04b --> P07
    P05 --> P09
    P06 --> P08
    P07 --> P08
    P09 --> P10
    P07 --> P10
    P05 --> P10
    P04b --> P10
    P13a --> P10
    P05 --> P13a
    P08 --> P11
    P09 --> P11
    P10 --> P11
    P11 --> P12
    P08 --> P13
    P09 --> P13
    P13a --> P13
    P07 --> P14
    P01 --> P15
    P08 --> P15
    P11 --> P15
    P12 --> P15
    P13 --> P15
    P01 --> P16
    P09 --> P16
    P10 --> P17
    P13 --> P17
    P14 --> P17
    P12 --> P18
    P15 --> P18
    P16 --> P18
    P17 --> P18
    P14 --> P18
    P18 --> P19
    P19 --> P20
    P03 --> P20
    P19 --> P21
```

**Critical path from here** (longest chain of graph edges, by size class): P02 -> P04a (S) -> P05 (M) -> P06 (L) -> P08 (L) -> P11 (XL) -> P12 (M) -> P15 -> P18 (M) -> P19 (M). P15 is XL in total but runs along the whole project: only what is left of it after P12 lies on the path.

- Three chains tie between P05 and P11, each L + L: P06 -> P08, P07 -> P08 and P07 -> P10. P07 is on two of them, so a delay there costs most.
- P04b (M) runs beside P05 (M) and gates P06, P07 and P10: a late spike moves everything.
- P09 (M) and P13a (S) have slack against P07 on the way to P10. P13 (L) has slack against P11 and P12; P14 (L) and P17 (M) have more.
- Against the earlier plan the path is shorter by one size class in each of P05, P06 and P10, and the P04 work before P05 falls from L to S. P11 is now clearly the largest item before cutover.

**Runs in parallel (after MS-0):**
- P09 (HTTP) and P13a (outbound base) need only P05. P06 (rules) and P07 (persistence) also need their checks of P04b. The four are independent of each other.
- P10 (auth) runs beside P08; P11 waits for both.
- P03 (design) gates only P20, after the cutover.
- P20 and P21 do not depend on each other, but they are not released together; P21 goes first by default (see P21).
- P14 (migration tooling) needs P07 but not the application services; the dry runs that need the finished app are in P18.
- P15 (harness) and P16 (Go baseline) can go on from what P01 delivered; they block P18, not the feature phases.
- P13 (integrations) overlaps with P10, P11 and P12: it needs services, HTTP and P13a, not the pages.

**Blocks (hard stops):**
- MS-0 not reached: P04b and P05 do not start.
- A failed check of P04b blocks the phases that depend on it until the owner has chosen a way round it.
- Decided 2026-12-22 (`15`): amd64 and arm64 images (OQ-01), no mandatory reverse proxy (OQ-03, DV-14 withdrawn), work goes to the integration branch `feat/rust-rewrite` (OQ-57).
- Decided 2026-12-20: parity UI first (P11), redesign as P20 after cutover, so the DOM comparison with Go stays valid until then (OQ-09); direction A (OQ-10); SQLite in place (OQ-40, OQ-41; P07, P14).
- No P2 feature leaves P13 without a waiver or parity (OQ-35).

## 6. Phases

Each phase lists goals, tasks, dependencies, deliverables, acceptance tests, risks, done criteria and size.

### P00 Audit (done)
- **Goals:** know the Go app: features, rules, schema, routes, defects.
- **Tasks:** done: `01-current-state-audit.md`, `02-feature-inventory.md` (F-001..F-050, R-01..R-39), raw audits (domain, database, http-ui). `03-rattle-feasibility.md` stays as the record of that study.
- **Dependencies:** none. **Deliverables:** the documents above. **Acceptance:** n/a; open U-xx items were carried into P01.
- **Risks:** RK-30. **Done:** accepted as input. **Size:** S (done).

### P01 Specs, contracts and oracle tooling (done)
- **Goals:** turn the audit into checkable contracts; make the oracle runnable.
- **Delivered:** the specs in `specs/`, with the triage of the U-xx list and the errata of this plan; `contract/routes.tsv` (237 routes: the union of the configurations, no single one has all of them) and `contract/deviations.md`; the oracle pin (commit and image digest), the vector generator `oracle/gen`, the clock patch and the baseline of the Go suites (`oracle/notes/`); the synthetic dataset `perf/gen`; the smoke test; the census script `oracle/census`.
- **Left for later phases:** the vectors listed under "Not covered" in `oracle/README.md` (written by the phase that ports the function) and the owner's run of the census (OQ-02, OQ-41).
- **Dependencies:** P00. **Risks:** RK-30, RK-31, RK-39, RK-52. **Size:** M (done).

### P02 Architecture review and decision freeze (in progress)
- **Goals:** one consistent set of documents 04-15; the owner decisions that block P04 are taken.
- **Tasks:** record the Rust decision (`15`, done); record the owner's answers on arm64 (OQ-01), the reverse proxy (OQ-03) and the branch name (OQ-57) (done); adapt 04-14 to them.
- **Dependencies:** P00. **Deliverables:** reviewed docs, decision log.
- **Acceptance tests:** no document presents the earlier language, its proofs or its helper services as part of the plan, except `03` and entries marked closed; every question that blocks P04 has an owner answer or a dated deferral in `14`.
- **Risks:** RK-39, RK-56. **Done:** the adapted documents are reviewed and merged. **Size:** S.

### P03 Design system and prototypes
- **Goals:** direction A "Calma" (chosen, OQ-10) finalised as a token set and a component catalogue that SSR can implement; used for the redesign in P20, after cutover.
- **Tasks:** finalise direction A tokens (08 s2) and components (08 s4); static HTML prototypes of the core flows (Today, Add sheet, shopping, weight, household) in direction A; contrast test script; accessibility checklist (07 s8); decide OQ-11..15. B and C stay as reference only.
- **Dependencies:** P00 (and the mockups). **Deliverables:** token CSS, component CSS, prototype pages, a11y checklist.
- **Acceptance tests:** contrast unit test over the token table; axe-core run on prototypes in light and dark; CSS and JS budgets from 08 s6.
- **Risks:** RK-36. **Done:** owner approves prototypes; component list frozen for P20. **Size:** M. The walking skeleton does not use these tokens; it reproduces the current UI.

### P04 Walking skeleton (MS-0) and spikes (MS-1)
- **P04a (MS-0):** the slice of section 4.
- **P04b (MS-1):** the six checks of `15`, each a small test or program with a written answer, and the two smaller ones that `04` s9 gives to P04b (S11 router, S16 zone data):

| Check | How | Feeds | If it fails |
|---|---|---|---|
| 1. Passkeys stored by `go-webauthn` work with `passkey-auth` (first tried: `webauthn-rs`, three algorithms of ten) | credentials made on a Go test instance with a virtual authenticator, converted, then used to sign in; also the signature algorithms Go accepts | P10 | another library, or users register the passkey again (a deviation, owner) |
| 2. `askama` reproduces the DOM | the Today page of P04a through the Structural comparison of `10` s2.4; also values inside attributes, URLs and inline scripts, which Go escapes by context | P11 | another template engine |
| 3. Floating point equals the oracle | all numeric vectors of `oracle/gen`, bit for bit | P06 | a deviation per function, signed |
| 4. Go's random sequence | port of the generator in `specs/planner-adherence.md`, against the seeded planner vectors | P06 | OQ-34: invariants only |
| 5. `rusqlite` on a real database | copy of a real file (owner) or the `perf/gen` file until then: open, `integrity_check`, FTS5 search, write rows, then the pinned Go app opens it and reads them | P07, P14 | stop and decide (09 s3.1 item 7) |
| 6. `web-push` and `openidconnect` | a push with a VAPID key pair and a subscription made by Go; a sign-in against a mock provider configured with the current `NUTREEK_OIDC_*` variables; both, and `lettre`, connect only through the guarded client of `04` D-04 (S7) | P10, P13 | another crate |

  Checks 1 and 6 also confirm that these crates build into the static musl binary with the C libraries they may need, for amd64 and arm64.
- **Dependencies:** P01 (oracle, vectors), P02. **Deliverables:** the workspace, the comparison script, the MS-0 report, one short note per check.
- **Acceptance tests:** section 4 for MS-0; for MS-1, every check has a result that can be run again.
- **Risks:** RK-03, RK-06, RK-08, RK-18, RK-22, RK-27, RK-33, RK-56. **Done:** MS-0 shown; the six answers delivered; stack table of `15` confirmed or changed by the owner. **Size:** S (P04a) + M (P04b).

### P05 Core foundations (`nutreek-domain`)
- **Goals:** the pure utilities everything else needs.
- **Tasks:** ids and newtypes; civil date arithmetic (weeks, Monday rule); number, date and plural formats of `specs/formats.md`; parsing of numbers typed by users (Italian comma, `NaN` and infinities refused, DV-15); Accept-Language and the i18n catalogs; the sealed-value format of Go over `aes-gcm`; the address guard with the answers of DV-17 (R-24). CSV, inflate for the OFF dump and the QR code of the TOTP page (F-009) come from crates.
- **Dependencies:** P04a (workspace and conventions). **Deliverables:** modules, tests, vectors.
- **Acceptance tests:** display formats and parsers against oracle outputs; sealed values made by Go open and the reverse; guard vectors of DV-17; property tests on the parsers (no panic on any input).
- **Risks:** RK-07, RK-08, RK-15. **Done:** suites green in CI. **Size:** M.

### P06 Nutrition logic (`nutreek-domain`)
- **Goals:** every business rule R-01..R-39 (except R-24, done in P05) as a pure function, bit-exact with the oracle.
- **Tasks (in this order, by value and risk):** macros and units (R-01, 02, 11, 38), profile, BMR, TDEE (R-05..10), adherence and ranking (R-03, 04), shopping aggregation (R-14..17), planner generator (R-12, R-13, OQ-34), household (R-18, 19), premium, subscription, coach decision tables (R-20..22), OFF parsing (R-28, 29, 31, 32), recipe import parse (R-33), photo geometry (R-34), semver (R-35), demo schedule (R-37), reminders (R-23).
- **Dependencies:** P01 specs and vectors; P04b (checks 3, 4); P05. **Deliverables:** modules, the vectors still missing from `oracle/gen` for these rules.
- **Acceptance tests:** GV-* vectors bit-exact (hex bit patterns) on amd64 and arm64, property tests, exhaustive truth tables for gating, deviation register entries for every difference.
- **Risks:** RK-05, RK-06, RK-35. **Done:** every rule has vectors or a table test, all green (MS-2). **Size:** L.

### P07 Persistence (`nutreek-store`)
- **Goals:** reliable access to the SQLite file through `rusqlite`.
- **Tasks:** connections (one writer, N readers, calls kept off the async threads); row decoding that rejects non-finite floats; own migration runner on `schema_meta` that enforces the Phase A rule (doc 09 s2.3) and only reads `goose_db_version`; repositories for the tables, hand-written SQL; chunked `IN` lists; pragmas and start-up checks (FTS5, NOCASE, foreign keys on every connection); backup; single-instance lock (OQ-62).
- **Dependencies:** P04b (check 5), P05. **Deliverables:** crate, repository suites, baseline snapshot of the 57 migrations and the schema-equality test against it.
- **Acceptance tests:** FX-SQLite list (10 s10); schema equality; rule check MG-17; rows written by Go (timestamps, sealed values, push subscriptions, passkey JSON) read back unchanged; FTS parity corpus; cross-tenant matrix; N+1 and index findings measured (06).
- **Risks:** RK-18, RK-19, RK-33. **Done:** opens a copy of a real-shape snapshot, `integrity_check` clean (MS-3). **Size:** L.

### P08 Application services
- **Goals:** use-cases, independent of HTTP.
- **Tasks:** plan generation, shopping generation and merge, onboarding, week operations, week reminders (stored as `meals` rows, F-020), recipes, "move uses" of an ingredient (F-031), activity, settings, JSON export and week CSV export/import (F-037), premium gating, coach, household; injected clock and random source; transactions with documented ordering; decisions OQ-19, OQ-30, OQ-60.
- **Dependencies:** P06, P07. **Deliverables:** services and their tests on a temporary SQLite file.
- **Acceptance tests:** `ErrWeekNotEmpty => no write` style tests; DB-state diff scenarios (10 s4.4) for each service.
- **Risks:** RK-30, RK-38, RK-42. **Done:** P0 service scenarios green. **Size:** L.

### P09 HTTP server and API (`nutreek-web`, `nutreek`)
- **Goals:** the server shell on `axum` with Go's configuration and limits.
- **Tasks:** typed configuration of all `NUTREEK_*` variables with Go's defaults and refusals, start-up order and command line (`-healthcheck`, `-version`) (F-049); router with one guard type per kind of `routes.tsv`; body limits and timeouts (DV-11); panic answered as a 500 and logged; cookies; client address from trusted proxies; request log; security headers; compression; static files with the cache-bust hash; `/healthz`, and `/readyz` if OQ-62 accepts it; JSON API v1 and admin token endpoints; the build header that tells an open page about a new version; graceful shutdown (10 s, as Go); decisions OQ-58, OQ-62.
- **Dependencies:** P05. **Deliverables:** server crate, `routes.tsv` check.
- **Acceptance tests:** route-set equality per configuration; 404/405/trailing-slash behaviour copied from the corpus; slow-client test on the bare port; client address and cookie `Secure` with and without a proxy; a state-changing route without a guard fails a test; config table CF-config and the boot tests of F-049 (10 s3).
- **Risks:** RK-19, RK-28. **Done:** MS-4 part one. **Size:** M.

### P10 Authentication and sessions
- **Goals:** every identity feature of F-005..F-013 and F-042, F-043.
- **Tasks:** register, login, logout, session lifecycle, password change invalidation, password reset and recovery mail, TOTP, email code, recovery codes, CSRF, rate limit, API tokens, then passkeys (`passkey-auth`, after the source review of `spikes/passkeys.md`) and OIDC (`openidconnect`: state, nonce, PKCE); decisions OQ-18, OQ-20..23, OQ-32, OQ-33, OQ-59.
- **Dependencies:** P04b (checks 1, 6), P05, P07, P09; P13a for the mails and the OIDC requests. **Deliverables:** auth modules, auth test matrix (10 s6).
- **Acceptance tests:** SC-auth suite; timing ratio test; fixation test; passkey virtual-authenticator E2E; mock IdP matrix; Go-made hashes, tokens, passkeys and sealed values accepted (MG-token, MG-05).
- **Risks:** RK-08, RK-32, RK-33, RK-37. **Done:** sessions and CSRF done for MS-4; the rest for MS-6/MS-7; external review scheduled (P17). **Size:** L.

### P11 Web frontend (`nutreek-web`: templates, i18n)
- **Goals:** SSR pages for all 237 routes with the same HX contract as Go.
- **Tasks:** about 100 `.html` files rewritten as `askama` templates, with an explicit answer for every place where Go escapes by context (attributes, URLs, inline scripts); view models; handlers per feature group; i18n catalogs and key-parity check; static assets and vendored JS unchanged (HTMX, SortableJS, Shepherd, zxing wasm), Tailwind 3.4.17; parity UI reproducing the current Go DOM, HTML structure and CSS classes (OQ-09; the direction A skin is deferred to P20, after cutover); the Italian URLs and redirects. The week import handler runs one import at a time: `export::read_week` searches the catalogue once for each name while it holds a read connection, and four large files at once would leave none for the other requests. The undo of a merge of the shopping list takes its token out of the session in the write transaction that undoes (specs/shopping.md, R-16). The scripts carry behaviour that must keep working on the new pages: guided tour (F-033), keep-awake (F-036), drag-and-drop reorder (F-020, F-027), shopping search, sections and swipe (F-027), zoom, marquee, form reset and new-version notice (F-001).
- **Dependencies:** P08, P09, P10. **Deliverables:** templates, handlers, golden-page corpus.
- **Acceptance tests:** DOM compare per route and scenario against the oracle (10 s2.4); PR-escape (10 s6); E2E journeys (register, plan a week, shopping list, weight, water) plus E2E-09 to E2E-12 (tour, shopping and keep-awake, zoom/marquee/reset, new version); a11y gate in CI.
- **Risks:** RK-22, RK-26, RK-36. **Done:** P0 pages parity-green (MS-5), P1 pages (MS-6). **Size:** XL.

### P12 Mobile and PWA
- **Goals:** installable, offline-tolerant behaviour with unchanged queue contracts.
- **Tasks:** dynamic manifest, service worker and caching plan (07 s7), offline queues with replay auth (OQ-17), update flow, install prompts, mobile layouts and navigation (07 s3), push subscription client side; Lighthouse and a11y checks.
- **Dependencies:** P11. **Deliverables:** manifest, `sw.js`, offline tests.
- **Acceptance tests:** offline E2E with the service worker; stale CSRF token replay; Lighthouse a11y >= 95; budgets from 08 s6.
- **Risks:** RK-37. **Done:** F-041 parity row green. **Size:** M.

### P13a Outbound base (HTTP client, mailer)
- **Goals:** the outbound pieces that authentication needs, before P10.
- **Tasks:** one HTTP client on `rustls` that checks the address it actually dials, redirects included, with the guard of P05 per destination class (04 D-04: private hosts configured by the operator allowed with a warning), deadlines and size limits; mailer on `lettre` (starttls, tls, none). `lettre`, and later `openidconnect` and `web-push`, connect only through this client, and guarded destinations ignore `HTTPS_PROXY` (04 D-04, S7).
- **Dependencies:** P05. **Deliverables:** client and mailer modules.
- **Acceptance tests:** FX-TLS cases (expired, wrong host, self-signed); SMTP sink in the three modes; address matrix with a rebinding DNS fake; private issuer and SMTP host accepted.
- **Risks:** RK-08, RK-15, RK-27. **Done:** a reset mail reaches the sink and the address matrix is green. **Size:** S.

### P13 Integrations
- **Goals:** all other outbound and background features.
- **Tasks:** OFF client, dump (streamed, never the whole file in memory), delta and reconciler; Web Push to the subscriptions that already exist; recipe import; HTTP store plugins, the built-in stores as in-process modules, sealed tokens; update checker; photo pipeline (`image`, `kamadak-exif`, limits on size and pixels, one decode at a time); schedulers including backups (off by default, OQ-25); demo build; decisions OQ-24, OQ-26, OQ-43.
- **Dependencies:** P08, P09, P13a; check 6 for push. **Deliverables:** integration modules, demo image.
- **Acceptance tests:** FX-image, GV-inflate, mock OFF, push service, recorded store answers; scheduler decisions as table tests with a fake clock.
- **Risks:** RK-21, RK-25, RK-41. **Done:** P1 integrations in MS-6, P2 in MS-7. **Size:** L.

### P14 Data migration (`nutreek-migrate`)
- **Goals:** a verified, reversible migration tool, tried once on a real copy. The rehearsals that need the finished app belong to P18.
- **Tasks:** read the census (OQ-41), which also records the actual goose version; the step that brings a file below 57 to 57 with the pinned Go image (09 s15.1 step 2a), tried on the copy; in-place `migrate` of the same file after a mandatory verified backup, forward-only migrations under the one Phase A rule (09 s2.3), no existing value rewritten, compat window (OQ-40 decided 2026-12-20; `import` through `ATTACH` into a fresh file is the documented fallback only, and only there are timestamps normalised), `verify` gates, `export-go`; sealed-value check; backup tool and manifest; dry-run steps D1-D5; drift check against the oracle schema; decisions OQ-37..39.
- **Dependencies:** P07; census data and a copy approved by the owner. **Deliverables:** tool, reports of the first real copy, runbook draft.
- **Acceptance tests:** the MG tests that need no new app (10 s9: MG-01 to MG-05, MG-08 to MG-10, MG-13, MG-15 to MG-17), and MG-19 only if the Option E fallback is used; every "In place" gate green on the synthetic snapshot and on one real copy; the pinned Go image starts on the `export-go` file and on a migrated copy.
- **Risks:** RK-32, RK-33, RK-34, RK-53. **Done:** the tool is complete and **one** backup of the real database, on the owner's machine, has been migrated and verified (D1-D5 green). **Size:** L.

### P15 Parity tests (continuous)
- **Goals:** the evidence for "feature parity" and for "no unsigned deviation".
- **Tasks:** corpus recorder and replayer, normaliser, DOM and JSON compare, DB-state diff, parity matrix status generated from CI, configuration profiles (CF-xx, pairwise), characterisation tests of the old app first (premium, API, coach), nightly runs, divergence register process, shadow GET replay on copies (optional).
- **Dependencies:** P01 harness; grows with P08, P11, P13. **Deliverables:** corpus, matrix, nightly report.
- **Acceptance tests:** route sweep (237 x valid/invalid); about 400 scenarios on every nightly; 50/50 rows `Done` or waived; `new-bug` count zero.
- **Risks:** RK-30, RK-31, RK-52, RK-58. **Done:** all P0 `Done`, all P1 at least `Parity`, P2 `Parity` or waived. **Size:** XL (spread over the whole project).

### P16 Benchmarks
- **Goals:** measured comparison with Go, decisions on thresholds after the baseline.
- **Tasks:** Go G0/G1/G2 baseline (06 s3) on the `perf/gen` dataset, harness; Rust runs from P09 on (quick profile on every merge after MS-4); owner thresholds (OQ-53); optional live read-only timings (OQ-55).
- **Dependencies:** P01 (baseline), P09 onward. **Deliverables:** reports per milestone from MS-3, status of the hypotheses of `06`.
- **Acceptance tests:** harness noise band measured by repeated Go runs; correctness guard (DOM hash) green on each scenario.
- **Risks:** RK-20, RK-53. **Done:** final report with thresholds met or accepted by the owner. **Size:** M.

### P17 Hardening
- **Goals:** reduce the residual risk before users depend on it.
- **Tasks:** long fuzz runs on the parsers of user and remote text; `cargo deny` and advisories clean; external review of the outbound guard, sealed values, session and CSRF design, passkey and OIDC code; penetration test on staging with synthetic data; soak and crash-recovery tests (`SIGKILL` of the app); resource limits sized from PF tests; backup and restore drills; CSP and HSTS decision (OQ-31).
- **Dependencies:** P10, P13, P14. **Deliverables:** review reports, fixed findings, hardened compose file.
- **Acceptance tests:** SC-* suite green nightly; no high/critical open finding; restore drill under the stated time.
- **Risks:** RK-08, RK-15, RK-27, RK-54. **Done:** review findings closed or accepted in writing by the owner. **Size:** M.

### P18 Release candidate
- **Goals:** a frozen, reproducible candidate.
- **Tasks:** feature freeze; dry-run steps D6-D10 of doc 09 s14 with the whole app (read-only comparison with Go, `export-go` round trip after real use, timings, failure injection, final run on a fresh backup), and MG-06, MG-07, MG-12, MG-14, MG-18 (it needs the backup scheduler and ten boots of the app); deviation register signed; release notes (schema, env); image digests for amd64 and arm64; staging parallel run on synthetic then copied data; operator docs (install, upgrade, rollback).
- **Dependencies:** P12, P14, P15, P16, P17. **Deliverables:** images by digest, signed register, runbook, documentation.
- **Acceptance tests:** 50/50 parity gate; full nightly green for a stated number of consecutive days; two dry runs in a row green, the last (D10) signed by the owner; performance thresholds met or accepted.
- **Risks:** RK-03, RK-05, RK-38, RK-42. **Done:** owner sign-off (MS-8). **Size:** M.

### P19 Cutover and rollback
- **Goals:** switch with a tested way back.
- **Tasks:** doc 09 s15 runbook: notice, bring the file to goose 57 with the pinned Go image and check it (step 2a), stop Go, backup and verify, **migrate in place and verify against the backup**, start the new app, smoke script, open to users; rollback tiers R0-R3; Phase A compat window with `export-go`; close Phase A with a final snapshot; archive the Go database and image; decide the fate of the Go app.
- **Dependencies:** P18. **Deliverables:** executed runbook, closing note.
- **Acceptance tests:** smoke script green; `/healthz` ok, and `/readyz` if it exists (OQ-62); error log clean for the first day; rollback rehearsal (R1 and R2) performed before the real cutover.
- **Risks:** RK-32, RK-34, RK-40. **Done:** Phase A closed with owner sign-off (MS-9). **Size:** M.

### P20 Redesign: direction A "Calma" (after cutover)
- **Goals:** the new look and navigation of 07 and 08 on a system whose behaviour is already equal to Go.
- **Tasks:** token and component CSS of P03 in the templates; pages in the order of 07; every action of the parity UI stays reachable (checklist per page against the route table); the CSP change (11 s2.2) may be done in the same phase but as a separate change; new baselines for the DOM comparison, taken from the parity build (10 s2.4).
- **Dependencies:** P19 (Phase A closed, or the owner's agreement to start during the window: templates do not touch the data), P03. No dependency on P21, which goes first by default. **Deliverables:** restyled pages, screenshots per state, updated divergence register.
- **Acceptance tests:** route and action coverage equal to the parity build, all E2E journeys, axe-core and contrast tests in light and dark, budgets of 08 s6.
- **Risks:** RK-26, RK-36. **Done:** owner approval per page group (MS-10). **Size:** M.

### P21 Phase B: forward-only data hardening (after Phase A is closed)
- **Goals:** the changes that Go could not read or run on, held back by the Phase A rule (09 s2.2, s2.3).
- **Order:** starts only when Phase A is closed, and by default comes before P20, because it closes known security gaps (the VAPID key in clear, the key without a KDF). If P20 already started during the window, the page group in progress is released first, then P21. The two never share a release, so a fault has one possible cause.
- **Tasks, each its own migration or command and its own release step:** (1) table rebuilds for the foreign-key actions of DEF-02..04, with the policy of OQ-29; `foreign_keys` is switched off outside the transaction, because the pragma does nothing inside one; (2) unique index on `lower(email)` (DEF-39), after a duplicate census; (3) Argon2id, then `reseal` of plugin tokens and TOTP secrets to the envelope `nk1`, and sealing of the VAPID private key in the same step (09 s7.2, 11 s2 rows 10 and 11); (4) password re-hash to Argon2id at the next successful login, with both formats verified (OQ-36, 11 s4.2); (5) the new CHECKs and the removal of legacy columns (09 s2.2).
- **Backup:** the closing `export-go` snapshot of P19 exists; a new verified backup is taken before each of tasks 1 to 3 and before the release of task 4 (11 s6.1), and `NUTREEK_SECRET_KEY` is confirmed as saved apart from it.
- **Dependencies:** P19 (Phase A closed, MS-9); OQ-29, OQ-36. **Deliverables:** migrations, `reseal`, report per step.
- **Gates, first on a copy of the real file, then on the file:** `integrity_check` is `ok` and `foreign_key_check` returns 0 rows (violations that Phase A only reported are resolved first, 09 s11); row counts and checksums of the rebuilt tables are unchanged, and so are their indexes and triggers; 0 duplicate emails before the index; every sealed value that opened before opens after, 0 failures; a push to an existing subscription and a login with an old bcrypt hash work.
- **Acceptance tests:** MG-11; MG-13 for the new migrations; restore drill from the backup of each step.
- **Risks:** RK-08, RK-33, RK-34. Rollback is tier R3 (09 s15.2): newest backup and fix forward; going back to Go loses the writes since sign-off. **Done:** all gates green and owner sign-off (MS-11); re-hash goes on as users log in. **Size:** M.

## 7. What can be shown when

| Milestone | Demo |
|-----------|------|
| MS-0 | The Today page from the Rust binary beside the Go one, same data, same numbers |
| MS-1 | A passkey made in Go signing in to Rust; one database file opened by both apps in turn; the six answers |
| MS-4 | Login, CSRF, session, language switch, `/healthz` |
| MS-5 | Plan a week, shopping list, log weight and water on the Rust build, DOM-compared with Go |
| MS-8 | Parallel run on copied data with an empty list of unsigned deviations |

## 8. Notes on ordering choices
- The skeleton reads a real SQLite file and renders a real template, so the two boundaries that matter most for parity (P07, P11) are touched in the first days.
- Auth (P10) depends on the mailer and the HTTP client; they are therefore in P13a, not in P13.
- Benchmarks are cheap to start (a Go baseline needs no Rust code) and expensive to start late.
- Migration tooling (P14) starts when the schema layer exists; the owner can run the census (OQ-41) at any time, and an early run is better, because its result can change the accepted formats.
