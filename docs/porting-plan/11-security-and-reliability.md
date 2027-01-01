# 11 - Security and reliability

Status: rewritten on 2026-12-22 for `15-decision-rust.md`. Design proposal; nothing is implemented or tested. Findings about the Go app come from `01`, `02` and the audits (read, not exploited) and from `specs/`. Deviations DV-xx: `contract/deviations.md`. A statement about a crate marked **(P04)** is to confirm in P04.

Tags: **[D]** needs an owner decision, **[P]** proposed default (those a user or operator can notice are open in OQ-62), **[C]** compatibility constraint.

## 1. Assets, actors and trust boundaries

| Asset | Where | Why it matters |
|---|---|---|
| Health data (weight, workouts, plans, profile) | SQLite | personal data of the owner and possibly others |
| Hashes of passwords, API tokens, recovery codes | SQLite | offline attack if the file leaks |
| Sealed secrets: plugin tokens, TOTP secrets | SQLite, key in the environment | second factor bypassed if both leak |
| VAPID private key | SQLite, in clear (DEF-28) | impersonating the push sender |
| `NUTREEK_SECRET_KEY`, `NUTREEK_SESSION_KEY`, `NUTREEK_ADMIN_TOKEN`, SMTP and OIDC secrets | environment | keys to the rest |
| Session cookies | browser | account access |
| Availability | one container | used daily |

Actors: anonymous client (registration and login are open), signed-in user attacking others' data, hostile third-party content (recipe pages, photos, OFF data, plugins, SSO provider, push services), someone with access to backups or env files, supply chain. A hostile browser extension is out of scope.

Boundaries: internet to app, directly or through a proxy; app to database file; app to the internet (`04` D-04); uploaded files; environment. Everything, SQLite and the image decoders included, runs in **one process**, which holds the database and the keys.

No proxy is required (`04` D-03, decided), so the app must be safe on a bare port: limits, timeouts and header checks are its own. A proxy is still recommended for anything reachable from the internet, because the app has no TLS.

## 2. Threat review of the Go app and the new design

