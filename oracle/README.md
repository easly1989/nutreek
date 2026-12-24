# Oracle tooling

The Go application is the behavioural oracle for the rewrite (`docs/porting-plan/10`). These
tools run it, inside the `nutreek` Go module so they can import `internal/...`.

## The pin

| | |
|---|---|
| Commit | `3ed29a0fee91302b8a38c9f21977414befd27dd6` |
| Image | `ghcr.io/easly1989/nutreek@sha256:f35648bdb6da0e4a0bc7a7727fce8d40a892ce2ac829dc05af80dd63d0347d44` |
| amd64 manifest | `sha256:33d9c418852e1d490ee0adad1cc4197fbcc4114819d04a130bc88f428a847011` |
| Vectors | Go 1.27.5, `GOARCH=amd64`, `GOAMD64=v1` (no fused multiply-add) |

The generator compiles against the tree it sits in. Before generating, check that the product
code is the pinned one (of `internal/web` only the number and date formats count):

```bash
git diff --stat 3ed29a0 -- internal go.mod go.sum ':!internal/web' ':!internal/i18n/locales' ':!*_test.go'   # must print nothing
git diff --stat 3ed29a0 -- internal/web/format.go internal/web/render.go            # the same
```

## Changed after the pin

easly1989/nutreek#394 made the outbound address guard stricter and gave recipe import the same one. `recipeimport.isBlockedIP.jsonl` and `notify.publicOnly.jsonl` keep the answers of the pinned commit: the rewrite must not copy them (`contract/deviations.md`, DV-17). The sample test skips these two files.

`after-pin/notify.publicOnly.jsonl` has the answers of `main` at `054095b`, for the same addresses: the ones the rewrite follows. It was written by copying `oracle/gen` into that tree (`git archive`) and running it there with `--seed 1 --n 10`. Once `main` is merged here, the sample test compares the guard with it.

`i18n.T.jsonl` follows the catalogs, which may change after the pin. The sample asks for three texts only: write it again if one of them changes. Larger sets have them all.

## Vectors: `gen`

```bash
go run ./oracle/gen --seed 1 --out <dir>            # 1000 random cases per function, about 72 MB
go run ./oracle/gen --seed 1 --n 10 --out oracle/samples   # the committed sample
go test ./oracle/...                                # two runs, same bytes as the sample
```

The generator refuses a build other than `GOARCH=amd64 GOAMD64=v1`. The test fails when the
committed sample is stale or has a file no function writes; it is skipped without IPv6.

`--n` sets the random cases per function; the hand-written edge cases come first and are always
there. Size grows with `--n` (about 72 KB per case over all functions), so keep big sets out of
the repository.

One `<function>.jsonl` per function, one object per line, keys sorted:

```json
{"err":null,"fn":"macros.Grams","in":{"ingredient":null,"quantity":"0x4000000000000000","unit":"pz"},"out":"0x4000000000000000"}
```

