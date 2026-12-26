# Spec: authentication, sessions, CSRF, rate limits, API tokens (05 s3.7)

Contract of the Go app at oracle commit `3ed29a0`. Paths are relative to the repo root; `app/` = `internal/app/`, `db/` = `internal/db/`. Library citations use the pinned module version. Status words: **quirk** = replicate; **defect** = replicate unless it is a crash (OQ-28); **DV-xx** = intentional deviation (doc 10 s2.5).

## 1. Request pipeline (`app/router.go:45-73`)

Order, outermost first:

1. chi `Recoverer` (panic -> 500, empty body).
2. Demo only: body limit (413).
3. `StripSlashes`.
4. `limitPhotoBody`: POST `/recipes/*/photo` limited to 10 MiB + 64 KiB, before CSRF reads the body (`app/recipe_photo_handlers.go:22-31`). `Content-Length` over the limit -> 413 at once (`app/demo_handlers.go:103-115`).
5. Security headers.
6. `X-Nutreek-Build`.
7. Request id: incoming value kept if 1-64 chars of `[A-Za-z0-9_-]`, else 8 random bytes hex (`app/router.go:459-489`).
8. gzip level 5, skipped when `Range` is present.
9. Request log (reset paths logged as `/reset/…`, `app/recovery_handlers.go:60-65`).
10. Session load and save.
11. CSRF.
12. Load user.
13. Language.

Consequence: a CSRF failure answers before the user, the API token or the route is looked at. Rate limiters sit on routes, so CSRF-rejected requests do not consume a try.

| Header (`app/router.go:20-38`) | Value |
|---|---|
| `X-Frame-Options` | `DENY` |
| `X-Content-Type-Options` | `nosniff` |
| `Referrer-Policy` | `strict-origin-when-cross-origin`; `same-origin` on GET and POST `/reset` and `/reset/{token}` (`app/recovery_handlers.go:177,198`) |
| `Permissions-Policy` | `camera=(self), microphone=()` |
| `Content-Security-Policy` | `default-src 'self'`; `script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'`; `style-src 'self' 'unsafe-inline'`; `img-src 'self' data: https://<OFF thumb host>`; `font-src 'self'` (take the exact string from the code) |

DV-03: no change in Phase A. Both nosurf (v1.2.0 `handler.go:126`) and scs (v2.9.0 `session.go:139`) **add** `Vary: Cookie`, so the header is present twice.

## 2. Session

Configuration `cmd/nutreek/main.go:125-133`; library `github.com/alexedwards/scs/v2@v2.9.0`.

| Property | Value |
|---|---|
| Cookie | `nutreek_session`, Path `/`, HttpOnly, SameSite=Lax, Secure only when env is prod, persistent (Expires + Max-Age, `session.go:211-213`) |
| Token | 32 random bytes, base64url without padding, 43 chars (`data.go:618-625`) |
| Storage | `sessions(token PK, data BLOB, expiry REAL)` (migration 0002); token stored **raw**, `HashTokenInStore` never set; data = gob; expiry = Julian day |
| Lifetime | 30 days absolute; idle 7 days |
| Demo | lifetime 24 h, idle from config (`cmd/nutreek/demo_on.go:30-31`) |
| Cleanup | expired rows every 5 minutes (sqlite3store `sqlite3store.go:31`) |

Rules:

1. Row and cookie expiry = `min(deadline, now + idle)` (`data.go:111-117`).
2. An idle timeout is set, so every loaded session is marked modified (`data.go:78-83`): each request with a valid session rewrites the row and sends `Set-Cookie`.
3. A row is valid while `julianday(now) < expiry`, strict (sqlite3store `sqlite3store.go:67`).
4. A request without a session, or with an unknown token, gets an empty session; nothing is stored until something is put (`data.go:59-68`).
5. `RenewToken` deletes the old row, makes a new token, **keeps the data**, resets the deadline to now + lifetime (`data.go:282-305`).
6. `Destroy` deletes the row and all data (`data.go:129-150`).

