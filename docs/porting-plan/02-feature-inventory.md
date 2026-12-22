# 02 - Feature inventory (deduplicated)

Status: draft synthesized from the three raw audits; the code was not re-audited as a whole (a later review checked some entries against it, see 01). Companion: [01-current-state-audit.md](01-current-state-audit.md).
Raw inputs: [audit/http-ui.md](audit/http-ui.md) (F-HTTP-01..43), [audit/domain.md](audit/domain.md) (F-DOM-01..24, rules R-xx), [audit/database.md](audit/database.md) (schema, cascades).

## How to read this file

- One block per feature. Where the same capability appears in both audits (for example shopping list = F-HTTP-24 + F-DOM-10) it is one block with all source ids listed.
- **Rules**: R-ids come from audit/domain.md section 2. Where the raw entry did not name rules, the R-id is assigned by topic from the rule titles and marked "(topic assignment)".
- **Tables**: names are the final-schema names from audit/database.md; the HTTP audit sometimes uses informal names (`two_factor` = `user_2fa`, `templates/slots` = `meal_templates/meal_template_slots`, `recipe_items` = `recipe_ingredients`).
- **Tests**: names as reported by the audits; "unverified" where the audit said so. Only the 13 domain packages were actually run by the audit (all passed); app and db tests were not run.
- **Criticality**: porting/operational risk (what breaks if wrong), not business value. **DEF-nn** refers to the defect table in 01; **U-nn** to the unverified list in 01.
- **Priority** is a proposal, to be confirmed by the owner: P0 = core daily use or needed to run/ship, P1 = important but optional per deployment or weekly use, P2 = optional, admin, niche or non-core.
- **New implementation**: the "TBD (pending 03/04)" of each block predates the Rust decision (`15`); the answer is in `10` section 3 and `04` section 4.

Totals: 50 merged features (P0 24, P1 14, P2 12) from 43 F-HTTP + 24 F-DOM source entries.

Capabilities that exist in the raw audits without an own F-entry, and where they are folded in: barcode scanner and offline mutation queues (audit/http-ui.md 4.4) -> F-021 and F-027/F-020; product tour -> F-033; account deletion and password change -> F-036; scheduled SQLite backup -> F-049; admin env/config -> F-049.

## Index

| ID | Feature | Sources | Prio |
|---|---|---|---|
| F-001 | App shell, layout and navigation | F-HTTP-01 | P0 |
| F-002 | Static assets and cache busting | F-HTTP-02 | P0 |
| F-003 | Health check | F-HTTP-03 | P0 |
| F-004 | Landing page / signed-out home | F-HTTP-04 | P1 |
| F-005 | Local registration | F-HTTP-05 | P0 |
| F-006 | Local login and logout | F-HTTP-06 | P0 |
| F-007 | Session invalidation on password change | F-HTTP-07 | P0 |
| F-008 | Password reset by email (and recovery mail) | F-HTTP-08, F-DOM-22 | P1 |
| F-009 | Two-factor authentication (TOTP, email code, recovery codes) | F-HTTP-09 | P1 |
| F-010 | Passkeys (WebAuthn) | F-HTTP-10 | P2 |
| F-011 | Single sign-on (OIDC) | F-HTTP-11 | P1 |
| F-012 | Rate limiting and client IP | F-HTTP-12 | P0 |
| F-013 | CSRF protection | F-HTTP-13 | P0 |
| F-014 | Security headers and request logging | F-HTTP-14 | P0 |
| F-015 | Response compression | F-HTTP-15 | P2 |
| F-016 | Language selection and i18n runtime | F-HTTP-16 | P0 |
| F-017 | Appearance (theme mode and accent) | F-HTTP-17 | P1 |
| F-018 | Macro and calorie computation | F-DOM-01 | P0 |
| F-019 | Piece (unit weight) support | F-DOM-02 | P0 |
| F-020 | Weekly planner dashboard | F-HTTP-18 | P0 |
| F-021 | Item picker and replace dialogs | F-HTTP-19 | P0 |
| F-022 | Adherence score, streaks and replacement ranking | F-DOM-03 | P1 |
| F-023 | Meal item move, customize, cheat meals and household split | F-HTTP-20 | P0 |
| F-024 | Weekly templates and plan generation | F-HTTP-21, F-DOM-08 | P1 |
| F-025 | Nutritionist plan editor | F-HTTP-22 | P1 |
| F-026 | Workouts, water log and daily goal | F-HTTP-23, F-DOM-17, F-DOM-18 | P0 |
| F-027 | Shopping list | F-HTTP-24, F-DOM-10 | P0 |
| F-028 | Recipes library | F-HTTP-25, F-DOM-09 | P0 |
| F-029 | Recipe import from URL | F-DOM-19 | P2 |
| F-030 | Recipe photos | F-DOM-20 | P2 |
| F-031 | Ingredients catalog, categories and OFF import | F-HTTP-26, F-DOM-24 | P0 |
| F-032 | OpenFoodFacts product database | F-DOM-15 | P1 |
| F-033 | Onboarding wizard, profile and body indices | F-HTTP-27, F-DOM-04 | P0 |
| F-034 | Weight log and trend text | F-DOM-06, F-HTTP-27 | P0 |
| F-035 | Statistics and adaptive TDEE | F-HTTP-28, F-DOM-05, F-DOM-07 | P1 |
| F-036 | Settings hub | F-HTTP-29 | P0 |
| F-037 | Data export and import | F-HTTP-30 | P1 |
| F-038 | Household members | F-HTTP-31, F-DOM-11 | P1 |
| F-039 | Price stores (plugins) and price estimate | F-HTTP-32, F-DOM-16 | P2 |
| F-040 | Reminders, notifications and Web Push | F-HTTP-33, F-DOM-14 | P2 |
| F-041 | PWA manifest and service worker | F-HTTP-34 | P1 |
| F-042 | API tokens and REST API v1 | F-HTTP-35 | P2 |
| F-043 | Admin token endpoints | F-HTTP-36 | P2 |
| F-044 | Owner panel | F-HTTP-37 | P2 |
| F-045 | Premium gating and subscriptions | F-HTTP-38, F-DOM-13 | P1 |
| F-046 | Coach mode | F-HTTP-39, F-DOM-12 | P2 |
| F-047 | Update notice for the owner | F-HTTP-40, F-DOM-21 | P2 |
| F-048 | Public demo mode | F-HTTP-41, F-DOM-23 | P2 |
| F-049 | Boot, scheduling and operations | F-HTTP-42 | P0 |
| F-050 | Build, release and CI | F-HTTP-43 | P0 |

## Features

### F-001 App shell, layout and navigation
- **Sources:** F-HTTP-01
- **Priority:** P0 | **Criticality:** Medium: main redesign target; inline scripts force CSP `unsafe-inline`.
- **Description:** Shared signed-in layout: collapsible sidebar (Week, Shopping, Library, Progress), phone bottom tab bar, flash/error/offline toasts, modal hosts, icon sprite, update banner, demo band.
- **Modules:** internal/web (render.go), internal/app (baseData), static/js sidebar/modal/theme/busy_bar/confirm/zoom/marquee/reset
- **Routes / interfaces:** all page routes; `/tu` account hub
- **Tables (R/W):** users (locale, tour_dismissed_at); session flash
- **Business rules:** —
- **Edge cases:** Sidebar state read in `<head>` from localStorage (no flash); htmx 429 -> rate-limit toast; send error -> offline toast; `hx-confirm` replaced by styled dialog; page = per-language x per-page template set. Shared behaviours: a larger image preview on hover, pointer devices only (zoom.js); names too long for their box scroll back and forth, and with reduced motion are cut with an ellipsis, full text as tooltip (marquee.js, input.css); forms marked `data-reset-on-success` clear after a successful htmx save and put the focus back on their marked field (reset.js).
- **Existing tests:** render_test.go, language_test.go
- **New implementation:** TBD (pending 03/04)