- Floats are `math.Float64bits` as hex. NaN appears with two bit patterns (`7ff8000000000001`
  from Go's `math.NaN()`, `fff8000000000000` from amd64 arithmetic): the consumer must decide
  whether to compare NaN bits or only NaN-ness.
- Struct values use the Go field names. A field that is nil, `""` or the zero time is left
  out: a missing key means the zero value.
- Integers are JSON numbers. Planner seeds use the whole `int64` range: parse them as `i64`,
  not as a float.
- `err` is an error class (`not_found`, `decode`, `upstream`), never a message.
- `out` of a map keyed by id (`household.Person.Needs`) has the ids as strings.

### Covered

Macros (all of `internal/macros`, including pieces, adherence and replacement ranking), workout
kcal, BMI, BMR, TDEE, protein weight, macro bars, adaptive estimator and weight interpolation,
planner with seed, household scaling and needs, `Subscription.IsActive`, `HasFeature` (the full
table on a throwaway SQLite file), barcode, unit weight, OFF parsing and plausibility (through
`GetByBarcode` with a canned transport), release versions and `newer` (through `Check` against a
local server), both SSRF predicates (the push/stores dial guard through a UDP connect, which
sends nothing; the recipe importer through literal addresses and a canned transport), the display
formats (through a template of ours on the page renderer), `ParseFloat`, dates, times of day,
`db.MondayOf`, the times the SQLite driver reads, translations with their plurals and
`Accept-Language`.

The rules of P06, in `rules.go` and `world.go`: the shopping list (generation with people and
merges, merge of two rows, check before shopping, the view with its order, groups, similar rows,
shares and prices), the planner week, the TDEE report, statistics, `weightTrend`, reminders and
quiet hours, ingredient edits and their "aligned" flag, imported names and brands, reconciler
words, the search query, delta chain, bootstrap reason, photo addresses and sizes, plugin
addresses and answers, recipe pages, HTML entities, household names, the demo's next night.
Unexported functions are reached with `go:linkname` (`private.go`), so `internal/` stays as it
is; the few types copied there must follow the originals.

### Not covered

| What | Why |
|---|---|
| `profile.AgeFromBirthYear` | reads the clock. `CanComputeIndices` uses only birth years whose answer is stable for decades |
| Coach effective plan (R-22), `goalKcalFor`, `waterTargetFor`, rate limiter | bound to HTTP and the database; the pure part has unit tests in Rust |
| Mailer, TOTP | for the phases that port them |
| Numbers of the API and of the profile form (`specs/formats.md` section 3) | unexported, for the phases that port those pages |
| Go constants as bit patterns (doc 05 s6.1) | not written yet |

### Not reproducible

- `app.buildStatsView` has at most 20,000 kcal per week. Past 2^63 Go's `num` prints a double
  minus, which the rewrite does not copy (DV-25).
- Anything that reads the clock or `crypto/rand` (sessions, tokens, sealed boxes, demo names).
- `ShoppingLists.Generate` adds merged rows in Go map order, so with three or more rows merged
  into one the last bits can differ between two runs (DV-16). The vectors have no such merge.
- Vectors from another architecture or `GOAMD64` level: the generator refuses to run.

## Recordings: `escape`, `language`, `router`, `rows`, `sealed`, `services`, `zone`

What `html/template`, chi, `stores.Box` and `time.Date` answer, for the Rust tests: `go test ./oracle/<name>` checks the committed JSON, `-update` writes it again. `rows` holds rows written by the repositories of `internal/db`, and what they read back. `services` sends requests to the whole app on a small made-up database and records the rows each one changes: the scenarios of the services of `nutreek-store` (`tests/go_states.rs`). `sealed` also opens in Go what Rust sealed; `language` writes the Rust table of the language, script and region codes that Go knows. Notes in [docs/porting-plan/spikes](../docs/porting-plan/spikes).

## Smoke test: `smoke`

`smoke/smoke.sh <base URL> [logins file]` signs in and opens a signed-in page. With the logins
file written by `perf/gen` it uses the first user of the snapshot; without it, it first registers
a fictional account on an empty instance. A POST needs the CSRF token of the form and an
`Origin` (or `Referer`) header. To run it against a binary built from the pin:

```bash
export NUTREEK_ENV=prod NUTREEK_SESSION_KEY=$(openssl rand -hex 32) NUTREEK_DB_PATH=<empty dir>/nutreek.db
export NUTREEK_OFF_SYNC_ENABLED=false NUTREEK_RECONCILE_ENABLED=false NUTREEK_UPDATE_CHECK=false
./nutreek &                      # OFF sync is on by default and downloads the whole OFF dump
bash oracle/smoke/smoke.sh http://localhost:8080
```

`.github/workflows/oracle-smoke.yml` runs it against the pinned image on a small `perf/gen`
snapshot, on pull requests that change `oracle/smoke/`, `perf/gen/` or the workflow itself. The manual trigger (`workflow_dispatch`) is
available only once the file is on the default branch.

## Notes and patches

- `notes/s-t2-clock.md`: clock reads in the oracle and how to fake them.
- `notes/s-t6-baseline.md`: state of the `internal/app` and `internal/db` suites at the pin.
- `patches/go-time-fake-now.patch`: patch to the Go toolchain's `time.Now`, not to the product.
