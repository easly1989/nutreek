# 14 - Open questions

Status: draft, needs owner review. Deduplicated from documents 03-11 and adapted on 2026-12-22 to the Rust decision (`15-decision-rust.md`). 62 questions, 9 of them closed by that decision; OQ-58 to OQ-62 were added by the P02 review. On the same day the owner also decided OQ-01 (arm64), OQ-03 (reverse proxy) and OQ-57 (branch name).

Conventions
- Id `OQ-nn`. Type: **[D]** decision for the owner, **[E]** experiment or fact-finding that must come first, **[D+E]** both (the experiment feeds the decision).
- "Blocks" uses the phase ids of `12-implementation-roadmap.md` (P01 specs ... P19 cutover, P20 redesign, P21 Phase B). A question blocks the **start** of the named phase unless stated.
- Older ids in the source column: `Q-M-nn` (doc 09), `Q-S-nn` (doc 11), `D-17(n)` (doc 04), `S-Tn` spikes (doc 10), `DEF-nn`/`U-nn` (audit 01), "07 Qn" (doc 07 section 9).
- The recommendation is a proposal, not a decision, unless the cell says DECIDED, ANSWERED or closed. DEFERRED means still open, with the date and the phase before which the owner has to answer. "Check n of `15`" is item n of its list "To verify early".
- **No open question blocks P04** (checked 2026-12-22). OQ-01, OQ-03 and OQ-57 have an owner answer. Those that P04 only feeds are DEFERRED 2026-12-22 to the phase in "Blocks": OQ-16 (P04a replicates Go), OQ-34 (after check 4), OQ-43 (S16 needs no answer), OQ-02 (check 5 uses the `perf/gen` file until a real copy exists).

## A. Scope, platform and deployment

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-01 | [D] arm64: dropped on 2026-12-20 only because the language chosen then was x86-64 only. Bring it back? | (a) yes, amd64 and arm64 images as the Go release; (b) no, x86-64 only | **DECIDED 2026-12-22: (a)**, which reverses the decision of 2026-12-20. Release images for `linux/amd64` and `linux/arm64`, CI for both, no special CPU level | - | 15; 09 Q-M-09 |
| OQ-02 | [E] Production facts: is a Go release newer than the audited one running (schema drift, Q-M-08)? How many users, passkeys (Q-M-04), OIDC links, other users than the owner (Q-M-05), demo tables or `@demo.invalid` users (Q-M-06)? | Counts-only census on a copy, by the owner | The script is ready (`oracle/census`); the owner runs it once, early: it sizes P10, P14 and the P2 waivers (OQ-35). Known since 2026-12-20: the owner runs no arm64 host. DEFERRED 2026-12-22 to P14 | P14 | 09 Q-M-04, Q-M-05, Q-M-06, Q-M-08, Q-M-09 |
| OQ-03 | [D] Reverse proxy mandatory (no bare-port deployment)? | (a) mandatory, shipped compose; (b) behave as the Go app, which also serves a bare port | **DECIDED 2026-12-22: (b).** DV-14 is withdrawn | - | 15; 11 Q-S-09 |
| OQ-04 | [D] Deployment shape of the helper services | - | closed: Rust decision, 2026-12-22. There are no helper services | - | 15 |
| OQ-05 | [D] Accept a language its authors call unfit for production? | - | closed: Rust decision, 2026-12-22 | - | 15 |
| OQ-06 | [D+E] Results of the language spikes that would stop the project | - | closed: Rust decision, 2026-12-22. The gates are now MS-0 and MS-1 (12 s3) | - | 15; 12 s3 |
| OQ-07 | [D] Who maintains the toolchain fork | - | closed: Rust decision, 2026-12-22. No fork | - | 15 |
| OQ-08 | [D] Definition of the first showcase (MS-0) | - | closed: Rust decision, 2026-12-22. MS-0 is the walking skeleton of 12 s4: the read-only Today page on a `perf/gen` file, compared with the Go oracle | - | 12 s4; 15 |
| OQ-09 | [D] Order of redesign (07, 08) and parity (04, 10): DOM parity with Go is a test requirement, the redesign changes the DOM | (a) parity UI at cutover, redesign as a later skin; (b) redesign at cutover, parity measured on data and behaviour only; (c) both behind a skin flag from the start | **DECIDED 2026-12-20: (a).** The redesign ships AFTER cutover: first a parity UI that reproduces the current DOM and flows, so Go-oracle DOM comparison stays valid; then the direction A redesign as a later skin/phase (roadmap P20); design system built in parallel as prototypes | P11, P15 | 04 D-08, s5; 07; 08; 09 M6; 10 s2.4 |
| OQ-57 | [D] Name of the integration branch, formerly `feat/rattle-rewrite` | rename to `feat/rust-rewrite`; keep | **DECIDED 2026-12-22:** `feat/rust-rewrite` | - | 15 |

