# 05 - Domain core and correctness

Status: rewritten on 2026-12-22 for `15-decision-rust.md`. There are no formal proofs any more; the file keeps its old name because other documents link to it.

This page says what `nutreek-domain` and the code around it must guarantee, and how each guarantee is checked. The exact rules are in `specs/`; when this page and a spec disagree, the spec wins.

## 1. Kinds of evidence

| Mark | Meaning |
|---|---|
| **T** | the types make the wrong state impossible to write |
| **V** | golden vectors: same inputs, same output bits as the Go oracle |
| **P** | property test over generated inputs |
| **D** | test against a database or over HTTP, often compared with Go |
| **A** | assumed; listed in `04` s6 |

Agreement with Go comes from V and D only. A property test shows that the code is consistent, not that it does what Go does.

## 2. Conventions

- `nutreek-domain` does no I/O and reads no clock, no environment and no random source: they are arguments. `#![forbid(unsafe_code)]`.
- Functions do not panic on any input. Indexing, `unwrap` and unchecked arithmetic on input data are not allowed; lints enforce it where they can, fuzzing covers the parsers.
- Values with a range (ids, grams, cents, percentages) are types whose constructor validates. A handler gets a user id only from a verified session or token.
- Float expressions are copied from the spec with the same order and the same parentheses: no `mul_add`, no iterator `sum`, no simplification.
- Each rule has its V vectors before its handler is written.

## 3. Rule families

### 3.1 Macros, units, activity (R-01, R-02, R-11, R-38, R-39)
Rules: `specs/macros.md`.

| Guarantee | Check |
|---|---|
| Totals of items, recipes, meals, days and weeks equal Go bit for bit | V |
| Finite, non-negative inputs within the accepted ranges give finite, non-negative macros | P |
| A larger quantity never gives a smaller macro | P |
| Pieces without a unit weight count as grams (quirk) | V |
| Workout kcal is finite, rounded to one decimal, and not negative for non-negative input | V, P |
| The water default of 2000 ml is one constant | T |
| Stored non-finite values are refused when a row is decoded (DV-15, stored part open) | D |

### 3.2 Body indices, TDEE, weight, statistics (R-05 to R-10, R-08b)
Rules: `specs/profile-tdee.md`.

| Guarantee | Check |
|---|---|
| Indices are computed only when "can compute" holds; then BMI, BMR and TDEE are finite | T, P |
| BMI limits 18.5, 25 and 30; NaN gives "obese" (quirk) | V |
| Two default activity factors, 1.4 and 1.2, each at its own call site (DV-12) | V |
| Protein weight equals the JS version in `profile.js` | V, one vector file run through both |
| A weekly estimate is 0 when average, start or end is 0; history keeps `500 < t < 8000`; weights are linear; confidence is `25*n` up to 100 | V |
| The weighted mean is finite and close to the range of its inputs. Exact containment is not claimed: rounding can pass the maximum by a last bit | P |
| An interpolated weight stays between its neighbours, within rounding; flat outside; ties as in Go | V, P |
| Trend text, macro bars and statistics selection | V |

### 3.3 Adherence, replacement, planner (R-03, R-04, R-12, R-13)
Rules: `specs/planner-adherence.md`.

| Guarantee | Check |
|---|---|
| Day score is within 0..100; streak never exceeds the number of days | V, P |
| The replacement list is sorted by the documented key and stable; the current ingredient is not in it | V, P |
| `generate_day` picks one variation per non-empty slot, in slot order, from that slot; empty input gives empty output | P |
| The pick is the first lowest score in the shuffled order, strict `<` | V, P |
| Same input and seed, same output; days are independent | P |
| Go's `math/rand` sequence and `Perm`, bit for bit, if OQ-34 is decided that way. It only breaks ties. The 607-value table is copied from Go's source with its licence. Otherwise: the properties above, and a deviation | V |
| `ErrNoTarget` writes nothing. The other two errors can leave a plan row behind, as in Go | D |
| Proposal, open (OQ-60): create the meals and record their source plan in one transaction, and check for errors before any write. Go does neither | D |
| How close a generated day comes to the target is measured, not guaranteed | statistics |

