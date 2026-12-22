# 04 - Target architecture: Nutreek in Rattle + AnTT

Status: design proposal for owner review. Nothing here was built or compiled; Rattle was read from a documentation snapshot only (main branch, fetched 2026-12-20).
Inputs: `01-current-state-audit.md`, `02-feature-inventory.md` (F-001..F-050, R-01..R-39), raw audits (`domain`, `database`, `http-ui`), `03-rattle-feasibility.md` (its option C is **not** chosen), Rattle docs snapshot.
Siblings: `05-formal-verification-strategy.md`, `06-performance-strategy.md`; later documents `07`..`14` (see `README.md`); the phase plan in `12-implementation-roadmap.md` refines section 9 here.
Correction note: an earlier draft said the app starts helper child processes. Rattle `std` cannot spawn processes (R-F1, verified upstream: `process.rt` exposes only `abort`, `exit`, `id`, `ExitCode`); helpers are sibling services started by the container supervisor (D-18).

Premise (owner decision, not re-argued): **full rewrite in Rattle**, FFI accepted, feature parity with the Go app mandatory before replacement, CV showcase. This document's job is to make that honest: maximise what is proved, and register every trust boundary as an assumption.

Vocabulary used everywhere (same four categories as doc 05):
- **proved** - checked by the Rattle/AnTT build (contracts, `#[total]`, `#[never_panics]`, theorems).
- **tested** - covered by unit/property/differential/fuzz tests, no proof.
- **assumed** - depends on an external contract (FFI, kernel, proxy, library, hardware) that we cannot check. Listed in the register in section 6 as `A-xx`.
- **NYV** - not yet verified (unknown, to be decided or measured).

---

## 0. Facts about Rattle that drive the design

Taken from the docs snapshot (GUIDE, REFERENCE, THREAT_MODEL, ffi README, std README). Anything not found there is marked "unknown" and turned into a spike.

| # | Fact | Consequence |
|---|------|-------------|
| R-F1 | `std` has `net::{tcp,udp,dns,socket}`, `fs`, `io`, `thread`, `sync` (Mutex, `Mutex<T, Leveled>`), `time`, `process` (**only** `abort`, `exit`, `id`, `ExitCode`: no spawn, exec, wait or kill; verified upstream, `std/src/process.rt`), `signal::Signals` (seven signals), `fmt`, `collections`. Checked in the upstream source (commit `3237c1496`): `TcpListener` and `TcpStream` with read and write timeouts and non-blocking mode, `UnixListener` and `UnixStream`, and the raw system calls `epoll_*`, `getrandom` and `getsockopt_peercred` in `std::os::linux`. No TLS, HTTP, JSON, SQLite, crypto library or async runtime. | We write HTTP/1.1, JSON, HTML builder, crypto primitives ourselves, or isolate foreign code. Blocking I/O + threads is a **choice** (D-07): an epoll loop is possible, but it would be our own unproved runtime. |
| R-F2 | `#[total]` = no panic + terminates; "a system call may block, so total code does no IO". `#[never_panics]` exists. A `main` that prints must be `unconfined`. | Architecture splits **pure core** (can be `#[total]` with contracts) from **effect shell** (at best `#[never_panics]`, plus `io` claims). |
| R-F3 | A panic kills the process with `SIGILL`, no unwinding; stack overflow kills with `SIGTRAP`. | One bad request in an unproved path takes the whole server down. Proof of `never_panics` on the request path is an **availability** requirement, and the supervisor restart policy is mandatory. |
| R-F4 | Rust dialect: overflow and out-of-bounds panic, floats may be NaN. Operators and `f64::sqrt` carry a "no NaN" postcondition; `mul_add`, `hypot`, iterator `sum`, generic `Add` do not. | Domain code must avoid `mul_add`/`sum()` and use explicit operator chains (doc 05, section 6). |
| R-F5 | FFI: each imported function's contract becomes an **axiom**; "one false axiom voids every guarantee, including memory safety"; the executable with foreign code is verified only down to MIR and "no theorem covers the resulting executable". A program that foreign code **calls into** (callbacks) needs `proved = False`. Foreign code runs on the caller's stack (`--foreign-stack`, default 100 KiB). libc starts the process and each Rattle thread is a pthread when FFI is present. `cc_deps`/`rust_deps` in Bazel name the libraries. Verdict axioms are written to `NAME.verdict.axioms`. | (1) Minimise in-process foreign code. (2) Never register C-to-Rattle callbacks. (3) Check `*.verdict.axioms` into the repo as a reviewed lockfile (section 6). |
| R-F6 | Platform: x86-64-v3 (AVX2) Linux only, kernel behaving like 6.18; no ARM. Build host 16 GiB RAM + 10 GB disk minimum, compiler bootstrap 4-6 h / 32 GiB on 12 cores. `rattle build --unproved --incremental --watch` for fast loops; `.dev` targets recheck incrementally. | Deployment is amd64 only. **The Go release publishes amd64 and arm64 images (01 audit, packaging); the Rattle image is amd64 only and the Go arm64 image is not needed.** DECIDED 2026-12-20 (OQ-01, OQ-02, D-17 item 1): arm64 is dropped; the owner runs only x86-64 Docker hosts, and clients are browsers and the PWA on Android/iPhone, which do not depend on the server CPU. |
| R-F7 | Known holes in AnTT/Rattle, "some still open and unlisted"; stale AnTT caches have accepted false statements; upstream does not take contributions. | Release builds are proof-checked from a clean cache. We pin a fork/snapshot (section 9). "Proved" is evidence, not certainty. |
| R-F8 | Float mode (round-to-nearest, subnormals, no traps) is assumed, not checked. | Registered as assumption A-15. |
| R-F9 | std has no `mpsc` in plain Rattle (only in the dialect; `recv_timeout` needs an unconfined function). Socket timeouts and non-blocking mode exist (R-F1), but their contracts say little about behaviour. | S11 tests the read and write timeouts instead of looking for them. Slow-client protection stays at the reverse proxy (D-03), with the app's own timeouts behind it. |

---

## 1. Decisions (each with alternatives and the pick)

### D-01 Language boundary: one Rattle program, foreign code only where unavoidable
Alternatives: (a) everything incl. TLS/crypto/image/SQLite in-process via FFI; (b) in-process FFI for SQLite only, all other foreign code **out of process**; (c) SQLite out of process too.
**Pick (b).** Reason: R-F5. A false axiom voids everything, and the libraries that parse attacker-controlled bytes (TLS records, certificates, JPEG/PNG, ASN.1/JWT signatures) are the likeliest to hold a bug. Out of process, a bug in them is an ordinary sandboxed crash, and the main binary's verdict stays meaningful. SQLite gets in-process FFI because (c) means re-implementing a database server protocol (transactions, prepared statements, cursors, FTS5) and costs latency on every query; SQLite only receives bound parameters from us, never raw attacker text apart from FTS5 `MATCH` strings, which pass the proved `build_fts_match` quoting function (R-29).
Revisit if: spike S6 shows the SQLite axiom list is unreviewable, or S10 shows IPC latency is negligible against SQLite time (then (c) for SQLite becomes a candidate).

