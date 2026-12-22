# 01 - Current-state audit (Nutreek, Go implementation)

Status: synthesis of three raw audits; the source code was not re-audited as a whole. A later review checked some points against the code (move uses, reminders, week CSV, drag and drop, nutritionist routes, user export, client scripts, `shopping_seen`, health check, file counts).
Raw inputs (detail lives there, not here):

- [audit/http-ui.md](audit/http-ui.md) - routes, middleware, auth, UI, config, CI (F-HTTP-01..43).
- [audit/domain.md](audit/domain.md) - module map, business rules R-01..R-39 (+R-08b), jobs, integrations (F-DOM-01..24).
- [audit/database.md](audit/database.md) - schema after migration 0057, migrations, queries, cascades, export concerns.

Companion: [02-feature-inventory.md](02-feature-inventory.md). Section numbers cited as "http-ui 2.3" mean section 2.3 of that raw file. Note: http-ui section 7 names its own risks "R-1..R-6"; they are unrelated to the domain rule ids R-xx and are cited here as "http-ui risk R-n".

## 1. Stack and runtime

| Aspect | Current state | Source |
|---|---|---|
| Language / module | Go (go.mod declares 1.27.2), module `github.com/amon2126/nutreek` | http-ui header; domain 1 |
| HTTP | chi router, `html/template` embedded in the binary; 237 route registrations (extracted mechanically) | http-ui header, section 1 |
| Front end | Server-rendered pages + HTMX-style attributes (fragments are the unit of interaction), 36 first-party JS files in `static/js`, no bundler; vendored htmx, SortableJS, Shepherd (tour), ZXing WASM barcode ponyfill | http-ui 4.3, 4.4 |
| CSS | Tailwind **v3.4.17**, pinned, generated at build time (not committed) | http-ui 5.3 |
| Database | SQLite via `modernc.org/sqlite` (pure Go, no cgo), plain `database/sql`, hand-written SQL, goose migrations (57) | database 1 |
| Sessions | `alexedwards/scs/v2` with `sqlite3store`; 30 days absolute, 7 days idle; cookie `nutreek_session` (HttpOnly, Lax, Secure in prod) | http-ui 2.2 |
| Security libs | `justinas/nosurf` (CSRF), bcrypt cost 12, `go-webauthn`, `coreos/go-oidc` + `x/oauth2` | http-ui 2.3, 3 |
| i18n | go-i18n v2, Italian and English catalogs, `cmd/i18ncheck` in CI | http-ui 4.6 |
| Packaging | Single static binary, multi-stage Docker (amd64/arm64), distroless nonroot, volume `/data`, compose healthcheck via `-healthcheck` flag | http-ui 5.3 |
| Builds | Two flavours from one source: normal and `-tags demo` (public sandbox) | http-ui 3.10 |
| Process model | One process, one SQLite file, goroutines for jobs; no external queue or scheduler | domain 3 |

Size indicators (domain audit): about 12,775 LOC in the 15 domain-layer packages including tests and about 2,400 LOC of demo seed content; OFF package 3,556 LOC; largest handler files `plan_handlers.go` (~1,250 lines) and `ingredients_handlers.go` (1,300+ lines). HTTP/db LOC totals were not reported.

## 2. Module map

Layering (domain audit 1): `domain` (types) <- `macros`, `tdee`, `profile` <- `planner`, `household` <- `service` (orchestration over repositories); `stores`, `off`, `notify`, `recipeimport`, `photo`, `mailer`, `updates`, `demo` are leaf-ish packages. `internal/db` (repositories) depends on `domain`, `household`, `macros` (layering inversion, DEF-42). `internal/app` (router, handlers, middleware) and `cmd/nutreek` import everything.