| # | Finding in Go | Ref | Severity | New design | Decision, test |
|---|---|---|---|---|---|
| 1 | The CSRF exemption `/api/*` does not match `/api/v1/*`, so Bearer-only POSTs get 403 | DEF-01, F-013 | High (function) | Exemption by route class, not by path pattern. On `/api/v1`, which accepts only the token, a request with a Bearer header skips CSRF; one with only a cookie still needs the CSRF token and gets 403 without it. The `/admin/*` token routes stay exempt: they use no cookie. A test goes through every route. **[C]** offline queues go on sending the token | DV-01, decided; DH-csrf, SC-csrf |
| 2 | `NUTREEK_SESSION_KEY` is mandatory in prod but unused | DEF-06 | Low | Use it (OQ-23, decided): HMAC key for the session cookie, for the token hash in the database and for the cookie of the known browsers (row 7), each with a label of its own, so that none passes for another; the CSRF cookie keeps Go's format (owner, 2026-12-24). A forged cookie is refused before any database read. Changing the key signs everyone out and makes every browser unknown. **[C]** same name, format and rule; Go ignores it after a rollback | test: wrong key, login page |
| 3 | CSP allows inline scripts and styles | DEF-09, F-014 | Medium | **Phase A: exactly Go's headers** (`specs/auth.md` section 1): CSP with `'unsafe-inline'` and `'wasm-unsafe-eval'`, X-Frame-Options, nosniff, Referrer-Policy, Permissions-Policy. **Later, as its own change**: convert the code listed in 2.2; one release with a report-only header; then `script-src 'self' 'wasm-unsafe-eval'`, `object-src 'none'`, `base-uri 'none'`, `form-action 'self'`, `frame-ancestors 'none'` and a hardened `htmx.config`; last, styles. `wasm-unsafe-eval` stays for the scanner | DV-03; SC-headers, E2E |
| 4 | No HSTS | DEF-09 | Medium | Phase A: none, as Go; the operator can set it at the proxy. Later opt-in by variable, default off, raised in steps; `includeSubDomains` and `preload` only when asked for, since they affect other services of the domain | DV-03 |
| 5 | An unknown email answers faster at login | DEF-07, F-006 | Low | Always run one bcrypt check, against a fixed hash of the same cost when the account does not exist. Same care where the second step or a reset depends on the account. Secrets are compared in constant time, by a crate | DV-02; SC-timing |
| 6 | Registration is open, with no email check | DEF-08, F-005 | Medium | Open by default, as Go; `NUTREEK_REGISTRATION_OPEN=false` closes it | DV-07 (OQ-20) |
| 7 | Rate limits live in memory; the login counter is not reset on success | DEF-11, F-012 | Medium | Same windows per address. In addition, wrong passwords per typed email are stored: after 10 in a row password sign-in for it waits 1 minute, doubling up to 15. A browser that signed in to the account before shows a signed cookie (4.3) and has a count of its own, with the same waits: that of the email does not stop it. A stolen cookie gives that one count more, and no way in; a copied one can also keep that browser waiting, until a sign-in from it or a password change. Without a good cookie for the typed email nothing changes, not even the order of the work, so nothing tells whether an account has it. Each wait ends by itself, but who knows the email can start the next one every time and keep password sign-in for it closed in the browsers that never signed in: accepted by the owner. Counts are forgotten after 24 hours without tries. Passkeys, SSO, open sessions and a reset still work. The lock of the second step stays as it is. Go's one-time warning about `X-Forwarded-For` without trusted proxies stays. The new table follows `09` s2.3 | DV-13; DH-ratelimit, restart test |
| 8 | Passkey and SSO sign-in skip the second step | DEF-10, F-010, F-011 | Medium | As Go (owner, 2026-12-24). Options for later: a passkey counts as second factor only with user verification; SSO only if the provider reports strong authentication and the operator trusts it. Linking an account by password already asks for the second step; Go links before the code, the new app after it (DV-117). **[C]** a new default would surprise users who sign in with a passkey today | DV-08, withdrawn |
| 9 | Recipe import checked the address before connecting and resolved the name again; three different guards. Fixed in Go by easly1989/nutreek#394 | DEF-29, R-24 | Medium | One egress module (`04` D-04): resolve once, check every address, connect to a checked one, repeat for every redirect. Recipe import and push endpoints are always public-only; store plugins unless `NUTREEK_STORES_ALLOW_PRIVATE`; endpoints set by the operator may be private, with a warning in the log. Size and time limits as Go. No library may open a connection of its own, and guarded calls ignore a proxy set in the environment | DV-17 (no difference); SC-ssrf with a DNS server that changes its answer |
| 10 | Sealing key is a plain SHA-256 of `NUTREEK_SECRET_KEY` | DEF-29, R-27 | Medium | **Phase A reads and writes Go's format**, so a rollback works. Phase B: envelope `nk1` with version, key id, nonce; key from Argon2id with a stored salt, then one subkey per purpose; purpose, table and row id as associated data, so a value cannot be moved; previous key readable during rotation (`09` s7.2). Minimum length stays 16; warn on weak keys | MG-05, FX-crypto, SC-seal |
| 11 | VAPID private key stored in clear | DEF-28 | Medium | Phase A as Go. Phase B: sealed with `nk1`; without a secret key it stays in clear, with a warning | MG-11 |
| 12 | Only the header read has a timeout | DEF-12 | Low | **[P]** headers 10 s, body 30 s between two pieces and 2 minutes in all, response 30 s, idle 120 s (DV-11, owner 2026-12-23, the 2 minutes 2026-12-24); headers up to 16 KiB and a cap on connections, in total and per address (DV-43, owner 2026-12-24); body limit of 1 MiB for every request, 10 MiB only for a file of somebody signed in (DV-44, owner 2026-12-24). With no proxy required, this is the only protection against slow clients | DV-11, DV-43, DV-44; PF-11 |
| 13 | The premium gate opens when the database fails | DEF-13, F-045 | Medium | Same decision table. On an error: deny (DV-31) | OQ-19, decided 2026-12-24; GV-gating |
| 14 | The reset token is in the URL, so proxies log it | DEF-43 | Low | Same link; the page moves the token into the session (OQ-61, built in P10). Token masked in our log; the docs say to mask `/reset/*` in proxy logs, which still see the first request | DV-71; SC-log |
| 15 | Sessions are not tied to users | DEF-27 | Low | New table with a plain `user_id`, no foreign key in Phase A (`09` s2.3). Deleting a user deletes their sessions in the same transaction; changing the password deletes the other ones. Only a hash of the token is stored. Lifetimes and flags unchanged | DV-10 (decided); MG-06 |
| 16 | The email index is case-sensitive, though the app always lowercases and trims | DEF-39 | Low | Same normalisation on every path. Phase B: unique index on `lower(email)` as a safety net | DV-06 |
| 17 | The export is called GDPR but is incomplete | DEF-38 | Medium (privacy) | `/settings/export` keeps Go's content in Phase A, except the recipes: the user's own, drafts included, and nobody else's (DV-209). Later, a second, complete export. Deleting an account leaves no personal row behind | DV-209 (decided); SC-delete |
| 18 | Deleting an account failed when others depend on it. Fixed in Go by easly1989/nutreek#398 and #401 | DEF-02 | High (function) | Succeeds, in one transaction, as DV-04 describes: private copies of recipes others use; ingredients others use, and OFF imports, stay; the rest goes. No schema change in Phase A | DV-04 (no difference) |
| 19 | API tokens have no scope and no limit; `last_used_at` is written on every call | F-042 | Medium | Same format and hash. Later: a limit per token and optional scopes. `last_used_at` at most once a minute **[P]**. **[C]** existing tokens keep working | SC-api |
| 20 | Admin token | F-043 | Low | Same: constant-time comparison, 404 when unset, 403 when wrong, 30 a minute. One audit line per call, without the value | DH-admin |
| 21 | Photo upload: decoding cost | F-030 | Medium | Same limits, checked on the header **before** decoding (`04` D-06); body limit before CSRF; one picture at a time. As in Go, the decoder runs beside the database and the keys: a memory limit in the decoder (P04), fuzzing, and a panic fails only that upload. Metadata removed; EXIF orientation applied if the owner agrees (OQ-24) | FX-image, PF-08 |
| 22 | Theme and language cookies are readable by JS | F-017 | Low | Kept: the scripts need them and they hold no secret. `SameSite=Lax`; `Secure` in prod where the server sets them | SC-headers |
| 23 | Push endpoints are secret addresses | R-23 | Low | Never logged, errors included | SC-log |
| 24 | The update check uses a fixed address | DEF-24, F-047 | Low | Notice only, never an automatic update; the answer is checked before use. A variable for the address **[P]** | CF-UPDATE |
| 25 | Redirect through `next` | F-016 | Low | Same check: only absolute paths of this site | SC-redirect |

