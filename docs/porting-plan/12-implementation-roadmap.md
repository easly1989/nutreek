# 12 - Implementation roadmap

Status: draft, needs owner review. No calendar dates: the documents so far (04 s9) refuse estimates, and there is one maintainer. Sizes are S (days of focused work), M (a few weeks), L (a couple of months), XL (several months), as ordering aids only. "Parallel" below means "independent, can be interleaved", not "staffed in parallel".

Premise (owner decision, not re-argued): full rewrite in Rattle + AnTT, FFI accepted, feature parity mandatory before cutover, the Go app stays the oracle. Risk ids `RK-nn` are in `13-risk-register.md`, open questions `OQ-nn` in `14-open-questions.md`.

Correction folded in: Rattle `std` cannot spawn processes, so the helpers `nt-tls` and `nt-native` are sibling services started and restarted by the container supervisor and reached over Unix domain sockets with a framed protocol (doc 04 D-18). Phases below that touch helpers say so.

## 1. Principles

1. **Showcase first.** The first milestone (MS-0) is a vertical slice that can be shown and compared with the oracle, before the long tail of spikes.
2. **Go/no-go gates are explicit.** MS-0 and MS-1 can end the project or change scope (doc 04 kill criteria, OQ-06).
3. **The oracle drives everything.** The parity harness (P15) starts in P01 and grows with every phase; no feature is done without its tests.
4. **One change at a time.** Parity before redesign, redesign before new features (OQ-09); data moves at cutover and nothing else changes.
5. **Proofs are a gate, not a phase.** Every implementation phase includes its contracts, proofs and axiom review; clean-cache proof builds run in CI from the start.

## 2. Phase summary

| Id | Phase | Size | Depends on | Runs in parallel with | Doc 04 milestone |
|----|-------|------|-----------|-----------------------|------------------|
| P00 | Audit | S, done | - | - | input |
| P01 | Specs, contracts and oracle tooling | M | P00 | P02, P03 | M0 (part) |
| P02 | Architecture review and decision freeze | S | P00 | P01, P03 | M0 (part) |
| P03 | Design system and prototypes | M | P00 | P01, P02, P04 | (not in 04) |
| P04 | PoC (MS-0) and spikes (MS-1) | L | P01 (partly), P02 | P03 | M0 |
| P05 | Core foundations (shared, time, text, crypto, SSRF predicate) | L | P04a (MS-0) | P03, P04b | M1 |
| P06 | Nutrition logic (domain rules) | XL | P01, P04b (MS-1), P05 | P07, P09, P13a | M1 |
| P07 | Persistence | L | P04b (S6), P05 | P06, P09, P13a | M2 |
| P08 | Application services | L | P06, P07 | P09, P10, P13a | M4 |
| P09 | HTTP server, router and API | L | P04b (S5, S11), P05 | P06, P07, P13a | M3 |
| P10 | Authentication and sessions | XL | P04b, P05, P07, P09, P13a (mailer, TLS client, signature checks) | P08, P13, P14 | M3, M5 |
| P11 | Web frontend: parity UI (SSR, i18n, templates; reproduces the current DOM and flows) | XL | P08, P09, P10 | P13, P14 | M3-M5 |
| P12 | Mobile and PWA | M | P11 | P13, P14 | M6 |
| P13a | Outbound base: `nt-tls` and `nt-native` clients, HTTP client, mailer | M | P04b, P05 | P06, P07, P08, P09 | M3 |
| P13 | Integrations (everything else) | XL | P08, P09, P13a | P10, P11, P12, P14 | M5, M6 |
| P14 | Data migration (tool and first verified real copy) | L | P07; census from P04b | P08-P13 | M7 |
| P15 | Parity tests (continuous) | XL | P01 (harness), then every feature phase | all | all |
| P16 | Benchmarks | M | baseline: P01; Rattle runs: P09 | all after P09 | all (s9 of doc 06) |
| P17 | Hardening | L | P10, P13, P14 | P15 | M7 |
| P18 | Release candidate (with the dry runs that need the whole app) | M | P12, P14, P15, P16, P17 | - | M7 |
| P19 | Cutover and rollback | M | P18 | - | M7 |
| P20 | Redesign skin: direction A "Calma" (07, 08), after cutover; P03 gates P20, not P11 (OQ-09 decided 2026-12-20) | M | P19, P03 | - | after M7 |
| P21 | Phase B of the migration: forward-only data hardening (09 s2.2). By default it runs **before** P20 (ids are not an order) | M | P19 (Phase A closed) | - (never in one release with P20) | after M7 |

## 3. Milestones and reconciliation with doc 04 (M0-M7)