## B. Design and UX (doc 07 section 9)

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-10 | [D] Visual direction | Mockup A, B, C, or a mix (for example A structure with C palette) | **DECIDED 2026-12-20: A "Calma"** (mockups/direction-a.html; extra mockups/direction-a-household.html being added). Tokens of A are the baseline (08); B and C are kept for reference. Applied after cutover as a skin (OQ-09) | P03 (freeze), P11 | 07 Q1; mockups/README |
| OQ-11 | [D] Bottom navigation: Libreria tab or Progressi | keep Libreria (proposed); give the slot to Progressi | Keep Libreria | P03 | 07 Q2 |
| OQ-12 | [D] Accent presets | keep the four (F-017); one brand accent plus mode | Keep four (parity) | P03 | 07 Q3; F-017 |
| OQ-13 | [D] 7-day moving average of weight (new computed series, not in the current app) | in scope; defer after cutover | Defer: not parity, needs its own spec and vectors | P06 (planning) | 07 Q4 |
| OQ-14 | [D] Shopping: stale-list banner instead of silent regeneration; offline conflict policy "server wins" | accept both; keep Go behaviour | Accept as labelled deviations after parity | P11, P12 | 07 Q5 |
| OQ-15 | [D] Offline logging of food from recents (new capability) | in scope; out of scope | Out of scope until after cutover | P12 | 07 Q6 |
| OQ-16 | [D+E] Macro rounding rule (F-018) | replicate Go exactly; change display only | Replicate; confirmed by the vectors of `oracle/gen` in P04a; never change stored values. DEFERRED 2026-12-22 to P06 | P06 | 07 Q7; 05 s6.2 |
| OQ-17 | [D] Replay-auth design for offline queues | depends on the CSRF strategy (OQ-18) | Decide together with OQ-18 | P10, P12 | 07 Q8 |

