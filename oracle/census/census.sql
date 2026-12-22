-- Counts-only census of a Nutreek database (OQ-02, OQ-41, plan 09 s6.2, s7, s9).
-- Run it read-only on a COPY; see README.md.
--
-- Every row is (section, item, n). No stored value is ever selected: dates and
-- times are reduced to a mask (digits -> 9, letters -> a), hashes and secrets to
-- an alphabet and a length.

SELECT 'meta' AS section, 'sqlite_version' AS item, sqlite_version() AS n;
SELECT 'meta', 'goose_version', max(version_id) FROM goose_db_version WHERE is_applied = 1;

SELECT 'check', 'integrity_check ' || CASE WHEN integrity_check = 'ok' THEN 'ok' ELSE 'PROBLEM' END, count(*)
  FROM pragma_integrity_check GROUP BY 2;
SELECT 'check', 'foreign_key_check total', count(*) FROM pragma_foreign_key_check;

-- One statement per table: a missing table only loses its own line.
SELECT 'rows', 'allergen_tags', count(*) FROM allergen_tags;
SELECT 'rows', 'api_tokens', count(*) FROM api_tokens;
SELECT 'rows', 'coach_clients', count(*) FROM coach_clients;
SELECT 'rows', 'features', count(*) FROM features;
SELECT 'rows', 'goose_db_version', count(*) FROM goose_db_version;
SELECT 'rows', 'household_item_quantities', count(*) FROM household_item_quantities;
SELECT 'rows', 'household_meal_skips', count(*) FROM household_meal_skips;
SELECT 'rows', 'household_people', count(*) FROM household_people;
SELECT 'rows', 'ingredient_allergens', count(*) FROM ingredient_allergens;
SELECT 'rows', 'ingredient_categories', count(*) FROM ingredient_categories;
SELECT 'rows', 'ingredient_store_products', count(*) FROM ingredient_store_products;
SELECT 'rows', 'ingredient_user_categories', count(*) FROM ingredient_user_categories;
SELECT 'rows', 'ingredients', count(*) FROM ingredients;
SELECT 'rows', 'instance_settings', count(*) FROM instance_settings;
SELECT 'rows', 'meal_cheat_items', count(*) FROM meal_cheat_items;
SELECT 'rows', 'meal_item_customizations', count(*) FROM meal_item_customizations;
SELECT 'rows', 'meal_items', count(*) FROM meal_items;
SELECT 'rows', 'meal_template_slots', count(*) FROM meal_template_slots;
SELECT 'rows', 'meal_templates', count(*) FROM meal_templates;
SELECT 'rows', 'meal_time_defaults', count(*) FROM meal_time_defaults;
SELECT 'rows', 'meals', count(*) FROM meals;
SELECT 'rows', 'notification_log', count(*) FROM notification_log;
SELECT 'rows', 'notification_meal_mutes', count(*) FROM notification_meal_mutes;
SELECT 'rows', 'notification_settings', count(*) FROM notification_settings;
SELECT 'rows', 'nutritionist_meal_items', count(*) FROM nutritionist_meal_items;
SELECT 'rows', 'nutritionist_meal_types', count(*) FROM nutritionist_meal_types;
SELECT 'rows', 'nutritionist_meal_variations', count(*) FROM nutritionist_meal_variations;
SELECT 'rows', 'nutritionist_plans', count(*) FROM nutritionist_plans;
SELECT 'rows', 'off_products', count(*) FROM off_products;
SELECT 'rows', 'off_products_staging', count(*) FROM off_products_staging;
SELECT 'rows', 'off_sync_state', count(*) FROM off_sync_state;
SELECT 'rows', 'passkeys', count(*) FROM passkeys;
SELECT 'rows', 'password_resets', count(*) FROM password_resets;
SELECT 'rows', 'push_subscriptions', count(*) FROM push_subscriptions;
SELECT 'rows', 'recipe_ingredients', count(*) FROM recipe_ingredients;
SELECT 'rows', 'recipe_photos', count(*) FROM recipe_photos;
SELECT 'rows', 'recipes', count(*) FROM recipes;
SELECT 'rows', 'recovery_codes', count(*) FROM recovery_codes;
SELECT 'rows', 'reminders', count(*) FROM reminders;
SELECT 'rows', 'sessions', count(*) FROM sessions;
SELECT 'rows', 'shopping_list_items', count(*) FROM shopping_list_items;
SELECT 'rows', 'shopping_list_merges', count(*) FROM shopping_list_merges;
SELECT 'rows', 'shopping_list_order', count(*) FROM shopping_list_order;
SELECT 'rows', 'shopping_list_shares', count(*) FROM shopping_list_shares;
SELECT 'rows', 'shopping_lists', count(*) FROM shopping_lists;
SELECT 'rows', 'shopping_similar_dismissed', count(*) FROM shopping_similar_dismissed;
SELECT 'rows', 'shopping_user_items', count(*) FROM shopping_user_items;
SELECT 'rows', 'store_plugins', count(*) FROM store_plugins;
SELECT 'rows', 'subscriptions', count(*) FROM subscriptions;
SELECT 'rows', 'user_2fa', count(*) FROM user_2fa;
SELECT 'rows', 'user_identities', count(*) FROM user_identities;
SELECT 'rows', 'users', count(*) FROM users;
SELECT 'rows', 'water_logs', count(*) FROM water_logs;
SELECT 'rows', 'weekly_plans', count(*) FROM weekly_plans;
SELECT 'rows', 'weight_logs', count(*) FROM weight_logs;
SELECT 'rows', 'workout_activities', count(*) FROM workout_activities;
SELECT 'rows', 'workout_logs', count(*) FROM workout_logs;

