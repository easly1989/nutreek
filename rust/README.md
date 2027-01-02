# Nutreek in Rust

The rewrite of [the roadmap](../docs/porting-plan/12-implementation-roadmap.md), in progress. The
binary starts in one of two ways:

- **The server** (P09): the variables of [env-vars.md](../docs/env-vars.md), every route behind its
  guards, `/api/v1`, backups, registration, sign-in with a password and a second step (authenticator
  app, code by email or recovery code), with a passkey or with an OpenID Connect provider, the settings
  of the first two, and a new password through a link by email. The provider makes accounts only with
  `NUTREEK_OIDC_AUTO_CREATE=true`, whatever `NUTREEK_REGISTRATION_OPEN` says. Of P11 there are the You
  page, the index of Settings and its sections for appearance, meal times, lists and the app, and the
  week: its page, the card of a day, meals and reminders (added, moved in time, ordered, removed), the
  food of the meals (searched, added, eaten instead, changed, moved, replaced, shared with the
  household), the water and the workouts (with `GET /api/v1/activities`), the ways to fill it or empty
  it whole (from a template, the week before or the nutrition plan), its CSV file, out and in, and the
  guided tour; the pages of a template and the export of the user's data; the statistics, with the
  measured expenditure as the calorie goal, and the people of the household; the nutrition plan, with the
  variations of each meal and their foods, or the one a coach gave, to read only; the
  shopping list: its page, the state, the quantity and the order of its rows, the items added by hand
  or copied from past weeks, the rows merged and the check before shopping; and the library: the
  ingredients (the list with its search and filters, making and changing one, moving its uses to
  another, the categories) and the recipes (the list, making, changing, copying and deleting them, and
  their ingredients added, changed, replaced and removed). The search of the food reads only the local
  copy of OpenFoodFacts: the live lookup of a barcode, the shops, the button "Import" of the library,
  the photos of the recipes and their import from an address come with P13 (DV-138, DV-170, DV-191), and
  until then no prices are refreshed (DV-168). What is not built answers 501, as do the other pages after
  the sign-in.
  It creates its database; one of the Go app is refused until `nutreek-migrate` (P14) has backed it up
  and migrated it.
- **The walking skeleton** (P04a), with `NUTREEK_USER_ID`: the Today page of that user, read only, on
  the SQLite file of the Go app, for `compare.py`. **No sign-in**: whoever reaches the port sees it,
  so keep it on loopback and never on real data. Refused with `NUTREEK_ENV=prod`.

Flags: `-healthcheck`, `-version` and `--allow-unreadable-sealed`, which starts although
`NUTREEK_SECRET_KEY` does not open every sealed secret of the database.

| Crate | What it holds |
|---|---|
| `nutreek-domain` | the rules, number and date formats, readers of typed text, translations (embedded from `internal/`), sealed secrets and the address guard, checked on the vectors of `oracle/samples` |
| `nutreek-store` | the SQLite file: connections, migrations, backup, the queries of every table and the services on top of them (`planning`, `shopping_plan`, `onboarding`, `report`, `export`, `features`), each one transaction. The page still uses the read-only connection of `src/skeleton.rs` |
| `nutreek-web` | the server: limits, routes and guards, the API, templates and `/static` (embedded from `internal/`); `egress`, the only way out to other machines, with `mail`, which sends through it, and `oidc`, which asks the sign-in provider |
| `nutreek` | the binary: configuration, start, backups and shutdown |

```bash
cd rust && cargo test                 # NUTREEK_VECTORS=<dir> for a bigger set of oracle/gen
python3 rust/compare.py               # the same pages from Go and from Rust, compared
python3 rust/compare.py --shard 2     # one of the parts CI runs side by side (SHARDS in the script)
python3 rust/roundtrip.py             # a database written by Go, then Rust, then Go
node rust/a11y/check.mjs <address>    # axe on the pages of a server with an empty database (after `npm ci`)
```

The checks of P04b have a note each in [spikes](../docs/porting-plan/spikes).

To open the page (`make tailwind` first, for the styles):

```bash
day=$(date +%F)
go run ./perf/gen --seed 1 --now "$day" --out <dir>/nutreek.db --secrets <dir outside the repository>/users.tsv
cd rust && NUTREEK_DB_PATH=<dir>/nutreek.db NUTREEK_USER_ID=1 cargo run --release   # http://127.0.0.1:8080
```

Or in a container. SQLite keeps an index next to a WAL file even to read it: the directory must be
writable by user 65532.

```bash
docker build -f rust/Dockerfile -t nutreek-rust .
docker run --rm -p 127.0.0.1:8080:8080 -v <dir>:/data -e NUTREEK_ENV=dev -e NUTREEK_USER_ID=1 nutreek-rust
```
