-- Made by tests/schema.rs from internal/db/migrations. Do not edit.
CREATE TABLE users (
    id            INTEGER PRIMARY KEY,
    email         TEXT    UNIQUE NOT NULL,
    password_hash TEXT    NOT NULL,
    display_name  TEXT    NOT NULL,
    created_at    DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
, weight_kg      REAL, height_cm      REAL, birth_year     INTEGER, sex            TEXT, target_kcal    REAL, target_protein REAL, target_carbs   REAL, target_fat     REAL, bmi            REAL, bmr            REAL, activity_level TEXT, onboarding_completed_at TIMESTAMP, tour_dismissed_at TIMESTAMP, water_target_ml INTEGER NOT NULL DEFAULT 2000, role TEXT NOT NULL DEFAULT 'user'
    CHECK(role IN ('user','coach')), locale TEXT NOT NULL DEFAULT '', shopping_group TEXT NOT NULL DEFAULT 'none' CHECK (shopping_group IN ('none', 'category', 'custom')), keep_awake INTEGER NOT NULL DEFAULT 0 CHECK (keep_awake IN (0, 1)), show_meal_times INTEGER NOT NULL DEFAULT 0 CHECK (show_meal_times IN (0, 1)), off_rank INTEGER NOT NULL DEFAULT 0, off_enabled INTEGER NOT NULL DEFAULT 1 CHECK (off_enabled IN (0, 1)), prices_notice_hidden INTEGER NOT NULL DEFAULT 0 CHECK (prices_notice_hidden IN (0, 1)), workouts_in_goal INTEGER NOT NULL DEFAULT 0 CHECK (workouts_in_goal IN (0, 1)), show_recipe_photos INTEGER NOT NULL DEFAULT 1 CHECK (show_recipe_photos IN (0, 1)));
CREATE TABLE ingredients (
    id               INTEGER PRIMARY KEY,
    source           TEXT    NOT NULL CHECK(source IN ('openfoodfacts','local')),
    off_barcode      TEXT    UNIQUE,
    name             TEXT    NOT NULL,
    brand            TEXT,
    unit             TEXT    NOT NULL DEFAULT 'g' CHECK(unit IN ('g','ml')),
    kcal_per_100     REAL    NOT NULL,
    protein_per_100  REAL    NOT NULL,
    carbs_per_100    REAL    NOT NULL,
    fat_per_100      REAL    NOT NULL,
    created_by       INTEGER REFERENCES users(id),
    created_at       DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_verified_at DATETIME,
    superseded_by    INTEGER REFERENCES ingredients(id)
, unit_weight_g REAL, category_id INTEGER REFERENCES ingredient_categories(id) ON DELETE SET NULL, default_quantity REAL, fiber_per_100        REAL, sugars_per_100       REAL, saturated_fat_per_100 REAL, sodium_per_100       REAL, off_aligned INTEGER NOT NULL DEFAULT 0 CHECK (off_aligned IN (0, 1)));
CREATE TABLE recipes (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT    NOT NULL,
    description TEXT,
    servings    INTEGER NOT NULL DEFAULT 1 CHECK(servings > 0),
    is_public   INTEGER NOT NULL DEFAULT 0 CHECK(is_public IN (0,1)),
    created_at  DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at  DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
, is_draft INTEGER NOT NULL DEFAULT 0);
CREATE TABLE recipe_ingredients (
    id            INTEGER PRIMARY KEY,
    recipe_id     INTEGER NOT NULL REFERENCES recipes(id) ON DELETE CASCADE,
    ingredient_id INTEGER NOT NULL REFERENCES ingredients(id),
    quantity      REAL    NOT NULL CHECK(quantity > 0),
    sort_order    INTEGER NOT NULL DEFAULT 0
, quantity_unit TEXT NOT NULL DEFAULT 'g'
    CHECK(quantity_unit IN ('g','ml','pz')));