-- A name can hold content too (a hand-made table called after an address), so
-- only the tables of the 57 migrations are named. The rest (a newer release, the
-- demo, hand edits) are counted, and are "other" in foreign_key_check.
WITH known(name) AS (VALUES
  ('allergen_tags'), ('api_tokens'), ('coach_clients'), ('features'), ('goose_db_version'),
  ('household_item_quantities'), ('household_meal_skips'), ('household_people'), ('ingredient_allergens'),
  ('ingredient_categories'), ('ingredient_store_products'), ('ingredient_user_categories'), ('ingredients'),
  ('instance_settings'), ('meal_cheat_items'), ('meal_item_customizations'), ('meal_items'),
  ('meal_template_slots'), ('meal_templates'), ('meal_time_defaults'), ('meals'), ('notification_log'),
  ('notification_meal_mutes'), ('notification_settings'), ('nutritionist_meal_items'),
  ('nutritionist_meal_types'), ('nutritionist_meal_variations'), ('nutritionist_plans'), ('off_products'),
  ('off_products_staging'), ('off_sync_state'), ('passkeys'), ('password_resets'), ('push_subscriptions'),
  ('recipe_ingredients'), ('recipe_photos'), ('recipes'), ('recovery_codes'), ('reminders'), ('sessions'),
  ('shopping_list_items'), ('shopping_list_merges'), ('shopping_list_order'), ('shopping_list_shares'),
  ('shopping_lists'), ('shopping_similar_dismissed'), ('shopping_user_items'), ('store_plugins'),
  ('subscriptions'), ('user_2fa'), ('user_identities'), ('users'), ('water_logs'), ('weekly_plans'),
  ('weight_logs'), ('workout_activities'), ('workout_logs')
)
SELECT 'unexpected_table', 'count', count(*) FROM sqlite_schema
 WHERE type = 'table' AND name NOT LIKE 'sqlite\_%' ESCAPE '\' AND name NOT LIKE 'off\_products\_fts%' ESCAPE '\'
   AND name NOT IN (SELECT name FROM known)
UNION ALL
SELECT 'check', 'foreign_key_check '
    || CASE WHEN "table" IN (SELECT name FROM known) THEN "table" ELSE 'other' END || ' -> '
    || CASE WHEN parent IN (SELECT name FROM known) THEN parent ELSE 'other' END, count(*)
  FROM pragma_foreign_key_check GROUP BY 2;

-- OQ-02: who uses what.
SELECT 'users', 'role ' || CASE WHEN role IN ('user', 'coach') THEN role ELSE 'other' END, count(*) FROM users GROUP BY 2;
SELECT 'users', 'locale ' || CASE WHEN locale IN ('it', 'en') THEN locale WHEN locale = '' THEN 'unset' ELSE 'other' END, count(*)
  FROM users GROUP BY 2;