## C. Behaviour, security and deviations

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-18 | [D] DEF-01: exempt Bearer-only `POST /api/v1/*` from CSRF (today they get 403) | fix; keep 403 | Fix (no ambient credential); cookie-authenticated POST still needs a token | P09, P10 | 04 D-09, D-17(3); 11 Q-S-02; 10 DV-01 |
| OQ-19 | [D] Fail-open premium gating on DB errors (DEF-13) | keep for parity; fail closed | DECIDED 2026-12-24 (owner): fail closed. Without an answer from the database a premium feature is denied; the owner, and an installation without premium, need no answer and go on (DV-31) | P08 (gating), P18 | 04 D-17(5); 05 s3.6; 11 Q-S-05 |
| OQ-20 | [D] Registration policy default (DEF-08) | open (parity); closed; configurable | **Keep registration open, exactly as Go** (`/register` is always mounted outside demo and `config.go` has no setting for it). Closing it can be an optional feature later, default open | P10 | 11 Q-S-03; 10 DV-07 |
| OQ-21 | [D] MFA for passkey and SSO logins (DEF-10) | parity (skipped); require local MFA | Parity first | P10 | 11 Q-S-04; 10 DV-08 |
| OQ-22 | [D] Cookie names | keep `nutreek_session`; use `__Host-` prefix | Keep | P10 | 11 Q-S-06 |
| OQ-23 | [D+E] Role of `NUTREEK_SESSION_KEY`: doc 04 says parse and ignore, doc 11 proposes to use it (sign or pepper) | ignore with a deprecation note; use it | **DECIDED 2026-12-21:** use it (HMAC cookie/CSRF, doc 11 section 2 row 2); doc 04 D-11 updated | P10 | 04 D-11; 11 Q-S-07 |
| OQ-24 | [D] EXIF orientation on photos (DEF-30) | apply; replicate Go | Apply, as an intentional deviation (it then gets a DV id). Not decided: DEFERRED 2026-12-22 to P13 | P13 | 11 Q-S-08 |
| OQ-25 | [D+E] Backups: default on or off, off-host copy method, and what Go does today (file copy vs `VACUUM INTO`, schedule, retention) | on by default; off | **Off, as Go** (`NUTREEK_BACKUP_ENABLED` default `false`; when on: `VACUUM INTO` every 24 h, newest 7 kept). The startup summary says when backups are off. The pre-migration backup is separate and always mandatory | P07, P17 | 11 Q-S-10; 04 s10(4); 09 s13 |
| OQ-26 | [D] Reminder catch-up window and mail retry (DEF-31) | none (parity); small bounded retry | Bounded retry, same window. To settle with P13: the reminders that Go loses count as a defect to fix (owner, 2026-12-24), for which a wider window at the start (for example 15 minutes) and one retry of a failed push were proposed | P13 | 11 Q-S-11; 09 s15.1 |
| OQ-27 | [D+E] Session invalidation at cutover, as Go's session payload is not converted | one forced re-login; translate sessions | One forced re-login, announced (DV-10); Go's rows stay in the file, unread | P14, P19 | 04 D-09, D-17(4), s10(1); 09 s8 |
| OQ-28 | [D] Policy for Go defects found by the audit (merge-cycle bound, `Ratio == 1`, DEF-15, DEF-18, DEF-19) | replicate; fix as labelled deviation | Replicate except crashes; list each defect with a signed decision. Two earlier candidates, negative servings and `v1.-2.3`, never reach the user (specs/plan-errata.md rows 5 and 6). **DECIDED 2026-12-24** for the variations in the shopping list, first part of DEF-15 (DV-52), and for four defects found later in the list, the household and the planner (DV-48 to DV-51): fixed. The rest is open | P06 | 04 D-17(6); 05 s8(1); 10 DV-12 |
| OQ-29 | [D] Deletion and FK policy (DEF-02..05: users with local ingredients, templates in use, recipes in nutritionist plans, public recipe delete) | per Q-M-03 default (SET NULL, explicit errors) | Take the Q-M-03 defaults: in Phase A only as application code (no foreign-key DDL, 09 s2.3), as foreign keys in Phase B. **Templates in use DECIDED 2026-12-23**: the deletion is refused with a message (DV-05). | P07, P14, P21 | 09 Q-M-03; 10 DV-04, DV-05 |
| OQ-30 | [D] Read-side effects (DEF-16, DEF-17: reports create empty plan rows) | keep in Phase A; remove | DECIDED 2026-12-24 (owner): removed. A report, or any other read, creates no row (DV-09) | P08 | 10 DV-09 |
| OQ-31 | [D] When to tighten the CSP and add HSTS (DV-03) | at cutover; after parity as a labelled change | **Not in Phase A: the CSP stays exactly Go's and there is no HSTS.** Afterwards as a labelled change, once the inline handlers and scripts listed in 11 s2.2 are converted | after P19 | 11 s2.2; 10 DV-03, F-014 |
| OQ-32 | [D] Equalise login timing for unknown emails (DEF-07, DV-02) | yes; parity | Yes | P10 | 10 DV-02 |
| OQ-33 | [D] Email validation: `net/mail` compatibility or a stricter validator | exact vector parity; stricter rules | Parity on the vector list | P10 | 10 s13, F-005 |
| OQ-34 | [D+E] Planner generator: must picks equal Go's exactly (seeded RNG R-12), or only satisfy invariants (U-38) | bit-exact picks; invariants only | Bit-exact if check 4 of `15` passes at low cost, otherwise invariants. The order only decides between equal scores, and stored weeks never change. **DECIDED 2026-12-23: bit-exact** (check 4 passed, `spikes/planner-random.md`) | P06 | 15; 10 F-024 row; specs/planner-adherence.md |
| OQ-35 | [D] Waiver rule for P2 features at cutover (for example passkeys if unused) | all 50 must reach parity; written waiver with the feature hidden and Go reachable | Written waiver only for features the census shows unused | P18 | 10 s3.1; 09 Q-M-04; 04 s5 |
| OQ-36 | [D] Hash and KDF policy for Phase B (Argon2id appears in doc 10 FX-crypto; doc 04 says argon2 is not introduced) | bcrypt only until Phase B; memory-hard hash later | **DECIDED 2026-12-21:** bcrypt only in Phase A; Argon2id in Phase B only (doc 04 D-05, doc 10 FX-crypto, doc 11) | P21 | 04 D-05; 09 s2.2; 10 FX-crypto |
| OQ-58 | [D] Believe `X-Forwarded-Proto` only from trusted proxies? Go believes it from any peer | as Go; trusted proxies only (new DV id) | Trusted proxies only. DEFERRED 2026-12-22 to P09. **DECIDED 2026-12-24**: as recommended (DV-40) | P09 | 05 s3.7; 11 s2; specs/README.md point 2 |
| OQ-59 | [D] Changing a password to one over 72 bytes: Go answers 500 | as Go; 422 with a message, as in reset (new DV id) | 422. DEFERRED 2026-12-22 to P10 | P10 | 04 D-05; 11 s4.2; specs/README.md point 3 |
| OQ-60 | [D] Make atomic what Go does in several steps (DEF-22): generating a week (a failure leaves no plan row), and the limit of 6 household members when two requests race | as Go; one transaction each (new DV id) | DECIDED 2026-12-24 (owner): one transaction each (DV-30) | P08 | 05 s3.3, s3.5; 10 F-024, F-038 |
| OQ-61 | [D] Move the password reset token from the URL into the request body once the page is open (DEF-43) | as Go; move it (new DV id) | As Go in Phase A, move it later. DEFERRED 2026-12-22 to after P19 | after P19 | 11 s2 row 14 |
| OQ-62 | [D] Visible additions proposed in 11: route `/readyz`; 503 with `Retry-After` when too many writes wait; a second process on the same data directory is refused; a start with a wrong `NUTREEK_SECRET_KEY` is refused, where Go starts and fails per user; `last_used_at` of an API token written at most once a minute; optional metrics, `-diagnose` and `*_FILE` variables | none (as Go); all; one by one. Each one accepted that changes a Go answer or route gets a DV id | Accept the process lock, the key check, `/readyz` and the 503; leave the others until after cutover. DEFERRED 2026-12-22 to P07 (lock, key check) and P09 (the rest). **DECIDED 2026-12-23** for the lock (DV-28) and the key check (DV-29); the rest stays for P09. **DECIDED 2026-12-24**: `/readyz` (DV-41) and the 503 (DV-42); `last_used_at`, metrics, `-diagnose` and `*_FILE` variables wait until after cutover. | P07, P09 | 09 s7.2; 11 s2 row 19, s4.1, s6.2, s7 |