### F-002 Static assets and cache busting
- **Sources:** F-HTTP-02
- **Priority:** P0 | **Criticality:** Low
- **Description:** Embedded static tree served under /static; 12-hex build fingerprint sent as `X-Nutreek-Build` and used as service-worker cache name.
- **Modules:** internal/web (embed.go, pwa.go), router.go, static/js updates.js, layouts/base.html
- **Routes / interfaces:** GET /static/*; `X-Nutreek-Build` header on every response
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** No Cache-Control on /static; `tailwind.css` is generated, not committed (plain `go build` without Tailwind step serves no CSS; embed behaviour when missing unverified). Every signed-in user gets a "new version, reload" notice when the `X-Nutreek-Build` of an htmx response differs from the build the page was rendered with; nothing reloads by itself, and "Later" hides it until the next page load.
- **Existing tests:** pwa_test.go, dockerfile_test.go
- **New implementation:** TBD (pending 03/04)

### F-003 Health check
- **Sources:** F-HTTP-03
- **Priority:** P0 | **Criticality:** Low (needed by container orchestration)
- **Description:** Liveness plus DB ping; CLI flag `-healthcheck` used by compose (distroless image).
- **Modules:** router.go, cmd/nutreek/main.go
- **Routes / interfaces:** GET /healthz; CLI `-healthcheck`
- **Tables (R/W):** DB ping only
- **Business rules:** —
- **Edge cases:** 200 with body `ok`; 503 with `db down` on ping failure; unauthenticated, not rate limited.
- **Existing tests:** internal/app main_test.go (coverage of healthz unverified)
- **New implementation:** TBD (pending 03/04)

### F-004 Landing page / signed-out home
- **Sources:** F-HTTP-04
- **Priority:** P1 | **Criticality:** Low
- **Description:** Marketing page for visitors (demo build: start-demo page); same URL serves the dashboard when signed in.
- **Modules:** internal/app (handleDashboard branch), demo_handlers.go
- **Routes / interfaces:** GET /
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** Static per-language/device webp screenshots.
- **Existing tests:** demo_test.go, language_test.go
- **New implementation:** TBD (pending 03/04)

### F-005 Local registration
- **Sources:** F-HTTP-05
- **Priority:** P0 | **Criticality:** High (entry point; security posture decision on verification)
- **Description:** Create account (email, display name, password), auto sign-in, redirect to onboarding.
- **Modules:** internal/app (auth_handlers.go), internal/auth
- **Routes / interfaces:** GET/POST /register
- **Tables (R/W):** users W
- **Business rules:** —
- **Edge cases:** Email via net/mail; name <= 64; password 8-72 bytes; duplicate email -> 422; 5/min/IP; no email verification, no captcha/invite (open signup).
- **Existing tests:** auth_handlers_test.go, rate_limit_test.go
- **New implementation:** TBD (pending 03/04)

### F-006 Local login and logout
- **Sources:** F-HTTP-06
- **Priority:** P0 | **Criticality:** High
- **Description:** Email+password sign-in with session renewal, redirect to MFA step when enabled; logout destroys session.
- **Modules:** internal/app (auth_handlers.go, rate_limit.go), internal/auth (bcrypt cost 12)
- **Routes / interfaces:** GET/POST /login, POST /logout
- **Tables (R/W):** users R; sessions RW; user_2fa R
- **Business rules:** —
- **Edge cases:** Same message for unknown/wrong; 5 attempts/min/IP never reset on success; 401/429; no dummy hash for unknown email (timing oracle, inferred); `RenewToken` on success.
- **Existing tests:** auth_handlers_test.go, login_limiter_test.go
- **New implementation:** TBD (pending 03/04)

### F-007 Session invalidation on password change
- **Sources:** F-HTTP-07
- **Priority:** P0 | **Criticality:** Medium
- **Description:** Session stores a fingerprint of the password hash; mismatch logs the session out (password change/reset kills other sessions).
- **Modules:** internal/app (middleware.go loadUserMiddleware, pwStamp)
- **Routes / interfaces:** middleware (all routes)
- **Tables (R/W):** users R (password_hash); sessions
- **Business rules:** —
- **Edge cases:** Sessions without a stamp are dropped; skipped in demo. Stamp function not individually re-read by the audit.
- **Existing tests:** auth_handlers_test.go (partial, unverified)
- **New implementation:** TBD (pending 03/04)

### F-008 Password reset by email (and recovery mail)
- **Sources:** F-HTTP-08, F-DOM-22
- **Priority:** P1 | **Criticality:** Medium (conditional mount)
- **Description:** Forgot -> emailed 1 h link -> set new password; identical response for all addresses; SMTP mailer used by the flow (and 2FA email codes).
- **Modules:** internal/app (recovery_handlers.go), internal/mailer
- **Routes / interfaces:** GET/POST /forgot, GET /forgot/sent, GET/POST /reset/{token}; mounted only with SMTP + BASE_URL + FROM
- **Tables (R/W):** password_resets RW (token stored hashed, 1 row/user); users W
- **Business rules:** R-36
- **Edge cases:** resetTTL 1 h; resetGap 15 min; 5/min/IP + 1/min/email; token in URL path (masked in app log only); header injection refused; STARTTLS enforced when asked; no retry/queue; one connection per mail.
- **Existing tests:** recovery_test.go, mailer_test.go (4)
- **New implementation:** TBD (pending 03/04)

### F-009 Two-factor authentication (TOTP, email code, recovery codes)
- **Sources:** F-HTTP-09
- **Priority:** P1 | **Criticality:** High (security-sensitive, data format dependency on SECRET_KEY sealing)
- **Description:** Second step after password: authenticator app, emailed code or one of 10 recovery codes; setup/disable with password re-check.
- **Modules:** internal/mfa, internal/app (twofactor_handlers.go), internal/db (two_factor)
- **Routes / interfaces:** GET/POST /login/2fa, POST /login/2fa/email, /settings/security/totp*, /settings/security/email*, POST /settings/security/codes
- **Tables (R/W):** user_2fa RW (TOTP secret sealed with SECRET_KEY); recovery_codes RW
- **Business rules:** —
- **Edge cases:** TOTP RFC 6238, +-1 step, replay guard via last_step; 5 failures -> 5 min lock; pending-MFA session 10 min; email code 10 min/1 per min; compare-and-set updates must stay atomic; authenticator app needs SECRET_KEY.
- **Existing tests:** twofactor_test.go, mfa_test.go
- **New implementation:** TBD (pending 03/04)

### F-010 Passkeys (WebAuthn)
- **Sources:** F-HTTP-10
- **Priority:** P2 | **Criticality:** Medium
- **Description:** Passwordless sign-in and management of up to 10 passkeys per user.
- **Modules:** internal/app (passkey_handlers.go), static/js/passkey.js, go-webauthn
- **Routes / interfaces:** POST /login/passkey/begin|finish; /settings/security/passkeys/*
- **Tables (R/W):** passkeys RW (credential JSON is library-specific)
- **Business rules:** —
- **Edge cases:** Needs BASE_URL; RP ID = host; ceremony TTL 5 min; add/delete need password re-check; 20/min/IP; passkey login skips MFA (intent unverified).
- **Existing tests:** passkey_test.go
- **New implementation:** TBD (pending 03/04)

### F-011 Single sign-on (OIDC)
- **Sources:** F-HTTP-11
- **Priority:** P1 | **Criticality:** Medium
- **Description:** One configurable OIDC provider with PKCE S256, nonce, `email_verified` required, link-by-password flow, optional auto-create.
- **Modules:** internal/sso, internal/app (sso_handlers.go)
- **Routes / interfaces:** GET /auth/oidc/start|callback, GET/POST /auth/oidc/link; mounted when OIDC_ISSUER set
- **Tables (R/W):** user_identities RW; users RW
- **Business rules:** —
- **Edge cases:** Pending link 10 min; refuses unverified email; never auto-links existing email; linked identity and auto-created account bypass local MFA, password-confirmed link runs MFA; 20/min/IP; only one provider.
- **Existing tests:** sso_test.go (app + internal/sso), config_oidc_test.go
- **New implementation:** TBD (pending 03/04)

### F-012 Rate limiting and client IP
- **Sources:** F-HTTP-12
- **Priority:** P0 | **Criticality:** Medium
- **Description:** In-memory per-IP fixed-window limiters, IPv6 /64 bucketing, trusted-proxy aware client IP.
- **Modules:** internal/app (rate_limit.go), internal/config (ParseProxies)
- **Routes / interfaces:** cross-cutting
- **Tables (R/W):** none (memory)
- **Business rules:** —
- **Edge cases:** Reset on restart, not shared across instances; default trusts only loopback; proxy in sibling container without TRUSTED_PROXIES collapses all clients into one bucket; limits listed in 01 and audit/http-ui.md 2.4.
- **Existing tests:** rate_limit_test.go, trusted_proxies_test.go, login_limiter_test.go
- **New implementation:** TBD (pending 03/04)

### F-013 CSRF protection
- **Sources:** F-HTTP-13
- **Priority:** P0 | **Criticality:** High (latent bug, see DEF-01)
- **Description:** nosurf token on every form; exemption globs for /admin/* and /api/*.
- **Modules:** internal/app (middleware.go)
- **Routes / interfaces:** cross-cutting
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** Glob exemption matches one path segment only, so `/api/v1/*` is NOT exempt: Bearer-only POSTs are likely rejected 403 (scratch-verified, no test). Queues replay form body with stale token -> 403.
- **Existing tests:** auth_handlers_test.go (token handling, unverified); none for API POST
- **New implementation:** TBD (pending 03/04)

### F-014 Security headers and request logging
- **Sources:** F-HTTP-14
- **Priority:** P0 | **Criticality:** Medium
- **Description:** CSP, X-Frame-Options, nosniff, referrer and permissions policies; request id; structured request log with token masking.
- **Modules:** internal/app (router.go, middleware.go)
- **Routes / interfaces:** cross-cutting
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** CSP allows inline scripts/styles and wasm eval; no HSTS (proxy's job); log masks tokens in paths.
- **Existing tests:** security_headers_test.go
- **New implementation:** TBD (pending 03/04)

### F-015 Response compression
- **Sources:** F-HTTP-15
- **Priority:** P2 | **Criticality:** Low
- **Description:** gzip level 5 for text types; skipped for Range requests.
- **Modules:** internal/app (router.go)
- **Routes / interfaces:** cross-cutting
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** Shopping list HTML ~300 KB; images/fonts/manifest not compressed.
- **Existing tests:** compress_test.go
- **New implementation:** TBD (pending 03/04)

### F-016 Language selection and i18n runtime
- **Sources:** F-HTTP-16
- **Priority:** P0 | **Criticality:** High (all UI text)
- **Description:** Language from user locale, cookie or Accept-Language; Italian and English catalogs; flash/error messages are i18n keys translated at render.
- **Modules:** internal/i18n, internal/app (i18n.go), cmd/i18ncheck
- **Routes / interfaces:** POST /language
- **Tables (R/W):** users.locale W; `lang` cookie
- **Business rules:** —
- **Edge cases:** '' locale = follow browser (existing users backfilled to 'it'); `next` sanitised; cookie 1 year; Italian URLs/cookie names are part of the external contract; missing it key falls back to en; i18ncheck fails CI on catalog errors.
- **Existing tests:** language_test.go, local_path_test.go, i18n_*_test.go, catalog tests
- **New implementation:** TBD (pending 03/04)

### F-017 Appearance (theme mode and accent)
- **Sources:** F-HTTP-17
- **Priority:** P1 | **Criticality:** Low
- **Description:** Light/dark/system x four accents; cookie-based, rendered server-side.
- **Modules:** internal/app (appearance.go), static/js/theme.js
- **Routes / interfaces:** settings page; cookies `tema_modo`, `tema_colore`
- **Tables (R/W):** cookies only
- **Business rules:** —
- **Edge cases:** Legacy `theme` cookie still read and mapped; cookies not HttpOnly (JS writes them).
- **Existing tests:** appearance_test.go
- **New implementation:** TBD (pending 03/04)

### F-018 Macro and calorie computation
- **Sources:** F-DOM-01
- **Priority:** P0 | **Criticality:** High (numeric core; float semantics must be reproduced explicitly)
- **Description:** kcal/protein/carbs/fat for ingredients, recipes (per serving), meal items, meals, days, weeks; cheat meals replace planned items.
- **Modules:** internal/macros (macros.go), internal/domain; db/shopping.go and db/recipes.go call it
- **Routes / interfaces:** library (no routes)
- **Tables (R/W):** ingredients R, recipe_ingredients R, meal_items R, meal_item_customizations R, meal_cheat_items R
- **Business rules:** R-01, R-02, R-11
- **Edge cases:** Pieces without unit weight count as grams; recipe servings <= 0 -> zero; customizations override a recipe; kcal not derived from macros; negative per-100 accepted; unrounded float64, rounding only at display.
- **Existing tests:** macros_test.go, grams_test.go, shares_test.go
- **New implementation:** TBD (pending 03/04)

### F-019 Piece (unit weight) support
- **Sources:** F-DOM-02
- **Priority:** P0 | **Criticality:** Medium
- **Description:** Ingredients can be counted in pieces ('pz') when unit_weight_g > 0; OFF import derives it from the quantity text.
- **Modules:** internal/domain (PieceWeight), internal/macros (Grams), internal/off (ParseUnitWeightG)
- **Routes / interfaces:** —
- **Tables (R/W):** ingredients.unit_weight_g; meal_items/recipe_ingredients.quantity_unit
- **Business rules:** R-02, R-28
- **Edge cases:** Silent pz->g fallback without unit weight; removing unit weight while pieces are in use handled in DB layer; '6 x 25 g' -> 25, '1 L' -> none; customizations have no unit field; cheat items have no unit column (grams inferred).
- **Existing tests:** grams_test.go, off/serving_test.go, db/unit_weight_test.go
- **New implementation:** TBD (pending 03/04)

### F-020 Weekly planner dashboard
- **Sources:** F-HTTP-18
- **Priority:** P0 | **Criticality:** High (largest handler file, hardest port)
- **Description:** Main screen: week navigation, day tabs, meals and items per day, macro totals and bars, household columns, add menu, swipe between days. A day can also hold reminders: meals with no food (a supplement, a medicine) with a name, a start time, an optional end time and a note of up to 200 characters. Drag and drop (dnd.js, partials/day_card.html) reorders the items of one meal by their grip, shown on wide screens only; there is no arrow fallback, meals cannot be dragged and items cannot be dragged to another meal (the "Move to..." menu does that, F-023). Removing an item or a cheat, saving an item's quantities from its people dialog and moving an item answer at once and are queued in localStorage (week_queue.js): the row is hidden (delete, move to another day) or dimmed (quantity save, move to another meal), and the day is fetched again once the queue is empty.
- **Modules:** internal/app (plan_handlers.go ~1250 lines, add_handlers.go, meal_time_handlers.go), static/js day_tabs/day_swipe/dnd/week_queue/household
- **Routes / interfaces:** GET / (?start=), GET /days/{date}, POST /meals, /meals/reorder, /meals/{id}/delete|time|items*, /meal-items/{id}*, /week/add|meal|workout|reminder, POST /reminders
- **Tables (R/W):** weekly_plans RW, meals RW, meal_items RW, meal_cheat_items R, household_* R, workout_logs R, water_logs R; reminders are `meals` rows (is_reminder = 1, note, start_time, end_time), not rows of the `reminders` table (that one belongs to push notifications, F-040)
- **Business rules:** R-01, R-02, R-08b, R-18, R-38, R-39 (topic assignment)
- **Edge cases:** 409 on reorder conflicts; `X-Week-Queue` -> 204; OOB pill swap; push-url on day change; POST returns re-rendered day card (fragment is the unit of interaction); a quantity save that changes the unit or has an invalid number skips the queue; `POST /meals/reorder` exists but no template calls it.
- **Existing tests:** plan_handlers_test.go, plan_select_test.go, plan_kcal_test.go, day_swipe_test.go, week_queue_test.go, meal_time_handlers_test.go
- **New implementation:** TBD (pending 03/04)

### F-021 Item picker and replace dialogs
- **Sources:** F-HTTP-19
- **Priority:** P0 | **Criticality:** High
- **Description:** Add an ingredient/recipe to a meal through a live picker (tabs, barcode scan, store prices); replace an item with ranked suggestions.
- **Modules:** internal/app (plan_handlers.go, replace_handlers.go), static/js picker/replace/ingredient_search/scanner, internal/macros (replace.go)
- **Routes / interfaces:** GET /meals/{id}/items/new, /meals/{id}/picker, /meal-items/{id}/replace*, /recipes/{id}/items/{id}/replace*
- **Tables (R/W):** ingredients R, recipes R, off_products R (FTS), ingredient_store_products R, meal_items W
- **Business rules:** R-04, R-29 (topic assignment)
- **Edge cases:** Dialog loaded into `#modal-host-2`; search limited 60/min/IP; double debounce (local per keystroke, OFF after typing stops); barcode needs HTTPS/localhost camera (native BarcodeDetector or vendored WASM ponyfill).
- **Existing tests:** meal_picker_test.go, picker_quantity_test.go, search_picker_test.go, search_dedupe_test.go, replace_handlers_test.go, search_barcode_test.go
- **New implementation:** TBD (pending 03/04)

### F-022 Adherence score, streaks and replacement ranking
- **Sources:** F-DOM-03
- **Priority:** P1 | **Criticality:** Medium
- **Description:** Daily adherence (100 minus kcal deviation caused by cheats), weekly average, streak; ranking of replacement ingredients with similar macros.
- **Modules:** internal/macros (adherence.go, replace.go)
- **Routes / interfaces:** library (used by dashboard, stats, replace dialog)
- **Tables (R/W):** read-only over plan tables
- **Business rules:** R-03, R-04
- **Edge cases:** Week with nothing planned scores 0 (not 100); day with zero planned kcal but cheats scores 0; only kcal drives the score; ScoreWeek excludes days without planned macros.
- **Existing tests:** adherence_test.go, replace_test.go
- **New implementation:** TBD (pending 03/04)

### F-023 Meal item move, customize, cheat meals and household split
- **Sources:** F-HTTP-20
- **Priority:** P0 | **Criticality:** Medium
- **Description:** Move an item to another meal/day; per-item recipe customisations; off-plan 'cheat' items; per-person quantities.
- **Modules:** internal/app (move_handlers.go, customize_handlers.go, cheat_handlers.go, household_handlers.go), static/js household.js
- **Routes / interfaces:** /meal-items/{id}/move|customize*|people, /meals/{id}/cheat/*, /meal-cheat-items/{id}/delete, /meals/{id}/people/{pid}/skip
- **Tables (R/W):** meal_items W, meal_item_customizations W, meal_cheat_items W, household_item_quantities W, household_meal_skips W
- **Business rules:** R-01, R-18, R-19 (topic assignment)
- **Edge cases:** HX-Redirect/204 outcomes; quantity 0 = not eaten; cheats replace official items in macro total; shopping ignores customizations while macros honour them (DEF-15).
- **Existing tests:** move_handlers_test.go, household_handlers_test.go, qty_edit_test.go
- **New implementation:** TBD (pending 03/04)

### F-024 Weekly templates and plan generation
- **Sources:** F-HTTP-21, F-DOM-08
- **Priority:** P1 | **Criticality:** Medium
- **Description:** Weekly templates with slots (apply, copy previous week, reset) and automatic week generation from the nutritionist plan [premium auto_plan]. Slots are reordered within their day group by dragging the grip (dnd.js, pages/template_edit.html); there is no arrow fallback.
- **Modules:** internal/app (templates_handlers.go, plan_handlers.go, planner_handlers.go), internal/planner, internal/service (PlannerService), static/js dnd.js
- **Routes / interfaces:** /templates*, POST /week/apply-template|copy-previous|reset|generate
- **Tables (R/W):** meal_templates RW, meal_template_slots RW, weekly_plans RW (template_id, source_plan_id), meals W, meal_items W; nutritionist_* R
- **Business rules:** R-12, R-13
- **Edge cases:** Greedy seeded generator (Go math/rand seeded with weekStart.Unix(), zone dependent); refuses when no kcal target, no variations or week not empty; plan creation and SetSourcePlan not shown atomic; deleting a used template likely fails (DEF-04); active template unique only in code; the draggable slot list has no `data-csrf` and no enclosing form, so the reorder POST is likely refused by CSRF and the page reloads (static reading, not executed).
- **Existing tests:** planner/generator_test.go (6), db/planner_db_test.go, plan_handlers_test.go (partial), require_feature_test.go; none for service
- **New implementation:** TBD (pending 03/04)

### F-025 Nutritionist plan editor
- **Sources:** F-HTTP-22
- **Priority:** P1 | **Criticality:** Medium
- **Description:** Plan of meal types, variations and foods that feeds the generator; picker with live search.
- **Modules:** internal/app (nutritionist_handlers.go), internal/db (nutritionist.go)
- **Routes / interfaces:** /piano-nutrizionale (the page); GET /nutrizionista is a plain 302 alias to it; the other /nutrizionista/* routes are live editing endpoints (picker, meal types, variations, add-food dialog, items), and their POSTs redirect back to the page after saving
- **Tables (R/W):** nutritionist_plans, nutritionist_meal_types, nutritionist_meal_variations, nutritionist_meal_items (RW)
- **Business rules:** R-13, R-22 (effective plan)
- **Edge cases:** One active plan per user (partial unique index); SET NULL FKs conflict with CHECK so recipes in plan items cannot be deleted (DEF-03); Italian default plan name stored on rows; Italian URL is contract.
- **Existing tests:** nutritionist_ownership_test.go
- **New implementation:** TBD (pending 03/04)

### F-026 Workouts, water log and daily goal
- **Sources:** F-HTTP-23, F-DOM-17, F-DOM-18
- **Priority:** P0 | **Criticality:** Medium (low test coverage)
- **Description:** Log/copy/edit/delete workouts (built-in and custom activities, kcal scaled to body weight), quick water log with undo, per-user water target, optional addition of burned kcal to the daily goal.
- **Modules:** internal/app (workout_handlers.go, water_handlers.go, plan_handlers.go goalKcalFor), internal/domain (WorkoutKcal), static/js workout_form.js
- **Routes / interfaces:** /allenamento*, POST /water, /water/delete-last
- **Tables (R/W):** workout_activities RW (user_id NULL = built-in, 11 seeded), workout_logs RW, water_logs RW, users.water_target_ml, users.workouts_in_goal
- **Business rules:** R-38, R-39
- **Edge cases:** Unknown weight uses 70 kg reference; kcal_burned is a snapshot at insert; water target <= 0 -> 2000; stats divide weekly water by 7; water widget swaps outerHTML on `#water-widget-{date}`; constant duplicated.
- **Existing tests:** goal_kcal_test.go only; no dedicated handler tests found; none for WorkoutKcal
- **New implementation:** TBD (pending 03/04)

### F-027 Shopping list
- **Sources:** F-HTTP-24, F-DOM-10
- **Priority:** P0 | **Criticality:** High (most complex client-server contract)
- **Description:** List generated from 1-4 weeks of plans with ticking, ignoring, quantities, manual items, merge/undo, grouping, ordering, copy to another week, pre-shopping check, price lookup, progress card and offline queue. Search filters the rows while typing and opens the sections that match; which sections are open is kept in sessionStorage (shop_sections.js). On touch screens a swipe right ignores or restores a row, and a swipe left deletes, hand-added items only (swipe.js). The list menu has a keep-screen-on item (awake.js; touch devices with the Wake Lock API). In the user's own order (custom grouping) rows are dragged by their grip (dnd.js, pages/shopping_list.html); "Reorder" shows up and down arrows as the fallback (reorder.js) and turns swipe off. The queue (shop_queue.js, localStorage) covers tick, ignore/restore, delete and edit of hand-added items, quantity and add; merge, copy, regenerate, pre-shopping check, grouping and reorder are not queued.
- **Modules:** internal/app (shopping_*.go, stores_handlers.go), internal/db (shopping*.go), internal/household, static/js shop_*.js, sheet/swipe/reorder/manual/precheck/dnd/awake
- **Routes / interfaces:** /shopping-list*, /shopping-list/{id}/*, /shopping-list/items/*, /shopping-list/user-items/*
- **Tables (R/W):** shopping_lists, shopping_list_items, shopping_user_items, shopping_list_merges, shopping_list_order, shopping_similar_dismissed, shopping_list_shares (RW); weekly_plans/meals/meal_items (R, and rewritten on auto merge); cid idempotency store (shopping_seen.go; in-memory map, not a table, see DEF-14)
- **Business rules:** R-14, R-15, R-16, R-17, R-18
- **Edge cases:** Client headers `X-Shop-Queue`, `X-Shop-Refresh`; cid idempotent for 1 day; merge-undo toast consumed once; meals with cheats skipped; precheck all-or-nothing; checked kept only if quantity unchanged (< 0.01); Generate creates plan rows, non-deterministic sort_order; row_key encodes ids ('i12','u7'); ~300 KB HTML.
- **Existing tests:** shopping_*_test.go (app), db/shopping*_test.go, shop_progress_test.go, household_test.go, unit_weight_test.go
- **New implementation:** TBD (pending 03/04)

### F-028 Recipes library
- **Sources:** F-HTTP-25, F-DOM-09
- **Priority:** P0 | **Criticality:** High
- **Description:** Recipe list with live search, create/edit, items with quantity editor, duplicate, bulk delete, per-serving nutrition; public sharing.
- **Modules:** internal/app (recipes_handlers.go), internal/db (recipes.go), internal/macros
- **Routes / interfaces:** /recipes*
- **Tables (R/W):** recipes RW, recipe_ingredients RW, recipe_photos R
- **Business rules:** R-11, R-33, R-34, R-24 (shared with F-029/F-030)
- **Edge cases:** Ownership 403 vs 404 split; name unique per user NOCASE (ASCII only); drafts hidden; deleting a recipe cascades into every user's meal_items (DEF-05) and is blocked by cheats/nutritionist items (DEF-03); demo caps; servings 0 -> zero.
- **Existing tests:** recipes_list_test.go, ingredient_ownership_test.go, db/recipe_*_test.go
- **New implementation:** TBD (pending 03/04)

### F-029 Recipe import from URL
- **Sources:** F-DOM-19
- **Priority:** P2 | **Criticality:** Medium
- **Description:** User pastes a recipe URL; name, description, servings and ingredient lines are prefilled from schema.org JSON-LD.
- **Modules:** internal/recipeimport, internal/app (recipes_handlers.go)
- **Routes / interfaces:** POST /recipes/import (disabled in demo)
- **Tables (R/W):** none until the user saves
- **Business rules:** R-33, R-24
- **Edge cases:** HTML-escaped JSON retried; @graph; first recipe only; fetch 10 s, <= 5 redirects, body <= 5 MiB; SSRF guard has DNS-rebinding window; parseYield can go negative; ingredients not matched to catalog.
- **Existing tests:** recipeimport_test.go (7)
- **New implementation:** TBD (pending 03/04)

### F-030 Recipe photos
- **Sources:** F-DOM-20
- **Priority:** P2 | **Criticality:** Low
- **Description:** Upload JPEG/PNG, stored re-encoded (max 1200 px, 160 px thumbnail), metadata stripped.
- **Modules:** internal/photo, internal/app (recipe_photo_handlers.go), static/js recipe_photo.js
- **Routes / interfaces:** POST /recipes/*/photo; photo serving routes (see audit/http-ui.md route table)
- **Tables (R/W):** recipe_photos (BLOBs, 1 per recipe, etag) W
- **Business rules:** R-34
- **Edge cases:** Pixel cap 16 Mpx before decode; format whitelist; one-slot decode semaphore; body cap applied before CSRF; EXIF orientation not applied (guess); client resizes to JPEG first.
- **Existing tests:** photo_test.go (6), recipe_photo_test.go
- **New implementation:** TBD (pending 03/04)

