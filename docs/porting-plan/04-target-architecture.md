# 04 - Target architecture: Nutreek in Rust

Status: rewritten on 2026-12-22 for the decision in `15-decision-rust.md`, which wins over this page. Nothing here is built yet. A statement about a third-party crate marked **(P04)** is to confirm in P04.

Inputs: `01` (audit), `02` (features F-001..F-050, rules R-01..R-39), `specs/` (behaviour of the Go app at `3ed29a0`; what changed since is in `specs/README.md`), `contract/` (routes, deviations). Related: `05` domain core, `09` data, `10` parity tests, `11` security.

Ids are stable because other documents cite them. An id marked *withdrawn* is not reused.

## 0. Platform facts

R-F1 to R-F9 (facts about the earlier platform) are withdrawn. What matters now:

- Stable Rust, pinned in `rust-toolchain.toml`.
- A panic unwinds. The release profile must not set `panic = "abort"`: Go answers a panic with 500 and an empty body and goes on serving, and so must the new app (D-10).
- `f64` arithmetic is IEEE binary64 and the compiler does not fuse `x*y + z` by itself. Go may fuse on arm64 (`05` s6.1).
- SQLite is C code in the app's process, compiled in by `rusqlite`.

## 1. Decisions

### D-01 One program
One Rust binary, no helper services, no sidecars. All libraries run in the app's process, image decoders and SQLite included; `11` s2.1 lists what that costs. `nutreek-domain` forbids `unsafe`; any `unsafe` in the other crates of the workspace is listed with its reason.

### D-02 Persistence: SQLite, existing file, in place
Decided (OQ-40, OQ-41). `rusqlite` with bundled SQLite (FTS5), hand-written SQL, the same database file as Go.

- Every connection sets what Go's DSN sets: WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5000`; write transactions use `BEGIN IMMEDIATE`. A test asserts `foreign_keys` on every connection.
- Go's stored formats are read and written as they are. Migrations are forward-only, under the one Phase A rule of `09` s2.3, recorded in `schema_meta`; `goose_db_version` is only read.
- The SQLite version is the one bundled by the pinned `rusqlite`. No extension loading, no start-up `VACUUM`. Build options wanted by `09` s1.1: (P04).
- SQL text is constant, or built from constants and placeholder lists. User data is always bound. Variable-length `IN (...)` lists are split below SQLite's variable limit (Go does not split them).

### D-03 Inbound HTTP: plain HTTP/1.1, no mandatory proxy
Decided on 2026-12-22 (`15`, OQ-03; DV-14 withdrawn): the app behaves as Go. It serves a bare port and also works behind a proxy. It does not terminate TLS, so a proxy is still the usual way to get https.

These are therefore the app's own job:

- gzip level 5 for the types Go compresses, skipped when `Range` is present (F-015);
- the timeouts and size limits that stop slow or oversized requests (DV-11, `11` s2 row 12).

### D-04 Outbound connections: one egress module
Every outbound connection goes through one module: OpenFoodFacts, update check, Web Push, store plugins, recipe import, OIDC discovery, JWKS and token calls, SMTP. TLS is `rustls`, 1.2 or later, with certificate and host name checks. Trust roots: the CA bundle of the image, as Go uses today (P04).

For destinations that need the guard: resolve once, check **every** address with `blocked_ip` (`05` s3.9), connect to a checked address, keep the original name for SNI and `Host`. A redirect starts again from the first step. Go does the same since easly1989/nutreek#394 (DV-17).

| Destination | Private addresses | Redirects |
|---|---|---|
| Set by the operator: OIDC issuer and the endpoints it publishes, SMTP host, OFF and update URLs | allowed, as in Go; one warning in the log per endpoint | as Go |
| Store plugins | refused, unless `NUTREEK_STORES_ALLOW_PRIVATE` | none |
| Push endpoints | refused | none |
| Recipe import | refused | each checked; the 5th is refused |

Guarded destinations (the last three rows) never go through a proxy set in the environment (`HTTPS_PROXY`): the check would then see the proxy's address and not the target's. Many HTTP clients read that variable by default, so it must be switched off (P04). For the operator's own HTTP endpoints Go honours the variable, and so does the new app.

