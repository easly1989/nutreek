# Spec: reminders as Web Push (05 s3.9 and s3.12; R-23, derived from code)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`. Bare `notify.go` = `internal/notify/notify.go`.

## Data and validation (`db/notifications.go`)

| Item | Rule | Line |
|---|---|---|
| Kinds | `water`, `gym`, `meals` (one each, created **off** on first read), `custom` (many) | :75-93 |
| Defaults | water 08:00-20:00 every 120 min, all days, skip when done; gym 18:30 Mon/Wed/Fri, lead 30; meals all days, lead 10 | :75-79 |
| Days | bit 0 Monday .. bit 6 Sunday, 1..127 | :36,139 |
| Start | `HH:MM`; water also End, with End checked by `ValidTimes` | :139-144 |
| Lead | 0..240 min | :139 |
| Water step | 30..720 min | :144 |
| Title | <= 200 characters; not blank for custom | :139,146 |
| Quiet hours | on, 22:00-07:00 until saved; `from` may be later than `to` | :201,217 |
| Time zone | not empty, <= 64 bytes, known to the zone database | :231 |
| Device | https, host, no user info, <= 2000 bytes; both keys not empty; user agent cut to 300 bytes | :283-299 |
| Devices per user | 10; an endpoint already owned by the user does not count; one that belongs to someone else **moves** to the new user | :279-312 |
| Muted meals | names, <= 200 characters, others skipped; compared in lower case | :241-276 |
| Sent log | (user, key) unique; entries older than 2 days dropped | :344-357 |

HTTP (`app/notifications_handlers.go`): invalid reminder or quiet hours -> flash and 303; unknown kind -> 400; a custom id of another user -> 404 on save, silent on delete. Bad numbers read as 0 and then fail validation. Saving `meals` forces start 08:00 and all days (`:122-125`) and rewrites the muted list from the ticked names. Subscribe: JSON up to 8 KiB, 400 / 204; an unknown time zone is ignored and the old one stays (`:233-235`). Test: 502 when any device failed, even if others were reached; else `{"sent":n}`. Subscribe and test answer 404 when push is off (demo).

## Tick

1. A ticker fires every minute; the first tick is one minute after start. The sent log is cleaned at the first tick and then every 60 (notify.go:137-153).
2. Load enabled reminders of users with at least one device, group by user. The order of users is random (map).
3. Per user (notify.go:180-250):
   1. zone = saved zone, else UTC; local = now in that zone;
   2. inside quiet hours -> nothing. A reminder due then is **lost**, not delayed;
   3. language = user's, else Italian;
   4. load devices; none -> nothing;
   5. meals (today's meals with a time) and muted names, only if a `meals` reminder is on; water state likewise, target 2000 when unset;
   6. for each event of `Due`: insert the key **first**; if it was there, skip; then push. A push that fails is not tried again.
4. An error for one user is logged; the others go on.

## Quiet hours (notify.go:325-343)

`m = hour*60 + minute`. `from == to` -> never quiet. `from < to` -> `from <= m < to`. Else `m >= from || m < to`. Text that does not parse as `%d:%d` counts as 0.

## `Due` (pure, notify.go:348-415)

- `moment(day, mins)`: wall-clock date built from the calendar (minutes may be negative or beyond 24 h), so 08:00 stays 08:00 when clocks change. A time that does not exist is moved as Go `time.Date` does: test with the same zones.
- `due`: `now - window < moment <= now`, window 2 minutes. With one tick a minute a moment is seen twice; the key makes it single. A stop longer than 2 minutes loses it.

| Kind | Condition | Key | Tag |
|---|---|---|---|
| water | today is on; not (skip-when-done and (total >= target, or last entry less than 1 h ago)); each slot start, start+step, .. <= end | `water:<day>:<HH:MM>` | `nutreek-water` |
| gym | for today and tomorrow: that day is on, moment = start - lead of that day | `gym:<session day>` | `nutreek-gym` |
| meals | today is on; each of **today's** timed meals not muted, moment = start - lead | `meal:<id>:<day>` | `nutreek-meal-<id>` |
| custom | today is on, moment = start (no lead) | `custom:<id>:<day>` | `nutreek-custom-<id>` |

Defects of Go that the new app does not copy, and one quirk it keeps:
- A meal shortly after midnight whose lead reaches into the evening before is never announced; gym handles that case, meals do not (fixed: DV-64).
- Rows of kind "reminder" in the plan are included among the timed meals (kept).
- Changing a time after the notice went out: only water gets a new key (it holds the slot time) and can go out again; gym, meal and custom keep the same key and do not go out twice in a day (fixed: their keys end with the time, DV-65).

Texts come from the catalog keys `notify.*`. Meal: title = meal name, body = `<note> · <time>` when there is a note.

## Sending (notify.go:81-122, `internal/notify/client.go`)

- Payload JSON `title, body, url, tag, icon`; TTL 3600 s, normal urgency, VAPID signature.
- Devices in parallel; one slow device does not hold the others.
- 401, 403, 404, 410 -> the device is deleted. Other >= 400 -> error, device kept. Everything else, 3xx included, counts as sent.
- A network error is logged without the endpoint (it is a secret address).
- VAPID pair: `instance_settings` keys `vapid_public`, `vapid_private`; made at start when either is missing (notify.go:48-71). They must survive the migration, or every device has to subscribe again.

**Address guard** (`internal/notify/client.go:12-48`), checked on the **resolved** address at connect time, after unwrapping IPv4-in-IPv6: loopback, private, link-local, multicast, unspecified, 100.64/10, 0/8, 192.0.0/24, 198.18/15, 240/4, `::/96`, `64:ff9b::/96`, `100::/64`. No redirects, no proxy. Used by push and by store plugins (R-24).

## Open points

1. None for the owner.
2. Runtime: real browsers' push services were not contacted.
