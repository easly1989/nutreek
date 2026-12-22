# 14 - Open questions

Status: draft, needs owner review. Deduplicated from documents 03-11 and from the correction of the process-spawning assumption (`04` D-18). 56 questions.

Conventions
- Id `OQ-nn`. Type: **[D]** decision for the owner, **[E]** experiment or fact-finding that must come first, **[D+E]** both (the experiment feeds the decision).
- "Blocks" uses the phase ids of `12-implementation-roadmap.md` (P01 specs ... P19 cutover, P20 redesign, P21 Phase B). A question blocks the **start** of the named phase unless stated.
- Older ids in the source column: `Q-M-nn` (doc 09), `Q-S-nn` (doc 11), `D-17(n)` (doc 04), `S-n` spikes (docs 03, 04), `S-Tn` (doc 10), `DEF-nn`/`U-nn` (audit 01), "07 Qn" (doc 07 section 9).
- The recommendation is a proposal, not a decision. Where I have no basis for one, it says so.

## A. Scope, platform and deployment

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-01 | [D] arm64: the Rattle build is x86-64-v3 Linux only, the Go release also ships arm64 | (a) drop arm64 for the Rattle build; (b) keep Go arm64 builds alive until the Go app is retired; (c) emulate AVX2 (unlikely practical) | **DECIDED 2026-12-20: (a).** arm64 dropped: the owner runs only x86-64 Docker hosts; clients are browsers and the PWA on Android/iPhone. The Rattle build is x86-64 only and the Go arm64 image is not needed, so (b) falls away | P04 (CI runners), P18, P19 | 04 R-F6, D-17(1), s10(6); 09 Q-M-09; 11 s8.1 |
| OQ-02 | [E] Production facts: any arm64 host? Is a Go release newer than the audited one running (schema drift, Q-M-08)? How many users, passkeys (Q-M-04), OIDC links, other users than the owner (Q-M-05), demo tables or `@demo.invalid` users (Q-M-06)? | Counts-only census on a copy, by the owner | **DECIDED 2026-12-20 (arm64 part): no arm64 host exists, the owner runs only x86-64 Docker hosts.** The rest of the census (Go release drift, users, passkeys, OIDC links, demo rows) is still to run once, early; it sizes P10, P14 and the P2 waivers (OQ-35) | P04 (end), P14 | 09 Q-M-04, Q-M-05, Q-M-06, Q-M-08, Q-M-09; 04 s10(6) |
| OQ-03 | [D] Reverse proxy mandatory (no bare-port deployment), and is the app exposed without a proxy today (Q-S-09)? | (a) mandatory, shipped compose; (b) also support plaintext on a bare port; (c) in-process TLS (rejected in D-03) | (a) | P04 (S12), P18 | 04 D-03, D-17(2); 11 Q-S-09 |
| OQ-04 | [D] Deployment shape of the helper services, now that std cannot spawn processes | (V1) compose project: `proxy`, `app`, `nt-tls`, `nt-native`, socket volume; (V2) one container with an s6 supervisor as PID 1; (V3) TCP instead of Unix sockets, only if S10 finds the sockets of std unusable (see OQ-46) | V1 as the supported default, V2 as the single-container alternative; decide before S10 closes | P04 (S10), P13, P18 | 04 D-18, D-17(7), A-19 |
| OQ-05 | [D] Platform stance: upstream says not to use Rattle for security-sensitive deployment; accept that, or keep Go in front of or inside the security-critical modules (Option C of 03)? | (a) proceed with defence in depth and external review; (b) Option C hybrid for auth, crypto and TLS; (c) stop at the PoC | (a) with a go/no-go at MS-1 and a recorded fallback to (b); the owner chose the rewrite, this only records the residual risk | P10, P17 | 03 s1.1, rec; 11 Q-S-01, RS-01, RS-09 |
| OQ-06 | [D+E] Kill or escalation criteria: which measured results from S1, S2, S3, S5, S6 make the owner change scope | Numbers to agree before spikes finish: reproducible toolchain in CI, SQLite wrapper proof-checkable, proof effort per rule family, FFI axiom list reviewable | Fix the thresholds after S3 gives hours per rule; until then report data and stop | P05 | 04 s9; 05 s8.2; 03 rec |
| OQ-07 | [D] Fork and upstream policy (S9): who maintains the toolchain fork, and what is the update cadence | (a) pin one snapshot, patch only for blockers; (b) track upstream; (c) vendored fork with own CI | (a) | P04 | 03 S9; 04 R-F7, A-18; 11 s8.2 |
| OQ-08 | [D] Definition of the showcase PoC (MS-0) | Slice: login-less read-only Today view plus macro computation proved in Rattle, over HTTP, compared with the Go oracle. Data from a synthetic Go-schema SQLite file via FFI, or from a checked-in fixture; compare numbers, or DOM | Synthetic SQLite file through FFI (it exercises the riskiest boundary), the current Go markup and CSS on the page (parity UI, OQ-09), compare **numbers** against the oracle (a DOM comparison is also possible because the markup is the parity markup) | P04 | 12 s4; 04 s9 |
| OQ-09 | [D] Order of redesign (07, 08) and parity (04, 10): DOM parity with Go is a test requirement, the redesign changes the DOM | (a) parity UI at cutover, redesign as a later skin; (b) redesign at cutover, parity measured on data and behaviour only; (c) both behind a skin flag from the start | **DECIDED 2026-12-20: (a).** The redesign ships AFTER cutover: first a parity UI that reproduces the current DOM and flows, so Go-oracle DOM comparison stays valid; then the direction A redesign as a later skin/phase (roadmap P20); design system built in parallel as prototypes | P11, P15 | 04 D-08, s5; 07; 08; 09 M6; 10 s2.4 |

