# 10 - Testing and parity

Status: design proposal. Nothing in this document has been executed. The Go application is the behavioural oracle until cutover; the new application is "done" for a feature only when the parity row for that feature is green (section 3) and no unexplained difference remains in the divergence register (section 2.5).

Inputs: `01` (DEF-xx, U-xx), `02` (F-001..F-050, R-xx), `15` (stack), `09` (migration), raw audits (`http-ui.md`, `domain.md`, `database.md`).

Facts about the oracle that shape this plan:

- Existing automated tests: 13 domain packages pass; **`internal/app` and `internal/db` tests were never run by any audit** (P01 ran them: `oracle/notes/s-t6-baseline.md`). Coverage gaps by name search (DEF-35): REST API v1, water and workout handlers, admin endpoints, `internal/service`, `internal/domain`, `WorkoutKcal`, premium-gating truth table. For those features the oracle has no tests, so parity tests must first be written **against the Go app** and pass there (characterisation tests) before they mean anything.
- The oracle itself has defects (DEF-01..43). A parity test must say whether it asserts "same as Go" or "the decided fix" (section 2.5).
- The parity harness is **external to the product**: written in Go, test-only, living in the oracle worktree so it can import oracle packages for golden vectors. It drives the Rust binary through the CLI, HTTP and SQLite files, so one driver runs both apps. Unit, property and golden-vector tests of the new code are ordinary `cargo test` tests in the workspace `rust/`.
- What this document says about a crate is to confirm in P04 (`15`).

Conventions: DH-* differential HTTP scenarios, GV-* golden-vector suites, PR-* property suites, FX-* library contract tests, E2E-* browser scenarios, MG-* migration tests (defined in `09`), SC-* security tests, PF-* performance tests, CF-* config combinations.

## 1. Test pyramid

| Tier | What | Oracle relation | Runs | Gate |
|---|---|---|---|---|
| T0 Types and static checks | types that keep invalid values from being built, `#![forbid(unsafe_code)]` in `nutreek-domain`, `cargo fmt`, `clippy -D warnings`, `cargo deny` | none; GV suites tie the code to Go behaviour | every commit | merge |
| T1 Unit and property | Per module, incl. error paths. Property tests: round trips, monotonicity, idempotence (`Open(Seal(x))==x`, `Estimate` minimal packs, `InQuiet` wrap) | none (properties are independent of Go) | every commit | merge |
| T2 Golden vectors | Go oracle packages run on generated inputs (edge lists plus seeded random, about 10^5 per function); outputs stored as JSONL with floats as IEEE bit patterns; `cargo test` compares **bitwise**, on amd64 and on arm64 (section 5) | direct | every commit (vectors checked in, generated on demand) | merge |
| T3 Library contract | The behaviour we rely on in SQLite and in the crypto, TLS and image crates, failure cases included (SQLite BUSY/CONSTRAINT/NOMEM, crypto wrong tag, TLS cert failure, image decoder on hostile files) | none | every commit | merge |
| T4 Integration | In-process app plus real SQLite plus fakes for outbound services (mock OIDC IdP, SMTP sink, push service, OFF server, store plugin, DNS server with rebinding behaviour, recipe site) | partial (fakes shared with oracle runs) | every commit (fast subset), nightly (full) | merge / nightly |
| T5 Differential HTTP | Same scenario to Go and new app on identical DB copies, compare normalised responses and DB state (section 4) | the main parity instrument | nightly and before each milestone | release |
| T6 Browser E2E | Real browser (headless Chromium) drives both apps through user journeys: HTMX swaps, drag and drop, offline queues, service worker, passkey virtual authenticator, barcode scanner stub | direct | nightly | release |
| T7 Migration | `09` gates on synthetic fixtures and, locally only, on real backups | Go app reads the round-tripped DB | CI (synthetic), manual (real) | cutover |
| T8 Non-functional | Performance, soak, fault injection, security scanning and fuzzing (sections 7, 9) | Go baseline | weekly and before release | release |

Ratios (guidance, not a quota): T0-T2 are cheap and cover the numeric core; T5 carries most of the risk reduction for HTML/HTMX behaviour; T6 stays small (about 25 journeys) because it is slow.

### 1.1 Pure modules: properties and golden vectors

From the "formal proof candidate" notes of `domain.md`. These modules do no I/O. Each property is a property test; GV-* checks that the results equal Go.

| Module | Property | Vector suite |
|---|---|---|
| `macros` (R-01, R-02, R-11) | totals are sums of per-item values; grams conversion; no overflow/NaN propagation policy; cheat replacement | GV-macros |
| `notify.Due`, `InQuiet`, key uniqueness (R-23) | window semantics, wrap-around, unique keys per (reminder, slot, day) | GV-notify |
| `stores.Estimate`, `cents`, product validation ranges (R-25, R-26) | `packs*size >= need - eps`, minimality, monotone in need | GV-stores |
| SSRF predicate `blocked(ip)` (R-24) | every address in the listed CIDRs is blocked; IPv4-mapped IPv6 unmapped first | GV-ssrf (+ exhaustive boundary list) |
| `household` scaling (R-18, R-19) | rounding steps, ratio exactly 1 case, per-person sums | GV-household |
| `tdee`, `profile` (R-05..R-07) | formula tables, range clamps, confidence tiers | GV-tdee |
| shopping aggregation (R-14..R-17) | totals per ingredient, merge/undo invariants, grouping | GV-shopping |
| i18n key resolution, template escaping | output is escaped on every sink (checked structurally) | PR-escape |
| quantity/date/time parsers | no panics on any byte input | PR-fuzz |

Outside this list: the weekly generator's PRNG choices (R-12; weeks are stored, so equality with Go is decided by OQ-34 after check 4 of `15`; invariants are tested in any case: constraints satisfied, kcal within tolerance, determinism per seed in the new app), HTTP, TLS, crypto, image codecs.

## 2. Go as oracle: differential testing

### 2.1 Principle

Two servers, same inputs, compare outputs:

```
fixture DB --copy--> DB-A (Go oracle, pinned commit/image digest)
          \--copy--> DB-B (new app, migrated in place with `09` migrate or built natively)
scenario (data) --> driver --> Go    --> normalise --\
                         \---> new   --> normalise ---+--> diff --> allowed? (divergence register) --> pass/fail
                  after each scenario: logical DB dump A vs B ----^
```

- Same fixtures, fixed clock, fixed locale/zone. The harness controls time by environment: oracle via an injected `TZ` and a fake-clock build tag **in the oracle worktree only** (small patch kept outside the product, listed in the oracle repo as a test patch), new app via a `NUTREEK_TEST_CLOCK` read only in test builds. No test clock code in release builds (checked by a build-flag test).
- All outbound calls go to the shared fakes (T4) through `NUTREEK_*_URL` overrides that already exist (OFF, SMTP host, OIDC issuer, stores allow-private). Both apps see the same fake responses.
- Randomness: seeded where the oracle allows it; where it does not (session ids, tokens, demo names, generator), the comparison ignores the value and checks the format.

### 2.2 Scenario format (record/replay of requests)

A scenario is a checked-in YAML/JSON file, not a binary capture:

```
name: shopping/tick-and-merge
config: CF-02            # one of the config profiles (section 8)
fixture: fx-weekly-two-users
clock: 2026-03-04T09:00:00+01:00
steps:
  - login: {user: u1}                      # logs in through the real login form
  - get:  {path: /shopping-list, extract: {csrf: 'input[name=csrf_token]@value', list: 'a[href^=/shopping-list/]@href~/(\d+)'}}
  - post: {path: /shopping-list/${list}/items/12/toggle, form: {csrf_token: ${csrf}}, headers: {HX-Request: "true"}}
  - assert-db: [shopping_list_items_state, weekly_plans_count]   # named canonical queries
```

Recording: scenarios are **authored from three sources**, never copied from production traffic with bodies:

