# 09 - Data migration (Go/SQLite -> Rattle/AnTT/SQLite)

Status: design proposal. Nothing here was executed: no real Nutreek database was opened by any audit (01, database.md section 8), so every format statement marked **(unverified)** must be confirmed by the census step in section 6.2 before the importer is written.

Inputs: `01-current-state-audit.md` (DEF-xx, U-xx), `02-feature-inventory.md`, `audit/database.md` (schema after migration 0057, 56 tables, 57 goose migrations), `audit/http-ui.md` (sessions, config), `audit/domain.md` (R-23, R-27, R-30), `03-rattle-feasibility.md`.

Architecture assumption (from the project brief): one Rattle process with SQLite in-process through FFI, TLS/crypto/image helpers as sibling services started by the container supervisor (Rattle cannot spawn processes; doc 04 D-18), a reverse proxy in front. `03` recommends a different option (Option C, Go shell kept); this document set follows the brief. Almost everything below holds for Option C too, because the data stays in the same SQLite file in that case and sections 3 and 15 collapse to "no import".

**Owner decision of 2026-12-20 (14 OQ-40, OQ-41; 13 RK-39): SQLite stays and the new app opens the SAME database file as the Go app (doc 04 D-02 stands).** The pinned C amalgamation is linked in-process through FFI into the same binary and image (no extra container). No embedded alternative database exists for Rattle today (no DB driver in std, `03` rows 2, 3), so SQLite via FFI is the only in-image option. The plan is therefore **in place**: mandatory backup before first start, forward-only additive schema migrations, a compatibility window in which the Go app can still be restored from the backup, plus the integrity checks and the stored-format census of section 6.2. The fresh-file import (Option E) is kept only as a documented fallback; wherever sections 2-3 and 12-15 below say "fresh file", "import" or "target file", that text describes the fallback, and section 3.1 (in-place plan) describes the decided path (in the in-place path the "target" is the migrated copy in dry runs and the real file at cutover). Tables that differ between the two paths (section 4, section 12.1) have one column for each.

Conventions: **Q-M-nn** = open question for the owner. **Phase A / Phase B** are defined in 2.2. "Go oracle" = the Go application pinned at a fixed commit/image digest, per `10-testing-and-parity.md`.

## 1. Decision: keep SQLite

**Decision: keep SQLite (single file, WAL), accessed through FFI to the C amalgamation. No move to a client/server database.**

Reasons, in order of weight:

1. **The schema is written in SQLite dialect and the audits found no portable subset.** upsert (`ON CONFLICT DO UPDATE`), `RETURNING`, `COLLATE NOCASE` (ASCII-only, part of two unique indexes), partial unique indexes (one active nutritionist plan, builtin store plugin, builtin reminder), an expression index `(COALESCE(user_id,0), name)`, `GLOB` CHECKs, FTS5 with `unicode61 remove_diacritics 2`, `VACUUM INTO` (database.md 5, 7.12-7.13). Another engine means rewriting every statement and silently changing uniqueness semantics (NOCASE is ASCII-only; Unicode-aware engines would treat accented recipe names differently). Staying on SQLite makes the **same engine the oracle**: identical collation, identical float storage, identical FTS tokenizer.
2. **Float fidelity.** Quantities and macros are REAL (IEEE double). Copying doubles inside SQLite is bit-exact; a DECIMAL engine is not (DEF-23, database.md 7.16).
3. **Deployment shape.** One container, one volume, data size small apart from `off_products` (about 250k rows, a derived cache). A second service adds TLS to a database server, credentials, a second container and a second backup path, and Rattle has no DB driver or TLS in std (03 rows 2, 3). SQLite needs one C library and no network.
4. **Smallest FFI surface.** One C file with a small, stable C API. The Rattle-side wrapper (opaque connection and statement handles, owned row decoders) is where the verification effort goes; the axioms are the C signatures (03 row 3, spike S6).
5. **Rollback.** Staying on the same engine and a Go-compatible schema is what makes a rollback to the Go app possible (section 15).
6. **Turso considered, rejected.** The Rust SQLite successor (v0.8.4, pre-1.0) shares the file format and a partial C API, but has no FTS5 (Tantivy instead), a stub backup API, partial `auto_vacuum`, and `BEGIN CONCURRENT` MVCC that a single-writer app does not need. Revisit only after a spike proves FTS rebuild and file-copy backup.

Cost accepted: all DB behaviour is axiom territory (a false foreign-function contract voids every guarantee, 03 section 1.8). Mitigations are in `11-security-and-reliability.md` section 3.

### 1.1 Build and runtime requirements for the SQLite FFI

| Requirement | Why |
|---|---|
| SQLite >= 3.35, pinned by version and source hash in the build | `RETURNING` (password reset `Consume`, upserts) |
| Compiled with FTS5 and the `unicode61` tokenizer; `remove_diacritics 2` needs >= 3.27 | `off_products_fts` (database.md 2.2) |
| Built-in `NOCASE` collation unchanged (no ICU replacement) | uniqueness parity for recipe names, meal-time names |
| `foreign_keys=ON` set **on every connection by the wrapper**, asserted by a test | cascades only happen with it (database.md 1) |
| WAL, `busy_timeout`, `synchronous=NORMAL` as today; `BEGIN IMMEDIATE` for write transactions | parity with the DSN in `buildDSN`; `synchronous` stays configurable (Q-M-07) |
| One serialised writer connection plus a small pool of reader connections | removes the unbounded Go pool and the theoretical "database is locked" (DEF-37) |
| `--foreign-stack` raised above the 100 KiB default | SQLite stack use on large statements (03 section 1.8) |
| No `VACUUM` at startup | migration 0036 showed the cost (needs ~2x disk, slow) |
| `SQLITE_DQS=0` and `SQLITE_OMIT_LOAD_EXTENSION` | no double-quoted string literals, no extension loading from SQL |

## 2. Principles

### 2.1 Rules