CREATE TABLE meal_templates (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL,
    is_active  INTEGER NOT NULL DEFAULT 0 CHECK(is_active IN (0,1)),
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE meal_template_slots (
    id           INTEGER PRIMARY KEY,
    template_id  INTEGER NOT NULL REFERENCES meal_templates(id) ON DELETE CASCADE,
    day_of_week  INTEGER NOT NULL CHECK(day_of_week BETWEEN -1 AND 6), -- -1 = ogni giorno
    name         TEXT    NOT NULL,
    sort_order   INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE weekly_plans (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    week_start  DATE    NOT NULL,
    template_id INTEGER REFERENCES meal_templates(id), source_plan_id INTEGER
    REFERENCES nutritionist_plans(id) ON DELETE SET NULL,
    UNIQUE(user_id, week_start)
);
CREATE TABLE meals (
    id              INTEGER PRIMARY KEY,
    weekly_plan_id  INTEGER NOT NULL REFERENCES weekly_plans(id) ON DELETE CASCADE,
    day_of_week     INTEGER NOT NULL CHECK(day_of_week BETWEEN 0 AND 6),
    name            TEXT    NOT NULL,
    sort_order      INTEGER NOT NULL DEFAULT 0
, start_time TEXT, end_time TEXT, is_reminder INTEGER NOT NULL DEFAULT 0 CHECK (is_reminder IN (0, 1)), note TEXT NOT NULL DEFAULT '');
CREATE TABLE sessions (
    token  TEXT    PRIMARY KEY,
    data   BLOB    NOT NULL,
    expiry REAL    NOT NULL
);
CREATE TABLE meal_cheat_items (
    id            INTEGER PRIMARY KEY,
    meal_id       INTEGER NOT NULL REFERENCES meals(id) ON DELETE CASCADE,
    recipe_id     INTEGER REFERENCES recipes(id),
    ingredient_id INTEGER REFERENCES ingredients(id),
    quantity      REAL    NOT NULL CHECK(quantity > 0),
    sort_order    INTEGER NOT NULL DEFAULT 0,
    CHECK ((recipe_id IS NOT NULL) <> (ingredient_id IS NOT NULL))
);
CREATE TABLE shopping_lists (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    week_start  DATE    NOT NULL,
    week_count  INTEGER NOT NULL DEFAULT 1 CHECK(week_count >= 1 AND week_count <= 4),
    created_at  DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(user_id, week_start)
);
CREATE TABLE shopping_list_items (
    id                INTEGER PRIMARY KEY,
    shopping_list_id  INTEGER NOT NULL REFERENCES shopping_lists(id) ON DELETE CASCADE,
    ingredient_id     INTEGER NOT NULL REFERENCES ingredients(id),
    total_quantity    REAL    NOT NULL CHECK(total_quantity > 0),
    checked           INTEGER NOT NULL DEFAULT 0 CHECK(checked IN (0,1)),
    sort_order        INTEGER NOT NULL DEFAULT 0, ignored INTEGER NOT NULL DEFAULT 0 CHECK (ignored IN (0, 1)),
    UNIQUE(shopping_list_id, ingredient_id)
);
CREATE TABLE shopping_user_items (
    id                INTEGER PRIMARY KEY,
    shopping_list_id  INTEGER NOT NULL REFERENCES shopping_lists(id) ON DELETE CASCADE,
    description       TEXT    NOT NULL,
    quantity_text     TEXT,
    checked           INTEGER NOT NULL DEFAULT 0 CHECK(checked IN (0,1)),
    sort_order        INTEGER NOT NULL DEFAULT 0,
    created_at        DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
, quantity REAL, unit TEXT CHECK(unit IS NULL OR unit IN ('g','ml','pz')), ignored INTEGER NOT NULL DEFAULT 0 CHECK (ignored IN (0, 1)));
CREATE TABLE "meal_items" (
    id            INTEGER PRIMARY KEY,
    meal_id       INTEGER NOT NULL REFERENCES meals(id) ON DELETE CASCADE,
    recipe_id     INTEGER REFERENCES recipes(id) ON DELETE CASCADE,
    ingredient_id INTEGER REFERENCES ingredients(id),
    quantity      REAL    NOT NULL CHECK(quantity > 0),
    sort_order    INTEGER NOT NULL DEFAULT 0, quantity_unit TEXT NOT NULL DEFAULT 'g'
    CHECK(quantity_unit IN ('g','ml','pz')), owner_skip INTEGER NOT NULL DEFAULT 0
    CHECK(owner_skip IN (0,1)),
    CHECK ((recipe_id IS NOT NULL) <> (ingredient_id IS NOT NULL))
);
CREATE TABLE meal_item_customizations (
    id            INTEGER PRIMARY KEY,
    meal_item_id  INTEGER NOT NULL REFERENCES meal_items(id) ON DELETE CASCADE,
    ingredient_id INTEGER NOT NULL REFERENCES ingredients(id),
    quantity      REAL    NOT NULL CHECK(quantity > 0),
    sort_order    INTEGER NOT NULL DEFAULT 0,
    UNIQUE(meal_item_id, ingredient_id)
);
CREATE TABLE off_products (
    barcode             TEXT PRIMARY KEY,
    product_name        TEXT NOT NULL,
    brands              TEXT NOT NULL DEFAULT '',
    quantity            TEXT NOT NULL DEFAULT '',
    kcal_per_100        REAL NOT NULL DEFAULT 0,
    protein_per_100     REAL NOT NULL DEFAULT 0,
    carbs_per_100       REAL NOT NULL DEFAULT 0,
    fat_per_100         REAL NOT NULL DEFAULT 0,
    has_full_nutrients  INTEGER NOT NULL DEFAULT 0,
    updated_at          INTEGER NOT NULL
, image_url TEXT NOT NULL DEFAULT '', serving_g REAL);
CREATE TABLE off_sync_state (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    last_synced_at      INTEGER,
    last_attempt_at     INTEGER,
    last_error          TEXT,
    products_count      INTEGER NOT NULL DEFAULT 0,
    parser_version INTEGER NOT NULL DEFAULT 0, high_water INTEGER, last_bootstrap_at INTEGER, last_delta_at INTEGER);
CREATE TABLE weight_logs (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    measured_at DATE    NOT NULL,
    weight_kg   REAL    NOT NULL CHECK(weight_kg > 0 AND weight_kg < 500),
    note        TEXT,
    created_at  DATETIME DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(user_id, measured_at)
);
CREATE TABLE ingredient_categories (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    UNIQUE(user_id, name)
);
CREATE TABLE allergen_tags (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
, code TEXT);
CREATE TABLE ingredient_allergens (
    ingredient_id INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
    allergen_id   INTEGER NOT NULL REFERENCES allergen_tags(id) ON DELETE CASCADE,
    PRIMARY KEY (ingredient_id, allergen_id)
);
CREATE TABLE water_logs (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    logged_at  TEXT    NOT NULL,  -- YYYY-MM-DD (solo data, non datetime)
    amount_ml  INTEGER NOT NULL CHECK(amount_ml > 0),
    created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE features (
    key         TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT,
    is_premium  INTEGER NOT NULL DEFAULT 0,
    enabled     INTEGER NOT NULL DEFAULT 1,
    sort_order  INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE subscriptions (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id     INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    plan        TEXT NOT NULL DEFAULT 'premium' CHECK(plan IN ('premium')),
    status      TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','revoked')),
    source      TEXT NOT NULL DEFAULT 'manual' CHECK(source IN ('manual','license','payment')),
    license_key TEXT,
    started_at  TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    expires_at  TIMESTAMP,
    notes       TEXT
);
CREATE TABLE "nutritionist_plans" (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL DEFAULT 'Piano Nutrizionista',
    notes      TEXT,
    is_active  INTEGER NOT NULL DEFAULT 1 CHECK(is_active IN (0,1)),
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE "nutritionist_meal_types" (
    id         INTEGER PRIMARY KEY,
    plan_id    INTEGER NOT NULL REFERENCES "nutritionist_plans"(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE "nutritionist_meal_variations" (
    id           INTEGER PRIMARY KEY,
    meal_type_id INTEGER NOT NULL REFERENCES "nutritionist_meal_types"(id) ON DELETE CASCADE,
    name         TEXT,
    sort_order   INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE "nutritionist_meal_items" (
    id            INTEGER PRIMARY KEY,
    variation_id  INTEGER NOT NULL REFERENCES "nutritionist_meal_variations"(id) ON DELETE CASCADE,
    recipe_id     INTEGER REFERENCES recipes(id) ON DELETE SET NULL,
    ingredient_id INTEGER REFERENCES ingredients(id) ON DELETE SET NULL,
    quantity      REAL    NOT NULL CHECK(quantity > 0),
    quantity_unit TEXT    NOT NULL DEFAULT 'g' CHECK(quantity_unit IN ('g','ml','pz')),
    sort_order    INTEGER NOT NULL DEFAULT 0,
    CHECK ((recipe_id IS NOT NULL) <> (ingredient_id IS NOT NULL))
);
CREATE TABLE coach_clients (
    id               INTEGER PRIMARY KEY,
    coach_id         INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    client_id        INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    assigned_plan_id INTEGER REFERENCES nutritionist_plans(id) ON DELETE SET NULL,
    assigned_at      DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(coach_id, client_id),
    CHECK(coach_id <> client_id)
);
CREATE TABLE api_tokens (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    created_at   DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_used_at DATETIME
);
CREATE TABLE ingredient_user_categories (
    user_id       INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    ingredient_id INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
    category_id   INTEGER NOT NULL REFERENCES ingredient_categories(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, ingredient_id)
);
CREATE TABLE instance_settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE recipe_photos (
    recipe_id  INTEGER PRIMARY KEY REFERENCES recipes(id) ON DELETE CASCADE,
    photo      BLOB NOT NULL,
    thumb      BLOB NOT NULL,
    etag       TEXT NOT NULL,
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE off_products_staging (
    barcode             TEXT PRIMARY KEY,
    product_name        TEXT NOT NULL,
    brands              TEXT NOT NULL DEFAULT '',
    quantity            TEXT NOT NULL DEFAULT '',
    kcal_per_100        REAL NOT NULL DEFAULT 0,
    protein_per_100     REAL NOT NULL DEFAULT 0,
    carbs_per_100       REAL NOT NULL DEFAULT 0,
    fat_per_100         REAL NOT NULL DEFAULT 0,
    has_full_nutrients  INTEGER NOT NULL DEFAULT 0,
    image_url           TEXT NOT NULL DEFAULT '',
    serving_g           REAL,
    updated_at          INTEGER NOT NULL
);
CREATE TABLE shopping_list_order (
    shopping_list_id INTEGER NOT NULL REFERENCES shopping_lists(id) ON DELETE CASCADE,
    row_key          TEXT    NOT NULL,
    position         INTEGER NOT NULL,
    PRIMARY KEY (shopping_list_id, row_key)
);
CREATE TABLE shopping_list_merges (
    shopping_list_id   INTEGER NOT NULL REFERENCES shopping_lists(id) ON DELETE CASCADE,
    from_ingredient_id INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
    to_ingredient_id   INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
    PRIMARY KEY (shopping_list_id, from_ingredient_id)
);
CREATE TABLE shopping_similar_dismissed (
    shopping_list_id INTEGER NOT NULL REFERENCES shopping_lists(id) ON DELETE CASCADE,
    key_a            TEXT    NOT NULL,
    key_b            TEXT    NOT NULL,
    PRIMARY KEY (shopping_list_id, key_a, key_b)
);
CREATE VIRTUAL TABLE off_products_fts USING fts5(
    barcode UNINDEXED,
    product_name,
    brands,
    quantity,
    content='off_products',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);
CREATE TABLE meal_time_defaults (
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT    NOT NULL COLLATE NOCASE,
    start_time TEXT    NOT NULL,
    end_time   TEXT,
    PRIMARY KEY (user_id, name)
);
CREATE TABLE push_subscriptions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    endpoint   TEXT    NOT NULL UNIQUE,
    p256dh     TEXT    NOT NULL,
    auth       TEXT    NOT NULL,
    user_agent TEXT    NOT NULL DEFAULT '',
    created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE reminders (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('water', 'gym', 'meals', 'custom')),
    title        TEXT    NOT NULL DEFAULT '',
    enabled      INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    start_time   TEXT    NOT NULL DEFAULT '08:00',  -- HH:MM: the first water slot, the gym or custom time
    end_time     TEXT    NOT NULL DEFAULT '20:00',  -- HH:MM: the last water slot
    every_min    INTEGER NOT NULL DEFAULT 120,      -- minutes between water slots
    days         INTEGER NOT NULL DEFAULT 127,      -- bit 0 = Monday … bit 6 = Sunday
    lead_min     INTEGER NOT NULL DEFAULT 0,        -- minutes before the time (gym, meals)
    skip_done    INTEGER NOT NULL DEFAULT 1 CHECK (skip_done IN (0, 1))
);
CREATE TABLE notification_meal_mutes (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name    TEXT    NOT NULL COLLATE NOCASE,
    PRIMARY KEY (user_id, name)
);
CREATE TABLE notification_settings (
    user_id     INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    quiet_on    INTEGER NOT NULL DEFAULT 1 CHECK (quiet_on IN (0, 1)),
    quiet_from  TEXT    NOT NULL DEFAULT '22:00',
    quiet_to    TEXT    NOT NULL DEFAULT '07:00',
    time_zone   TEXT    NOT NULL DEFAULT ''
);
CREATE TABLE notification_log (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key     TEXT    NOT NULL,
    sent_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (user_id, key)
);
CREATE TABLE household_people (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name        TEXT    NOT NULL,
    target_kcal REAL    NOT NULL CHECK (target_kcal > 0),
    sort_order  INTEGER NOT NULL DEFAULT 0,
    created_at  DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE household_item_quantities (
    person_id    INTEGER NOT NULL REFERENCES household_people (id) ON DELETE CASCADE,
    meal_item_id INTEGER NOT NULL REFERENCES meal_items (id) ON DELETE CASCADE,
    quantity     REAL    NOT NULL CHECK (quantity >= 0),
    PRIMARY KEY (person_id, meal_item_id)
);
CREATE TABLE household_meal_skips (
    person_id INTEGER NOT NULL REFERENCES household_people (id) ON DELETE CASCADE,
    meal_id   INTEGER NOT NULL REFERENCES meals (id) ON DELETE CASCADE,
    PRIMARY KEY (person_id, meal_id)
);
CREATE TABLE shopping_list_shares (
    shopping_list_id INTEGER NOT NULL REFERENCES shopping_lists (id) ON DELETE CASCADE,
    ingredient_id    INTEGER NOT NULL REFERENCES ingredients (id) ON DELETE CASCADE,
    person_id        INTEGER NOT NULL,
    quantity         REAL    NOT NULL,
    PRIMARY KEY (shopping_list_id, ingredient_id, person_id)
);
CREATE TABLE store_plugins (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name         TEXT    NOT NULL,
    base_url     TEXT    NOT NULL,
    token_sealed TEXT    NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    position     INTEGER NOT NULL DEFAULT 0,
    created_at   DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE ingredient_store_products (
    user_id       INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    ingredient_id INTEGER NOT NULL REFERENCES ingredients(id) ON DELETE CASCADE,
    plugin_id     INTEGER NOT NULL REFERENCES store_plugins(id) ON DELETE CASCADE,
    product_id    TEXT    NOT NULL,
    product_name  TEXT    NOT NULL,
    size_qty      REAL    NOT NULL DEFAULT 0,
    size_unit     TEXT    NOT NULL DEFAULT '',
    price_cents   INTEGER,
    currency      TEXT    NOT NULL DEFAULT 'EUR',
    available     INTEGER NOT NULL DEFAULT 1,
    checked_at    DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (user_id, ingredient_id),
    UNIQUE (user_id, plugin_id, product_id)
);
CREATE TABLE "workout_activities" (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL,
    kcal_per_hour REAL    NOT NULL CHECK(kcal_per_hour > 0),
    sort_order    INTEGER NOT NULL DEFAULT 0,
    code          TEXT,
    user_id       INTEGER REFERENCES users(id) ON DELETE CASCADE
);
CREATE TABLE "workout_logs" (
    id               INTEGER PRIMARY KEY,
    user_id          INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    activity_id      INTEGER NOT NULL REFERENCES "workout_activities"(id),
    logged_at        DATE    NOT NULL,
    duration_minutes INTEGER NOT NULL CHECK(duration_minutes > 0 AND duration_minutes <= 720),
    kcal_burned      REAL    NOT NULL,
    note             TEXT,
    created_at       DATETIME DEFAULT CURRENT_TIMESTAMP,
    at_time          TEXT CHECK(at_time IS NULL OR at_time GLOB '[0-2][0-9]:[0-5][0-9]')
);
CREATE TABLE user_identities (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    issuer     TEXT    NOT NULL,
    subject    TEXT    NOT NULL,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE (issuer, subject),
    UNIQUE (user_id, issuer)
);
CREATE TABLE password_resets (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT    NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE user_2fa (
    user_id            INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    totp_secret        TEXT    NOT NULL DEFAULT '',
    totp_on            INTEGER NOT NULL DEFAULT 0 CHECK (totp_on IN (0, 1)),
    last_step          INTEGER NOT NULL DEFAULT 0,
    email_on           INTEGER NOT NULL DEFAULT 0 CHECK (email_on IN (0, 1)),
    email_code_salt    TEXT    NOT NULL DEFAULT '',
    email_code_hash    TEXT    NOT NULL DEFAULT '',
    email_code_expires INTEGER NOT NULL DEFAULT 0,
    email_code_sent    INTEGER NOT NULL DEFAULT 0,
    failed             INTEGER NOT NULL DEFAULT 0,
    locked_until       INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE recovery_codes (
    id      INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    salt    TEXT    NOT NULL,
    hash    TEXT    NOT NULL,
    used_at INTEGER
);
CREATE TABLE passkeys (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    user_handle   BLOB    NOT NULL,
    credential_id BLOB    NOT NULL UNIQUE,
    name          TEXT    NOT NULL,
    credential    TEXT    NOT NULL,
    created_at    INTEGER NOT NULL,
    sign_count    INTEGER NOT NULL DEFAULT 0,
    last_used_at  INTEGER
);
CREATE INDEX idx_ingredients_name       ON ingredients(name);
CREATE INDEX idx_ingredients_superseded ON ingredients(superseded_by);
CREATE INDEX idx_recipes_user   ON recipes(user_id);
CREATE INDEX idx_recipes_public ON recipes(is_public) WHERE is_public = 1;
CREATE INDEX idx_recipe_ingredients_recipe ON recipe_ingredients(recipe_id);
CREATE INDEX idx_meals_plan_day ON meals(weekly_plan_id, day_of_week);
CREATE INDEX sessions_expiry_idx ON sessions(expiry);
CREATE INDEX idx_meal_cheat_items_meal_sort ON meal_cheat_items(meal_id, sort_order);
CREATE UNIQUE INDEX uniq_recipes_user_name
  ON recipes(user_id, name COLLATE NOCASE);
CREATE INDEX idx_meal_items_meal      ON meal_items(meal_id);
CREATE INDEX idx_meal_items_meal_sort ON meal_items(meal_id, sort_order);
CREATE INDEX idx_mic_meal_item ON meal_item_customizations(meal_item_id);
CREATE INDEX idx_recipes_is_draft ON recipes(is_draft);
CREATE INDEX idx_weight_logs_user_date ON weight_logs(user_id, measured_at DESC);
CREATE INDEX idx_water_logs_user_date ON water_logs(user_id, logged_at);
CREATE INDEX idx_nutr_items_variation ON nutritionist_meal_items(variation_id);
CREATE INDEX idx_nutr_variations_type ON nutritionist_meal_variations(meal_type_id);
CREATE INDEX idx_nutr_types_plan      ON nutritionist_meal_types(plan_id);
CREATE INDEX idx_nutritionist_plans_user ON nutritionist_plans(user_id);
CREATE UNIQUE INDEX uniq_nutritionist_plans_active
  ON nutritionist_plans(user_id) WHERE is_active = 1;
CREATE INDEX idx_coach_clients_coach ON coach_clients(coach_id);
CREATE INDEX idx_api_tokens_user ON api_tokens(user_id);
CREATE INDEX idx_ingredient_user_categories_category ON ingredient_user_categories(category_id);
CREATE UNIQUE INDEX idx_allergen_tags_code ON allergen_tags(code);
CREATE INDEX idx_push_subscriptions_user ON push_subscriptions(user_id);
CREATE INDEX idx_reminders_user ON reminders(user_id);
CREATE UNIQUE INDEX idx_reminders_builtin ON reminders(user_id, kind) WHERE kind <> 'custom';
CREATE INDEX idx_household_people_user ON household_people (user_id);
CREATE INDEX idx_household_item_quantities_item ON household_item_quantities (meal_item_id);
CREATE INDEX idx_household_meal_skips_meal ON household_meal_skips (meal_id);
CREATE INDEX idx_store_plugins_user ON store_plugins (user_id, position);
CREATE UNIQUE INDEX idx_store_plugins_builtin ON store_plugins (user_id, base_url) WHERE base_url LIKE 'builtin://%';
CREATE UNIQUE INDEX idx_workout_activities_code ON workout_activities(code);
CREATE UNIQUE INDEX idx_workout_activities_name ON workout_activities(COALESCE(user_id, 0), name);
CREATE INDEX idx_workout_activities_user ON workout_activities(user_id);
CREATE INDEX idx_workout_logs_user_date ON workout_logs(user_id, logged_at DESC);
CREATE INDEX idx_recovery_codes_user ON recovery_codes (user_id);
CREATE INDEX idx_passkeys_user ON passkeys (user_id);
CREATE INDEX idx_off_products_full_nutrients ON off_products(has_full_nutrients);
CREATE INDEX idx_meal_items_recipe ON meal_items(recipe_id);
CREATE INDEX idx_meal_items_ingredient ON meal_items(ingredient_id);
CREATE INDEX idx_recipe_ingredients_ingredient ON recipe_ingredients(ingredient_id);
CREATE INDEX idx_meal_cheat_items_recipe ON meal_cheat_items(recipe_id);
CREATE INDEX idx_meal_cheat_items_ingredient ON meal_cheat_items(ingredient_id);
CREATE INDEX idx_nutr_items_recipe ON nutritionist_meal_items(recipe_id);
CREATE INDEX idx_nutr_items_ingredient ON nutritionist_meal_items(ingredient_id);
CREATE INDEX idx_recipe_photos_etag ON recipe_photos(recipe_id, etag);
CREATE TRIGGER off_products_ai AFTER INSERT ON off_products BEGIN
    INSERT INTO off_products_fts(rowid, barcode, product_name, brands, quantity)
    VALUES (new.rowid, new.barcode, new.product_name, new.brands, new.quantity);
END;
CREATE TRIGGER off_products_ad AFTER DELETE ON off_products BEGIN
    INSERT INTO off_products_fts(off_products_fts, rowid, barcode, product_name, brands, quantity)
    VALUES('delete', old.rowid, old.barcode, old.product_name, old.brands, old.quantity);
END;
CREATE TRIGGER off_products_au AFTER UPDATE ON off_products BEGIN
    INSERT INTO off_products_fts(off_products_fts, rowid, barcode, product_name, brands, quantity)
    VALUES('delete', old.rowid, old.barcode, old.product_name, old.brands, old.quantity);
    INSERT INTO off_products_fts(rowid, barcode, product_name, brands, quantity)
    VALUES (new.rowid, new.barcode, new.product_name, new.brands, new.quantity);
END;