DV-10: the rewrite stores a hashed token in a new table; existing sessions end at cutover. `NUTREEK_SESSION_KEY` is validated (hex, >= 32 bytes, required in prod, `internal/config/config.go:221-242`) and then never used; the rewrite signs the cookie with it.

### 2.1 Keys

| Key | Meaning | Source |
|---|---|---|
| `user_id` | signed-in account | `app/auth_handlers.go:16` |
| `pw_stamp` | password stamp (2.2) | `app/recovery_handlers.go:32` |
| `flash` | one message: an i18n key or a ready text | `app/auth_handlers.go:55-92` |
| `mfa_user`, `mfa_at`, `mfa_stamp` | second step pending | `app/twofactor_handlers.go:20-23` |
| `wa_login`, `wa_reg`, `wa_name`, `wa_at` | passkey ceremony | `app/passkey_handlers.go:24-27` |
| `sso_state`, `sso_nonce`, `sso_verifier` | OIDC start | `app/sso_handlers.go:23-25` |
| `sso_link_user/issuer/subject/email/at` | OIDC link pending | `app/sso_handlers.go:28-32` |
| `demo_welcome` | demo notice | `app/demo_handlers.go:14` |
| `prices_notice_closed`, shopping merge undo | see shopping.md | `app/stores_handlers.go:382`, `app/shopping_handlers.go:272` |

### 2.2 Loading the user (`app/middleware.go:55-88`)

1. No `user_id` -> anonymous.
2. User not found -> remove `user_id`, anonymous. Any other DB error -> log, anonymous, session kept.
3. Outside the demo: `pw_stamp` must equal `hex(SHA-256(password_hash string)[0:8])` (`app/recovery_handlers.go:45-48`). Different or missing -> remove `user_id` and `pw_stamp`, anonymous. This is how a password change ends every other session.
4. `requireAuth`: anonymous -> 303 `/login` (demo: `/`) (`app/middleware.go:91-99`, `app/app.go:193-198`). No return URL is kept.

## 3. CSRF

Sources: `app/middleware.go:19-50`; `github.com/justinas/nosurf@v1.2.0` `handler.go`, `token.go`, `exempt.go`.

**Cookie** `csrf_token`: standard base64 of 32 random bytes, Path `/`, HttpOnly, SameSite=Lax, Secure only in prod, Max-Age 43200. Bound to the cookie only, not to the session. Unchanged by login and logout.

**Check** for methods other than GET, HEAD, OPTIONS, TRACE (`handler.go:26`):

1. Exempt path -> pass. Globs `/admin/*` and `/api/*` with `path.Match`, where `*` never crosses `/`. So `/admin/reconcile-ingredients` and `/admin/refresh-off-dump` are exempt; `/admin/panel/...` and **`/api/v1/...` are not**.
2. Origin check (`handler.go:187-254`):
   1. `Sec-Fetch-Site: same-origin` -> pass, nothing else is looked at.
   2. Else `Origin` present and not `null`: must equal scheme + host of the request.
   3. Else `Referer`: must be present and of the same origin.
   4. The scheme is https when the connection is TLS **or `X-Forwarded-Proto` is `https`, from any peer** (`app/middleware.go:32-37`). It applies to http requests too.
3. Token sent: header `X-CSRF-Token`, else form field `csrf_token`, else multipart field (`handler.go:74-93`).
4. The sent token is masked: base64 of 64 bytes = pad (32) followed by `token XOR pad`. The bare 32-byte token is rejected (`token.go:79-90`). Constant-time comparison.
5. Failure -> 403, text `CSRF verification failed` (`app/middleware.go:44`).

A cookie of the wrong length is replaced and that same POST fails.

| Case | Result |
|---|---|
| POST, valid cookie and masked token, `Sec-Fetch-Site: same-origin` | pass |
| same, no `Sec-Fetch-Site`, no `Origin`, no `Referer` | 403 |
| same, `Origin: null`, same-origin `Referer` | pass |
| `Sec-Fetch-Site: same-site`, foreign `Origin` | 403 |
| POST `/api/v1/water` with a valid Bearer token only | 403 (DEF-01; **DV-01** exempts it) |

## 4. Rate limits (`app/rate_limit.go`)