- **M1. The pre-migration state is always recoverable.** The Go database file is never modified before a verified backup of it exists (section 13); the backup itself is never modified; `inspect`, dry runs and `verify` work on copies only.
- **M2. In place, behind a mandatory backup** (decided 2026-12-20, section 3.1). The new app opens the same file; migrations are forward-only and additive in Phase A, so the Go app can be restored from the backup (or run on an `export-go` file) until the compatibility window closes. Fresh-file import (Option E) is the documented fallback.
- **M3. Every step is verifiable and repeatable.** Same input produces the same output file logically (not byte-for-byte: rowid allocation and page layout are not part of the contract).
- **M4. No silent data loss.** A value that cannot be parsed, opened or mapped aborts the import (default) or goes to a named quarantine report that the owner signs off. Nothing is "fixed" by NULLing or deleting without a line in the report.
- **M5. IDs, REAL bits and text stay verbatim.** In place, Phase A rewrites **no existing value at all**: no timestamp normalisation, no NULLing, no deletion, no re-seal, no re-hash. The transformations in sections 5-10 marked *import only* belong to the fallback.
- **M6. One change at a time.** The cutover moves data and nothing else. Hardening that breaks Go compatibility (re-sealing secrets, re-hashing passwords, stricter constraints) waits for Phase B.
- **M7. Fail closed on security data.** If a TOTP secret, passkey or sealed token cannot be read, the account keeps its protection or is locked to a reset path. It is never downgraded to "no second factor".

### 2.2 Phase A and Phase B (the compatibility window)

| Phase | Duration | Constraint | Allowed |
|---|---|---|---|
| **A: compat window** | From cutover until the owner closes it (proposal: 30 days of normal use, Q-M-01) | The new database must stay convertible to a database the pinned Go app can run on (`export-go`, section 3.3) | Only what the Phase A schema rule (2.3) allows. Ordinary use of the app writes rows in the formats Go reads. Security fixes that do not change stored formats. A separate session table next to Go's `sessions`. |
| **B: forward only** (roadmap phase P21) | After sign-off | A final `export-go` snapshot is kept; no further Go compatibility | Re-seal secrets with a KDF and versioned envelope (DEF-29), seal VAPID private key (DEF-28), re-hash bcrypt to a memory-hard hash on login, new FK actions and CHECKs (table rebuilds), a case-insensitive unique index on the email as a safety net (DEF-39), drop legacy columns. |

### 2.3 The Phase A schema rule (the only definition of "additive")

Every other document (04, 05, 10, 11, 12, 14) cites this rule; none restates it differently.

1. **Allowed:** new tables; new nullable or constant-default columns; new **non-unique** indexes.
2. **Not allowed on or referencing a Go table:** new foreign keys, new unique indexes, new triggers, new CHECKs, table rebuilds, renames, drops, changed FK actions. Any of these could make a Go statement fail or change its effect. A new table that belongs to a user or a list holds a plain `user_id` or `list_id` column **without** `REFERENCES`; application code deletes its rows in the same transaction that deletes the parent, and the weekly check (`11` section 6.3) reports orphans. Constraints *inside and between* new tables are free.
3. **No existing value is rewritten** (M5). A migration may fill only columns and tables that it created.
4. **One version table, `schema_meta`**, owned by the new app. `goose_db_version` is read once, before the first migration, and must be exactly 57; it is never written. The latest tagged Go release (v3.0.0) stops at 0051, so a file from a release is first brought to 57 by the pinned Go image (15.1 step 2a), never by the new app.
5. **Foreign-key rebuild DDL (DEF-02..04) is Phase B only.** Until then the same rules live in application code.
6. **Go is restarted only on the pre-migration backup or on an `export-go` file**, never on the live migrated file. The test that starts the pinned Go image on a migrated *copy* (`10` section 9, MG-15) is evidence that this rule holds, not a supported rollback path.

## 3. Import path

### 3.1 Options

| Option | How | For | Against |
|---|---|---|---|
| **S: same file** | New binary opens the Go file, baselines its own migration table at 57 | No copy step, fastest | Go can no longer be trusted to start if the new app changed anything (goose compares versions, `auto_vacuum` state, constraint changes). Schema fixes DEF-02..04 need table rebuilds in place, the exact operation that left FK-violation risk behind (DEF-26). Rollback means restoring a backup and losing writes. A bug in the new app corrupts the only copy. |
| **E: export/import into a fresh file** | `nutreek-migrate import` reads a verified backup copy and writes a new file | Original untouched, repeatable dry runs, schema can be improved, validation compares two files, rollback is "start Go on the original" | Needs a tool and a downtime window. Transformation code can have bugs (mitigated by validation, section 12). |
| **J: JSON export through the app** | Use `GET /settings/export` | none | Incomplete (profile, weights, water, workouts, recipes only; DEF-38). Rejected. |

**Decision (2026-12-20, OQ-40): Option S, the same file, in place. Option E is kept only as a documented fallback.** Rows S and E above stay as the reasoning; the risks listed for S are answered by the rules below.

**In-place plan** (replaces the fresh-file steps of sections 3.2 and 12-15 where they differ; dry-run step D4 reads "`migrate` a copy of the backup in place"):

1. Same file, same engine: the new app opens the Go app's database file; SQLite is the pinned C amalgamation (1.1) linked into the same binary and image, no extra container.
2. **Mandatory backup before the first start** (section 13): Go stopped, then `VACUUM INTO` and/or a file copy with the app stopped, SHA-256, `integrity_check`, manifest. The new app and `nutreek-migrate migrate` refuse to apply the first migration unless the manifest exists and the file hash still matches it (a database the app has just created on a fresh install is exempt: it gets `schema_meta` without a manifest). The hash is compared **only while `schema_meta` is absent**: the first migration changes the file, so its transaction also creates `schema_meta` and stores the manifest id and the source hash there. A kill before that commit leaves a file without `schema_meta` whose hash still matches; after it, a rerun compares the manifest with the stored id and hash, not with the file.
3. **Forward-only additive schema migrations** (`schema_meta`, numbered, each in a transaction, automatic `VACUUM INTO` backup before each): exactly what the Phase A schema rule (2.3) allows, and no existing value rewritten. The DEF-02..04 fixes of 3.3 wait for Phase B; `goose_db_version` rows, `auto_vacuum` and journal mode are left as they are (to be confirmed by dry run D7). Refuse to start on a higher schema version than the binary knows.
4. **Compatibility window (Phase A)**: the Go app can be restored from the backup at any time; the pre-migration backup is kept at least until the window is closed by the owner and is never deleted by a boot, a later migration or the retention job (`11` section 6.1); `export-go` (3.3) carries post-cutover writes back to Go (R2).
5. Checks kept: `inspect` (integrity_check, foreign_key_check, drift check), the stored-format census (6.2) before the first migration, gates V-01..V-20 comparing the backup with the migrated file (section 12, column "In place").
6. New subcommands: `backup` (verified backup and manifest) and `migrate` (in place, after the backup check). `import` stays for the fallback.
7. **Switch to the fallback (Option E)** if the census or a dry run shows that a needed fix requires table rebuilds, that Go cannot run on a migrated copy, or that additive migrations are not enough.
8. **What the users notice in place:** one new login per device (section 8). Push subscriptions and the VAPID keys stay, so nobody re-subscribes; API tokens, passkeys, authenticator apps and linked OIDC accounts keep working.