| Package / area | Role |
|---|---|
| `cmd/nutreek` | boot, CLI flags (`-healthcheck`, `-version`, demo seed flags), demo build hooks |
| `cmd/i18ncheck` | catalog checker used by CI |
| `internal/app` | router (`router.go`), 44 `*_handlers.go` files, middleware, rate limiting, features/gating, PWA handlers |
| `internal/web` | renderer, embedded templates (pages, partials, layouts) and static assets, PWA helpers |
| `internal/config` | env parsing and validation (about 40 variables) |
| `internal/auth`, `mfa`, `sso` | password hashing, TOTP/email/recovery codes, OIDC |
| `internal/db` | store, goose migrations, all repositories, backup |
| `internal/macros`, `tdee`, `profile`, `planner`, `household`, `service`, `domain` | nutrition math, estimators, generator, household scaling, orchestration |
| `internal/off`, `stores`, `recipeimport`, `photo`, `notify`, `mailer`, `updates`, `demo` | integrations and optional capabilities |
| `internal/i18n` | locale catalogs and matcher |

## 3. Request lifecycle

Global chain, outermost first (http-ui 2.1): panic recovery -> demo body limit (demo only) -> strip trailing slash -> photo body cap (before CSRF) -> security headers -> `X-Nutreek-Build` header -> request id -> gzip (level 5, skipped for Range) -> request logger (token-masked path) -> session load/save -> CSRF (nosurf) -> user load (password-stamp check) -> language resolution. Then per-route gates: `requireAuth`, owner check (404 for non-owners), `requireFeature(key)`, `requireAPIToken`, `requireAdmin` (header token), per-IP limiters, demo caps, coach-role check.

Typical flow: handler takes the user from context, calls a repository with `user.ID`, then either renders a full page, renders a named fragment (HTMX), or answers redirect-after-POST (303 + i18n flash key stored in session). Dominant pattern: a POST returns the re-rendered day card or the whole shopping list, swapped as outerHTML. Client-server contracts that a port must keep or consciously replace: queue headers `X-Week-Queue` (204), `X-Shop-Queue`, `X-Shop-Refresh`, `HX-Request` handling (403 + `HX-Redirect` for gated features), `cid` idempotency for shopping adds, CSRF token replayed from localStorage queues (http-ui 2.7, 4.4).

Conditional mounting: password reset (needs SMTP + base URL + from), OIDC (issuer set), passkeys (base URL), update checker, demo build. The route table therefore varies by config and build (http-ui risk R-4).

## 4. Auth and security posture

- **Local auth:** bcrypt cost 12, password 8-72 bytes, no complexity rules; identical error for unknown/wrong credentials; session renewed on login; session carries a password-hash stamp so password change/reset kills other sessions (F-006, F-007).
- **MFA:** TOTP (SHA-1, 6 digits, +-1 step, replay guard), email code (10 min), 10 recovery codes; DB lockout 5 failures -> 5 min. Authenticator app needs `NUTREEK_SECRET_KEY` (secret sealed in DB). Passkey and linked-SSO logins skip MFA (DEF-10).
- **Passkeys / SSO:** WebAuthn needs base URL (single RP origin); one generic OIDC provider with PKCE S256, nonce, `email_verified` required, never auto-links an existing email.
- **Authorization:** per-user scoping in repositories (ownership in SQL, 403 vs 404 split); owner = `NUTREEK_OWNER_EMAIL` (env only, not a DB role); `users.role` in {user, coach}; premium gating via `features` + `subscriptions` (default master switch off, fail-open, DEF-13); admin machine endpoints via `X-Admin-Token` (404 when unset).
- **Hardening present:** CSRF on all forms, CSP + frame/nosniff/referrer/permissions headers, trusted-proxy-aware client IP, per-IP limiters (login/register/forgot/MFA/passkey/SSO/search/admin/demo), request-id and masked logging, SSRF guards on outbound fetches, upload size and pixel caps, constant-time token compares.
- **Gaps / decisions:** see DEF-01 (API CSRF), DEF-07..DEF-12, DEF-27..DEF-29. No CORS at all (API is same-origin/Bearer). No payment integration (subscriptions are manual).

## 5. Data layer summary (database.md)

