# Spec: features, subscriptions, coach (05 s3.6; R-20, R-21, R-22)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`. Status words as in auth.md.

## R-22 Coach and the plan a client uses (derived from code)

**Effective plan** (`internal/service/planner_service.go:38-49`):

1. The user has a coach row with `assigned_plan_id` -> that plan, loaded by id without an ownership check (`db/nutritionist.go:207-216`).
2. Else the user's active plan, **created if missing** (`db/nutritionist.go:28-57`): a read page can write a row.

The coach's role and premium are not looked at again: an assigned plan stays in effect after the coach loses the role or the subscription. The same rule in SQL is `effectivePlans` (`db/nutritionist.go:367-368`), used by `HasVariations` and by the suggested ingredients.

**Page and writes** (`app/nutritionist_handlers.go`):

- `GET /piano-nutrizionale` shows the assigned plan **read-only** (`:86-93`), without the slots of the user's active template.
- Every write (meal type, variation, duplicate, item: `:192-522`) acts on the **caller's own active plan**, never on the assigned one. An id outside it -> 404 page. The server does not refuse writes while a coach plan is assigned: they change the user's own plan, which the page is not showing.
- kcal on the page: recipes the user can see plus those the **coach** can see (`:145-163`), so the coach's private recipes count. The generator resolves recipes as the client only (`internal/service/planner_service.go:149-170`), so the same recipes count **0** there. Defect: the page and the generated week disagree; the new app counts them (DV-48). Drafts count 0 on the page for everybody (`db/recipes.go:659`).

**Schema** (migration 0025): `coach_clients` has `UNIQUE(client_id)` (one coach at most), `UNIQUE(coach_id, client_id)`, `CHECK(coach_id <> client_id)`; `assigned_plan_id` becomes NULL when the plan is deleted; rows go with either user.

**Access** (`app/coach_handlers.go:17-26`): role not `coach` -> 404; then feature `coach_mode` (R-20).

**Add a client by email** (`app/coach_handlers.go:75-119`), first failure wins, all as flash + redirect: empty email; user not found; the coach's own account; client already has a coach.
Demo: by id, only from the coach's own demo group (`app/demo_handlers.go:89-100`).

**Assign a plan** (`db/coach.go:91-106`): one UPDATE; it changes something only if the client belongs to the coach **and** the plan belongs to the coach. Empty `plan_id` = remove the assignment.

**Plan library** (`db/nutritionist.go`):

| Operation | Rule |
|---|---|
| Create | inactive (`:81-91`) |
| List | active first, then `created_at`, `id` (`:94-99`) |
| Activate | transaction: owner check, all to 0, one to 1 (`:138-164`); a unique partial index guards it |
| Delete | only own and **inactive**; an active one answers "not found" (`:183-195`) |
| Rename | own only (`:167-179`) |
| Duplicate variation | same meal type, `sort_order = max + 1`, items copied with their order, one transaction (`:526-568`) |
| Add item | recipe and ingredient must be visible to the **plan owner** (`:573-614`) |
| Ensure meal type | case-insensitive on `lower(name)`, ASCII only in SQLite (`:639-648`) |

`sort_order` starts at 0 through the create functions and at 1 through `EnsureMealType` (`COALESCE(MAX, 0) + 1`) on an empty plan. Quirk.

## R-20 Features (`app/features.go:66-96`)

`HasFeature(user, key)`, first match wins:

1. Premium gating off for the instance (`Cfg.PremiumEnabled` false) -> **yes**, even for a disabled feature.
2. The user is the owner -> **yes**, even for a disabled feature. A space around `NUTREEK_OWNER_EMAIL` leaves Go without an owner; the new app trims it (DV-62).
3. The feature list cannot be read -> **yes** (fail open, commented as intended); the new app says no (DV-31).
4. The feature exists:
   1. `enabled = 0` -> no (kill switch);
   2. `is_premium = 0` -> yes;
   3. no user -> no;
   4. the subscription cannot be read -> **yes** (fail open; the new app says no, DV-31);
   5. else the subscription must be active (R-21).
5. Unknown key -> **yes**.

| Key | Premium at seed (migration 0023) | Used by |
|---|---|---|
| `tdee_adaptive` | yes | accepting the measured TDEE only (`app/router.go:270`); the stats page shows it to everyone, with a "Premium" chip |
| `auto_plan` | yes | `POST /week/generate` (`app/router.go:213`) |
| `coach_mode` | yes | coach pages (`app/router.go:391`) |
| `api_access` | yes | all of `/api/v1`, after the token check, and creating tokens (`app/router.go:378,412`) |
| `micronutrients` | no | no gate in the code |

- The feature list is cached 60 s in a **package-level** variable (`:21-51`), cleared by the admin toggles of the same process (`:53-59`).
- Refused (`requireFeature`, `:101-127`), first match wins:

| Request | Answer |
|---|---|
| `HX-Request` exactly `true` | 403, `HX-Redirect: /upgrade?da=<key>`, no body |
| `Accept` contains `text/html` | 303 `/upgrade?da=<key>` |
| other | 403 JSON `{"error":"feature not available on your plan"}` |

- API tokens of a user who loses `api_access` stay stored but every call answers 403 (or the HTML/HTMX form above, chosen by the request headers); they work again when the feature comes back.
- Toggling an unknown key changes nothing and reports no error.

## R-21 Subscription

Active when `status = 'active'` and (`expires_at` is NULL or `expires_at > now`, **strict**) (`internal/domain/subscription.go:22-27`). No row -> not active.

- One row per user (migration 0024). Grant is an upsert, revoke sets the status (`db/subscriptions.go:47-79`).
- Expiry from the admin form: the date + 24 h - 1 s, UTC (`app/admin_panel_handlers.go:235-245`), so the chosen day is included up to 23:59:58 UTC, and 23:59:59 itself is already expired.
- Granting to an unknown user breaks the foreign key -> 500.
- A role other than `user` or `coach` -> flash, no change.

## Open points

1. Owner: should an assigned plan stop when the coach loses role or premium? Today it does not. Parity keeps it.