## D. Data migration (doc 09 section 16)

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-37 | [D] Length of the Phase A compat window and of the archive of the original database | 30/90 days (proposed); other | 30 / 90 | P19 | 09 Q-M-01 |
| OQ-38 | [D] Orphan rows: quarantine, abort or placeholder | abort per case (proposed) | Abort, decide per case | P14 | 09 Q-M-02 |
| OQ-39 | [D] `synchronous=NORMAL` or FULL | NORMAL (parity); FULL | NORMAL, configurable. **DECIDED 2026-12-23: NORMAL**, as Go. | P07 | 09 Q-M-07 |
| OQ-40 | [D] Import path: use the Go file in place, or import into a fresh file (Option E) | S (same file); E (fresh file); both | **DECIDED 2026-12-20: S (same file).** SQLite stays, bundled into the binary by `rusqlite` (no extra container); the new app opens the SAME database file as the Go app. Mandatory backup (VACUUM INTO / file copy with the app stopped) before first start, forward-only migrations under one rule (09 s2.3), a compatibility window where Go can be restored from the backup; Option E only as documented fallback. Confirmed on 2026-12-22 (`15`) | P07, P14 | 04 D-02; 09 s3; 15 |
| OQ-41 | [E] Stored-format census: sealed TOTP envelope (U-03), passkey JSON, timestamp text formats (U-29), `foreign_key_check` on production (U-31), reset/email-code/API-token hash formats | Run on a copy with owner approval; fixtures from a Go test instance (S-T4, S-T5) | **DECIDED 2026-12-20:** the integrity checks and this census stay mandatory. Run it on a copy (`oracle/census`) before the first migration of the real file | P10, P14 | 09 s6.2, s7, s9, final note; 10 S-T4, S-T5; 04 s10(9) |

