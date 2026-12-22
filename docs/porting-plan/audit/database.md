# Nutreek database layer audit (for the rewrite and data migration)

Scope: `internal/db` (setup, 57 goose migrations, all repositories) plus SQL embedded elsewhere (`internal/off`, `internal/demo`, `internal/app/settings_handlers.go`, `cmd/nutreek/main.go`). HTTP/UI and domain logic are covered by other audits and only referenced here.

How this was produced: the 57 `.sql` migrations were read in order, and the UP sections were replayed into an in-memory SQLite to dump the final DDL (`PRAGMA table_info / foreign_key_list / index_list`). Repository code was read or grepped. Nothing was run against a real Nutreek database and the app was not run. Statements marked **(static)** are derived from DDL/code and were not executed. Statements marked **(unverified)** are guesses or unconfirmed.

Counts: **56 application tables** + 1 FTS5 virtual table (`off_products_fts`, with 4 auto-generated shadow tables) + `goose_db_version` (created by goose at runtime, not in migrations). 57 migrations (0001–0057). 3 optional runtime-created demo tables (not in migrations, section 2.3).

---

## 1. Driver and setup

Source: `internal/db/store.go`, `internal/db/backup.go`, `internal/config/config.go`, `cmd/nutreek/main.go`.

- **Driver**: `modernc.org/sqlite`, pure Go, no cgo (`_ "modernc.org/sqlite"`, `sql.Open("sqlite", dsn)`). Access is plain `database/sql`; there is no ORM and no code generator (sqlc etc.). All SQL is hand-written strings in the Go files.
- **DB path**: `NUTREEK_DB_PATH`, default `./data/nutreek.db`. The parent directory is created (0755) if missing. Single file, single process.
- **DSN** (`buildDSN`): `file:<path>?_pragma=busy_timeout(5000)&_pragma=journal_mode(WAL)&_pragma=foreign_keys(ON)&_pragma=synchronous(NORMAL)&_txlock=immediate`.
  - `foreign_keys=ON` is per connection in SQLite. Here it is applied to every pooled connection through the DSN `_pragma`. A rewrite must enable it on every connection too, or the ON DELETE CASCADE behaviour below does not happen.
  - `journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000` ms.
  - `_txlock=immediate`: every `BeginTx` issues `BEGIN IMMEDIATE`, so write transactions queue on busy_timeout instead of failing with SQLITE_BUSY (comment cites `TestConcurrentReadThenWriteTx`).
- **Connection pool**: no `SetMaxOpenConns/SetMaxIdleConns/SetConnMaxLifetime` in `store.go` (searched), so Go `database/sql` defaults apply: unlimited open connections, 2 idle. **(static)** I found no other pool configuration in the repo.
- **Migrations**: `github.com/pressly/goose/v3`, dialect `sqlite3`, SQL files embedded with `//go:embed migrations/*.sql`. `Store.Migrate` calls `goose.UpContext(ctx, db, "migrations")`. It is run at every startup (`cmd/nutreek/main.go`: `db.Open` → `store.Migrate`). UP only; there is no CLI for down. Tracking table: goose's default `goose_db_version` (version_id, is_applied, tstamp). Every file has a `-- +goose Down` section (some are no-ops or leave columns orphaned).
  - Each migration runs inside a goose transaction, except `0036_incremental_vacuum.sql`, which is `-- +goose NO TRANSACTION`.
  - Pitfall: `PRAGMA foreign_keys` is a no-op inside a transaction. `0008` and `0025` rebuild tables; `0025` documents this explicitly (header comment). `0008` contains `PRAGMA foreign_keys = OFF/ON` that is effectively a no-op in the goose tx.
- **Sessions**: `github.com/alexedwards/scs/sqlite3store` over the same `*sql.DB` (`sessions.Store = sqlite3store.New(store.DB)`); table `sessions` (migration 0002).
- **Backup**: `Store.BackupTo` runs `VACUUM INTO ?` into `nutreek-backup-YYYYMMDD-HHMMSS.db` (UTC name). `PruneBackups` keeps the newest N by lexicographic order. A scheduler (`runBackupScheduler` in `main.go`) is on a ticker. Config: `NUTREEK_BACKUP_ENABLED` (default false), `NUTREEK_BACKUP_DIR` (default `./data/backups`), `NUTREEK_BACKUP_INTERVAL` (default 24h), `NUTREEK_BACKUP_KEEP` (default 7). The first backup happens after one interval (ticker), not at startup. **There is no restore feature in code**: restore is manual file replacement. I searched for "restore" and found nothing relevant.
- **User-level export**: `GET` settings export in `internal/app/settings_handlers.go` (`nutreek-export-YYYYMMDD.json`) returns only profile (display name, weight, height, created_at), weight logs, water logs, workout logs and recipes. It is **not** a full export and is not an import format (no import handler found; **(unverified)** beyond a name search).
- **Incremental vacuum**: migration 0036 sets `auto_vacuum=INCREMENTAL` and runs a one-off `VACUUM` at startup. `internal/off/bootstrap.go` calls `PRAGMA incremental_vacuum(N)` in chunks after replacing the OFF table.
- **Secrets stored in the DB** are encrypted/sealed with `NUTREEK_SECRET_KEY` (AES-GCM per migration comments): `store_plugins.token_sealed`, `user_2fa.totp_secret`. VAPID keys are in `instance_settings` (per 0046 notes). Without the same key, a migrated DB loses these.

---

## 2. Final schema (after migration 0057)

Conventions: `NN` = NOT NULL. Types are SQLite declared types. "FK" shows `col → table(col) ON DELETE x` (ON UPDATE is NO ACTION everywhere; no FK declares ON UPDATE). Every table has an `INTEGER PRIMARY KEY` rowid alias unless noted. Only `water_logs`, `subscriptions`, `push_subscriptions`, `reminders` were created with `AUTOINCREMENT` (per migration notes); others reuse rowids after deletes.

### 2.1 Users, auth, access

**users** — PK id. email TEXT NN UNIQUE; password_hash TEXT NN (bcrypt, per the auth audit); display_name TEXT NN; created_at DATETIME NN DEFAULT CURRENT_TIMESTAMP; weight_kg REAL; height_cm REAL; birth_year INTEGER; sex TEXT; target_kcal/target_protein/target_carbs/target_fat REAL; bmi REAL; bmr REAL; activity_level TEXT; onboarding_completed_at TIMESTAMP; tour_dismissed_at TIMESTAMP; water_target_ml INTEGER NN DEFAULT 2000; role TEXT NN DEFAULT 'user' CHECK IN ('user','coach'); locale TEXT NN DEFAULT '' ; shopping_group TEXT NN DEFAULT 'none' CHECK IN ('none','category','custom'); keep_awake INTEGER NN DEFAULT 0 (0/1); show_meal_times INTEGER NN DEFAULT 0 (0/1); off_rank INTEGER NN DEFAULT 0; off_enabled INTEGER NN DEFAULT 1 (0/1); prices_notice_hidden INTEGER NN DEFAULT 0 (0/1); workouts_in_goal INTEGER NN DEFAULT 0 (0/1); show_recipe_photos INTEGER NN DEFAULT 1 (0/1). Unique autoindex on email (case-sensitive; no COLLATE NOCASE).
 - There is no `is_admin` column. `role` is only user|coach. How admins are identified is outside this scope (**unverified**: probably config/env; see the auth audit). `Users.ListAll` backs an "admin users page".
 - `bmi`, `bmr` are cached derived values written by `UpdateProfile` (they are computed by domain code, not by SQL).

**sessions** (scs sqlite3store) — PK token TEXT; data BLOB NN; expiry REAL NN; index `sessions_expiry_idx(expiry)`. No FK and no user_id column: the user id is inside the encoded `data` blob (scs default encoding is Go gob; **(unverified)** that no custom codec is set; search for `Codec` found none). Not portable and not worth migrating: users will need to log in again. `expiry` is a Julian day number (scs sqlite3store uses `julianday()`; **(unverified)**, from library knowledge, not re-read this session).

**api_tokens** — PK id; user_id NN → users CASCADE; name TEXT NN; token_hash TEXT NN UNIQUE; created_at DATETIME NN DEFAULT CURRENT_TIMESTAMP; last_used_at DATETIME. Index `idx_api_tokens_user(user_id)`. token_hash = SHA-256 hex of the plaintext token (`nutreek_` + 32 hex bytes, per 0026 notes). Plaintext is not stored.