`openidconnect`, `web-push` and `lettre` must use this module for their connections, or be given its results. That they allow it: (P04). SMTP modes are `starttls` (never falls back to clear text), `tls` and `none` (`specs/integrations.md` R-36).

### D-05 Cryptography: maintained crates, no primitives of our own
| Need | Requirement |
|---|---|
| Passwords | `bcrypt`, cost 12, existing `$2a$` and `$2b$` hashes; new hashes must be readable by Go. Verifying more than 72 bytes uses the first 72, as Go does; setting one is refused at registration and reset, as Go; on a password change it gets a 422 with a message (OQ-59, decided) |
| Authenticator app | `totp-rs` or equivalent: SHA-1, 6 digits, 30 s, steps -1/0/+1, and the matched step must be available for the single-use check (P04) |
| Passkeys | `passkey-auth`, reading the credentials stored by `go-webauthn` (P04) |
| Single sign-on | `openidconnect`; the token algorithm must be one the provider advertises (RS256 when it advertises none), never just the token's own `alg`; `none` and HMAC are refused. Nine of the ten algorithms below: not ES512, which the crate cannot verify (accepted by the owner, `spikes/outbound.md`) |
| Signature algorithms | the ten that Go accepts: ES256, ES384, ES512, RS256, RS384, RS512, PS256, PS384, PS512, EdDSA. Passkeys keep all ten, within the key sizes of `spikes/passkeys.md`; SSO keeps nine, without ES512 (`spikes/outbound.md`) |
| Web Push | `web-push-native`: RFC 8291 encryption; the VAPID token (ES256) is signed with `p256` and the stored key pair (`spikes/outbound.md`) |
| Sealed secrets | `aes-gcm`, Go's envelope exactly (`specs/auth.md` section 11) |
| Hashes, HMAC, constant-time comparison, random numbers | crates chosen in P04; random numbers from the operating system |

Argon2id is not used in Phase A; it arrives in Phase B (OQ-36, `11` s4.2).

### D-06 Images
`image` and `kamadak-exif`, in process. Before decoding: read the header only, accept JPEG or PNG, sides above 0, `w*h <= 16,000,000`. One picture is decoded at a time per process. Then `fit` to 1200, a 160x160 thumbnail from the centred square, JPEG quality 82, all metadata removed (`specs/integrations.md` R-34). EXIF orientation is applied before `fit` if the owner accepts OQ-24. Bytes will not equal Go's encoder: compare dimensions and decoded pixels with a tolerance.

### D-07 HTTP server: `axum` on `tokio`
- `rusqlite`, bcrypt and image work block, so they run on blocking threads with a bound on how many run at once, never on the async workers.
- Router behaviour is copied from Go's responses, not assumed: precedence of static and parameter segments, trailing slashes removed, 404 and 405, `HEAD` on `GET` routes. `axum` differs from chi in some of these (P04).
- Body limits are applied before anything reads the body; the photo limit comes before the CSRF check.
- SIGTERM: stop accepting, drain for up to 10 s, close the database, as Go does.
- No WebSocket or SSE exists in Go, so none is needed.

### D-08 Presentation: server-side HTML with HTMX
Decided (OQ-09): the first UI reproduces the current DOM, classes and flows; the redesign ships after cutover.

- `askama` templates converted from the Go ones. HTMX, the 36 first-party JS files and Tailwind 3.4.17 stay unchanged. The `HX-*` behaviour of each route is part of the contract.
- **Escaping must match the context.** Go's `html/template` escapes differently in text, attributes, URLs (it also blocks `javascript:`), scripts and styles. `askama` is not assumed to do so (P04). Each value printed in a URL, a script or a style goes through a function for that context; marking a value as already safe is allowed only for constants and for the output of those functions, and a test lists every use.
- Templates, static files, translation catalogs and migrations are embedded in the binary, as in Go. The cache-busting hash stays (F-002).

### D-09 Sessions, CSRF, rate limits, route guards
Behaviour is in `specs/auth.md`; tests in `10` section 6.