## E. Experiments on the oracle and the stack

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-42 | [E] Which migrations are Go functions, and which `-- +goose` annotations occur | read the 57 files; run goose on a seed | **ANSWERED:** none, all 57 are SQL files. The new app does not run them on an existing file; goose builds the baseline snapshot | - | 04 s10(2); 05 s3.8 |
| OQ-43 | [D] Time-zone model (U-26): one zone for the instance or one per user | single zone; per user | Owner decides from the Go behaviour described in `specs/`; parity first. The zone rules come from `jiff`; whether its data is embedded is check S16 (04 s9); the planner seed uses UTC midnight. DEFERRED 2026-12-22 to P13 | P13 (reminders) | 04 D-13, s10(3); 10 s13; specs/README.md |
| OQ-44 | [E] Graceful shutdown | - | closed: Rust decision, 2026-12-22. Same as Go: on SIGTERM stop accepting, drain for up to 10 s (P09) | - | 04 D-07, s10(5); 15 |
| OQ-45 | [E] Format and locale inventory: float format call sites (`%.0f`, `%.1f`, `%g`), Italian decimal comma, go-i18n plural rules | grep the templates and handlers; oracle outputs | **ANSWERED in P01:** `specs/formats.md` | - | specs/formats.md; 05 s6.3 |
| OQ-46 | [E] What the standard library of the earlier language offers for sockets | - | closed: Rust decision, 2026-12-22 | - | 15 |
| OQ-47 | [E] Oracle preparation: unit-test facility of the new app (S-T1), fake-clock build of the Go oracle (S-T2), baseline run of the Go suites (S-T6) | - | S-T2 and S-T6 done in P01 (`oracle/notes/`); S-T1 closed: Rust decision, 2026-12-22 (`cargo test`) | - | 10 s11; oracle/notes |
| OQ-48 | [E] Unread audit parts: R-03, R-04, R-07, R-09, R-10, R-22, R-23, R-32 contracts and the authentication flows beyond sessions | re-derive from the code when writing specs | **ANSWERED in P01:** derived from the code in `specs/` | - | specs/README.md |
| OQ-49 | [E] Which Go build is the float oracle | amd64 default `GOAMD64`; amd64 at a higher `GOAMD64` as a check | **ANSWERED in P01:** amd64 with `GOAMD64=v1`, no fused multiply-add; the generator refuses any other build. It stays the oracle for an arm64 image too | - | oracle/README.md; 05 s6.1 |
| OQ-50 | [D+E] Library choices: TLS, crypto, random source, proxy product | - | closed: Rust decision, 2026-12-22. The stack table of `15`, confirmed by P04b. No proxy product is needed: a proxy is optional (OQ-03) | - | 15 |
| OQ-51 | [E] Schema ground truth: doc 04 says 19 tables, doc 09 says 56 tables after 57 migrations | count from the migrated schema | **DECIDED 2026-12-21:** 56 tables plus the `off_products_fts` virtual table, its four shadow tables and `goose_db_version`; 57 migrations; doc 04 fixed | P01 | 04 s3 closing text (19 tables); 09 header (56 tables) |
| OQ-52 | [D] One deviation register: numbering of DV-xx differs between doc 04 (DV-01 sessions ...) and doc 10 (DV-01 API CSRF ...) | doc 10 numbering canonical; doc 04 seeds renumbered | **DECIDED 2026-12-21:** doc 10 canonical (DV-01 API CSRF); one file `deviations.md`. Correction: sessions are **DV-10** in doc 10 (DV-07 is registration); 04, 05, 06 and 13 now use the numbers of doc 10, which gained DV-14 (proxy, withdrawn 2026-12-22), DV-15 (non-finite floats) and DV-16 (summation order) | P01 | 04 s5(6); 10 s2.5 |

## F. Performance and measurement (doc 06)

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-53 | [D] Pass/fail thresholds: `k_lat`, `k_login`, SLO, RSS ceiling | chosen after the Go baseline, written into doc 06 with the date | Wait for the baseline; no gates before | P16, P18 | 06 H-P1, H-P6, s9 |
| OQ-54 | [D+E] Benchmark hardware and Go runtime settings in the owner's deployment (`GOMAXPROCS`, `GOGC`, memory limit) | owner's hardware class; a rented host | Same class as production, recorded in the fingerprint | P16 | 06 s10(2,6) |
| OQ-55 | [D] Approval for light read-only timings and counts on the live instance | per request; none | Case by case, never as pass/fail | P16 | 06 s8 |
| OQ-56 | [E] Performance unknowns: which GET routes write, static cache headers and ETags, real OFF table size, allocation counting in the Rust build | read handlers; counts only | Do before the live allow-list and before OC-07 | P16 | 06 s10(3-5), OC-07 |