- 56 application tables + FTS5 virtual table (`off_products_fts`) + goose version table; 57 migrations, all with Down sections; 3 optional demo tables created at runtime. Triggers only for FTS sync; no views.
- DSN pragmas: WAL, `foreign_keys=ON` per connection (required for cascades), `synchronous=NORMAL`, `busy_timeout=5000`, `_txlock=immediate`. No pool limits. Backup = `VACUUM INTO` on a ticker (off by default); **no restore feature**.
- Table groups: users/auth/access (users, sessions, api_tokens, user_identities, password_resets, user_2fa, recovery_codes, passkeys, subscriptions, features, instance_settings, coach_clients); catalogue (ingredients, categories, allergens, store plugins/products, off_*); recipes and planning (recipes, recipe_ingredients, recipe_photos, templates, weekly_plans, meals, meal_items, customizations, cheats, household_*, nutritionist_*, shopping_*); tracking and notifications (weight/water/workout logs, reminders, push subscriptions, notification_*).
- Semantics that matter for a port: units g/ml/pz with `unit_weight_g`; macros per 100 g/ml computed on the fly, never stored per meal; weeks start Monday, dates as `YYYY-MM-DD` text without zone; **mixed time formats** (SQLite UTC text, Go-written text, unix seconds, Julian day, wall-clock `HH:MM`); only two JSON-ish blobs (passkey credential JSON, session gob); photos stored as BLOBs; secrets sealed with `SECRET_KEY` (`store_plugins.token_sealed`, `user_2fa.totp_secret`); hashed secrets (bcrypt passwords, SHA-256 API tokens and reset tokens, salted recovery codes).
- SQLite-specific constructs to rewrite elsewhere: upsert, `RETURNING`, `COLLATE NOCASE` (ASCII only), partial and expression indexes, FTS5, `VACUUM INTO`, `GLOB`, window functions (one migration).
- Cross-user references: the ingredient catalogue is shared; public recipes can be referenced by other users' plans; row keys of the form `i12`/`u7` are stored in `shopping_list_order` and `shopping_similar_dismissed`; `shopping_list_shares.person_id = 0` is the owner sentinel. Migration of existing data must preserve ids (database 7.1-7.2).
- Not worth migrating (derived or ephemeral): `off_*` (re-import), sessions, push subscriptions, `notification_log`, reset tokens, demo tables and `@demo.invalid` accounts.
- Deletion behaviour has three likely failure cases (DEF-02, DEF-03, DEF-04) and one silent cascade (DEF-05).

## 6. Background jobs

All are goroutines started in `cmd/nutreek/main.go`, stopped by the root context; state that must survive restarts is in DB tables (domain 3, http-ui 5.2).

| Job | Schedule | Notes |
|---|---|---|
| Reminder ticker (Web Push) | every 1 min; only if VAPID keys exist; not in demo | due window 2 min, no catch-up, no retry |
| OFF sync scheduler | check at start then hourly; sync if older than 24 h or parser version differs | CSV bootstrap or daily deltas; failure kept in `off_sync_state`, retried hourly |
| OFF reconciler | every 24 h (first run after one interval) | batch 50, min age 7 days (hard-coded) |
| Update checker | ~1 min after start, then 24 h; release builds only | owner-only feature; off in demo |
| Backup scheduler | 24 h, keep 7; default disabled | SQLite file backups |
| Demo service | idle sweep every 5 min, full purge 03:00 UTC | demo build only |

## 7. Integrations

OpenFoodFacts (live barcode lookup 10 s, CSV dump 30 min client timeout, delta files, hot-linked images); GitHub-hosted `versions.json` (15 s); browser push services via VAPID (5 s, SSRF-safe client); SMTP (STARTTLS default, 15/30 s); operator-configured store plugins (6 s, body <= 1 MiB, no redirects, bearer token sealed in DB); arbitrary recipe web pages (10 s, <= 5 redirects, <= 5 MiB); OIDC provider and WebAuthn (http-ui 3.4-3.5). Details and failure behaviour per integration: domain 4. Hostnames and endpoint URLs are deliberately not repeated here.

## 8. Configuration