### F-031 Ingredients catalog, categories and OFF import
- **Sources:** F-HTTP-26, F-DOM-24
- **Priority:** P0 | **Criticality:** High
- **Description:** Own and shared ingredients with per-user categories, allergens, search, barcode, OFF import, quick-create dialogs, name/brand normalisation and `off_aligned` flag. "Move uses" repoints the user's own meals, cheat items, recipes, nutritionist plan and customizations from one ingredient to another. Rules: both ingredients visible to the user, different, with the same unit; rows counted in pieces (meal items, recipe ingredients, plan items) stay where they are when the two piece weights differ, and are reported; a row that would collide with an existing one stays; other users' data and the source ingredient are untouched.
- **Modules:** internal/app (ingredients_handlers.go 1300+ lines, categories_handlers.go, quick_handlers.go), internal/db (ingredients.go, ingredient_normalize.go, ingredient_move.go)
- **Routes / interfaces:** /ingredients*, /quick/ingredient, /quick/recipe, POST /ingredients/off-import, POST /ingredients/{id}/move
- **Tables (R/W):** ingredients RW, ingredient_categories, ingredient_user_categories, ingredient_allergens, allergen_tags (14 seeded), off_products R; move uses W: meal_items, meal_cheat_items, recipe_ingredients, nutritionist_meal_items, meal_item_customizations
- **Business rules:** R-28, R-32
- **Edge cases:** Catalogue shared across all users on normal installs (intent unconfirmed); ALL-CAPS lowercased only if >= 4 letters and none lowercase; names capped at 200 runes; search 60/min/IP; `ingredients.category_id` is stale; no delete function (retire via superseded_by).
- **Existing tests:** ingredient_*_test.go, quick_barcode_test.go, search_*_test.go, off_thumb_test.go, db/ingredient_normalize_test.go
- **New implementation:** TBD (pending 03/04)