## B. Design and UX (doc 07 section 9)

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-10 | [D] Visual direction | Mockup A, B, C, or a mix (for example A structure with C palette) | **DECIDED 2026-12-20: A "Calma"** (mockups/direction-a.html; extra mockups/direction-a-household.html being added). Tokens of A are the baseline (08); B and C are kept for reference. Applied after cutover as a skin (OQ-09) | P03 (freeze), P11 | 07 Q1; mockups/README |
| OQ-11 | [D] Bottom navigation: Libreria tab or Progressi | keep Libreria (proposed); give the slot to Progressi | Keep Libreria | P03 | 07 Q2 |
| OQ-12 | [D] Accent presets | keep the four (F-017); one brand accent plus mode | Keep four (parity) | P03 | 07 Q3; F-017 |
| OQ-13 | [D] 7-day moving average of weight (new computed series, not in the current app) | in scope; defer after cutover | Defer: not parity, needs its own spec and vectors | P06 (planning) | 07 Q4 |
| OQ-14 | [D] Shopping: stale-list banner instead of silent regeneration; offline conflict policy "server wins" | accept both; keep Go behaviour | Accept as labelled deviations after parity | P11, P12 | 07 Q5 |
| OQ-15 | [D] Offline logging of food from recents (new capability) | in scope; out of scope | Out of scope until after cutover | P12 | 07 Q6 |
| OQ-16 | [D+E] Macro rounding rule (F-018) | replicate Go exactly; change display only | Replicate; confirm against the oracle in S3; never change stored values | P06 | 07 Q7; 05 s6.2 |
| OQ-17 | [D] Replay-auth design for offline queues | depends on the CSRF strategy (OQ-18) | Decide together with OQ-18 | P10, P12 | 07 Q8 |