**user_identities** (OIDC) — PK id; user_id NN → users CASCADE; issuer TEXT NN; subject TEXT NN; created_at DATETIME NN DEFAULT CURRENT_TIMESTAMP. UNIQUE(issuer, subject); UNIQUE(user_id, issuer).

**password_resets** — PK id; user_id INTEGER NN UNIQUE → users CASCADE; token_hash TEXT NN UNIQUE; expires_at INTEGER NN (unix seconds); created_at DATETIME NN DEFAULT CURRENT_TIMESTAMP. At most one row per user.

**user_2fa** — PK user_id → users CASCADE; totp_secret TEXT NN DEFAULT '' (sealed with NUTREEK_SECRET_KEY); totp_on INTEGER NN 0 (0/1); last_step INTEGER NN 0; email_on INTEGER NN 0 (0/1); email_code_salt/email_code_hash TEXT NN ''; email_code_expires INTEGER NN 0; email_code_sent INTEGER NN 0; failed INTEGER NN 0; locked_until INTEGER NN 0 (all unix seconds).

**recovery_codes** — PK id; user_id NN → users CASCADE; salt TEXT NN; hash TEXT NN; used_at INTEGER (unix s, NULL = unused). Index `idx_recovery_codes_user`.

**passkeys** — PK id; user_id NN → users CASCADE; user_handle BLOB NN; credential_id BLOB NN UNIQUE; name TEXT NN; credential TEXT NN (JSON serialised by the Go webauthn library); created_at INTEGER NN (unix s); sign_count INTEGER NN 0; last_used_at INTEGER. Index `idx_passkeys_user`.

**subscriptions** — PK id (AUTOINCREMENT); user_id NN UNIQUE → users CASCADE; plan TEXT NN DEFAULT 'premium' CHECK IN ('premium'); status TEXT NN DEFAULT 'active' CHECK IN ('active','revoked'); source TEXT NN DEFAULT 'manual' CHECK IN ('manual','license','payment'); license_key TEXT; started_at TIMESTAMP NN DEFAULT CURRENT_TIMESTAMP; expires_at TIMESTAMP (NULL = never); notes TEXT. `Grant` is an upsert on user_id. `Revoke` only sets status='revoked' (row kept).

**features** — PK key TEXT; name TEXT NN; description TEXT; is_premium INTEGER NN 0; enabled INTEGER NN 1; sort_order INTEGER NN 0. Seeded (0023): tdee_adaptive(premium), auto_plan(premium), coach_mode(premium), api_access(premium), micronutrients(free). Admin-editable at runtime (`Features.SetEnabled/SetPremium`), so the live values may differ from the seed and must be exported.

**instance_settings** — PK key TEXT; value TEXT NN. Free-form key/value (VAPID keys etc.; the key names live in other packages: **unverified** full list).

**coach_clients** — PK id; coach_id NN → users CASCADE; client_id NN UNIQUE → users CASCADE (a client has at most one coach); assigned_plan_id → nutritionist_plans SET NULL; assigned_at DATETIME NN DEFAULT CURRENT_TIMESTAMP; UNIQUE(coach_id, client_id); CHECK(coach_id <> client_id). Index `idx_coach_clients_coach`.

### 2.2 Catalogue: ingredients, categories, allergens, OFF

**ingredients** — PK id; source TEXT NN CHECK IN ('openfoodfacts','local'); off_barcode TEXT UNIQUE (NULLs allowed, so many local rows with NULL); name TEXT NN; brand TEXT; unit TEXT NN DEFAULT 'g' CHECK IN ('g','ml'); kcal_per_100, protein_per_100, carbs_per_100, fat_per_100 REAL NN; created_by INTEGER → users **(no ON DELETE action = NO ACTION)**; created_at DATETIME NN DEFAULT CURRENT_TIMESTAMP; last_verified_at DATETIME; superseded_by INTEGER → ingredients (NO ACTION); unit_weight_g REAL (grams per piece; NULL = pieces not supported); category_id INTEGER → ingredient_categories SET NULL (**legacy/orphaned**, see below); default_quantity REAL; fiber_per_100, sugars_per_100, saturated_fat_per_100, sodium_per_100 REAL (nullable); off_aligned INTEGER NN DEFAULT 0 CHECK IN (0,1). Indexes: idx_ingredients_name(name), idx_ingredients_superseded(superseded_by). Other tables reference ingredients with NO ACTION (see section 6).
 - **Semantics change**: `category_id` was the category per ingredient (0016). Migration 0028 moved the mapping to per-user `ingredient_user_categories` (data copied), and the column stayed, stale. Code reads categories through `ingredient_user_categories` (`categories.go`). Do not migrate `ingredients.category_id` as truth.
 - `created_by` is NULL for OFF-sourced rows (and for demo-purged ones, see 6).
 - sodium unit: the repo's Go comment is said to say grams (my 0022 note); **(unverified)**, confirm in `internal/domain` / `internal/macros` before converting.
 - Normal installs share the local ingredient catalogue across all users (`catalog_scope.go`: with no scope registered, `inCatalog` is `1`, i.e. everyone sees every `source='local'` ingredient). `created_by` is not a visibility filter except in the demo build. Confirm with the product owner that this is intended.

**ingredient_categories** — PK id; user_id NN → users CASCADE; name TEXT NN; sort_order INTEGER NN 0; UNIQUE(user_id, name).

**ingredient_user_categories** — PK(user_id, ingredient_id); user_id → users CASCADE; ingredient_id → ingredients CASCADE; category_id NN → ingredient_categories CASCADE. Index on category_id.

**allergen_tags** — PK id; name TEXT NN UNIQUE; code TEXT (UNIQUE index `idx_allergen_tags_code`). Seeded with 14 rows (Italian names, English codes; 0016 + 0029 backfill): glutine/gluten, lattosio/lactose, uova/eggs, frutta a guscio/tree_nuts, arachidi/peanuts, soia/soy, pesce/fish, crostacei/crustaceans, sedano/celery, senape/mustard, sesamo/sesame, molluschi/mollusks, lupino/lupin, anidride solforosa/sulfur_dioxide. i18n goes through `code`.

**ingredient_allergens** — PK(ingredient_id, allergen_id); ingredient_id → ingredients CASCADE; allergen_id → allergen_tags CASCADE.

**ingredient_store_products** — PK(user_id, ingredient_id); user_id → users CASCADE; ingredient_id → ingredients CASCADE; plugin_id NN → store_plugins CASCADE; product_id TEXT NN; product_name TEXT NN; size_qty REAL NN 0; size_unit TEXT NN ''; price_cents INTEGER (NULL = unknown); currency TEXT NN 'EUR'; available INTEGER NN 1 (no CHECK); checked_at DATETIME NN DEFAULT CURRENT_TIMESTAMP; UNIQUE(user_id, plugin_id, product_id).

**store_plugins** — PK id; user_id NN → users CASCADE; name TEXT NN; base_url TEXT NN; token_sealed TEXT NN (AES-GCM sealed with NUTREEK_SECRET_KEY); enabled INTEGER NN 1 (0/1); position INTEGER NN 0; created_at DATETIME NN DEFAULT CURRENT_TIMESTAMP. Indexes: idx_store_plugins_user(user_id, position); UNIQUE partial idx_store_plugins_builtin(user_id, base_url) WHERE base_url LIKE 'builtin://%'. Built-in plugins use `builtin://` URLs (`stores.go: BuiltinPrefix`).

**off_products** — OpenFoodFacts local mirror. PK barcode TEXT; product_name TEXT NN; brands TEXT NN ''; quantity TEXT NN ''; kcal_per_100, protein_per_100, carbs_per_100, fat_per_100 REAL NN 0; has_full_nutrients INTEGER NN 0; updated_at INTEGER NN (unix s); image_url TEXT NN ''; serving_g REAL. Index idx_off_products_full_nutrients(has_full_nutrients). Triggers `off_products_ai/ad/au` keep `off_products_fts` in sync (external-content FTS5 delete/insert pattern). The table is large (~250k Italian products per the 0011 comment) and is a derived cache refilled from the OFF dump, **not user data**. It should be re-imported by the new system, not migrated row-by-row.

