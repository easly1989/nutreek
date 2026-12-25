# Spec: external data, import, photo, mail, updates, demo, jobs (05 s3.9, s3.12; R-24..R-37)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`, `off/` = `internal/off/`, `stores/` = `internal/stores/`.

## R-24 Outbound guards: three implementations

| Path | Check | When | Redirects | Limits |
|---|---|---|---|---|
| Push | list in notifications.md | at connect, on the resolved address | none | 5 s (`cmd/nutreek/main.go:255`) |
| Store plugins | same client; with `NUTREEK_STORES_ALLOW_PRIVATE` **no address check at all** | at connect | none | 6 s, 1 MiB (more -> error) |
| Recipe import (`internal/recipeimport/fetch.go`) | http/https; every address of the name must not be loopback, private, link-local, unspecified | **before** the request (DNS can change in between) | each target checked again; the 5th redirect is refused (`:41`) | 10 s, 5 MiB (**cut silently**), status must be 200 |

The import guard does not cover 100.64/10, multicast beyond link-local, benchmarking, NAT64 or reserved ranges. The target closes the window by connecting to the checked address; using the push list for all three is stricter and is a deviation to record.
The logged address of a failed import is the text the user typed (`app/recipes_handlers.go:250`).

## R-25 Store plugins (`stores/stores.go`)

**Address** (`:106-113`): trimmed; https, or http only with allow-private; host; no user info, query or fragment; <= 300 bytes; trailing slashes removed.

**Calls**: GET `/search?q=`, `/product?id=`, `/availability?id=..&id=..` (20 ids per call) with `Authorization: Bearer`. Status must be 200.

**Product** (`:246-275`):

| Field | Rule, else |
|---|---|
| id | trimmed, 1..200 bytes, else product refused |
| name | trimmed, cut to 200 characters; empty -> refused |
| brand | cut to 100 |
| currency | cut to 3, upper case, empty -> `EUR` |
| available | missing -> true |
| size | unit `g`, `ml`, `pz` and 0.001..1e6, else no size |
| price | 0..100000, `int(round(v*100))` cents, else no price |
| piece weight | 0.1..5000, else none |
| nutrition | all four present; kcal 0..1000, macros 0..100; else no nutrition |
| fiber, sugars, saturated fat, sodium | 0..100, else dropped one by one |

All bounds inclusive. Search drops refused products and those without nutrition, stops at 20. `/product` must answer the same id.

**Built-in stores** run in process with address `builtin://<id>`; a panic there is caught and becomes an error.

**App rules**: at most 5 plugins, built-ins included (`db/stores.go:19,170`); name 1..60 characters; token <= 500 bytes; needs `NUTREEK_SECRET_KEY` except for built-ins; changing the address needs a new token (`app/stores_handlers.go:144-153`).

| Action | Time limit | Notes |
|---|---|---|
| Search | 5 s per source, in parallel | results in the user's source order; a failure is a warning line (`app/stores_search.go:63-109`) |
| Import | 8 s | already linked -> that ingredient. Else ask the plugin again (form data is never trusted), create a local ingredient, unit ml if the size is ml else g, link it. One at a time per process (`:119-190`) |
| Test | 8 s | searches "pasta" |
| Refresh prices | 8 s per plugin, one after the other, order random | flash: updated / partial / failed names (`app/stores_handlers.go:266-336`) |

Every import error gives the same text: a network error would tell what the server can reach.

## R-26 Price estimate (`stores/estimate.go:9-22`)

1. `need <= 0` or `size <= 0` -> none.
2. Same unit -> go on. Size in `pz` and piece weight > 0 -> `need /= weight`. Else none.
3. `packs = max(1, int(ceil(need/size - 1e-9)))`; `total = packs * price_cents`.

## R-27 Secret envelope

auth.md section 11.

## R-28 Open Food Facts product (`off/types.go:179-400`)