## C. Behaviour, security and deviations

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-18 | [D] DEF-01: exempt Bearer-only `POST /api/v1/*` from CSRF (today they get 403) | fix; keep 403 | Fix (no ambient credential); cookie-authenticated POST still needs a token | P09, P10 | 04 D-09, D-17(3); 11 Q-S-02; 10 DV-01 |
| OQ-19 | [D] Fail-open premium gating on DB errors (DEF-13) | keep for parity; fail closed | Keep in Phase A, flagged; decide before RC | P08 (gating), P18 | 04 D-17(5); 05 s3.6; 11 Q-S-05 |
| OQ-20 | [D] Registration policy default (DEF-08) | open (parity); closed; configurable | **Keep registration open, exactly as Go** (`/register` is always mounted outside demo and `config.go` has no setting for it). Closing it can be an optional feature later, default open | P10 | 11 Q-S-03; 10 DV-07 |
| OQ-21 | [D] MFA for passkey and SSO logins (DEF-10) | parity (skipped); require local MFA | Parity first | P10 | 11 Q-S-04; 10 DV-08 |
| OQ-22 | [D] Cookie names | keep `nutreek_session`; use `__Host-` prefix | Keep | P10 | 11 Q-S-06 |
| OQ-23 | [D+E] Role of `NUTREEK_SESSION_KEY`: doc 04 says parse and ignore, doc 11 proposes to use it (sign or pepper) | ignore with a deprecation note; use it | **DECIDED 2026-12-21:** use it (HMAC cookie/CSRF, doc 11 section 2 row 2); doc 04 D-11 updated | P10 | 04 D-11; 11 Q-S-07 |
| OQ-24 | [D] EXIF orientation on photos (DEF-30) | apply; replicate Go | Apply, as an intentional deviation | P13 | 11 Q-S-08 |
| OQ-25 | [D+E] Backups: default on or off, off-host copy method, and what Go does today (file copy vs `VACUUM INTO`, schedule, retention) | on by default; off | **Off, as Go** (`NUTREEK_BACKUP_ENABLED` default `false`; when on: `VACUUM INTO` every 24 h, newest 7 kept). The startup summary says when backups are off. The pre-migration backup is separate and always mandatory | P07, P17 | 11 Q-S-10; 04 s10(4); 09 s13 |
| OQ-26 | [D] Reminder catch-up window and mail retry (DEF-31) | none (parity); small bounded retry | Bounded retry, same window | P13 | 11 Q-S-11; 09 s15.1 |
| OQ-27 | [D+E] Session invalidation at cutover if the SCS payload is unreadable (S18) | one forced re-login; translate sessions | One forced re-login, announced (DV-10); Go's rows stay in the file, unread | P14, P19 | 04 D-09, D-17(4), s10(1); 09 s8 |
| OQ-28 | [D] Policy for Go defects found by the audit (`parseYield` negative servings, semver `v1.-2.3`, merge-cycle bound, `Ratio == 1`, DEF-15, DEF-18, DEF-19) | replicate; fix as labelled deviation | Replicate except crashes; list each defect with a signed decision | P06 | 04 D-17(6); 05 s8.1; 10 DV-12 |
| OQ-29 | [D] Deletion and FK policy (DEF-02..05: users with local ingredients, templates in use, recipes in nutritionist plans, public recipe delete) | per Q-M-03 default (SET NULL, explicit errors) | Take the Q-M-03 defaults: in Phase A only as application code (no foreign-key DDL, 09 s2.3), as foreign keys in Phase B | P07, P14, P21 | 09 Q-M-03; 10 DV-04, DV-05 |
| OQ-30 | [D] Read-side effects (DEF-16, DEF-17: reports create empty plan rows) | keep in Phase A; remove | Keep for parity, remove after the decision (DV-09) | P08 | 10 DV-09 |
| OQ-31 | [D] When to tighten the CSP and add HSTS (DV-03) | at cutover; after parity as a labelled change | **Not in Phase A: the CSP stays exactly Go's and there is no HSTS.** Afterwards as a labelled change, once the inline handlers and scripts listed in 11 s2.2 are converted | after P19 | 11 s2.2; 10 DV-03, F-014 |
| OQ-32 | [D] Equalise login timing for unknown emails (DEF-07, DV-02) | yes; parity | Yes | P10 | 10 DV-02 |
| OQ-33 | [D] Email validation: `net/mail` compatibility or a stricter validator | exact vector parity; stricter rules | Parity on the vector list | P10 | 10 s13, F-005 |
| OQ-34 | [D+E] Planner generator: must picks equal Go's exactly (seeded RNG R-12), or only satisfy invariants (U-38) | bit-exact picks; invariants only | Bit-exact if S3 shows the RNG port is cheap, otherwise invariants | P06 | 10 F-024 row; 04 D-12 area, nt_domain; 05 s3.3 |
| OQ-35 | [D] Waiver rule for P2 features at cutover (for example passkeys if unused) | all 50 must reach parity; written waiver with the feature hidden and Go reachable | Written waiver only for features the census shows unused | P18 | 10 s3.1; 09 Q-M-04; 04 s5 |
| OQ-36 | [D] Hash and KDF policy for Phase B (Argon2id appears in doc 10 FX-crypto; doc 04 says argon2 is not introduced) | bcrypt only until Phase B; memory-hard hash later | **DECIDED 2026-12-21:** bcrypt only in Phase A; Argon2id in Phase B only (doc 04 D-05, doc 10 FX-crypto, doc 11) | P21 | 04 D-05; 09 s2.2; 10 FX-crypto |