Fixed window, in memory, per process. For key `k`:

1. No bucket, or `now - first > window` (**strict**, `:51`) -> new bucket with count 1, allow.
2. `count >= max` -> deny, count unchanged (`:55`).
3. Else count + 1, allow.
4. Stale buckets are pruned at most once per window (`:72-82`).

| Limiter | Max | Window | Key | Where |
|---|---|---|---|---|
| login (shared with POST `/auth/oidc/link`) | 5 | 1 min | IP | `app/app.go:118`, `app/sso_handlers.go:245` |
| register | 5 | 1 min | IP | `app/router.go:107-111` |
| forgot | 5 | 1 min | IP | `app/app.go:136-160` |
| forgot, second gate | 1 | 1 min | lowercased email | same |
| second step | 10 | 1 min | IP | same |
| passkey | 20 | 1 min | IP | same |
| password checks while signed in | 5 | 1 min | account, counts right and wrong tries (new app: 5 for each session, then 20 for the account, DV-81) | same; `app/twofactor_handlers.go:371-376` |
| OIDC start and callback together | 20 | 1 min | IP | `app/router.go:129` |
| search | 60 | 1 min | IP | `app/router.go:138` |
| admin token routes | 30 | 1 min | IP | `app/router.go:423` |

Middleware limiters answer 429 plain text; login, forgot and the second step render their page with 429. DV-13: in the rewrite wrong passwords are also counted per typed email, survive a restart, and after 10 make the next try wait.

**Known browsers** (DV-13, new). Every answer that gives a session also sets the cookie `nutreek_device` (`Devices::remember` in `rust/crates/nutreek-web/src/devices.rs`); a password sign-in with a valid one for the typed email is counted by it and not by the email. Built for sign-in, registration, the second step (section 8: once the code is right, not after the password), passkey (section 9) and password change (section 13), with the stamp of the new password. The password reset (section 7) gives it too, without a session: who used the link has the mailbox. A sign-in with the provider (section 10) gives it with the session.

**Client IP** (`:126-164`): peer not trusted -> peer. Else walk `X-Forwarded-For` from the right: an entry that does not parse -> peer; the first untrusted one -> that address (4-in-6 unmapped); all trusted -> the leftmost. Trusted = configured list, or loopback only when none is configured (`:187-198`); an empty variable counts as unset. `none` trusts nobody; a `/0` range is refused at startup (`internal/config/config.go:257-294`).
**Bucket** (`:114-124`): IPv6 is grouped by /64; IPv4 is whole.

## 5. Password (`internal/auth/password.go`)

| Rule | Value |
|---|---|
| Length | 8 to 72 **bytes**, not characters (`:29-42`) |
| Hash | bcrypt, cost 12, prefix `$2a$` (`:22`) |
| Verify | mismatch -> wrong password; malformed hash -> another error (`:46-55`): 500 at login, "wrong password" where `passwordOK` is used |
| Over 72 bytes at verify | not refused; `CompareHashAndPassword` has no length check (x/crypto v0.58.0 `bcrypt.go:108-116`). Bcrypt uses the first 72 bytes, so a longer input with the right first 72 bytes is accepted |

## 6. Sign in, register, sign out

### 6.1 POST `/login` (`app/auth_handlers.go:118-183`)

1. Login limiter -> 429 page, `auth.error.too_many_attempts`.
2. Email trimmed; lookup trims and lowercases (`db/users.go:54`).
3. Unknown account or wrong password -> 401, same message `auth.error.invalid_credentials`. An unknown account skips bcrypt, so timing differs (**DV-02** equalises it).
4. Second step on -> section 8, else: `RenewToken`, put `user_id`, `pw_stamp`, flash; 303 `/`.

Quirks: success does not reset the limiter (`:157-159`); a POST from someone already signed in works and keeps the old session data. GET `/login` when signed in -> 303 `/`.

### 6.2 POST `/register` (`app/auth_handlers.go:204-257`)

Checks in order, each 422 with the form: required fields; `mail.ParseAddress`; display name <= 64 **bytes** (`:222`); password length; duplicate email -> `auth.error.email_taken`. Then `RenewToken`, sign in, 303 `/onboarding`.

