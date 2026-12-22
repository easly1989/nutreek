# Contract with the Go app

- `routes.tsv`: every route of the Go app, taken from the real chi router with `chi.Walk`.
- `deviations.md`: the register of the differences between the Go app and the new one.

## routes.tsv

Do not edit it. `TestRoutesContract` (`internal/app/routes_contract_test.go`) rebuilds it in `go test ./...` and fails when the committed file differs. To rewrite it:

```bash
go test ./internal/app -run TestRoutesContract -update
```

Tab-separated; lines starting with `#` are comments. `/static/*` is one row with method `*` (one registration that answers every method) and counts as one route.

| Column | Meaning |
|---|---|
| `method`, `pattern` | as registered in chi |
| `guard` | what stands between a request and the handler, in order; `-` for none |
| `demo` | `yes`: also in the demo build; `no`: not in the demo build; `only`: demo build only |
| `requires` | the variables that must all be set for the route to be mounted, counting the ones `config.Load` demands for them; `-` for none |

### Configurations and build tags

`internal/app` has no build tags: the test runs without any and sets the `App` fields that `cmd/nutreek` would set.

| Configuration (count in the header of the file) | What is set |
|---|---|
| minimal | what `main.go` always sets, including two-factor, the update checker and the store plugins |
| base-url | minimal plus `NUTREEK_BASE_URL` (passkeys) |
| base-url+smtp | plus `NUTREEK_SMTP_HOST` (password reset); SMTP cannot be set without a base URL |
| base-url+oidc | base-url plus `NUTREEK_OIDC_ISSUER`; OIDC cannot be set without a base URL either |
| all | all three |
| demo build | all three plus what `applyDemo` does under `-tags demo`: `Demo` and `DemoLimits` set, no update checker |

The rows are the union of `all` and `demo build`: no single configuration has all of them. The demo wiring is copied into the test, so a change to `cmd/nutreek/demo_on.go` that affects routing must be copied there too.

No other variable mounts or unmounts a route. `NUTREEK_ADMIN_TOKEN`, `NUTREEK_OWNER_EMAIL` and `NUTREEK_PREMIUM_ENABLED` act when the request arrives: the routes they concern are marked in `guard` (`admin-token`, `owner`, `feature:<key>`).

### Guards

| Guard | Effect | How the test finds it |
|---|---|---|
| `csrf` | a request without a token gets 403; safe methods (GET, HEAD, OPTIONS, TRACE) always pass, so on the `*` row of `/static/*` it concerns the other methods | asks the attached CSRF middleware, for every method but GET (`/static/*` is asked as a POST) |
| `auth` | signed out: 303 to `/login` (`/` in the demo) | name of the middleware |
| `api-token` | no valid Bearer token: 401 | name of the middleware |
| `coach` | not a coach: 404 | name of the middleware |
| `owner` | not the owner: 404 | name of the middleware, or of the wrapper around the handler |
| `admin-token` | token unset: 404; wrong: 403 | name of the wrapper around the handler |
| `feature:<key>` | premium gate, only with `NUTREEK_PREMIUM_ENABLED=true` | name of the middleware; the key by calling it with every feature switched off |
| `ratelimit` | per address, 429 | name of the middleware or wrapper; limits and windows are not in the file |
| `demo-cap` | cap on what one demo user creates, demo build only | name of the middleware, when it does not pass the handler through unchanged |

The test fails on a middleware or outermost handler wrapper whose name it does not know, and when the router-wide middleware is not exactly the expected list, in order.

Of the wrappers around a handler only the outermost is seen: a guard wrapped inside another wrapper is not in the file and does not fail the test.

The three `POST /api/v1/*` rows carry `csrf`: this is what Go does (DEF-01, DV-01). Only the `/admin/*` token routes are exempt.

The router-wide middleware is on every route and not listed: recover, request body caps, trailing-slash strip, security headers, build header, request id, compression, request log, sessions, CSRF, signed-in user, language.

### Not in the file

Checks made inside a handler cannot be derived from the router, and `guard` does not include them:

- rate limits: `POST /login`, `/auth/oidc/link`, `/login/passkey/*`, `/login/2fa*`, `/forgot`, and the password or code tries of the security settings, account deletion and password change (limits: `docs/porting-plan/audit/http-ui.md` section 2.4, and the handlers);
- sign-in state kept in the session by the multi-step flows (2FA, passkey ceremony, SSO link);
- ownership of the `{id}` objects (403 or 404 for another user's data);
- behaviour that changes with the demo, the owner or a plan while the route stays the same.

The parity scenarios (`docs/porting-plan/10-testing-and-parity.md` sections 4 and 6) must cover these.