## D. Data migration (doc 09 section 16)

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-37 | [D] Length of the Phase A compat window and of the archive of the original database | 30/90 days (proposed); other | 30 / 90 | P19 | 09 Q-M-01 |
| OQ-38 | [D] Orphan rows: quarantine, abort or placeholder | abort per case (proposed) | Abort, decide per case | P14 | 09 Q-M-02 |
| OQ-39 | [D] `synchronous=NORMAL` or FULL | NORMAL (parity); FULL | NORMAL, configurable | P07 | 09 Q-M-07 |
| OQ-40 | [D] Import path: doc 04 D-02 uses the Go file in place, doc 09 imports into a fresh file (Option E) | S (same file); E (fresh file); both | **DECIDED 2026-12-20: S (same file).** SQLite stays, linked in-process via FFI as the pinned C amalgamation inside the same binary/image (no extra container); the new app opens the SAME database file as the Go app (04 D-02 stands). 09 is patched: mandatory backup (VACUUM INTO / file copy with the app stopped) before first start, forward-only migrations under one rule (09 s2.3), a compatibility window where Go can be restored from the backup; Option E (fresh file) only as documented fallback. No embedded alternative database exists for Rattle today, so SQLite via FFI is the only in-image option | P07, P14 | 04 D-02; 09 s3 |
| OQ-41 | [E] Stored-format census: sealed TOTP envelope (U-03), passkey JSON, timestamp text formats (U-29), `foreign_key_check` on production (U-31), reset/email-code/API-token hash formats | Run on a copy with owner approval; fixtures from a Go test instance (S-T4, S-T5) | **DECIDED 2026-12-20:** keep SQLite via FFI in the same image; the integrity checks and this census stay mandatory. Run it on a copy before the first migration of the real file (formerly: before the importer is written) | P10, P14 | 09 s6.2, s7, s9, final note; 10 S-T4, S-T5; 04 s10(9) |