About 40 `NUTREEK_*` variables (34 in `config.Load` + 6 demo; doc file has 41 mentioning lines, not diffed), listed with defaults in http-ui 5.1. Required in prod: `NUTREEK_SESSION_KEY` (unused by code, DEF-06). Optional but feature-enabling: `SECRET_KEY` (>= 16 chars; stores and TOTP app), `BASE_URL` (SMTP, OIDC, WebAuthn), `OWNER_EMAIL`, `TRUSTED_PROXIES`, SMTP_*, OIDC_*, `ADMIN_TOKEN`, `PREMIUM_ENABLED`. Compose passes only a subset; operators' existing env files are part of the compatibility surface.

## 9. Test coverage

- Go tests exist in `internal/app` (many files per feature), `internal/web`, `internal/config`, `internal/mfa`, `internal/sso`, `internal/db` and the domain packages (macros, tdee, planner, profile, household, notify, off, photo, updates, mailer, recipeimport, stores, demo).
- The domain audit ran `go test` on its 13 packages once: all `ok`. App and db tests were not run by any of the audits.
- No test files: `internal/service` (TDEE report, plan generation) and `internal/domain`.
- Gaps by search or by file name: REST API v1 (only a demo lockdown test touches `GET /api/v1/me`), water and workout handlers, admin token endpoints, `WorkoutKcal`, premium gating truth table, effective coach plan, `/healthz`.
- CI also runs `go test -tags demo ./cmd/nutreek/`, `-race`, and `cmd/i18ncheck`; `internal/web/dockerfile_test.go` guards Dockerfile invariants.
- Per-feature test lists are in 02.

## 10. Build, release and CI

Makefile targets (setup, tailwind, build, test, docker, ...); 3-stage Dockerfile (Tailwind CLI download, Go build with `CGO_ENABLED=0`, optional `-tags demo`, version via ldflags, distroless runtime). GitHub Actions: `ci.yml` (tests with race detector, demo-tag tests, i18ncheck, golangci-lint normal + demo, build + docker build without push, govulncheck), `release.yml` (multi-arch image to GHCR, version tags, records the release in `versions.json` which feeds the update checker), `docker-demo.yml` (demo image, optional deploy to a hosting provider through an API token secret). Conventions: Conventional Commits, one issue -> one branch -> one PR, never push `main` (http-ui 5.4).

## 11. Defects and risks found

Severity = impact if left as is in the port; confidence = how sure the audits were (static = read from DDL/code, not executed). "Evidence" points into the raw audits (section numbers) and, where given, source locations.