**Nutrient lookup**, `grams(name)`:
1. `<name>_100g`; if missing, and only if the product's "per" is empty, `100g` or `100ml`, the bare `<name>`.
2. If the newer aggregated set per 100 g/ml exists, its value wins nutrient by nutrient (mg `/1000`, µg `/1e6`).
3. kcal: `energy-kcal`, else `energy / 4.184`.
4. A value may be a number or a text number; `null` is missing. Text goes through `ParseFloat`, so `"NaN"` and `"Inf"` would be read as such (from the function's rules; not run).

**Complete** = all four found, `kcal <= 900`, `p+c+f <= 105`. **No lower bound**: negatives pass (the new app refuses them, DV-67). NaN fails the comparisons, so it is not complete.

| Helper | Rule |
|---|---|
| Piece weight from "quantity" | `6 x 25 g` -> 25 first, then `150 g`; comma or dot; only `g`; > 0 |
| Serving | `serving_quantity` if the unit is empty, `g`, `ml` and `0 < v <= 1000`; else the first `<n> g|ml` in `serving_size`, same range |
| Front image | languages `it`, `en`, then alphabetical; code of 2-3 lower-case letters; size 200; revision > 0 |
| Image address | digits only; under 13 left-padded with zeros; `NNN/NNN/NNN/rest/front_<lang>.<rev>.200.jpg` |
| Thumbnail filter | https, no user info, no port, path `/images/`; the old static host is rewritten to the images host; anything else -> empty |
| Brand | text before the first comma, spaces and tabs trimmed |

## R-29 Search and barcode (`off/client.go`, `off/barcode.go`)

**Match text**: split on everything that is not a letter or digit; each word `"word"*`; joined by a space (AND). No words -> no result.
**Query**: only complete products; rank `bm25(0, 1, 1, 0.5)`; one row per (lower(name), brand, four macros), the best-ranked; order by rank; 20 rows. Ties have no second key: compare as sets.

**Barcode** (`barcode.go:16-47`): remove white space; 8, 12 or 13 digits; 12 gets a leading `0`; weights 3,1 from the right; check digit `(10 - sum%10)%10`.

| Caller | Normalises? |
|---|---|
| Ingredient search (`app/ingredients_handlers.go:643`), quick form (`app/quick_handlers.go:41,91`) | yes |
| Import from page and from picker (`app/ingredients_handlers.go:1016,1091`) | only trims |

**Lookup** `FindByBarcode(code, live)`: local copy if complete or `live` is false; else the live API (the text goes into the path percent-encoded). 404 or status 0 -> not found; anything else -> unavailable.
Page import uses the live API only (404 / 502). Picker import falls back to the local copy when the API is unreachable, and returns an existing ingredient with that barcode without checking visibility at that step (`:1090-1145`).

## R-30 Dump sync (`off/bootstrap.go`, `off/delta.go`, `off/dump.go`, `off/sync_scheduler.go`)

The audit text for this rule was compared with the code and is right. Pinned values:

| Item | Value |
|---|---|
| Parser version | 2; a different stored version forces a bootstrap |
| Bootstrap also when | never done, older than 30 days, or deltas do not reach back |
| Refused | more than 1% malformed rows; zero products or no date; staged < 80% of current when current > 1000 |
| Batch, swap | 1000 rows; 5000 rows per transaction with 100 ms between |
| High-water mark | newest `last_modified_t` of any country, never later than now |
| Line limit (delta) | 4 MiB |
| Kept products | country tag `en:italy` and a name; a delta deletes the others |
| Micronutrients | not stored in the local copy |

`pendingDeltas(index, hw)` (`delta.go:59-75`): sort by `from`; `reach = hw`; skip `to <= reach`; `from > reach` -> gap; else take it and `reach = to`. An empty result without a gap means up to date.
If a gap is still there right after a bootstrap, the sync does not bootstrap again: it applies the index from its oldest delta and logs that the changes in between are missing (`off/dump.go:171-181`).

**Scheduler**: check at start, then every hour; sync when the last success is older than the interval (24 h by default), missing, or from another parser version. A failure is retried at the next hour, without back-off. One sync at a time per process.
If the delta index cannot be read just after a good bootstrap, the sync is an error, and the next hour continues with deltas.

## R-31 Reconciler (`off/reconciler.go:41-204`)

1. Up to 50 hand-made ingredients, not superseded, **without a barcode**, not checked for 7 days; never-checked first, then oldest, then id (`db/ingredients.go:410-430`).
2. Words: lower case, split on space, tab, `, . - / (`; **>= 4 bytes** (an accented letter counts 2); minus the stop words (`:146-150`).
3. No words -> no match. Search with the first two (or the one).
4. First result, in rank order, that is complete, shares a whole word, and has the same brand ignoring case when both have one. **Macros are not compared** (the new app compares them, DV-66).
5. Match -> create the ingredient without an author, or take the existing one with that barcode; mark the local one superseded. No match -> only the check date moves. Search error -> date not moved.

The first run is one interval after start. Defect: a generic name can be replaced by a product with different macros (the new app: DV-66). Replacing is a pointer (`superseded_by`): old rows keep the old ingredient.

## R-32 Imported name and "aligned" flag (derived from code)

**Name** (`db/ingredient_normalize.go:21-34`), in this order:
1. split on Unicode white space, join with one space;
2. trim from the end any of `space , ; : - .`;
3. if there are >= 4 letters and none is lower case -> lower case (letters without case count, so a name in such a script passes through unchanged);
4. first character upper case;
5. cut to 200 characters (may leave a trailing space).

**Brand** (`:39-49`): text before the first comma, spaces collapsed; empty -> none.

**Aligned** (`db/ingredients.go:101-120`): set to 1 only by an import; on edit it stays 1 only if it was 1 and nothing changed: name, brand (none = empty), unit equal; `|old - new| < 0.01` for kcal, macros and piece weight, `< 0.0005` for the four micronutrients; both missing = equal, one missing = changed. It never comes back on. The default quantity is not compared.

**Piece weight removed** (`:89-100`), same transaction, before the edit: every row in `pz` of that ingredient in `recipe_ingredients`, `meal_items`, `nutritionist_meal_items`, of **any user**, becomes `quantity * old weight` with the ingredient's new unit. Hand-set household quantities are not converted (quirk). Cheat items have no unit.

**Units**: micronutrients are grams per 100 g or ml, sodium included (`db/ingredients.go:105`).

## R-33 Recipe page (`internal/recipeimport/recipeimport.go`)

1. Every `<script type="application/ld+json">`, in order (regular expression, any case, either quote).
2. JSON as is, else after HTML unescape; else skip the block.
3. First object whose `@type` is or contains `Recipe` (any case); arrays are walked; objects only through `@graph`.
4. Name and description: text, or first non-blank text of an array; trimmed. Ingredients: `recipeIngredient`, else `ingredients`.
5. Servings: number -> truncated toward zero; text -> first run of digits; array -> first item > 0; else 0.

The page form uses servings only when > 0, else `1` (`app/recipes_handlers.go:275-278`), so a negative value never leaves the parser. Name cut to 200, description to 2000. Every failure answers 200 with a message.

## R-34 Photo (`internal/photo/photo.go`, `app/recipe_photo_handlers.go`)

1. Header only: JPEG or PNG, sides > 0, `w*h <= 16,000,000`.
2. One picture decoded at a time per process; waiting ends with the request.
3. `fit` to 1200: unchanged if both sides fit; `w >= h`: `(1200, max(1, (h*1200 + w/2)/w))`; else mirrored. Integer division.
4. Box filter: destination `i` of `n` averages source `[i*m/n, (i+1)*m/n)`, at least one pixel; 16-bit premultiplied sums over white; `(sum + white)/count >> 8`.
5. Thumbnail 160x160 from the centred square of the **resized** picture.
6. JPEG quality 82. Bytes depend on Go's encoder: compare decoded pixels with a tolerance, never bytes.

EXIF orientation is dropped today; OQ-24 recommends applying it (open, not decided). If the owner accepts, the order must be decode, rotate, fit. Metadata is always removed.

HTTP: body limit 10 MiB + 64 KiB applied before the CSRF check (the rewrite: only with a session, else 1 MiB, DV-44); too large 413, bad picture 422; script calls get text and 204. The tag is the first 8 bytes of the photo's SHA-256 in hex (`db/recipe_photos.go:21-27`), shared by the thumbnail; `?v=<tag>` -> cached 1 year, immutable; else private, no-cache.

## R-35 Update check (`internal/updates/updates.go`)

- Active = allowed by the environment, not turned off (`update_check` = `0`), and the build is a release.
- 1 minute after start, then every 24 h; 15 s limit; the answer is in memory only; an error hides the previous answer. Turning it on checks at once.
- `parse`: needs the leading `v`; cut at the first `-` or `+`; exactly three `Atoi` parts (leading zeros accepted). A sign cannot survive the cut: `v1.-2.3` becomes `1.` and is refused.
- `newer(a, b)`: numbers compared in order; if equal, true only when `b` has a pre-release and `a` has not. `rc1` and `rc2` are never newer than each other.

## R-36 Mail (`internal/mailer/mailer.go`)

- Settings: host, port 1..65535, mode `starttls` / `tls` / `none`, valid sender.
- Subject with CR or LF -> refused. Addresses are parsed and written again by the library.
- Connect 15 s, whole conversation 30 s or the caller's deadline; TLS 1.2+; `starttls` mode fails if the server does not offer it, never falls back.
- PLAIN login only when a user is set; the library refuses it on a clear connection that is not local.
- Two parts, text then HTML, quoted-printable; random 12-byte boundary, also in the Message-ID. One message per connection, no retry.

## R-37 Demo (`internal/demo/`)

| Setting | Default |
|---|---|
| Idle life | 2 h |
| Users | 200 |
| Starts per address per hour | 10 |
| Body | 1 MiB |
| Own ingredients, recipes per user | 300, 100 |

- A value that is not a positive number stops the start (`demo.go:77-109`).
- `Prepare` refuses a database with any user outside the demo's mail domain, **before** writing (`:116-140`).
- Three entries: plan, coach (four people), client. All in one transaction.
- Purge: groups with `last_seen < now - idle - 1 min`, every 5 minutes; everything at 03:00 UTC, sessions included.
- Purge order in one transaction: forget the author of the ingredients, delete the users in one statement, delete ingredients nobody uses (repeat while something goes), delete the groups.
- At the user limit: 503. At an ingredient or recipe limit: flash and redirect, or 403 with `HX-Redirect`.

The first two purge steps are the working model for DV-04: outside the demo, deleting a user with own ingredients fails (run: foreign key error).

## Deletions that fail today (run on a scratch database)

| Action | Result |
|---|---|
| Recipe used in a nutrition plan | CHECK error -> 500 (`SET NULL` breaks "exactly one") |
| Recipe used in a **cheat meal** | foreign key error -> 500. DV-05 now refuses it with a message |
| Recipe used in a planned meal | works; the rows disappear from the week |
| Template applied to a week | foreign key error -> 500 |
| User with own ingredients | foreign key error -> 500 |
| User with all of the other cases, no own ingredient | works |

Not run: a user whose public recipe is in someone else's cheat meal or plan; the same constraints should refuse it.

## Jobs (05 s3.12)

| Job | First run | Every | On failure |
|---|---|---|---|
| Reminders | 1 min | 1 min | lost |
| OFF sync check | at start | 1 h | next hour |
| Reconciler | one interval | interval | next run |
| Update check | 1 min | 24 h | next day |
| Backup (`cmd/nutreek/main.go:314-337`) | one interval | interval | logged; then the next interval |
| Demo purge | see R-37 | 5 min, 03:00 UTC | logged |

All stop with the process; none is saved.

## Open points

1. Decided: DV-05 names "recipe used in a cheat meal".
2. Decided: DV-17, one address guard for the three outbound paths.
3. Runtime: real store plugins, a real mail server and the real dump were not contacted.