Defect: `ParseAddress` also accepts `Name <user@example.test>` and the **raw** string, lowercased, is what gets stored (`:218`, `db/users.go:34`). DV-06 keeps the normalisation; DV-07 keeps registration open by default; DV-69 takes only the address, DV-73 at most 254 bytes of it.

### 6.3 POST `/logout` (`:268-274`)

`Destroy`, 303 to `/login`. No GET route.

## 7. Password reset (`app/recovery_handlers.go`, `db/password_resets.go`)

Mounted only when mail and the resets store are configured (`app/router.go:35,121`).

**POST `/forgot`** (`:81-112`):

1. IP limiter -> 429 page.
2. Lowercase + trim; `ParseAddress` fails -> 422.
3. Email limiter denies -> send nothing, same answer.
4. More than 8 sends running -> dropped silently (`app/app.go:139`).
5. Always 303 `/forgot/sent`, whether or not the account exists.

**Send** (`:116-145`), in the background, 45 s limit:

1. Token = 32 random bytes, base64url without padding. Only hex SHA-256 is stored.
2. Expires in 1 h. Refused silently if the existing row has `expires_at > new_expiry - 15 min`, i.e. a link less than 15 minutes old (`db/password_resets.go:33-39`).
3. In one transaction: delete the account's row and all expired ones, insert the new one. One link per account.
4. Language: the account's if supported, else that of the request. Link = `BASE_URL + "/reset/" + token`.

**GET `/reset/{token}`**: valid while `expires_at > now` (strict) -> form; else 410 page.

**POST `/reset/{token}`** (`:197-247`):

1. Hash the new password. Too short or too long -> 422; the link stays usable.
2. Consume: `DELETE ... RETURNING` (single use). Nothing deleted -> 410.
3. Update the password.
4. Revoke all API tokens, unlink all OIDC identities, clear the second step, delete passkeys. Errors are joined; all four are attempted.
5. `RenewToken`, remove `user_id` and `pw_stamp`, flash, 303 `/login`. No automatic sign-in.

Not one transaction. No limiter on `/reset`.

**In the rewrite** (`rust/crates/nutreek-web/src/auth/recovery.rs`): the link moves its hash into the session, which gets a new token, and goes on to `/reset`, whose form names the link by a hash of that hash (DV-71). A new session, as at any sign-in, drops the link. `/forgot` asks the mail server first and then makes the link (DV-107, DV-108). The new password and all that ends with it are one transaction (DV-109). A page open from Go can still be sent to `/reset/{token}`.

> **Crash, confirmed by a scratch test.** `App.Identities` is set only when OIDC is configured (`cmd/nutreek/main.go:221-222`). With mail on and OIDC off, step 4 calls `UnlinkAll` on a nil store (`app/recovery_handlers.go:235`, `db/identities.go:52-54`) and panics. Observed end state: status 500; the **new password works**; the link is spent; API tokens are revoked; **the second step is still on and the passkeys are not deleted** (passkeys by reading order), although the password has already changed: a passkey added by an intruder still signs in. Existing tests miss it because the helper always sets `Identities` (`app/testhelper_test.go:62`). OQ-28 excludes crashes from replication: proposed target behaviour is step 4 skipping the store that is not configured. Decided: DV-18.

## 8. Second step (`app/twofactor_handlers.go`, `internal/mfa/mfa.go`, `db/two_factor.go`, migration 0054)

On for an account when `totp_on` or `email_on` (`db/two_factor.go:35`).

**Start** (`:46-60`): `RenewToken`; put `mfa_user`, `mfa_at`, `mfa_stamp`. Only email on -> send a code, 303 `/login/2fa?m=email`; else 303 `/login/2fa`. Pending while `now - mfa_at <= 10 min` (inclusive, `:63-71`).
**Method** (`:147-159`): `recovery` always; `email` needs it on and mail configured; `totp` needs it on; default TOTP if on, else email.

**POST `/login/2fa`** (`:212-285`):