### F-032 OpenFoodFacts product database
- **Sources:** F-DOM-15
- **Priority:** P1 | **Criticality:** High (external data pipeline, heavy)
- **Description:** Local Italian OFF subset (FTS5 search), live barcode lookup, scheduled sync (CSV bootstrap + daily deltas), reconciliation of local ingredients.
- **Modules:** internal/off (3,556 LOC), db ingredients
- **Routes / interfaces:** admin/owner sync endpoints (F-043, F-044); search/barcode via F-021/F-031
- **Tables (R/W):** off_products, off_products_fts, off_products_staging, off_sync_state RW; ingredients (create/supersede)
- **Business rules:** R-28, R-29, R-30, R-31
- **Edge cases:** Plausibility limits; swap guard 80%; interrupted swap forces bootstrap; hourly retry without back-off; reconciler matches by name only; FindByBarcode does not normalise; derived cache to re-import, not migrate.
- **Existing tests:** off/dump_test.go (12), client_test.go (8), barcode_test.go (5), format_test.go (8), serving_test.go, thumb_test.go, reconciler_test.go (2)
- **New implementation:** TBD (pending 03/04)

### F-033 Onboarding wizard, profile and body indices
- **Sources:** F-HTTP-27, F-DOM-04
- **Priority:** P0 | **Criticality:** Medium
- **Description:** Five-step onboarding computing TDEE/macros, profile editing, product tour; BMI, BMR (Mifflin-St Jeor), activity factor, protein reference weight.
- **Modules:** internal/app (onboarding_handlers.go, profile_handlers.go, tour_handlers.go), internal/profile, static/js profile.js/tour.js
- **Routes / interfaces:** /onboarding, /profile, /tour/*
- **Tables (R/W):** users (profile columns, bmi, bmr, targets, onboarding_completed_at, tour_dismissed_at) RW
- **Business rules:** R-05
- **Edge cases:** Two TDEE multiplier tables (profile 1.4 default vs service 1.2 default, DEF-18); sex other than M treated as F; age by calendar year; JS twin of ProteinWeight (profile.js, 18 KB); step state in hidden fields; tour starts once.
- **Existing tests:** onboarding_save_test.go, onboarding_tdee_test.go, goal_kcal_test.go, profile_test.go
- **New implementation:** TBD (pending 03/04)

### F-034 Weight log and trend text
- **Sources:** F-DOM-06, F-HTTP-27
- **Priority:** P0 | **Criticality:** Medium
- **Description:** One weigh-in per day (upsert), range reads, delete, chart; stats tile states the change over the displayed weeks in words. (UI part lives in F-033's route group `/profile/peso*`.)
- **Modules:** internal/db (weight.go), internal/app (weight_handlers.go, stats_view.go weightTrend), static/js charts.js
- **Routes / interfaces:** /profile/peso*
- **Tables (R/W):** weight_logs RW
- **Business rules:** R-08, R-09
- **Edge cases:** Second entry same day overwrites; weight CHECK 0-500; 0.05 kg threshold for 'steady'; unparsable stored date becomes year 1; no smoothing exists (first-vs-last delta only); LastInsertId unreliable on upsert-update.
- **Existing tests:** weight_range_test.go, stats_view_test.go (contents not read)
- **New implementation:** TBD (pending 03/04)

### F-035 Statistics and adaptive TDEE
- **Sources:** F-HTTP-28, F-DOM-05, F-DOM-07
- **Priority:** P1 | **Criticality:** Medium
- **Description:** Progress charts (weekly averages of kcal/macros, workouts, cheats, water, adherence, weight, TDEE series) and adaptive-TDEE suggestion with accept button [premium tdee_adaptive].
- **Modules:** internal/app (stats_handlers.go, stats_view.go, tdee_handlers.go), internal/tdee, internal/service (TDEEService), static/js charts.js
- **Routes / interfaces:** GET /stats, POST /tdee/accept
- **Tables (R/W):** weekly_plans R (creates empty rows as a side effect), weight_logs R, workout_logs R, water_logs R, users R/W (target)
- **Business rules:** R-06, R-07, R-09, R-10, R-20
- **Edge cases:** Needs >= 1 logged day and two interpolated weights; values outside (500, 8000) discarded; confidence 25/50/75/100; intake = plan, not diary; 6-day weight span divided by 7 (author's reading, DEF-19); empty weeks give zeros except TDEE/adherence; accept gated.
- **Existing tests:** tdee/estimator_test.go (8), stats_view_test.go, require_feature_test.go, i18n_stats_test.go; none for TDEEService
- **New implementation:** TBD (pending 03/04)

### F-036 Settings hub
- **Sources:** F-HTTP-29
- **Priority:** P0 | **Criticality:** High (DEF-02)
- **Description:** Sections appearance/meal times/lists/app/account/security: meal times, keep-awake, workouts-in-goal, recipe photos, password change, account deletion, links to sub-pages.
- **Modules:** internal/app (settings_handlers.go, meal_time_handlers.go)
- **Routes / interfaces:** /settings*, POST /settings/password, POST /settings/delete-account
- **Tables (R/W):** users (flags) RW, meal_time_defaults RW
- **Business rules:** R-38 (workouts_in_goal)
- **Edge cases:** Password change/delete need password, 5/min; account deletion fails with FK error for users who authored ingredients (DEF-02); other devices' sessions survive deletion; meal-time names matched NOCASE.
- **Existing tests:** settings_keep_awake_test.go, settings_limit_test.go, meal_time_handlers_test.go
- **New implementation:** TBD (pending 03/04)

### F-037 Data export and import
- **Sources:** F-HTTP-30
- **Priority:** P1 | **Criticality:** Medium
- **Description:** User data JSON download; per-week export and import of a plan.
- **Modules:** internal/app (export_handlers.go, settings_handlers.go)
- **Routes / interfaces:** GET /settings/export, GET /week/{start}/export, POST /week/{start}/import
- **Tables (R/W):** users, weight_logs, water_logs, workout_logs, recipes (user export); plan tables (week export/import; both create the week's `weekly_plans` row if missing, so export writes on read)
- **Business rules:** —
- **Edge cases:** User export is incomplete (profile, weight/water/workout logs, recipes only; router comment calls it GDPR export). Its recipes are the visible ones: other users' public recipes in the user's catalogue are included, the user's own drafts are not (DEF-38). Week import format stability is part of parity.
- **Week CSV (export):** comma separated; Italian header `giorno,pasto,tipo,nome,quantita,unita,kcal,proteine,carbs,grassi`, plus a last `ora` column only when the user shows meal times; days `Lunedi` to `Domenica` without accents; `tipo` is `ingrediente`, `ricetta` (unit `porzioni`) or `promemoria` (reminders, only with `ora`); quantity up to 2 decimals, nutrition with 1; a meal with cheats exports its cheat items instead of the planned ones.
- **Week CSV (import):** multipart field `csv_file` (the 2 MB in the code is the in-memory buffer, not a size cap); only `ingrediente` rows are kept, so recipe rows are lost; the meal must already exist and match by day and name (case ignored, reminders excluded); the ingredient must match the name exactly, case ignored, among the first 5 search results; quantity > 0, comma or dot; a unit other than `pz` or `ml` becomes `g`; items are added to the existing ones (cheat rows come back as planned items); missing meals and ingredients are listed in the flash message, other bad rows are skipped silently; a row with a different column count from the header, or malformed quoting, rejects the whole file.
- **Existing tests:** export_handlers_test.go
- **New implementation:** TBD (pending 03/04)

### F-038 Household members
- **Sources:** F-HTTP-31, F-DOM-11
- **Priority:** P1 | **Criticality:** Medium
- **Description:** Up to 6 non-login people sharing meals with their own kcal target; quantities scaled by ratio and rounded to steps; per-person overrides, skipped meals and shopping shares.
- **Modules:** internal/household, internal/db (household.go), internal/app (household_handlers.go), static/js household.js
- **Routes / interfaces:** /settings/household*; per-item people dialog (F-023)
- **Tables (R/W):** household_people, household_item_quantities, household_meal_skips, shopping_list_shares (person_id 0 = owner, no FK)
- **Business rules:** R-18, R-19
- **Edge cases:** Ratio exactly 1 gives unrounded owner quantity (float equality); cheats scaled by ratio; max-6 check not atomic; owner is not a person; Delete removes shares in code.
- **Existing tests:** household/household_test.go, db/household_test.go, household_handlers_test.go
- **New implementation:** TBD (pending 03/04)

### F-039 Price stores (plugins) and price estimate
- **Sources:** F-HTTP-32, F-DOM-16
- **Priority:** P2 | **Criticality:** Medium
- **Description:** Connect built-in or custom store plugins (URL templates + sealed token), order/enable/test, product search, availability, price estimate in whole packs for the shopping list. The search sources (the stores and OpenFoodFacts) are ordered by dragging their grip (dnd.js, pages/stores.html) or with the always visible up and down arrows (reorder.js).
- **Modules:** internal/stores, internal/app (stores_handlers.go), internal/db (stores.go), internal/notify (SafeClient), static/js dnd.js/reorder.js
- **Routes / interfaces:** /settings/stores*, POST /shopping-list/{id}/prices, /shopping-list/prices-notice
- **Tables (R/W):** store_plugins RW (token sealed AES-GCM, key = SHA-256 of SECRET_KEY), ingredient_store_products RW, ingredients (import)
- **Business rules:** R-24, R-25, R-26, R-27
- **Edge cases:** Needs SECRET_KEY; private addresses blocked unless STORES_ALLOW_PRIVATE; 6 s, body <= 1 MiB, no redirects; invalid products silently dropped; disabled in demo; built-in stores use `builtin://` URLs.
- **Existing tests:** stores/stores_test.go, builtin_test.go, db/stores_test.go, stores_handlers_test.go, stores_builtin_test.go
- **New implementation:** TBD (pending 03/04)

### F-040 Reminders, notifications and Web Push
- **Sources:** F-HTTP-33, F-DOM-14
- **Priority:** P2 | **Criticality:** Medium
- **Description:** Water/gym/meal/custom reminders delivered as Web Push in the user's time zone with quiet hours, exactly once; device subscription, test push.
- **Modules:** internal/notify, internal/app (notifications_handlers.go), static/js notifications.js, sw.js push handler
- **Routes / interfaces:** /settings/notifications*, POST /notifications/subscribe|unsubscribe|test
- **Tables (R/W):** push_subscriptions, reminders, notification_settings, notification_meal_mutes, notification_log RW; instance_settings (VAPID keys, private key stored plain)
- **Business rules:** R-23, R-24
- **Edge cases:** 1-minute ticker; due window 2 min (no catch-up, no retry); DST and midnight look-ahead; wrap-around quiet hours; invalid 'HH:MM' read as 00:00; 404/410/401/403 delete subscription; exactly-once via DB uniqueness; CSRF token in `X-CSRF-Token` header; disabled in demo.
- **Existing tests:** notify_test.go, webpush_test.go, client_test.go, notifications_handlers_test.go
- **New implementation:** TBD (pending 03/04)

### F-041 PWA manifest and service worker
- **Sources:** F-HTTP-34
- **Priority:** P1 | **Criticality:** Medium
- **Description:** Dynamic manifest by accent; versioned service worker caching /static, push handlers, install hints.
- **Modules:** internal/app (pwa_handlers.go), internal/web (pwa.go), static/js pwa.js
- **Routes / interfaces:** GET /manifest.webmanifest, GET /sw.js
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** no-cache; Vary: Cookie; cache name `nutreek-static-<version>`; cache-first only for same-origin GET /static; no offline page; offline behaviour only via localStorage queues.
- **Existing tests:** pwa_handlers_test.go, web/pwa_test.go
- **New implementation:** TBD (pending 03/04)

### F-042 API tokens and REST API v1
- **Sources:** F-HTTP-35
- **Priority:** P2 | **Criticality:** High (zero coverage, latent bug)
- **Description:** Personal API tokens [premium api_access] and JSON endpoints: me, week, ingredients, activities, log water/weight/workout.
- **Modules:** internal/app (api_handlers.go, settings_handlers.go), internal/db (api_tokens.go)
- **Routes / interfaces:** /settings/api-tokens*, /api/v1/*
- **Tables (R/W):** api_tokens RW (SHA-256 hex hash; write on every API call); weight/water/workout logs W
- **Business rules:** R-20
- **Edge cases:** Bearer auth; no scopes; no rate limit on /api/v1; CSRF exemption gap (DEF-01); only create route has requireFeature; not in demo; token format `nutreek_` + 32 hex bytes.
- **Existing tests:** none for the API itself (api/v1 only in demo_lockdown_test.go)
- **New implementation:** TBD (pending 03/04)

### F-043 Admin token endpoints
- **Sources:** F-HTTP-36
- **Priority:** P2 | **Criticality:** Low
- **Description:** Machine endpoints: reconcile ingredients, OFF dump refresh/status.
- **Modules:** internal/app (admin_handlers.go, admin_off_handlers.go)
- **Routes / interfaces:** POST /admin/reconcile-ingredients, POST /admin/refresh-off-dump, GET /admin/off-status
- **Tables (R/W):** ingredients, off_* tables
- **Business rules:** R-30, R-31
- **Edge cases:** `X-Admin-Token` constant-time compare; empty config -> 404; wrong -> 403; 30/min/IP; CSRF-exempt through `/admin/*` glob (one segment only).
- **Existing tests:** demo_lockdown_test.go (lockdown only)
- **New implementation:** TBD (pending 03/04)

### F-044 Owner panel
- **Sources:** F-HTTP-37
- **Priority:** P2 | **Criticality:** Medium
- **Description:** Owner-only overview: OFF sync card, feature toggles, user list with premium grant/revoke and role change, update check and how-to.
- **Modules:** internal/app (admin_panel_handlers.go, owner_handlers.go, updates_handlers.go), static/js off_sync.js/updates.js
- **Routes / interfaces:** /admin/panel*, /admin/update, /profile/off-status|off-sync
- **Tables (R/W):** features RW, subscriptions RW, users.role W, instance_settings
- **Business rules:** R-20, R-21, R-35 (topic assignment)
- **Edge cases:** 404 for non-owners; ownership = env OWNER_EMAIL (case-insensitive), not a DB role; feature cache invalidated on toggle; subscriptions are manual (no payment provider).
- **Existing tests:** updates_test.go, require_feature_test.go
- **New implementation:** TBD (pending 03/04)

### F-045 Premium gating and subscriptions
- **Sources:** F-HTTP-38, F-DOM-13
- **Priority:** P1 | **Criticality:** Medium (fail-open decision)
- **Description:** Feature flags with per-feature premium flag and kill switch, instance master switch PREMIUM_ENABLED, owner bypass, subscription expiry, upgrade info page.
- **Modules:** internal/app (features.go), internal/db (features.go, subscriptions.go), internal/domain
- **Routes / interfaces:** GET /upgrade; `requireFeature` on routes
- **Tables (R/W):** features RW (5 seeded), subscriptions RW
- **Business rules:** R-20, R-21
- **Edge cases:** Order: master switch off -> allow; owner -> allow; kill switch -> deny; non-premium -> allow; premium needs active subscription; DB error -> allow; unknown key -> allow; 60 s per-process cache; `micronutrients` seeded but unused; no payment integration; HTMX denial -> 403 + HX-Redirect.
- **Existing tests:** require_feature_test.go, db/subscriptions_test.go (4); no truth-table test
- **New implementation:** TBD (pending 03/04)

### F-046 Coach mode
- **Sources:** F-HTTP-39, F-DOM-12
- **Priority:** P2 | **Criticality:** Low
- **Description:** Coach role manages clients and a library of plans assigned to them [premium coach_mode]; clients get the assigned plan as effective nutrition plan.
- **Modules:** internal/app (coach_handlers.go), internal/db (coach.go), internal/service (EffectivePlanFull)
- **Routes / interfaces:** /coach*
- **Tables (R/W):** coach_clients RW, nutritionist_plans R, weekly_plans.source_plan_id, users.role
- **Business rules:** R-22
- **Edge cases:** 404 unless role = coach; one coach per client; only the coach's own plan assignable; `ErrCoachClientNotFound` conflates two causes; demo allows client switching inside the group.
- **Existing tests:** db/coach_test.go, demo_coach_test.go, nutritionist_ownership_test.go; none for the service
- **New implementation:** TBD (pending 03/04)

### F-047 Update notice for the owner
- **Sources:** F-HTTP-40, F-DOM-21
- **Priority:** P2 | **Criticality:** Low
- **Description:** Checks a GitHub-hosted versions.json; owner sees an update banner/card and a how-to-update page.
- **Modules:** internal/updates, internal/app (updates_handlers.go), static/js updates.js
- **Routes / interfaces:** owner panel routes, /admin/update
- **Tables (R/W):** instance_settings (update_check)
- **Business rules:** R-35
- **Edge cases:** First check ~1 min after start then every 24 h; dev builds never check; off with UPDATE_CHECK=false and in demo; a failed check hides an earlier success; result not persisted; hard-coded repository URL.
- **Existing tests:** updates_test.go (5), app/updates_test.go
- **New implementation:** TBD (pending 03/04)

### F-048 Public demo mode
- **Sources:** F-HTTP-41, F-DOM-23
- **Priority:** P2 | **Criticality:** Low (non-core) but touches many routes
- **Description:** Separate build (tag `demo`): visitors get a throwaway seeded account (single user, coach or client view), per-IP start limit, per-group catalog scoping, caps, idle sweep and nightly purge.
- **Modules:** cmd/nutreek (demo_on.go/demo_off.go), internal/demo (2,453 LOC incl. seed), internal/app (demo_handlers.go)
- **Routes / interfaces:** POST /demo/session, POST /demo/as; many routes removed
- **Tables (R/W):** demo_meta, demo_groups, demo_members (created at runtime) + users and seeded data
- **Business rules:** R-37
- **Edge cases:** Refuses a DB with real users; 24 h session, idle default 2 h; purge 03:00 UTC and every 5 min for idle groups; body-size limit; seed CLI flags; two binaries from one source (or one runtime flag in the port); bilingual seed content; unseeded random names.
- **Existing tests:** demo_test.go, seed_test.go, purge_test.go, demo_as_test.go, demo_lockdown_test.go, demo_products_test.go, demo_coach_test.go
- **New implementation:** TBD (pending 03/04)

### F-049 Boot, scheduling and operations
- **Sources:** F-HTTP-42
- **Priority:** P0 | **Criticality:** High (operational contract, existing env files)
- **Description:** Config load, migrations, backup scheduler, OFF sync, reconciler, update checker, notifier, graceful shutdown, `-healthcheck`, `-version`, i18ncheck tool.
- **Modules:** cmd/nutreek/main.go, cmd/i18ncheck, internal/config, internal/db (backup.go, store.go)
- **Routes / interfaces:** CLI flags; env vars (about 40, see audit/http-ui.md 5.1)
- **Tables (R/W):** SQLite file, goose_db_version, backup files, sessions
- **Business rules:** R-23, R-30, R-31, R-35 (jobs)
- **Edge cases:** Server has only ReadHeaderTimeout 10 s; shutdown 10 s; backups off by default (VACUUM INTO, keep 7), no restore feature; prod needs SESSION_KEY (unused); migrations run every start (57 applied versions, `VACUUM` in 0036).
- **Existing tests:** internal/config/*_test.go, cmd/nutreek tests
- **New implementation:** TBD (pending 03/04)

### F-050 Build, release and CI
- **Sources:** F-HTTP-43
- **Priority:** P0 | **Criticality:** Medium
- **Description:** Pinned Tailwind v3.4.17, multi-stage Docker build (amd64/arm64), registry publishing, versions.json, demo image, lint and vulnerability scan.
- **Modules:** Dockerfile, docker-compose.yml, Makefile, .github/workflows
- **Routes / interfaces:** —
- **Tables (R/W):** —
- **Business rules:** —
- **Edge cases:** Tailwind CSS generated not committed; distroless nonroot image; `VERSION` and `DEMO` build args; demo deploy optional via API token secret.
- **Existing tests:** internal/web/dockerfile_test.go
- **New implementation:** TBD (pending 03/04)

## Cross-reference: source id -> new id

Primary = the block that owns the source entry. "Also" = secondary appearance.

| Source id | Source title | New id | Also |
|---|---|---|---|
| F-HTTP-01 | App shell, layout and navigation | F-001 |  |
| F-HTTP-02 | Static assets and cache busting | F-002 |  |
| F-HTTP-03 | Health check | F-003 |  |
| F-HTTP-04 | Landing / signed-out home and demo entry | F-004 |  |
| F-HTTP-05 | Local registration | F-005 |  |
| F-HTTP-06 | Local login and logout | F-006 |  |
| F-HTTP-07 | Session invalidation on password change | F-007 |  |
| F-HTTP-08 | Password reset by email | F-008 |  |
| F-HTTP-09 | Two-factor authentication (TOTP, email code, recovery codes) | F-009 |  |
| F-HTTP-10 | Passkeys (WebAuthn) | F-010 |  |
| F-HTTP-11 | Single sign-on (OIDC) | F-011 |  |
| F-HTTP-12 | Rate limiting and client IP | F-012 |  |
| F-HTTP-13 | CSRF protection | F-013 |  |
| F-HTTP-14 | Security headers and request logging | F-014 |  |
| F-HTTP-15 | Response compression | F-015 |  |
| F-HTTP-16 | Language selection and i18n runtime | F-016 |  |
| F-HTTP-17 | Appearance (theme mode + accent) | F-017 |  |
| F-HTTP-18 | Weekly planner dashboard | F-020 |  |
| F-HTTP-19 | Item picker and replace dialogs | F-021 |  |
| F-HTTP-20 | Meal item move, customize, cheat meals, household split | F-023 |  |
| F-HTTP-21 | Weekly templates and plan generation | F-024 |  |
| F-HTTP-22 | Nutritionist plan editor | F-025 |  |
| F-HTTP-23 | Workouts and water log | F-026 |  |
| F-HTTP-24 | Shopping list | F-027 |  |
| F-HTTP-25 | Recipes library | F-028 |  |
| F-HTTP-26 | Ingredients catalog and OFF import | F-031 |  |
| F-HTTP-27 | Onboarding wizard, profile and weight | F-033 | F-034 |
| F-HTTP-28 | Statistics and adaptive TDEE | F-035 |  |
| F-HTTP-29 | Settings hub | F-036 |  |
| F-HTTP-30 | Data export/import | F-037 |  |
| F-HTTP-31 | Household members | F-038 |  |
| F-HTTP-32 | Price stores (plugins) and prices | F-039 |  |
| F-HTTP-33 | Notifications and Web Push | F-040 |  |
| F-HTTP-34 | PWA manifest and service worker | F-041 |  |
| F-HTTP-35 | API tokens and REST API v1 | F-042 |  |
| F-HTTP-36 | Admin token endpoints | F-043 |  |
| F-HTTP-37 | Owner panel (features, users, premium, role, updates, OFF sync) | F-044 |  |
| F-HTTP-38 | Premium gating | F-045 |  |
| F-HTTP-39 | Coach mode | F-046 |  |
| F-HTTP-40 | Upgrade/update notice for owner | F-047 |  |
| F-HTTP-41 | Demo mode (build tag) | F-048 |  |
| F-HTTP-42 | Boot, scheduling and operations | F-049 |  |
| F-HTTP-43 | Build, release and CI | F-050 |  |
| F-DOM-01 | Macro and calorie computation | F-018 |  |
| F-DOM-02 | Piece (unit weight) support | F-019 |  |
| F-DOM-03 | Adherence score, streaks, ingredient swap ranking | F-022 |  |
| F-DOM-04 | Body indices and calorie formula (BMI, BMR, TDEE by formula) | F-033 |  |
| F-DOM-05 | Adaptive TDEE | F-035 |  |
| F-DOM-06 | Weight tracking and trend text | F-034 |  |
| F-DOM-07 | Statistics page | F-035 |  |
| F-DOM-08 | Weekly plan generation from the nutritionist plan | F-024 |  |
| F-DOM-09 | Recipes: nutrition, portions, photos, import | F-028 | F-029, F-030 |
| F-DOM-10 | Shopping list | F-027 |  |
| F-DOM-11 | Household (shared plan with people) | F-038 |  |
| F-DOM-12 | Coach mode | F-046 |  |
| F-DOM-13 | Premium gating and subscriptions | F-045 |  |
| F-DOM-14 | Reminders and Web Push | F-040 |  |
| F-DOM-15 | OpenFoodFacts product database | F-032 |  |
| F-DOM-16 | Store plugins and price estimate | F-039 |  |
| F-DOM-17 | Workouts and daily goal | F-026 |  |
| F-DOM-18 | Water tracking target | F-026 |  |
| F-DOM-19 | Recipe import from URL | F-029 |  |
| F-DOM-20 | Recipe photos | F-030 |  |
| F-DOM-21 | Update notification for the owner | F-047 |  |
| F-DOM-22 | Password-recovery mail | F-008 |  |
| F-DOM-23 | Public demo mode | F-048 |  |
| F-DOM-24 | Ingredient catalog normalisation and OFF alignment | F-031 |  |

Count check: 67 of 67 source ids mapped (43 F-HTTP + 24 F-DOM); ids were parsed from the headings of the raw audit files by script, not typed. Merged features: 50. Rules R-01..R-39 plus R-08b (40 in total) each appear in at least one feature block.

Merged rows (more than one source id): F-008 = F-HTTP-08, F-DOM-22; F-024 = F-HTTP-21, F-DOM-08; F-026 = F-HTTP-23, F-DOM-17, F-DOM-18; F-027 = F-HTTP-24, F-DOM-10; F-028 = F-HTTP-25, F-DOM-09; F-031 = F-HTTP-26, F-DOM-24; F-033 = F-HTTP-27, F-DOM-04; F-034 = F-DOM-06, F-HTTP-27; F-035 = F-HTTP-28, F-DOM-05, F-DOM-07; F-038 = F-HTTP-31, F-DOM-11; F-039 = F-HTTP-32, F-DOM-16; F-040 = F-HTTP-33, F-DOM-14; F-045 = F-HTTP-38, F-DOM-13; F-046 = F-HTTP-39, F-DOM-12; F-047 = F-HTTP-40, F-DOM-21; F-048 = F-HTTP-41, F-DOM-23.