**off_products_fts** — `CREATE VIRTUAL TABLE USING fts5(barcode UNINDEXED, product_name, brands, quantity, content='off_products', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2')`. Searched with `off_products_fts MATCH ?` in `internal/off/client.go` (query built by `buildFTSMatch`). Shadow tables `_config/_data/_docsize/_idx` are internal. Do not copy; rebuild with `INSERT INTO off_products_fts(off_products_fts) VALUES('rebuild')`.

**off_products_staging** — same columns as off_products (no triggers, no FTS), used to bulk-load a new dump and swap into off_products (`internal/off/bootstrap.go`, `dump.go`). Transient; should be empty at rest.

**off_sync_state** — singleton, PK id with CHECK(id = 1), seeded row id=1. last_synced_at, last_attempt_at INTEGER (unix s); last_error TEXT; products_count INTEGER NN 0; parser_version INTEGER NN 0; high_water INTEGER (newest OFF last_modified_t, unix s); last_bootstrap_at, last_delta_at INTEGER. (`dump_etag` was dropped in 0034.) Operational state, not user data.

### 2.3 Recipes and planning

**recipes** — PK id; user_id NN → users CASCADE; name TEXT NN; description TEXT; servings INTEGER NN 1 CHECK(servings > 0); is_public INTEGER NN 0 CHECK IN (0,1); created_at, updated_at DATETIME NN DEFAULT CURRENT_TIMESTAMP; is_draft INTEGER NN 0 (no CHECK). Indexes: idx_recipes_user(user_id); partial idx_recipes_public(is_public) WHERE is_public=1; **UNIQUE uniq_recipes_user_name(user_id, name COLLATE NOCASE)**; idx_recipes_is_draft. Drafts are hidden from lists and plans (per 0010 notes).

**recipe_ingredients** — PK id; recipe_id NN → recipes CASCADE; ingredient_id NN → ingredients (NO ACTION); quantity REAL NN CHECK(>0); sort_order INTEGER NN 0; quantity_unit TEXT NN 'g' CHECK IN ('g','ml','pz'). Indexes on recipe_id and ingredient_id. `quantity` is in `quantity_unit`; for 'pz' it is a count of pieces (weight = quantity × ingredients.unit_weight_g; formula in `recipes.go: gramsSQL`, not copied here).

**recipe_photos** — PK recipe_id → recipes CASCADE (one photo per recipe); photo BLOB NN (JPEG); thumb BLOB NN; etag TEXT NN; updated_at DATETIME NN DEFAULT CURRENT_TIMESTAMP. Index idx_recipe_photos_etag(recipe_id, etag). Binary data lives in the DB, which matters for export size.

**meal_templates** — PK id; user_id NN → users CASCADE; name TEXT NN; is_active INTEGER NN 0 CHECK IN (0,1); created_at DATETIME. "At most one active per user" is enforced in code (`SetActive` in a tx), not by a unique index.

**meal_template_slots** — PK id; template_id NN → meal_templates CASCADE; day_of_week INTEGER NN CHECK BETWEEN -1 AND 6 (-1 = every day); name TEXT NN; sort_order INTEGER NN 0. There is no index on template_id.

**weekly_plans** — PK id; user_id NN → users CASCADE; week_start DATE NN (stored as 'YYYY-MM-DD', always a Monday via `MondayOf`); template_id → meal_templates (NO ACTION); source_plan_id → nutritionist_plans SET NULL; UNIQUE(user_id, week_start).

**meals** — PK id; weekly_plan_id NN → weekly_plans CASCADE; day_of_week INTEGER NN CHECK BETWEEN 0 AND 6 (0 = Monday, matching `MondayOf` + `AddDate(day)`; **unverified** from the domain code); name TEXT NN (free text, e.g. 'Pranzo'); sort_order INTEGER NN 0; start_time TEXT, end_time TEXT ('HH:MM' wall clock, no timezone); is_reminder INTEGER NN 0 CHECK IN (0,1); note TEXT NN ''. Index idx_meals_plan_day(weekly_plan_id, day_of_week).

**meal_items** — PK id; meal_id NN → meals CASCADE; recipe_id → recipes **CASCADE** (rebuilt in 0008); ingredient_id → ingredients (NO ACTION); quantity REAL NN CHECK(>0); sort_order INTEGER NN 0; quantity_unit TEXT NN 'g' CHECK IN ('g','ml','pz'); owner_skip INTEGER NN 0 CHECK IN (0,1). CHECK((recipe_id IS NOT NULL) <> (ingredient_id IS NOT NULL)) (exactly one). Indexes: meal_id; (meal_id, sort_order); recipe_id; ingredient_id.

**meal_item_customizations** — PK id; meal_item_id NN → meal_items CASCADE; ingredient_id NN → ingredients (NO ACTION); quantity REAL NN CHECK(>0); sort_order; UNIQUE(meal_item_id, ingredient_id). If rows exist for a recipe-based meal_item they replace the recipe's ingredients for that item (per 0009 notes; computed in domain code).

**meal_cheat_items** — PK id; meal_id NN → meals CASCADE; recipe_id → recipes (NO ACTION); ingredient_id → ingredients (NO ACTION); quantity REAL NN CHECK(>0); sort_order; XOR check on recipe/ingredient. If a meal has ≥1 cheat item, they replace the meal's official items in the macro total (per 0004 notes). No quantity_unit column: cheat quantities are in grams (**inferred**; unverified).

**meal_time_defaults** — PK(user_id, name); user_id → users CASCADE; name TEXT NN (**COLLATE NOCASE** per 0045 notes); start_time TEXT NN; end_time TEXT.

**household_people** — non-login "people" in a user's household (not multi-user households): PK id; user_id NN → users CASCADE; name TEXT NN; target_kcal REAL NN CHECK(>0); sort_order INTEGER NN 0; created_at DATETIME. Index on user_id.