**Fallback (Option E).** Same engine, so the importer uses `ATTACH DATABASE <source> AS src` (read-only, opened with `mode=ro` on the backup copy) and `INSERT INTO main.t (...) SELECT ... FROM src.t` statements in dependency order. Copying inside SQLite keeps doubles and blobs bit-exact (M5); only columns listed in sections 6-9 pass through Rattle code.

### 3.2 Tool design: `nutreek-migrate` (same binary, subcommands)

| Subcommand | Effect | Writes |
|---|---|---|
| `inspect <db>` | schema drift check against the expected schema at 0057, `integrity_check`, `foreign_key_check`, the actual goose version, timestamp census (6.2), counts, sealed-value readability (needs the key), writes `inspect-report.json` | nothing but the report |
| `backup <db> --to <dir>` | verified backup (section 13) and `backup-manifest.json` with the hash of the source file | new files only |
| `migrate <db> --manifest <file>` | **decided path**: refuses without a manifest or on a higher `schema_meta`. First run (no `schema_meta`): also refuses if the file hash differs from the manifest or `goose_db_version` is not 57. Later runs: refuses if the manifest id or source hash differs from the one stored in `schema_meta`; applies the pending migrations, each in its own transaction, then runs the "In place" gates | the given file, only as rule 2.3 allows |
| `import --from <backup-copy> --to <new-db> [--secret-key-env]` | fallback: creates target schema (no seed data), copies in one transaction, runs all validations, writes `import-report.json` | new file only; refuses to overwrite |
| `verify --source <backup-copy> --target <new-db>` | re-runs the comparison (counts, checksums, section 12) without importing | report only |
| `export-go --from <new-db> --to <file>` | Phase A only. Produces a database the pinned Go app opens (section 3.3) | new file only |
| `restore <backup> --to <path>` | integrity-check, then copy with a pre-restore snapshot of the current file | see `11` section 6.1 |

Properties: runs without network; exits non-zero on any failed gate; never logs secret values (only counts and row ids); all output has no personal data beyond ids and table names.

### 3.3 Schema baseline and the Go-compatible export

- The new app owns one version table (`schema_meta`, plus forward-only numbered migrations, each in a transaction, automatic `VACUUM INTO` backup before applying any migration, refuse to start on a DB with a higher version than the binary understands).
- Baseline v1 = the Go schema at 0057, same table and column names, same types, same CHECKs, **plus** additions within rule 2.3. A fresh install starts from the same 0057 schema snapshot, not from an own variant. Seed rows (11 workout activities, 14 allergen tags, 5 features, 1 `off_sync_state`) are part of a separate *fresh-install seed step*. The seed step never runs on an existing file. For imports the seed tables are copied from the source because live values are the truth (`features` and `workout_activities` are editable at runtime, database.md 4).
- Fixes to FK actions (DEF-02 `ingredients.created_by` -> SET NULL, DEF-03, DEF-04) change DDL and need table rebuilds, so they are **not** applied in Phase A: the in-place plan (3.1) allows only additive forward-only migrations after the mandatory backup, and Go must stay restorable from that backup. They wait for Phase B (or the Option E fallback); until then the same rules are enforced in application code. The data stays valid under both.
- `export-go` output: Go schema at 0057 verbatim, `goose_db_version` rows 1..57 as in the source (kept in a side table and re-emitted), empty `sessions`, `push_subscriptions`, `notification_log` and `password_resets` as they are in the live file, sealed secrets converted back to the legacy envelope (identity in Phase A, because re-sealing is deferred), bcrypt hashes unchanged, `passkeys.credential` JSON unchanged (raw column kept, section 9), `instance_settings` as copied. Anything new-only is dropped. A CI round-trip test proves it (section 12.4 and `10` section 9, MG-04).
- All 57 migrations are plain SQL (no Go-function migration exists), so they can be replayed. The importer's table list and DDL snapshot are generated by replaying the 57 migrations in an in-memory database (the same method the audit used), not typed by hand.

## 4. Table disposition

Two paths, two columns. **In place** (decided): every Go table stays in the file exactly as it is; the column says what the new app does with it. **Import (fallback)**: what `import` copies into a fresh file.

Legend for the import column: **V** = verbatim copy (ids and values preserved), **N** = copy with column normalisation, **S** = secret handling, **X** = do not copy, **R** = rebuild/derive. Legend for the in-place column: **keep** = rows untouched by the migration, then used by the new app in the same format; **keep, unused** = rows untouched and never read.

| Group | Tables | In place (decided) | Import (fallback) | Notes |
|---|---|---|---|---|
| Users and auth | `users` | keep, no value changed | V + N (email census, timestamps) | keep `locale` backfill ('it' for old users) and `password_hash` bytes as-is. Exclude `@demo.invalid` accounts (none expected in prod; abort if present and demo tables exist, Q-M-06) |
|  | `api_tokens` | keep | V + N (`created_at`, `last_used_at`) | SHA-256 hex hash, same scheme in new app (section 9) |
|  | `user_identities` | keep | V | portable `(issuer, subject)` |
|  | `password_resets` | keep (a reset link sent before the cutover still works until it expires) | X | ephemeral (1 h) |
|  | `user_2fa` | keep, `email_code_*`, `failed` and `locked_until` included | V + S | `totp_secret` sealed (section 7). Zero `email_code_*`, `failed`, `locked_until` only if the user is not currently locked (a lock is a security state: keep it) |
|  | `recovery_codes` | keep | V | salt+hash, `used_at` unix seconds |
|  | `passkeys` | keep; the JSON is parsed when read, no stored copy | V + S | raw JSON kept, parsed form added (section 9) |
|  | `subscriptions`, `features`, `instance_settings` | keep, including `vapid_public/private` | V + N | `instance_settings`: copy all keys, including `vapid_public/private`; do not enumerate keys (list unverified, U-28) |
|  | `coach_clients` | keep | V |  |
|  | `sessions` | keep, unused (the new app has its own table, section 8) | X | section 8 |
| Catalogue | `ingredients`, `ingredient_categories`, `ingredient_user_categories`, `allergen_tags`, `ingredient_allergens` | keep | V (+N timestamps) | `ingredients.category_id` copied but non-authoritative (DEF-25) |
|  | `store_plugins`, `ingredient_store_products` | keep | V + S | `token_sealed` readable check |
|  | `off_products`, `off_products_fts`, `off_sync_state` | keep, index included; `off_products_staging` stays the staging table of the OFF bootstrap | R | section 10; `off_products_staging` X |
| Recipes, planning | `recipes`, `recipe_ingredients`, `recipe_photos` (BLOBs), `meal_templates`, `meal_template_slots`, `weekly_plans`, `meals`, `meal_items`, `meal_item_customizations`, `meal_cheat_items`, `meal_time_defaults`, `nutritionist_*` (4), `household_*` (3) | keep | V (+N timestamps) | photo blobs and `etag` verbatim. `shopping_list_shares.person_id = 0` sentinel kept |
| Shopping | `shopping_lists`, `shopping_list_items`, `shopping_user_items`, `shopping_list_merges`, `shopping_list_order`, `shopping_similar_dismissed`, `shopping_list_shares` | keep | V | `row_key` strings `i<id>`/`u<id>` stay valid because ids are preserved (section 5) |
| Tracking | `weight_logs`, `water_logs`, `workout_activities` (live rows incl. custom), `workout_logs` | keep | V | `kcal_burned` is a snapshot, never recomputed (database.md 7.6) |
| Notifications | `reminders`, `notification_settings`, `notification_meal_mutes` | keep | V |  |
|  | `push_subscriptions`, `notification_log` | **keep: no re-subscribe, no duplicate notification** (the log is the memory of what was already sent) | X | import only: device-specific / ephemeral, users re-subscribe |
| Operational | `goose_db_version` | keep, read-only (2.3 rule 4) | kept as data for `export-go` only | the new app does not use it |
| Demo | `demo_meta`, `demo_groups`, `demo_members` | keep; `migrate` refuses if present with non-demo users, Q-M-06 | X | abort if present with non-demo users, Q-M-06 |