| New | Name | Reached when | Doc 04 | Doc 03 spikes involved |
|-----|------|--------------|--------|------------------------|
| MS-0 | **Showcase PoC** | Today view slice runs in a container, proofs pass in a clean build, numbers equal the oracle (section 4) | inside M0 | S1, S3, S5 (subset), S6 (read-only subset) |
| MS-1 | **Go/no-go: spikes complete** | All spikes green, or the owner has been told which assumption fails and has chosen scope | M0 gate | S1-S9 (03) and S10-S18 (04) |
| MS-2 | Pure core proved | P05 and P06 for P0 rules: proved or explicitly reclassified | M1 | S3 data reused |
| MS-3 | Persistence | Opens a copy of a real-shape snapshot, repository suites green | M2 | S6 |
| MS-4 | Server and shell | Login, session, CSRF, rate limit, i18n, static, `/healthz`, layout | M3 | S5, S11, S15 |
| MS-5 | P0 features | G4-G11 parity rows green | M4 | - |
| MS-6 | P1 features | P1 parity rows green | M5 | S7, S8 |
| MS-7 | P2 features, PWA, integrations | P2 rows green or waived (OQ-35) | M6 | S7, S8, S13 |
| MS-8 | Release candidate | 50/50 parity, deviation register signed, clean-cache proof build | start of M7 | - |
| MS-9 | Cutover and rollback window closed | Phase A closed (doc 09 s2.2) | end of M7 | - |
| MS-10 | Redesign released | P20: direction A on every page, behaviour unchanged | after M7 | - |
| MS-11 | Phase B done | P21: constraints in the schema, secrets re-sealed, MG-11 green; by default reached before MS-10 | after M7 | - |

Spikes from 03 and 04 sit in P04: S1 toolchain, S2 cached toolchain, S3 pure function (proof effort and 10,000-vector differential), S4 process boundary (**only relevant to Option C; skipped for the chosen design**), S5 verified parser, S6 SQLite FFI + FTS5 + axioms, S7 outbound TLS via helper, S8 crypto vectors, S9 fork policy; 04 adds S10 helper IPC (Unix sockets, which std has, and supervisor wiring), S11 behaviour of the socket timeouts, S12 proxy, S13 crypto library, S14 RNG, S15 signals, S16 time zones, S17 goose, S18 SCS payload. Doc 06 adds S19 (allocation counting); doc 10 adds S-T1..S-T6.

## 4. The showcase PoC (MS-0)

**Slice:** a login-less, read-only **Today view** for a fixed synthetic user, served over HTTP by a Rattle binary, with the day's macros and kcal computed by proved Rattle functions, compared with the Go oracle.

Scope (everything is deliberately small):
- Toolchain in a container with the Docker default seccomp profile (S1); a pinned toolchain image exists (S2 first cut).
- `nt_domain::macros` subset: per-serving and per-meal macro and kcal computation with contracts, `round_half_away`, `RoundTo`, proved total or never-panics as the spec says, 10,000+ vector differential against the oracle generator, bit patterns compared (S3).
- A minimal HTTP/1.1 request parser proved total on arbitrary bytes plus a thread-pool server on `std::net::tcp` (S5 subset); `GET /today` and `GET /healthz` only.
- Read-only SQLite access through the FFI wrapper to a synthetic database made by the Go migrations (S6 subset): open `mode=ro`, a handful of prepared statements, axioms printed and reviewed. **Fallback tier** if S6 is not green in time: the same page from a checked-in fixture, with the failure reported (OQ-08).
- The page reproduces the current Go markup and CSS (parity UI; the direction A skin comes in P20); HTML built through the typed `Html` builder.
- Compose file with the reverse proxy in front (S12 first cut). No helper services yet; the `nt-native` ping op is added only if S10 is cheap.

Acceptance:
1. `docker compose up` serves `/today` for the synthetic user; `/healthz` returns the Go contract.
2. A script runs the Go oracle on the same synthetic snapshot (fixed clock, fixed seed, scripted login as a synthetic user), extracts the same numbers (per meal and per day macros, kcal, remaining targets) and compares them with the Rattle page: **bit-exact on the f64 values, equal after rounding on the displayed text**. DOM equality is not required in the PoC (OQ-09).
3. The release build passes with proofs from a clean cache; the printed `verdict.axioms` is committed as `axioms.lock`; the `proved = False` allow-list lists only the SQLite sys crate.
4. A hostile-input fuzz run of the parser (1M inputs) has zero aborts; `SIGKILL` and restart is recorded (RK-10).
5. A short report with measured numbers: proof effort in hours per function, build times, RSS, p50 latency for the slice (no thresholds).

Done when all five hold and the owner has seen the demo. A red item is not a failure of the report: it is a data point for MS-1 and the kill criteria (OQ-06).

## 5. Dependency graph