SELECT 'users', '@demo.invalid accounts', count(*) FROM users WHERE email LIKE '%@demo.invalid';
SELECT 'users', 'duplicate lower(email) groups', count(*)
  FROM (SELECT 1 FROM users GROUP BY lower(email) HAVING count(*) > 1);
SELECT 'users', 'with a passkey', count(DISTINCT user_id) FROM passkeys;
SELECT 'users', 'with TOTP on', count(*) FROM user_2fa WHERE totp_on = 1;
SELECT 'users', 'with email code on', count(*) FROM user_2fa WHERE email_on = 1;
SELECT 'users', 'with an OIDC link', count(DISTINCT user_id) FROM user_identities;
SELECT 'users', 'distinct OIDC issuers', count(DISTINCT issuer) FROM user_identities;
SELECT 'users', 'with an API token', count(DISTINCT user_id) FROM api_tokens;
SELECT 'settings', 'VAPID keys present', count(*) FROM instance_settings WHERE key IN ('vapid_public', 'vapid_private') AND value <> '';
SELECT 'demo', 'demo tables present', count(*) FROM sqlite_schema WHERE type = 'table' AND name IN ('demo_meta', 'demo_groups', 'demo_members');

-- Dates and times (DATE, DATETIME, TIMESTAMP and HH:MM columns): type and mask.
WITH RECURSIVE
v(col, val) AS (
  SELECT 'api_tokens.created_at', created_at FROM api_tokens
  UNION ALL SELECT 'api_tokens.last_used_at', last_used_at FROM api_tokens
  UNION ALL SELECT 'coach_clients.assigned_at', assigned_at FROM coach_clients
  UNION ALL SELECT 'household_people.created_at', created_at FROM household_people
  UNION ALL SELECT 'ingredient_store_products.checked_at', checked_at FROM ingredient_store_products
  UNION ALL SELECT 'ingredients.created_at', created_at FROM ingredients
  UNION ALL SELECT 'ingredients.last_verified_at', last_verified_at FROM ingredients
  UNION ALL SELECT 'meal_templates.created_at', created_at FROM meal_templates
  UNION ALL SELECT 'meal_time_defaults.start_time', start_time FROM meal_time_defaults
  UNION ALL SELECT 'meal_time_defaults.end_time', end_time FROM meal_time_defaults
  UNION ALL SELECT 'meals.start_time', start_time FROM meals
  UNION ALL SELECT 'meals.end_time', end_time FROM meals
  UNION ALL SELECT 'notification_log.sent_at', sent_at FROM notification_log
  UNION ALL SELECT 'notification_settings.quiet_from', quiet_from FROM notification_settings
  UNION ALL SELECT 'notification_settings.quiet_to', quiet_to FROM notification_settings
  UNION ALL SELECT 'nutritionist_plans.created_at', created_at FROM nutritionist_plans
  UNION ALL SELECT 'nutritionist_plans.updated_at', updated_at FROM nutritionist_plans
  UNION ALL SELECT 'password_resets.created_at', created_at FROM password_resets
  UNION ALL SELECT 'push_subscriptions.created_at', created_at FROM push_subscriptions
  UNION ALL SELECT 'recipe_photos.updated_at', updated_at FROM recipe_photos
  UNION ALL SELECT 'recipes.created_at', created_at FROM recipes
  UNION ALL SELECT 'recipes.updated_at', updated_at FROM recipes
  UNION ALL SELECT 'reminders.start_time', start_time FROM reminders
  UNION ALL SELECT 'reminders.end_time', end_time FROM reminders
  UNION ALL SELECT 'shopping_lists.week_start', week_start FROM shopping_lists
  UNION ALL SELECT 'shopping_lists.created_at', created_at FROM shopping_lists
  UNION ALL SELECT 'shopping_user_items.created_at', created_at FROM shopping_user_items
  UNION ALL SELECT 'store_plugins.created_at', created_at FROM store_plugins
  UNION ALL SELECT 'subscriptions.started_at', started_at FROM subscriptions
  UNION ALL SELECT 'subscriptions.expires_at', expires_at FROM subscriptions
  UNION ALL SELECT 'user_identities.created_at', created_at FROM user_identities
  UNION ALL SELECT 'users.created_at', created_at FROM users
  UNION ALL SELECT 'users.onboarding_completed_at', onboarding_completed_at FROM users
  UNION ALL SELECT 'users.tour_dismissed_at', tour_dismissed_at FROM users
  UNION ALL SELECT 'water_logs.logged_at', logged_at FROM water_logs
  UNION ALL SELECT 'water_logs.created_at', created_at FROM water_logs
  UNION ALL SELECT 'weekly_plans.week_start', week_start FROM weekly_plans
  UNION ALL SELECT 'weight_logs.measured_at', measured_at FROM weight_logs
  UNION ALL SELECT 'weight_logs.created_at', created_at FROM weight_logs
  UNION ALL SELECT 'workout_logs.logged_at', logged_at FROM workout_logs
  UNION ALL SELECT 'workout_logs.created_at', created_at FROM workout_logs
  UNION ALL SELECT 'workout_logs.at_time', at_time FROM workout_logs
),
-- Identical values are counted once, then masked a character at a time.
d(col, type, val, n) AS (SELECT col, typeof(val), CAST(val AS TEXT), count(*) FROM v GROUP BY 1, 2, 3),
m(col, type, rest, mask, n) AS (
  SELECT col, type, CASE WHEN length(val) <= 64 THEN val ELSE '' END,
    CASE WHEN length(val) > 64 THEN 'longer than 64' ELSE '' END, n FROM d
  UNION ALL
  SELECT col, type, substr(rest, 2), mask || CASE
      WHEN substr(rest, 1, 1) GLOB '[0-9]' THEN '9'
      WHEN substr(rest, 1, 1) IN ('-', ':', ' ', '.', '+', '=') THEN substr(rest, 1, 1)
      -- the ISO 8601 separator and suffix, only right after a digit
      WHEN substr(rest, 1, 1) IN ('T', 'Z') AND mask GLOB '*9' THEN substr(rest, 1, 1)
      ELSE 'a' END, n
    FROM m WHERE rest <> ''
)
SELECT 'time', col || ' | ' || type || ' | ' || mask, sum(n) FROM m WHERE coalesce(rest, '') = '' GROUP BY 2 ORDER BY 2;