## E. Experiments on Rattle, Go and the toolchain

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-42 | [E] Which migrations are Go functions, and which `-- +goose` annotations occur (S17) | read the 57 files; run goose on a seed | **ANSWERED:** none, all 57 are SQL files. The new app does not run them on an existing file; goose builds the baseline snapshot | - | 04 s10(2), S17; 05 s3.8 |
| OQ-43 | [D+E] Time-zone model (U-26: one instance zone or one per user) and the source of tz data (S16) | single zone; per user with pinned tz file and parser | Read the Go code first; pin a tz file | P06 (planner seed), P13 (reminders) | 04 D-13, s10(3); 10 s13 |
| OQ-44 | [E] Graceful shutdown: what Go does, and what Rattle signals give (S15) | abrupt exit (WAL is crash-safe); proved drain | Go: SIGTERM, then `srv.Shutdown` with 10 s. Same target; abrupt exit only if S15 fails, as a registered deviation | P09 | 04 D-07, s10(5) |
| OQ-45 | [E] Format and locale inventory: float format call sites (`%.0f`, `%.1f`, `%g`), Italian decimal comma, go-i18n plural rules | grep the templates and handlers; oracle outputs | Inventory before the formatter is written | P05, P06 | 05 s6.3; 04 s10(7,8); 10 s13 |
| OQ-46 | [E] Std capabilities: behaviour of Unix sockets, `TcpStream` timeouts and socket options under load, half-close, trait objects (S10, S11) | verify in P04; fallbacks: TCP with a shared token, proxy-side timeouts, generics only | std has `TcpListener`, `UnixStream`, timeouts, non-blocking mode, epoll and `getrandom` (checked in the source); test how they behave, the fallbacks stay described | P04, P09, P13a | 04 R-F1, R-F9, D-18, s10(10), S10, S11 |
| OQ-47 | [E] Oracle preparation: unit-test facility in Rattle (S-T1), fake-clock build of the Go oracle (S-T2), baseline run of the Go suites (S-T6) | do in P01 | Do in P01. **2026-12-22:** S-T2 and S-T6 done (`oracle/notes/`); S-T1 needs a Rattle toolchain and moves to P04b | P01, P15 | 10 s11 |
| OQ-48 | [E] Unread audit parts: R-03, R-04, R-07, R-09, R-10, R-22, R-23, R-32 contracts and the authentication flows beyond sessions | re-derive from `domain.md` when writing specs | Do in P01 before specs are signed | P01, P06 | 05 s8.6, s3.3; 05 R-32 row |
| OQ-49 | [E] Which Go build is the float oracle (amd64 default `GOAMD64`; check fused multiply-add shapes) | amd64 default `GOAMD64`; amd64 at a higher `GOAMD64` as a check | amd64 default, with the FMA shapes checked in S3 (arm64 dropped, OQ-01) | P04 (S3), P06 | 05 s6.1 |
| OQ-50 | [D+E] Library and component choices: proxy product (S12), TLS and crypto libraries (S13), RNG failure behaviour (S14, source: `getrandom` in std), and the conflict between doc 04 (hash and symmetric crypto in Rattle) and doc 11 ("no home-grown crypto") | proxy: Caddy-class, Traefik-class, nginx-class; crypto: per S13; in-Rattle primitives accepted only with known-answer tests | Choose after the spikes; the exception is recorded in 11 s3.2; the asymmetric library must cover the ten algorithms of 04 D-05 | P04, P10, P13 | 04 S12-S14, D-05; 11 s3.2 |
| OQ-51 | [E] Schema ground truth: doc 04 says 19 tables, doc 09 says 56 tables after 57 migrations | count from the migrated schema | **DECIDED 2026-12-21:** 56 tables plus the `off_products_fts` virtual table, its four shadow tables and `goose_db_version`; 57 migrations; doc 04 fixed | P01 | 04 s3 closing text (19 tables); 09 header (56 tables) |
| OQ-52 | [D] One deviation register: numbering of DV-xx differs between doc 04 (DV-01 sessions ...) and doc 10 (DV-01 API CSRF ...) | doc 10 numbering canonical; doc 04 seeds renumbered | **DECIDED 2026-12-21:** doc 10 canonical (DV-01 API CSRF); one file `deviations.md`. Correction: sessions are **DV-10** in doc 10 (DV-07 is registration); 04, 05, 06 and 13 now use the numbers of doc 10, which gained DV-14 (proxy), DV-15 (non-finite floats) and DV-16 (summation order) | P01 | 04 s5.6; 10 s2.5 |

## F. Performance and measurement (doc 06)

| Id | Question | Options | Recommendation | Blocks | Source |
|----|----------|---------|----------------|--------|--------|
| OQ-53 | [D] Pass/fail thresholds: `k_lat`, `k_login`, SLO, RSS ceiling | chosen after the Go baseline, written into doc 06 with the date | Wait for the baseline; no gates before | P16, P18 | 06 H-P1, H-P6, s9 |
| OQ-54 | [D+E] Benchmark hardware (needs AVX2) and Go runtime settings in the owner's deployment (`GOMAXPROCS`, `GOGC`, memory limit) | owner's hardware class; a rented host | Same class as production, recorded in the fingerprint | P16 | 06 s10(2,6) |
| OQ-55 | [D] Approval for light read-only timings and counts on the live instance | per request; none | Case by case, never as pass/fail | P16 | 06 s8 |
| OQ-56 | [E] Performance unknowns: which GET routes write, static cache headers and ETags, real OFF table size, allocation counting in Rattle (S19) | read handlers; counts only | Do before the live allow-list and before OC-07 | P16 | 06 s10(3-5), OC-07, S19 |