| ID | Description | Evidence | Severity | Confidence |
|---|---|---|---|---|
| DEF-01 | CSRF glob `/api/*` does not match `/api/v1/*`; Bearer-only POSTs (water/weight/workout) get 403 from nosurf; code comment claims exemption; no test | http-ui 2.3, 7 (risk R-1); middleware.go:47-48, router.go:408 | High | High (scratch program, not end to end) |
| DEF-02 | Deleting a user who authored any local ingredient fails (FK `created_by` NO ACTION, no nulling) -> 500 on account deletion | database 6, 8.1 | High | Medium (static) |
| DEF-03 | Deleting a recipe used by a nutritionist plan item likely fails (SET NULL vs CHECK exactly-one) | database 6, 8.1 | Medium | Medium (static) |
| DEF-04 | Deleting a template that was applied to a week fails (`template_id` NO ACTION) | database 6, 8.1 | Medium | Medium (static) |
| DEF-05 | Recipe delete cascades into every user's `meal_items` (public recipes) and is blocked by cheat items; UI pre-check unconfirmed | database 6 | Medium | Medium |
| DEF-06 | `NUTREEK_SESSION_KEY` mandatory but never consumed | http-ui 2.2, 5.1, 7 (R-2) | Low | High (grep) |
| DEF-07 | No dummy hash for unknown emails: login timing oracle | http-ui F-HTTP-06, 3.1 | Low | Low (inferred) |
| DEF-08 | Open registration: no email verification, invite or captcha | http-ui F-HTTP-05 | Medium | High; risk acceptance pending |
| DEF-09 | CSP `unsafe-inline` + `wasm-unsafe-eval`; no HSTS | http-ui 2.5 | Medium | High |
| DEF-10 | Passkey, linked-SSO and auto-created SSO logins skip local MFA | http-ui 3.3-3.5 | Medium | High (behaviour); intent unknown |
| DEF-11 | Rate limits in memory, reset on restart; proxy in sibling container without TRUSTED_PROXIES = one bucket; login counter never reset on success | http-ui 2.4, 5.3 | Medium | High |
| DEF-12 | Server has only ReadHeaderTimeout (10 s) | http-ui 5.2 | Low | High |
| DEF-13 | Premium gating fail-open (DB error, unknown key); undocumented | domain R-20, 6.9; http-ui 3.8 | Medium | High; intent unknown |
| DEF-14 | Single-instance assumptions (60 s feature cache, in-process limits and syncer mutex, one SQLite file). The `cid` memory that makes a repeated shopping add harmless is also an in-process map: 24 h TTL, 5000 entries shared by all users, lost on restart, and cleared entirely when it is full of entries that are all still recent | domain 3; http-ui 3.8; database 1; internal/app/shopping_seen.go | Medium | High |
| DEF-15 | Shopping list ignores recipe customizations (macros honour them); meals with cheats add nothing to the list | domain R-14, F-DOM-10, 6.4 | Medium | High (code); intent unknown |
| DEF-16 | Shopping `Generate` mutates data (creates plan rows, rewrites on auto merge, drops "some" reductions, non-deterministic sort order) | domain F-DOM-10, 6.5 | Medium | Medium-High |
| DEF-17 | Adaptive TDEE report creates empty plan rows on read | domain F-DOM-05 | Low | High |
| DEF-18 | Two activity-multiplier tables with different defaults (1.4 vs 1.2); JS twin of protein weight | domain F-DOM-04, 6.3 | Medium | High |
| DEF-19 | Adaptive TDEE divides a 6-day weight span by 7; comment says exponential, weights are linear | domain F-DOM-05, 6.2 | Medium | Medium (auditor arithmetic) |
| DEF-20 | No weight smoothing; "trend" = first-vs-last delta | domain F-DOM-06, 6.6 | Low | High |
| DEF-21 | `LogWeight` returns `LastInsertId`, unreliable on upsert-update | domain F-DOM-06 | Low | Medium |
| DEF-22 | Atomicity not shown: `CreateMeals`+`SetSourcePlan`, household max-6 check, other read-modify-write sequences | domain 6.10; database 5 | Low | Medium |
| DEF-23 | float64 everywhere, no rounding policy, `Ratio == 1` float equality; exact decimals would change last digits | domain 6.7 | Medium | High |
| DEF-24 | Repository identity hard-coded inconsistently (module vs update URL / User-Agents / push subscriber) | domain 6.15 | Low | High |
| DEF-25 | Legacy columns (`ingredients.category_id`, `shopping_user_items.quantity_text`); enum-like columns without CHECK | database 2.2, 3, 4 | Low | High |
| DEF-26 | Table-rebuild migrations (0008, 0025, 0039, 0050) may have left FK violations in production DBs | database 1, 7.3, 8.6 | Medium | Low (unverified) |
| DEF-27 | Sessions not tied to a user row (other devices survive account deletion); stored as gob, non-portable | database 2.1, 6, 7.9 | Low | Medium |
| DEF-28 | VAPID private key stored in clear in `instance_settings` | domain 4 | Medium | High |
| DEF-29 | Plugin token key = plain SHA-256 of `SECRET_KEY` (no KDF); three different SSRF guards; DNS-rebinding window in recipe import | domain R-24, R-27, 6.18 | Medium | High |
| DEF-30 | Recipe photo EXIF orientation dropped | domain F-DOM-20 | Low | Low (guess) |
| DEF-31 | No retry/queue for mail and push; reminders lost after > 2 min downtime; invalid `HH:MM` read as 00:00 | domain R-23, R-36, 3 | Low | High |
| DEF-32 | OFF sync hourly retry without back-off; `FindByBarcode` does not normalise; reconciler matches by name only | domain F-DOM-15, 6.11 | Low | High |
| DEF-33 | Stale comments (`reset()` after login; `/api/v1` "exempt") | http-ui 2.3, 2.4 | Low | High |
| DEF-34 | `tailwind.css` not committed; plain `go build` may serve no CSS | http-ui F-HTTP-02, 7 | Low | Low-Medium |
| DEF-35 | Test gaps: API v1, water/workout handlers, admin endpoints, `service`, `domain`, `WorkoutKcal`, gating truth table | http-ui F-HTTP-23/35/36; domain 6.1 | Medium | High (by name search) |
| DEF-36 | Index gaps (`ingredients.created_by`, `shopping_user_items.shopping_list_id`, LIKE search full scan) | database 2.7 | Low | High (static, not profiled) |
| DEF-37 | No pool limits with WAL + immediate tx + 5 s busy timeout: possible "database is locked" | database 1, 8.11 | Low | Low (theoretical) |
| DEF-38 | User export is incomplete although labelled GDPR export; not a migration basis. Its recipe list is the visible list, not the owned one: it includes other users' public recipes in the user's catalogue and leaves out the user's own drafts | database 1, 7.20; router.go:323; settings_handlers.go:210, db/recipes.go:227-236 | Medium | High |
| DEF-39 | `users.email` UNIQUE is case-sensitive; owner check is case-insensitive; `GetByEmail` not read | database 2.1; http-ui 3.1 | Low | Medium |
| DEF-40 | Ingredient catalogue shared by all users on normal installs; cross-user references exist | database 2.2, 4, 7.2 | Medium | High (code); intent unknown |
| DEF-41 | `micronutrients` feature flag seeded but never checked | http-ui 3.8, 7 | Low | High |
| DEF-42 | `internal/db` imports `household` and `macros` (business logic inside repositories) | domain 1 | Low | High |
| DEF-43 | Password-reset token in URL path (proxy logs; app masks it in its own log) | http-ui F-HTTP-08 | Low | High |