SELECT 'time', 'weekly_plans.week_start not a Monday date', count(*) FROM weekly_plans
 WHERE strftime('%w', substr(week_start, 1, 10)) IS NOT '1';
SELECT 'time', 'shopping_lists.week_start not a Monday date', count(*) FROM shopping_lists
 WHERE strftime('%w', substr(week_start, 1, 10)) IS NOT '1';

-- Unix-second columns: type and whether the number is between 2000 and 2100.
WITH v(col, val) AS (
  SELECT 'off_products.updated_at', updated_at FROM off_products
  UNION ALL SELECT 'off_products_staging.updated_at', updated_at FROM off_products_staging
  UNION ALL SELECT 'off_sync_state.last_synced_at', last_synced_at FROM off_sync_state
  UNION ALL SELECT 'off_sync_state.last_attempt_at', last_attempt_at FROM off_sync_state
  UNION ALL SELECT 'off_sync_state.last_bootstrap_at', last_bootstrap_at FROM off_sync_state
  UNION ALL SELECT 'off_sync_state.last_delta_at', last_delta_at FROM off_sync_state
  UNION ALL SELECT 'password_resets.expires_at', expires_at FROM password_resets
  UNION ALL SELECT 'user_2fa.email_code_expires', email_code_expires FROM user_2fa
  UNION ALL SELECT 'user_2fa.email_code_sent', email_code_sent FROM user_2fa
  UNION ALL SELECT 'user_2fa.locked_until', locked_until FROM user_2fa
  UNION ALL SELECT 'recovery_codes.used_at', used_at FROM recovery_codes
  UNION ALL SELECT 'passkeys.created_at', created_at FROM passkeys
  UNION ALL SELECT 'passkeys.last_used_at', last_used_at FROM passkeys
)
SELECT 'unix', col || ' | ' || typeof(val) || CASE
    WHEN typeof(val) <> 'integer' THEN ''
    WHEN val = 0 THEN ' | zero'
    WHEN val BETWEEN 946684800 AND 4102444800 THEN ' | in range'
    ELSE ' | OUT OF RANGE' END, count(*)
  FROM v GROUP BY 2 ORDER BY 2;

