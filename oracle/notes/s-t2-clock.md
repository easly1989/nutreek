# S-T2: a fake clock for the oracle

At commit `3ed29a0`, non-test Go code (`cmd/`, `internal/`).

## Clock reads

58 lines call `time.Now()`. Also one injectable value (`updates.Service.now`) and the test
helper `sso/ssotest` (not counted). `cmd/` has none.

| Package | Calls | Absolute date in output | Stored or decides an outcome | Duration only | Demo only |
|---|---|---|---|---|---|
| `app` | 35 | 12 | 18 | 5 | |
| `off` | 10 | | 7 | 3 | |
| `demo` | 8 | | | | 8 |
| `db` | 2 | | 2 | | |
| `mailer` | 2 | 1 | | 1 | |
| `profile` | 1 | 1 | | | |
| Total | 58 | 14 | 27 | 9 | 8 |

- Absolute date: current week of dashboard, API, stats, onboarding and shopping; today in the
  plan and weight pages; age; export date, range and file name; admin panel; mail `Date`.
- Stored or decides: reset, 2FA, passkey and SSO expiry, lock and TOTP step, merge undo,
  subscription expiry, OFF sync and reconciler timestamps.
- Duration only: feature cache, request log, rate limiter, seen-list, job timings, SMTP deadline.

## What a Go fake clock does not reach

- **SQLite's own clock**: `CURRENT_TIMESTAMP` in 29 places in the migrations (column defaults
  among them) and in 16 statements in `internal/db`, plus `datetime('now', '-2 days')`. Rendered
  from it: user creation date (admin), API token created and last used, the JSON export. A Go
  time compared with such a column is off by fake minus real (reconciler threshold against
  `last_verified_at`, demo purge cutoff against `last_seen_at`).
- **The session store**: scs `sqlite3store` writes `expiry` from the Go clock (now plus the 7-day
  idle timeout) and reads it with `julianday('now')`, SQLite's real clock. **A fake date more
  than 7 days in the past signs everyone out at once**: login answers 303 and the next request
  is signed out. No client can work around it.
- **The client**: the same cookie's `Expires` comes from the server clock, so a browser drops it
  when the fake date is far in the past.

Library reads through `time.Now` (scs, nosurf) do follow a `time.Now` patch.

## Recommendation

Do not refactor the 58 call sites: it changes the product being measured, touches about 25
files, and still misses scs and SQLite. `libfaketime` cannot hook a static Go binary.

Patch the toolchain's `time.Now` with a build overlay: `patches/go-time-fake-now.patch`, 20
added lines in `time/time.go`, no product file. `NUTREEK_FAKE_NOW=<unix seconds>` sets the start
date; the clock then runs normally, so durations and timers are unaffected.

```bash
o=$(mktemp -d) && mkdir "$o/time" && cp "$(go env GOROOT)/src/time/time.go" "$o/time/"
patch -p1 -d "$o" < oracle/patches/go-time-fake-now.patch
printf '{"Replace":{"%s":"%s"}}' "$(go env GOROOT)/src/time/time.go" "$o/time/time.go" > "$o/overlay.json"
go build -overlay "$o/overlay.json" ./cmd/nutreek
```

(On Windows both paths in the JSON must be Windows paths with forward slashes.)

Tried on windows/amd64 with Go 1.27.5: `time.Now` and `time.Since`
follow the fake date; `CURRENT_TIMESTAMP`, `datetime('now')` and column defaults **stay on the
real clock**. Not tried on Linux, where `modernc.org/libc` may read time differently.

`smoke/smoke.sh` against a server built this way, by fake date relative to the real one:

| Fake date | Result |
|---|---|
| +30 days | pass |
| -3 and -6 days | pass |
| -8 and -30 days | fails at the signed-in page: 303 to `/login` |

Cost and limits:

- The harness builds the oracle from the pinned commit. The published image cannot be used for
  clock-sensitive scenarios.
- The patch is tied to the Go version and must be re-checked on a toolchain change.
- Fake dates must be in the future, or less than 7 days back. A fixed date such as the
  `clock: 2026-03-04` example of doc 10 s2.2 stops working a week after it passes.
- SQL timestamps need the normaliser (`created_at` handling of doc 10 s4.4), for both apps.
