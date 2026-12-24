<p align="center">
  <img src="docs/img/logo.svg" alt="Nutreek logo" width="96" height="96" />
</p>

<h1 align="center">Nutreek</h1>

<p align="center">
  <strong>Your week of meals, self-hosted.</strong><br />
  An open-source, self-hosted web app to plan meals and track macros per meal, day and week.
</p>

<p align="center">
  <strong>English</strong> · <a href="README.it.md">Italiano</a>
</p>

<p align="center">
  <a href="https://p01--nutreek--7dcjw6mlmtky.code.run/"><img src="https://img.shields.io/badge/Try_the_live_demo-2F7A55?style=for-the-badge" alt="Try the live demo" height="34" /></a>
</p>

<p align="center">
  <sub>Made-up data in a throwaway account, deleted when you stop using it. <a href="docs/demo.md">What the demo is</a>.</sub>
</p>

<p align="center">
  <a href="https://github.com/easly1989/nutreek/actions/workflows/ci.yml"><img src="https://github.com/easly1989/nutreek/actions/workflows/ci.yml/badge.svg" alt="CI status" /></a>
  <a href="https://github.com/easly1989/nutreek/pkgs/container/nutreek"><img src="https://img.shields.io/badge/ghcr.io-nutreek-2496ED?logo=docker&logoColor=white" alt="Container image" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL%20v3-blue.svg" alt="License: AGPL v3" /></a>
</p>

<p align="center">
  <a href="https://buymeacoffee.com/easly1989"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-FFDD00?logo=buymeacoffee&logoColor=black" alt="Buy me a coffee" /></a>
  <a href="https://paypal.me/carloruggiero"><img src="https://img.shields.io/badge/Donate-PayPal-00457C?logo=paypal&logoColor=white" alt="Donate via PayPal" /></a>
  <a href="https://buy.stripe.com/8x26oAeqA7h6dPk80hfbq00"><img src="https://img.shields.io/badge/Donate-Stripe-635BFF?logo=stripe&logoColor=white" alt="Donate via Stripe" /></a>
  <a href="https://liberapay.com/amon2126/donate"><img src="https://img.shields.io/badge/Donate-Liberapay-F6C915?logo=liberapay&logoColor=black" alt="Donate via Liberapay" /></a>
  <a href="https://github.com/sponsors/easly1989"><img src="https://img.shields.io/badge/Sponsor-GitHub-EA4AAA?logo=githubsponsors&logoColor=white" alt="Sponsor on GitHub" /></a>
</p>

Ingredients from a local copy of OpenFoodFacts (search in under 50 ms, even offline) and a barcode scanner, recipes, a nutrition plan with meal variants and automatic week generation, a shopping list, weight tracking with adaptive TDEE, and a coach mode. It installs on your phone like an app.