Known only from reading, still to be tested: cookies behind a proxy that does not send `X-Forwarded-Proto`; sign-in timing.

**Forwarded protocol.** Go believes `X-Forwarded-Proto` from any peer when it decides whether a request is https for the origin check. The new app: only from trusted proxies (OQ-58, decided; DV-40).

### 2.1 Risks the rewrite adds

| Risk | Mitigation |
|---|---|
| **Escaping**: `askama` may not escape per context as Go does, which opens XSS while the CSP still allows inline scripts | rules of `04` D-08; hostile strings in every context (S20) |
| **C and `unsafe` code in the process**: SQLite, and whatever the crates contain | pinned versions, `cargo deny`, SQLite kept current, no `unsafe` in the domain, a sanitizer build of SQLite in tests |
| **Image decoders in the process** (row 21) | limits before decoding, fuzzing, memory limit of the container |
| **Libraries that connect by themselves** (`openidconnect`, `web-push`, `lettre`) and so avoid the address check | they get our client, or we make the connection (S7) |
| **Sign-in libraries behave differently from Go's**: refusing old passkeys, or accepting what Go refuses | known answers and negative tests: bad signature, wrong algorithm, `alg: none`, wrong issuer, audience or origin, expired, counter going back (S13) |
| **Panics** | caught per request and per job; an error, not `unwrap`, on input |
| **Blocking work stalls the server** (bcrypt, photos, SQLite) | blocking threads with a bound (`04` D-07); login flood test |
| **Anybody can keep the calls to the sign-in provider busy** (20 starts each from 20 addresses, with a provider that takes 500 ms, made a real start fail after its 15 s) | at most 8 at once, so the provider and our connections are spared; limit per address; sign-in with a password or a passkey does not use them (DV-119) |
| **Dependencies**: the crates and everything they pull in | 8.2 |
| **Random numbers** | operating system only; a failure is an error, never a weaker source |
| **Zone data** | pinned; vectors across clock changes |