-- Password hashes: bcrypt version and cost, and length.
SELECT 'format', 'users.password_hash | ' || CASE
    WHEN substr(password_hash, 1, 7) GLOB '$2[aby]$[0-9][0-9]$' THEN substr(password_hash, 1, 7)
    ELSE 'not bcrypt' END || ' | length ' || length(password_hash), count(*)
  FROM users GROUP BY 2;

-- Hashes and sealed secrets: alphabet and length (hex and base32 are subsets of base64).
WITH v(col, val) AS (
  SELECT 'api_tokens.token_hash', token_hash FROM api_tokens
  UNION ALL SELECT 'password_resets.token_hash', token_hash FROM password_resets
  UNION ALL SELECT 'recovery_codes.salt', salt FROM recovery_codes
  UNION ALL SELECT 'recovery_codes.hash', hash FROM recovery_codes
  UNION ALL SELECT 'user_2fa.email_code_salt', email_code_salt FROM user_2fa
  UNION ALL SELECT 'user_2fa.email_code_hash', email_code_hash FROM user_2fa
  UNION ALL SELECT 'user_2fa.totp_secret', totp_secret FROM user_2fa
  UNION ALL SELECT 'store_plugins.token_sealed', token_sealed FROM store_plugins
  UNION ALL SELECT 'instance_settings.vapid_private', value FROM instance_settings WHERE key = 'vapid_private'
)
SELECT 'format', col || ' | ' || CASE
    WHEN val = '' THEN 'empty'
    WHEN val NOT GLOB '*[^0-9a-f]*' THEN 'hex'
    WHEN val NOT GLOB '*[^A-Z2-7]*' THEN 'base32'
    WHEN val NOT GLOB '*[^A-Za-z0-9+/=]*' THEN 'base64'
    WHEN val NOT GLOB '*[^A-Za-z0-9_=-]*' THEN 'base64url'
    ELSE 'other' END || ' | length ' || length(val), count(*)
  FROM v GROUP BY 2 ORDER BY 2;

-- Passkeys: the fields of the stored JSON and the sizes of the binary ids. Only
-- the JSON tags of the go-webauthn Credential are named; any other key is "other".
SELECT 'passkey', CASE WHEN json_valid(credential) THEN 'credential is JSON' ELSE 'credential is NOT JSON' END, count(*)
  FROM passkeys GROUP BY 2;
SELECT 'passkey', 'json field ' || CASE WHEN j.fullkey IN (
    '$.id', '$.publicKey', '$.attestationType', '$.attestationFormat', '$.transport',
    '$.flags', '$.flags.userPresent', '$.flags.userVerified', '$.flags.backupEligible', '$.flags.backupState',
    '$.authenticator', '$.authenticator.AAGUID', '$.authenticator.signCount', '$.authenticator.cloneWarning',
    '$.authenticator.attachment',
    '$.attestation', '$.attestation.clientDataJSON', '$.attestation.clientDataHash',
    '$.attestation.authenticatorData', '$.attestation.publicKeyAlgorithm', '$.attestation.object',
    '$.extensions', '$.extensions.rk', '$.extensions.credProtect', '$.extensions.minPinLength',
    '$.extensions.prfEnabled', '$.extensions.largeBlobSupported', '$.extensions.hmacSecret',
    '$.extensions.credBlobSet') THEN j.fullkey ELSE 'other' END, count(*)
  FROM passkeys, json_tree(CASE WHEN json_valid(passkeys.credential) THEN passkeys.credential ELSE '{}' END) j
 WHERE j.fullkey <> '$' AND typeof(j.key) = 'text' GROUP BY 2 ORDER BY 2;
SELECT 'passkey', 'user_handle bytes ' || length(user_handle), count(*) FROM passkeys GROUP BY 2;
SELECT 'passkey', 'credential_id bytes ' || length(credential_id), count(*) FROM passkeys GROUP BY 2;
SELECT 'passkey', 'sign_count ' || CASE WHEN sign_count = 0 THEN 'zero' ELSE 'above zero' END, count(*) FROM passkeys GROUP BY 2;