### 3.4 Shopping (R-14 to R-17, R-26)
Rules: `specs/shopping.md`.

| Guarantee | Check |
|---|---|
| 1 to 4 weeks, starting on a Monday; a change of the number recalculates the list (DV-19) | T, P, D |
| Each plan item, recipe row and household need counts once. Cheat meals and `servings <= 0` count zero; a row the owner skips counts zero for the owner but still counts for the others | P, D |
| With no household and no merges, totals equal Go bit for bit | V |
| With household shares or merges Go adds in random order. The new app has one fixed order, ascending ingredient id, then source order (DV-16, open). Compared within 1e-9 relative, and equal as displayed | V, P |
| Generating twice from the same plan gives the same rows | P, D |
| `checked` stays only if the quantity moved by less than 0.01; `ignored` always stays | V |
| Following merges always ends, at most 8 more hops, also in a loop | P |
| Check before shopping: all or nothing; it never raises a quantity and never deletes a row; limits 0.05 for list rows and 0.005 for manual ones; amount above 0 and up to 1,000,000 | V, P, D |
| Manual quantities `0 < q <= 100000`; a corrected meal row up to 1,000,000 | V |
| Merging manual rows gives `round((a+b)*1000)/1000`; merging ingredients changes the plan rows as Go does | V, D |
| Price: at least one pack; `packs * size >= need - 1e-9` and one pack fewer would not be enough, within rounding; total in whole cents | V, P |

### 3.5 Household (R-18, R-19)
Rules: `specs/household.md`.

| Guarantee | Check |
|---|---|
| Ratio is finite and above 0; it is 1 when either goal is missing | V, P |
| `RoundTo` gives 0, or a whole number of steps, at least one | V, P |
| A ratio of exactly 1 returns the owner's quantity unrounded | V |
| Order of precedence: skipped meal, quantity set by hand (0 included), automatic | V |
| Name 1..60 characters, goal 500..6000, override 0..100000 | T, V |
| At most 6 people besides the owner, counted in the transaction that inserts. The visible rule is the same; Go can pass it when two requests race (open: OQ-60) | D |
| Only the owner's own rows | D, two users |

### 3.6 Premium, subscriptions, coach (R-20 to R-22)
Rules: `specs/premium-coach.md`.

| Guarantee | Check |
|---|---|
| `has_feature` is one pure function; every row of the decision table is a vector. It opens on database errors, as Go does (OQ-19) | V |
| With premium off for the instance nobody is blocked. With premium on, a disabled feature blocks everyone but the owner | P |
| A subscription that has expired stays expired as time goes on; strict at the instant of expiry | V, P |
| The feature list is at most 60 s old and is dropped when the owner changes it | D |
| A refusal answers in the three forms of the spec | D |
| Effective plan: the one assigned by the coach, else the user's own | D |

### 3.7 Sign-in, sessions, CSRF, limits, tokens (F-005 to F-013, F-042, F-043)
Rules: `specs/auth.md`. Security reasons: `11` s2.

| Guarantee | Check |
|---|---|
| A session is valid only before both its limits; using it never moves the absolute one | V, P |
| Session tokens are 32 random bytes; the database holds only a hash (DV-10) | T, D |
| Session and CSRF cookies are built in one place, always with their flags | T, D |
| A password change ends every other session; a reset also clears the second step, passkeys, API tokens and linked identities (DV-18) | D |
| Go's bcrypt hashes verify; a wrong password does not; more than 72 bytes behaves as in Go | V |
| Rate limits: at most `max` per window; IPv6 by /64; the numbers of the spec | V, P |
| Client address: the peer, or an entry of `X-Forwarded-For` read from the right through trusted proxies only | V, P |
| CSRF: origin by `Sec-Fetch-Site`, `Origin`, `Referer` in this order, then the masked token | V, D |
| Go believes `X-Forwarded-Proto` from any peer. Proposal: only from trusted proxies; open (OQ-58) | D |
| No mutating route without a guard | T, route contract |
| Every repository call for a user's object takes the user's id | T, two users |
| TOTP: three steps, each usable once; five wrong tries lock for 5 minutes | V, D |
| Email and recovery codes: Go's salted hashes, single use | V, D |
| Passkeys and SSO: state, nonce, PKCE, issuer, audience, expiry, counter | D, local provider; signatures A |
| API tokens and the admin token: answers of the spec | D |