1. Nothing pending -> 303 `/login`. The account was deleted meanwhile, or any other error reading it -> **500**.
2. `mfa_stamp` differs from the current password stamp -> clear, `/login`.
3. IP limiter, then **reserve a try** in the DB. Either denies -> 429 page shown as "locked", also when only the IP limiter denied.
4. Check the code.
5. Wrong -> 401 with tries left = `max(5 - failed, 0)`.
6. Right -> reset failures, `RenewToken`, clear pending, sign in, 303 `/`.

**POST `/login/2fa/email`** (`:184-208`), sends the code again:

1. Nothing pending -> 303 `/login`; user gone -> 500.
2. Email method off, no mail configured, or IP limiter denies -> 303 `/login/2fa`, no message. The limiter is the one of the code check, 10 a minute per IP (`app/app.go:145-146`), so resends use up tries.
3. Send as in 8.2, then 303 `/login/2fa?m=email&sent=1`, also when sending failed.

It checks neither `mfa_stamp` nor the lock: a locked account, or one whose password has changed, can still be sent a code. The code check then refuses it.

**Reserve** (`db/two_factor.go:146-161`), one UPDATE, only when `locked_until <= now`:

- an expired lock restarts the count at 1, else `failed + 1`;
- when it reaches 5, `locked_until = now + 300`;
- the 5th try is still checked and may succeed.

Locked while `locked_until > now`, strict (`:38`).

**In the rewrite** (`rust/crates/nutreek-web/src/auth/second_step.rs`): a code that could not be mailed is said (`sent=0`), and another may go at once (DV-110, DV-112); without a mail server a recovery code is asked for (DV-111). What is pending is one key of a session of nobody, which any sign-in ends (DV-84); the first account is signed out by then (DV-87). The check, the try and the new session are one transaction. DV-85 and DV-114 cover an account that changes meanwhile.

### 8.1 TOTP (`internal/mfa/mfa.go`)

| Item | Value |
|---|---|
| Secret | 20 random bytes, base32 without padding |
| Algorithm | HMAC-SHA1, 6 digits, 30 s |
| Input | trim, remove spaces, must be 6 long |
| Accepted steps | current - 1, current, current + 1, only if `step > last_step`; the highest match is taken (`:84-102`) |
| Single use | `UPDATE ... WHERE last_step < ?` (`db/two_factor.go:91-98`) |
| At rest | sealed with the same envelope as store tokens (section 11) |
| QR | level M, quiet zone 2 (`:166-188`) |

Setup: GET of the scan page writes a pending secret, or reuses the unconfirmed one; without `NUTREEK_SECRET_KEY` it redirects to the security page (`app/twofactor_handlers.go:414-417`).
Confirm (`:475-508`), errors 422: verify the code with `last_step = 0`; **only if right** check the password; only if both are right ask the IP limiter. Quirk: wrong codes on this page are not limited. New app: an unconfirmed secret is shown again only to the session it was made for, which keeps the sealed text in its data (DV-89); turning the app on gives the session a new token and ends the others of the account (DV-90).
Disable needs the password; recovery codes go when no method is left.
Defect: TOTP on and the secret key later removed -> the page opens, but a code of the app answers 500; a recovery code works. New app: the page asks for a recovery code (DV-86); a secret that cannot be read cannot be confirmed either (DV-88).

### 8.2 Email code

| Item | Value |
|---|---|
| Code | 6 digits, uniform in 0-999999, zero padded |
| Stored | 12-byte hex salt, `hex(SHA-256(salt + ":" + code))` |
| Valid | 10 min, strict (`expires <= now` is invalid, `db/two_factor.go:127`) |
| Resend | not sent again within 60 s of the last while it is valid; the page still says sent (`app/twofactor_handlers.go:86`) |
| Single use | compare and clear in one UPDATE |
| Sending | in the request, 30 s limit; account language, else English |

Turning it on or off clears the stored code. Confirm order: password, IP limiter, code; errors 422. New app: when the code is spent, as after turning the email off, a new one to turn it on still waits for the 60 s (DV-116); turning it on gives the session a new token and ends the others of the account, as for the app (DV-115).

### 8.3 Recovery codes (`internal/mfa/mfa.go:105-134`)

