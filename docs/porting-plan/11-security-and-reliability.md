# 11 - Security and reliability

Status: design proposal and threat review. Nothing here has been implemented or tested. Findings about the current app come from `01`, `02` and the raw audits (static reading; the audits did not run the app, did not exploit anything, and the "inferred" items are marked). Statements about Rattle come from `03` (documentation-level; no compiler was built). Compatibility notes refer to `09` (data migration) and `10` (parity matrix, divergence register DV-xx).

Scope: the new app as designed in the brief (one Rattle process with SQLite linked in through FFI; TLS client, asymmetric crypto and image codecs in the helper services `nt-tls` and `nt-native`, doc 04 D-18; x86-64 Linux, Bazel, container behind a TLS-terminating reverse proxy). `03` also evaluates a hybrid (a Go shell kept in front of Rattle modules); where it matters, this document says what changes.

Decision tags: **[D]** needs an owner decision (from the `01` section 14 list), **[P]** proposed default, **[C]** compatibility constraint.

## 1. Assets, actors and trust boundaries

| Asset | Where | Why it matters |
|---|---|---|
| Health data (weight, workouts, plans, profile) | SQLite | personal health data of the owner and possibly others |
| Credentials: bcrypt hashes, API token hashes, recovery code hashes | SQLite | account takeover offline if the file leaks |
| Sealed secrets: plugin tokens, TOTP secrets | SQLite, key in env | second-factor bypass if both leak |
| VAPID private key | SQLite plaintext (DEF-28) | impersonate push sender |
| `NUTREEK_SECRET_KEY`, `NUTREEK_SESSION_KEY`, `NUTREEK_ADMIN_TOKEN`, SMTP and OIDC secrets | environment | the keys to everything above |
| Session cookies | browser | account access |
| Availability | single container | owner uses the app daily |

