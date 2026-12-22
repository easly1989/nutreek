# 06 - Performance strategy

Status: measurement plan for owner review. **No measurement has been taken. This document contains no performance numbers**; every figure below is a plan parameter (dataset size, repetitions, duration) or a number copied from the audit and labelled as such. Targets are hypotheses to be confirmed or refuted by the baseline, not promises.
Inputs: `01-current-state-audit.md`, `02-feature-inventory.md`, raw audits, `04-target-architecture.md`, `05-formal-verification-strategy.md`.

## 1. Goals and non-goals

Goals
1. Establish a trustworthy **Go baseline** before any Rattle code is benchmarked.
2. Run the **identical scenarios, dataset and environment** against the Rattle build.
3. Decide, with data, whether the Rattle build is acceptable for the owner's usage, find regressions early (milestones M2-M7), and find optimisations that are worth their proof cost.
4. Separate **language/runtime effects** from **language-independent fixes** (SQL, indexes, algorithms) so the rewrite is not credited with fixes Go could also get.

Non-goals: marketing numbers; benchmarks of the browser (JS, Tailwind); benchmarks against third-party sites (OpenFoodFacts, push services); load tests on the owner's live instance.

## 2. What is measured (metric catalogue)

| Metric | Definition | Tool / source (Go) | Tool / source (Rattle) |
|--------|-----------|--------------------|------------------------|
| Latency p50/p95/p99/max | per scenario, per status class, from intended send time (open loop) to last response byte | load driver | same driver |
| Time to first byte | per scenario | load driver | same |
| Throughput | completed requests/s; max sustainable rate = highest arrival rate with zero errors and p99 below an SLO threshold (threshold set from the Go baseline, not invented) | driver, stepped rate | same |
| Error rate | non-2xx/3xx where not expected, resets, timeouts, `database is locked` | driver + app logs | same |
| RSS steady and peak | `VmRSS`, `VmHWM` from `/proc/<pid>/status` sampled each second; cgroup `memory.peak` | `/proc`, cgroup | same (plus the helper services, listed separately) |
| CPU cost | user+sys CPU seconds per 1,000 requests (`/proc/<pid>/stat`, cgroup `cpu.stat`) | `/proc` | same, including helpers and, for the proxied setup, the proxy |
| Allocations | Go: allocations and bytes per request (handler benchmarks with `-benchmem`, plus `runtime/metrics` in a benchmark-only build); GC cycles and pause totals | Go tooling | NYV: needs a counting allocator or heap profiler (spike S19); until then only RSS growth |
| Threads, file descriptors | `/proc/<pid>/{status,fd}` | `/proc` | same |
| SQL work per request | statements executed, rows stepped, full-scan steps (`sqlite3_stmt_status` `FULLSCAN_STEP`, `VM_STEP`), writes per GET | counting wrapper around the SQL driver in a benchmark-only build; fall back to captured statements + `EXPLAIN QUERY PLAN` | counters inside the `nt_store` wrapper (no C callbacks, doc 04 D-02) |
| Payload | response body bytes identity and gzip (proxy), header bytes, HTML node count, number of subrequests of a page incl. static assets | driver | same |
| Start-up | time to first successful `/healthz`; with empty DB, with migrated DB (no-op), with first-start `VACUUM` of migration 0036, with large OFF table | script | script |
| Idle footprint | RSS after start and after 60 s idle | `/proc` | same |
| Crash recovery | time from `SIGKILL` to healthy (supervisor restart) | script | script |
| Build and image | image size, binary size, clean build time, incremental build time, proof time (Rattle) | CI logs | CI logs |
| Correctness guard | normalised response DOM hash per scenario equals the oracle's | driver | same; **any scenario with a mismatch is excluded from the comparison and reported** |

Statistics: percentiles are computed over raw samples (HDR-style histogram with microsecond precision), never averaged across runs; across repetitions report the **median of per-run percentiles with min-max**; a bootstrap confidence interval on the median ratio Rattle/Go; coefficient of variation per metric. p99 and max are reported only when a run holds enough samples for the percentile to mean something (plan: at least 10,000 samples per scenario per run, to be revisited after the pilot).

## 3. Go baseline plan