Table count check (both paths): the tool's generated manifest must list all 56 application tables plus `off_products_fts`; any table in the source `sqlite_master` that is neither in the manifest nor in the X list **aborts** (catches a table added by a Go release after the audit).

Cache-only data with no source table: the shopping `cid` idempotency store (`shopping_seen`, U-30) is not in the 56 tables. It is not migrated; the new app creates its own table or in-memory store.

## 5. Id preservation

In place every id and `sqlite_sequence` row simply stays; this section describes the import and the checks (V-13, V-15) that both paths run.

- Every row is inserted with its source `id` explicitly. No remapping, so strings that embed ids stay valid: `shopping_list_order.row_key`, `shopping_similar_dismissed.key_a/key_b` (`i12`, `u7`), and the unconstrained `shopping_list_shares.person_id`.
- Next-id state:
  - tables created with AUTOINCREMENT (`water_logs`, `subscriptions`, `push_subscriptions`, `reminders`): `sqlite_sequence.seq = max(source seq, max(id))` per table (the source may have a higher seq than max(id) after deletes; keeping it avoids reusing an id that a client-side queue could still reference);
  - all other tables: rowid allocation (max+1) needs no action.
- Verification: V-15 (section 12): for each table, `min(id)`, `max(id)`, `count(*)`, and an order-independent checksum of `(id, row_hash)` equal source vs target for V tables.
- Cross-user references (public recipes used in other users' plans, shared ingredient catalogue) make per-user export impossible; the unit of migration is the whole database (database.md 7.2).

## 6. Timestamp and date normalisation

**Import only.** In place no stored timestamp is rewritten: the new app's readers accept every shape the census finds (the same accepted-layout list), and the "Target rule" and 6.3 below apply to the fallback. The census itself (6.2) runs before the first in-place migration, because it produces that list. An unknown shape blocks `migrate` in the same way as it blocks `import`.

### 6.1 Formats found by the audit (database.md 4)

| Class | Example columns | Format | Target rule |
|---|---|---|---|
| T1 calendar date | `weekly_plans.week_start`, `shopping_lists.week_start`, `weight_logs.measured_at`, `workout_logs.logged_at`, `water_logs.logged_at` | `YYYY-MM-DD`, no zone, zone of whoever formatted it | **no zone conversion, never re-derived from `created_at`**. Validate shape and calendar validity. A longer value (a time.Time written back, e.g. date plus `T00:00:00`) is cut to its date part only if the time part is exactly midnight; otherwise report |
| T2 SQLite UTC text | `created_at`, `updated_at` with `DEFAULT CURRENT_TIMESTAMP` | `YYYY-MM-DD HH:MM:SS` UTC | canonical form, unchanged |
| T3 Go-written time text | `subscriptions.started_at/expires_at`, possibly `api_tokens.last_used_at`, `recipes.updated_at` (`touch`), `ingredients.last_verified_at` (compared as `2006-01-02 15:04:05` UTC) | modernc text format of a Go `time.Time`, layout **unverified** (U-29): may carry fractional seconds, an offset or zone name, possibly a monotonic suffix | parse with an explicit list of layouts found by the census; convert to UTC; emit T2; truncate sub-second precision and count truncations |
| T4 unix seconds | `off_*.updated_at`, `off_sync_state.*`, `password_resets.expires_at`, `user_2fa.*` (except `last_step`), `recovery_codes.used_at`, `passkeys.created_at/last_used_at` | INTEGER | keep as integer. Check `typeof = integer`; range check (2000-01-01..2100-01-01); text/real values abort. `user_2fa.last_step` is a TOTP step counter, not a time: copy unchanged |
| T5 Julian day | `sessions.expiry` | REAL | table not migrated |
| T6 wall clock | `meals.start_time/end_time`, `meal_time_defaults.*`, `reminders.*`, `notification_settings.quiet_*`, `workout_logs.at_time` | `HH:MM` text, no zone | copy verbatim; report values not matching `[0-2][0-9]:[0-5][0-9]` (the Go notifier reads an invalid value as 00:00, R-23: preserved, reported, not rewritten) |

New-app rule in both paths: **new writes use T2 for DATETIME columns** (UTC, seconds), T1 for dates, T4 for unix columns, T6 for wall-clock, so the Go app can read everything in Phase A and the formats stop mixing.

### 6.2 Census first (blocks writing the importer)

Run on the backup copy; for every column with a DATE/DATETIME/TIMESTAMP declared type, report the distinct *shapes* and counts:

```sql
-- shape = digits replaced by 9, letters by a; one query per column, generated from PRAGMA table_info
SELECT typeof(c) AS t, length(c) AS len,
       replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(
         c,'0','9'),'1','9'),'2','9'),'3','9'),'4','9'),'5','9'),'6','9'),'7','9'),'8','9') AS shape,
       count(*) AS n, min(c) AS lo, max(c) AS hi
FROM subscriptions_expires_at_view_placeholder  -- replaced by the real table/column per generated query
GROUP BY 1,2,3 ORDER BY n DESC;
```

Output: `census.json` (the goose version the live file really had, before the pinned Go image touched the copy; then column -> shapes -> counts, first and last example). The importer's accepted-layout list is generated from the census and checked in; a shape not in the list aborts the import (M4). This turns U-29 into data.

### 6.3 Failure policy

| Situation | Action |
|---|---|
| Unparseable T3 value in a column marked informational (`api_tokens.last_used_at`) | quarantine row id in report, store NULL only with owner approval flag `--accept-lossy last_used_at` |
| Unparseable value in any other column | abort |
| T1 not a valid calendar date, or `week_start` not a Monday | abort (week lookups depend on `MondayOf`, a non-Monday row would never be found again: silent data hiding) |
| Value with an offset or zone name | convert to UTC, count |
| Zone-less value in a Go-written column | treat as UTC (matches how CURRENT_TIMESTAMP and `LocalsToReconcile` treat it); count |

## 7. Sealed secrets and `NUTREEK_SECRET_KEY`

### 7.1 What exists

| Item | Where | Format |
|---|---|---|
| Plugin token | `store_plugins.token_sealed` | key = SHA-256 of `NUTREEK_SECRET_KEY` (no KDF, DEF-29); AES-256-GCM; random 12-byte nonce prepended to ciphertext; base64 standard (R-27) |
| TOTP secret | `user_2fa.totp_secret` | documented as sealed with the same key (docs/env-vars.md, #335). Envelope **assumed identical to R-27, unverified (U-03)** |
| VAPID private key | `instance_settings.vapid_private` | **plaintext** (DEF-28). `vapid_public` plain by design |

The key is **not in the database and not in any backup**. Losing it loses every TOTP secret and plugin token.

### 7.2 Procedure

1. `NUTREEK_SECRET_KEY` is passed to the migration tool through the environment (or a `*_FILE` path); never as an argument, never printed.
2. **Test vector first.** Using the Go oracle (a tiny Go test program in the oracle repo), seal fixed plaintexts with a fixed key and commit the resulting vectors (key and plaintexts are test values). The Rattle `open_legacy` must open them, including a tampered one (must fail) and a wrong-key one (must fail). This settles U-03 before any real data is touched.
3. `inspect` opens **every** sealed value in memory and reports counts: `opened`, `failed`, `empty`. It prints only row ids of failures.
4. In place the sealed values stay untouched; `import` copies them **verbatim** (no re-seal at cutover, M6). The new app reads the legacy envelope and keeps writing it in Phase A, so `export-go` is an identity for these columns.
5. Failure rules:

| Case | Behaviour |
|---|---|
| Sealed rows exist and no key supplied | abort ("rows need the key") |
| Some rows fail to open with the supplied key | abort by default. With `--allow-unreadable-sealed` they are copied unchanged and listed; the accounts/stores stay **unusable until the user re-enrols**. For TOTP this means `totp_on` stays 1 and the login for that user is refused with a reset-through-recovery-code path (M7), never skipped |
| Key shorter than 16 characters | abort (Go refuses the same) |
| No sealed rows and no key | proceed; the new app starts with the same "authenticator app and stores disabled" behaviour as Go |

6. **Phase B re-seal** (`reseal` subcommand, after the window): new envelope `nk1` = version byte, KDF salt id, nonce, ciphertext, with a memory-hard KDF over the passphrase, per-purpose subkeys and AAD binding (`purpose`, `table`, `row id`). Old `v0` values remain readable for as long as any exist. Re-seal is transactional per row and idempotent. VAPID private key is sealed in the same step. Details and threat reasoning: `11` section 4.
7. The key is also checked against a **canary**: at the first start the new app writes a freshly sealed random value to one of its own tables (not to a Go table), so that a later start with a wrong key fails loudly instead of failing per user.

## 8. Sessions

**Decision: every session starts again in the new app. Do not convert.** The `sessions.data` blobs are Go gob encodings holding `user_id`, the password stamp, MFA-pending and ceremony state (U-02, U-14); converting them would mean implementing gob decoding for no benefit, and the stamp semantics change in the new design. Effect: every user logs in once after cutover (deviation DV-10 in `10`). Pending MFA, SSO and passkey ceremonies in flight are lost (all have 5-10 minute lifetimes).

- The new app uses its own session table (hashed token, plain `user_id` column **without** a foreign key, rule 2.3; DEF-27 is fixed because application code deletes **all** sessions of a user in the transaction that deletes the user, and the user's **other** sessions in the transaction that changes the password: the current one goes on with the new fingerprint, as in Go), not named `sessions`, so a table-name clash never confuses `export-go`. Go's `sessions` rows stay in the file, are never read, and expire by themselves; `export-go` empties them. Lifetimes stay as in Go: 30 days absolute, 7 days idle.
- User-visible: one login per device; "remember" cookies are gone. The owner is told in the cutover notice. The Go cookie name `nutreek_session` may be reused: an old cookie simply fails lookup, no error page (parity test).
- `password stamp` (F-007): the new session stores a fingerprint of the password hash, same effect, new bytes.

## 9. Passwords, API tokens, passkeys, OIDC, recovery codes

| Item | Migration | Constraint |
|---|---|---|
| `users.password_hash` (bcrypt cost 12) | copy verbatim; the new app must verify the existing bcrypt strings (`$2a$/$2b$`), including the 72-byte truncation rule | **no re-hash on login in Phase A**, otherwise a user who logged in after cutover cannot log in to a rolled-back Go app. Phase B: re-hash on next successful login |
| `api_tokens.token_hash` (SHA-256 hex of `nutreek_` + 32 hex bytes) | verbatim; new app hashes presented tokens identically | tokens keep working, no re-issue. The importer verifies the hash is 64 hex characters for every row |
| `user_identities` | verbatim | `(issuer, subject)` is library-independent. OIDC issuer string must match the configured issuer exactly or links silently stop matching: pre-flight check compares `DISTINCT issuer` with `NUTREEK_OIDC_ISSUER` and warns |
| `recovery_codes`, `user_2fa.email_code_*` | verbatim (salt + hash scheme and `HashCode` must be reproduced bit-exactly, vector-tested against Go) | |
| `passkeys` | `credential_id`, `user_handle` (BLOB) and `sign_count` verbatim; raw `credential` JSON kept untouched in the same column and parsed when read (public key, algorithm, AAGUID, transports). Accepted algorithms are the full set Go registers: ES256/384/512, RS256/384/512, PS256/384/512, EdDSA | The JSON shape is "the Go webauthn library's serialization" (believed to be its credential struct, **unverified**): obtain real rows from a test instance and write parser fixtures before relying on it. A row that does not parse keeps its raw JSON, is listed in the report as needing a new registration, and the user can log in by password. Counts of flagged rows are an import gate for the owner's own passkeys (Q-M-04). **RP ID and origin must be identical to the Go deployment** (host of `NUTREEK_BASE_URL`): pre-flight check, because a changed host invalidates every passkey |

Cryptographic verification test for passkeys: replay a recorded real assertion (from a virtual authenticator registered against the Go app) against the new verifier with the imported row. Sign-count monotonicity behaviour (`Touch`) is part of the vector set.

## 10. OFF data and FTS5

In place, `off_products`, `off_products_fts`, its triggers and `off_sync_state` stay as they are: only the FTS `integrity-check` runs, and a `rebuild` is done only if it fails. The rest of this section describes the import.

- `off_products` (~250k rows), `off_sync_state` are a derived cache refilled from the OpenFoodFacts dump (database.md 2.2). Two choices:
  - **Copy** (recommended): `INSERT ... SELECT` all `off_products` columns verbatim (cheap, same file engine), copy `off_sync_state`, then rebuild the index. Search works on day 1 and the new app does not start a multi-hour bootstrap download. If the new parser version differs from the stored `parser_version`, the scheduler re-bootstraps by its normal rule (R-30), which is the correct self-healing path.
  - **Skip** (`--skip-off`): leave empty; the scheduler bootstraps after cutover. Use when the dry run shows `off_products` is damaged.
- **Never copy** `off_products_fts` or its shadow tables. Create the virtual table with the **exact** definition: columns `barcode UNINDEXED, product_name, brands, quantity`, `content='off_products'`, `content_rowid='rowid'`, `tokenize='unicode61 remove_diacritics 2'`, then the three sync triggers (`off_products_ai/ad/au`), then:
  ```sql
  INSERT INTO off_products_fts(off_products_fts) VALUES('rebuild');
  INSERT INTO off_products_fts(off_products_fts) VALUES('integrity-check');
  ```
- Copy `rowid` explicitly for `off_products` (the external-content FTS maps by rowid; `barcode` is the PK but the FTS content_rowid is the implicit rowid). Verified by golden search queries (section 12.3).
- A bootstrap updates the table in chunks (`11` section 6.2) and then runs `PRAGMA incremental_vacuum` in chunks; the new DB sets `auto_vacuum=INCREMENTAL` at creation (before any table exists), so no startup `VACUUM` is needed.
- Duration is dominated by `rebuild`; measured in the dry run (U-new: not measured by any audit).

## 11. Pre-existing damage, schema drift, content hazards

Run in `inspect` against the backup copy:

1. `PRAGMA integrity_check` must return `ok`; `PRAGMA quick_check` first for a fast answer.
2. `PRAGMA foreign_key_check` (U-31, DEF-26): migrations 0008, 0025, 0039 and 0050 rebuilt tables inside goose transactions where `PRAGMA foreign_keys` is a no-op, so violations may exist. Output grouped by `(child table, parent table)`.
3. **Stale references in DDL.** After a table rebuild, a child FK can end up naming a renamed or dropped table. Check: `SELECT name, sql FROM sqlite_master WHERE sql LIKE '%_old%' OR sql LIKE '%_new%' OR sql LIKE '%_tmp%';` plus comparing `PRAGMA foreign_key_list(t)` of every table with the expected DDL.
4. **Schema drift:** normalised `sqlite_master` of the source vs the DDL produced by replaying the 57 migrations: any difference aborts and goes to the owner (hand-edited production DB or a newer Go release than the audited one).
5. Content hazards: `SELECT lower(email), count(*) FROM users GROUP BY 1 HAVING count(*) > 1` (a check only: Go already lowercases and trims the email on create and on lookup, `internal/db/users.go`, so the app cannot create two accounts that differ by case; only a row edited by hand could, and such a row could not log in in Go either. The new app keeps the same normalisation. A duplicate would also block the Phase B unique index of DEF-39); recipe names equal under NOCASE across the same user cannot exist (unique index), but names equal under Unicode case folding can: report only.

**Handling of violations (policy, not code).** The table is for the import. In place, violations that already exist in the backup are reported and left as they are; the gate is "no new violation" (V-02).

| Class | Policy |
|---|---|
| Child row whose parent is missing, child FK is CASCADE (e.g. orphan `meal_items.meal_id`) | listed; owner chooses `--drop-orphans <table>`; the dropped ids are written to the report. Default: abort |
| Row referencing a missing parent through a NO ACTION FK (e.g. `meal_items.ingredient_id` -> missing ingredient) | cannot exist in the target under FK ON. Default abort; options: quarantine the row (ids in report) or recreate a placeholder ingredient (owner decision per case) |
| Violation in `*_old` style stale references | stop; this is a DDL repair, done on the backup copy by a reviewed script, then `inspect` again |
| Sentinels without FK (`person_id = 0`) | not violations; whitelisted |

The import target is built with FK enforcement on and ends with `PRAGMA foreign_key_check` returning zero rows. The importer does **not** disable FK checks to get past problems.

Deletion-policy defects (DEF-02..05) are about future deletes, not about existing rows; the new schema's FK actions (Q-M-03) are tested in `10` section 9 (MG-11) with a seeded DB, and the plan for `ingredients.created_by` follows the owner's decision (null-out vs system user vs keep as shared catalogue).

## 12. Validation

### 12.1 Gates (all must pass)

The "Import" column is the original expectation for the fresh file; a failure leaves no target file. The "In place" column compares the migrated file with the pre-migration backup; a failure at cutover means restore the backup (R0).

| ID | Check | Import (fallback) | In place (decided) |
|---|---|---|---|
| V-01 | `PRAGMA integrity_check` on source copy and target | `ok` | same |
| V-02 | `PRAGMA foreign_key_check` on target | 0 rows | same set of rows as in the backup (0 new violations; existing ones are reported) |
| V-03 | Row count per table, source vs target (generated from `sqlite_master`) | equal for V/N tables; X tables 0 | **equal for every Go table**, `sessions`, `password_resets`, `push_subscriptions`, `notification_log` and `off_products_staging` included; new tables are listed apart |
| V-04 | Per-table checksum of V tables: hash over rows ordered by primary key (SQL-side `group_concat` is too large, so computed in the tool row by row; floats compared by bit pattern via `hex(CAST(x AS BLOB))` semantics, blobs by hash) | equal | equal for every Go table over the columns of 0057 |
| V-05 | N tables: checksum over untransformed columns equal; transformed columns pass the census rules | equal / 0 unparsed | not applicable: nothing is normalised, V-04 covers these tables; 0 shapes outside the accepted list |
| V-06 | Plans: `SELECT id, week_start FROM weekly_plans WHERE date(week_start) IS NOT week_start OR strftime('%w', week_start) <> '1'` (same for `shopping_lists`) | 0 rows | equals the backup count (rows are reported, not changed) |
| V-07 | Log dates: `SELECT count(*) FROM weight_logs WHERE date(measured_at) IS NOT measured_at` (and `water_logs.logged_at`, `workout_logs.logged_at`) | 0 | equals the backup count |
| V-08 | Wall clock: `SELECT count(*) FROM meals WHERE start_time IS NOT NULL AND start_time NOT GLOB '[0-2][0-9]:[0-5][0-9]'` (and `end_time`, reminders, meal_time_defaults) | equals source count (reported, not changed) | same |
| V-09 | `SELECT typeof(quantity), count(*) FROM meal_items GROUP BY 1` (also recipe_ingredients, meal_cheat_items, weight_logs.weight_kg, ingredients macros) | only `real`/`integer`, same distribution as source | same distribution as the backup |
| V-10 | BLOB columns keep type: `SELECT count(*) FROM passkeys WHERE typeof(credential_id)<>'blob' OR typeof(user_handle)<>'blob'` | 0 | same |
| V-11 | Shopping keys: ``SELECT count(*) FROM shopping_list_order o WHERE o.row_key GLOB 'u[0-9]*' AND NOT EXISTS (SELECT 1 FROM shopping_user_items u WHERE 'u'\|\|u.id = o.row_key)`` and the `i` analogue against `ingredients` | equals source count (informational, ids unchanged) | same |
| V-12 | Shares: `SELECT count(*) FROM shopping_list_shares s WHERE s.person_id <> 0 AND NOT EXISTS (SELECT 1 FROM household_people p WHERE p.id = s.person_id)` | 0 | equals the backup count |
| V-13 | Sequences: for the 4 AUTOINCREMENT tables, `sqlite_sequence.seq >= max(id)` and `>= source seq` | true | `seq` equal to the backup |
| V-14 | Sealed values: opened / failed / empty counts equal the `inspect` report; zero failures unless explicitly allowed | per 7.2 | same |
| V-15 | Id range and checksum of `(id, row_hash)` per table (section 5) | equal | same |
| V-16 | FTS: `integrity-check` OK; `SELECT (SELECT count(*) FROM off_products) = (SELECT count(*) FROM off_products_fts)` | 1 | same |
| V-17 | Excluded data: `SELECT count(*) FROM users WHERE email LIKE '%@demo.invalid'` | 0 in target | equals the backup count (Q-M-06 if not 0) |
| V-18 | Unique and partial indexes exist: compare `PRAGMA index_list` and `sqlite_master` index SQL with the baseline | equal | every index of 0057 still there with the same SQL; extra indexes only non-unique (rule 2.3) |
| V-19 | CHECK constraints exist (meal_items XOR, quantity > 0, `at_time` GLOB): compare table SQL | equal | table SQL of 0057 unchanged except appended columns; no trigger and no foreign key added on or to a Go table |
| V-20 | `PRAGMA user_version`/`schema_meta` set, `foreign_keys` enabled on a fresh connection | true | `schema_meta` set, `goose_db_version` still 57, `foreign_keys` on |

### 12.2 Report

`migrate-report.json` (in place) or `import-report.json` (fallback) + a human summary: source file SHA-256, tool version, per-table counts, quarantined ids, flagged passkeys, unopened sealed values, duration per phase, SQLite version. Contains ids, never values. Stored with the backup. A cutover is allowed only with a report whose gates are all green.

### 12.3 Behavioural comparison against the oracle (after the migration)

Structural equality does not prove the app reads the data the same way. After it, both apps run against two copies of the **same** source (Go on a copy of the backup, new app on the migrated copy, or the imported file in the fallback) and the differential suite of `10` section 4 runs read-only: dashboard for each user and the last 4 weeks, shopping list, recipes list with per-serving macros, stats, ingredient search, OFF search golden queries, export JSON. Totals (kcal and macros per day/week) must match **bit-for-bit** (same float operations in the same order, DEF-23) or within the documented epsilon.

### 12.4 Round trip

`migrate` (or `import` in the fallback) then `export-go` then start the Go app on the result, then `verify` the Go-opened file against the source for V tables (checksums) and run the oracle read-only suite. This proves rollback viability (section 15) and catches normalisation that the Go reader dislikes.

## 13. Backup before anything touches data

1. Announce the window. Stop writers: stop the Go container gracefully (SIGTERM, waits for the HTTP drain and closes the DB, so the WAL is checkpointed). Do not copy a live WAL database with a file copy.
2. Take the backup from the stopped state in two forms: (a) a file copy of the data directory including any `-wal`/`-shm` files (after a clean stop they are empty or absent), (b) `VACUUM INTO` of the DB (a consistent single file). The live-system alternative is `VACUUM INTO` only; it is consistent but not a copy of the WAL state.
3. Record SHA-256 of every file; store backup files with mode 0600 on storage that is not the application volume, plus one off-box copy (a procedure for the owner; the tool never uploads anything).
4. **Verify the backup**: open read-only, `integrity_check`, compare row counts with the live DB read just before stop, store counts in `backup-manifest.json`.
5. Save the **environment file and `NUTREEK_SECRET_KEY` separately** (password manager or offline), because backups do not contain them. Without the key the backup's TOTP secrets and plugin tokens are unreadable.
6. Keep the digest and compose file of the pinned 57-level Go image (15.1 step 2a): rollback needs that exact binary. The image of an older release must not be started on a file at 57.
7. `auto_vacuum` state of a `VACUUM INTO` copy is not confirmed by the audit (database.md 7.19): check `PRAGMA auto_vacuum` on the copy; the in-place file keeps its state and the importer sets its own, but it matters if the Go app is restarted on the copy during a rollback.
8. **Retention:** this backup is not part of the rotating backups. It is kept, read-only, at least until Phase A is closed by the owner, then archived (Q-M-01). No boot, migration or prune job deletes it.

## 14. Dry-run procedure

Repeat until two consecutive runs are green and identical in their reports (ignoring timings):

| Step | Action | Output |
|---|---|---|
| D1 | Obtain a backup of the **real** DB (section 13) onto a workstation or CI machine that may hold personal data. Never commit it, never upload it to shared CI. If its goose version is below 57, record the version in the manifest (`inspect` reads it from there into `census.json`), start the pinned 57-level Go image once on the copy (as 15.1 step 2a), stop it, and take the manifest again | backup at 57 + manifest |
| D2 | `inspect` (integrity, FK check, drift, census, sealed readability with the real key) | `inspect-report.json`, `census.json` |
| D3 | Fix findings by owner decision (section 11 table). Repairs are scripts applied to the **copy**; each script is reviewed and kept with the report | repaired copy + script |
| D4 | Migrate a copy of the step 3 backup in place (same-file plan, s3.1); `import` into a new file only as the Option E fallback | migrated copy + `migrate-report.json` |
| D5 | `verify` (V-01..V-20) | gates |
| D6 | Start the new app on the target; run the read-only oracle suite against Go (on the copy) and new (12.3) | diff report |
| D7 | `export-go`, start Go on it, run the same suite again, `verify` (12.4) | round-trip report |
| D8 | Measure: duration per phase, peak disk, peak RSS, size of the new file. This gives the real downtime for the runbook | timings |
| D9 | Failure injection once: kill `migrate` at random points; disk full; missing or wrong manifest. The backup is untouched (checksum compare), the file is either at the old or at a complete new version, restore from the backup succeeds, rerun succeeds. Same for `import` if the fallback is used | chaos report |
| D10 | Repeat from D1 with a fresh backup shortly before the real cutover (data changes daily) | final report |

A synthetic fixture database (generated from the Go demo seed, extended with the nasties listed in `10` section 9 (MG-02): mixed timestamp shapes, FK violations, a hand-made case-duplicate email, non-Monday week, sealed secrets with a test key, passkey rows, big photos) is used in CI so these steps are tested without real data. Real-data dry runs stay local.

## 15. Cutover runbook and rollback

### 15.1 Cutover

| # | Step | Gate |
|---|---|---|
| 1 | Last dry run (D10) green; owner signs the report | all V gates green |
| 2 | Notice to users: planned window, one re-login. Push notifications keep working (subscriptions and VAPID keys stay); only the Option E fallback needs a notice to turn them on again | |
| 2a | Bring the file to goose version 57. Read `goose_db_version`; if it is below 57 (v3.0.0 stops at 0051), stop the running Go app, take a verified copy of the data directory first (section 13 steps 1 to 4, own manifest; it covers rule M1 for this step), then start the **pinned 57-level Go image** (by digest, built from the oracle commit) once on the real file: goose applies the missing migrations at start. If the check fails, put the copy back and start the old image again | goose version is 57, `/healthz` ok, one login works |
| 3 | Stop Go; backup + verify (section 13) | backup manifest equals live counts |
| 4 | In-place path (decided 2026-12-20): `migrate` the real file (forward-only additive migrations, 3.1) + `verify` against the backup. Fallback: `import` + `verify` into a fresh file | all gates green |
| 5 | Start the new stack (app plus `nt-tls`/`nt-native` helper services under the supervisor) on the **same database file** (migrated in place; fallback: the fresh target file) **with the same env contract** (variables in `http-ui.md` 5.1; `NUTREEK_SESSION_KEY` accepted, see `11`) on the same volume path layout and file name. The step 3 backup and the Go image digest take the role of "the original" in step 8 | `/healthz` ok, boot log shows no unreadable sealed values |
| 6 | Smoke script (read-only, then one scripted login with the owner account in a controlled way, then logout) | green |
| 7 | Open to users. Watch the error log and the integrity-check report (and the `import-report` quarantine list only if the Option E fallback was used) | |
| 8 | Keep the step 3 backup and the Go image digest, untouched and read-only, for the whole window | |

Reminders: the Go notifier has a 2-minute window and no catch-up (DEF-31), so reminders due during the downtime are lost exactly as in a Go restart; schedule the window outside typical reminder times.

### 15.2 Rollback tiers

| Tier | Situation | Action | Data loss |
|---|---|---|---|
| R0 | Gates fail in steps 3 or 4 (a failure in step 2a follows its own rollback, 15.1) | restore the step 3 backup if `migrate` had started; restart the pinned 57-level Go image | none |
| R1 | New app fails in steps 5-6 or soon after, with no writes the owner cares about | stop new app; restore the step 3 backup (`restore`, section 13) as the DB file and start Go on it (fallback path: start Go on the pristine original) | writes made on the new app |
| R2 | Problem found in Phase A after real writes | `export-go` from the live file (after a backup of it), verify, start Go on the exported file; everyone logs in again | none (round trip tested) |
| R3 | Phase B has started | restore the newest new-format backup, fix forward. Going back to Go means the Phase A closing snapshot (`export-go` made at sign-off), losing later writes | writes since sign-off |

Closing Phase A requires: owner sign-off, a final `export-go` snapshot, a final backup, a note of the date. The original Go DB is archived (not deleted) for a further period (Q-M-01).

Plan, not tested: no component of this runbook has been exercised yet. D1-D10 are the test.

## 16. Open questions (owner decisions and unknowns)

| ID | Question | Default proposed here |
|---|---|---|
| Q-M-01 | Length of the compat window and archive period for the original DB | 30 days / 90 days |
| Q-M-02 | Quarantine vs abort vs placeholder for orphan rows (section 11) | abort, decide per case |
| Q-M-03 | New FK policy for DEF-02 (`ingredients.created_by`), DEF-03 (recipes in nutritionist items), DEF-04 (templates in use), DEF-05 (public recipe delete cascading into other users' plans) | SET NULL for created_by; block with explicit error for the others; applied in Phase B (after the compatibility window), not in Phase A, so the step 3 backup stays restorable by the Go app |
| Q-M-04 | Are passkeys in use today and how many rows? (If none, passkey import risk is moot) | unknown, census answers |
| Q-M-05 | Are there other users than the owner, and do they need an advance notice | unknown |
| Q-M-06 | Can the production DB contain demo tables or `@demo.invalid` users? (audit says no) | abort if both appear |
| Q-M-07 | `synchronous=NORMAL` (parity) or FULL (no committed-transaction loss on power failure) | NORMAL, configurable |
| Q-M-08 | Is a Go release newer than the audited one running in production (schema drift)? | drift check decides |
| Q-M-09 | Deployment architecture (ARM hosts?) `03` assumes x86-64 only | ANSWERED 2026-12-20 (OQ-01, OQ-02): x86-64 only; the owner runs no ARM host and the Go arm64 image is not needed |

Unverified assumptions this document depends on: envelope of `user_2fa.totp_secret` (U-03), text format of Go-written timestamps (U-29), shape of `passkeys.credential` JSON, whether `PRAGMA foreign_key_check` is clean in production (U-31), `auto_vacuum` retained by `VACUUM INTO` (database.md 7.19). Each has a step above that turns it into a fact before the real cutover.