- **Sessions**: a new table with a plain `user_id`, no foreign key, and the hash of the token. Go's `sessions` rows stay unread, so everyone logs in once (DV-10, decided). Cookie name, flags and lifetimes do not change: `nutreek_session`, HttpOnly, SameSite=Lax, Secure in prod, 30 days absolute, 7 days idle; demo 24 h and 2 h. A second cookie, `nutreek_device`, is new (DV-13; `11` s4.3).
- **Everything else is read in Go's format**: bcrypt hashes, sealed TOTP secrets and store tokens, API token and recovery code hashes, passkey JSON, linked identities, push subscriptions, VAPID keys. Emails are trimmed and lowercased on create and lookup (DV-06).
- **CSRF**: cookie `csrf_token` (HttpOnly, Lax, 12 h), masked token in header or form. The origin check looks at `Sec-Fetch-Site`, then `Origin`, then `Referer`.
- **Guards**: a route is registered together with its guard (session and CSRF, Bearer, admin token, public and CSRF, public safe method). A mutating route without one must not compile or must fail at start. A test compares the routes and guards with `contract/routes.tsv`.
- **DEF-01**: requests that carry a Bearer token on `/api/v1` skip CSRF (DV-01, decided). A request with only a cookie still gets 403 without a token.
- **Rate limits**: same windows and keys as Go, IPv6 grouped by /64, `X-Forwarded-For` read from the right and only from trusted proxies.