10 codes `xxxxx-xxxxx`, alphabet `abcdefghjkmnpqrstuvwxyz23456789` (31 characters). Input: lowercase, drop spaces and dashes, put the dash back when 10 characters remain. Salted SHA-256; every unused code is compared; `used_at` set once. Shown once, `Cache-Control: no-store`. Regenerating needs the second step on and the password, and replaces all in one transaction.

A password **reset** clears the second step; a password **change** does not.

## 9. Passkeys (`app/passkey_handlers.go`, `db/passkeys.go`, migration 0055)

On when `NUTREEK_BASE_URL` is set and not in the demo; RP id = its host name, origin = the base URL (`cmd/nutreek/main.go:202-211`). The begin and finish routes answer JSON, `no-store`, bodies <= 64 KiB; `GET .../new` returns HTML (`app/passkey_handlers.go:194-198`). A ceremony lasts 5 minutes and is single use; `wa_at` is shared by both ceremonies, so starting one moves the clock of the other (new app: each has its own, DV-93).

**Sign in**: begin (limiter -> 429) asks for a discoverable credential with user verification. Finish:

1. Take the ceremony out of the session; missing or old, or limiter -> 401.
2. Find by credential id; the user handle must match byte for byte.
3. Library verification; clone warning -> 401.
4. Counter: new count 0 is accepted, else it must be greater than the stored one (`db/passkeys.go:110-118`) -> 401.
5. `RenewToken`, sign in, `{"redirect":"/"}`. **Skips the second step** on purpose (`app/passkey_handlers.go:126-127`; DV-08, kept for parity).

**Add**: name trimmed, 1-64 **bytes** (422); password or limiter (403); at most 10 (422); resident key and user verification required; existing ones excluded. The account keeps one random 32-byte handle.
**Delete**: a form; answers flash + 303 to the security page, also for a wrong password; an id that is not a number -> 404 page. Needs the password; an id that is not yours changes nothing, and the page still says that it was removed (`:302`; new app: it does not, DV-94).

**In the rewrite** (`rust/crates/nutreek-web/src/auth/passkeys.rs`): `passkey-auth` 0.3.2, on the conditions of [the source review](../spikes/passkeys.md). Each ceremony is a key of its own in the session, taken before its answer is checked; a visitor without a session gets one of nobody, which ends after 10 minutes and not after 7 days (DV-99). The stored JSON is that of go-webauthn with fewer fields (DV-97), and a sign-in changes only `backupState` and `signCount`: a passkey of either app signs in to the other (`rust/roundtrip.py`). DV-95 lists what the library refuses, DV-96 is the RP ID. As in Go, the server does not start with an IP address in `NUTREEK_BASE_URL`.

## 10. OIDC (`app/sso_handlers.go`, `internal/sso/sso.go`, `db/identities.go`, migration 0052)

**Start**: state and nonce 16 random bytes hex, PKCE S256, scopes `openid profile email`. Discovery is cached after the first success. Error -> login page, 401, `auth.error.sso_failed`.

**Callback** (`:85-155`):

1. Drop any pending link; take state, nonce and verifier (single use); constant-time state comparison.
2. Exchange within 20 s; verify the id token and nonce. Email from the token, else from userinfo, whose subject must match. `email_verified` must be the boolean `true`. Name falls back to `preferred_username`, then email.
3. Known (issuer, subject) -> sign in, **no second step** (DV-08).
4. Email of an existing account -> pending link, < 10 min, 303 `/auth/oidc/link`.
5. Automatic creation off -> 401 `sso_no_account`.
6. Create: bad address -> 500; name cut to 64 bytes on a character boundary; random password; 303 `/onboarding`.

**POST `/auth/oidc/link`**: login limiter 429; wrong password 401; identity already taken 409; then the second step if on, else sign in.

An account is found by (issuer, subject) and never by email after the first link.