### D-02 Persistence: SQLite C library via FFI, existing database file used in place
Alternatives: (a) SQLite amalgamation FFI (pick); (b) own storage engine in Rattle (loses file compatibility, FTS5, WAL; rejected); (c) different embedded DB (same loss).
Why: the owner's live data is a SQLite file written by modernc SQLite with 57 goose migrations, FTS5 (`off_products_fts`, bm25), `auto_vacuum=INCREMENTAL`. Same file format means no data conversion at cutover and Go stays a rollback option through the compatibility window (restore from the mandatory pre-migration backup, kept at least until the window closes; forward-only migrations under the Phase A rule of 09 s2.3). **DECIDED 2026-12-20 (OQ-40, OQ-41, RK-39):** SQLite stays, linked in-process via FFI as the pinned C amalgamation inside the same binary/image (no extra container), and the new app opens the SAME database file as the Go app; this decision stands and 09 is patched to plan in-place use (fresh-file import, Option E, only as documented fallback). Turso (Rust SQLite successor, v0.8.4 pre-1.0, same file format, C API partial) was considered and rejected: no FTS5 (Tantivy instead, so `off_products_fts` would need a rebuild), backup API still a stub, `auto_vacuum` partial, and `BEGIN CONCURRENT` MVCC is useless with a single writer. Revisit only if a spike shows FTS5+Tantivy rebuild and file-copy backup passing differential tests. Pin the SQLite version, compile with `SQLITE_THREADSAFE=2` (multi-thread: one connection per thread at a time), FTS5, JSON1 off unless a migration needs it, no loadable extensions. No user-defined functions, no hooks, no busy-handler callback (use the built-in `sqlite3_busy_timeout`) so there are **no C->Rattle callbacks** and the crates that call SQLite can stay proof-checked.
Assumptions: A-01..A-04.

### D-03 Inbound TLS and HTTP exposure: mandatory TLS-terminating reverse proxy in front
Alternatives: (a) TLS in-process via FFI to a C TLS library; (b) TLS in a helper process of ours (a supervisor-started sibling, since std cannot spawn, D-18); (c) off-the-shelf reverse proxy (pick); (d) plaintext only.
**Pick (c).** The Rattle server speaks HTTP/1.1 only, on a private container network, never exposed directly. The proxy provides TLS, HTTP/2 to browsers, request header/body buffering and timeouts (slow-client protection, in addition to the app's own socket timeouts, S11), response compression (replaces Go's gzip level 5, F-015), and sets `X-Forwarded-For`/`X-Forwarded-Proto`. Product choice is made in spike S12 against these criteria: buffers requests before forwarding, strips client-supplied `X-Forwarded-*`, compresses `text/*`, JSON, JS, CSS, SVG, supports automatic certificates. Today's Go app is already deployed behind a proxy in the documented setups (CSRF TLS detection reads `X-Forwarded-Proto`, "so it works behind Caddy/Traefik"), so this is not a new requirement for those users. **Parity gap:** running the Go binary alone on a bare port is possible today; the Rattle build requires the proxy. Owner must accept (D-17 list; deviation DV-14).
Assumptions: A-05.

### D-04 Outbound HTTPS and SMTP TLS: "resolve in Rattle, connect by IP in a TLS-tunnel helper"
Needs: OpenFoodFacts live lookup + dump download, update check, Web Push, store plugins, recipe import, OIDC discovery/JWKS/token, SMTP STARTTLS or implicit TLS.
Alternatives: (a) rustls/mbedTLS/OpenSSL in-process FFI; (b) egress HTTP forward proxy; (c) small purpose-built **TLS tunnel helper** sibling process (`nt-tls`, started and supervised by the container supervisor, D-18) + HTTP/1.1 **client** written in Rattle (pick).
How (c) works: Rattle resolves the name with `std::net::dns`, classifies every address with the proved `blocked_ip` predicate (R-24, design (a) "dial-time check" applied everywhere), then asks `nt-tls` over a Unix domain socket (framed protocol, D-18): `dial(ip, port, server_name, mode)` with `mode in {plain, tls, starttls_upgrade_later}`. The helper connects to **that IP only** (no second DNS lookup), performs certificate and hostname verification against the system trust store, and then relays bytes. For SMTP the helper supports "upgrade on request" after the plaintext `STARTTLS` exchange. This closes the DNS-rebinding window that the audit found in recipe import (b) and keeps the SSRF **decision** inside proved code; the helper only executes it. Redirect hops re-run the whole procedure (max 5, R-24b).
**Policy per destination class** (parity with Go): endpoints that the *operator* configures (OIDC issuer and the endpoints of its discovery document, SMTP host, OFF URLs, update URL) may be private: Go has no address guard there, so a home identity provider or mail relay keeps working. The address is still classified and a private one is logged once as a warning. Store plugins stay public-only unless `NUTREEK_STORES_ALLOW_PRIVATE` is set; recipe import and push endpoints are always public-only.
Trade-off: an extra process and a local plaintext hop between Rattle and helper (never leaves the container). Rejected (a): attacker-controlled bytes into the main address space, voids R-F5 guarantees. Rejected (b): the deny-list would live in unproved third-party code, and STARTTLS needs protocol awareness.
Assumptions: A-06, A-07.

### D-05 Cryptographic primitives: pure Rattle for symmetric/hash; helper for asymmetric
In Rattle (crate `nt_crypto`): SHA-1 (TOTP default), SHA-256, HMAC, HKDF, base32/base64/hex, constant-time compare, bcrypt verify+hash (existing hashes use cost 12), AES-256-GCM (store plugin token box R-27, key = SHA-256(secret), interop with existing rows), TOTP (RFC 6238). Reason: they are pure data transforms, memory safety is provable, and spike S8 already scopes test vectors. Not provable: timing side-channels (Rattle docs make no constant-time claim) -> category NYV/assumed. AES uses table lookups unless AES-NI is reachable; accepted for server-held secrets (risk R-08).
In helper `nt-native` (C vetted crypto library, selected in S13): signature verification for the full set that Go accepts today, both for passkeys (go-webauthn defaults) and for OIDC tokens (go-oidc): **ES256, ES384, ES512, RS256, RS384, RS512, PS256, PS384, PS512 and EdDSA**; ES256 signing (VAPID) and ECDH P-256 (RFC 8291 Web Push payload encryption). CBOR/COSE and JWT parsing stays in Rattle, and so does the choice of the algorithm: for passkeys the one stored with the key, for OIDC one that the provider advertises (RS256 when it advertises none), never the bare `alg` of the token; `none` and HMAC algorithms are refused. Offering fewer algorithms would lock out existing passkeys or identity providers. Used by passkeys (F-010), OIDC (F-011), Web Push (F-040).
CSPRNG: the `getrandom` system call of `std::os::linux` (S14 tests short reads and failure). A-09.
bcrypt performance on pure Rattle is unknown (hypothesis H-P6 in doc 06); fallback = `bcrypt` op in `nt-native`.
Note: argon2 is **not** introduced in Phase A - parity first (bcrypt cost 12). Argon2id appears only in Phase B (doc 10 FX-crypto, doc 11 crypto section), where the code verifies both formats on login.

### D-06 Image codec: out-of-process worker, Rattle keeps the rules
JPEG/PNG decode and JPEG encode in `nt-native` (`image_process` op, one slot, no network syscalls, rlimits, seccomp allow-list). Rattle keeps and proves: header sniff (PNG IHDR, JPEG SOF), `MaxPixels = 16,000,000`, `Width*Height` without overflow, `fit`, `span`, quality 82, thumbnail geometry (R-34). The worker re-checks dimensions (defence in depth). Byte-identical JPEG output vs Go is **not** a goal (different encoders); acceptance is: decodable, dimensions and format as specified, metadata stripped, thumbnail 160x160 centre crop. Pure-Rattle codec was considered: progressive JPEG + PNG inflate + encoder is large and unfalsifiable against Go's behaviour at this effort level; revisit after parity.