### 3.1 Build under test
- Go app at the **oracle commit** (the same commit used for the characterization corpus, doc 04 section 5), release flags as in the Dockerfile (`CGO_ENABLED=0`, version via ldflags, no race detector, no `-tags demo`), amd64, default `GOAMD64`. Record Go toolchain version, `GOMAXPROCS`, `GOGC`, `GOMEMLIMIT` (defaults unless the owner's compose sets them: ask).
- Three Go rows (so language-independent fixes are not attributed to Rattle):
  - **G0**: as shipped.
  - **G1**: G0 + SQL-level fixes that do not change observable behaviour (candidate list OC-03, OC-04, OC-05 below), kept in a benchmark worktree, never merged without the owner's say-so.
  - **G2** (optional): G1 + obvious algorithmic fixes from the audit (OC-01, OC-02, OC-06).
- The Rattle rows are measured against G0 for the headline and against G1/G2 for the fair comparison.

### 3.2 Environment
- Dedicated Linux x86-64 machine with AVX2 (needed by Rattle anyway), identical for every run. Record: CPU model and microcode, core/thread count, frequency governor (set to a fixed performance governor), SMT on/off, RAM, storage type and filesystem, kernel version, container runtime and version, cgroup limits (CPU quota, memory limit, pids), `vm.swappiness`, swap off.
- App container pinned to a CPU set and given the same memory limit in both rows; load driver pinned to a **different** CPU set; DB on the same filesystem. Two storage variants: tmpfs (isolates CPU and application cost) and the real filesystem class the owner uses (I/O realism; ask).
- Network: loopback/bridge between driver and app; **primary measurements go direct to the app over plaintext HTTP** (isolates the application). A secondary run goes through the production proxy to measure payload size, compression CPU, and end-to-end headers (doc 04 D-03). Caveat stated in every report: Go compresses in-process (level 5, text types), Rattle delegates compression to the proxy, so compare **Go alone** vs **Rattle + proxy** for system cost and **Go + proxy with Go's gzip bypassed** is not possible without changing Go: report CPU per component.
- Time: wall clock sync not needed; the driver uses a monotonic clock. App clock fixed via config only where deterministic output is needed (corpus), not for performance runs.

### 3.3 Dataset (synthetic, deterministic)
Generated by `perf/gen` from a seed, as a SQLite file migrated by the Go migrations (57 files), then the same file (byte-copy) is the starting point of every run for both builds. Never derived from the owner's data.

Parameters (profiles are plan parameters, to be fixed at M2; ceilings below come from the audit's demo limits and seed constants, **not** from the live instance):
| Parameter | Small | Medium | Large | Source of ceiling |
|-----------|-------|--------|-------|-------------------|
| users | 1 | to be fixed | to be fixed | open |
| ingredients per user (local) | up to 300 | 300 | 300 | demo limit `MAX_INGREDIENTS = 300` |
| recipes per user | up to 100 | 100 | 100 | demo limit `MAX_RECIPES = 100` |
| weeks of plan history per user | 12 | 12 | 12 | demo seed `historyWeeks = 12` |
| household people | 0 | 3 | 6 | `MaxPeople = 6` |
| shopping list weeks | 1 | 2 | 4 | clamp `[1,4]` |
| weight logs, workouts, water logs | proportional to history | | | |
| OFF products | small (thousands) | to be fixed | to be fixed | the real count is unknown; owner may approve reading `COUNT(*)` only |
| nutritionist plans, coach links | a few | | | |
- Names from word lists with Italian and English strings (accents, uppercase brand strings) so FTS and normalisation paths are exercised.
- Distribution of values: kcal/macros within the OFF plausibility bounds of R-28; meal item counts per meal and meals per day taken from the demo seed's shapes.
- Users get known credentials (generated at test time, never stored in the repo); sessions are created through the real login flow before timing starts (login itself is a separate scenario).

### 3.4 Scenarios (from the most frequent flows in `02`)
Weights of the mixed workload are **unknown** (no access logs in the audit). Default: equal weights over interactive scenarios, with a variant weighted by aggregated per-route counts if the owner provides a count-only summary (no IPs, no user ids). Each scenario also runs alone at concurrency 1 (service time) and at stepped rates.

| Id | Scenario | Feature | Type | Notes |
|----|----------|---------|------|-------|
| SC-01 | Weekly planner dashboard, full page, current week | F-020 | GET | heaviest everyday read (`LoadFull`, macros, household shares) |
| SC-02 | Planner via HTMX fragment (same URL, `HX-Request`) | F-020 | GET | payload vs SC-01 |
| SC-03 | Item picker open + search typed text | F-021, F-031 | GET (HX) | catalog search path |
| SC-04 | Move item / customise quantity / cheat toggle | F-023 | POST (HX) | CSRF flow |
| SC-05 | Log water, log workout | F-026 | POST | tiny writes, writer contention |
| SC-06 | Log weight + view trend tile | F-034 | POST + GET | |
| SC-07 | Shopping list view, 1 and 4 weeks, with household | F-027 | GET | ~300 KB HTML (audit) |
| SC-08 | Shopping list regenerate / precheck "some" / merge two rows | F-027 | POST | delete+insert path |
| SC-09 | Recipes list + recipe detail | F-028 | GET | `ListVisible`, `PerServingByRecipe` |
| SC-10 | Ingredient catalog list and edit | F-031 | GET/POST | |
| SC-11 | OFF name search (FTS) and barcode lookup (local hit) | F-032 | GET | live OFF calls are never benchmarked |
| SC-12 | Statistics + adaptive TDEE page | F-035 | GET | aggregation |
| SC-13 | Login (bcrypt cost 12) and logout | F-006 | POST | CPU dominated; rate limiter active |
| SC-14 | `/healthz` and a static asset (CSS, JS, the 1.09 MB wasm) | F-002, F-003 | GET | per-request overhead floor; cache headers |
| SC-15 | REST API `GET /api/v1/week`, `POST /api/v1/water` | F-042 | JSON | Bearer token; behaviour under DEF-01 decision |
| SC-16 | Generate a week from nutritionist plan | F-024 | POST | premium feature, write heavy |
| SC-17 | Export data (JSON) | F-037 | GET | large response, streaming vs buffering |
| SC-18 | Recipe photo upload (largest allowed image) | F-030 | POST | image worker path; Go decodes in-process |
| SC-19 | Foreground latency **during** an OFF sync swap and during `incremental_vacuum` | F-032 | background | interference (OC-12) |
| SC-20 | Mixed workload: SC-01..SC-10 + SC-12 at the weights above | - | mix | concurrency levels stepped |

Scenarios needing the network (OFF live, SMTP, push, recipe import) run only against local fake servers and are reported separately.

### 3.5 Load procedure
1. Restore the dataset snapshot (byte copy), `PRAGMA wal_checkpoint(TRUNCATE)`, drop OS caches only in the "cold" variant; default is warm (one discarded warm-up pass).
2. Start the build under test with a fixed config (env file in repo, secrets generated at test time).
3. Pilot run per scenario to find the Go knee; thresholds for later steps come from that pilot.
4. Measurement: per scenario (a) **closed loop at concurrency 1** for service time, (b) **open-loop constant arrival rate**, stepped upward until errors or the SLO is crossed. Open loop with timestamps taken at the intended send instant (coordinated omission avoided). The driver is a purpose-built program (needs CSRF token extraction and cookies); a stock tool is used as a cross-check on the simple GET scenarios.
5. Repetitions: **at least 5 independent runs per scenario per build** (fresh process and fresh snapshot each run), order alternated A B B A so drift averages out; discard none except runs with environmental alarms (thermal, other load) logged by the harness. If CV across runs exceeds a limit fixed after the pilot, add runs rather than average the noise.
6. Duration per run: warm-up then steady state long enough to cross the sample-count rule in section 2 (parameter, fixed in the pilot); plus a long soak (hours, parameter) once per milestone for leak and fragmentation detection on RSS and FDs.
7. Between runs: stop the app, capture RSS, logs, SQL counters, then verify `PRAGMA integrity_check`.
8. Output: one JSON per run with environment fingerprint, git SHAs (app, harness), dataset seed and hash, config hash, raw histogram. Reports are generated from these files only.

## 4. Running the same scenarios on the Rattle build
- Same harness, same snapshot, same env file (the `NUTREEK_*` variables are the contract), same CPU/memory limits and cgroup layout; the helper services (`nt-tls`, `nt-native`) run under the same supervisor wiring and resource limits as in production (doc 04 D-18) and are counted in CPU/RSS.
- Binary: **release configuration with proofs on and optimisation on** (`o3 = True` per the GUIDE). Builds made with `--unproved` or `--incremental` are never benchmarked or at least are labelled, because the docs give no guarantees for them and codegen may differ (NYV: confirm identical codegen in S3).
- Behind the proxy for payload/compression runs; direct for the application runs. Worker pool size and connection pool sizes are config values: the first campaign sweeps them to find a sensible default instead of guessing (this sweep is part of the Rattle tuning, reported openly).
- Each scenario carries the DOM-hash correctness guard of section 2.
- Measurement points that need Rattle-side hooks (SQL counters, allocation counters, queue depth) are built in from M2 so the same numbers exist from the first persistence milestone.

## 5. Hypotheses (not promises)

| Id | Hypothesis | Reason | How it can be refuted |
|----|-----------|--------|-----------------------|
| H-P1 | For read scenarios SC-01, 02, 07, 09, 12, application latency is dominated by SQLite and rendering; with the same SQL, Rattle p50/p95 will be **within a tolerance `k_lat` of Go G0**. `k_lat` is chosen by the owner after the baseline CV is known | same engine, similar work; unknown: generated template code, allocator, thread-pool behaviour | any scenario outside `k_lat` with the DOM guard green |
| H-P2 | Rattle's steady and peak RSS is lower than Go's for the same dataset (no GC runtime, fixed pools), except for per-thread stacks and foreign-stack reservations | design | RSS series |
| H-P3 | Cold start is shorter than Go's, no first-start `VACUUM` either (migration 0036 already ran in existing files, fresh files set `auto_vacuum` at creation) | no runtime init, no goose run | start-up timings |
| H-P4 | Identity (uncompressed) payload sizes are equal within noise because DOM parity is a requirement; compressed sizes depend on the proxy | contract | payload table |
| H-P5 | Throughput at saturation of write scenarios (SC-05, SC-08, SC-16) is bounded by the single SQLite writer for both builds, so the builds are close | WAL single writer | stepped-rate curves |
| H-P6 | Login (SC-13) is the one scenario where pure-Rattle code may be **slower** (bcrypt cost 12 implemented in Rattle vs Go's optimised library). Decision rule: if p95 login exceeds `k_login` × Go (owner sets), move `bcrypt` to the `nt-native` helper (doc 04 D-05) | Rattle code speed on tight integer loops is unknown | SC-13 |
| H-P7 | Queries per request in the planner and recipe pages are the same or fewer in Rattle because its repositories are written against the measured query shapes (OC-01, OC-02) | design | SQL counters |
| H-P8 | The out-of-process image worker adds a fixed overhead per upload but does not change the memory ceiling for large images relative to Go (Go decodes in-process, serialised by a one-slot semaphore, up to 100-200 MB per decode per a code comment) | helper isolation | SC-18 RSS of app + worker |
| H-P9 | Helper IPC (Unix socket framing) is negligible compared with network latency for TLS tunnel and crypto ops | design | S10 microbenchmark |
| H-P10 | Under the same SIGKILL test, restart-to-healthy is bounded by SQLite WAL recovery, not by the runtime | design | crash test |
| H-P11 | A thread pool with blocking I/O (D-07) is adequate for the owner's traffic profile; at high connection counts through the proxy, queueing, not CPU, becomes the limit | model | stepped open-loop curves, queue depth counter |

If a hypothesis fails, the response order is: (1) check the correctness guard and the environment, (2) profile (see section 7), (3) fix if cheap and proof-neutral, (4) record as a known gap with data, (5) escalate to the owner. We do not rewrite hypotheses after the fact; revisions are appended with the date and reason.

## 6. Optimisation candidates found in the audit
Each candidate needs: evidence first (a measurement from section 3), then a proof-neutral fix, then the Go G1/G2 row so the credit is attributed correctly. Status of every item is **unverified** unless the audit says otherwise.

| Id | Observation in the audit | Evidence status | Measurement | Candidate change | Contract risk |
|----|--------------------------|-----------------|-------------|------------------|---------------|
| OC-01 | `weekly_plans.LoadFull` (in a ~1,200-line file) loads meals, items, cheats, customisations, ingredients, recipes and recipe ingredients; read through summaries, N+1 **not confirmed** (U-34) | unverified | queries/request and rows stepped on SC-01, SC-16, SC-07 | one set-based query per table keyed by plan ids; preload ingredients once per request | none if results equal |
| OC-02 | `ListVisible`, `PerServingByRecipe` N+1 shape not confirmed | unverified | SC-09 SQL counters | batch per-serving computation for all visible recipes | none |
| OC-03 | Missing indexes found in DDL: `shopping_user_items(shopping_list_id)` (list lookup relies on no index), `ingredients.created_by` (scanned on user delete, `CountLocalBy`, `LocalsToReconcile`, demo queries; FK parent checks), `meal_template_slots(template_id)` (audit: low impact) | static (DDL) | `EXPLAIN QUERY PLAN` + `FULLSCAN_STEP` counters on SC-07/08, user deletion, reconciler | add indexes with `CREATE INDEX IF NOT EXISTS` | **schema change**: allowed in Phase A because the indexes are not unique (the one rule, doc 09 s2.3), recorded in `schema_meta`, never in `goose_db_version` |
| OC-04 | Dynamic `IN (...)` lists are not chunked; driver variable limit about 32,766 (audit) | unverified | synthetic large lists (items per user at the high end) | chunk through the placeholder builder (doc 05 3.8) | none; also a correctness fix |
| OC-05 | Go pool unbounded (`database/sql` defaults: unlimited open connections, 2 idle); writes serialised via `BEGIN IMMEDIATE` + `busy_timeout=5000`; theoretical `database is locked` after 5 s under heavy concurrent writes (U-37) | unverified | SC-05, SC-08, SC-20 error counts and write tail latency, with 1..N writers | bounded pool: one writer + N readers (Rattle design); for G1 set `SetMaxOpenConns` | none |
| OC-06 | Shopping `Generate`: for each week `GetOrCreateForWeek` + `LoadFull`, then delete all list rows and re-insert; `sort_order` from Go map order; list page ~300 KB HTML; "some" reductions lost on regeneration | observed in audit | SC-07, SC-08 payload and time split (SQL vs render) | upsert/diff instead of delete+insert; do not regenerate on plain GET if it does today (verify); compress via proxy | row ids and `sort_order` differ: DB-diff normalisation; observable behaviour must stay |
| OC-07 | `GetOrCreateForWeek` **creates an empty plan row** as a side effect of reads/generation, so some GETs take the write lock | audit R-14 | writes per GET counter on SC-01, SC-07 | read path without write unless needed (needs a design that creates lazily on first mutation) | behaviour-visible if plan rows are observed elsewhere: check; may need to remain as is |
| OC-08 | Gzip level 5 in-process for text types | audit F-015 | CPU per 1,000 requests of SC-07 and SC-01 | in the new design delegated to the proxy; precompress static files | none |
| OC-09 | Static assets: 1.09 MB wasm, htmx, SortableJS, Shepherd; cache headers and ETag behaviour not recorded | unverified | SC-14 repeat-visit bytes | immutable cache headers keyed by the existing cache-busting hash | none if hash scheme unchanged |
| OC-10 | Page weight: `html/template` output includes whitespace; the Rattle builder can minify safely at generation time | speculative | payload table | strip insignificant whitespace in generated templates (DOM-equivalent) | DOM parity check must treat whitespace as insignificant only where proved safe (not inside `pre`, `textarea`) |
| OC-11 | OFF FTS: materialised CTE, `bm25(..., 0.0, 1.0, 1.0, 0.5)`, `GROUP BY lower(product_name), brands, kcal, protein, carbs, fat`, `ORDER BY rank LIMIT 20` | audit R-29 | SC-11 on a large OFF table; token count variants | measure plan; consider limiting before grouping if results stay identical | ranking ties and group semantics must remain; differential check |
| OC-12 | OFF sync: batches of 1,000 rows, swap chunks of 5,000 with 100 ms pauses, incremental vacuum in 2,000-page steps; interference with foreground writers (busy timeout 5 s) | audit R-30 | SC-19 | tune chunk/pause **in both builds**; make them config values | none |
| OC-13 | First start after migration 0036 runs `VACUUM` (needs about 2x disk, slow on a big DB); no `ANALYZE`/`PRAGMA optimize` mentioned in the audit | audit + NYV | start-up timing | `PRAGMA optimize` on close/periodically | none (statistics only) |
| OC-14 | Per-request session writes (SCS commit, "seen" throttles) | unverified | writes per GET on every authenticated page | write session only when changed (verify Go does) | none |
| OC-15 | Login: bcrypt cost 12 | audit | SC-13 | cost stays (security); only the implementation location may change (H-P6) | none |
| OC-16 | `MapByUser` full scan on the admin page, `CountActive` | audit | admin page timing on large user count | index/aggregate if it matters | none, low frequency |
| OC-17 | Household shares: per person x day x meal loops in shopping generation | design reading | SC-07 with 6 people | single pass accumulation | float order DV-16 |
| OC-18 | Photo pipeline serialised with one slot; image helper round-trip cost per upload (the helper is a long-running service, never spawned per upload) | design | SC-18 | keep helper warm; queue | none |
| OC-19 | Recomputation of per-serving macros per request | speculation | SC-09 profile | per-request memo (not a cross-request cache) | none |
| OC-20 | Connection setup per request through the proxy | environment | stepped curves | keep-alive, upstream connection reuse | none |

OC-03, OC-04, OC-05 are the first candidates for G1 because they are language-independent. All "unverified" rows start as measurements, not as work items.

## 7. Profiling and diagnosis tools (only after a hypothesis fails)
- Go: CPU and heap profiles from a benchmark-only build, `GODEBUG=gctrace=1`.
- Rattle: `perf`-class sampling of the native binary (symbol availability is NYV), allocation counters in a benchmark build, SQLite `EXPLAIN QUERY PLAN`, per-stage timers inside handlers (SQL time, render time, serialise time) emitted only in benchmark builds.
- System: `/proc`, `pidstat`-class tools, cgroup counters, `strace -c` on the app to see syscall mix (read/write sizes for the HTTP loop; useful if there is no buffering).

## 8. Measurements on the owner's live instance (restricted)
Only with the owner's explicit approval, case by case.
1. **What**: light read-only page timings. Plain GET requests to a short URL allow-list, sequential (no concurrency), a handful of repetitions per URL with long pauses, outside peak hours, recording DNS/connect/TLS/first-byte/total time and response size per request.
2. **How**: an owner-run script in the owner's environment, using his own session (credentials and cookies never enter this repository, chat, or logs). Output: the table of numbers only, returned by the owner. No response bodies stored.
3. **Allow-list selection**: before approval, read the handlers of each candidate URL to confirm there is **no write side effect on GET**. The audit shows that generating a shopping list creates empty plan rows via `GetOrCreateForWeek`; similar behaviour may exist on dashboards. Any GET that may write, enqueue a sync, send mail, or touch notifications is excluded. Candidate pages: landing/health, static assets, a read-only list page already known to be pure.
4. **Not allowed**: load tests, POSTs, API token calls, admin endpoints, OFF sync triggers, concurrent requests, running the Rattle build against live data (cutover only, doc 04 M7, with backup).
5. **Optional with separate approval**: aggregated counts from the existing logs (requests per route per day, no IPs, no user ids, no bodies) to set the scenario mix; `SELECT COUNT(*)` per table to size the synthetic dataset (counts only).
6. **Use of the results**: sanity check that the synthetic Go baseline is in the right order of magnitude relative to the real instance (different hardware, so ratios and shapes, not absolutes). Never used as a pass/fail threshold for Rattle.

## 9. Reporting and decision rules
- Each milestone from M2 produces a report: tables per scenario (Go G0/G1/G2 vs Rattle), distributions plotted from raw histograms, environment fingerprint, hypotheses status (confirmed / refuted / undecided), open anomalies.
- The owner chooses `k_lat`, `k_login`, the SLO threshold, and the acceptable RSS ceiling **after** seeing the baseline; they are then written into this file with the date. Until then there are no pass/fail gates, only trend tracking and the correctness guard.
- Regression policy during development: after M3, every merge to main runs the quick profile (SC-01, 05, 07, 13, 14 at concurrency 1 and a short open-loop step) and posts deltas; deltas above the harness's own noise band (measured by repeated Go runs) open an issue.
- Performance work never lowers a proof or a contract; an optimisation that needs `proved = False` or a new axiom is rejected unless the owner accepts the new entry in the ledger (doc 05).

## 10. Open items
1. Allocation counting on Rattle (S19) and symbolised profiling.
2. Whether the Go app sets `GOMAXPROCS`/`GOGC`/memory limit in the owner's deployment.
3. Real OFF table size and real data sizes (counts only, with approval).
4. Cache-header and ETag behaviour of static files (audit lacks it).
5. Which GET routes have write side effects (needed for the live-instance allow-list and OC-07).
6. Hardware choice for the benchmark machine (needs AVX2).
7. Proxy product (doc 04 S12) before the secondary payload/CPU campaign.