```mermaid
flowchart TD
    P00[P00 Audit - done]
    P01[P01 Specs, contracts, oracle tooling]
    P02[P02 Architecture review, decision freeze]
    P03[P03 Design system and prototypes]
    P04a[P04a PoC slice - MS-0]
    P04b[P04b Remaining spikes - MS-1]
    P05[P05 Core foundations]
    P06[P06 Nutrition logic]
    P07[P07 Persistence]
    P08[P08 Application services]
    P09[P09 HTTP server and API]
    P10[P10 Auth and sessions]
    P11[P11 Web frontend]
    P12[P12 Mobile and PWA]
    P13a[P13a Outbound base: TLS client, mailer]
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
    P04b --> P09
    P06 --> P08
    P07 --> P08
    P09 --> P10
    P07 --> P10
    P05 --> P10
    P04b --> P10
    P13a --> P10
    P04b --> P13a
    P05 --> P13a
    P08 --> P11
    P09 --> P11
    P10 --> P11
    P11 --> P12
    P08 --> P13
    P09 --> P13
    P13a --> P13
    P07 --> P14
    P04b --> P14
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

**Critical path** (longest chain of graph edges, by size class): P00 -> P01 -> P04a (MS-0) -> P05 -> P06 -> P08 -> P11 -> P12 -> P15 -> P18 -> P19. A second chain has the same length up to P11 and is equally critical: P05 -> P07 -> P10 -> P11. P04b (MS-1) runs beside P05 and gates P06, P07, P09 and P13a, so a late spike moves everything. P13a (M) has slack against P07 and P09 on the way to P10. P13 -> P17 -> P18 is the next longest.

**Runs in parallel (after MS-1):**
- P06 (rules), P07 (persistence), P09 (HTTP) and P13a (outbound base) are independent of each other; each needs only P05 and the spikes of P04b.
- P10 (auth) runs beside P08; P11 waits for both.
- P03 (design) runs from the start and gates only P20, after the cutover.
- P20 and P21 do not depend on each other, but they are not released together; P21 goes first by default (see P21).
- P14 (migration tooling and census) needs P07 but not the application services; the dry runs that need the finished app are in P18.
- P15 (harness) and P16 (Go baseline) start in P01 and never stop; they block P18, not the feature phases.
- P13 (integrations) overlaps with P10, P11 and P12: it needs services, HTTP and P13a, not the pages.

**Blocks (hard stops):**
- MS-0 failing blocks P05 onward until the owner decides (OQ-06).
- MS-1 findings (toolchain, SQLite proof-checking, proof effort) can change P06-P10 scope.
- OQ-09 DECIDED 2026-12-20: parity UI first (P11), redesign afterwards as P20 after cutover; DOM comparison in P15 against Go stays valid until cutover. OQ-01/OQ-02 decided: x86-64 only, no arm64 CI runner or image. OQ-10 decided: direction A. OQ-40/OQ-41 decided: SQLite in place (P07, P14).
- OQ-04 (helper deployment shape) blocks the helper work in P04b, P13a and P13 and the packaging in P18.
- No P2 feature leaves P13 without a waiver or parity (OQ-35).

## 6. Phases

Each phase lists goals, tasks, dependencies, deliverables, acceptance tests, risks, done criteria and size.

### P00 Audit (done)
- **Goals:** know the Go app: features, rules, schema, routes, defects.
- **Tasks:** done: `01-current-state-audit.md`, `02-feature-inventory.md` (F-001..F-050, R-01..R-39), raw audits (domain, database, http-ui), `03-rattle-feasibility.md`.
- **Dependencies:** none. **Deliverables:** the documents above. **Acceptance:** n/a; open U-xx items are carried into P01.
- **Risks:** unread parts of the audit (RK-30). **Done:** accepted as input. **Size:** S (done).

### P01 Specs, contracts and oracle tooling
- **Goals:** turn the audit into checkable contracts; make the oracle runnable.
- **Tasks:** write one spec per rule family (05 s3) from `domain.md`, re-deriving the unread rules (OQ-48); `contract/routes.tsv` (237 routes: method, pattern, guard, demo flag); deviation register `deviations.md` with one numbering (OQ-52); oracle freeze (commit and image digest), fake-clock oracle build, vector generator (`oracle/gen`, bit patterns), synthetic dataset generator (06 s3.3); run the Go suites once (S-T6); schema ground truth (OQ-51); format and locale inventory (OQ-45); census request to the owner (OQ-02, OQ-41).
- **Dependencies:** P00. **Deliverables:** specs, `routes.tsv`, `deviations.md`, `oracle/` tools, synthetic snapshot, pinned oracle image.
- **Acceptance tests:** oracle starts from the pinned image on the synthetic snapshot and answers a scripted login; vector generator is deterministic (two runs, same hash); route count equals 237 (the union of the configurations: no single one has all 237, see `contract/README.md`).
- **Risks:** RK-30, RK-31, RK-39, RK-52. **Done:** specs reviewed; oracle reproducible; U-xx list triaged. **Size:** M.

### P02 Architecture review and decision freeze
- **Goals:** one consistent set of documents 04-14; the owner decisions that block P04 are taken.
- **Tasks:** review 04-14; apply the process-spawning correction everywhere (done in this pass for 04, 05, 06, 09, 10, 11); fix the doc inconsistencies in RK-39; take OQ-01, 03, 04, 05, 07, 08, 09.
- **Dependencies:** P00. **Deliverables:** reviewed docs, decision log.
- **Acceptance tests:** a grep for "child process" and "spawn" across the plan finds only the correction notes; the open-question list has an owner answer or a dated deferral for every question that blocks P04.
- **Risks:** RK-39, RK-56. **Done:** owner sign-off on the blocking questions. **Size:** S.

### P03 Design system and prototypes
- **Goals:** direction A "Calma" (chosen, OQ-10) finalised as a token set and a component catalogue that SSR can implement; used for the redesign in P20, after cutover.
- **Tasks:** finalise direction A tokens (08 s2) and components (08 s4); static HTML prototypes of the core flows (Today, Add sheet, shopping, weight, household) in direction A; contrast test script; accessibility checklist (07 s8); decide OQ-11..15. B and C stay as reference only.
- **Dependencies:** P00 (and the mockups). **Deliverables:** token CSS, component CSS, prototype pages, a11y checklist.
- **Acceptance tests:** contrast unit test over the token table; axe-core run on prototypes in light and dark; CSS and JS budgets from 08 s6.
- **Risks:** RK-36. **Done:** owner approves prototypes; component list frozen for P20. **Size:** M. The PoC does not use these tokens; it reproduces the current UI.

### P04 PoC (MS-0) and spikes (MS-1)
- **P04a (MS-0):** the slice of section 4. Spikes inside: S1, S2 (first cut), S3, S5 (subset), S6 (subset), S12 (first cut).
- **P04b (MS-1):** the rest: S2 (cached toolchain in CI), S5 full, S6 full (FTS5, axiom review), S7 outbound TLS through the helper, S8 crypto vectors, S9 fork policy, S10 helper IPC (framed protocol, Unix sockets and peer uid check, compose and s6 wiring, kill and restart), S11 timeouts and socket options, S13 crypto library, S14 RNG, S15 signals, S16 time zones, S17 baseline snapshot from the 57 migrations, S-T1..S-T5; census on a copy (OQ-41).
- **Dependencies:** P01 (oracle, vectors), P02 (decisions). **Deliverables:** PoC repo and report, reproducible toolchain image, spike reports with measured data, `axioms.lock`, helper prototypes (`nt-tls`, `nt-native` ping and one op each) running under compose.
- **Acceptance tests:** section 4 for MS-0; per-spike criteria in 03 s4 and 04 s9. Helper kill-and-recover test (FX-helper) green under compose.
- **Risks:** RK-01, RK-02, RK-04, RK-12, RK-13, RK-14, RK-16, RK-23, RK-56. **Done:** MS-0 shown; MS-1 report delivered; owner decision recorded on scope (OQ-06). **Size:** L.

### P05 Core foundations (`nt_shared`, `nt_time`, `nt_text`, `nt_crypto`, `blocked_ip` of `nt_domain`)
- **Goals:** the pure utilities everything else needs, proved.
- **Tasks:** ids and newtypes; civil date arithmetic; JSON, form, multipart, URL, `Html` and escape functions, Accept-Language, i18n loader, float parse and format; SHA, HMAC, HKDF, base32/64, bcrypt, AES-GCM, TOTP; CSV reader and writer; streaming inflate for the OFF dump; QR code encoder for the TOTP enrolment page (F-009); the framed-protocol codec of `nt_native_client`; the SSRF address predicate `blocked_ip` (R-24), a pure module of `nt_domain`, here because the egress module of P13a needs it.
- **Dependencies:** P04a (toolchain and conventions). **Deliverables:** crates with contracts, tests, vectors; fuzz corpora.
- **Acceptance tests:** known-answer vectors (RFC, NIST, Wycheproof-style); parser fuzz with zero aborts; escape postcondition proofs; float format/parse differential (10^7 samples); codec fuzz (truncated, oversized, wrong version); GV-ssrf vectors and the proof of `blocked_ip`; QR codes read back by an independent decoder.
- **Risks:** RK-04, RK-07, RK-08, RK-09, RK-24. **Done:** proofs pass in a clean build; ledger lists what is T instead of P. **Size:** L.

### P06 Nutrition logic (`nt_domain`)
- **Goals:** every business rule R-01..R-39 (except R-24, done in P05) as a pure function, proved where possible, bit-exact with the oracle.
- **Tasks (in this order, by value and risk):** macros and units (R-01, 02, 11, 38), profile, BMR, TDEE (R-05..10), adherence and ranking (R-03, 04), shopping aggregation (R-14..17), planner generator with the Go-compatible RNG (R-12, R-13, OQ-34), household (R-18, 19), premium, subscription, coach decision tables (R-20..22), OFF parsing (R-28, 29, 31, 32), recipe import parse (R-33), photo geometry (R-34), semver (R-35), demo schedule (R-37), reminders (R-23).
- **Dependencies:** P01 specs and vectors; P05; S3 data. **Deliverables:** crate, golden vectors in the repo, proof ledger.
- **Acceptance tests:** GV-* vectors bit-exact (hex bit patterns), property tests, exhaustive truth tables for gating, deviation register entries for every difference.
- **Risks:** RK-04, RK-05, RK-06, RK-35. **Done:** every rule marked "proof candidate: yes" is proved or reclassified in the ledger (MS-2). **Size:** XL.

### P07 Persistence (`nt_sqlite_sys`, `nt_store`)
- **Goals:** reliable access to the SQLite file with a reviewable axiom list.
- **Tasks:** extern block for the used subset of the SQLite API; safe wrapper (connection, statement, row decode that rejects non-finite floats); pool (one writer, N readers, leveled locks); own migration runner on `schema_meta` that enforces the Phase A rule (doc 09 s2.3) and only reads `goose_db_version`; repositories for the tables; chunked `IN` lists; pragmas and start-up checks (FTS5, NOCASE, foreign keys on every connection); backup via the online API; flock single-instance lock.
- **Dependencies:** P04b (S6, S17), P05. **Deliverables:** crates, `axioms.lock`, repository suites, schema-equality test (goose result vs the baseline snapshot).
- **Acceptance tests:** FX-SQLite list (10 s10); schema equality; rule check MG-17; rows written by Go (timestamps, sealed values, push subscriptions, passkey JSON) read back unchanged; FTS parity corpus; cross-tenant matrix; N+1 and index findings measured (06).
- **Risks:** RK-01, RK-18, RK-19, RK-28. **Done:** opens a copy of a real-shape snapshot, `integrity_check` clean (MS-3). **Size:** L.

### P08 Application services (`nt_app`)
- **Goals:** use-cases and ports, independent of storage and transport.
- **Tasks:** plan generation, shopping generation and merge, onboarding, week operations, week reminders (stored as `meals` rows, F-020), recipes, "move uses" of an ingredient (F-031), activity, settings, JSON export and week CSV export/import (F-037), premium gating, coach, household; ports for repositories, clock, mail, fetch, RNG; transaction scripts with documented ordering contracts.
- **Dependencies:** P06, P07. **Deliverables:** crate, in-memory fakes of ports, service tests.
- **Acceptance tests:** `ErrWeekNotEmpty => no write` style contracts; DB-state diff scenarios (10 s4.4) for each service; never-panics on all entry points.
- **Risks:** RK-30, RK-38, RK-42. **Done:** P0 service scenarios green on both fakes and SQLite. **Size:** L.

### P09 HTTP server and API (`nt_http`, REST v1)
- **Goals:** a total, bounded HTTP/1.1 server with typed routing.
- **Tasks:** typed configuration of all `NUTREEK_*` variables with Go's defaults and refusals, start-up order and command line (`-healthcheck`, `-version`) (F-049); request parser and response builder (CR/LF refused); worker pool and bounded accept queue; keep-alive; router with `Guard` types and the chi pattern forms in use; cookies; request log; security headers; static files with the cache-bust hash; `/healthz`, `/readyz`; JSON API v1 and admin token endpoints; the build header that tells an open page about a new version; graceful shutdown (10 s, as Go) if S15 allows.
- **Dependencies:** P04b (S5, S11, S15), P05. **Deliverables:** crate, `routes.tsv` check, fuzz corpus.
- **Acceptance tests:** route-set equality test; 404/405/trailing-slash behaviour copied from the corpus; hostile-input fuzz; slow-client behaviour through the proxy; mutating route without guard refused at construction; config table CF-config and the boot tests of F-049 (10 s3).
- **Risks:** RK-10, RK-11, RK-12, RK-19, RK-28. **Done:** MS-4 part one. **Size:** L.

### P10 Authentication and sessions (`nt_auth`)
- **Goals:** every identity feature of F-005..F-013 and F-042, F-043.
- **Tasks:** register, login, logout, session lifecycle, password change invalidation, password reset and recovery mail, TOTP, email code, recovery codes, CSRF, rate limit and client IP, API tokens, then passkeys (CBOR/COSE) and OIDC (state, nonce, PKCE, JWT checks), both with the full algorithm set of Go (ES, RS and PS with 256/384/512, EdDSA) verified through `nt-native`; decisions OQ-18..23, OQ-32, OQ-33.
- **Dependencies:** P04b, P05, P07, P09; P13a for the reset and code mails, the OIDC requests and the signature checks. **Deliverables:** crate, auth test matrix (10 s6).
- **Acceptance tests:** SC-auth suite; timing ratio test; fixation test; passkey virtual-authenticator E2E; mock IdP matrix; Go-made hashes, tokens and sealed values accepted (MG-token, MG-05).
- **Risks:** RK-08, RK-09, RK-13, RK-15, RK-32, RK-33, RK-37. **Done:** sessions and CSRF done for MS-4; the rest for MS-6/MS-7; external review scheduled (P17). **Size:** XL.

### P11 Web frontend (`nt_web`, templates, i18n)
- **Goals:** SSR pages for all 237 routes with the same HX contract as Go.
- **Tasks:** template generator (about 100 `.html` files to typed Rust-dialect code); view models; handlers per feature group; i18n catalogs and key-parity check; static assets and vendored JS unchanged (HTMX, SortableJS, Shepherd, zxing wasm); parity UI reproducing the current Go DOM, HTML structure and CSS classes (OQ-09; the direction A skin is deferred to P20, after cutover); the Italian URLs and redirects. The scripts carry behaviour that must keep working on the new pages: guided tour (F-033), keep-awake (F-036), drag-and-drop reorder (F-020, F-027), shopping search, sections and swipe (F-027), zoom, marquee, form reset and new-version notice (F-001).
- **Dependencies:** P08, P09, P10. **Deliverables:** generator, crate, golden-page corpus.
- **Acceptance tests:** DOM compare per route and scenario against the oracle (10 s2.4); E2E journeys (register, plan a week, shopping list, weight, water) plus E2E-09 to E2E-12 (tour, shopping and keep-awake, zoom/marquee/reset, new version); a11y gate in CI.
- **Risks:** RK-22, RK-26, RK-36. **Done:** P0 pages parity-green (MS-5), P1 pages (MS-6). **Size:** XL.

### P12 Mobile and PWA
- **Goals:** installable, offline-tolerant behaviour with unchanged queue contracts.
- **Tasks:** dynamic manifest, service worker and caching plan (07 s7), offline queues with replay auth (OQ-17), update flow, install prompts, mobile layouts and navigation (07 s3), push subscription client side; Lighthouse and a11y checks.
- **Dependencies:** P11. **Deliverables:** manifest, `sw.js`, offline tests.
- **Acceptance tests:** offline E2E with the service worker; stale CSRF token replay; Lighthouse a11y >= 95; budgets from 08 s6.
- **Risks:** RK-37. **Done:** F-041 parity row green. **Size:** M.

### P13a Outbound base (`nt_native_client`, HTTP client, mailer)
- **Goals:** the outbound pieces that authentication needs, before P10.
- **Tasks:** the ops of `nt-tls` (dial, STARTTLS upgrade) and the signature, ECDH and signing ops of `nt-native` made production-ready, with limits and `-healthcheck`; client side with deadlines, peer check, circuit breaker and degraded mode; egress module (the `blocked_ip` predicate of P05 applied per destination class, 04 D-04: operator-configured private hosts allowed with a warning); HTTP/1.1 client; mailer (SMTP state machine: starttls, tls, none).
- **Dependencies:** P04b (S7, S10, S13), P05. **Deliverables:** crates, helper binaries, first compose definition of both helpers.
- **Acceptance tests:** FX-TLS, FX-helper (kill, restart, impersonation), SMTP sink in the three modes, SSRF matrix with a rebinding DNS fake, private issuer and SMTP host accepted, known-answer vectors for the ten signature algorithms.
- **Risks:** RK-13, RK-14, RK-15. **Done:** a reset mail reaches the sink and a signature of each algorithm is checked through the helper. **Size:** M.

### P13 Integrations (`nt_integrations`, helper services)
- **Goals:** all other outbound and background features, with helpers under the supervisor.
- **Tasks:** seccomp, sandbox and no-network setup of the helpers, compose and s6 definitions (D-18); OFF client, dump (streaming inflate from P05, never the whole file in memory), delta and reconciler; Web Push (VAPID, RFC 8291) to the subscriptions that already exist; recipe import; HTTP store plugins, the built-in stores as in-process modules, sealed tokens; update checker; photo pipeline (rules in Rattle, codec in `nt-native`); schedulers (`nt_jobs`, D-12) including backups (off by default); demo build target.
- **Dependencies:** P08, P09, P13a. **Deliverables:** crates, helper images, compose files (V1) and the s6 image (V2).
- **Acceptance tests:** FX-image, FX-helper under V1 and V2 (degraded start included), GV-inflate, mock OFF, push service, recorded store answers; scheduler `decide` proofs.
- **Risks:** RK-13, RK-14, RK-15, RK-21, RK-25, RK-41. **Done:** P1 integrations in MS-6, P2 in MS-7. **Size:** XL.

### P14 Data migration (`nutreek-migrate`)
- **Goals:** a verified, reversible migration tool, tried once on a real copy. The rehearsals that need the finished app belong to P18.
- **Tasks:** census (OQ-41), which also records the actual goose version; the step that brings a file below 57 to 57 with the pinned Go image (09 s15.1 step 2a), tried on the copy; in-place `migrate` of the same file after a mandatory verified backup, forward-only migrations under the one Phase A rule (09 s2.3), no existing value rewritten, compat window (OQ-40 decided 2026-12-20; `import` through `ATTACH` into a fresh file is the documented fallback only, and only there are timestamps normalised), `verify` gates, `export-go`; sealed-value check; backup tool and manifest; dry-run steps D1-D5; drift check against the oracle schema; decisions OQ-37..39.
- **Dependencies:** P07; census data from P04b; owner-approved copy. **Deliverables:** tool, reports of the first real copy, runbook draft.
- **Acceptance tests:** the MG tests that need no new app (10 s9: MG-01 to MG-05, MG-08 to MG-10, MG-13, MG-15 to MG-17), and MG-19 only if the Option E fallback is used; every "In place" gate green on the synthetic snapshot and on one real copy; the pinned Go image starts on the `export-go` file and on a migrated copy.
- **Risks:** RK-32, RK-33, RK-34, RK-53. **Done:** the tool is complete and **one** backup of the real database, on the owner's machine, has been migrated and verified (D1-D5 green). **Size:** L.

### P15 Parity tests (continuous)
- **Goals:** the evidence for "feature parity" and for "no unsigned deviation".
- **Tasks:** corpus recorder and replayer, normaliser, DOM and JSON compare, DB-state diff, parity matrix status generated from CI, configuration profiles (CF-xx, pairwise), characterisation tests of the old app first (premium, API, coach), nightly runs, divergence register process, shadow GET replay on copies (optional).
- **Dependencies:** P01 harness; grows with P08, P11, P13. **Deliverables:** `contract/`, corpus, matrix, nightly report.
- **Acceptance tests:** route sweep (237 x valid/invalid); about 400 scenarios on every nightly; 50/50 rows `Done` or waived; `new-bug` count zero.
- **Risks:** RK-30, RK-31, RK-52, RK-58. **Done:** all P0 `Done`, all P1 at least `Parity`, P2 `Parity` or waived. **Size:** XL (spread over the whole project).

### P16 Benchmarks
- **Goals:** measured comparison with Go, decisions on thresholds after the baseline.
- **Tasks:** Go G0/G1/G2 baseline (06 s3), harness and dataset; Rattle runs from P09 on (quick profile on every merge after MS-4); the sweep of worker and pool sizes; proxy-included runs; owner thresholds (OQ-53); optional live read-only timings (OQ-55).
- **Dependencies:** P01 (baseline), P09 onward. **Deliverables:** reports per milestone from MS-3, hypothesis status H-P1..H-P8.
- **Acceptance tests:** harness noise band measured by repeated Go runs; correctness guard (DOM hash) green on each scenario.
- **Risks:** RK-20, RK-09, RK-53. **Done:** final report with thresholds met or accepted by the owner. **Size:** M.

### P17 Hardening
- **Goals:** reduce the residual risk before users depend on it.
- **Tasks:** 24 h fuzz runs, sanitizer builds of C libraries, axiom and wrapper review, supply-chain scan (`deps.lock`, OSV), external review of egress, crypto envelope, session and CSRF design, passkey and OIDC code; penetration test on staging with synthetic data; soak and crash-recovery tests (SIGKILL of app and of each helper); resource limits sized from PF tests; backup and restore drills; CSP and HSTS decision (OQ-31).
- **Dependencies:** P10, P13, P14. **Deliverables:** review reports, fixed findings, hardened compose and s6 configuration.
- **Acceptance tests:** SC-* suite green nightly; no high/critical open finding; restore drill under the stated time; start refuses on unsupported CPU or kernel (PL-02).
- **Risks:** RK-01, RK-08, RK-15, RK-27, RK-54. **Done:** review findings closed or accepted in writing by the owner. **Size:** L.

### P18 Release candidate
- **Goals:** a frozen, reproducible candidate.
- **Tasks:** feature freeze; dry-run steps D6-D10 of doc 09 s14 with the whole app (read-only comparison with Go, `export-go` round trip after real use, timings, failure injection, final run on a fresh backup), and MG-06, MG-07, MG-12, MG-14, MG-18 (it needs the backup scheduler and ten boots of the app); clean-cache proof build; `axioms.lock` and `proved = False` allow-list final; deviation register signed; release notes (schema, env, axioms); image digests; staging parallel run on synthetic then copied data; operator docs (install V1/V2, upgrade, rollback).
- **Dependencies:** P12, P14, P15, P16, P17. **Deliverables:** images by digest, signed register, runbook, documentation.
- **Acceptance tests:** 50/50 parity gate; full nightly green for a stated number of consecutive days; two dry runs in a row green, the last (D10) signed by the owner; performance thresholds met or accepted.
- **Risks:** RK-05, RK-38, RK-42. **Done:** owner sign-off (MS-8). **Size:** M.

### P19 Cutover and rollback
- **Goals:** switch with a tested way back.
- **Tasks:** doc 09 s15 runbook: notice, bring the file to goose 57 with the pinned Go image and check it (step 2a), stop Go, backup and verify, **migrate in place and verify against the backup**, start the stack (app, helpers, proxy), smoke script, open to users; rollback tiers R0-R3; Phase A compat window with `export-go`; close Phase A with a final snapshot; archive the Go database and image; decide the fate of the Go app.
- **Dependencies:** P18. **Deliverables:** executed runbook, closing note.
- **Acceptance tests:** smoke script green; `/healthz` and `/readyz` ok; error log clean for the first day; rollback rehearsal (R1 and R2) performed before the real cutover.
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
- **Tasks, each its own migration or command and its own release step:** (1) table rebuilds for the foreign-key actions of DEF-02..04, with the policy of OQ-29; `foreign_keys` is switched off outside the transaction, because the pragma does nothing inside one; (2) unique index on `lower(email)` (DEF-39), after a duplicate census; (3) Argon2id in `nt_crypto`, then `reseal` of plugin tokens and TOTP secrets to the envelope `nk1`, and sealing of the VAPID private key in the same step (09 s7.2, 11 s2 rows 10 and 11); (4) password re-hash to Argon2id at the next successful login, with both formats verified (OQ-36, 11 s4.2); (5) the new CHECKs and the removal of legacy columns (09 s2.2).
- **Backup:** the closing `export-go` snapshot of P19 exists; a new verified backup is taken before each of tasks 1 to 3 and before the release of task 4 (11 s6.1), and `NUTREEK_SECRET_KEY` is confirmed as saved apart from it.
- **Dependencies:** P19 (Phase A closed, MS-9); OQ-29, OQ-36. **Deliverables:** migrations, `reseal`, updated `axioms.lock` if it changes, report per step.
- **Gates, first on a copy of the real file, then on the file:** `integrity_check` is `ok` and `foreign_key_check` returns 0 rows (violations that Phase A only reported are resolved first, 09 s11); row counts and checksums of the rebuilt tables are unchanged, and so are their indexes and triggers; 0 duplicate emails before the index; every sealed value that opened before opens after, 0 failures; a push to an existing subscription and a login with an old bcrypt hash work.
- **Acceptance tests:** MG-11; MG-13 for the new migrations; restore drill from the backup of each step.
- **Risks:** RK-08, RK-33, RK-34. Rollback is tier R3 (09 s15.2): newest backup and fix forward; going back to Go loses the writes since sign-off. **Done:** all gates green and owner sign-off (MS-11); re-hash goes on as users log in. **Size:** M.

## 7. What can be shown when

| Milestone | Demo |
|-----------|------|
| MS-0 | Today view from Rattle in a container, numbers equal to the Go oracle, proof build and axiom list on screen |
| MS-1 | Helper services under compose surviving `SIGKILL`; SQLite FTS5 search through the wrapper; the go/no-go report |
| MS-4 | Login, CSRF, session, language switch, `/healthz` |
| MS-5 | Plan a week, shopping list, log weight and water on the Rattle build, DOM-compared with Go |
| MS-8 | Parallel run on copied data with an empty deviation list |

## 8. Notes on ordering choices
- Persistence (P07) is not on the PoC path except for a read-only subset, so a failure in S6 shows up early and cheaply.
- Auth (P10) depends on helpers and on the mailer; prototypes therefore belong in P04b and the production version in P13a, not in P13.
- Benchmarks are cheap to start (a Go baseline needs no Rattle code) and expensive to start late.
- Migration tooling (P14) starts when the schema layer exists, because the census (OQ-41) can change the accepted formats and the rest of the plan.