Withdrawn: the rows about helper sockets, foreign-function axioms and the earlier platform.

### 2.2 Inline code to convert before any CSP tightening

Counted in `internal/web/templates`. Nothing here changes in Phase A; the list is the entry condition of the later change (DV-03).

| Kind | Where |
|---|---|
| Inline event handlers (15 attributes on 14 elements, 10 files) | `layouts/base.html` 126, 178 (`onclick`); `pages/household.html` 48 (`onclick`); `pages/ingredients_list.html` 38, 46 (`onchange`); `pages/settings.html` 121, 159, 174 (`onchange` that submits the form); `pages/shopping_list.html` 32 (`onclick` print); `partials/error_page.html` 10 (`onclick`); `partials/ingredient_fields.html` 22 (`onchange`); `partials/password_toggle.html` 5 (`onclick`); `partials/picker_results.html` 80 (`onload` and `onerror`); `partials/quick_ingredient_form.html` 30 (`onchange`) |
| Executable inline `<script>` blocks (18) | `base.html` (4), `admin_panel`, `admin_users`, `coach_dashboard`, `onboarding`, `piano_nutrizionale`, `profile`, `recipe_edit`, `recipes_list`, `register`, `sec_codes`, `settings`, `stats`, `template_edit`, `weight` (1 each) |
| Inline `style=` attributes | 49 in 15 files, plus the styles that htmx injects |

JSON data blocks (`stats`, `weight`, `tour_data`) are not executable and may stay.

## 3. What Rust gives, and what it does not

### 3.1 Given
In code without `unsafe`: no buffer overflow, no use after free, no data race. Types that make a missing guard or a missing user id a compile error (`05` s2). An index out of bounds is a panic, not a memory bug.

### 3.2 Not given

| Not covered | What covers it |
|---|---|
| Logic errors | vectors, parity scenarios, review |
| C code and `unsafe` inside crates | 2.1, 8.2 |
| Integer overflow, which wraps silently in release builds by default | checked arithmetic on input (`05` s6.4); overflow checks switched on in the release profile |
| Panics, deadlocks, exhausted memory, stack or threads | limits, timeouts, load tests, container limits, restart |
| Timing | constant-time comparison for secrets; measured at sign-in |
| Cryptography used wrongly | crates, known answers, outside review (section 9). No primitives of our own |
| Wrong configuration | validation and summary at start (4.4) |
| Browser code | unchanged files, CSP |
| Wrong data from OFF, plugins or recipe pages | limits of the rules (R-25, R-28, R-33) |

### 3.3 Kept with each release
Image digests, list of crates with versions and hashes (SBOM), `cargo deny` result, parity report of `10`, list of our own `unsafe` blocks, versions of SQLite and zone data.

### 3.4 Review checklist
1. Behaviour is compared with the spec, not with the Go code from memory.
2. Every handler: guard, owner of the object, limits on input, answer for another user's id.
3. Every value in a template: context and escaping.
4. Every outbound call: through the egress module, with a time and a size limit.
5. Float expressions keep the order of the spec.
6. No secret in logs, errors, URLs or tests.

## 4. Secrets

### 4.1 Inventory and rules