### 3.8 Migrations and persistence
Rule for schema changes: `09` s2.3.

| Guarantee | Check |
|---|---|
| Each migration runs once, in order, in a transaction; the version moves only when it succeeds; on failure the app does not start | D, stopped half-way |
| Phase A migrations change no Go value and add no constraint on a Go table | D (MG-17) |
| A fresh install has the schema that goose builds from the 57 SQL files | D |
| `foreign_key_check` and `integrity_check` find nothing new | D |
| Decoding a row never panics; an unexpected `NULL`, a non-finite number or unknown text is an error that names the row | P, D |
| Placeholder lists have the right length and stay below SQLite's limit; no user text in SQL | P, review |
| Search text (R-29) becomes only quoted prefix words, so it cannot change the query | V, P |
| A transaction ends in a commit or a rollback on every path, a panic included | D |

### 3.9 Parsers and rules at the edges
Rules: `specs/integrations.md`, `specs/notifications.md`.

| Rule | Guarantee | Check |
|---|---|---|
| R-24 | `blocked_ip` covers every range of the guard in easly1989/nutreek#394 and unwraps IPv4 inside IPv6 first; the connection goes to the address that was checked (DV-17) | V from `main` after #394, P, D |
| R-25 | Plugin address and product fields: the limits of the spec; prices become whole cents | V, fuzz |
| R-27 | Sealed values: Go's open here and ours open in Go; any changed byte fails | V |
| R-28 | OFF products: complete only with all four nutrients, kcal <= 900, sum <= 105; odd JSON never stops the import | V, fuzz |
| R-29 | Barcode: 8, 12 or 13 digits, check digit; normalising twice changes nothing | V, P |
| R-30 | Chosen deltas leave no hole, or a gap is reported; the bootstrap reasons of the spec | V, P |
| R-31, R-32 | Reconciler words, imported names, "aligned" flag | V |
| R-33 | Recipe page: any input, limited depth; the page uses servings only above 0 | V, fuzz |
| R-34 | Photo sizes: within 1..limit, no overflow, crop inside the picture | V, P |
| R-35 | Versions: `newer` is never true both ways; `v1.-2.3` is refused | V, P |
| R-36 | No CR or LF reaches a mail header; `starttls` never falls back | V, D |
| R-37 | Demo: next 03:00 UTC is strictly later; `Prepare` refuses a database with real users before writing | V, D |
| R-23 | Reminders due, quiet hours, keys, clock changes | V |

### 3.10 HTTP and HTML

| Guarantee | Check |
|---|---|
| Hostile requests (conflicting lengths, bad header characters, huge headers or bodies) are refused without exhausting memory | D; the HTTP crates are A |
| Routes, precedence, 404 and 405 as Go | D, route contract |
| Each value is escaped for its context: text, attribute, URL, script, style | T, D with hostile strings |
| gzip as Go: same types, skipped for `Range` | D |
| The photo limit is applied before the CSRF check reads the body | D |
| A panic answers 500 and the next request works | D |

### 3.11 Cryptography
Crates only (`04` D-05). Checks: published test vectors, values produced by Go, and wrong inputs that must fail (FX-crypto). Timing is measured for sign-in, not guaranteed.

### 3.12 Jobs
`decide(state, now)` for OFF sync, reconciler, update check, reminders, backups and demo purge: V and P. The OFF high-water mark moves only after a file is fully applied and is never later than now; one sync at a time. An interrupted OFF swap is repaired by the next sync: D.

## 4. Not guaranteed on purpose

Closeness of a generated week to the target, quality of the reconciler's matches, the exact pixels of photos, the look of pages (compared by DOM), the correctness of SQLite's query engine, and performance (`06`).