### D-07 HTTP server: written in Rattle over `std::net::tcp`, thread pool, blocking I/O
Alternatives: (a) event loop on `TcpListener` and epoll (both are in std, so it is possible without FFI; rejected because we would write and prove our own scheduler for a load of a few users); (b) thread per connection, unbounded; (c) **fixed worker pool + bounded accept queue** (pick). Keep-alive is handled per worker with an idle limit; behind the proxy the number of upstream connections is small. Pool size, queue depth and max header/body sizes come from config. No WebSocket/SSE exist in the Go app (http-ui), so none are needed. Pipelining unsupported (proxy does not pipeline).
Server properties to prove (doc 05): request parser total on arbitrary bytes, bounded memory, rejects ambiguous `Content-Length`/`Transfer-Encoding`, header injection impossible on the response builder (CR/LF refused).
Chunked request bodies: supported, bounded; chunked responses: not needed (full buffering; largest page about 300 KB shopping list).
Graceful shutdown: `signal::Signals` exists; semantics to be proven by S15. The target is Go's behaviour: on SIGTERM stop accepting, drain requests for up to 10 s (`srv.Shutdown`), close the database. If S15 fails, SIGTERM is an abrupt exit: SQLite WAL is crash-safe, but in-flight requests may be cut (a gap to register).