**Try it first:** the [live demo](https://p01--nutreek--7dcjw6mlmtky.code.run/) is one click, no sign-up, with twelve weeks of made-up meals. Follow a plan, or play a coach or a coach's client. It is deleted after two hours without use, so nothing you put in it stays.

It runs **natively** (one Go binary, no external dependencies) or in **a single Docker container**: SQLite is built in, so there is no separate database to run.

The interface is in **English** and **Italian**. Each user picks the language in Settings; without a choice it follows the browser, and the signed-out pages have a selector. Anyone can add another language with a pull request: see [Translating Nutreek](docs/translating.md).

---

## Features

| Area | What it does |
|------|-------------|
| **Weekly plans** | One day at a time with a calorie ring and macros, meals with a time, water and workouts (your own activities too); macros per meal, day and week, cheat meals, copy from the previous week, move a row to another meal or swap its ingredient for a close one |
| **Ingredients** | Local FTS5 search (<50 ms, offline) with product photos, a barcode scanner in every food picker, a local OpenFoodFacts copy that updates daily, OpenFoodFacts reconciliation |
| **Recipes** | Built from ingredients, imported automatically from a URL (schema.org/Recipe), with a photo; quantities edited in place, in grams or pieces |
| **Templates** | Reusable weekly templates, applied in one click |
| **Nutrition plan** | Meal variants, automatic week generation with a greedy algorithm that aims at your macro targets |
| **Shopping list** | One list from the selected week and what you add by hand, sorted by name, grouped by category or in your own order; check what you already have before you go; prices from a connected store |
| **Household** | Up to six other people share your week, each with a calorie goal and no login; quantities scale to the goal and the shopping list adds everyone up |
| **Notifications** | Reminders sent to the installed app, also when it is closed: water, training, meals and your own, with quiet hours |
| **Stores** | Connect a grocery store (Conad comes with Nutreek): its products show in ingredient search and the shopping list prices them |
| **Weight & hydration** | Daily tracking, trend charts |
| **Adaptive TDEE** | Estimates your real energy needs from your weight and intake trend, and suggests new targets |
| **Workouts** | Workout log with calories burned, weekly overview |
| **Coach mode** | Plan library, client assignment, frozen plan history, coach dashboard |
| **REST API v1** | Bearer tokens; endpoints for the week, ingredients, weight, hydration and workouts |
| **Admin panel** | Feature flags, user management, premium subscriptions (owner only) |
| **Premium gating** | `requireFeature` middleware, 60 s cache, UI badges, redirect to `/upgrade` |
| **Look** | The «Registro» style: rows and rules instead of cards, one menu per row, switches that save when you touch them; light / dark / follow the system × forest / sea / sunset / graphite colour; sidebar on desktop, a bottom bar with four destinations on the phone; guided tour |
| **Languages** | English and Italian, per user or from the browser; community translations welcome, marked beta until complete ([guide](docs/translating.md)) |
| **On your phone** | Installable (manifest and icons in your chosen colour, a service worker for static files); the camera and installing need https |

---

## Screenshots

The demo's data, in English. The same look in light and dark, on desktop and on the phone. The Italian README shows the Italian interface.

### The week

One day at a time: the day tabs with their calories, the meals as rows with their macros, and beside them the calorie ring, water and workouts.

<p align="center">
  <img src="docs/screenshots/en/week.png" width="800" alt="The week: day tabs, meals with calories and macros, calorie ring, water and workout">
</p>

<p align="center">
  <img src="docs/screenshots/en/week-dark.png" width="800" alt="The same week in dark mode">
</p>

### Adding food, barcode included

The picker opens over the week. The camera reads the barcode on the pack and the product shows up ready to add: first among your own ingredients, then in the local OpenFoodFacts copy.

<p align="center">
  <img src="docs/screenshots/en/scanner.png" width="400" alt="The scanner open over the picker, the camera framing a barcode">
  <img src="docs/screenshots/en/picker-barcode.png" width="400" alt="The scanned product, open with protein, carbs and fat and the quantity to add">
</p>

### Recipes and nutrition plan

Recipes with calories and macros per serving; the nutrition plan with the variants of each meal, which feed the picker and the week generator.

<p align="center">
  <img src="docs/screenshots/en/recipes.png" width="400" alt="Recipe list with calories and macros per serving, and filters">
  <img src="docs/screenshots/en/nutrition-plan.png" width="400" alt="Nutrition plan with the variants of each meal as rows">
</p>

### Shopping list and statistics

The shopping list as one list, grouped by category or in your own order, with a cart bar and a two-column print. Statistics with your energy needs estimated from your weight and what you ate.

<p align="center">
  <img src="docs/screenshots/en/shopping.png" width="400" alt="Shopping list with the cart bar, the grouping choice and the items sorted by name">
  <img src="docs/screenshots/en/stats-dark.png" width="400" alt="Statistics in dark mode: summary, estimated energy needs, calories and macros, weight">
</p>

### On the phone

A bottom bar with four destinations (Week, Shopping, Library, Progress); the avatar at the top opens You, with the profile, the preferences and help. It installs as an app from Settings.

<p align="center">
  <img src="docs/screenshots/en/phone-week.png" width="200" alt="The week on the phone">
  <img src="docs/screenshots/en/phone-scanner.png" width="200" alt="The barcode scanner on the phone">
  <img src="docs/screenshots/en/phone-shopping.png" width="200" alt="The shopping list on the phone">
  <img src="docs/screenshots/en/phone-app.png" width="200" alt="Settings, phone app section, with the Install the app button">
</p>

### Coach and administration

The coach panel with clients and the plan library; administration (owner only) with users, features and the OpenFoodFacts sync.

<p align="center">
  <img src="docs/screenshots/en/coach.png" width="400" alt="Coach panel with a client and the plan library">
  <img src="docs/screenshots/en/admin.png" width="400" alt="Administration: users, premium, features and OpenFoodFacts status">
</p>

---

## Stack

- **Backend:** Go 1.27+ (chi, scs, goose, bcrypt, nosurf), hand-written SQL
- **Database:** SQLite via `modernc.org/sqlite` (pure Go, no CGO)
- **Frontend:** server-side rendering with `html/template` + HTMX + Tailwind CSS v3.4.17
- **Deploy:** a static binary or a distroless Docker image (~20 MB)

---

## Requirements

For native development (no Docker):
- Go 1.27 or later — https://go.dev/dl/
- Nothing else. The standalone Tailwind CLI is downloaded into `./bin/` for you.

For a container deploy:
- Docker 24+ and Docker Compose v2

---

## Quickstart (dev, no Docker)

### Linux / macOS (with `make`)

```bash
make setup       # downloads the Tailwind CLI into ./bin/
make tailwind    # builds internal/web/static/css/tailwind.css
make dev         # go run ./cmd/nutreek -> http://localhost:8080
```

### Windows (PowerShell, no `make`)

```powershell
pwsh scripts/setup.ps1       # downloads the Tailwind CLI into .\bin\
pwsh scripts/tailwind.ps1    # builds the CSS (add -Watch for watch mode)
pwsh scripts/dev.ps1         # starts the server on http://localhost:8080
```

The SQLite database is created in `./data/nutreek.db` on first start, and migrations run automatically. The generated CSS (`internal/web/static/css/tailwind.css`) is embedded in the binary at compile time: **always** rebuild it before `go build` or `go run` after changing templates or Tailwind classes.

---

## Quickstart (Docker)

```bash
# Generate a secure session key the first time
export NUTREEK_SESSION_KEY=$(openssl rand -hex 32)

docker compose up --build
# -> http://localhost:8080
```

The database lives in `./data/` (mapped to `/data` in the container).

### Published image (GHCR)

Every GitHub Release `vX.Y.Z` publishes `ghcr.io/easly1989/nutreek` with the tags `:latest`, `:vX.Y.Z` and `:vX.Y` (amd64 + arm64). The image is public: no login needed.

```bash
docker compose pull && docker compose up -d
```

To cut a release: `gh release create vX.Y.Z --generate-notes` (or from the GitHub UI). The workflow can also be run by hand from *Actions → Release* to republish `:latest`. `nutreek -version` prints the version of the running image.

### Updating

Once a day Nutreek reads the latest published version from GitHub ([`versions.json`](https://raw.githubusercontent.com/easly1989/nutreek/site-data/versions.json); it sends nothing). When a newer release is out, the owner sees a card in the sidebar, and in *Administration → Updates* the installed version, «Check now» and a switch to turn the daily check off. `NUTREEK_UPDATE_CHECK=false` turns it off for the whole install. Only release builds (`vX.Y.Z`) check.

Nutreek does not update itself: replacing its own container would need the Docker socket, that is the whole server. To update:

1. **Back up** the database: copy `nutreek.db` from the data folder, or turn on `NUTREEK_BACKUP_ENABLED` (see [Backup](#backup)).
2. Pull the new image and recreate the container with the same volumes:

   ```bash
   docker compose pull
   docker compose up -d
   ```

   With `docker run`: `docker pull ghcr.io/easly1989/nutreek:latest`, then remove the container and start it again with the same options.

Database migrations run by themselves at startup. If your image is pinned to a version tag such as `:v2.0`, change it to the new one or to `:latest`. Tools like [Watchtower](https://containrrr.dev/watchtower/) can pull `:latest` for you; back up first all the same.

There is no downgrade: a newer version may change the database in ways an older one cannot read. To go back, restore the backup taken before updating.

A page left open across an update (an installed app stays open for days) shows «A new version of Nutreek is ready» on its next action, with **Reload** and **Later**; nothing reloads by itself.

---

## Configuration

Every environment variable:

| Variable | Default | Description |
|---|---|---|
| `NUTREEK_ADDR` | `:8080` | HTTP listen address |
| `NUTREEK_DB_PATH` | `./data/nutreek.db` | Path of the SQLite file |
| `NUTREEK_ENV` | `dev` | `dev` or `prod` (`prod` turns on secure cookies) |
| `NUTREEK_SESSION_KEY` | *(auto in dev)* | HMAC key for cookies; **required in `prod`** |
| `NUTREEK_REGISTRATION_OPEN` | `true` | `false` closes registration. Only for the Rust version in progress: this one ignores it |
| `NUTREEK_OWNER_EMAIL` | *(empty)* | Email of the owner: sole access to the admin panel |
| `NUTREEK_PREMIUM_ENABLED` | `false` | If `true`, gates the features marked as premium |
| `NUTREEK_OFF_BASE_URL` | `https://world.openfoodfacts.org` | OpenFoodFacts API host (live barcode lookup) |
| `NUTREEK_OFF_CSV_URL` | `https://static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz` | OFF CSV export the local copy starts from |
| `NUTREEK_OFF_DELTA_URL` | `https://static.openfoodfacts.org/data/delta/` | Folder of OFF's daily changes |
| `NUTREEK_OFF_SYNC_INTERVAL` | `24h` | How often the OFF sync runs (default daily) |
| `NUTREEK_OFF_SYNC_ENABLED` | `true` | Turns the OFF sync scheduler on |
| `NUTREEK_RECONCILE_INTERVAL` | `24h` | How often local ingredients are reconciled with OFF |
| `NUTREEK_RECONCILE_ENABLED` | `true` | Turns the reconciliation job on or off |
| `NUTREEK_ADMIN_TOKEN` | *(optional)* | Token for the legacy admin endpoints |
| `NUTREEK_BACKUP_ENABLED` | `false` | Turns on periodic automatic SQLite backups |
| `NUTREEK_BACKUP_DIR` | `./data/backups` | Where backups are written (the Docker image sets `/data/backups`) |
| `NUTREEK_BACKUP_INTERVAL` | `24h` | How often backups run |
| `NUTREEK_BACKUP_KEEP` | `7` | How many backups to keep (the oldest are deleted) |
| `NUTREEK_UPDATE_CHECK` | `true` | Checks once a day for a newer release and tells the owner (see [Updating](#updating)) |
| `NUTREEK_SECRET_KEY` | *(none)* | 16+ characters (`openssl rand -hex 32`); seals the tokens of store plugins. Without it no store can be connected ([docs/store-plugins.md](docs/store-plugins.md)) |
| `NUTREEK_STORES_ALLOW_PRIVATE` | `false` | Lets a store plugin sit on a private address (a server at home) |
| `NUTREEK_TRUSTED_PROXIES` | *(not set)* | Reverse proxies whose `X-Forwarded-For` is believed for rate limiting: addresses or ranges, comma-separated (`none` for nobody). Not set, only the loopback address is believed, so list your reverse proxy if it runs in another container or machine. If Docker forwards the published port, the app sees the Docker network's gateway instead: list the address the log warning names |
| `NUTREEK_BASE_URL` | *(none)* | Public address of the instance, e.g. `https://nutreek.example.com`. Needed for provider sign-in, emails and passkeys ([Sign-in options](#sign-in-options)) |
| `NUTREEK_OIDC_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET`, `_NAME`, `_AUTO_CREATE` | *(none)* | "Sign in with…" through an OpenID Connect provider such as Authelia |
| `NUTREEK_SMTP_HOST`, `_PORT`, `_USER`, `_PASSWORD`, `_FROM`, `_TLS` | *(none)* | Your own SMTP server: turns on password recovery by email and the email code of the second step |

### OpenFoodFacts

All OpenFoodFacts text search is **local**. The sync downloads OFF's CSV export once (~0.8 GB compressed), keeps the Italian products (~250k) and indexes them with SQLite FTS5: searches take under 50 ms and never call the network. Then it applies, once a day, only the changes OFF publishes; it downloads the CSV again after more than ~13 days offline and every 30 days. Searches keep answering with the previous products while a download runs, and after a full download the database file gives the space it freed back to the disk, in short steps (`incremental_vacuum`). On first start the table is empty and the first sync runs in the background (about 10 minutes); searches stay empty until it finishes. Only a barcode lookup for a product not yet imported calls the live OFF API.

### Sign-in options

Email and password always work. Four more ways to protect or ease sign-in are off until you set them up; each is described, with every variable, in [docs/env-vars.md](docs/env-vars.md).

- **Provider sign-in (OpenID Connect).** Set `NUTREEK_BASE_URL` and `NUTREEK_OIDC_*`. Register a client at your provider (Authelia, Keycloak, Authentik) with the redirect address `<NUTREEK_BASE_URL>/auth/oidc/callback` and the scopes `openid profile email`. The login page then offers "Sign in with <name>". The first time, an existing account with the same email asks for its password once to link it.
- **Password recovery by email.** Nutreek sends no mail by itself: point it at an SMTP server you run or rent with `NUTREEK_SMTP_*` (and `NUTREEK_BASE_URL`, which the link is built on). "Forgot password?" then appears on the login page. Use port 587 with `starttls`, or 465 with `tls`.
- **Second step.** Each person can turn on an authenticator app (needs `NUTREEK_SECRET_KEY`) and an email code (needs SMTP), with ten recovery codes, from Settings → Security.
- **Passkeys.** With `NUTREEK_BASE_URL` set to an https address, people can add passkeys from Settings → Security and sign in with a fingerprint, a face or a security key. A passkey is a full sign-in: no password and no second step follow.

---

## Admin & Premium

### Owner

The first user with the email in `NUTREEK_OWNER_EMAIL` gets the admin panel (`/admin/panel`), where they can:
- manage feature flags (turn features on or off, mark them as premium);
- see and manage registered users;
- grant premium subscriptions.

```bash
export NUTREEK_OWNER_EMAIL=admin@example.com
```

### Premium gating

With `NUTREEK_PREMIUM_ENABLED=false` (the default), every feature is open to every user.

With `NUTREEK_PREMIUM_ENABLED=true`, features marked as premium need an active subscription. The owner always has full access. The premium features are:

| Feature key | Feature |
|-------------|-------------|
| `auto_plan` | Automatic week generation |
| `tdee_adaptive` | Adaptive TDEE with target suggestions |
| `coach_mode` | Coach panel, plan library, client assignment |
| `api_access` | REST API v1 with bearer tokens |

"Premium" badges in the interface mark the features outside the current plan; using one redirects to `/upgrade`.

```bash
export NUTREEK_OWNER_EMAIL=admin@example.com
export NUTREEK_PREMIUM_ENABLED=true
```

---

## REST API v1

Create a token in `/settings` → "Token API", then:

```bash
TOKEN="nutreek_your_token_here"
BASE="http://localhost:8080"

# Current user profile
curl -H "Authorization: Bearer $TOKEN" $BASE/api/v1/me

# Weekly plan (weeks start on Monday)
curl -H "Authorization: Bearer $TOKEN" "$BASE/api/v1/week?start=2026-06-09"

# Ingredient list (with search)
curl -H "Authorization: Bearer $TOKEN" "$BASE/api/v1/ingredients?q=pollo"

# Log water
curl -X POST -H "Authorization: Bearer $TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"date":"2026-06-12","amount_ml":500}' \
     $BASE/api/v1/water

# Log weight
curl -X POST -H "Authorization: Bearer $TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"date":"2026-06-12","kg":75.5}' \
     $BASE/api/v1/weight

# Log a workout
curl -X POST -H "Authorization: Bearer $TOKEN" \
     -H "Content-Type: application/json" \
     -d '{"date":"2026-06-12","activity_id":1,"duration_min":45,"kcal_burned":350}' \
     $BASE/api/v1/workout
```

With `NUTREEK_PREMIUM_ENABLED=true`, the `api_access` feature must be on and the user needs an active subscription to use the API.

---

## Public deploy (behind a reverse proxy)

A minimal example with [Caddy](https://caddyserver.com/):

```caddyfile
nutreek.example.com {
    reverse_proxy nutreek:8080
}
```

The container does **not** terminate TLS: always put a reverse proxy in front of it on a public deploy.

The barcode scanner and installing the app on a phone work **only over https** (or on `localhost`): browsers neither give a page on http the camera nor register its service worker, not even on a local network. On http the scanner buttons do not appear, and Settings → "App on your phone" explains why.

Rate limiting (login, sign-up, search, admin) uses the client's IP. `X-Forwarded-For` is read **only** when the connection comes from loopback or a private network (a proxy on the same host or in the Docker network), so a client connecting directly cannot pick its own IP with the header. The proxy must therefore add `X-Forwarded-For`: Caddy, Traefik and nginx (`proxy_add_x_forwarded_for`) do.

The final image is based on `gcr.io/distroless/static:nonroot` (~15 MB in all). No shell, no packages: the binary is pure Go (`CGO_ENABLED=0`). The container has a health check through the `nutreek -healthcheck` subcommand.

```bash
nutreek                # starts the server
nutreek -healthcheck   # GET /healthz, exit 0 if ok, 1 otherwise
```

---

## Backup

The database is a single SQLite file. With automatic backups:

```bash
export NUTREEK_BACKUP_ENABLED=true
export NUTREEK_BACKUP_KEEP=7
```

The first backup is written one interval after the start (24 hours by default), so before an update still copy the database by hand. In Docker, backups go to `/data/backups` on the data volume: do not set a relative `NUTREEK_BACKUP_DIR` there.

A manual hot backup:

```bash
sqlite3 ./data/nutreek.db ".backup ./data/nutreek.backup.db"
```

---

## Repository layout

```
cmd/nutreek/          entrypoint (main.go, -healthcheck subcommand)
internal/
  app/                router (chi), middleware, HTTP handlers, rate limiter
  auth/               password hashing (bcrypt), sessions
  config/             loads the NUTREEK_* environment variables
  db/
    migrations/       versioned goose SQL (embedded in the binary)
  domain/             plain domain structs
  macros/             macro calculations (pure, tested)
  off/                OpenFoodFacts client + local CSV/delta sync + reconciler
  planner/            greedy weekly plan generator
  profile/            profile logic (BMI, BMR, macro targets)
  recipeimport/       recipe import from a URL (schema.org/Recipe)
  service/            business logic orchestration (PlannerService, TDEEService)
  tdee/               adaptive TDEE (weight and intake trend)
  web/
    templates/        HTML with HTMX (embedded in the binary)
    static/           CSS and JS (embedded, generated)
web/tailwind/         tailwind.config.js + input.css (CSS sources)
scripts/              PowerShell helpers for Windows
data/                 SQLite database at runtime (gitignored)
```

Code, comments and commit messages are in English. The interface text lives in translation catalogs, one folder per language, in `internal/i18n/locales/`.

---

## License

Nutreek is licensed under the **GNU Affero General Public License v3.0** — see [LICENSE](LICENSE). If you run a modified version as a network service, the AGPL requires you to offer your modified source to its users.

---

## Support the project

Nutreek is open source and built by one person in their spare time. If it's useful to you, consider a donation — it genuinely helps and is much appreciated. ♥ The easiest way is
[**Buy Me a Coffee**](https://buymeacoffee.com/easly1989). If you prefer another, the
[donation page](https://easly1989.github.io/donate.html) lists them all:
[PayPal](https://paypal.me/carloruggiero),
[Stripe](https://buy.stripe.com/8x26oAeqA7h6dPk80hfbq00),
[Liberapay](https://liberapay.com/amon2126/donate) or
[GitHub Sponsors](https://github.com/sponsors/easly1989).