## 5. Assumed

`04` s6. Each assumed library gets tests of ours that fail if it stops behaving as we need (FX-* in `10` section 10): SQLite, TLS, crypto, images.

## 6. Numbers: matching the oracle

### 6.1 The oracle
Go built for **amd64 at the default `GOAMD64`**. `oracle/gen` writes inputs and outputs as bit patterns, so the comparison is exact. Both release targets of the new app, amd64 and arm64, must match this one oracle.

1. `float64` and `f64` are both IEEE binary64, rounding to nearest even.
2. Go may fuse `x*y + z`. At the default amd64 level it does not; on arm64 it may, so today's Go arm64 image can already differ from amd64 in the last bit. Rust does not fuse unless told to, so the new arm64 image follows amd64. S3 runs the vectors on both.
3. Go computes constant expressions with exact arithmetic and rounds once. Copy the resulting constant, checked against its bit pattern from the oracle, not the expression.
4. Evaluate in the order written in the spec.
5. `as` conversions in Rust saturate and turn NaN into 0; Go's result out of range differs. Check the range first, so that the difference cannot be reached.
6. Input refuses NaN and infinity everywhere (DV-15). Functions stay defined for them all the same.

### 6.2 Rounding
- Go's `math.Round` rounds halves away from zero, and so does Rust's `f64::round`. Never write `floor(x + 0.5)` in its place.
- Rounded expressions keep Go's steps, for example `round(perHour/60*minutes*10)/10`.
- The API uses another rule, `int(f*100+0.5)/100`; keep it there only.
- Tolerances (1e-9, 0.05, 0.005, 0.01, 0.0005) are constants with the values of the spec.

### 6.3 Printing and reading
Call sites and rules: `specs/formats.md`.

- **Two roundings exist side by side**: `num` rounds halves away from zero; `dec`, and Go's `%.nf`, round the exact binary value with ties to even. The example table of the spec is the first test.
- Rust's fixed-precision and shortest output are expected to equal Go's; vectors decide (S3). Negative zero, the grouping of thousands and the U+2212 minus are ours to write.
- **Reading**: Rust's `parse::<f64>` does not accept everything Go's `ParseFloat` does, for example hexadecimal floats. The accepted text is the grammar of the spec minus NaN and infinity. Accepting less than Go needs a deviation.
- A comma becomes a dot where the spec says so. Browser scripts stay as they are, so the server must agree with them.
- SQLite stores the 8 bytes of a number; never use its number-to-text conversion.

### 6.4 Integers
Ids, cents, counters and times are fixed-width integers. Arithmetic on input uses checked operations and returns an error. Money is whole cents; durations are whole seconds or minutes, as in the spec.

## 7. Migrations
See 3.8. Before cutover the owner's database is copied and the migration is run on the copy, with the checks of `09` s12 and s14.

## 8. Known limits

1. **The specification is Go's behaviour**, defects included. Only the deviation register changes it. Nothing is left to decide on two old candidates, negative servings and `v1.-2.3`: neither reaches the user (`specs/plan-errata.md`).
2. Withdrawn (proof effort).
3. Withdrawn (soundness of the prover).
4. Withdrawn (float theory).
5. Concurrency is covered by tests with parallel requests and by one writer, not by a general argument.
6. Closed: the rules the audit had not read are now in `specs/`.
7. Timing and resource exhaustion are covered by `11`, not here.

## 9. Summary

| Family | Main evidence | Still open |
|---|---|---|
| Macros, units | V, P | stored part of DV-15 |
| Body, TDEE | V, P | zone model (OQ-43) |
| Planner | V, P | random sequence (OQ-34); one transaction (OQ-60) |
| Shopping | V, P, D | DV-12, DV-16 |
| Household | V, P, D | - |
| Premium | V | open on errors (OQ-19) |
| Sign-in | D, V | DV-01, DV-02, DV-08; forwarded protocol (OQ-58); passkey and SSO crates |
| Persistence | D | stored-format census on a real copy |
| Edges | V, P, fuzz | - |
| HTTP, HTML | D | router differences, escaping in `askama` |