## 12. Reconciliation between the three audits

- **Export/import:** database 1/7.20 says no import handler was found; http-ui lists `POST /week/{start}/import`. Spot-check of `router.go` confirms both: user export `GET /settings/export` (no import) and week export/import routes exist. Resolved; the user export is still incomplete (DEF-38).
- **Owner/admin:** database 8.4 could not tell how admin is determined; http-ui 3.1 resolves it (env `OWNER_EMAIL`, no DB column).
- **Table names:** http-ui `two_factor` = DB `user_2fa`; http-ui "photos/customizations/cheats/templates" = `recipe_photos`, `meal_item_customizations`, `meal_cheat_items`, `meal_templates`; domain `recipe_items` = `recipe_ingredients`; domain "sent-keys" = `notification_log`.
- **API token hash:** http-ui could not confirm; database (migration 0026 notes) says SHA-256 hex.
- **Day index:** database could not confirm 0 = Monday for `meals.day_of_week`; domain states day 0 = Monday.
- **`shopping_seen`:** not a table but an in-memory map in `internal/app/shopping_seen.go` (U-30, closed; see DEF-14).

## 13. Unverified points (merged)

Tags: H = http-ui, D = domain, B = database. Items are deduplicated; where audits overlap, both tags are shown.

| ID | Tag | Point |
|---|---|---|
| U-01 | H | Exact `HasFeature` line numbers were taken from an earlier read; re-check before use |
| U-02 | H | Session key names beyond SSO ones, `user_id`, `flash`, password stamp, MFA/passkey pending keys |
| U-03 | H,B | DB behaviours referenced by HTTP: `GetByEmail` case handling; TOTP/store sealing envelope format (AES-GCM per migration notes, not documented) |
| U-04 | H | `requireAPIToken` / `requireFeature` JSON-branch code |
| U-05 | H | `HX-Trigger` / `HX-Retarget` use per handler (about 27 matches not tabulated) |
| U-06 | H | Whether a missing `tailwind.css` breaks `go build` |
| U-07 | H | `/healthz` test coverage (the response is known: 200 `ok`, or 503 `db down` when the DB ping fails) |
| U-08 | H | Env var count (40 vs 41 doc lines vs unconfirmed 46); no doc-vs-code diff |
| U-09 | H | Browser caching of `/static` (no app headers) |
| U-10 | H | Not every handler body read; per-user scoping verified for a sample only (recipes, ingredients, coach) |
| U-11 | H | UX of enabling the authenticator app without `SECRET_KEY` |
| U-12 | H | Whether the MFA bypass for passkey/linked SSO is intended |
| U-13 | H | Login timing oracle inferred, not measured |
| U-14 | B | Session gob encoding and Julian-day expiry from library knowledge |
| U-15 | D | Only 13 domain packages run; `service`/`domain` untested; R-07, R-13, R-22, R-20 covered indirectly; app/db tests not run |
| U-16 | D | TDEE week delta (6 vs 7 days) and "exponential" comment: intent unknown |
| U-17 | D | Canonical TDEE multiplier table (1.4 vs 1.2 default) |
| U-18 | D | Whether shopping ignoring customizations and cheat meals is intended |
| U-19 | D | Which side effects of shopping `Generate` are intended |
| U-20 | D | Float test tolerances not enumerated; `RoundTo`, `math.Round`, `Ratio == 1` must be reproduced explicitly |
| U-21 | D | PRNG reproducibility (Go `math/rand`, seed `weekStart.Unix()`); user-visible dependence unverified |
| U-22 | D | Fail-open gating on DB error: intentional? |
| U-23 | D,B | Atomicity of `CreateMeals`+`SetSourcePlan`, household max-6, `LogWeight` id |
| U-24 | D | `FindByBarcode` normalisation (callers in `internal/app` not audited) |
| U-25 | D | OFF CSV edge cases known from constants/tests only; builtin store catalogues skimmed; `updates` settings interface not re-read |
| U-26 | D | Single time model needed (calendar-day text, Monday strings, IANA zones, zone-dependent seed and interpolation) |
| U-27 | D | Docs not fully read (`CONTEXT.md`, `ARCHITECTURE.md` first 200 lines, `notifications.md`); no `docs/adr/` |
| U-28 | B | Value sets/units of `users.sex`, `users.activity_level`, `sodium_per_100`; full `instance_settings` key list |
| U-29 | B | Stored text format of Go `time.Time` parameters (`subscriptions.started_at`/`expires_at`); mixed formats possible |
| U-30 | H,B | Closed: `shopping_seen` (cid idempotency) is not a DB table. It is an in-memory map (`internal/app/shopping_seen.go`): 24 h TTL, 5000 entries, lost on restart, cleared entirely when full of recent entries (DEF-14) |
| U-31 | B | Possible FK violations from table-rebuild migrations in production DBs: run `PRAGMA foreign_key_check` / `integrity_check` on a copy |
| U-32 | B | The three deletion failures (user, recipe in nutritionist item, template in use) derived from DDL, not executed |
| U-33 | B | Whether the shared ingredient catalogue is intended |
| U-34 | B | N+1 behaviour of `LoadFull`, `ListVisible`, `PerServingByRecipe`; large files read via summaries/grep |
| U-35 | B | Unit of `meal_cheat_items.quantity` (grams inferred); whether `shopping_user_items.quantity_text` is still written; workout kcal formula; `Ingredients.Update` rounding |
| U-36 | B | Unchunked dynamic `IN (...)` lists; photo etag algorithm |
| U-37 | B | Connection-pool behaviour under load |
| U-38 | D | Plan stored vs regenerated: generated weeks are persisted, so reproducing the PRNG is probably unnecessary (not confirmed) |

## 14. Decisions this audit hands to the next documents

Owner decisions needed before 03/04 (taken from the DEF/U lists, no recommendation made here): fate of the API CSRF behaviour (DEF-01); user and recipe deletion policy (DEF-02..05); catalogue sharing model (DEF-40); fail-open gating (DEF-13); MFA bypass for passkey/SSO (DEF-10); registration verification (DEF-08); one TDEE multiplier table (DEF-18); shopping vs customizations/cheats (DEF-15); single time model (U-26); whether to keep Italian URLs, cookie names and the `NUTREEK_*` env contract (http-ui risk R-6, R-2); how existing SQLite data and sealed secrets are migrated (database 7); whether the demo build stays a separate binary.