### D-08 Presentation: keep server-side HTML + HTMX; typed HTML builder + template generator
Alternatives: (a) SPA/wasm (no wasm target; rewrites UX; rejected), (b) JSON API + JS frontend (new surface, parity risk; rejected), (c) **SSR HTML with the vendored HTMX and the 36 first-party JS files unchanged** (pick). Browser-side code is out of the proof scope and treated as an unchanged trusted asset; the HTML/HX-header contract is what must be preserved (`HX-Request` branching on the same URLs, `HX-Redirect`, 403 + `HX-Redirect` for gating).
Templating: Go's `html/template` provides context-aware auto-escaping. Equivalent guarantee: a Rattle `Html` type that can only be built by (i) constants, (ii) `escape_text/attr/url/js` functions whose postconditions are proved ("output contains no raw `<>&"'`"), (iii) concatenation of `Html`. Templates are converted from the existing ~100 `.html` files by a **build-time generator** (written in Python or Rattle, unproved) that emits Rattle source; the generated code is then verified by the compiler like any other (never panics, only typed `Html` composition), so the generator is not in the trusted base for memory safety or escaping. Its fidelity (same DOM as Go) is **tested** by the golden-page corpus (section 8). **Decided 2026-12-20 (OQ-09):** the first Rattle UI is a *parity UI* that reproduces the current DOM, CSS classes and flows, so the Go-oracle DOM comparison stays valid through cutover; the redesign (direction A "Calma", docs 07 and 08) ships after cutover as a later skin/phase (roadmap P20). Rejected: runtime template interpreter (extra proof surface, slower, no compile-time check of template variables).
Static assets: read from `/app/static` at start-up (no `go:embed` equivalent); cache-busting hash computed at start (F-002). Tailwind CSS v3.4.17 stays pinned, built in the build container.

### D-09 Sessions, CSRF, rate limiting: re-implemented with typed guards
Cookie names and attributes preserved (`nutreek_session`: HttpOnly, SameSite=Lax, Secure in prod; 30 d absolute / 7 d idle; demo 24 h / 2 h; `csrf_token`: HttpOnly, Lax, 12 h). Server-side session rows in SQLite as today, in a **new table** with a plain `user_id` and no foreign key (09 s2.3). **The Go store is SCS** (`sqlite3store`, same database file) with a Go-specific binary payload; it is not converted, Go's rows stay unread and cutover logs everyone out once (deviation DV-10). **Everything else in the existing database is read in place, in Go's format:** bcrypt hashes (cost 12), sealed TOTP secrets and plugin tokens (AES-256-GCM, R-27), API token and recovery-code hashes, passkey JSON, linked OIDC identities, push subscriptions and the VAPID keys. Emails are lowercased and trimmed on create and lookup, as `internal/db/users.go` does (DV-06).
Routing is typed: every route is registered with a `Guard` (`Session+Csrf`, `Bearer`, `AdminToken`, `Public+Csrf`, `PublicSafe` for GET). The router constructor refuses a mutating method without a guard, which makes "no unprotected state-changing route" a **proved structural property**, and forces a deliberate decision on DEF-01 (Bearer-only `POST /api/v1/*` get 403 today because the `/api/*` CSRF exemption glob does not match `/api/v1/...`). Recommended: exempt Bearer-authenticated API routes (no ambient credential); needs owner sign-off (deviation DV-01).
Rate limiting: fixed window per `bucketIP(clientIP)`, IPv6 by /64, `X-Forwarded-For` honoured right-to-left only when the peer is a trusted proxy (`NUTREEK_TRUSTED_PROXIES`, loopback), as in F-012.

### D-10 Concurrency model
- Process: one Rattle process, fixed HTTP worker pool, one thread per background job. No child processes (std cannot spawn): the helpers `nt-tls` and `nt-native` run as sibling processes under the container supervisor (D-18).
- DB: **one write connection + N read connections** (WAL), each in a `Mutex<T, Leveled>` pool with a documented lock order so deadlock freedom is provable (GUIDE: leveled mutex); workers borrow a connection per use-case. Go's pool is unbounded (U-37 unverified), so this is intentional tightening; writes already serialise through `BEGIN IMMEDIATE` + `busy_timeout=5000`. The DSN pragmas are kept: WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5000`, immediate transactions.
- Shared state: feature cache (TTL 60 s), rate-limit buckets, session "seen" throttles, OFF sync flag (`ErrSyncInProgress`), photo one-slot semaphore: each is a small module with an invariant, behind a Leveled mutex.
- Panics: R-F3. Mitigations: `#[never_panics]` on all request-path code (target), unproved modules allow-listed with rationale, container `restart: always`, health check.
- Multi-process pre-fork was considered for crash isolation; needs socket options not seen in std. Not adopted. NYV.

### D-11 Config: same ~40 `NUTREEK_*` variables, same defaults, typed parse
`nt_config`: pure `parse(env_pairs) -> Result<Config, Vec<ConfigError>>`, total, validated (ports, durations > 0, demo limits, SMTP requires `NUTREEK_BASE_URL`, etc.). `NUTREEK_SESSION_KEY` is parsed but unused in Go production code (audit DEF); the new app gives it a role (HMAC key for session cookie and CSRF, doc 11 section 2 row 2), mandatory in prod as today. The environment is a copy passed at start (ffi README). Premium switch, owner email, admin token, trusted proxies, TLS cookie flags, update check, demo mode unchanged.

### D-12 Background jobs: pure decision + thin effect
Each scheduler = `decide(state, now) -> Action` (pure, proved) + a loop thread that sleeps with `std::time`. Covers: OFF sync scheduler (hourly check, 24 h interval, parser version, 30 d bootstrap), OFF reconciler (24 h, batch 50, min age 7 d), update check (1 min after start, then 24 h), notification/reminder dispatch, session and token cleanup, backups (Go: off by default, `VACUUM INTO` every 24 h when on, newest 7 kept, never in demo; same defaults), demo idle sweep (5 min) and nightly purge (03:00 UTC). Clock is an injected value, so every `decide` is testable and provable (`NextNightly` is the textbook example).

### D-13 Time
All domain code takes `now`/dates as parameters. Civil-date arithmetic (Monday-of-week, week offsets, day-of-week, ISO conversions) implemented over integer days since epoch and proved; the time zone model is audit unknown U-26 (single instance zone vs per user) -> NYV; plan generation seed `weekStart.Unix()` depends on the zone. A tz database is not in std (unknown): if the Go app uses named zones, ship a pinned tz data file and a parser (spike S16).

### D-14 JSON, form decoding, i18n
`nt_text`: JSON parser/printer (total, depth-bounded, no panics), `application/x-www-form-urlencoded`, multipart (photo upload, size-capped before CSRF, matching `limitPhotoBody`), URL parsing (`CleanURL`, `validatePublicURL`), `Accept-Language` matcher (English wins ties, as in Go), i18n catalogs (34 JSON files x 2 languages, loaded from disk at start; key-parity check replaces `cmd/i18ncheck`), CSV reader and writer for the week export and import (Go `encoding/csv` quoting, fixed Italian words, positional columns; doc 10 row F-037), a QR code encoder (byte mode, error correction level M, inline SVG) for the TOTP enrolment page (F-009; Go uses a library for it), and a **streaming** DEFLATE/gzip reader for the OFF dump, which is far too large to inflate in memory: written in Rattle from the verified DEFLATE example upstream, with a bounded window and output cap; fallback = an `inflate` op in `nt-native`.

### D-15 Demo mode is a separate build target
Go keeps demo code out of the production binary via a build tag (`TestDemoAbsentFromNormalBuild`). In Bazel: `nutreek` and `nutreek_demo` are two binaries from the same libraries, the demo crate is a dependency of the latter only. A CI check asserts the symbol/crate absence.

### D-16 Parity mechanism: contract-first, oracle-driven
Go app is the oracle until retirement. Artifacts (section 5): route table (237 routes), HTTP characterization corpus, domain vectors, DB-state diff harness, deviation register. No feature is "done" without its golden tests green.

### D-17 Items needing explicit owner decisions
1. **arm64** (DECIDED 2026-12-20, OQ-01/OQ-02): Rattle is x86-64-v3 Linux only, so arm64 is dropped. The owner runs only x86-64 Docker hosts; clients are browsers and the PWA on Android/iPhone. The Rattle build is x86-64 only and the Go arm64 image is not needed (no register entry is needed; also no arm64 CI runner, no multi-arch manifest, no arm64 oracle build).
2. Reverse proxy mandatory (D-03, DV-14).
3. DEF-01 CSRF/Bearer decision (D-09).
4. Session invalidation at cutover if the SCS payload is unreadable (D-09).
5. Fail-open premium gating on DB errors (R-20) is replicated for parity; it is security-relevant, owner may want fail-closed.
6. Behaviours the audit found defective (e.g. `parseYield` negative servings, merge cycle only cut by hop bound) are fixed only if listed in the deviation register with sign-off. Default is **replicate**, except crashes.
7. **Helper deployment shape** (D-18, OQ-04): compose project with separate services (default, strongest isolation, four services) or one container with a tiny s6 supervisor. The Go release is one container today, so this is a visible change for operators.

### D-18 Helper processes: sibling services under the container supervisor, framed protocol over Unix domain sockets
**Fact (verified upstream):** Rattle `std::process` exposes only `abort`, `exit`, `id` and `ExitCode`. There is no spawn, exec, wait or kill, and `std::thread` is the only way to start concurrent work. The main binary therefore **never starts, stops or restarts** `nt-tls` or `nt-native`. An earlier draft called them "child processes"; that was wrong and is corrected everywhere in the plan.
Alternatives: (a) call `fork`/`execve`/`posix_spawn` through FFI from the app (more foreign code in the proved binary, a process-creation axiom, signal and zombie handling written by us; rejected); (b) run the helpers as **sibling processes started by the container supervisor** (pick); (c) link the helper libraries into the app (rejected in D-01).
**Pick (b).** Rules:
1. **Who starts what.** The supervisor owns start order, restart, backoff, health checks and resource limits. Two supported shapes (owner picks, D-17 item 7):
   - **V1 (default): compose project with separate services** `proxy`, `app`, `nt-tls`, `nt-native`. Sockets live in a directory volume (`/run/nutreek`, tmpfs-backed, mode 0750; the helper uid owns the socket, `app` is in the shared group). Each service has its own sandbox: `nt-native` with no network at all, `nt-tls` with egress only, read-only root file system, own seccomp profile, `mem_limit` and `pids_limit`. `restart: unless-stopped` plus a `healthcheck` on every service; `app` starts after the helpers are healthy but can also start alone (see 4).
   - **V2 (single-container operators): one image with a tiny init/supervisor as PID 1**, for example `s6-svscan` (s6-overlay style), running three `longrun` services (`nutreek`, `nt-tls`, `nt-native`) with a `finish` script per service for backoff and a crash-loop cap, and a uid drop per service. `tini` alone is **not** enough: it reaps zombies and forwards signals but does not restart anything. Isolation is weaker than V1 (shared network namespace and mounts); documented as such. The container restart policy still covers the supervisor itself.
   - Not supported: the app spawning anything. Operator subcommands (`nutreek-migrate`) are run by the operator, not by the server.
2. **Transport.** Unix domain sockets, one listener per helper (`tls.sock`, `native.sock`), paths from new additive variables (`NUTREEK_TLS_SOCK`, `NUTREEK_NATIVE_SOCK`). Access control is file permissions (only the app is in the socket group) plus a check of the peer's uid on both sides (`getsockopt_peercred`, R-F1). std has `UnixStream`, so this is the planned transport. **Fallback** only if S10 finds it unusable: the same frames over TCP on a private, unpublished network (V1) or `127.0.0.1` (V2). It has no file permissions and no peer uid, so it needs a shared random token in the first frame; weaker, the decision is recorded and the threat rows are in doc 11 s2.1.
3. **Framed protocol** (schema checked in, versioned). Frame = `u32 length` (big-endian, counts the bytes after it) | `u8 protocol version` | `u8 kind` | `u32 request id` | payload. Per-op maximum sizes are part of the schema (control frames 64 KiB; image frames up to the upload limit plus headroom). Ops: common `ping`/`pong` (version, uptime, build hash; a version mismatch makes the client refuse the helper); `nt-tls`: `dial(ip, port, server_name, mode)`, `data`, `upgrade_tls`, `close`, with **one socket connection per tunnel** that stays framed, so no byte of one tunnel can reach another and STARTTLS needs no out-of-band signal; `nt-native`: `verify_signature(alg, public key, message, signature)` with `alg` one of the ten of D-05, `ecdh_p256`, `sign_es256`, `image_process`, optional `bcrypt` (H-P6) and `inflate` (D-14). Every request carries a client deadline and helpers enforce their own limits. The codec in `nt_native_client` is total on arbitrary bytes, checks lengths before allocating, and is **proved**; the peer's behaviour is **assumed** (A-06, A-07, A-19).
4. **Health, restart and degradation.** Each helper has a `-healthcheck` flag (connect to its own socket, send `ping`, exit 0 or 1) used as the supervisor's health command. The app connects lazily with a connect timeout, applies a per-request deadline, reconnects with bounded backoff, never retries non-idempotent steps (for example SMTP after `DATA`), and keeps a small proved circuit-breaker state machine per helper. With a helper down, **core features keep working** (Today, food logging, planning, shopping, password login unless bcrypt moved to `nt-native`). Passkeys, OIDC, Web Push, photo processing and every outbound HTTPS or SMTP feature return a typed `HelperUnavailable` error (503 for the API, a normal error message in the UI) and a log line. No path panics. `/healthz` keeps its Go contract (F-003, app liveness only); helper state appears in `/readyz` and in the owner panel.
5. **Observability and limits.** Each helper logs to its own stdout/stderr through the supervisor; helper CPU and RSS are counted in doc 06 runs.
6. **Tests** (doc 10 FX-helper): `SIGKILL` each helper mid-request, start with a helper missing, socket permission checks, codec fuzzing, the same runs under V1 and V2.
Trade-offs: the Go release is a single container, so V1 means four services and a compose file as the supported install (a parity gap in the same family as DV-14); V2 keeps one container at the price of weaker isolation. Both depend on the supervisor behaving as configured (A-19).

---

## 2. Crate / module layout

Dependency direction (arrow = "depends on"; no arrows upward, none sideways within a layer except where noted):

```
main (nutreek, nutreek_demo)
  -> nt_web ---------------------------+
  -> nt_jobs ---------------------+    |
  -> nt_auth -----------------+   |    |
                              v   v    v
              nt_integrations   nt_store (impl of ports)      nt_http
                    \              |                           /
                     +--->  nt_app  (use-cases, ports/traits) <+
                                   |
                                   v
                            nt_domain (pure)
                                   |
                  nt_text, nt_crypto, nt_time  (pure utilities)
                                   |
                              nt_shared (contracts)
```

`nt_store`, `nt_integrations` and `nt_auth` implement **ports** defined in `nt_app`; `nt_app` and `nt_domain` never import them (dependency inversion), and the composition root `main` wires concrete types via generics (no dynamic dispatch assumed; whether trait objects are usable is NYV).

| Crate | Layer | Contents | Depends on | Target proof status | FFI |
|-------|-------|----------|-----------|---------------------|-----|
| `nt_shared` | contracts | ids, newtypes (`UserId`, `Grams`, `Kcal`), error enums, route table constants, feature keys, units `g/ml/pz` | core | proved (`#[total]` constructors) | none |
| `nt_time` | util | civil dates, week arithmetic, semver-free timestamps | shared | proved | none |
| `nt_text` | util | JSON, form/multipart, URL, escape functions, `Html`, Accept-Language, float parse/format, i18n catalog loader, QR code encoder (SVG) | shared | proved never-panics + escape postconditions; float parse/format **tested** (see doc 05 s.6.3); QR output **tested** by decoding it back | none |
| `nt_crypto` | util | SHA-1/256, HMAC, HKDF, bcrypt, AES-GCM, TOTP, base32/64, ct-compare | shared | memory safety + never panics proved; functional correctness **tested** vs RFC/NIST vectors; timing NYV | none |
| `nt_domain` | domain | macros (R-01,02,11,38), profile/BMR/TDEE (R-05..R-10), adherence (R-03,04), planner generator + Go-compatible RNG (R-12), shopping aggregation and precheck arithmetic (R-14..17), household (R-18,19), premium/subscription/coach decision functions (R-20..22), OFF parsing (R-28,29,31,32), barcode, store validation/estimate (R-25,26), SSRF predicate (R-24), recipe-import parse (R-33), photo geometry (R-34), semver (R-35), demo schedule arithmetic (R-37) | shared, time, text, crypto(only hashes where needed) | **proved**, `#[total]` with contracts wherever there is no IO | none |
| `nt_app` | application | use-case services, ports (`traits`) for repositories/clock/mail/fetch/RNG, transaction scripts (generate week, generate shopping list, merge rows, onboarding), authorization checks, premium middleware logic | domain, shared | `#[never_panics]` + contracts on orchestration order (e.g. `ErrWeekNotEmpty => no write`) | none |
| `nt_sqlite_sys` | persistence | raw `extern "C"` imports of the SQLite API (a small subset), axioms | shared | `proved = False` where required; axioms listed and reviewed | **in-process SQLite** |
| `nt_store` | persistence | safe wrapper (connection, statement, row decode, transactions), pool, own forward-only migration runner (`schema_meta`; `goose_db_version` is only read, 09 s2.3), repositories implementing `nt_app` ports, row decoders that reject non-finite floats | sys, app (ports), shared | wrapper `never_panics`; contracts about statement lifetime proved relative to axioms; SQL semantics **assumed/tested** | via sys |
| `nt_http` | transport | HTTP/1.1 parser/serializer, server loop, router with `Guard` types, cookies, middleware primitives (headers, request log, rate limit, CSRF primitives), HTTP/1.1 client for outbound | text, shared | parser/serializer proved total; server loop `never_panics`; socket behaviour **assumed** | none |
| `nt_auth` | adapter | login/register, session lifecycle, password change invalidation, password reset, TOTP/email code/recovery codes, WebAuthn (CBOR/COSE parse), OIDC (state, nonce, PKCE, JWT checks), API tokens | app, crypto, http, text | predicates/state machines proved; crypto calls to helper **assumed** | via `nt_native_client` |
| `nt_integrations` | adapter | OFF client/dump/delta/reconciler glue, store-plugin client and the built-in stores (in Go in-process handlers from the `nutreek-store-plugins` module, here in-process Rattle modules behind the same interface, F-039), mailer (SMTP state machine), Web Push (VAPID, RFC 8291), recipe fetcher, update checker, photo pipeline client | app, http(client), text, `nt_native_client` | protocols' pure parts proved; network behaviour **assumed** | via helpers |
| `nt_native_client` | adapter | framed RPC to `nt-tls` / `nt-native` over Unix domain sockets (D-18), request/response codec, timeouts, reconnect with bounded backoff, per-helper circuit breaker; **no process management** (the supervisor owns start, restart and health) | text, shared | codec proved; peer behaviour **assumed** | process boundary |
| `nt_jobs` | adapter | schedulers (D-12) | app, integrations, time | `decide` functions proved; loops never_panics | none |
| `nt_web` | presentation | handlers for the 237 routes, generated templates, view models, HX header logic, i18n use, static file serving | app, http, auth, text | handlers `never_panics`; generated code verified by compiler; DOM parity **tested** | none |
| `nt_demo` | demo only | demo seed content, `Prepare`, `Start`, purge | app, store | like `nt_app` | none |
| `nutreek` (bin) | root | config parse, wiring, start-up order, `-healthcheck` flag | all (non-demo) | `main` is unconfined (does IO) | via deps |
| `nt-tls`, `nt-native` (helpers) | separate binaries | C + vetted libs, seccomp, rlimits; tiny `main` | n/a | **`proved = False`, not Rattle-verified** | native |

`proved = False` budget (allow-list, each entry needs a recorded reason, a CI check fails on additions):
1. `nt_sqlite_sys` (extern block) - only if the toolchain requires it for crates containing imports; target: just this crate.
2. Any module that touches std items lacking contracts (`Box::new_uninit`, `spare_capacity_mut`, `set_times`, `home_dir`, `chown` are named in the std README as contract-less). We avoid them; if S-spikes find the HTTP server needs one, it is isolated in a leaf module.
3. Test-only support code.
4. Helper binaries are outside Rattle's verification entirely (C).
Everything else is built with proofs on in release.

---

## 3. FFI and trust-boundary layers (contract assumed at each)

Detailed contract text is in section 6 (register). Summary of what flows where:

| Boundary | Direction | Data | Foreign code | Assumed contract (short) | Id |
|----------|-----------|------|--------------|--------------------------|----|
| SQLite | in-process FFI | SQL text we build from constants, bound params, row values | SQLite amalgamation (pinned, hash-verified at build) | ACID, WAL, FTS5/bm25 results, `step/finalize` pointer lifetimes, text/blob lengths honest, `THREADSAFE=2` rules respected | A-01, A-02, A-04 |
| libc/pthread | in-process | process start, threads, `exit` | libc used when FFI present | does not corrupt Rattle stacks within foreign-stack room | A-03, A-14 |
| Reverse proxy | network, inbound | HTTP/1.1 plaintext on private net | off-the-shelf proxy | TLS/cookie `Secure` truth, XFF sanitation, buffering, compression | A-05 |
| TLS tunnel `nt-tls` | sibling process (supervisor-started), Unix domain socket, framed | `dial(ip, port, name, mode)` + byte stream | C + vetted TLS library | verifies certificates/hostnames, connects only to the given IP, no data cross-talk between tunnels | A-06 |
| `nt-native` crypto | sibling process (supervisor-started), Unix domain socket, framed | verify/sign/ECDH requests | C + vetted crypto lib | pure functions, correct results, bounded buffers | A-07 |
| `nt-native` image | sibling process (supervisor-started), Unix domain socket, framed | image bytes -> JPEG bytes | libjpeg/libpng-class libs | decodes or errors, never hangs beyond rlimit, output dims as requested | A-07 |
| Kernel/CPU | platform | all | Linux 6.18-like, x86-64-v3 | per THREAT_MODEL | A-08 |
| RNG | `getrandom` syscall in std | 32-byte tokens | kernel | unpredictable, non-blocking after boot | A-09 |
| Clock | std time | wall + monotonic | kernel | monotone enough, UTC | A-12 |

SQLite-specific rules: the SQL strings are `const` or built from constants plus placeholder lists whose length is a proved function (`placeholders(n)`); user data is only ever bound. Variable-length `IN (...)` lists are chunked (audit flagged unchunked lists vs the 32,766 variable limit as a latent defect, OC-04 in doc 06). Row decoding functions (`decode_ingredient`) turn SQLite NULL/NaN/Inf into `Result` errors at the boundary so that every domain function can state finiteness as a precondition.

---

## 4. Feature groups to modules (all 50 features)

Priority from `02`: P0 24, P1 14, P2 12. "Rules" are R-xx from the domain audit. Phase column refers to section 9 milestones.

| Group | Features | Rules | Modules | Phase |
|-------|----------|-------|---------|-------|
| G1 Shell, ops, delivery | F-001 shell/nav, F-002 static+cache-bust, F-003 `/healthz`, F-004 landing, F-014 headers + request log, F-015 compression (delegated to proxy), F-049 boot/scheduling/ops, F-050 build/release/CI | - | `nt_http`, `nt_web`, `nutreek`, `nt_jobs`, build files | M3 |
| G2 Identity and session | F-005 register, F-006 login/logout, F-007 session invalidation on password change, F-008 password reset + recovery mail, F-009 2FA (TOTP, email code, recovery codes), F-010 passkeys, F-011 OIDC, F-012 rate limit + client IP, F-013 CSRF | R-36 (mail) | `nt_auth`, `nt_crypto`, `nt_text` (enrolment QR), `nt_http`, `nt_integrations` (mailer), `nt_native_client` | M3 (F-005..007, 012, 013), M5 (F-008..011) |
| G3 Locale and look | F-016 i18n runtime, F-017 appearance | Accept-Language matcher | `nt_text`, `nt_web` | M3 |
| G4 Nutrition core | F-018 macros, F-019 pieces | R-01, R-02, R-11, R-38 | `nt_domain::macros`, `units` | M1 |
| G5 Planner | F-020 dashboard (with reminders stored as `meals` rows and drag-and-drop reorder), F-021 picker/replace, F-022 adherence/streaks/ranking, F-023 move/customize/cheats/household split, F-024 templates + generation, F-025 nutritionist plan editor | R-03, R-04, R-08b, R-12, R-13 | `nt_domain::{adherence, planner}`, `nt_app::plan`, `nt_store::plans`, `nt_web::plan` | M4 (F-020..023), M5 (F-022, F-024, F-025) |
| G6 Activity | F-026 workouts, water, daily goal | R-38, R-39 | `nt_domain::activity`, `nt_app`, `nt_store`, `nt_web` | M4 |
| G7 Shopping | F-027 list, merge, precheck, manual items, search, sections, swipe, own order, keep-awake | R-14..R-17 | `nt_domain::shopping`, `nt_app::shopping`, `nt_store::shopping` | M4 |
| G8 Recipes | F-028 library, F-029 import from URL, F-030 photos | R-11, R-24, R-33, R-34 | `nt_domain::{recipe, recipe_import, photo_geom}`, `nt_integrations::{fetch, photo}`, `nt_native_client` | M4 (F-028), M6 (F-029, F-030) |
| G9 Catalog and OFF | F-031 ingredients/categories/OFF import and "move uses", F-032 OFF DB | R-28..R-32 | `nt_domain::off`, `nt_integrations::off`, `nt_store::{ingredients, off}`, `nt_jobs::off_*` | M4 (F-031), M5 (F-032) |
| G10 Body metrics | F-033 onboarding/profile/indices, F-034 weight log + trend, F-035 statistics + adaptive TDEE | R-05..R-10 | `nt_domain::{profile, tdee, stats}` | M4 (F-033, F-034), M5 (F-035) |
| G11 Settings and data | F-036 settings hub, F-037 export/import | - | `nt_web::settings`, `nt_app::export`, `nt_text` (JSON) | M4, M5 |
| G12 Household and stores | F-038 household, F-039 price stores + estimate | R-18, R-19, R-25..R-27 | `nt_domain::{household, stores}`, `nt_integrations::stores`, `nt_crypto` (sealed token) | M5 |
| G13 Notifications and PWA | F-040 reminders/Web Push, F-041 manifest + service worker | R-23 | `nt_integrations::push`, `nt_native_client` (ECDH/ES256), static assets | M6 |
| G14 API and admin | F-042 API tokens + REST v1, F-043 admin tokens, F-044 owner panel | R-20 | `nt_auth::tokens`, `nt_web::{api, admin}` | M5-M6 |
| G15 Commercial and social | F-045 premium + subscriptions, F-046 coach mode | R-20..R-22 | `nt_domain::{premium, subscription, coach}`, `nt_app::gating` | M5 |
| G16 Meta | F-047 update notice, F-048 demo | R-35, R-37 | `nt_integrations::updates`, `nt_demo`, `nt_jobs` | M6 |

Persistence additionally covers the 56 tables (including the `off_products_fts` FTS5 virtual table) and 57 migrations; migration runner details are in doc 05, sections 3.8 and 7; what a migration may do is in doc 09, section 2.3.

---

## 5. HTTP/URL contract kept with the Go API

1. **Route table as data**: extract the 237 routes (method, chi pattern, middleware chain, auth, demo flag) from `audit/http-ui.md` into `contract/routes.tsv`. The Rattle router is generated from or checked against it; a test enumerates both and fails on any difference (method, path pattern, guard).
2. **chi semantics**: the router implements the pattern forms actually used (static, `{param}`, trailing wildcard) with chi's precedence, and a test passes every route's example path. Path-cleaning, trailing-slash and 404/405 behaviours are copied from observed Go responses (corpus), not assumed.
3. **Characterization corpus**: run the Go app (not the live instance) in a build container with a fixed clock, fixed seeds, a synthetic dataset and fixed secrets generated for the test; record for each route x scenario: status, selected headers (`Location`, `Set-Cookie` attributes, `Content-Type`, `HX-*`, `Cache-Control`, `Content-Encoding` through the proxy), body. Normalise volatile parts (CSRF tokens, request ids, timestamps) and compare DOM trees, not bytes. JSON endpoints (`/api/v1/*`, `/admin/*` token endpoints, notifications, passkey begin/finish, off-status) are compared structurally.
4. **DB-state diff**: after each mutating scenario dump affected tables from both implementations run against copies of the same snapshot; compare normalised rows (ignoring autoincrement ids order where Go uses map iteration, e.g. shopping `sort_order`).
5. **Behavioural rules** have golden vectors generated by the Go oracle (doc 05, section 6.1).
6. **Deviation register** (`docs/porting-plan/deviations.md`, to be created at M0): every intended or unavoidable difference (DV-xx) with owner sign-off. **The numbering and the text of every entry are in doc 10 s2.5** (DV-01 to DV-16); this document only cites them. The ones that come from decisions here: DV-01 Bearer requests exempt from CSRF, DV-10 sessions start again once, DV-14 mandatory reverse proxy, DV-15 non-finite stored floats rejected at decode, DV-16 fixed summation order in shopping totals. arm64 is dropped by decision (OQ-01/OQ-02) and needs no entry.
7. Parity gate: a feature is "done" when its routes' corpus, its rule vectors, and its DB-diff scenarios pass; the replacement gate is 50/50 features + empty unsigned deviation list.

---

## 6. Trust-boundary and assumption register

Every row is an assumption **not proved**. This table is the source for the "assumed" category in doc 05. Each needs: owner of the check, how we reduce the risk, how we would notice a violation.

| Id | Assumption | Contract text we rely on | Mitigation / detection |
|----|------------|--------------------------|------------------------|
| A-01 | SQLite behaves as documented | Statements return correct rows, transactions are atomic and durable at `synchronous=NORMAL` WAL semantics, `BEGIN IMMEDIATE` serialises writers, FTS5 `MATCH` + `bm25` rank as in the Go build, `foreign_keys` pragma honoured outside transactions | SQLite's own tests (upstream), pinned version + SHA-256 of the amalgamation, our differential DB suite, `PRAGMA integrity_check`/`foreign_key_check` at start (report only) |
| A-02 | Our FFI declarations match the C ABI and lifetime rules | Pointer from `sqlite3_column_text` valid until next `step/reset/finalize`; `sqlite3_bind_*` with transient copy; byte lengths exact; handles not shared across threads (`THREADSAFE=2`); `sqlite3_close_v2` after finalize | The axioms are printed in `nt_sqlite_sys.verdict.axioms` and checked into `axioms.lock`; reviewed by hand at every change; ASan/UBSan C-side test build in CI (outside Rattle) |
| A-03 | libc/pthread (musl or LLVM libc, whichever the Rattle FFI image links) | Starts the process, creates threads, runs `exit` handlers, does not touch Rattle stacks beyond `--foreign-stack` | Set `foreign_stack` deliberately, test with large SQL; keep exit path trivial |
| A-04 | File-format and FTS compatibility between the modernc-embedded SQLite (used by Go) and ours | Databases written by Go open unchanged; FTS5 index tokenisation is compatible (or rebuilt) | Open copies of a real snapshot, run `integrity_check`, FTS `integrity-check`, compare search results with Go on a corpus; if tokenisers differ, stop and decide, because a rebuilt index changes a Go table |
| A-05 | Reverse proxy | Terminates TLS; forwards only well-formed requests; replaces `X-Forwarded-*`; buffers slow clients; compresses; does not alter bodies otherwise | Compose file + integration test through the proxy; cookie `Secure` is decided from `X-Forwarded-Proto` of the trusted proxy only |
| A-06 | `nt-tls` helper | Verifies the certificate chain and server name; connects to the **given** IP; strict TLS versions; closes on error; one tunnel's bytes never reach another | Helper tests against a local test server with good/bad/self-signed/expired certs; fuzz the RPC; seccomp allow-list |
| A-07 | `nt-native` helper (crypto + image) | Crypto ops return correct verdicts, never read past buffers, constant memory per request; image op terminates under rlimits and returns valid JPEG or an error | Known-answer tests (Wycheproof-style vectors), fuzzing of the image path, rlimit + seccomp, one image at a time |
| A-08 | Kernel, CPU and sandbox | x86-64-v3, behaves like Linux 6.18, no seccomp filter blocking needed calls, resource limits adequate (THREAT_MODEL) | Spike S1 under the real Docker default profile; startup self-check of `/proc/cpuinfo` flags |
| A-09 | RNG source | Unpredictable bytes, no short reads ignored | Loop until full read, abort start-up on failure; test that two consecutive tokens differ and tokens are 32 bytes |
| A-10 | std I/O contracts (net, fs, time, process, signal) | Partial in the std README (e.g. nothing says `poll` answers for each entry, `recvfrom` gives a sender) | We use the narrowest API surface; behaviour covered by tests; timeouts NYV (S11) |
| A-11 | Build chain | Bazel, rules, caches, SHA-256, rustup toolchain, base images | Pinned versions and hashes; release builds from a clean cache; no `--unproved` artifact is ever released; cache not shared across trust levels (docs warn) |
| A-12 | Clock and tz data | Wall clock UTC, mostly monotone; tz file if used | Clock injected; skew test; tz file pinned |
| A-13 | Browser-side code (HTMX 2, SortableJS, Shepherd, zxing wasm, 36 first-party JS files) | Unchanged vendored assets, served as before | Hashes pinned in `VERSIONS.txt`; CSP unchanged in Phase A (DV-03); out of proof scope |
| A-14 | Foreign stack size | SQLite and helper-bound calls fit in `--foreign-stack` | Explicit setting; test with the largest query |
| A-15 | Float mode | Round-to-nearest-even, subnormals, no traps (compiler does not check) | Differential tests vs Go, startup self-test of a few exact float identities |
| A-16 | The Go app is the specification | Where the audit says "Go behaviour is X", X is what the owner wants preserved, unless in the deviation register | Audit has "unverified" markers (U-xx); each U-xx closed by running the Go oracle |
| A-17 | Production data satisfies schema invariants | FK integrity, finite floats, in-range values | `foreign_key_check` and a read-only data-quality scan on a copy before cutover |
| A-18 | Upstream Rattle/AnTT soundness | Kernel and elaborator correct modulo documented open holes | Threat-model listing re-read at each toolchain bump; independent re-check of key theorems (bootstrap/recheck) where available; recorded in doc 05 s.8 |
| A-19 | Container supervisor (compose or s6) | Starts `nt-tls` and `nt-native` before or alongside the app, restarts them on exit or failed health check with backoff, enforces resource limits, keeps the socket directory permissions (0750, shared group). Needed because Rattle std cannot spawn processes (D-18) | Kill-and-recover integration test for each helper (doc 10 FX-helper); the app starts degraded and reports helper state in `/readyz`; supervisor configuration reviewed with the compose file |

---

## 7. Deployment

- **Runtime image** (Linux x86-64 only): non-root, `/data` volume for the SQLite file, static assets under `/app/static`, i18n catalogs under `/app/locales`, migrations under `/app/migrations`. Contents: `nutreek` in the app image; `nt-tls`, `nt-native` and the CA bundle in a helper image (or the same image with another entrypoint) so that each service gets its own sandbox (D-18). Base image: minimal (distroless or scratch-like) if the FFI binary links statically (S1/S6 to confirm); otherwise a minimal glibc/musl base.
- **Compose** (D-18 V1): `proxy` (TLS, ports 80/443) -> `app` (plain HTTP on the internal network); `nt-tls` (egress network only) and `nt-native` (no network) as separate services; a socket directory volume (`/run/nutreek`) shared by `app` and the helpers; restart policy and healthcheck on every service, using each binary's own `-healthcheck` flag (distroless has no curl). Single-container variant (D-18 V2): a tiny s6 supervisor as PID 1 running `nutreek`, `nt-tls` and `nt-native`. The app never starts helpers itself.
- **Build container** (multi-stage, all pinned by digest):
  1. `rattle-toolchain`: builds the compiler from the pinned snapshot; 4-6 h, 32 GiB. Published as an image/artifact keyed by compiler commit + Bazel version; never rebuilt per CI run (spike S2; the bootstrap and cache trust notes in THREAT_MODEL apply).
  2. `assets`: Tailwind v3.4.17 standalone CLI, template generator, i18n key check.
  3. `helpers`: C compile of pinned SQLite amalgamation (hash-checked), TLS and crypto/image libraries, helper binaries, ASan/UBSan test run.
  4. `nutreek-build`: `rattle build` **with proofs** for all crates and tests; `axioms.lock` diff gate; artifacts `nutreek`, `nutreek_demo`.
  5. `runtime`.
- **Developer loop**: `rattle build --unproved --incremental --watch` for iteration (explicitly no guarantees); `.dev` targets recheck incrementally; CI runs the full proof build.
- **CI gates**: proofs on, `proved=False` allow-list unchanged, `axioms.lock` unchanged, route table equality, golden corpus, differential vectors, i18n parity, demo absent from `nutreek`, container starts under the default Docker seccomp profile, `PRAGMA integrity_check` on migrated snapshot.
- **Release/update**: the update notice (F-047) reads the same version list as today; version string rules (R-35: `vX.Y.Z` only) preserved. Image tags and multi-arch manifest: amd64 only (D-17).
- **Observability**: request log format preserved (F-014), `/healthz` contract preserved (F-003), log level and fields as in Go; each helper logs to its own stdout/stderr through the supervisor, same line prefix scheme.
- **Backup/rollback**: before first run of the Rattle binary on live data take a SQLite backup (online backup API through the wrapper or file copy while stopped). Phase A migrations follow the one rule of doc 09 s2.3: new tables, nullable or defaulted columns and non-unique indexes only, recorded in `schema_meta`. Performance indexes (doc 06) fit that rule if they are not unique. Rollback to Go is a restore of the pre-migration backup, or an `export-go` file when later writes must be kept; Go is never started on the migrated file itself. The pre-migration backup is kept until the window closes.

---

## 8. Testing architecture (supports "tested" category)

| Layer | Technique |
|-------|-----------|
| Pure domain | unit + property tests inside the Rattle build (the build runs `#[test]`s); differential vectors generated by a Go program from the oracle (inputs and outputs as TSV/JSON, checked in) |
| Parsers (HTTP, JSON, OFF, JSON-LD, multipart, URLs) | fuzzing with a coverage-guided external fuzzer on the unproved build (`--unproved`) plus corpus from Go tests; proofs cover totality, fuzz covers semantics |
| Persistence | repository tests on an in-memory/ephemeral SQLite from the **migrated Go schema**; cross-tenant matrix from the route table; schema equality test (Go goose result vs the baseline snapshot used for fresh installs, `sqlite_schema` dump) |
| HTTP | corpus replay (section 5), through the proxy for header behaviour |
| Integrations | fake upstream servers for OFF, plugins, SMTP, push; TLS tests with a local test CA |
| End-to-end | scripted browser flows for the P0 journeys (register, plan a week, shopping list, log weight/water), run against Go and Rattle, compare DOM snapshots |
| Soak/perf | doc 06 |

---

## 9. Milestones (ordering and gates, no calendar estimates)

- **M0 Foundations and spikes** (reconciled with `12-implementation-roadmap.md`: phases P01-P04 and milestones MS-0 showcase PoC and MS-1 go/no-go sit inside M0; M1-M7 map to P05-P19) (gate: all green or the owner is told which assumption fails): S1 toolchain in container + seccomp, S2 cached toolchain artifact, S3 pure function with proof + 10,000-vector differential, S5 verified parser on hostile input, S6 SQLite FFI + FTS5 + axiom review, S7 outbound TLS via helper, S8 crypto vectors, S9 upstream/fork policy, plus new: S10 helper IPC latency (also `UnixStream` and the peer uid check, framed protocol, and the supervisor wiring of D-18: compose services, the s6 single-container variant, restart, health, socket permissions), S11 behaviour of `TcpStream` timeouts / socket options, S12 proxy selection, S13 crypto library selection, S14 RNG, S15 signals and graceful shutdown, S16 time zones, S17 replay of the 57 migrations into the baseline snapshot (all plain SQL, no Go function), S18 closed (SCS payload is not converted, D-09). Also create `routes.tsv`, deviation register, oracle vector generator.
- **M1 Pure core**: `nt_shared/time/text/crypto/domain` with contracts, proofs, vectors. Gate: all R-xx marked "proof candidate: yes" are proved or explicitly reclassified.
- **M2 Persistence**: sys + store + migration runner; opens a copy of a real snapshot; repository suites; N+1 and index findings measured (doc 06).
- **M3 Server and shell**: HTTP server, router/guards, sessions, CSRF, rate limit, i18n, static, healthz, login/register, layout (G1, G3, part of G2).
- **M4 P0 features**: G4, G5 core, G6, G7, G8 library, G9 catalog, G10 core, G11 settings.
- **M5 P1 features**, **M6 P2 features** (incl. helpers for passkeys/OIDC/push/photos/import).
- **M7 Parallel run and cutover**: both builds against synthetic and then copied production data; owner-approved light read-only timings (doc 06); signed deviation register; backup; switch; Go retained for the rollback window.

Kill/escalation criteria (stated so they are decided early): if S1/S2 cannot produce a reproducible toolchain in CI, if S6 shows the SQLite integration cannot be proof-checked at all, or if S3/S5 show proof effort per rule family is unaffordable, report to the owner with measured data; the owner may then change scope. Nothing in this plan pre-empts that choice.

---

## 10. Open questions (audit gaps that affect the design)

1. ANSWERED: SCS session payloads are Go-specific and are not converted (D-09, DV-10).
2. ANSWERED: all 57 migrations are SQL files, none is a Go function (S17).
3. Time-zone model (U-26) and tz data needs.
4. ANSWERED: `VACUUM INTO` on a ticker, off by default, every 24 h, newest 7 kept (D-12).
5. ANSWERED: SIGTERM, then `srv.Shutdown` with 10 s (D-07).
6. ANSWERED 2026-12-20 (OQ-02): the owner has no arm64 deployments; x86-64 only.
7. Float formatting call sites in templates (`%.0f`, `%.1f`, `%g`?) - inventory needed for doc 05 s.6.3.
8. Whether `fmt`-style number formatting uses the Italian locale (decimal comma) in the UI.
9. Exact bodies of password-reset, email-code and API-token hash formats (audit says "hash algorithm in DB layer - not verified").
10. Whether Rattle supports trait objects and what HTTP/1.1 features std sockets allow (half-close, `SO_REUSEADDR`).
