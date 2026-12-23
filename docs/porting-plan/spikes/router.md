# S11: axum against chi

**Verdict: axum fits.** Routing equals chi on all 237 routes after three adaptations; time limits need our own accept loop.

## Evidence
- `go test ./oracle/router` records what chi and the app's middleware answer: 1028 requests on the routes of `contract/routes.tsv`, 28 on compression, `Vary` and panics. The handlers are stand-ins.
- `cargo test -p nutreek-web --test router` gets the same from axum, except the differences below. `--test timeouts` is a real server with slow clients. Each limit was removed once: its tests fail.

## What P09 must do (the code is in the two tests)
- **Trailing slash**: strip one before the router (`strip_slash`). A layer added to the router runs too late.
- **A name beside a parameter**: chi sends `POST /ingredients/search` to `POST /ingredients/{id}`, axum answers 405. Six such pairs; `routes()` registers them. The regular expression of `/settings/{section}` becomes six names.
- **`/api/v1`**: set the fallback inside the nested router, or an unknown path skips the token check.
- **Panic**: `CatchPanicLayer` innermost, so that the 500 keeps the security headers; the body is empty as in Go. A panic in a layer outside it closes the connection: add a second one around everything.
- **`Vary`**: use `append`; Go sends `Cookie` twice.
- **Compression**: the test has two types, the app six: take the list of `router.go`.
- **Range**: Go does not compress an answer to a `Range` request; not covered here.
- **Time limits**: `axum::serve` has none. Use hyper's `header_read_timeout` (also the idle limit), `RequestBodyTimeoutLayer` and a write limit (`tokio-io-timeout`). They do not limit a slow handler. Go has only the 10 s for the header, so any other value is new (DV-11). Keeping those 10 s with 120 s idle needs an idle timer of our own, since hyper has one value for both.

## Deviations, accepted by the owner on 2026-12-23
| Difference | Go | Rust | Why |
|---|---|---|---|
| `HEAD` on a `GET` route | 405 | as `GET`, no body | accept: it is what HTTP asks |
| `HEAD` in `Allow` | absent | present | follows from the first |
| `Allow` on a 401 of `/api/v1` with the wrong method | absent | present | accept |
| `Vary: Accept-Encoding` on text sent uncompressed | absent | present | accept: right for caches |
| `Accept-Encoding: gzip;q=0` / `*` | gzip / plain | plain / gzip | accept: right |
| `deflate` alone | deflate | plain | accept |
| `%2F` or `%41` in a parameter | left as sent | decoded | accept; ids are numbers, P09 checks the text keys |
| Limits on body, idle and write | none | to choose | DV-11: 30 s, 120 s and 30 s |

Only CI can prove the arm64 half. These notes were written on Windows, amd64, MSVC, without Docker.