| Secret | Source | Rules |
|---|---|---|
| `NUTREEK_SECRET_KEY` | environment or file | at least 16 characters; never logged; never an argument; checked at start against a sealed test value (`09` s7.2) |
| `NUTREEK_SESSION_KEY` | environment or file | hex, at least 64 characters; row 2 |
| `NUTREEK_ADMIN_TOKEN` | environment | constant-time comparison; never shown |
| SMTP password, OIDC client secret | environment | sent only over the connection they are for; never in errors |
| Plugin tokens, TOTP secrets | database | sealed (row 10) |
| VAPID private key | database | row 11 |
| Password, recovery and API token hashes | database | read only by the sign-in code; never in logs or templates |
| Reset and email codes | database, hashed | single use, short life |

- **`*_FILE` variables** **[P]**: optional, for each secret, so it can come from a container secret. **[C]** the plain variables keep working.
- No secret in the image, the examples or the test data; CI scans for them.
- Types that hold a secret do not print it, and clear their memory when dropped where the crates allow it. Core dumps are off in the container.
- **Rotation**, documented and tested: secret key (previous key readable, then re-seal, Phase B), session key (everyone signs in again), admin token, SMTP and OIDC secrets (restart), VAPID (users subscribe again), API tokens (per user).
- **Loss** of the secret key loses TOTP secrets and plugin tokens. Way back: recovery codes, then a password reset by mail, or `nutreek-migrate reset-2fa <user>` run by the operator and logged. The backup docs say to keep the key apart from the backup (`09` s13).

### 4.2 Passwords
Phase A: bcrypt, cost 12, 8 to 72 **bytes**. A longer new password is refused with a message, on a change too, where Go answers 500 (OQ-59, decided; DV-72). No new hash on login, so a rollback works. Phase B: Argon2id, applied at the next successful login, both formats accepted. No rules on character types, as Go.

### 4.3 Cookies
`nutreek_session`: HttpOnly, SameSite=Lax, Secure in prod, Path `/`, 30 days absolute, 7 days idle. `csrf_token`: same flags, 12 h. `nutreek_device`, new (DV-13): same flags, one year, stays after a sign-out; signed, with an entry for each of the last 5 accounts that signed in with the browser and no email or user id to read; it only chooses which count of wrong passwords is used. Names stay **[C]**; a `__Host-` prefix is possible only with the owner's agreement **[D]** (Q-S-06).

### 4.4 Operator checklist
- TLS in front when the app is reachable from outside; `NUTREEK_BASE_URL` set; trusted proxies set to the proxy's address, or `none` when there is no proxy.
- `NUTREEK_ENV=prod`, strong keys, admin token strong or unset, owner email set.
- `/register` limited at the proxy on a private instance; backups on, with a copy off the machine.
- Data directory mode 0700, owned by the container user.

At start the app logs a **summary without secrets**: environment, registration open, backups on or off, keys set or not, trusted proxies, features.

## 5. Logging

| Aspect | Rule |
|---|---|
| Format | stdout, JSON in prod and text in dev, as Go. One `http` line per request with Go's fields: `method`, `path`, `status`, `bytes`, `duration_ms`. Added **[P]**: request id, user id (never the email), client address, version |
| Masked | tokens in paths (`/reset/…`), client ids of the shopping queue |
| Never | passwords, hashes, tokens, codes, sealed values, push endpoints, request and response bodies, `Authorization` and `Cookie` headers, query strings outside an allow-list |
| Security events | sign-in success and failure (reason, not the input), locks, second-step failures, password change and reset, tokens and passkeys added or removed, admin token use, owner actions, registration, account deletion, backups, migrations, failed jobs |
| Volume | a repeated warning at most once a minute, with a count |
| Storage | the container runtime's; the app writes no log file |
| Test | known marker secrets in every input; none may appear in the log (SC-log) |

## 6. Backups, crashes, integrity

### 6.1 Backups
- Scheduled backups as Go: same variables and file names, **off by default**, `VACUUM INTO`, every 24 h, newest 7. The start summary says when they are off.
- Each is written to a temporary file, synced, checked with `integrity_check`, then renamed. One that fails is deleted, logged as an error, and does not push out an older one.
- **Before every schema migration and before any Phase B step a backup is made automatically** (`09` s3.1). The first one, the last state written by Go, is kept at least until the owner closes the compatibility window; no start, migration or clean-up deletes it. Later ones are kept until then too, and in Phase B the newest three. They do not count in the rotation. Low disk space is reported, never solved by deleting them.
- Mode 0600. A backup holds health data, hashes and photos, so it is sensitive; the key is not in it. A copy on the same disk is not a backup: the docs show how to copy it elsewhere. The app uploads nothing.
- `nutreek-migrate restore` checks the file, saves the current one, swaps them, and refuses a schema newer than the binary. A restore is tried in each release test (MG-14).
- A failed backup never stops the app. A failed write answers 500 with a clear log line.