**household_item_quantities** — PK(person_id, meal_item_id); person_id → household_people CASCADE; meal_item_id → meal_items CASCADE; quantity REAL NN CHECK(>=0) (absolute, in the item's unit; 0 = not eaten). Index on meal_item_id.

**household_meal_skips** — PK(person_id, meal_id); both CASCADE. Index on meal_id.

**shopping_list_shares** — PK(shopping_list_id, ingredient_id, person_id); shopping_list_id → shopping_lists CASCADE; ingredient_id → ingredients CASCADE; person_id INTEGER NN (**0 = the owner, no FK**); quantity REAL NN. `Household.Delete` explicitly deletes these rows for the person (in a tx) because there is no FK.

**nutritionist_plans** — PK id; user_id NN → users CASCADE; name TEXT NN DEFAULT 'Piano Nutrizionista'; notes TEXT; is_active INTEGER NN 1 CHECK IN (0,1); created_at, updated_at DATETIME DEFAULT CURRENT_TIMESTAMP (nullable). Indexes: idx_nutritionist_plans_user; **UNIQUE partial uniq_nutritionist_plans_active(user_id) WHERE is_active=1**. (`name` default is Italian text and gets stored on rows.)

**nutritionist_meal_types** — PK id; plan_id NN → nutritionist_plans CASCADE; name TEXT NN; sort_order. Index plan_id.
**nutritionist_meal_variations** — PK id; meal_type_id NN → nutritionist_meal_types CASCADE; name TEXT (nullable); sort_order. Index meal_type_id.
**nutritionist_meal_items** — PK id; variation_id NN → nutritionist_meal_variations CASCADE; recipe_id → recipes **SET NULL**; ingredient_id → ingredients **SET NULL**; quantity REAL NN CHECK(>0); quantity_unit TEXT NN 'g' CHECK IN ('g','ml','pz'); sort_order; **CHECK((recipe_id IS NOT NULL) <> (ingredient_id IS NOT NULL))**. The SET NULL actions conflict with that CHECK (section 6). Indexes: variation_id, recipe_id, ingredient_id.

**shopping_lists** — PK id; user_id NN → users CASCADE; week_start DATE NN; week_count INTEGER NN 1 CHECK BETWEEN 1 AND 4; created_at; UNIQUE(user_id, week_start).
**shopping_list_items** — PK id; shopping_list_id NN → shopping_lists CASCADE; ingredient_id NN → ingredients (NO ACTION); total_quantity REAL NN CHECK(>0); checked INTEGER NN 0 (0/1); sort_order; ignored INTEGER NN 0 (0/1); UNIQUE(shopping_list_id, ingredient_id). These are **generated** from plans (`ShoppingLists.Generate`) plus user state (checked/ignored).
**shopping_user_items** — manual lines. PK id; shopping_list_id NN → shopping_lists CASCADE; description TEXT NN; quantity_text TEXT (legacy free text); checked INTEGER NN 0; sort_order; created_at DATETIME; quantity REAL; unit TEXT CHECK(NULL or in 'g','ml','pz'); ignored INTEGER NN 0.
**shopping_list_merges** — PK(shopping_list_id, from_ingredient_id); to_ingredient_id NN; all three FKs CASCADE.
**shopping_list_order** — PK(shopping_list_id, row_key); row_key TEXT ('i<ingredientId>' or 'u<userItemId>'); position INTEGER NN; list FK CASCADE. The key encodes row ids, so ids must be preserved or keys remapped.
**shopping_similar_dismissed** — PK(shopping_list_id, key_a, key_b); keys use the same 'i<id>'/'u<id>' format (`PairKey` in `shopping_merge.go` normalises the pair order); list FK CASCADE.

### 2.4 Tracking and notifications

**weight_logs** — PK id; user_id NN → users CASCADE; measured_at DATE NN ('YYYY-MM-DD'); weight_kg REAL NN CHECK(>0 AND <500); note TEXT; created_at DATETIME DEFAULT CURRENT_TIMESTAMP (nullable); UNIQUE(user_id, measured_at); index (user_id, measured_at DESC). One row per user per day.
**water_logs** — PK id (AUTOINCREMENT); user_id NN → users CASCADE; logged_at TEXT NN ('YYYY-MM-DD', a date, not a time); amount_ml INTEGER NN CHECK(>0); created_at TIMESTAMP NN. Index (user_id, logged_at). Every tap is a new row; daily total = SUM.
**workout_activities** — PK id; name TEXT NN; kcal_per_hour REAL NN CHECK(>0); sort_order; code TEXT; user_id → users CASCADE (**NULL = built-in**). UNIQUE idx on code (multiple NULLs allowed); UNIQUE idx on (COALESCE(user_id,0), name); idx on user_id. Seeded 11 built-ins (0015, Italian names; codes from 0029): Palestra 300/gym, Beach Volley 300/beach_volleyball, Pallavolo 250/volleyball, Tennis 350/tennis, Calcio 350/soccer, Nuoto 380/swimming, Corsa 480/running, Ciclismo 330/cycling, Camminata veloce 230/brisk_walking, Yoga / Stretching 160/yoga_stretching, Altro 220/other (kcal per hour).
**workout_logs** — PK id; user_id NN → users CASCADE; activity_id NN → workout_activities (NO ACTION); logged_at DATE NN; duration_minutes INTEGER NN CHECK(>0 AND <=720); kcal_burned REAL NN (**computed at insert** = kcal_per_hour × minutes / 60 per `kcalFor` — snapshot, not recomputed; **unverified formula**); note TEXT; created_at DATETIME; at_time TEXT CHECK(NULL or GLOB '[0-2][0-9]:[0-5][0-9]'). Index (user_id, logged_at DESC).
**push_subscriptions** — PK id (AUTOINCREMENT); user_id NN → users CASCADE; endpoint TEXT NN UNIQUE; p256dh, auth TEXT NN; user_agent TEXT NN ''; created_at TIMESTAMP. Web-push endpoints are browser/device specific and should be dropped, with users re-subscribing.
**reminders** — PK id (AUTOINCREMENT); user_id NN → users CASCADE; kind TEXT NN CHECK IN ('water','gym','meals','custom'); title TEXT NN ''; enabled INTEGER NN 0; start_time TEXT NN '08:00'; end_time TEXT NN '20:00'; every_min INTEGER NN 120; days INTEGER NN 127 (bitmask: bit0=Monday … bit6=Sunday, `OnDay`); lead_min INTEGER NN 0; skip_done INTEGER NN 1. UNIQUE partial idx_reminders_builtin(user_id, kind) WHERE kind <> 'custom'.
**notification_settings** — PK user_id → users CASCADE; quiet_on INTEGER NN 1; quiet_from TEXT NN '22:00'; quiet_to TEXT NN '07:00'; time_zone TEXT NN '' (IANA name; '' = unknown).
**notification_meal_mutes** — PK(user_id, name); name **COLLATE NOCASE** per 0046 notes.
**notification_log** — PK(user_id, key); key TEXT (dedupe key); sent_at TIMESTAMP NN DEFAULT CURRENT_TIMESTAMP. Pruned (rows older than 2 days deleted by `ForgetOldSent`, `datetime('now','-2 days')`). Ephemeral; do not migrate.

### 2.5 Optional demo tables (created at runtime, not by goose)

`internal/demo/demo.go` runs `CREATE TABLE IF NOT EXISTS` only in the **demo build** (`cmd/nutreek/demo_on.go`): `demo_meta(key TEXT PK, value TEXT NN)`, `demo_groups(id PK, lang TEXT NN, created_at, last_seen_at DATETIME NN DEFAULT CURRENT_TIMESTAMP)`, `demo_members(user_id INTEGER PK → users ON DELETE CASCADE, group_id NN → demo_groups ON DELETE CASCADE)`. A production DB would not have them. Check the live DB for them before migrating. Demo accounts use `@demo.invalid` emails and should not be migrated.

### 2.6 Triggers and views

Only three triggers (`off_products_ai/ad/au`, FTS sync). No views. No other triggers. No generated columns.

### 2.7 Index gaps noticed (static, not profiled)

- `meal_template_slots(template_id)`: no index (only used with small per-template data; low impact).
- `weekly_plans.template_id`, `weekly_plans.source_plan_id`, `meals` by `weekly_plan_id` alone (covered by the composite): the FK parent checks on delete of meal_templates / nutritionist_plans scan weekly_plans without an index. Minor.
- `ingredients.created_by`: no index; `CountLocalBy`, `LocalsToReconcile` and demo queries filter on it, and every user delete must check it (FK parent check scans ingredients).
- `ingredients` search uses `lower(name) LIKE '%token%' ESCAPE '\'` (ingredients.go ~L288), which cannot use `idx_ingredients_name`. Full scan of ingredients per search. Fine at small scale. OFF search uses FTS5 instead.
- `shopping_list_items`, `shopping_user_items`: parent-list lookups are covered by the UNIQUE autoindex for list_items but **not** for shopping_user_items (no index on shopping_list_id).
- `shopping_list_shares`, `shopping_list_merges`, `shopping_list_order`: lead columns of the PK cover list-id lookups.
- `recovery_codes`, `api_tokens`, etc. are indexed by user_id.

---

## 3. Migration history (all in `internal/db/migrations/`, goose, all with Down sections)

| # | File | What it does / data effects |
|---|------|---------|
| 0001 | init | users, ingredients, recipes, recipe_ingredients, meal_templates, meal_template_slots, weekly_plans, meals, meal_items (+ indexes). No seed. |
| 0002 | sessions | sessions(token, data BLOB, expiry REAL) for scs. |
| 0003 | meal_items_sort_order | ADD meal_items.sort_order; **UPDATE sort_order = id WHERE sort_order = 0** (backfill); index (meal_id, sort_order). |
| 0004 | meal_cheat_items | new table. |
| 0005 | shopping_lists | shopping_lists, shopping_list_items, shopping_user_items. |
| 0006 | user_profile | users: weight_kg, height_cm, birth_year, sex, target_*, bmi, bmr (all nullable). |
| 0007 | user_activity | users.activity_level. |
| 0008 | recipe_constraints | **Data fix**: renames duplicate recipe names per user (case-insensitive) with " (n)" suffix (window function, order created_at,id) then creates UNIQUE(user_id, name NOCASE). **Rebuilds meal_items** (copy/drop/rename) so recipe_id FK becomes ON DELETE CASCADE; recreates its indexes. Uses PRAGMA foreign_keys OFF/ON (no-op in tx). |
| 0009 | meal_item_customizations | new table. |
| 0010 | recipes_draft | recipes.is_draft + index. |
| 0011 | off_products | off_products, off_products_fts (FTS5, 3 cols), triggers, off_sync_state (seeded row id=1). |
| 0012 | off_image_url | off_products.image_url. |
| 0013 | ingredient_unit_weight | ingredients.unit_weight_g; meal_items.quantity_unit ('g','ml','pz'). |
| 0014 | weight_logs | new table. |
| 0015 | workout_logs | workout_activities (**seeded 11 rows**) + workout_logs. |
| 0016 | ingredient_categories | ingredient_categories, allergen_tags (**seeded 14 rows**), ingredient_allergens; ingredients.category_id. |
| 0017 | nutritionist_plan | nutritionist_plans (user_id UNIQUE at this point), meal_types, variations, items. |
| 0018 | ingredient_default_qty | ingredients.default_quantity. (Down is a no-op `SELECT 1`.) |
| 0019 | onboarding | users.onboarding_completed_at. |
| 0020 | tour_dismissed | users.tour_dismissed_at. |
| 0021 | water_logs | users.water_target_ml (default 2000); water_logs. |
| 0022 | micronutrients | ingredients.fiber/sugars/saturated_fat/sodium _per_100 (nullable). |
| 0023 | features | features (**seeded 5 rows**). |
| 0024 | subscriptions | new table. |
| 0025 | coach_mode | **Rebuilds the 4 nutritionist tables** (copy/drop/rename; ids preserved): plan user_id no longer UNIQUE, adds is_active (existing rows = 1) and the unique partial index. users.role; coach_clients; weekly_plans.source_plan_id. |
| 0026 | api_tokens | new table. |
| 0027 | off_serving | off_products.serving_g. |
| 0028 | ingredient_user_categories | new table; **data copy** `INSERT OR IGNORE` from ingredients.category_id joined to ingredient_categories.user_id. **Meaning change**: category is per user. Old column left in place. |
| 0029 | reference_codes | allergen_tags.code and workout_activities.code, **backfilled by name map**, unique indexes. |
| 0030 | user_locale | users.locale default ''; **UPDATE users SET locale = 'it'** for all pre-existing users. |
| 0031 | instance_settings | new table. |
| 0032 | off_parser_version | off_sync_state.parser_version. |
| 0033 | recipe_photos | new table (BLOBs). |
| 0034 | off_csv_deltas | off_sync_state: add high_water, last_bootstrap_at, last_delta_at; **DROP COLUMN dump_etag** (destructive); create off_products_staging. |
| 0035 | recipe_item_unit | recipe_ingredients.quantity_unit (existing rows 'g'). |
| 0036 | incremental_vacuum | **NO TRANSACTION**; `PRAGMA auto_vacuum=INCREMENTAL` + one-off full `VACUUM` at startup (slow on a big DB; needs ~2x disk). |
| 0037 | shopping_user_item_quantity | shopping_user_items.quantity, unit. |
| 0038 | shopping_grouping | users.shopping_group ('none','category'). |
| 0039 | shopping_custom_order | **Rebuilds users.shopping_group** by add-new/copy/drop/rename to allow 'custom'; creates shopping_list_order. |
| 0040 | shopping_ignored | ignored on shopping_list_items and shopping_user_items. |
| 0041 | shopping_similar | shopping_list_merges, shopping_similar_dismissed. |
| 0042 | off_fts_quantity | **Drops and recreates FTS and triggers** with a 4th column `quantity`, then FTS 'rebuild' (reads every off_products row; slow). |
| 0043 | off_aligned | ingredients.off_aligned; **backfill =1** for OFF ingredients whose 4 macros are within 0.01 of the off_products row with the same barcode. |
| 0044 | keep_awake | users.keep_awake. |
| 0045 | meal_times | meals.start_time/end_time/is_reminder/note; meal_time_defaults; users.show_meal_times. |
| 0046 | notifications | push_subscriptions, reminders, notification_meal_mutes, notification_settings, notification_log. |
| 0047 | household | household_people, household_item_quantities, household_meal_skips, shopping_list_shares. |
| 0048 | store_plugins | store_plugins, ingredient_store_products; users.off_rank, off_enabled. |
| 0049 | prices_notice | users.prices_notice_hidden; unique partial index on builtin store plugins. |
| 0050 | workout_custom | **Rebuilds workout_activities and workout_logs** (copy ids): name no longer UNIQUE, adds user_id (NULL = built-in), at_time on logs; new unique indexes; users.workouts_in_goal. Down deletes custom activities and their logs. |
| 0051 | recipe_photos_setting | users.show_recipe_photos (default 1). |
| 0052 | user_identities | new table (OIDC). |
| 0053 | password_resets | new table. |
| 0054 | two_factor | user_2fa, recovery_codes. |
| 0055 | passkeys | new table. |
| 0056 | meal_item_owner_skip | meal_items.owner_skip. |
| 0057 | perf_indexes | 9 `CREATE INDEX IF NOT EXISTS` (off_products has_full_nutrients; meal_items recipe/ingredient; recipe_ingredients ingredient; meal_cheat_items recipe/ingredient; nutritionist items recipe/ingredient; recipe_photos(recipe_id, etag)). |

Note: the migration names in the table come from the file listing; descriptions for 0001–0049 come from my reading notes taken while replaying each file, and the final DDL was checked against the replayed schema. Places where the files declare columns that the code no longer uses: `ingredients.category_id`, `shopping_user_items.quantity_text` (**unverified** whether still written).

---

## 4. Data semantics

- **Quantities and units**: macros are per 100 g or per 100 ml (`*_per_100`), selected by `ingredients.unit` ('g' or 'ml'). Meal/recipe/shopping quantities are in `quantity_unit` ('g','ml','pz'), where 'pz' is pieces and requires `ingredients.unit_weight_g`. Calories are **kcal** only (no kJ column anywhere). `sodium_per_100` unit is unverified (likely grams). `target_kcal` etc. are per day. `water_*` is millilitres. `weight_kg` kg; `height_cm` cm. `kcal_per_hour` for workouts. `price_cents` is an integer in the plugin currency (`currency` default 'EUR').
- **Boolean flags** are INTEGER 0/1, mostly with CHECK constraints. Exceptions without CHECK: `recipes.is_draft`, `ingredient_store_products.available`.
- **Enums as strings** (with CHECK): ingredients.source (openfoodfacts|local), ingredients/unit (g|ml), quantity_unit (g|ml|pz), users.role (user|coach), users.shopping_group (none|category|custom), subscriptions plan/status/source, reminders.kind (water|gym|meals|custom). **Without CHECK**: users.sex, users.activity_level (values defined in `internal/profile`; not audited here), notification_settings.time_zone, `features.key`, `instance_settings.key`.
- **Bitmask**: reminders.days (bit0=Mon … bit6=Sun, 127 = all days).
- **Day indexes**: meals.day_of_week 0–6 (week starts Monday), meal_template_slots.day_of_week −1..6 (−1 = every day).
- **Dates and timestamps (mixed, important)**:
  - Calendar dates are TEXT 'YYYY-MM-DD' written with Go `time.Format("2006-01-02")` (weekly_plans.week_start, shopping_lists.week_start, weight_logs.measured_at, workout_logs.logged_at, water_logs.logged_at). The date is that of whatever location the `time.Time` carried when formatted; the DB has no timezone. Callers (HTTP layer) decide; in tests they use UTC. Declared type DATE on some columns: modernc may hand them back as time.Time or string, hence `parseWeightDate` in `weight.go`.
  - `created_at`/`updated_at`/etc. declared DATETIME/TIMESTAMP with `DEFAULT CURRENT_TIMESTAMP` are SQLite text `'YYYY-MM-DD HH:MM:SS'` in **UTC**. Go code that writes a `time.Time` directly (e.g. `subscriptions.expires_at`, `started_at` via `*time.Time` bound parameter) stores the modernc default time-text format; **(unverified)** exact layout (likely RFC3339-like with offset). Mixed formats in the same column are possible: `Grant` writes `expires_at` from Go but `started_at = CURRENT_TIMESTAMP`. A migration reader must tolerate both.
  - Unix epoch **integer seconds**: off_products(.staging).updated_at, off_sync_state.*, password_resets.expires_at, user_2fa.* (expires/sent/locked_until/last_step), recovery_codes.used_at, passkeys.created_at/last_used_at. `user_2fa.last_step` is a TOTP time-step counter (unix/30), not a time.
  - `sessions.expiry` REAL (Julian day, scs).
  - Wall-clock times 'HH:MM' TEXT without timezone: meals.start_time/end_time, meal_time_defaults, reminders.start_time/end_time, notification_settings.quiet_from/to, workout_logs.at_time. The user's zone is in notification_settings.time_zone (IANA), only for notifications.
  - `ingredients.last_verified_at` compared with `since.UTC().Format("2006-01-02 15:04:05")` (`LocalsToReconcile`, ingredients.go ~L414), i.e. it is treated as UTC text.
- **Soft deletes**: none (no `deleted_at`). Exceptions that look like soft state: `subscriptions.status='revoked'` (row retained), `ingredients.superseded_by` (a local ingredient superseded by an OFF one; rows are retained and filtered out of "active" lists, `ListActive`, `SearchActive`, `MarkSuperseded`), `recipes.is_draft`, `shopping_*.ignored`.
- **JSON columns**: only `passkeys.credential` (TEXT, JSON of webauthn credential from the Go library; library-specific shape). No other JSON.
- **Binary/encrypted**: recipe_photos.photo/thumb BLOB (JPEG); passkeys.user_handle/credential_id BLOB; sessions.data BLOB (Go gob; non-portable); `token_sealed`, `totp_secret` sealed with NUTREEK_SECRET_KEY.
- **Hashed secrets**: users.password_hash (bcrypt, per the auth code; not re-verified here); api_tokens.token_hash, password_resets.token_hash (SHA-256 hex or similar, hash only); recovery_codes salt+hash; user_2fa.email_code_salt/hash.
- **Per-user scoping**: `user_id` directly on: users-owned tables (recipes, weekly_plans, meal_templates, shopping_lists, weight_logs, water_logs, workout_logs, household_people, store_plugins, ingredient_store_products, ingredient_categories, ingredient_user_categories, push_subscriptions, reminders, notification_*, meal_time_defaults, nutritionist_plans, api_tokens, passkeys, password_resets, user_2fa, recovery_codes, user_identities, subscriptions). Child tables are scoped indirectly via parent (meals → weekly_plans.user_id, meal_items → meals, shopping_list_* → shopping_lists, nutritionist_* → plan, household_item_quantities → household_people, etc.); repositories check ownership with JOINs (e.g. `assertPlanOwner`, `ownsItem`). **Shared (not per-user) data**: ingredients (all users see all local ingredients on normal installs; only `created_by` records the author), allergen_tags, workout_activities with user_id NULL, features, instance_settings, off_*. Recipes can be shared through `is_public` (`ListVisible`, `GetWithItems(viewerID)`), so cross-user references exist: another user's meal_items can point to a public recipe you own.
- **Seed/reference data**: inserted by migrations — workout_activities (11), allergen_tags (14), features (5), off_sync_state (1). Names are Italian and `code` is the stable key for i18n. `features` and `workout_activities` can be edited at runtime, so treat the live rows, not the seeds, as the source of truth.
- **Natural keys used in code**: week_start per user; (user_id, name) for recipes (case-insensitive); barcode for OFF; shopping `row_key`s encode surrogate ids ('i12', 'u7').

---

## 5. Query catalogue

All repositories take `*sql.DB` (via `db.NewXxx`) and use `ExecContext/QueryContext/QueryRowContext`; there is no query builder. Every user-facing method takes `userID`/`viewerID` and scopes by it. Transactions (`BeginTx`, which is `BEGIN IMMEDIATE`) are used only where multiple writes need atomicity (marked **tx**). I list the repo functions per file (file in `internal/db/` unless stated). "R" = read, "W" = write.

- **users.go** — Create (W, unique email → `isUniqueViolation`), GetByEmail/GetByID/ListAll/Count (R), UpdateProfile, UpdateRole, UpdatePassword, SetLocale, SetKeepAwake, SetShowMealTimes, SetWorkoutsInGoal, SetShowRecipePhotos, SetShoppingGrouping, CompleteOnboarding/ResetOnboarding/DismissTour/ResetTour (W), ShoppingGrouping (R), **Delete** (`DELETE FROM users WHERE id=?`, see 6). Hot path: GetByID per request (auth middleware; **unverified** in the HTTP audit) — PK lookup, fine.
- **identities.go** — UserID, Link, UnlinkAll; **CreateAccount (tx: users + user_identities)**.
- **api_tokens.go** — Create, List, Revoke, RevokeAll, Authenticate (SELECT by token_hash then UPDATE last_used_at; a write on every API call).
- **two_factor.go, passkeys.go, password_resets.go** — straightforward by-user CRUD. `password_resets.Create` is a **tx** (rate-limit select + delete old + insert); `Consume` is `DELETE … WHERE token_hash=? AND expires_at>? RETURNING user_id` (needs SQLite ≥ 3.35, available in modernc). `two_factor.Reserve/UseStep/UseEmailCode/UseRecoveryCode` are single-statement compare-and-set updates used for replay/lockout protection, so a port must keep them atomic. `ReplaceRecoveryCodes` is a **tx**. `Passkeys.Add` is a **tx**; `Touch` has a sign_count monotonicity check.
- **subscriptions.go** — GetByUser, IsActive, Grant (upsert), Revoke, MapByUser (full scan, admin page), CountActive. `IsActive` logic (expiry evaluation) is in Go, not SQL (`CountActive` ignores expiry).
- **features.go, instance_settings.go** — List/SetEnabled/SetPremium; Get/Set (upsert on key).
- **coach.go** — AddClient, RemoveClient, ListClients (JOIN users + nutritionist_plans, with a correlated check), AssignPlan, UnassignPlan, GetAssignment.
- **ingredients.go (+ ingredient_move.go, ingredient_normalize.go, catalog_scope.go, replace.go)** — CreateLocal, CreateOFF, Update (**tx**), GetByID/GetVisible/VisibleTo/GetByBarcode, CountLocalBy, SetLocalBarcode, MarkSuperseded, TouchVerified, LocalsToReconcile (oldest-verified-first, `ORDER BY last_verified_at IS NOT NULL, last_verified_at, id LIMIT ?`), CatalogBarcodes, ListActive (offset/limit, `ORDER BY name COLLATE NOCASE`), ListAllActive, **SearchActive** (hot: ingredient picker; LIKE-based, ranks by exact-name match then by the viewer's own usage counts in meal_items/recipe_ingredients, joined with recent use; `LIMIT ?`), HiddenBarcodes (demo only). `MoveUses` (**tx**) re-points uses of one ingredient to another across meal_items, recipe_ingredients, etc.
- **categories.go** — Category CRUD per user, allergen lists, `SetIngredientAllergens` (**tx** delete+insert), `CategoriesForIngredients`/`AllergensForIngredients` (batch `IN (…)` lookups, so these avoid N+1).
- **recipes.go (+ recipe_photos.go)** — Create, Update (name-unique error mapped to `ErrRecipeNameTaken`), Delete, BulkDelete (`IN (…)`), GetWithItems, ListVisible (own + public of others), AddItem/UpdateItem/RemoveItem (each calls `touch` to bump `updated_at`; AddItem/RemoveItem may promote drafts), PerServingByRecipe (aggregate over recipe_ingredients × ingredients with a `gramsSQL` expression, for the whole library: hot on the recipes page), UsagesByRecipe, CountMealUsages(+Multi), NameExists, IdenticalContentRecipe (loads items to compare in Go via `contentSignature`), **Duplicate (tx)**, PromoteDraft, Photo/PhotoETag/PhotoETagsByRecipe/SetPhoto/DeletePhoto (upsert `ON CONFLICT (recipe_id)`).
- **weekly_plans.go (+ cheats.go, move.go, meal_times.go, notifications_reads.go, meal_item_customizations.go, replace.go)** — GetOrCreateForWeek (insert-if-missing), **LoadFull** (the hottest read: the plan page loads meals, meal_items, cheats, customizations, ingredients, recipes and recipe_ingredients in several set-based queries — I did not see per-row queries here, but did not read the 1,200-line file line by line; **unverified** N+1 status), ApplyTemplate (**tx**), CopyFrom (**tx**, copies meals, items, customizations, household quantities/skips), ClearMeals, AddMeal/AddMealAt/AddReminder, RemoveMeal, AddItem/RemoveItem/UpdateItem/SetOwnerSkip, CreateMeals (**tx**, auto-generated plans), reorder functions (`runReorderTx`: **tx** that validates the id set with `sameInt64Set` and then updates `sort_order` one row at a time), MoveItem/MoveItemToDay (**tx**), SetSourcePlan, MealInfo, MealSlotsOn (notifications scheduler), MealCountForWeek, HasMeals. `MondayOf` normalises dates before every week lookup (weekly_plans.go L118).
- **meal_templates.go** — CRUD, SetActive (**tx**), slots add/remove/reorder.
- **nutritionist.go** — plan/meal-type/variation/item CRUD, SetActivePlan (**tx**), DuplicateVariation (**tx**), loadFull (nested loads), SearchSuggestedIngredients.
- **shopping.go (+ shopping_manual.go, shopping_merge.go, shopping_precheck.go, shopping_undo.go)** — GetOrCreateList, **Generate (tx**: deletes and re-inserts shopping_list_items and shares from the plan, preserving user state), LoadFull, toggles (checked/ignored) for generated and manual items, AddUserItem/AddManualItem/UpdateItem/UpdateUserItem/RemoveUserItem, SaveOrder (**tx**), MergeRows/UndoMerge (**tx**, multi-table), DismissSimilar, IngredientUsage, ApplyPrecheck (**tx**), manual-item suggestions/past lists.
- **household.go** — List/Add/Update/Delete (**tx**, also removes shares rows), Week (load all household data for a plan), SetQuantity (upsert `ON CONFLICT (person_id, meal_item_id)`), ClearQuantity, SetSkip.
- **weight.go, water.go, workout.go** — logs CRUD. `LogWeight` is an upsert-by-date (UNIQUE user+date). `ForDateRange` queries use `(user_id, logged_at)` indexes. Workout: ListActivitiesFor (built-ins + the user's own), CreateActivity, Create/Update/Delete/Copy logs, sums for week/day (`kcal_burned`).
- **stores.go** — plugin CRUD (Add is **tx**, Delete is **tx**, Reorder is **tx**), links (upsert `ON CONFLICT (user_id, ingredient_id)`), SetStatus.
- **notifications.go** — reminders, settings (upserts), push subs (upsert on endpoint), MarkSent (insert-or-ignore style dedupe returning "first"), ForgetOldSent (cleanup). `Enabled` joins reminders to push_subscriptions and is called by a background scheduler (periodic scan over all users; **unverified** frequency, in `internal/notify`).
- **meal_times.go** — defaults upsert `ON CONFLICT (user_id, name)`.
- **backup.go / store.go** — see section 1.
- **internal/off/** (outside `internal/db`) — `client.go`: FTS5 `MATCH` search joined to `off_products` with `has_full_nutrients = 1`; `bootstrap.go`/`dump.go`: bulk load into `off_products_staging` then swap to `off_products` in a **tx**, `INSERT … ON CONFLICT(barcode) DO UPDATE` upserts for deltas, chunked `PRAGMA incremental_vacuum`; reconcile loop uses `Ingredients.LocalsToReconcile`.
- **internal/demo/** — demo-only schema + `purge.go` (tx: sets `ingredients.created_by = NULL` for demo users' ingredients, deletes users, deletes orphan ingredients, `DELETE FROM sessions`).
- **internal/app/settings_handlers.go** — export JSON (reads weight, water, workout, recipes) and `handleDeleteAccount` (password check then `Users.Delete` then `Sessions.Destroy`).

Likely hot paths: plan page (`LoadFull` and household/week data), ingredient search, shopping list Generate/LoadFull, recipes list with `PerServingByRecipe`, per-request session + user load, API token auth (write per request), notifications scheduler.

Patterns worth a port review:
- Ownership is enforced in SQL (`WHERE … AND user_id = ?` or JOIN to the owner table), with a follow-up "SELECT owner" to distinguish 404 vs 403 (`notFoundOrForbidden`). A rewrite must replicate both the checks and the error semantics (the 403/404 split).
- Many read-modify-write sequences are separate statements without a transaction (e.g. `touch` after item changes, `LogWeight` upsert logic, `assertOwner` then update). Under SQLite single-writer this is mostly safe, but a port to another DB engine would need transactions or atomic statements.
- Reorder functions issue one UPDATE per id (N statements in one tx).
- Dynamic SQL: `IN (` + placeholders `)` built from slices (SQLite default variable limit 32766 in modernc/SQLite ≥3.32; large lists are not chunked; **unverified**).
- Uses SQLite-specific syntax: `ON CONFLICT … DO UPDATE` (upsert), `RETURNING`, `COLLATE NOCASE`, partial indexes, `VACUUM INTO`, FTS5, `datetime('now', …)`, `date()`, `GLOB`, `total()`, `COALESCE(user_id, 0)` in an expression index, `INSERT OR IGNORE`, window functions (migration 0008 only). Porting to another engine means rewriting all of these.

---

## 6. Deletion and cascade behaviour

Facts are from the final DDL (`PRAGMA foreign_key_list`) with `foreign_keys=ON`. **(static)**: I could not run the app, and my in-memory probe results were not preserved, so nothing below was confirmed by executing deletes against a real data set. The cascade rules themselves come straight from the DDL.

**Delete a user** (`DELETE FROM users WHERE id = ?`, from `handleDeleteAccount` after password check; also `demo/purge.go`):
- CASCADE to: api_tokens, passkeys, password_resets, user_2fa, recovery_codes, user_identities, subscriptions, store_plugins, ingredient_store_products, ingredient_categories, ingredient_user_categories, recipes (→ recipe_ingredients, recipe_photos, meal_items referencing it [from *any* user], and children), weekly_plans (→ meals → meal_items, meal_cheat_items, household_meal_skips; → meal_item_customizations, household_item_quantities), meal_templates (→ slots), shopping_lists (→ items, user_items, merges, order, similar_dismissed, shares), household_people (→ quantities, skips), weight_logs, water_logs, workout_logs, workout_activities (custom only), meal_time_defaults, notification_settings/mutes/log, reminders, push_subscriptions, nutritionist_plans (→ types → variations → items), coach_clients (both as coach and as client).
- **Not covered by FK**: `sessions` (no user_id; other devices' sessions stay until expiry; the handler destroys only the current one); `shopping_list_shares.person_id` (0 = owner, no FK).
- **Blocking**: `ingredients.created_by → users` has **no ON DELETE action**, so with `foreign_keys=ON` deleting a user who has authored any ingredient (`source='local'` rows created by the user) fails with a FOREIGN KEY constraint error; `Users.Delete` and `handleDeleteAccount` do not null/reassign them first (checked: only `internal/demo/purge.go` does `UPDATE ingredients SET created_by = NULL`). Result: `serverError` 500 for such users. **(static, high-confidence from DDL and code; not executed)**. This is a latent bug and should be resolved in the new design (decide: null out, reassign to a system user, or keep them as shared catalogue).
- Other possible blockers (NO ACTION parents): another user's `meal_cheat_items.recipe_id` pointing at the deleted user's public recipe; a `nutritionist_meal_items` row of another user (SET NULL conflicts with CHECK, below).
- Note: the "delete account" success path destroys the current session and redirects to `/`.

**Delete a recipe** (`Recipes.Delete`/`BulkDelete`): cascades to recipe_ingredients, recipe_photos, and **meal_items in every user's plans that reference it** (so a public recipe used by others silently disappears from their plans; the UI checks `CountMealUsages` first — **unverified**, HTTP layer). Blocked (NO ACTION) if a `meal_cheat_items.recipe_id` references it. `nutritionist_meal_items.recipe_id` is SET NULL, but the table's CHECK requires exactly one of recipe_id/ingredient_id, so the implicit UPDATE to NULL violates the CHECK and the delete fails. **(static; SQLite applies CHECK constraints to FK-action updates, but I did not execute it)**. If true, a recipe referenced by any nutritionist plan item cannot be deleted.

**Delete an ingredient**: no repository function deletes ingredients in the normal app (only `demo/purge.go`, which first nulls created_by and only deletes unused rows). Every reference except `ingredient_allergens`, `ingredient_user_categories`, `ingredient_store_products`, `shopping_list_shares`, `shopping_list_merges` (all CASCADE) is NO ACTION (recipe_ingredients, meal_items, meal_cheat_items, meal_item_customizations, shopping_list_items) or SET NULL (nutritionist_meal_items). "Retire" is modelled with `superseded_by`, not deletion.

**Delete a weekly plan**: no app function deletes weekly_plans directly (only via user cascade). `ClearMeals` deletes the plan's meals (→ items, cheats, skips). `weekly_plans.template_id` is NO ACTION.

**Delete a meal template** (`MealTemplates.Delete`): slots cascade; **fails with an FK error if any weekly_plan has `template_id` pointing to it** (NO ACTION; no code nulls it; **static**). `ApplyTemplate` sets template_id, so deleting a used template likely errors.

**Delete a nutritionist plan** (`DeletePlan`, only if `is_active = 0`): types → variations → items cascade; `weekly_plans.source_plan_id` and `coach_clients.assigned_plan_id` are SET NULL.

**Delete a household person**: quantities and skips cascade; shares rows deleted in code (tx).

**Delete a shopping list / items**: children cascade. `shopping_list_items` rows are removed and re-created by `Generate` (so ids of generated items are not stable across regenerations, while `shopping_list_order.row_key` uses ingredient ids ('i<ingredient_id>') so it survives).

**Delete a category** (`DeleteCategory`): `ingredient_user_categories` rows cascade; `ingredients.category_id` is SET NULL (legacy column).

**Delete a store plugin**: `ingredient_store_products` cascade.

**Delete a household (multi-user)**: there is no household entity with login users. `household_people` are plain rows under one user. (The task text mentions "household"; the schema has no shared-household concept.)

**Subscriptions**: revoke = status update; no delete except via user cascade.

---

## 7. Concerns for export/import into a new system

1. **IDs are referenced from strings and across users.** `shopping_list_order.row_key` and `shopping_similar_dismissed.key_a/key_b` embed ingredient ids / user-item ids ('i12', 'u7'). Either preserve all primary keys when importing or remap these strings. `shopping_list_shares.person_id = 0` is a sentinel for the owner and not an FK. Preserve ids for safety; also preserve the next-id state (rowid max + 1; AUTOINCREMENT tables use `sqlite_sequence`).
2. **Shared catalogue.** `ingredients` is global: local ingredients created by user A are used by user B (on normal installs everyone sees all). Per-user export would break references from other users' data. Migrate as a whole DB. Ingredient ids are referenced by plans, recipes, cheats, shopping items, customizations, nutritionist items, store links.
3. **Orphan/legacy columns**: `ingredients.category_id` (stale), `shopping_user_items.quantity_text`; do not treat as authoritative. Check `PRAGMA foreign_key_check` on the source DB before migrating: because migrations 0008/0025 rebuilt tables inside transactions where `foreign_keys` could not be toggled, existing production data may contain FK violations (**unverified**; just run the check).
4. **Mixed timestamp formats** (section 4): SQLite `CURRENT_TIMESTAMP` text (UTC, space-separated, no zone) vs Go-written time text (format unverified) vs unix ints vs Julian days. The import must normalise each column explicitly and must not assume one format per table.
5. **Dates without timezone**: week_start and log dates were computed in whatever zone the server/HTTP layer used. Do not re-derive them from `created_at`.
6. **Derived/cached data to recompute or drop**: off_products (+FTS, staging, off_sync_state — re-import from OFF), users.bmi/bmr (recomputable), workout_logs.kcal_burned (snapshot at time of logging — keep, do not recompute), notification_log, sessions, push_subscriptions, password_resets, `user_2fa.email_code_*`, passkey sign counts (keep; but must be consistent), api_tokens (hash only; tokens stay valid only if the new system uses the same SHA-256 hex scheme; otherwise force re-issue).
7. **Secrets that depend on `NUTREEK_SECRET_KEY`**: `store_plugins.token_sealed`, `user_2fa.totp_secret`. The new system must read the same AES-GCM format (envelope format lives in Go code outside `internal/db`; not documented here) or users must re-enrol TOTP and re-enter store tokens.
8. **Password hashes** are bcrypt, per the auth code outside this scope: keep the same algorithm or add re-hash on login. Passkeys are stored as a Go webauthn library JSON; the new library must read it or users must re-register. OIDC: `user_identities(issuer, subject)` is portable.
9. **Sessions** are Go gob blobs: not portable; invalidate all.
10. **Locale backfill**: all users that existed at migration 0030 got `locale='it'`; new users default to '' (follow browser). Preserve as-is.
11. **Language in data**: seeded names are Italian (workout_activities.name, allergen_tags.name, `nutritionist_plans.name` default 'Piano Nutrizionista', and typical meal names like 'Pranzo' stored in `meals.name`, `meal_time_defaults.name`, `notification_meal_mutes.name`). Several lookups match by **name** (meal_time_defaults/mutes join by meal name, NOCASE). Keep names verbatim and replicate NOCASE matching. i18n for built-ins goes through `code`.
12. **Case-insensitive uniqueness**: recipes (user_id, name COLLATE NOCASE) and (user_id, name) for meal_time_defaults/mutes; in other engines use a case-insensitive collation/functional index. SQLite NOCASE is ASCII-only (non-ASCII letters compare case-sensitively); users' recipe names with accents may differ in uniqueness on a Unicode-aware engine. Dedupe check needed before import (0008 already renamed old duplicates once).
13. **Partial unique indexes**: one active nutritionist plan per user, builtin store plugin per user, builtin reminder per (user, kind), public-recipe partial index. And **expression index** `(COALESCE(user_id,0), name)` for workout_activities. Port these or enforce in code.
14. **Ownership of rows with NO ACTION FKs**: as in section 6; define the new deletion policy (user deletion with authored ingredients; recipes in nutritionist items; templates in use).
15. **Blobs in DB**: recipe photos (JPEG + thumbnail). Size matters; etag = content hash-like string (algorithm in `recipe_photos.go`/image code, not verified) used for HTTP caching; keep or regenerate consistently.
16. **Float quantities**: REAL (double). Round-tripping through a DECIMAL type changes values slightly (e.g. 97.004 is used in tests; `Ingredients.Update` has rounding logic in tests, `ingredients_used_test.go`, details **unverified**).
17. **Demo tables** (`demo_*`) and `@demo.invalid` accounts should be excluded.
18. **Migration runner coupling**: goose version table `goose_db_version` records 57 applied versions. A new system that continues using the same DB file must either keep goose semantics or baseline at 57. The 0036 `VACUUM` and 0042 FTS rebuild are heavy on large DBs.
19. **Auto-vacuum is INCREMENTAL**; `VACUUM INTO` backups preserve data but a restored backup is a fresh file (auto_vacuum setting is retained by VACUUM INTO as it copies; **unverified**).
20. **Settings export is incomplete** (profile, weight/water/workout logs, recipes only). It is not a usable basis for migration; use the DB.

---

## 8. Unverified or unclear points

1. User deletion with authored ingredients (FK NO ACTION) — derived from DDL and code, not executed. The same applies to the recipe-in-nutritionist-item delete (SET NULL vs CHECK) and the template-in-use delete (NO ACTION). All should be confirmed by running a delete against a copy of production data or a seeded test DB.
2. Exact stored text format of Go `time.Time` bound parameters through modernc (subscriptions.started_at/expires_at, others): not inspected.
3. `sessions.expiry` Julian-day format and gob encoding are from scs library knowledge, not re-read in module cache this session.
4. How "admin" is determined (no column); admin pages use `Users.ListAll`, `Subscriptions.MapByUser`, `Features.*`. Check the auth/HTTP audit.
5. Whether the ingredient catalogue is meant to be globally shared on normal installs (code says yes; confirm product intent).
6. Whether existing production DBs contain FK violations left by the table-rebuild migrations (0008, 0025, 0039, 0050) or foreign_keys-off assumptions: run `PRAGMA foreign_key_check` and `PRAGMA integrity_check` on a real copy.
7. `weekly_plans.LoadFull` and `ListVisible`/`PerServingByRecipe` query shapes: I confirmed table lists but did not read them statement by statement for N+1; the large files (`weekly_plans.go` ~1,200 lines, `shopping.go` ~870, `nutritionist.go` ~650) were read through summaries/grep rather than line by line.
8. Full set of `instance_settings` keys, and units/ranges for `users.sex`, `users.activity_level`, `sodium_per_100`.
9. Meaning of `meal_cheat_items` quantity unit (no unit column, presumably grams) and of `shopping_user_items.quantity_text` (legacy?).
10. Whether a user-facing import/restore exists anywhere (searched "restore"/"import": nothing relevant).
11. Per-request pooling behaviour under load (default `database/sql` pool, no cap): with WAL + IMMEDIATE tx + 5 s busy_timeout, heavy concurrent writes could surface `database is locked` errors after 5 s; no evidence of this in tests, just a theoretical limit.
12. Test fixtures (`*_test.go`) were used only as hints (e.g. `store_test.go` asserts foreign_keys and WAL); they were not used as authoritative schema.