Actors: anonymous internet client (registration and login are open), authenticated user (may attack other users' data), malicious third-party content (recipe pages, OFF data, store plugins, OIDC IdP, push services), a compromised or hostile browser extension (out of scope), local attacker with the host file system (limited scope: backups and env files), supply chain (C libraries, Rattle itself).

Trust boundaries in the new design:

```
Internet --TLS--> reverse proxy (TLS, HTTP parsing, compression, limits)
                       |
                       | B1: HTTP/1.1 on the private network
                       v
  +------------------ nutreek (Rattle process) ------------------+
  | HTTP, JSON, CSV, CBOR/COSE/JWT and HTML parsers, inflate,    |
  | SHA/HMAC/HKDF/AES-GCM/bcrypt, SSRF decision, built-in stores |
  |   B2: FFI, in process ---> SQLite (the only foreign library) |---> data volume
  +--------------------------------------------------------------+
        | B3: Unix socket, framed            | B4: Unix socket, framed
        | tls.sock                           | native.sock
        v                                    v
   nt-tls (C, TLS client,               nt-native (C, signature checks,
   connects only to the given IP)       ECDH, VAPID signing, JPEG/PNG;
        |                               no network at all)
        | B5: TLS egress
        v
   OFF, SMTP, OIDC provider, push services, store plugins and stores,
   recipe sites, update server
```

Rule **[P]**: the Rattle HTTP server is **never exposed directly**. Reason: the HTTP parser is new, unaudited code, and `03` rates the platform research-preview and not security-audited. The reverse proxy normalises requests (smuggling, header size, slow clients) and terminates TLS. This differs from today's setup only if the owner currently exposes the Go server directly (its own stdlib parser is mature); `docker-compose.yml` publishes port 8080, so the docs must say "put a proxy in front" (the Go docs already assume one for `TRUSTED_PROXIES`).

Consequences of the helper boundary: a memory bug in the TLS, crypto or image library is contained in a process without the database, the environment secrets or the session table. What crosses B3 is every outbound byte in clear (SMTP password, OIDC client secret and code, plugin tokens, push endpoints); what crosses B4 is the VAPID private key for signing, public keys, signatures and photos. The threats on these sockets are in 2.1. If `bcrypt` moves to `nt-native` (H-P6), passwords cross B4 too.

## 2. Threat review of the current app, and what the new design does

Severity from `01` (High/Medium/Low) and confidence in the finding. "Compat" says what the change does to existing deployments, data, clients.

| # | Finding (current app) | Ref | Sev | New design | Compat | Decision/test |
|---|---|---|---|---|---|---|
| 1 | **CSRF path bug**: exemption glob `/api/*` does not match `/api/v1/*`; Bearer-only POSTs (water/weight/workout) get 403; code comment says exempt; no test; `/admin/*` glob also one segment only | DEF-01, F-013 | High (functional); Medium (security, wrong in the safe direction) | Exemption by **route class**, not glob: requests that authenticate **only** by Bearer token (no session cookie accepted on that route class) skip CSRF; cookie-authenticated requests always require the token, plus `Origin`/`Sec-Fetch-Site` check. Admin token routes: exempt because they carry no cookie auth. Exemption table is data checked by a test that enumerates every route. | Intentional divergence DV-01: Bearer POST starts working (it is what the API was meant to do). Clients that currently get 403 are unaffected. Offline queues keep sending the token (R-3) | **[D]** confirm intent; DH-csrf, SC-csrf in `10` |
| 2 | **Unused session key**: `NUTREEK_SESSION_KEY` mandatory in prod and in compose but not consumed | DEF-06 | Low | Give it a real role: HMAC key for (a) signing the session cookie value so tampered or random cookies are rejected before a DB lookup, (b) deriving CSRF token masks, (c) peppering the hash of session tokens in the DB. Still required in prod; same format (hex >= 64 chars). Rotation = all sessions invalid (documented). Alternative: accept and ignore, document as deprecated | **[C]** existing env files keep working (variable name, format, mandatory-in-prod rule unchanged). Rollback to Go ignores it as today | **[P]**, test: wrong key = login page |
| 3 | **CSP `unsafe-inline`** (script and style) and `wasm-unsafe-eval` | DEF-09, F-014 | Medium | **Phase A: exactly Go's policy** (`internal/app/router.go`): `default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: <OFF image host>; font-src 'self'`, with the same X-Frame-Options, nosniff, Referrer-Policy and Permissions-Policy. **After Phase A**, as a change of its own: first convert the handlers and scripts of 2.2, then a report-only header for one release, then `script-src 'self' 'wasm-unsafe-eval'` with `object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'` and a hardened `htmx.config`; last, `style-src` without `'unsafe-inline'` once the `style=` attributes are classes. `wasm-unsafe-eval` stays for the ZXing scanner | none in Phase A. Later: a nonce does not cover inline event handlers, so a page with one left breaks | DV-03, SC-headers, E2E |
| 4 | **No HSTS** | DEF-09 | Medium | Phase A: none from the app, as Go; an operator can set it at the proxy. Later, opt-in: `Strict-Transport-Security` in steps (5 min, 1 week, 1 year); `includeSubDomains` and `preload` only by explicit env (`NUTREEK_HSTS_*`), default off, since they affect other services on the domain | **[C]** none for data; for operators: once max-age is long, reverting to HTTP is blocked in browsers. Documented in upgrade notes | DV-03, SC-headers |
| 5 | **Login timing oracle** (no dummy hash for unknown emails) | DEF-07, F-006 | Low (inferred, not measured) | Always run one bcrypt verification (precomputed dummy hash of the same cost) for unknown or malformed accounts. Same for 2FA and reset paths where the response depends on account existence. Constant-time compare for all token checks (`03`: Rattle cannot prove constant time; use the compare of `nt_crypto`, written without secret-dependent branches, and document the timing as an assumption) | none | DV-02; SC-timing (statistical, 200+200 samples, bound as in `10` 6) |
| 6 | **Open registration**: no email verification, invite or captcha | DEF-08, F-005 | Medium | **Keep Go's behaviour: open.** Go always mounts `/register` outside demo and has no setting for it. An optional setting to close registration may come later as a feature of its own; its default stays `open`, and the shipped compose example does not change it. The docs tell operators of a private instance to limit `/register` at the proxy if they want to | **[C]** none | DV-07 (OQ-20) |
| 7 | **In-memory rate limits**: reset on restart; one bucket if proxy not trusted; login counter never reset on success | DEF-11, F-012 | Medium | Keep the per-IP fixed windows (parity, same limits table) and add **per-account** failure counters persisted in SQLite for password login (progressive delay capped at 15 min, never hard-lock a victim account: delay only, to avoid trivial DoS) alongside the existing DB lockout for MFA. Startup warning when requests arrive through a private address with an `X-Forwarded-For` header and no `TRUSTED_PROXIES` (Go logs a one-time warning; keep). Optional: proxy-level limits documented | **[C]** same limits visible to clients (429 on 6th attempt). New table without a foreign key (`09` 2.3), ignored by `export-go` | DH-ratelimit, restart test (DV-13) |
| 8 | **SSO and passkey logins skip local MFA** | DEF-10, F-010, F-011 | Medium | Parity default in Phase A (skip), with per-method options: passkey login counts as MFA only if the assertion has the user-verification flag; OIDC login skips local MFA only if the IdP reports a strong auth in `amr`/`acr` when `NUTREEK_OIDC_TRUST_IDP_MFA=true`, otherwise local MFA required. Password-confirmed linking already runs MFA (keep) | **[C]** users with a passkey and TOTP who currently log in with a passkey only would be asked for a code if the default flips; that is why the default stays parity until the owner decides | **[D]** DV-08; auth matrix |
| 9 | **SSRF: DNS rebinding in recipe import**: validate-then-fetch with two lookups; three different guards; import path does not block CGNAT; http allowed | DEF-29, R-24, F-029 | Medium | One `egress` module used by recipe import, store plugins, Web Push, update check, OFF client, OIDC discovery/JWKS, SMTP: (1) resolve the name once; (2) check **every** returned address with the proved `blocked(ip)` predicate (loopback, RFC1918, ULA, link-local, multicast, unspecified, CGNAT, the special ranges listed in R-23, IPv4-mapped unwrapped first, plus `169.254.0.0/16` metadata); (3) connect to the **validated IP literal**, keep the original host for SNI and `Host`; (4) redirects re-run steps 1-3 per hop, cap 5 (import) or 0 (stores/push), (5) body and time limits as today. Policy per client, as in Go: endpoints configured by the **operator** (OIDC issuer and the endpoints of its discovery document, SMTP host, OFF and update URLs) are **allowed on private addresses** in Phase A, with one warning in the log per endpoint, because Go has no guard there and a home identity provider or mail relay must keep working; no new variable is needed. Store plugins are public-only unless `NUTREEK_STORES_ALLOW_PRIVATE` is set. Recipe import and push endpoints (given by users) are always public-only. `blocked()` is an AnTT-proved predicate; pinning and the socket calls are not proved | stricter than the Go import guard (adds CGNAT); a recipe site resolving to CGNAT stops working (accepted). **[C]** `NUTREEK_STORES_ALLOW_PRIVATE` keeps working | SC-ssrf, rebinding DNS fake (first answer public, second private: connection must go to the first), GV-ssrf; issuer and SMTP host on a private address work and log a warning |
| 10 | **Plugin token sealing without KDF** (key = SHA-256 of `SECRET_KEY`); TOTP secrets presumably same (U-03) | DEF-29, R-27 | Medium | Envelope `nk1`: version byte, key id, per-row nonce, ciphertext+tag; key derived once at startup with a memory-hard KDF (Argon2id) from the operator secret with a stored random salt, then HKDF subkeys per purpose (`plugin-token`, `totp`, `vapid`); AAD = purpose + table + row id (a sealed value cannot be moved to another row or purpose). Key rotation: `NUTREEK_SECRET_KEY_PREVIOUS` read-only for re-seal. The rule "minimum 16 characters" stays; add a warning below 20 or low-entropy patterns | **[C]** reads legacy `v0` (R-27 format) so imports work; Phase A **writes `v0`** so rollback to Go still opens secrets; re-seal to `nk1` only in Phase B (`09` 7.6). After re-seal Go cannot read them; `export-go` after that point is not supported for sealed columns | MG-05, FX-crypto, SC-seal (tamper, move across rows, wrong key) |
| 11 | **VAPID private key stored in clear** | DEF-28 | Medium | Seal with `nk1` (purpose `vapid`) in Phase B; until then file-level protection only. If `NUTREEK_SECRET_KEY` is unset, keep plaintext as today (parity) and log a warning | Phase B only (Go reads it plain) | MG-11 |
| 12 | **Server timeouts**: only `ReadHeaderTimeout` 10 s | DEF-12 | Low | Read-header 10 s, read-body (per route class, 30 s; photo upload 60 s), write 60 s (shopping list), idle 120 s; max header 16 KiB; per-route body caps; max concurrent connections and per-IP concurrent limit at the app; the proxy adds its own | none | PF-11 |
| 13 | **Fail-open premium gating** | DEF-13, F-045 | Medium | Keep decision order (parity); extract as a pure function with the truth table. On DB error: allow (parity) but log at WARN with a counter; flip to deny under `NUTREEK_GATING_FAIL=closed` | **[C]** default parity | **[D]**, GV-gating |
| 14 | **Reset token in URL path** (logs of proxies) | DEF-43 | Low | Keep the link shape (emails in flight must work); the app masks tokens in logs (parity); on GET render a page that exchanges the path token for a POST with the token in the body and sets `Referrer-Policy: no-referrer` for this route; docs say to mask `/reset/*` in proxy logs | none | SC-log |
| 15 | **Sessions not tied to users**, gob blobs | DEF-27 | Low | New table with a plain `user_id` and **no foreign key** in Phase A (`09` 2.3): the application deletes all sessions of a user in the transaction that deletes the user, and the user's other sessions in the transaction that changes the password (the current one goes on, as in Go); the weekly check reports orphans; a foreign key can come in Phase B. Token stored as HMAC-SHA-256 hash (DB leak does not give sessions); idle and absolute expiry as today (7 d / 30 d); cookie flags unchanged | one new login per device at cutover (`09` 8, DV-10); Go's `sessions` rows stay unread | MG-06 |
| 16 | **Email uniqueness**: the application lowercases and trims the email on create and on lookup (`internal/db/users.go`), so accounts that differ only by case cannot be made through the app; only the index is case-sensitive, so a row edited by hand could break the rule | DEF-39 | Low | Keep the same normalisation in every path that takes an email. Phase B: unique index on `lower(email)` as a safety net | none. The duplicate census (`09` 11) is a check only | DV-06, MG-11 |
| 17 | **Export labelled GDPR but incomplete** | DEF-38 | Medium (privacy) | Keep `/settings/export` byte-identical in Phase A (F-037); add a versioned complete export (all user-owned tables, photos) as a new endpoint. Account deletion removes all user rows (verified by an orphan query test) | additive | SC-delete |
| 18 | **Account deletion fails** for ingredient authors | DEF-02 | High (functional) | Phase A: the application clears `created_by` in the deletion transaction, no DDL. Phase B: the FK policy of `09` Q-M-03 (default SET NULL) by table rebuild | no schema change in Phase A (`09` 2.3) | DV-04 |
| 19 | **API tokens**: no scopes, no rate limit, `last_used_at` written on every call | F-042 | Medium | Keep format and hash (compat); add per-token rate limit and optional scopes in a later phase (not parity); write `last_used_at` at most once per minute per token (reduces write amplification) | **[C]** existing tokens keep working | SC-api |
| 20 | **Admin token**: `X-Admin-Token`, constant-time compare, 404 when unset | F-043 | Low | Same; compare in `nt_crypto`; add audit log line (no value) per call | none | DH-admin |
| 21 | **Photo upload**: decode cost, memory | F-030 | Medium | Same caps (16 Mpx, one decode at a time, size cap before CSRF); decode in the `nt-native` helper (no network, memory and process limits, one image at a time); re-encode drops metadata; EXIF orientation: **apply** (fix DEF-30) behind the parity row decision | image bytes differ from Go for rotated photos (intentional) | FX-image, PF-08 |
| 22 | **Cookies** for theme/language not HttpOnly (JS writes them) | F-017 | Low | Keep (needed by JS); contain no secrets; `SameSite=Lax`; `Secure` in prod | none | SC-headers |
| 23 | **Webhook/push endpoints** logged? Go rewrites transport errors to hide the endpoint URL | R-23 | Low | Keep the scrubbing rule; endpoints are bearer-secrets | none | SC-log |
| 24 | **Update checker** to a hard-coded GitHub URL | DEF-24, F-047 | Low | URL configurable; check is notify-only; response must be valid JSON with an allowed schema; never auto-update | none | CF-UPDATE |
| 25 | **Open redirect** via `next` | F-016 | Low | same sanitiser (`local_path`): only same-site absolute paths; vector tests | none | SC-redirect |

Gaps in the audits that affect this review: HTTP-level behaviours not read in detail (`shopping_seen` store, cookie `Secure` behaviour behind a proxy that does not set `X-Forwarded-Proto`), and no dynamic testing was done. Each is a task in the T5/SC suite and a spike before the corresponding feature.

### 2.1 New risks created by the rewrite

| Risk | Cause | Mitigation |
|---|---|---|
| Home-grown protocol code | HTTP/1.1 server, multipart parser, cookie parser, JSON, CSV, HTML/JSON-LD parser, CBOR/COSE (passkeys), JWT, MIME writer written in Rattle | prefer verified-total parsers (no panic, bounded memory), fuzz each (FX-boundary), keep the proxy in front, size and depth limits as constants in specs |
| FFI axioms | SQLite, the only library linked into the app: "one false axiom voids every guarantee" (03). TLS, asymmetric crypto and image codecs are out of process (04 D-01) and add no axiom | thin wrapper, tests per entry point, sanitizer builds, pinned versions, reviewed list from `.verdict.axioms` in each release (section 3.3) |
| Helper socket: access | any process that can open `tls.sock` can use the server as a tunnel to the internet; one that opens `native.sock` can ask for signatures or feed the image decoder | socket directory 0750, group shared only by app and helpers, not mounted in the proxy or any other service; peer uid checked on accept (`getsockopt_peercred`); per-connection limits; V2 (one container) shares the mounts, so only the uid check and the permissions protect it: documented as weaker |
| Helper socket: impersonation | a process that can write in the socket directory replaces the socket and answers "signature valid", or reads the outbound traffic | the directory is writable only by the helper uid; the app checks the peer uid and the protocol version and build hash of `ping` before the first use and after each reconnect; on a mismatch the helper counts as down (typed error), never as "valid" |
| Helper socket: secrets in transit | SMTP password, OIDC client secret, plugin tokens cross B3 in clear, the VAPID private key crosses B4 | sockets are never on the network; helpers never log payloads or sizes per user; no core dumps; buffers cleared after use; the app sends the VAPID key only per signing request, the helper stores nothing; `NUTREEK_SECRET_KEY`, session key and the database never reach a helper |
| Helper answers are trusted | a compromised `nt-native` can approve a forged passkey or ID token; a compromised `nt-tls` can skip the certificate check | smallest possible helper code, sandbox per helper, fuzzing (FX-helper, FX-TLS, FX-image), known-answer check of the verifier (one good and one bad signature) at each start of the helper connection; password login does not depend on the helpers |
| Loopback TCP fallback (only if S10 rejects Unix sockets) | TCP has no file permissions and no peer uid: in V1 every container on that network, in V2 every process in the container can connect or bind first | separate internal network with only the app and that helper, port never published, bound to one address; random token of 32 bytes from a file readable by both, sent in the first frame in both directions and compared in constant time; frames without it are dropped; the startup summary shows that the weaker transport is active |
| Platform immaturity | research preview, not audited, known soundness holes (03 section 1.7), no upstream support | treat Rattle's guarantees as defence in depth, never the only control; track upstream; pin the exact snapshot; keep Go as oracle and rollback until the owner closes Phase A |
| Constant-time | cannot be proved (03); token compare, password verification | one compare function in `nt_crypto` without secret-dependent branches; bcrypt likewise; timing measured (SC-timing), not proved |
| Entropy | session tokens, nonces and salts depend on it | `getrandom` is in std (`std::os::linux`): loop until the buffer is full; abort startup if it fails; never fall back to time-seeded values; test that two calls differ and length is exact |
| Time zone data | needed by the notifier (DST); no libc | bundle a pinned tz database and a tested converter, vectors across DST transitions (GV-notify) |
| Process model | a panic or stack overflow aborts the process with no unwinding (03 row 1.4) | request handlers written to prove `never_panics`; process supervisor restarts; crash-safe state (section 6) |
| Resource exhaustion not covered by proofs | proofs do not bound time, memory, stack, heap, threads (03 section 1.7) | explicit limits and tests (PF-07, PF-10, PF-11), cgroup limits (section 8) |

### 2.2 Inline code to convert before any CSP tightening

Counted in `internal/web/templates`. Nothing here changes in Phase A; the list is the entry condition of the later change (DV-03).

| Kind | Where |
|---|---|
| Inline event handlers (15 attributes on 14 elements, 10 files) | `layouts/base.html` 126, 178 (`onclick`); `pages/household.html` 48 (`onclick`); `pages/ingredients_list.html` 38, 46 (`onchange`); `pages/settings.html` 121, 159, 174 (`onchange` that submits the form); `pages/shopping_list.html` 32 (`onclick` print); `partials/error_page.html` 10 (`onclick`); `partials/ingredient_fields.html` 22 (`onchange`); `partials/password_toggle.html` 5 (`onclick`); `partials/picker_results.html` 80 (`onload` and `onerror`); `partials/quick_ingredient_form.html` 30 (`onchange`) |
| Executable inline `<script>` blocks (18) | `base.html` (4), `admin_panel`, `admin_users`, `coach_dashboard`, `onboarding`, `piano_nutrizionale`, `profile`, `recipe_edit`, `recipes_list`, `register`, `sec_codes`, `settings`, `stats`, `template_edit`, `weight` (1 each) |
| Inline `style=` attributes | 49 in 15 files, plus the styles that htmx injects |

JSON data blocks (`stats`, `weight`, `tour_data`) are not executable and may stay.

## 3. What Rattle gives, and what it does not

Source: `03` section 1.7 and the Rattle threat model, as read from local documentation. Not verified by building the compiler.

### 3.1 What a verified build is supposed to guarantee (if its trusted base is correct)

| Guarantee | Meaning for Nutreek |
|---|---|
| No undefined behaviour for any input or thread schedule, in Rattle code | memory safety of the application logic: no buffer overflow, use-after-free or data race in parsers, templates, routing, domain code |
| `#[never_panics]` / `#[total]` where declared | the request parsers and pure modules cannot abort or loop on hostile input (target for every parser and for `macros`, `notify::due`, `stores::estimate`, `blocked`) |
| Contracts (`requires`/`ensures`) proved | pure functions meet their specs: totals equal sums, `packs*size >= need`, quiet-hours wrap, IP predicate, escaping function output has no raw markup characters, no NaN (floats must be proved NaN-free) |
| Arithmetic overflow and index-out-of-range are proof obligations | no wrap-around in quantities, ids, durations |
| Termination of `total` code | pure computation always ends |

### 3.2 What it does not give

| Not covered | Consequence | What covers it instead |
|---|---|---|
| **Logic bugs outside specs** (wrong spec, missing spec, spec not matching Go behaviour). "A library that builds can still have a false contract"; contracts need human review (03) | a verified module can compute the wrong kcal | golden vectors vs Go (T2), differential tests (T5), human review of every spec (checklist in section 3.4) |
| **Foreign code**: SQLite in the app process; TLS, signature checks and image decoders in the helpers | a memory bug in SQLite runs with the full privileges of the app, and a false axiom voids memory safety of the whole program (03); a bug in a helper is confined to that helper (section 1, B3 and B4) | pinned versions, fuzzing and sanitizers on these libraries in a test build, CVE watch, process confinement (section 8), minimal API surface, helpers started and restarted by the supervisor (doc 04 D-18) |
| **TLS** (client for OIDC, SMTP, OFF, push, update checks) | trust store, certificate validation, protocol bugs are in the library, not proved | use a maintained library inside `nt-tls` with default-deny settings, TLS >= 1.2, hostname verification on, certificate roots from the image; test against bad certificates (FX-TLS); egress allow-list at the network level |
| **Side channels and timing** | password compare, token compare, AES table timing | vetted library for asymmetric crypto (`nt-native`); symmetric and hash code in `nt_crypto` is ours (04 D-05), so it gets known-answer vectors, timing measurements and the external review of section 9 |
| **Time, memory, stack, heap, thread exhaustion** | DoS: a request can still exhaust memory, a recursive template can overflow the stack (the platform theorem allows a stack overflow at any call) | limits in code, load tests, cgroup limits, server timeouts, supervisor restart |
| **Configuration** | wrong `TRUSTED_PROXIES`, missing HSTS at the proxy, weak `SECRET_KEY`, exposed port | startup validation, warnings, security checklist in docs (section 4.4) |
| **The environment**: Linux kernel, hardware (AVX2), Docker, the machine model "tested but not proved to match real hardware" (03) | kernel bugs, container escape | minimal image, seccomp, host updates |
| **Front end and tools**: the Rattle front end is trusted ("silently miscompiles some programs"), the unproved `rattle` executable, stale AnTT caches have accepted false statements (03) | a compiler bug could void a proof | pin snapshot, build in clean cache (no stale caches), keep tests: the test pyramid does not rely on proofs alone |
| **Client side**: JS files (36 first-party, unchanged), HTMX, service worker | XSS from client code, stale caches | CSP, code review; JS is not verified |
| **Content correctness**: OFF data, store plugin data, recipe pages | wrong nutrition numbers from sources | plausibility limits (R-28), unchanged |
| **Supply chain** of C libraries and Bazel rules | malicious update | hash-pinned sources, vendored, reviewed upgrades |
| Rattle's own status: "not security audited... should not be used for deployment or verification of untrusted or malicious code" (README) | the documentation itself discourages exactly this use | the owner accepts this explicitly (open question Q-S-01); mitigations: defence in depth as listed, Go as fallback |

### 3.3 Per-release verification artefacts

For each release the build must produce and archive: (a) the `.verdict` for the binary, **listing axioms**; (b) the list of unproved modules (`--unproved` builds forbidden for release; CI check); (c) SBOM of vendored C libraries with hashes; (d) the test report of `10` (matrix status). A release with a new or changed axiom needs a reviewer sign-off in the changelog (which axiom, why, test that exercises it).

### 3.4 Spec review checklist (human review is part of the trust base)

1. Spec states behaviour in the domain terms (kcal, grams, minutes), not implementation.
2. Pattern-binding pitfalls (a `Some LIMIT` pattern binds a new variable, 03) checked.
3. Each spec has golden vectors from Go, or an explicit note why the Go behaviour is not the reference.
4. No `#[unconfined]` in code that handles request data unless required, and then listed.
5. Float rules explicit: operation order, no NaN, display rounding separate (DEF-23).

## 4. Secrets handling

### 4.1 Inventory and rules

| Secret | Source | Rules |
|---|---|---|
| `NUTREEK_SECRET_KEY` | env or `*_FILE` | >= 16 chars (parity); loaded once; derived keys kept in process memory only; never logged; not in `/proc`-visible argv; a `canary` row checks the key at start (`09` 7.2) |
| `NUTREEK_SESSION_KEY` | env or file | hex >= 64; HMAC key for cookies/CSRF (section 2 row 2) |
| `NUTREEK_ADMIN_TOKEN` | env | compare in constant time; never echoed |
| SMTP password, OIDC client secret | env | sent only through the `nt-tls` tunnel (section 1, B3); not included in error text or helper logs |
| Plugin tokens, TOTP secrets, VAPID private key | DB | sealed (rows 10, 11) |
| Bcrypt hashes, recovery hashes, API token hashes | DB | never selected into logs or templates (query-level review: a lint that forbids selecting these columns outside the auth module) |
| Reset / email-code tokens | DB hashed | single use, TTL |

- **`*_FILE` variants** (new, optional) for every secret variable, so secrets can come from container secrets instead of the environment (`docker inspect` and process listings show env). **[C]** the plain variables keep working.
- **No secrets in the image, in compose examples, or in test fixtures** (tests use generated throwaway values; a CI scan fails on high-entropy strings in the repository).
- **Memory**: wipe key material after use where the wrappers allow it (zeroizing buffers). Not provable; best effort.
- **Core dumps** disabled in the container (`ulimit -c 0`, no `/proc/sys/kernel/core_pattern` writes), since memory holds derived keys.
- **Rotation procedures** (documented and tested): SECRET_KEY (previous key read-only + `reseal`), SESSION_KEY (logs everyone out), ADMIN_TOKEN (restart), SMTP/OIDC secrets (restart), VAPID (users re-subscribe), API tokens (per user). Bcrypt cost raise through rehash-on-login (Phase B).
- **Loss**: losing `NUTREEK_SECRET_KEY` loses TOTP secrets and plugin tokens; recovery path = recovery codes, then password reset (SMTP) or owner-run `nutreek-migrate reset-2fa <user>` (new owner CLI, logged). The backup docs say the key is stored separately (`09` 13).

### 4.2 Passwords

bcrypt cost 12 retained in Phase A (parity and rollback compatibility), 8-72 bytes policy retained (bcrypt truncates at 72; the new code must reject > 72 bytes or pre-hash consistently with Go: test with 72/73-byte vectors). Phase B: Argon2id (library) with parameters set from a startup benchmark, rehash on login, verify both formats. No complexity rules (parity); optional breached-password check is out of scope.

### 4.3 Cookies

Session cookie `nutreek_session`: HttpOnly, SameSite=Lax, Secure in prod, Path=/, 30 d absolute / 7 d idle. CSRF cookie: same flags, 12 h. Cookie prefix `__Host-` is better but changes the name (**[C]** R-6 says cookie names are part of the contract); keep names, add prefixed names only if the owner agrees to a one-time re-login (they will re-login anyway at cutover: `09` 8). **[D]**.

### 4.4 Operator checklist (shipped in docs, partly enforced at start)

- run behind a TLS proxy; set `NUTREEK_BASE_URL`; set `TRUSTED_PROXIES` to the proxy address (or `none` when direct);
- set `NUTREEK_ENV=prod`, strong `SESSION_KEY`, `SECRET_KEY`, `ADMIN_TOKEN` (or leave unset);
- registration is open: limit `/register` at the proxy if the instance is private; turn backups on (`NUTREEK_BACKUP_ENABLED`); `OWNER_EMAIL` set;
- volume permissions: data directory mode 0700, owned by the container user.

At startup the app prints a **security posture summary** (no secret values): env, registration open, TLS-forwarding detected or not, backups on/off, secret key set/not, trusted proxies configured, features enabled. Parity with Go's few warnings plus these.

## 5. Logging

| Aspect | Design |
|---|---|
| Format | one JSON object per line to stdout (container runtime collects); fields: time (UTC), level, request id, method, path (token-masked), status, duration, user id (number, not email), remote (after proxy trust), build version |
| Masking | tokens in paths (`/reset/{token}`, shopping `cid`, API tokens) replaced by `***`; query strings logged with an allow-list of keys; request/response bodies never logged; headers never logged (no `Authorization`, `Cookie`) |
| Never log | passwords, hashes, tokens, TOTP codes, recovery codes, sealed values, push endpoints (they are bearer-secrets), full emails except on explicit admin actions (hash or user id instead) |
| Events | auth: login success/failure (reason class, not the attempted password, user id or "unknown"), lockouts, MFA failures, password change, reset requested/used, token created/revoked, passkey added/removed, admin token use, owner actions (feature toggle, premium grant, role change), registration, account deletion, backup success/failure, migration steps, job failures, CSP report counter |
| Volume control | rate-limited repeated warnings (same message once per minute with a count) so an attacker cannot fill the disk; no debug in prod by default |
| Retention | by the container runtime's log driver; the app writes nothing to disk (parity: Go logs to stderr) |
| Tests | fixture run with canary secrets in every input; the log must not contain any canary (SC-log) |

## 6. Backups, crash recovery, data integrity

### 6.1 Backups

Current: scheduled `VACUUM INTO`, default **off**, keep 7, no restore feature, no verification (F-049, `http-ui.md` 5.2).

New **[P]**:

- Same variables (`NUTREEK_BACKUP_*`), same file naming scheme (`BackupFileName`) so existing tooling keeps working; **default stays off, as Go (`NUTREEK_BACKUP_ENABLED=false`, 24 h, keep 7); the startup posture summary flags "no backups"**; a new variable `NUTREEK_BACKUP_VERIFY` (default true when backups are on).
- Method: SQLite online backup API or `VACUUM INTO` into a temp file in the same directory, `fsync`, then `PRAGMA integrity_check` on the temp file, then atomic rename; failed verification deletes the temp file, logs an ERROR and keeps older backups; retention counts only verified files.
- A **pre-migration backup** before applying any schema migration (`09` 3.3) and before `reseal` or any Phase B operation. **No boot ever deletes it.** The backup taken before the first migration (the last state Go wrote) is kept at least until the owner closes the compatibility window, then archived (`09` 13); later pre-migration backups are kept until the window closes too, and in Phase B the newest three. They have their own names and do not count toward, and are not pruned by, the rotation of `NUTREEK_BACKUP_*`. Low disk space is reported, never solved by deleting them.
- Backup files: mode 0600, same volume by default (note: **same disk is not a backup**): docs show an off-host copy pattern; the app does not upload anywhere.
- Backups contain hashes, sealed secrets, health data, photos: treated as sensitive (the docs say so); the key is not inside.
- `nutreek-migrate restore` (new, section 15 of `09`): verifies integrity, takes a snapshot of the current file, swaps atomically, refuses if schema version is newer than the binary. **A restore drill is part of the release test (MG-14).**
- Disk-full behaviour: backup failure never affects serving; DB write failures return 500 with a clear log and `/healthz` stays 200 unless the DB cannot be read.

### 6.2 Crash recovery

- Crash-only design: any `kill -9` at any point leaves a consistent DB (SQLite WAL, `synchronous=NORMAL` by default, so the last few transactions may be lost on **power** loss but not corrupted; option FULL, `09` Q-M-07).
- Process supervision: the container restart policy (`restart: unless-stopped`, as today) is the supervisor, and it also starts, health-checks and restarts the `nt-tls` and `nt-native` helper services (the app cannot spawn processes; doc 04 D-18); the app exits non-zero on unrecoverable errors (and on any panic/abort the platform itself aborts, 03). Crash-loop protection: exponential backoff comes from the runtime; the app does not retry migrations in a tight loop.
- Start sequence: open DB, `PRAGMA quick_check` (full `integrity_check` if the last shutdown was unclean, via a marker in a table of the new app), verify FTS/collation presence, check schema version (refuse newer), apply forward migrations (each in a transaction, backed up first), only then listen.
- Jobs are idempotent and resumable:

| Job | Crash behaviour today | Design |
|---|---|---|
| Reminders | `MarkSent` before send: a crash between loses one reminder; a restart gap > 2 min loses reminders (DEF-31) | keep at-most-once (parity); document; option **[P]**: catch-up window configurable (`NUTREEK_NOTIFY_WINDOW`, default 2 min) |
| OFF sync | interrupted swap forces a bootstrap; guard 80% | keep Go's swap, which is **not** one transaction: the export is loaded into the staging table; the 80% guard runs; `high_water` is set to NULL; products gone from the export are deleted, then new and changed ones are upserted, in transactions of 5,000 rows with a 100 ms pause so that other writers get in; the sync state is written last. Searches can see old and new rows together meanwhile. A crash leaves such a mix with `high_water` NULL, and the next sync bootstraps again. Crash test: kill mid-swap, then check that the next sync repairs the table |
| Reconciler | resumable by design (min age 7 d, batch 50) | same |
| Backup | temp file never promoted unless verified | as above |
| Mail/push | no retry/queue (DEF-31) | keep (parity); add a small bounded retry for transient mail errors **[P]** (not parity, flagged DV-xx when implemented) |
| Plan generation, shopping `Generate` | not shown atomic (DEF-22) | single transaction per operation |

- **Graceful shutdown**: SIGTERM stops accepting, drains requests for up to 10 s (parity), finishes or aborts jobs, closes SQLite (checkpoint). Test: load plus SIGTERM, then integrity check and no lost acknowledged write (a 2xx response means the commit happened).
- **Single instance**: one process per database file. A lock file (`flock`) on the data directory prevents a second instance on the same file (Go does not have one; two instances can send duplicate reminders at best, corrupt at worst on network file systems). Documented: SQLite on NFS/SMB is unsupported.
- **Write path**: one serialised writer plus readers; `BEGIN IMMEDIATE`; busy timeout 5 s as today; bounded queue; HTTP 503 with `Retry-After` when the writer is saturated rather than unbounded waiting (DEF-37).

### 6.3 Integrity checks while running

Weekly `PRAGMA foreign_key_check` and `quick_check` (cheap) at low priority; results to the log and to the owner panel; a failure raises a visible banner for the owner and an ERROR log. Orphan-row queries for the pairs listed in `09` 11 run in the same job. This closes the DEF-26 blind spot.

## 7. Observability

| Need | Design |
|---|---|
| Liveness/readiness | `GET /healthz` (parity: 200/503 on DB ping, unauthenticated, not rate limited); `-healthcheck` flag kept. Add `/readyz` **[P]** (migrations complete, jobs started) used by orchestration, not by compose |
| Metrics | optional `GET /metrics` (Prometheus text) behind the admin token or a separate loopback-only listener `NUTREEK_METRICS_ADDR`; default off. Counters: requests by route class and status, latency histogram, rate-limit hits, login failures, MFA failures, lockouts, SQLite busy count, DB size and WAL size, jobs last-success timestamps, backup age, OFF sync age, outbound failures by target class, build info, FFI call errors, goroutine-equivalent thread count, RSS |
| Job heartbeat | last run/success/failure per job in a new table, shown in the owner panel (today only OFF sync has status) |
| Tracing | request id in logs and response header; no distributed tracing |
| Alerting | out of scope for the app; docs list the signals: backup age > 2 x interval, no OFF sync for 7 d, healthz failing, restart count, disk free |
| Audit trail | security-relevant events in the structured log (section 5); optional table `audit_log` with 90 d retention for owner actions (no secrets) |
| Debugging | `NUTREEK_LOG_LEVEL`; a `-diagnose` CLI mode prints versions (app, SQLite, TLS library, tz data), axioms summary, schema version, config posture (no secrets) |

## 8. Runtime hardening and the update process

### 8.1 Container and process

- Non-root user, read-only root file system, only the data volume writable (and a tmpfs if needed), `cap_drop: ALL`, `no-new-privileges`, default seccomp profile (unverified for Rattle binaries, `03` assumption: test PL-01), no shell and no package manager in the final image, no inbound port other than the app port, health command is the app itself. Helper services get their own hardening: `nt-native` runs with no network at all, both helpers use a read-only root file system, their own seccomp profile and cgroup limits, and share only the socket directory with the app (doc 04 D-18).
- cgroup memory and PID limits sized from PF tests (the platform does not bound memory use, so the container limit is the real bound); out-of-memory kill triggers a restart, data safe by section 6.2.
- Network: egress to the internet is needed (OFF, push services, SMTP, IdP, recipe sites, updates). Recommend an egress allow-list at the host or firewall for the fixed destinations; recipe import and store plugins are user-directed and therefore go through the SSRF-safe `egress` module only.
- Platform: x86-64 with AVX2 only (03); the app refuses to start otherwise (PL-02). **ARM is unsupported**: arm64 was dropped on 2026-12-20 (OQ-01, OQ-02), the owner runs only x86-64 Docker hosts (`09` Q-M-09).

### 8.2 Supply chain and vulnerability management

Go has `govulncheck` in CI; there is no equivalent for the new stack.

- C and Rust libraries are vendored with hash-pinned sources; a `deps.lock` file lists name, version, hash, and the CVE feed identifier (CPE/purl).
- CI job compares the lock against an offline-importable vulnerability database snapshot (OSV) and fails on known high/critical issues; weekly scheduled run since the owner does not read advisories daily.
- Upgrades of SQLite, TLS, crypto, image, zlib libraries: reviewed, run FX suites and T5, the axiom list diff is reviewed.
- Rattle snapshot pinned by commit; tracking upstream issues for soundness holes (03 section 1.7: stale AnTT caches, custom axioms, build-order effects): **release builds use a clean cache** and no custom axioms outside the reviewed FFI list.
- Build time 4-6 h for the toolchain (03) means emergency rebuilds are slow: the toolchain is built once and stored as a pinned builder image; library patches then rebuild only the application.

### 8.3 Update process (operators)

| Step | Description |
|---|---|
| Release artefacts | image identified by **digest**; release notes list schema version, divergence register changes, env changes, axiom changes; signed (cosign-style detached signature) if the owner's registry supports it **[P]** |
| Update check | notify-only banner for the owner (F-047), configurable source; never auto-applies |
| Pre-update | `nutreek-migrate backup` (or automatic pre-migration backup), record image digest |
| Apply | pull by digest, restart; the app refuses to start on a DB newer than itself and applies forward migrations transactionally |
| Verify | `/healthz`, `/readyz`, smoke script (read-only), owner panel shows schema version and job heartbeats |
| Rollback | image digest is in the release notes. **Schema changes are forward-only**; rolling back the binary after a migration needs the pre-update backup, which is kept as in 6.1 (documented, tested in MG-13/MG-14). Phase A additionally has `export-go` (`09` 15.2). Go itself is started only on the pre-migration backup or on an `export-go` file |
| Downtime | restart, a few seconds (no startup `VACUUM`) |
| Compatibility policy | env variables are never removed without a deprecation release; unknown `NUTREEK_*` variables produce a warning (typo detection), not failure |

## 9. Security test and review plan (summary; details in `10`)

| Activity | When |
|---|---|
| SC-* suite (auth, CSRF, headers, SSRF, logs, seal) | every nightly |
| Fuzzing of parsers and FFI boundaries (CBOR, JSON, HTML/JSON-LD, CSV, multipart, HTTP request, cookies, images) | continuous in CI budget, plus a 24 h run before each release |
| Sanitizer builds (ASan/UBSan) of C libraries and wrappers under the FX and T5 suites | weekly and before release |
| Axiom and wrapper review | each release (section 3.3) |
| External review of the egress module, the crypto envelope, the session and CSRF design, and the passkey/OIDC verification code | before cutover; **needed**, since the platform has no external audit |
| Penetration test (authenticated and anonymous, against a staging instance with synthetic data) | before cutover, and after any change to auth |
| Dependency review | monthly |

## 10. Residual risk register

| ID | Risk | Likelihood | Impact | Treatment |
|---|---|---|---|---|
| RS-01 | False axiom or FFI bug (memory corruption) | Medium | High | confinement, fuzz, sanitizers, pinned libraries; accept with owner sign-off |
| RS-02 | Soundness hole in Rattle/AnTT toolchain invalidates a proof | Low-Medium (documented known holes) | Medium | tests do not rely on proofs; clean-cache builds |
| RS-03 | Logic divergence from Go not caught by parity tests | Medium | Medium-High | differential suite, shadow GET replay, Go kept for rollback |
| RS-04 | Migration damages or loses data | Low with `09` gates | Very high | backup, gates, dry runs, rollback tiers |
| RS-05 | Home-grown HTTP/multipart/parsers exploitable (DoS or bypass) | Medium | Medium | proxy in front, fuzzing, limits |
| RS-06 | Crypto/TLS/WebAuthn/JWT integration errors (auth bypass) | Medium | High | known-answer vectors, mock IdP matrix, external review |
| RS-07 | Operational surprises (OOM, disk, slow cold start) | Medium | Medium | limits, load/soak tests, supervisor |
| RS-08 | ARM-only host or kernel without needed features | Low-Medium | Blocking | platform check at start; Q-M-09 |
| RS-09 | Single maintainer and unmaintained platform ("not maintained", 03) | High | Medium-High | fork policy, Go oracle retained until owner decides; hybrid option C kept open |
| RS-10 | Owner decisions pending leave defects unresolved in the port | Medium | Medium | divergence register, parity-first rule |

## 11. Open questions (owner)

| ID | Question | Default here |
|---|---|---|
| Q-S-01 | Accept the platform's own statement that it should not be used for security-sensitive deployment, or keep Go in front/inside (option C in `03`) for the security-critical modules (auth, crypto, TLS) | proceed with defence in depth; revisit after spikes S6 and the crypto FFI spike |
| Q-S-02 | DEF-01: exempt Bearer-only API routes from CSRF (fix) | yes |
| Q-S-03 | DEF-08: default registration policy | open, as Go (OQ-20) |
| Q-S-04 | DEF-10: passkey/SSO and local MFA | parity first, options provided |
| Q-S-05 | DEF-13: fail-open gating | parity first |
| Q-S-06 | Cookie names: keep (`nutreek_session`) or `__Host-` prefixed | keep |
| Q-S-07 | Session key role (sign/pepper) versus drop | use it |
| Q-S-08 | EXIF orientation applied to photos (DEF-30) | yes, as an intentional divergence |
| Q-S-09 | Is the app exposed directly to the internet today, without a proxy? | assume a proxy |
| Q-S-10 | Backup default on or off; off-host copy method | off, as Go (OQ-25); the startup summary recommends turning them on |
| Q-S-11 | Reminder catch-up window and mail retry (DEF-31) | small bounded retry, window unchanged |

Unverified items this document relies on: cookie behaviour behind a proxy without `X-Forwarded-Proto`; sealed TOTP envelope (U-03); whether Docker's default seccomp allows the Rattle binary's syscalls; availability of a TLS and a crypto library that link cleanly through Bazel (03 spikes). Each has a matching spike in `10` section 11 or `03`.