### 6.2 Crash recovery
- Stopping the process at any point leaves a consistent database. With `synchronous=NORMAL` a **power** cut can lose the last transactions, not corrupt the file (`09` Q-M-07).
- The container's restart policy restarts the app. A panic in a request or a job does not stop it (`04` D-10); an error that makes it useless exits with a non-zero code.
- Start: open the database, `quick_check` (the full `integrity_check` after an unclean stop), check the schema version and refuse a newer one, back up and migrate, **then** listen.

| Job | After a crash |
|---|---|
| Reminders | the key is written before sending, so one can be lost but never sent twice; a stop longer than 2 minutes loses what was due (parity). A wider window: Q-S-11 |
| OFF sync | as Go, **not** one transaction: load the export into the staging table; refuse it when below 80 % of the current rows (when there are more than 1000); set `high_water` to NULL; delete products that are gone, then upsert, in transactions of 5,000 rows with 100 ms between them so that others can write; store the sync state last. Meanwhile searches can see old and new rows together. After a crash `high_water` is NULL and the next sync starts from a full export. Test: kill in the middle, then sync |
| Reconciler | goes on from where it was |
| Backup | an unfinished file is never renamed |
| Mail, push | not repeated, as Go; a small retry for mail: Q-S-11 |
| Generating a week or a list | one transaction each; for the week, see `05` s3.3 |

- **Shutdown**: on SIGTERM stop accepting, drain up to 10 s, stop jobs, close the database. A write answered with success survives the restart.
- **One process per database file**: a lock on the data directory refuses a second one **[P]**; Go has none. SQLite on network file systems is not supported.
- **Writes**: one at a time, `BEGIN IMMEDIATE`, 5 s wait. When too many are waiting, 503 with `Retry-After` instead of waiting without end **[P]**.

### 6.3 Checks while running
Once a week, at low priority: `foreign_key_check`, `quick_check`, and the orphan queries of `09` s11, which also cover the new tables without foreign keys. Results go to the log and the owner panel; a failure shows a notice to the owner. In Go nobody would notice (DEF-26).

## 7. Observability

| Need | Design |
|---|---|
| Health | `GET /healthz` and `-healthcheck` as Go. `/readyz` **[P]**: migrations done, jobs started |
| Metrics **[P]** | off by default; behind the admin token or on a separate local address: requests by route class and status, latency, rate-limit hits, sign-in failures, SQLite busy count, file and WAL size, age of last backup and OFF sync, outbound failures, memory |
| Jobs | last run, success and failure of each, in a new table shown in the owner panel |
| Tracing | request id in the log and the answer |
| Alerts | outside the app; the docs name the signals: old backup, no OFF sync for 7 days, `/healthz` failing, restarts, disk space |
| Audit | security events in the log; a table for owner actions, 90 days **[P]** |
| Diagnosis | `-diagnose` **[P]** prints versions, schema version and the summary of 4.4 |

## 8. Hardening and updates

### 8.1 Container
- Non-root, read-only file system except the data volume, no capabilities, `no-new-privileges`, Docker's default seccomp profile (PL-01), no shell in the image, one port.
- Memory and process limits sized by the load tests. A kill for memory causes a restart and loses no committed data.
- Outbound access is needed (OFF, push, mail, SSO, plugins, recipes, updates). Operators can limit the fixed destinations at their firewall.
- Images for amd64 and arm64 (`04` D-17 item 1). Any x86-64 CPU will do; there is no CPU check at start.