1. **Route table sweep**: for every route in `router.go` (237 registrations; 02 notes the table varies by config), a generated minimal scenario (GET: status, headers; POST: valid and invalid body), so no route silently disappears. A route-table diff (path, method, middleware chain) between Go and new is itself a test (DH-routes).
2. **Browser-driven capture**: Playwright journeys run once against the Go app behind a recording reverse proxy; the proxy writes a HAR. A converter turns HAR into the scenario format, replacing tokens and ids with extractors (CSRF value, session cookie, ids returned in redirects or HTML). Result is reviewed by a human and committed. This is the "record" step; replay is the driver in the diagram.
3. **Hand-written characterisation scenarios** for rules and edge cases the audits list (409 on reorder conflict, `cid` idempotency, 204 semantics of the offline queues, 403 vs 404 ownership split, last-write behaviour of the weight upsert).

Shadow replay of real usage (optional, owner opt-in, pre-cutover, `09` section 14): from the Go request log (method, path, query, status; the log masks tokens, no bodies) extract the GET set of a week. Replay those GETs, authenticated as the owner on a **copy** of the snapshot, against Go-on-copy-A and new-on-copy-B. Compare structurally. Nothing from the live instance is written anywhere; the log extract stays local. POSTs are never replayed.

### 2.3 Normalisation (what is erased before comparing)

| Volatile item | Handling |
|---|---|
| CSRF token values (form field, cookie, `X-CSRF-Token`) | replaced by `<CSRF>`; presence and placement are compared |
| Session and CSRF cookie values | replaced; flags (`HttpOnly`, `SameSite`, `Secure`, `Path`, `Max-Age`) compared |
| `X-Request-Id`, `Date`, `Set-Cookie` expiry dates | removed or compared as relative durations |
| Build fingerprint (`X-Nutreek-Build`, `?v=` on static URLs, service-worker cache name) | replaced by `<BUILD>` |
| Absolute timestamps rendered from `now` | the clock is fixed; remaining differences are failures |
| Server-chosen ids (`id=` in HTML) | **not** normalised: with identical DB copies ids must match; a mismatch is a finding (id allocation order) |
| HTML whitespace, attribute order, `class` token order | canonicalised by an HTML parser (tree compare) |
| Inline `<script>` bodies and `style` blocks | excluded from the structural compare (CSP work, DEF-09); covered by E2E |
| Non-deterministic server ordering (DEF-16: `sort_order` in `Generate`, map iteration in `Tick`) | compared as sets, with the exception listed in the register |
| Random display data (demo names) | format check only |

### 2.4 Comparison levels

Decided 2026-12-20 (OQ-09): until cutover the new UI is a parity UI that reproduces the current DOM and flows, so the Structural level below applies unchanged and the Go-oracle DOM comparison stays valid. The direction A redesign (07, 08) ships after cutover as a later skin/phase; its intended DOM differences are listed in the divergence register (2.5) when that phase starts, and the Structural comparison is then re-baselined against the parity build instead of Go.

| Level | Applies to | Rule |
|---|---|---|
| Strict | JSON APIs (`/api/v1`, `/healthz` body once read, exports), `manifest.webmanifest`, redirects (`Location`), status codes, response headers set by the app, cookies' attributes, `HX-*` response headers, 204/409/429 semantics | byte-equal after normalisation |
| Structural | HTML pages and fragments | DOM tree: element names, ids, `name/value/type/action/method` of form controls, `href`s, `hx-*` and `data-*` attributes, class set, visible text. Differences in order of unrelated siblings are failures |
| Behavioural | client behaviour (queues, swipe, drag and drop, service worker, push permission flow) | E2E only |
| Numeric | any rendered number derived from floats | the **text** is compared (so rounding at display is covered); for golden vectors the **bits** |

### 2.5 Divergence register (intentional differences)

Every difference found by T5 is classified once. Anything not in this register is a bug in the new app (or a discovery about the oracle that needs an owner decision). Entries are created by owner decisions, first those of `01` section 14. The register is `contract/deviations.md`: 04, 05, 06, 11, 13 and 14 cite its ids and define none of their own; where the table below differs from it, the file wins; DV-17 and later are only there.

| ID | Divergence | Go behaviour (oracle) | New behaviour | Test asserts |
|---|---|---|---|---|
| DV-01 | API CSRF (DEF-01) | `POST /api/v1/*` with Bearer only: 403 (latent bug) | Bearer-authenticated `/api/v1` requests exempt; cookie-authenticated ones still need CSRF | new behaviour, plus "cookie-authenticated POST to /api/v1 without token is 403" in both |
| DV-02 | Login timing (DEF-07) | unknown email returns faster | equalised | statistical SC test only; HTTP-level same |
| DV-03 | Security headers (DEF-09) | CSP with `unsafe-inline` for scripts and styles, no HSTS | **Phase A: none, the same header set byte for byte.** After Phase A, as a separate change: CSP without inline scripts (once the handlers listed in `11` 2.2 are converted) and HSTS | Phase A: header equality with Go. Later: header test and E2E that pages work under the new CSP |
| DV-04 | Withdrawn 2026-12-24: deleting a user others depend on (DEF-02) | succeeds since easly1989/nutreek#398 and #401 | **no difference** | DB state equal to Go |
| DV-05 | Deleting a used template (DEF-04) | 500 (foreign key) | refused with a message. A recipe in use (DEF-03) is refused in both since easly1989/nutreek#395 | new behaviour |
| DV-06 | Email uniqueness (DEF-39) | the app lowercases and trims the email on create and on lookup, so `A@x` and `a@x` are the same account; the database index alone is case-sensitive | **the same normalisation, kept.** Phase B only adds a unique index on `lower(email)` as a safety net (`09`) | register and log in with mixed case and outer spaces, equal in both apps; a duplicate census is a check only |
| DV-07 | Registration policy (DEF-08) | open: `/register` is always mounted outside demo and there is no setting | open as in Go by default; `NUTREEK_REGISTRATION_OPEN=false` closes it | `/register` answers as in Go on every profile |
| DV-08 | MFA for passkey/SSO (DEF-10) | skipped | none: skipped (owner, 2026-12-24) | auth matrix |
| DV-09 | `Generate` read-side effects (DEF-16, DEF-17) | creates empty plan rows on report read | a read creates no row (OQ-30, decided 2026-12-24) | the reads run on a connection that cannot write |
| DV-10 | Sessions | gob in `sessions` (SCS) | new table, hashed token; Go's rows stay unread | one login per device after cutover (MG-06); lifetimes and cookie flags equal |
| DV-11 | Server timeouts (DEF-12) | none except header read | request and idle timeouts | slow-client test |
| DV-12 | Shopping vs cheats (DEF-15; the variations are DV-52, decided 2026-12-24). The TDEE multiplier tables (DEF-18) and the 6-day span (DEF-19) are DV-56 and DV-54, decided the same day | as audited | **preserved in Phase A unless the owner decides otherwise**: numeric parity first, fix as a separate, labelled change | GV vectors keep the Go answer; decision recorded in the matrix risk cell |
| DV-13 | Rate limiter state (DEF-11) | memory only | per-IP windows identical; failure counters per typed email, and per account in a browser that signed in before, survive restarts | restart test |
| DV-14 | Withdrawn 2026-12-22 (`15`): reverse proxy is mandatory | the binary can serve a bare port | **no difference**: a bare port works as in Go | header tests run against the bare port, equal to Go |
| DV-15 | Stored non-finite floats | a stored `NaN` or infinity is read and flows into the totals | rejected when the row is decoded, with an error that names the row; the value is not changed | fixture row with an infinity (SQLite stores `NaN` as NULL); `inspect` counts such rows before the cutover, 0 expected |
| DV-16 | Order of summation in shopping totals | Go iterates over a map, so the last bits of a total can differ between two runs where three or more rows are merged into one | one fixed order (ascending ingredient id, then source order) | bit-exact otherwise; there, equal after display rounding, and within 1e-9 relative on the raw value |

Rule: a fix is never combined with the port of the same code in one step. Port to green parity, then change behaviour behind a row of this register.

## 3. Parity matrix

One row per merged feature, F-001..F-050 (50 rows; count verified in section 3.2). Column meanings:

- **Current implementation**: location and key behaviour in Go (from `02`).
- **New implementation**: design intent for the Rust app; the crates are those of `15`, module names are proposals, not commitments.
- **Parity test**: the test families that must be green (definitions: sections 2, 4-9).
- **Status**: `Not started` for every row today (nothing is implemented); later values: `Spec` (spec written), `Impl`, `Parity` (parity tests green), `Done` (also E2E, security and perf rows green).
- **Risk**: H/M/L for **the port** (not the feature's business value), with the reason.

| Feature | Current implementation | New implementation | Parity test | Status | Risk |
|---|---|---|---|---|---|
| F-001 App shell, layout, navigation | `html/template` per language x page, sidebar/modals/toasts, 36 first-party JS files, inline scripts | SSR templates (`askama`, HTML escaping by default), same HTML structure and classes, JS files copied unchanged; inline scripts stay inline in Phase A (DV-03). Client behaviours that must survive: image zoom on hover (`zoom.js`), scrolling of long names (`marquee.js`, still with reduced motion), forms that empty and refocus after a success (`reset.js`), the notice that a page left open meets a new version (`X-Nutreek-Build` compared by `updates.js` on the next HTMX answer) | DH structural on every page; E2E-01 (nav, modals, toasts, 429 toast, offline toast), E2E-11 (zoom, marquee, reset), E2E-12 (new-version notice) | Not started | M: every template is rewritten; largest HTML surface |
| F-002 Static assets, cache busting | embedded `/static`, `X-Nutreek-Build` 12-hex fingerprint, SW cache name | files embedded at build or served from image; same fingerprint scheme; Tailwind v3.4.17 CSS built in the image build | DH-static (bytes, headers, no Cache-Control parity or decided change); build test fails if `tailwind.css` missing (DEF-34) | Not started | L |
| F-003 Health check | `GET /healthz` 200/503 on DB ping; `-healthcheck` flag | same route and flag (healthcheck is a mode of the same binary); DB ping through `rusqlite` | DH-health; container test (compose healthcheck returns 0); fault test: DB unreadable gives 503 | Not started | L |
| F-004 Landing / signed-out home | `GET /` branches on session; per-language/device webp | same; demo variant behind config | DH-landing both languages and demo flag; E2E image presence | Not started | L |
| F-005 Local registration | `/register`, `net/mail` parse, name <= 64, password 8-72 bytes, 5/min/IP, auto sign-in, onboarding redirect | same rules; address parser must match `net/mail` on a vector list; `bcrypt` crate, cost 12; registration open as in Go (DV-07); email lowercased and trimmed (DV-06) | DH-auth-register (valid, dup 422, bad email list from GV-mail, 72/73 bytes); rate-limit test CF; SC-reg | Not started | H: email parser divergence, security policy decision |
| F-006 Local login and logout | `/login`, bcrypt cost 12, same message for unknown/wrong, 5/min/IP never reset, `RenewToken`, MFA branch, logout destroys session | same observable behaviour; dummy-hash path (DV-02); session store in new table; cookie `nutreek_session` same flags | DH-auth-login (all branches); SC-timing; SC-fixation (token changes on login); cookie flag test | Not started | H: bcrypt compatibility, session design |
| F-007 Session invalidation on password change | session stores password-hash fingerprint; mismatch logs out; sessions without stamp dropped | same semantic, new fingerprint bytes; checked on every request | DH-auth-pwstamp (two sessions, change password in one, other must be rejected); MG-sessions | Not started | M: Go test coverage only partial |
| F-008 Password reset by email | `/forgot`, `/reset/{token}`; token hashed, 1 h TTL, 15 min gap, 5/min/IP + 1/min/email, identical response; mounted only with SMTP+BASE_URL+FROM | same; SMTP through `lettre` (STARTTLS/TLS/none; private SMTP hosts allowed, `11` row 9); token in URL path kept for compatibility of emailed links in flight, log masking kept | DH-reset with SMTP sink: mail content (headers, link shape), same response for unknown email, expiry, reuse; CF-SMTP combinations | Not started | M: no Go test for end-to-end flow beyond `recovery_test.go` |
| F-009 Two-factor auth | TOTP (SHA-1, 6 digits, +-1 step, replay guard `last_step`), email code 10 min / 1 per min, 10 recovery codes, 5 failures lock 5 min in DB, sealed TOTP secret | `totp-rs` and `aes-gcm`; legacy sealed envelope read (`09` 7); lockout logic pure and property-tested; compare-and-set updates in one SQL statement; the enrolment QR code (`otpauth://` address, error correction level M, inline SVG with a quiet zone) drawn by a QR encoder crate (to confirm in P04) | GV-totp (RFC 6238 vectors + Go outputs), QR decode-back (an independent decoder reads the drawn SVG of both apps and returns exactly the address that `mfa.URI` of Go builds for the same issuer, account and fixed secret, for short and long accounts), SC-mfa matrix (section 6), DH-2fa flows, MG-sealed (open Go-sealed secrets) | Not started | H: security sensitive, format dependency on SECRET_KEY |
| F-010 Passkeys (WebAuthn) | go-webauthn; RP ID = host of BASE_URL; ceremony TTL 5 min; max 10/user; 20/min/IP; credential JSON library-specific | `passkey-auth`. Registration must offer and accept the same ten algorithms as Go (sign-in confirmed in P04b, `spikes/passkeys.md`; registration still to test): ES256, ES384, ES512, RS256, RS384, RS512, PS256, PS384, PS512, EdDSA. Existing rows are read in place (`09` 9) | virtual-authenticator E2E (register, login, delete, sign-count), recorded real assertions replayed against existing rows (MG-passkey), one registration and login per algorithm, fuzz PR-cbor | Not started | H: `passkey-auth` signs in with the go-webauthn rows (P04b), on synthetic keys only; P2 feature so can slip if unused (Q-M-04) |
| F-011 Single sign-on (OIDC) | go-oidc + oauth2; PKCE S256, nonce, `email_verified` required, link by password, optional auto-create, pending link 10 min, 20/min/IP | `openidconnect` over `rustls`. Accepted algorithms as go-oidc: those the provider advertises among ES256/384/512, RS256/384/512, PS256/384/512 and EdDSA; RS256 when it advertises none. A private issuer address is allowed (`11` row 9); discovery and JWKS caching with bounds | mock IdP scenarios (happy, one per algorithm, an algorithm not advertised, `none` and HS256 refused, issuer on a private address, unverified email, bad nonce, bad signature, expired, wrong audience, issuer mismatch, link flow, auto-create), CF-OIDC | Not started | H: JWT/JWKS handling, algorithm set of the crate to confirm in P04 |
| F-012 Rate limiting and client IP | in-memory fixed-window per IP, IPv6 /64, trusted-proxy XFF right-to-left, limits table (`http-ui.md` 2.4) | same limits and windows (pure module, property-tested bucket arithmetic); clock from monotonic source | DH-ratelimit per limiter (Nth+1 request is 429 with `Retry` semantics as Go), XFF cases (trusted/untrusted/garbage, IPv6, mapped), restart behaviour (DV-13) | Not started | M |
| F-013 CSRF protection | nosurf; globs `/admin/*`, `/api/*` (do not match `/api/v1/*`, DEF-01); cookie `csrf_token`; `X-CSRF-Token` accepted; origin checked by `Sec-Fetch-Site`, then `Origin`, then `Referer` | same cookie, masked token and origin check (`04` D-09); exemptions explicit by route class (DV-01); offline queues keep contract (R-3) | DH-csrf (every POST route without token = 403, with token = ok, queue replay with stale token), SC-csrf, DV-01 tests both ways | Not started | H: bug-for-bug question, queue contract |
| F-014 Security headers, request logging | five headers incl. CSP with `unsafe-inline` and `wasm-unsafe-eval`; request id; log masks tokens | same header set with the same CSP, no HSTS (DV-03); structured log with masking; request id | SC-headers exact header list per route class; log test: no token/password/cookie in log lines (grep fixture) | Not started | L in Phase A; M for the later CSP change (15 inline handlers, 18 inline script blocks) |
| F-015 Response compression | gzip level 5 for text, skipped for Range; images/fonts/manifest not compressed | in-process as in Go: gzip level 5, same type list, skipped for Range (`tower-http` layer, to confirm in P04) | DH-gzip (Accept-Encoding, Content-Length/Vary, Range); size check on 300 KB shopping page | Not started | L |
| F-016 Language and i18n runtime | go-i18n v2, it/en catalogs, locale from user, `lang` cookie (1 y), Accept-Language; `next` sanitised; keys with fallback to en; `i18ncheck` in CI | catalog loader reading the **same** TOML/JSON catalogs; plural rules for it/en reimplemented; `i18ncheck` ported as a build check | catalog parity (every key, every plural form, both languages render identical strings: GV-i18n), `next` open-redirect vectors (SC), DH-language | Not started | M: plural/format semantics |
| F-017 Appearance (theme mode, accent) | cookies `tema_modo`, `tema_colore`, legacy `theme`; server-rendered classes; JS writes cookies | same cookie names and values (R-6), same render | DH-appearance matrix (3 modes x 4 accents x legacy cookie); E2E-02 | Not started | L |
| F-018 Macro and calorie computation | `internal/macros`, unrounded float64, cheats replace items, customizations override recipe, servings <= 0 gives zero | pure module in `nutreek-domain`, property-tested for no panic and no overflow; same operation order; `f64` = IEEE double | GV-macros bitwise (inputs from fixtures, edge lists: zero servings, negative per-100, missing unit weight), DH-numbers on dashboard, week export compare | Not started | H: float semantics must be reproduced explicitly (DEF-23) |
| F-019 Piece (unit weight) support | `Grams()` with fallback to grams, `ParseUnitWeightG` for OFF quantity text, unit change handling in DB layer | same; parser is a pure function, fuzzed: no panic on any input | GV-pieces over a corpus of OFF quantity strings (`6 x 25 g`, `1 L`, locale variants), DB test for removing unit weight in use | Not started | M |
| F-020 Weekly planner dashboard | `plan_handlers.go` ~1250 lines; fragments per day; 409 on reorder conflict; `X-Week-Queue` gives 204; OOB pill swap; push-url | handlers split by concern; same fragment URLs and HX headers; same ordering rules | DH-dashboard (all POST routes listed in F-020, valid and conflicting), DB-state diff; reminders of the week are `meals` rows with `is_reminder = 1` (time, note, no food): excluded from totals, shopping, copy counts and CSV import exactly as in Go; E2E-03 (day tabs, swipe, drag and drop of meals and items within and between days, queue offline replay) | Not started | H: biggest surface, HTMX semantics |
| F-021 Item picker and replace dialogs | live picker (tabs, barcode, stores), replace ranking (R-04), `#modal-host-2`, search 60/min/IP, debounce in JS | same endpoints; FTS5 queries built with the same `buildFTSMatch` logic; ranking pure module | DH-search with golden queries on a fixed OFF fixture (result order compared), GV-replace, E2E-04 (scanner stub) | Not started | H: FTS query builder and ranking equality |
| F-022 Adherence, streaks, replacement ranking | `adherence.go` (daily = 100 minus kcal deviation by cheats), week average, streak; `replace.go` | pure modules, property-tested ranges (0..100) | GV-adherence (week with nothing planned = 0, zero planned kcal with cheats = 0), GV-replace | Not started | M |
| F-023 Item move, customize, cheat meals, household split | move/customize/cheat handlers; HX-Redirect/204; quantity 0 = not eaten; one cheat replaces **all** planned items of the meal in the totals (`macros.ForMealEffective`) and the whole meal is skipped by the shopping list; planned items stay visible, struck through | same; XOR invariants enforced in code and CHECK | DH-move/customize/cheat (including failure paths), DB invariant checks (V-19 style), GV-household with F-038 | Not started | M |
| F-024 Weekly templates and plan generation | templates and slots, apply/copy/reset; generator (greedy, Go `math/rand` seeded by `weekStart.Unix()`); premium `auto_plan` | same flows; generator with Go's random sequence or its own (OQ-34; stored weeks do not depend on it, U-38); one transaction for plan + source plan (DEF-22, DV-30) | DH-templates; PR-generator invariants (constraints, kcal tolerance, refusal conditions: no target, no variations, week not empty); DB atomicity test | Not started | M: generator equality still open (OQ-34) |
| F-025 Nutritionist plan editor | `/piano-nutrizionale` + redirects from `/nutrizionista/*`, plan/types/variations/items, one active plan (partial unique index) | same Italian URLs and redirects (R-6); same FK intent with deletion policy (Q-M-03) | DH-nutritionist (routes, redirects, ownership 403/404), DV-05 tests | Not started | M |
| F-026 Workouts, water log, daily goal | `/allenamento*`, `/water*`; 11 seeded activities; `kcal_burned` snapshot at insert; 70 kg reference; water target <= 0 gives 2000; widget swap by outerHTML | same; kcal formula from Go characterised first (U-35, no tests exist) | characterisation tests written against Go first (CT-workout, CT-water), then DH-workout/water, GV-workout-kcal, E2E-05 (water undo) | Not started | M: zero tests in oracle |
| F-027 Shopping list | `shopping_*.go`, generate from 1-4 weeks, ticking, ignore, merge/undo, grouping, custom order (`row_key`), `cid` idempotency 1 day, `X-Shop-Queue`, ~300 KB HTML; search box, collapsible "not needed" and "in the cart" sections, swipe right = ignore and left = delete (manual items only), grouping none / category / own order with drag or arrows, pantry check have / some + quantity / need, print, keep the screen on (`awake.js`) | same contract (R-3); generation module pure (aggregation) plus DB writer; idempotency store in a table | DH-shopping (very large scenario set, 40+), GV-shopping, DB-state diff, E2E-06 (offline queue + replay + stale CSRF), E2E-10 (search, sections kept open after a swap, swipe, reorder, pantry check, keep-awake), PF-shopping | Not started | H: most complex client-server contract; cheats as in Go (DV-12); variations and changes by hand differ (DV-49 to DV-52) |
| F-028 Recipes library | `/recipes*`, per-user unique NOCASE name, drafts hidden, duplicate, bulk delete, public sharing, per-serving nutrition | same; NOCASE comes from SQLite (`09` 1) | DH-recipes (list, search, create/edit, 403 vs 404, duplicate name ASCII vs non-ASCII case), DV-04/05 deletion tests, GV-recipe-serving | Not started | M |
| F-029 Recipe import from URL | `recipeimport`; JSON-LD, 10 s, <= 5 redirects, 5 MiB, scheme check, one SSRF guard on the dialled address (three before easly1989/nutreek#394, DEF-29) | single egress module with resolve-validate-pin (`11` 2, row 9); HTML/JSON-LD parser (crate to confirm in P04; no panic, fuzzed) | recipe-site fake with fixtures (HTML-escaped JSON, `@graph`, negative yield, huge page), SC-ssrf-rebinding, PR-fuzz-html | Not started | H: parser + SSRF |
| F-030 Recipe photos | `photo` package: JPEG/PNG decode, 1200 px, 160 px thumb, metadata stripped, 16 Mpx cap, one decode at a time, etag; EXIF orientation not applied | `image` and `kamadak-exif` in-process, on a blocking thread, one decode at a time; same limits, checked before the full decode | upload corpus (valid, 16 Mpx+1, decompression bombs, truncated, polyglot), output dimension and etag-format check, photo GET conditional requests (304), PF-image | Not started | H: hostile-input decoders in the app process |
| F-031 Ingredients catalog, categories, OFF import | `ingredients_handlers.go` 1300+ lines; shared catalogue (DEF-40); normalisation rules (R-32); `off_aligned`; search by LIKE; "move uses" (`POST /ingredients/{id}/move`) points every use of one ingredient in the user's meals, cheats, recipes, nutritionist plan and customizations at another, same unit only, piece rows only when both weigh the same | same; normalisation pure and vector-tested; LIKE search keeps ESCAPE semantics | GV-normalise (ALL-CAPS rule, 200-rune cap, brand), DH-ingredients, DH-categories, search ordering test, per-user category isolation test, move-uses test (counts, unit mismatch refused, other users untouched) | Not started | H: size and shared-catalogue decision |
| F-032 OpenFoodFacts database | `internal/off` 3,556 LOC: CSV bootstrap, deltas, FTS5 rebuild, swap guard 80%, plausibility limits, reconciler; hourly retry | same pipeline; **streaming** gzip inflate (the dump is never held in memory) and CSV parser; HTTP client over `rustls`; crates to confirm in P04 | OFF fake server (dump + deltas + malformed rows), GV-off-parse, GV-inflate (truncated, corrupt and oversized streams, bounded memory), swap-guard tests, interrupted-swap recovery (kill mid-swap), PF-offsync, FTS golden queries (`09` 12.3) | Not started | H: heavy pipeline, large data |
| F-033 Onboarding, profile, body indices | 5-step wizard; BMI, BMR (Mifflin-St Jeor), two multiplier tables (DEF-18), JS twin of protein weight; guided tour on the dashboard (Shepherd, `tour.js`, starts only on `/` when the server asks for it, texts from the catalog) | same formulas (both tables kept, DV-12); JS file reused unchanged | GV-tdee, GV-profile (age by calendar year, sex handling), DH-onboarding all steps, E2E-07, E2E-09 (tour: starts once, steps through, skip and finish are remembered after a reload) | Not started | M |
| F-034 Weight log and trend text | `/profile/peso*`; upsert per user/day; CHECK 0-500; 0.05 kg steady; first-vs-last delta; unparsable date becomes year 1 | same; use `RETURNING` (fixes DEF-21 without behaviour change visible) | DH-weight (second entry same day overwrites), GV-trend (thresholds), bad-date fixture | Not started | L |
| F-035 Statistics and adaptive TDEE | `/stats`, `/tdee/accept`; weekly averages; estimator discards outside (500,8000); confidence 25/50/75/100; creates empty plan rows on read (DEF-17) | same math, but for DV-53 to DV-60; no row is created (DV-09) | GV-tdee-adaptive (8 oracle tests + generated), DH-stats chart data JSON compare, a test that reading creates no row | Not started | M |
| F-036 Settings hub | `/settings*`, password change/delete need password, 5/min; account deletion keeps what others use (DV-04); "keep the screen on" switch, shown only on touch devices with the Wake Lock API | same pages, same deletion | DH-settings; SC-delete (sessions of other devices rejected after deletion, DEF-27: rows deleted by the application in the same transaction, no foreign key in Phase A, `09` 2.3); DB test: no orphans in Go or new tables after delete; E2E-10 (keep-awake: stub of `navigator.wakeLock`, lock asked when visible, asked again on return, nothing where the API is missing) | Not started | H: destructive, policy decision |
| F-037 Data export and import | `/settings/export` JSON (incomplete, DEF-38), week export/import as CSV: `giorno,pasto,tipo,nome,quantita,unita,kcal,proteine,carbs,grassi` plus `ora` when the user shows meal times; Italian fixed words; cheats exported instead of the plan, reminders as `promemoria` rows; import reads by position, only `ingrediente` rows, into meals that exist, no real size limit outside the demo (the 2 MB of `ParseMultipartForm` is only the memory threshold), comma or point decimals | both formats kept byte-identical in Phase A, except DV-208 and DV-209; extend only through a new endpoint/version | DH-export strict byte compare; import round trip (export Go week, import in new and the reverse); fuzz of the import parser | Not started | M: import validation not audited |
| F-038 Household members | max 6 people, per-item quantities rounded to steps, skips, shares with `person_id = 0` | `household` pure module; max-6 check inside one transaction (DEF-22, DV-30) | GV-household (ratio exactly 1, cheat scaling, rounding), DH-household, concurrency test: two parallel adds at count 5 give one winner | Not started | M |
| F-039 Price stores and estimate | `stores`: plugin contract (`/search`, `/product`, `/availability`), URL rule, validation ranges, built-in `builtin://` handlers, sealed token, estimate in whole packs | same contract and validation; the built-in stores (`builtin://`, in Go an in-process `http.Handler` each, from the `nutreek-store-plugins` module) become **in-process Rust modules** behind the same interface, with their requests through the egress module; HTTP plugins unchanged; token sealing per `11` 4 | plugin fake (valid, oversize, redirect, bad product, wrong id), GV-stores, recorded answers of each built-in store replayed in Go and new, SC-ssrf, MG-sealed, DH-stores UI | Not started | M |
| F-040 Reminders, notifications, Web Push | 1-min ticker, 2-min window, quiet hours, exactly once via `MarkSent`, VAPID, push to all devices, 404/410/401/403 delete subscription | scheduler task plus pure `due`; Web Push through `web-push` (payload encryption and VAPID signature); existing subscriptions and VAPID keys used as they are | GV-notify (grid of times and zones incl. DST transitions), push service fake (payload decrypts with a reference implementation), exactly-once under two instances, restart test (no duplicates), a push to a subscription created by the Go app | Not started | H: aes128gcm push encryption, time zone database |
| F-041 PWA manifest and service worker | dynamic manifest by accent, versioned `sw.js`, no-cache, `Vary: Cookie` | same bytes for `sw.js` apart from the version, same manifest | DH-pwa strict compare, E2E-08 (install, update flow, cache name changes), E2E-12 (notice on an open page after a new build) | Not started | L |
| F-042 API tokens and REST API v1 | tokens `nutreek_` + 32 hex bytes, SHA-256 hex stored, Bearer, no scopes, no rate limit, premium `api_access` | same format and hash; CSRF exemption fixed (DV-01); consider a rate limit (new, not parity) | characterisation tests against Go first (**none exist**), DH-api for each endpoint (me, week, ingredients, activities, three POSTs), token created in Go works in new (MG-token) | Not started | H: no oracle tests, latent bug |
| F-043 Admin token endpoints | `X-Admin-Token` constant-time compare; 404 if unset, 403 if wrong; 30/min/IP | same, constant-time compare from a crate (to confirm in P04) | DH-admin (unset, wrong, right, rate limit), SC-timing-compare | Not started | L |
| F-044 Owner panel | `/admin/panel*`; owner by `NUTREEK_OWNER_EMAIL` case-insensitive; features toggles, premium grant/revoke, role change; feature cache invalidated on toggle | same; cache removal or documented TTL | DH-owner (non-owner 404), toggle takes effect immediately, CF-OWNER | Not started | M |
| F-045 Premium gating and subscriptions | order: master off -> allow; owner -> allow; kill switch -> deny; non-premium -> allow; premium needs active subscription; DB error -> allow (DEF-13); 60 s cache | same decision table, extracted as a pure function with an exhaustive truth table; denied on a database error (DV-31) | CT-gating written against Go (no truth-table test exists), then GV-gating over all combinations incl. error and unknown key | Not started | M |
| F-046 Coach mode | role coach; clients; assigned plans become the effective plan (R-22) | same; `EffectivePlanFull` pure core | DH-coach (404 unless coach, one coach per client, assignment ownership), service-level characterisation (no tests exist) | Not started | L |
| F-047 Update notice for the owner | GitHub-hosted `versions.json`; first check 1 min after start then 24 h; dev builds never check | same schedule; JSON parse; repository URL configurable (DEF-24) | update server fake (new version, same, malformed, 404, slow), CF-UPDATE | Not started | L |
| F-048 Public demo mode | separate build with tag `demo`; throwaway users, caps, idle sweep, purge 03:00 UTC, many routes removed | separate build with the Cargo feature `demo` (`04` D-15); same lockdown list | DH-demo-lockdown (every removed route returns what Go returns), purge and idle sweep tests with fake clock, CF-DEMO | Not started | M: touches many routes |
| F-049 Boot, scheduling, operations | env contract (about 40 `NUTREEK_*`), migrations at start, backup scheduler (`VACUUM INTO`, keep N), OFF sync, reconciler, notifier, graceful shutdown 10 s, `-healthcheck`, `-version` | same variables and defaults (unknown or invalid values rejected with the same rule, messages may change), migrations per `09` 2.3 and 3.3, same CLI flags; backups off by default as in Go | CF-config table (every variable: default, invalid, empty = unset), boot tests (bad key, missing prod key), graceful shutdown under load (no lost commit), backup file test (restores, integrity_check) | Not started | H: operational contract with existing env files |
| F-050 Build, release, CI | Tailwind v3.4.17 pinned, 3-stage Docker (amd64/arm64), distroless nonroot, versions.json, govulncheck, golangci-lint | Cargo build of a static musl binary, distroless image; `linux/amd64` and `linux/arm64` (`15`), no CPU feature beyond the baseline of each; `cargo deny` in place of govulncheck, see `11` 8 | build reproducibility test (two builds same digest), image invariants test on both architectures (non-root, no shell, read-only rootfs works, healthcheck), CI pipeline green on clean clone | Not started | M: image and release pipeline rebuilt for two architectures |

### 3.1 Status roll-up rules

- A row reaches `Parity` only when **all** its listed tests exist **and** pass **and** the oracle passes the same tests (a test that fails on the oracle is a defect in the test or an entry in the register).
- `Done` additionally needs: the feature's security rows (section 6) green, its performance budget (section 7) met, its configuration combinations (section 8) green.
- Cutover (`09` section 15) requires every P0 row `Done`, every P1 row at least `Parity`, and any P2 row either `Parity` or explicitly waived by the owner in writing (with the feature switched off or hidden in the new build and the Go app kept reachable for it, which `09` rollback tiers allow).

### 3.2 Count check

Rows in the table above: **50** (F-001 through F-050, no gaps, no duplicates). The harness (`parity-matrix-check`) re-verifies on every CI run by parsing this file: the id set must equal the set of `### F-0nn` headings of `02-feature-inventory.md`.

## 4. Differential HTTP suite, details

### 4.1 Scenario inventory (initial target)

| Group | Scenarios (about) | Notes |
|---|---|---|
| Route sweep | 237 registrations x valid/invalid | generated, runs per config profile where the route exists |
| Auth | 60 | see section 6 |
| Planner (F-020..F-024) | 90 | |
| Shopping (F-027) | 45 | |
| Recipes, ingredients, OFF (F-028..F-032) | 70 | |
| Profile, stats, weights, workouts, water (F-026, F-033..F-035) | 40 | |
| Settings, export, household, stores, notifications (F-036..F-040) | 50 | |
| PWA, API, admin, owner, coach, demo (F-041..F-048) | 50 | |

About 400 scenarios. Each is data, reviewed once, run on every nightly.

### 4.2 Test-order and isolation

Each scenario starts from a fresh DB copy (copy-on-write files; a 20 MB fixture copies in milliseconds). Config is set per scenario. No scenario depends on another.

### 4.3 Handling oracle flakiness

A scenario is run on Go three times at baseline recording; any normalised difference between Go runs is a non-determinism to add to the normaliser (or to the register) before the scenario may be used. This is how DEF-16 (non-deterministic order) will show up.

### 4.4 State comparison

Canonical DB dump = a fixed list of named queries (one per table group) returning rows ordered by primary key, floats as bit patterns, BLOBs as hashes, timestamps as stored. Equal means equal after the scenario. Columns allowed to differ are listed per table in one file (`state-normalisation.yml`): session tables, `notification_log` timing, `created_at` when clock not fixed.

## 5. Unit and golden-vector tests: generation

```
this repo (Go): go run ./oracle/gen  --seed S --out <dir>      one <function>.jsonl each
   line: {"err":null,"fn":"macros.ForMeal","in":{...},"out":{"Kcal":"0x40...","Protein":"0x..."}}
new app: test runner reads vectors, calls the Rust function, compares bits
```

- Generated inputs: hand-written edge lists first (zero, negative, subnormal, NaN rejected, 1e-9 epsilon boundaries, empty strings, maximum lengths, multi-byte names), then seeded random up to a size limit; vectors checked into the repo (size budget: 50 MB total, otherwise regenerate in CI from a pinned oracle commit).
- Vector files are signed by the oracle commit id; regenerating with a different oracle commit is a reviewed change.
- **Architectures.** The float oracle is the amd64 Go build only (`GOAMD64=v1`, no fused multiply-add). Go on arm64 may fuse `x*y + z`, so its results are never used as vectors. The Rust results must equal the vectors bit for bit on amd64 and on arm64: the GV suites run on both, and `nutreek-domain` does not use `mul_add`. A NaN is compared as "is NaN", not by its bits, because the bits of a computed NaN depend on the CPU.
- Where Go returns an error value the vector stores the **error class**, not the message text (messages may be reworded; Italian error strings from `config` are treated as copy, not contract).

## 6. Authentication and security test matrix

Run at T4/T5, on the config profiles where the feature exists. Each cell is a test with a stable id (`SC-auth-nn`).

| Area | Cases |
|---|---|
| Registration | valid; duplicate email (422); invalid addresses (vector list from `net/mail`); name 64/65 characters (DV-70); password 7/8/72/73 bytes; password with NUL and multibyte; 5/min/IP and 6th = 429; IPv6 /64 bucketing; open by default and closed by the setting (DV-07); mixed-case and padded email equals Go (DV-06) |
| Login | valid; unknown email vs wrong password: same body/status; timing ratio across 200 samples each below threshold (DV-02); 5/min/IP counter never reset on success (parity); session renewed (cookie value changes, old token dead); cookie flags dev vs prod; expiry: 30 d absolute, 7 d idle (fake clock) |
| Session | password change kills other sessions (F-007); logout destroys; user deletion kills all sessions (DEF-27, deleted by the application in one transaction); cookie without stamp rejected; cookie tampering; concurrent logins |
| CSRF | every state-changing route: no token 403, wrong token 403, token of another `csrf_token` cookie 403, cross-origin Referer/Origin 403, correct 2xx; queue replay with stale token; `/api/v1` Bearer-only (DV-01), cookie-auth `/api/v1` POST |
| Reset | unknown vs known email identical; link single use; expiry at 1 h; gap 15 min; per-email 1/min; token not in app log; header-injection attempts in address; session of the user dies after reset |
| TOTP | RFC 6238 vectors; +-1 step accepted, +-2 rejected; replay of the same step rejected; setup requires password; sealed secret opens; wrong key = failure not skip (M7 of `09`); disabled when `NUTREEK_SECRET_KEY` unset (CF) |
| Email code | 10 min, 1/min, wrong code counts toward lock |
| Recovery codes | 10 codes, single use, regeneration invalidates, hash scheme equals Go (vectors) |
| Lockout | 5 failures lock 5 min, in the DB, survives restart, unlocks by clock, success resets counter |
| Passkeys | register, login, delete (password re-check), 10-per-user cap, RP ID mismatch rejected, origin mismatch rejected, UV flag handling, sign-count rollback detection, challenge reuse rejected, TTL 5 min |
| OIDC | per `F-011` row; additionally state reuse, callback without start, open redirect in `next`, nonce replay, link flow with MFA (password-confirmed link runs MFA), linked identity (parity: skips MFA, DV-08) |
| API tokens | wrong token, revoked token, token for deleted user, `last_used_at` written, no cookie needed, premium feature gate |
| Admin token | unset = 404; wrong = 403; constant-time compare (statistical); rate limit 30/min/IP |
| Owner | email case-insensitive; non-owner 404 on all panel routes; env change takes effect after restart |
| Premium gating | full truth table (all boolean/state combinations: master, owner, kill switch, premium flag, subscription active/expired/none, DB error, unknown key) generated from the Go decision order and checked in both apps |
| Authorization | every route with an `{id}`: user B cannot read/modify user A's object; 403 vs 404 split equal to Go; public recipes visible but not editable |
| Headers | exact headers per route class (HTML, fragment, JSON, static, `sw.js`); CSP string equal to Go's in Phase A, including `'unsafe-inline'`, `'wasm-unsafe-eval'` and the OFF image host; no HSTS (DV-03) |
| Open redirects | `next` parameters for `/language`, `/login`, SSO |
| Injection | HTML escaping in every template sink (PR-escape: render every page with payload strings in every user-editable field and check DOM for unescaped markup); SQL: all statements prepared (static check) plus quote fuzz on every string parameter |

Cross-app auth checks use two real accounts (A, B) and one owner. Real credentials never appear in tests; fixtures use generated users with a test bcrypt cost (`min cost` hook is allowed in test builds only; a build-flag test proves release builds use cost 12).

## 7. Performance and resource tests

Goal: no regression that the owner would feel, and no new failure mode. **No baseline exists**: the audits measured nothing (U-34, U-37). Procedure: measure Go first on the same hardware class and the same fixtures, then set budgets.

| ID | Test | Measure | Proposed budget (to be confirmed after baseline) |
|---|---|---|---|
| PF-01 | Dashboard GET (week with 4 meals/day, 7 days) | p50/p95 latency, queries per request, allocations | new p95 <= 1.5 x Go p95 |
| PF-02 | Shopping list page (4 weeks, ~300 KB) | same, plus response size and gzip time | same; page <= Go size |
| PF-03 | Recipe list with search typing (10 req/s) | p95; N+1 check: query count must not grow with row count (U-34: `LoadFull`, `ListVisible`, `PerServingByRecipe`) | constant query count |
| PF-04 | Ingredient search (LIKE over local catalogue) and OFF FTS search on 250k rows | p95 | <= Go p95 |
| PF-05 | OFF bootstrap (CSV gz) and delta | wall time, peak RSS, disk | no worse than Go; RSS bounded (streaming) |
| PF-06 | `migrate` (and the fallback `import`) of `09` on a 10x database | duration, RSS, disk | documented, within downtime window |
| PF-07 | Concurrent mix: 20 virtual users (daily-use script) for 30 min | error rate, p99, `database is locked` count (DEF-37), connection count | 0 errors, p99 <= 1 s |
| PF-08 | Photo upload (valid 4 MB JPEG, 16 Mpx edge) | time, RSS peak, one-decode-at-a-time effect | RSS peak <= Go's on the same images |
| PF-09 | Startup: empty DB, 57-migration-equivalent DB, large DB | time to `/healthz` ok | <= Go (no startup `VACUUM`) |
| PF-10 | Soak 72 h with scripted users plus scheduler jobs | RSS slope, FD count, DB size, WAL size, log volume | flat RSS slope, no FD growth |
| PF-11 | Slow-client and slowloris (DV-11) | server stays responsive, connections released by timeouts | pass |
| PF-12 | Image size and cold start in the container | MB, ms | recorded |

Tools: a small Go load driver in the test repo (no network downloads at test time), results as JSON, compared by script. SQLite steps and row decoding may dominate, so PF-03 and PF-04 are early spikes, not end-of-project checks.

## 8. Conditional route and configuration combinations

Route tables differ with configuration (`http-ui.md` R-4). Configuration factors from `http-ui.md` 5.1:

| Factor | Values | Changes |
|---|---|---|
| `NUTREEK_ENV` | dev, prod | Secure cookies, mandatory `SESSION_KEY`; dev without it: cookies not signed, a warning |
| `NUTREEK_BASE_URL` | unset, set | passkeys; prerequisite of SMTP and OIDC |
| SMTP (`HOST`, `FROM`, `TLS` mode starttls/tls/none) | off, on | `/forgot*`, `/reset/*`, email 2FA codes |
| OIDC (`ISSUER`, id, secret, `AUTO_CREATE`) | off, on, on+autocreate | `/auth/oidc/*`, login button |
| `NUTREEK_SECRET_KEY` | unset, set | stores connect, authenticator app |
| `OWNER_EMAIL` and `UPDATE_CHECK` | off, on | owner panel, update banner, `/admin/update` |
| `NUTREEK_PREMIUM_ENABLED` | off, on | gating (F-045) |
| `NUTREEK_ADMIN_TOKEN` | unset, set | `/admin/*` token routes (404 vs 403) |
| `NUTREEK_TRUSTED_PROXIES` | unset, list, `none` | client IP, rate-limit buckets |
| `NUTREEK_STORES_ALLOW_PRIVATE` | off, on | SSRF guard for stores |
| Backup, OFF sync, reconcile | on/off | jobs |
| Demo | separate build | routes removed, caps |

Full product of the main nine factors is 512 (fewer after constraints: SMTP and OIDC need BASE_URL). The policy:

1. **Mandatory anchor profiles** (always run, every nightly):

| ID | Profile | Why |
|---|---|---|
| CF-00 | dev, nothing else set | minimum; no session key: sessions are in the database and outlive a restart |
| CF-01 | prod, shipped compose defaults (`SESSION_KEY`, `ADMIN_TOKEN`, OFF and reconcile vars, no BASE_URL) | what the owner runs today |
| CF-02 | prod with everything on: BASE_URL, SMTP, OIDC (auto-create), SECRET_KEY, OWNER+UPDATE, PREMIUM, ADMIN_TOKEN, TRUSTED_PROXIES | all routes mounted |
| CF-03 | CF-01 + BASE_URL only (passkeys on) | |
| CF-04 | CF-03 + SMTP | reset flow, email 2FA |
| CF-05 | CF-03 + OIDC (manual link only), CF-06 same with auto-create | |
| CF-07 | CF-01 + SECRET_KEY (TOTP app, stores) | |
| CF-08 | CF-01 + OWNER+UPDATE | |
| CF-09 | CF-01 + PREMIUM | gating truth table |
| CF-10 | CF-01 without ADMIN_TOKEN | 404 vs 403 |
| CF-11 | CF-01 with TRUSTED_PROXIES list; CF-12 with `none` | IP bucketing |
| CF-13 | demo mode | lockdown list |
| CF-14 | invalid combinations (SMTP without BASE_URL, OIDC without secret, SECRET_KEY 15 chars, prod without SESSION_KEY, `TRUSTED_PROXIES=/0`) | startup must refuse; message class equal |

2. **Pairwise coverage**: a generated covering array over the nine main factors (constraints applied) must cover every valid pair of values. The CI step computes the array, fails if a valid pair is not covered by the union of the anchors and generated profiles, and writes the list into the nightly report. (Expected size: below 12 profiles; to be computed by the generator, not asserted here.)
3. **Route-set assertion per profile**: the sorted `(method, path)` set from the Go oracle under the profile equals the set in the new app (DH-routes). A route present in one and not the other is a failure, unless it is in the register.
4. Every feature row that is conditional (F-008, F-009 authenticator app, F-010, F-011, F-039, F-040 push (VAPID), F-043, F-044, F-047, F-048) lists its profiles in its DH scenarios; "feature absent" is tested too (the route returns the same 404/redirect as Go).

## 9. Migration tests

All gates and procedures are in `09`; this is the test plan for them.

| ID | Test |
|---|---|
| MG-01 | Synthetic fixture DB built by replaying the 57 Go migrations and seeding with the generator of the Go demo plus "nasties" (below); `inspect`, `backup`, `migrate` **in place**, `verify` against the backup pass; the "In place" column of V-01..V-20 asserted individually |
| MG-02 | Nasties set: mixed timestamp shapes in every DATETIME column, fractional seconds and offsets in Go-written columns, non-Monday week rows, orphan rows (each FK class), stale `_old` FK reference, duplicate emails differing in case, passkey rows (valid, malformed), sealed secrets (valid, tampered, wrong key), 5 MB photo, ids above 2^31, AUTOINCREMENT gap (`sqlite_sequence` > max id), demo tables present |
| MG-03 | Each nasty has an expected outcome in place: rows and values untouched and listed in the report, or `migrate` refuses (unknown timestamp shape, demo tables with real users, unreadable sealed values); the test asserts the report content, not just success |
| MG-04 | Round trip: `migrate`, scripted writes, `export-go`; the pinned Go app starts on the result; oracle read-only suite passes; checksums of the Go tables equal the live file |
| MG-05 | Sealed secret vectors: Go seals, Rust opens (and the reverse for `export-go`); tamper/wrong key fail |
| MG-06 | Session change: a Go cookie yields the login page, no error; Go's `sessions` rows are still in the file; push subscriptions, API tokens, passkeys and TOTP work without any action by the user |
| MG-07 | Token compatibility: API token created in Go works in new; bcrypt password from Go logs in; recovery code hashes equal |
| MG-08 | FTS: the existing index passes `integrity-check` and golden queries return the same ordered results in Go (on the backup) and new (on the migrated file) |
| MG-09 | Chaos: kill `migrate` at random points (100 runs) and on a full disk; the backup checksum is unchanged, the file is at the old or at a complete new version, restoring the backup gives a file on which the pinned Go app starts; a rerun succeeds |
| MG-10 | Idempotence: a second `migrate` on a migrated file changes nothing; two runs from the same backup produce equal logical dumps |
| MG-11 | Phase B (roadmap P21): foreign-key rebuilds (DEF-02..04: rows, indexes and triggers unchanged, `foreign_key_check` empty, each delete policy exercised on a seeded DB), reseal and VAPID sealing (idempotent, crash-safe), re-hash on login, case-insensitive email constraint with and without duplicates |
| MG-12 | Dry run on a real backup: manual, local, evidence = the signed `migrate-report.json`; real data is never committed |
| MG-13 | Forward migrations of the new app: each applied to a copy of a DB at every previous version; crash between statements leaves DB at old or new version, never a mixture |
| MG-14 | Rollback drill: from CF-01 running new app with writes, execute rollback tiers R1 and R2 of `09` 15.2 and check data (a timed, scripted rehearsal) |
| MG-15 | **Go on a migrated copy:** the pinned Go image starts on a copy of the migrated file, `goose` finds nothing to do, the oracle suite with writes passes (create, edit, delete a user, a week, a list), and the new tables are unchanged. Evidence for the Phase A rule (`09` 2.3), not a supported rollback path |
| MG-16 | **Refusals of `migrate`:** no manifest; on a file without `schema_meta`: manifest of another file, file changed after the backup (hash differs), `goose_db_version` below or above 57; on a file with `schema_meta`: manifest id or source hash other than the stored one, `schema_meta` newer than the binary; a second process holding the lock. Each leaves the file byte-identical. A fixture at 0051 (the level of v3.0.0) is refused, then accepted after the pinned 57-level Go image has run on it once and a new backup is taken |
| MG-17 | **Rule check:** compares `sqlite_master` before and after every Phase A migration and fails on a new foreign key, unique index, trigger or CHECK on or referencing a Go table, a changed Go table SQL other than appended columns, a write to `goose_db_version`, or a changed value in a Go table |
| MG-18 | The pre-migration backup is still there after ten boots, a later migration and a run of the backup prune job |
| MG-19 | Fallback only (Option E): `import` of the same fixtures into a fresh file; the "Import" column of V-01..V-20, the policy tables of `09` 6.3 and 11 (abort, quarantine, convert), kill at random points leaves no partial target |

## 10. Library and platform tests

The ids are those of the earlier plan, kept because other documents cite them.

| ID | Test |
|---|---|
| FX-SQLite | statement lifecycle (prepare/step/finalize leak test), BUSY under two writers, CONSTRAINT mapping, BLOB round trip, NULL vs empty, 64-bit ints, REAL bits, UTF-8 validity, FTS5 and NOCASE collation present at startup (fail fast otherwise), `foreign_keys` on for every connection, WAL checkpoint |
| FX-crypto | known-answer tests (NIST/RFC vectors) per primitive, through the crates the app ships: SHA-1, SHA-256, HMAC, HKDF, AES-GCM, bcrypt (Go-produced hashes); ES256/384/512, RS256/384/512, PS256/384/512, EdDSA verification, ES256 signing, ECDH P-256; Argon2id (Phase B); CSPRNG failure path (fail closed) |
| FX-TLS | (`rustls`) handshake against test servers: valid, expired, wrong host, self-signed, TLS 1.0, hostile server (slow, huge, truncated), SNI/pinned-IP connect (for the egress design) |
| FX-image | (`image`, `kamadak-exif`) corpus of valid and hostile images (fuzz corpora), decompression bomb, memory cap; a panic in a decoder fails that upload, not the process |
| FX-boundary | no `unsafe` in `nutreek-domain`, and any `unsafe` elsewhere in the workspace is listed with its reason; sanitizers on the bundled SQLite in a separate test build (setup to confirm in P04); fuzzers on every path that parses outside input (stored passkey JSON and CBOR, JSON, HTML/JSON-LD, CSV, multipart, HTTP requests) |
| PL-01 | Platform: each image (amd64, arm64) runs on a clean host of its architecture with the default Docker seccomp profile, kernel version floor documented |
| PL-02 | The AVX2 requirement and its check at start are withdrawn (`15`). Test instead: the amd64 image starts and passes the smoke test on a baseline x86-64 CPU without AVX2, and the arm64 image on a baseline ARMv8-A CPU |
| FX-helper | Withdrawn on 2026-12-22: there are no helper services (`15`). What remains of it: a panic in a request handler answers 500 and the next request succeeds; no secret in any log |

## 11. Spikes needed before the matrix can be trusted

| ID | Question | Output |
|---|---|---|
| S-T1 | Answered by `15`: `cargo test`. Left for P04: floats equal to the oracle bit for bit on the golden vectors, on amd64 and arm64, and the binary under the driver with a fake clock | first GV suite green; the external harness stays |
| S-T2 | Done in P01 (`oracle/notes/s-t2-clock.md`). Can an HTML parser and tree comparer be used for normalisation (in Go test code: yes, standard) and can the oracle be built with a fake clock without changing behaviour | test patch for oracle |
| S-T3 | Cost of SQLite access through `rusqlite` (step per row, row decode) | PF-03/04 early numbers |
| S-T4 | Real `passkeys.credential` JSON samples from a Go test instance | fixtures for F-010, MG-passkey |
| S-T5 | Go-sealed TOTP envelope equals R-27 (U-03) | MG-05 vectors |
| S-T6 | Done in P01 (`oracle/notes/s-t6-baseline.md`). Run `internal/app` and `internal/db` suites on the oracle commit (never run by the audits) | baseline of oracle test health; list of failing tests excluded with reason |

## 12. Process

- **Definition of done per feature**: spec written, implementation, T1-T3 green, DH scenarios green on all profiles that apply, E2E (where listed) green, security rows green, perf budget met, divergence register entries reviewed by the owner.
- **Oracle freeze**: Go is pinned (commit and image digest). Bug fixes in Go are not applied to the pinned oracle, except security fixes, which are applied to both and recorded in the register. Other fixes made on `main` arrive when `main` is merged into the integration branch: then the pin moves, the recordings are made again with every change explained by a fix, the port follows, and the register rows that are no difference any more are withdrawn. A fix the new app does not have yet gets a register row until it does. Last done on 2026-12-26, from `054095b` to `781613f`.
- **Failure triage**: each DH failure is labelled `new-bug`, `oracle-bug` (becomes register entry after owner decision), `test-bug`, `nondeterminism` (normaliser). The nightly report shows counts by label; `new-bug` must reach zero before a feature leaves `Impl`.
- **Reporting**: matrix status generated from CI, not hand-edited: the Status column is updated by a script from test results (until then, the manual `Not started` stands).
- **Test data hygiene**: fixtures synthetic only; real backups used locally for `09` dry runs and never leave the owner's machine; test artifacts (HAR, logs) are scrubbed of cookies and tokens before storage.

## 13. Gaps and unverified points in this plan

- The inline surface of the oracle is counted (`11` 2.2: 15 inline handlers, 18 executable script blocks, 49 `style` attributes); the CSP work (DV-03) comes after Phase A.
- Whether `net/mail`-compatible address parsing is needed or the owner accepts a stricter validator (changes F-005).
- Plural/format behaviour of go-i18n for Italian/English is assumed simple; to be confirmed by GV-i18n.
- Premium truth table and the API have no oracle tests: characterisation first, so the first week of the project's test work is writing tests for the **old** app.
- Time zone data: the notifier needs IANA zone rules (DST); the source of the rules in the static image (a crate that embeds them, or files in the image) is to confirm in P04; affects F-040 and GV-notify.
- Perf budgets are proposals until a Go baseline exists.