**In the rewrite** (`rust/crates/nutreek-web/src/auth/sso.rs`, and `oidc.rs` for the provider): `openidconnect` 4.1 as [the spike](../spikes/outbound.md) proved it, every call through `egress`. What is pending is one key of a session of nobody, new at the start and again when a password is asked for; any sign-in ends it, and the last write checks that it is still there (DV-118). With a second step the identity is linked once the code is right (DV-117). The description and the keys of the provider are read at each sign-in, by at most 8 requests at once (DV-119). The secret does not follow a redirect (DV-124). DV-121 is what becomes of an odd email, name or `sub`; DV-120 is `NUTREEK_OIDC_AUTO_CREATE` beside a closed registration; DV-123 is the count of wrong passwords.

## 11. Secret envelope (`internal/stores/secret.go`)

AES-256-GCM; key = SHA-256 of `NUTREEK_SECRET_KEY`; text = standard base64 of `nonce (12) || ciphertext || tag (16)`; no associated data. Used for store plugin tokens and TOTP secrets alike.

## 12. API tokens (`db/api_tokens.go`, `app/middleware.go:138-163`, `app/api_handlers.go`)

| Item | Value |
|---|---|
| Format | `nutreek_` + 64 hex characters; hex SHA-256 stored; shown once |
| Header | `Authorization: Bearer <token>`, prefix case-sensitive |
| No header | 401 `missing token` |
| Unknown | 401 `invalid token` |
| Token whose user is gone, other errors | 500 `internal error` |
| Use | `last_used_at` written on every call; no expiry, scope or limit |
| Create | needs feature `api_access`; name not empty (not trimmed), <= 100 characters, else a silent 303. New app: at most 20 tokens for an account, then 422 with the page and `settings.tokens.limit` (DV-82) |
| Revoke | another user's token: silent |

Middleware order: token, then feature `api_access` (refusal as in premium-coach.md, R-20), then the JSON content type (`app/router.go:410-413`).
`/api/v1` accepts the token only; a session cookie does not sign in. POST also needs a CSRF token today (section 3).

| Endpoint rule | Behaviour |
|---|---|
| Water | integer > 0, no maximum |
| Weight | `0 < w <= 500` in the handler (`app/api_handlers.go:218`) but `< 500` in the DB (migration 0014): exactly 500 -> **500** (new app: 400, DV-63) |
| Workout | duration > 0; more than 720 breaks the DB check (migration 0050) -> **500** (new app: 400, DV-63) |
| Ingredient search | limit 1-100, default 20 |
| Week | GET creates the week's row |
| Numbers | `float64(int(f*100+0.5))/100` (`:129-131`); truncates toward zero, so negatives round differently |

## 13. Settings and admin

**Change password** (`app/settings_handlers.go:275-329`): limiter of the password checks (section 4) 429; wrong current 422; new < 8 bytes 422; no match 422; new > 72 bytes -> **500** (defect, `:308,317-320`). Other sessions end through the stamp; API tokens, passkeys, identities and the second step stay. A pending reset link stays too (new app: it stops working, DV-83).
**Delete account** (`:242-273`): password + limiter; one DELETE relying on cascades (DV-04 for accounts with own ingredients); `Destroy`.
**Owner** (`app/owner_handlers.go:18-23`): `EqualFold(trim(user email), configured owner email)`. The configured value is not trimmed (`internal/config/config.go:172`), so a stray space disables the owner. Others get 404.
**Admin token** (`app/admin_handlers.go:13-27`): limiter first; none configured -> 404; wrong -> 403 `invalid admin token`; constant-time.

## 14. Demo sign-in (`app/demo_handlers.go`)

`POST /demo/session`: user count >= limit -> 503 page; else create a group and sign in; `coach` -> `/coach`, else `/`. A group may pass the limit by 3 (`:22`). `POST /demo/as`: only members of the same group, others 404. No `pw_stamp` is written; the demo does not check it.

## 15. Open points

1. Decided: DV-18 (reset crash, section 7).
2. Owner: `X-Forwarded-Proto` trusted from any peer. Replicate, or tie it to the trusted proxies? The plan proposes the second; open: OQ-58.
3. Owner: passwords over 72 bytes on change (500 today). Decided 2026-12-24: 422, as in reset (OQ-59, DV-72).
4. Runtime: passkey sign-in with a real authenticator and OIDC with a real provider were read, not run.