### 8.2 Supply chain
- `Cargo.lock` is committed; CI builds with `--locked`. Toolchain and base images are pinned, the images by digest.
- `cargo deny` checks advisories, licences (the project is AGPL-3.0), duplicates and sources, on every change and once a week, because advisories appear without a change of ours.
- A new dependency needs a reason in the pull request. Prefer the crates of `15`.
- SQLite is part of a crate: follow its releases as well.
- Upgrades of the TLS, crypto, sign-in, image and SQLite crates run the FX suites and the parity scenarios.
- CI actions are pinned; the job that publishes a release is the one that builds it.

### 8.3 Update process for operators

| Step | |
|---|---|
| Release | image by digest; notes with schema version, deviations, changes to variables. Signature **[P]** |
| Before | `nutreek-migrate backup`, or the automatic one; note the current digest |
| Apply | pull, restart; migrations run by themselves; a database newer than the app is refused |
| Verify | `/healthz`, owner panel |
| Go back | schema changes go forward only: going back needs the backup, or in Phase A an `export-go` file (`09` s15.2). Go starts only on one of these two |
| Compatibility | no variable disappears without a release that announces it; an unknown `NUTREEK_*` variable gives a warning |

The first start on a database written by Go is different: it needs the verified backup and its manifest (`09` s3.1).

## 9. Tests and review

| Activity | When |
|---|---|
| SC-* tests: sign-in, CSRF, headers, SSRF, logs, sealing | every CI run |
| Fuzzing of the parsers (JSON, JSON-LD, CSV, multipart, stored passkeys, photos) | short in CI, long before a release |
| Two-user tests of every route with an id | every CI run |
| Outside review of egress, sealing, sessions and CSRF, passkeys and SSO | before cutover |
| Penetration test on an instance with synthetic data | before cutover, and after changes to sign-in |
| Dependency review | with each `cargo deny` finding, and monthly |

## 10. Residual risks

| Id | Risk | Likelihood | Impact | Treatment |
|---|---|---|---|---|
| RS-01 | Memory bug in SQLite or in `unsafe` code of a crate | Low | High | 2.1, 8.2 |
| RS-02 | Withdrawn (soundness of the earlier toolchain) | | | |
| RS-03 | A difference from Go that no parity test catches | Medium | Medium-High | specs, scenarios, Go kept for rollback |
| RS-04 | The migration damages or loses data | Low with the gates of `09` | Very high | backup, dry runs, rollback |
| RS-05 | HTTP or a parser exploitable, mostly for denial of service | Low | Medium | maintained crates, limits, fuzzing |
| RS-06 | Error in TLS, crypto, passkeys or SSO that lets someone in | Medium | High | known answers, negative tests, outside review |
| RS-07 | Operation: memory, disk, slow start | Medium | Medium | limits, load tests, restart |
| RS-08 | Withdrawn (CPU requirement of the earlier platform) | | | |
| RS-09 | One maintainer; a crate may be abandoned | Medium | Medium | few crates, `cargo deny`, Go kept until the owner closes Phase A |
| RS-10 | Decisions still open leave known defects in the port | Medium | Medium | deviation register, parity first |
| RS-11 | Hostile photo exploits a decoder next to the database and keys | Low | High | row 21 |

## 11. Questions for the owner

| Id | Question | Default |
|---|---|---|
| Q-S-01 | Withdrawn: answered by `15` | |
| Q-S-02 | DEF-01: exempt Bearer requests from CSRF | yes |
| Q-S-03 | DEF-08: registration | open, as Go |
| Q-S-04 | DEF-10: second step after passkey or SSO | as Go |
| Q-S-05 | DEF-13: premium gate on errors | as Go |
| Q-S-06 | Cookie names | keep |
| Q-S-07 | Use of the session key | ANSWERED: used (OQ-23, row 2) |
| Q-S-08 | Apply EXIF orientation (DEF-30, OQ-24) | yes, as a deviation |
| Q-S-09 | Is the app reachable without a proxy today? | ANSWERED for the design: a bare port is supported (`04` D-03) |
| Q-S-10 | Backups on or off by default | off, as Go; recommended in the summary at start |
| Q-S-11 | Reminder window and mail retry (DEF-31) | small retry, same window |