### D-10 Concurrency and failure
- One process per database file. One write connection and a small pool of read connections (Go's pool is unbounded). No transaction is held across an `await`.
- Shared state is small and each piece has one owner: feature cache (60 s), rate-limit windows, OFF sync flag, one-picture-at-a-time permit, repeat protection of the shopping list.
- A panic in a handler or in a blocking task becomes 500 with an empty body; the process, the pool and later requests go on. A panic in a job is logged and the job runs again at its next time.
- When an outbound service is down, only the feature that needs it fails, with its normal error. Food logging, planning, shopping and password sign-in do not depend on any outbound call.

### D-11 Configuration
The same `NUTREEK_*` variables, defaults and validation as Go (`docs/env-vars.md`), parsed once into a typed value; all errors are reported together at start. `NUTREEK_SESSION_KEY` stays mandatory in prod and gets a use (OQ-23, decided; `11` s2 row 2). New variables are optional and additive.

### D-12 Background jobs
Each job is a pure function `decide(state, now)` plus a loop that carries out the answer. Times and failure behaviour: the job table of `specs/integrations.md`. Backups stay off by default; when on, `VACUUM INTO` every 24 h, newest 7 kept, never in the demo. All jobs stop at shutdown.

### D-13 Time
Domain code gets `now` and dates as arguments. Days use the server's zone and reminders the user's zone, as today (OQ-43). A zone database is needed for reminders: the crate is `jiff` (`15`); whether its data is embedded or read from the image is settled in P04 (S16). The planner seed takes the Monday at UTC midnight (`specs/planner-adherence.md` R-13).

### D-14 Text formats
- JSON, forms, multipart, CSV, gzip and QR codes come from crates. Where Go's behaviour shows, it is the reference: CSV quoting and column order, QR level M with quiet zone 2, `Accept-Language` matching (English when nothing matches).
- The OFF dump is decompressed and parsed as a stream, never held in memory, with a cap on line length.
- Numbers, dates and plurals follow `specs/formats.md`; see `05` s6.3.
- Translations keep the JSON catalogs in both languages. A test replaces `cmd/i18ncheck`.

### D-15 Demo is a separate build
A Cargo feature `demo` replaces Go's build tag. The normal binary contains no demo code, and CI checks it.

### D-16 Parity mechanism
Go, at the commit pinned in `oracle/README.md`, is the oracle until it is retired. No feature is done without its parity tests (section 5).

### D-17 Decisions of the owner
1. **arm64**: decided on 2026-12-22, it comes back (OQ-01, which reverses the answer of 2026-12-20). Release images for amd64 and arm64, as Go today.
2. **Reverse proxy**: decided on 2026-12-22, not mandatory (D-03; DV-14 withdrawn).
3. **DEF-01**, Bearer and CSRF (D-09, DV-01): ANSWERED 2026-12-24: exempt.
4. **Sessions end at cutover**: decided (DV-10).
5. **Premium gate opens on database errors** (R-20): kept for parity; the owner may prefer to close it later.
6. **Go defects** are replicated unless `contract/deviations.md` says otherwise. Crashes are not replicated.
7. Withdrawn (deployment shape of the helper services).

### D-18 Withdrawn
Helper services and their sockets. TLS, signatures and images are handled in the app (D-04 to D-06). The `-healthcheck` flag and `/healthz` stay (section 7).

## 2. Crates

```
nutreek  ->  nutreek-web  ->  nutreek-store  ->  nutreek-domain
```

A crate may use any crate to its right, never one to its left.

| Crate | Contents |
|---|---|
| `nutreek-domain` | rules R-01..R-39 as pure functions, ids and validated values, parsers of user text, number and date formats, `blocked_ip`, `decide` functions. No I/O, no clock, `#![forbid(unsafe_code)]` |
| `nutreek-store` | connections, transactions, migrations, row decoding, repositories. Every function that takes the id of a user's object also takes the user's id |
| `nutreek-web` | router and guards, middleware, handlers, templates, translations; also sign-in flows, the egress module and its clients, and job bodies, as separate modules |
| `nutreek` | configuration, wiring, start and shutdown, starting the jobs, `-healthcheck`, the `nutreek-migrate` subcommands (`09` s3.2), feature `demo` |

`15` does not say where outbound clients and jobs live. They are in `nutreek-web` because its handlers call them; split them out only if the crate becomes hard to work in.

Names used by older documents:

| Old name | Now |
|---|---|
| `nt_shared`, `nt_time`, `nt_text`, `nt_domain` | `nutreek-domain` (escaping: `nutreek-web`) |
| `nt_sqlite_sys`, `nt_store` | `nutreek-store` |
| `nt_app` | rules in `nutreek-domain`, transactions in `nutreek-store`, the rest in `nutreek-web` |
| `nt_http`, `nt_web`, `nt_auth`, `nt_integrations`, `nt_jobs` | `nutreek-web` |
| `nt_demo` | feature `demo` |
| `nt_crypto`, `nt_native_client`, `nt-tls`, `nt-native` | withdrawn; crates |

## 3. Trust boundaries

| Boundary | What crosses it | Rule |
|---|---|---|
| Browser or proxy to app | every request | nothing is trusted; forwarded addresses only from trusted proxies |
| Database file to app | rows written by Go or by hand | decoding can fail: `NULL`, non-finite numbers (DV-15) and unknown enum text are errors, not panics |
| Internet to app | OFF data, recipe pages, plugin answers, tokens, push answers | size and time limits, then parsing in `nutreek-domain` |
| User files | photos, CSV | limits before decoding (D-06) |
| Environment | configuration and keys | validated at start (D-11) |

The schema has 56 tables plus the FTS5 table `off_products_fts`, from 57 migrations.

## 4. Features and modules

| Group | Features | Rules | Milestone |
|---|---|---|---|
| G1 Shell, operations | F-001..F-004, F-014, F-015, F-049, F-050 | - | M3 |
| G2 Identity and session | F-005..F-013 | R-36 | M3 (F-005..F-007, F-012, F-013), M5 (F-008..F-011) |
| G3 Language and look | F-016, F-017 | - | M3 |
| G4 Nutrition core | F-018, F-019 | R-01, R-02, R-11 | M1 |
| G5 Planner | F-020..F-025 | R-03, R-04, R-08b, R-12, R-13 | M4, M5 |
| G6 Activity | F-026 | R-38, R-39 | M4 |
| G7 Shopping | F-027 | R-14..R-17 | M4 |
| G8 Recipes | F-028..F-030 | R-11, R-24, R-33, R-34 | M4, M6 |
| G9 Catalog and OFF | F-031, F-032 | R-28..R-32 | M4, M5 |
| G10 Body metrics | F-033..F-035 | R-05..R-10 | M4, M5 |
| G11 Settings and data | F-036, F-037 | - | M4, M5 |
| G12 Household and stores | F-038, F-039 | R-18, R-19, R-25..R-27 | M5 |
| G13 Notifications and PWA | F-040, F-041 | R-23 | M6 |
| G14 API and admin | F-042..F-044 | R-20 | M5, M6 |
| G15 Premium and coach | F-045, F-046 | R-20..R-22 | M5 |
| G16 Update notice, demo | F-047, F-048 | R-35, R-37 | M6 |

## 5. Contract with the Go app

1. **Routes**: the 237 routes of `contract/routes.tsv`. A test compares method, pattern and guard with the new router and fails on any difference.
2. **Router semantics**: observed Go responses decide (D-07).
3. **Recorded scenarios**: status, chosen headers, body. DOM trees are compared, not bytes; JSON by structure. Volatile parts are normalised (`10` s2.3).
4. **Database state**: after each mutating scenario the affected tables of both apps are compared, starting from the same snapshot.
5. **Rules**: golden vectors from the oracle (`05` s6.1).
6. **Deviations**: `contract/deviations.md` is the only register. An unlisted difference is a bug.
7. **Gate**: a feature is done when its scenarios, vectors and database comparisons pass. The app replaces Go when all 50 features are done, or waived in writing (OQ-35), and no deviation is unsigned.

## 6. Assumptions

| Id | Assumption | Check |
|---|---|---|
| A-01 | SQLite and `rusqlite` behave as documented: transactions, WAL, FTS5 and `bm25`, foreign keys | repository tests, comparison with Go, `integrity_check` |
| A-04 | A file written by Go's SQLite opens unchanged, with the same FTS tokenizer, and Go can open it afterwards | S6; if the tokenizer differs, stop and decide, because a rebuild changes a Go table |
| A-05 | A proxy, when used, forwards well-formed requests and replaces `X-Forwarded-*` | tests through a proxy; the trusted-proxy rule |
| A-08 | The image runs under Docker's default seccomp profile, on any x86-64 CPU and on arm64 | PL-01, PL-02 |
| A-09 | The operating system's random source is unpredictable | a failure to read it is an error, never a weaker source |
| A-11 | Toolchain, crates and base images are what they claim to be | lock file, `cargo deny`, images pinned by digest (`11` s8.2) |
| A-12 | The clock is right and zone data is current | clock passed as an argument; daylight-saving vectors |
| A-13 | Browser code (HTMX, SortableJS, Shepherd, ZXing, the first-party JS) is unchanged | hashes of the vendored files; same CSP in Phase A |
| A-15 | Floating point is round-to-nearest and not fused, on amd64 and arm64 | golden vectors run on both |
| A-16 | The Go app is the specification, except for the listed deviations | specs, oracle |
| A-17 | Production data respects the schema | census and checks on a copy before cutover (`09` s6.2, s11) |
| A-20 | `rustls` checks certificates and names correctly | FX-TLS |
| A-21 | The crypto, passkey and SSO crates are correct | known answers, negative tests, outside review |
| A-22 | The image crates survive hostile files within the limits | FX-image |

Withdrawn: A-02, A-03, A-06, A-07, A-10, A-14, A-18, A-19.

## 7. Deployment

- **Image**: static musl binary on distroless, non-root, `/data` volume, CA certificates included. Release images for `linux/amd64` and `linux/arm64`; no CPU check at start. Installing stays one container, as today.
- **Checks**: `/healthz` and the `-healthcheck` flag keep their Go contract (F-003).
- **Logs**: to stdout, JSON in prod and text in dev, with Go's levels and field names (F-014, `11` s5).
- **CI**: `cargo fmt`, `clippy -D warnings`, `cargo test` with and without the `demo` feature, `cargo deny`, route contract, parity scenarios, vectors, translation keys, demo absent from the normal binary, image starts under the default seccomp profile. The Go checks stay until cutover.
- **Development**: the workspace is in `rust/`, beside the Go code. It builds and tests on Windows and Linux; the musl image is built in a container.
- **Update notice**: same version list and rules (F-047, R-35).
- **Backup and rollback**: `09` s13 and s15. Going back to Go means restoring the backup made before the first migration, or an `export-go` file; Go is never started on the live migrated file.

## 8. Tests

| Layer | How |
|---|---|
| Domain | unit and property tests, golden vectors from the oracle |
| Parsers of outside input | the same, plus fuzzing |
| Persistence | repository tests on a database made by the Go migrations; two-user tests; schema of a fresh install equal to goose's |
| Templates | DOM compared with Go; hostile strings in every escaping context |
| HTTP | recorded scenarios, route contract |
| Outbound | local fake servers for OFF, plugins, SMTP, push and SSO; certificates from a test CA |
| End to end | the P0 journeys in a browser, against both apps |
| Load | `06` |

## 9. Milestones and P04 checks

No calendar estimates. `12` holds the phases.

| Milestone | Content |
|---|---|
| M0 | the P04 checks below; showcase slice |
| M1 | `nutreek-domain` with vectors for every rule |
| M2 | `nutreek-store`; opens a copy of a real database |
| M3 | server, guards, sessions, login, shell |
| M4 | P0 features |
| M5 | P1 features |
| M6 | P2 features |
| M7 | parallel run, signed deviations, backup, cutover |

A check without a `15` item names the phase that runs it.

| Check | Question | `15` item |
|---|---|---|
| S1 | The musl image builds and runs under the default seccomp profile, on amd64 and arm64 | - (P04a) |
| S3 | Vectors match bit for bit, on amd64 and arm64; number formats and parsing match `specs/formats.md` | 3 |
| S6 | `rusqlite` opens a copy of a real database, FTS5 answers as Go, and Go can open the file afterwards | 5 |
| S7 | The egress module works with the HTTP client, `openidconnect`, `web-push` and `lettre`, checked address included | 6 |
| S8 | Stored formats: bcrypt (also over 72 bytes), sealed secrets, TOTP steps, VAPID key pair | 6 for VAPID; the rest - (P05, P10) |
| S11 | `axum` against chi: routing, 404, 405, `HEAD`, duplicate `Vary`; read, write and idle timeouts; gzip; a panic answers 500 | - (P04b) |
| S13 | Passkeys stored by `go-webauthn` work in `passkey-auth`; the ten algorithms for passkeys and SSO | 1, 6 |
| S15 | Shutdown: 10 s drain, no acknowledged write lost | - (P09) |
| S16 | Zone database; daylight-saving behaviour equal to Go's `time.Date` | - (P04b) |
| S17 | Baseline schema built by goose from the 57 migrations | - (P07) |
| S20 | `askama` reproduces the DOM; escaping per context (D-08) | 2 |
| S21 | Go's `math/rand` sequence (OQ-34) | 4 |

S18 is closed. S19 (allocation counting, `06` s2 and s10) belongs to P16. Withdrawn: S2, S4, S5, S9, S10, S12, S14.

If a check fails, the owner gets the result and the options before the code that depends on it is written. The likeliest: S13, where a missing algorithm or an unreadable stored passkey means another crate, or a new registration for the accounts concerned.

## 10. Open questions

1. ANSWERED: Go's session data is not converted (D-09, DV-10).
2. ANSWERED: all 57 migrations are SQL files.
3. Zone model: server zone for days, user zone for reminders, unless the owner decides otherwise (OQ-43); source of zone data: S16.
4. ANSWERED: backups by `VACUUM INTO`, off by default, every 24 h, newest 7 kept (D-12).
5. ANSWERED: SIGTERM, then a 10 s drain (D-07).
6. ANSWERED: arm64 images are released again (D-17 item 1).
7. ANSWERED: number format call sites are in `specs/formats.md`.
8. ANSWERED: Italian and English separators are in `specs/formats.md`.
9. ANSWERED: hash formats of resets, email codes, recovery codes and API tokens are in `specs/auth.md`.
10. Withdrawn (platform capabilities).
