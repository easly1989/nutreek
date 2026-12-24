# Spec: shopping list (05 s3.4; R-14, R-15, R-16, R-17, R-26)

Oracle `3ed29a0`. `app/` = `internal/app/`, `db/` = `internal/db/`. Status words as in auth.md. All arithmetic is binary64, no rounding unless stated.

## R-14 Generation

### Opening the list, GET `/shopping-list` (`app/shopping_handlers.go:74-186`)

1. `week` (query, then form wins) -> its Monday; default the Monday of today. `weeks` 1-4, default 1; other values ignored (`:44-63`).
2. Get or create the row for (user, Monday); **`week_count` is overwritten** when it differs (`db/shopping.go:42-82`).
3. Load. If there are no rows from the meals, or the loaded `week_count` differs from the requested one, generate and load again (`:89`).

> **Defect, confirmed by a scratch test.** Step 2 has already stored the new `week_count`, so the second half of the condition in step 3 is never true. The week selector is a plain link (`internal/web/templates/pages/shopping_list.html:74`): going from 1 to 2 weeks on a list that has rows leaves the old quantities under the new heading (100 g shown where two weeks need 200 g). "Regenerate" fixes it. Opening the list without `weeks` also resets the stored count to 1.

A list with no rows is generated on every GET. Generating creates an empty `weekly_plans` row for each week covered; the new app creates none (DV-09).

### Algorithm (`db/shopping.go:92-310`)

1. List missing or not the user's -> not found.
2. For each week `w = 0 .. week_count-1`, get or create the plan and load it. Meals in order `day, (start_time IS NULL), start_time, sort_order, id`; items in order `sort_order, id` (`db/weekly_plans.go:799-803,835-839`).
3. Owner, for days 0-6, each meal, each item:
   - meal with cheats -> skipped whole; the cheat food is not added either;
   - item with `owner_skip` -> skipped;
   - ingredient -> `add(id, Grams(q, unit, ingredient))` (R-02);
   - recipe with `servings > 0` -> `scale = q / float64(servings)`; for each base row `add(id, RecipeItemGrams(row) * scale)`.
4. Household, only if there are people: for each person in order, `Needs` (R-18) over the 7 days into a per-week map, then each entry is added to the totals and to that person's share.
5. Merges (R-16): the total of a merged ingredient goes to the last one of its chain, at most 8 more hops, stopping if the chain comes back to its start; shares move too.
6. In one transaction delete all rows and shares and insert the new ones.
   - `checked` stays if the ingredient was there, was checked, and `-0.01 < new - old < 0.01` (strict).
   - `ignored` stays whatever the quantity.
   - Shares are written only when there are people.

| Consequence | Status |
|---|---|
| Recipe variations (customizations) are not used; base rows are | defect, fixed in the new app: DV-52 |
| Corrected quantities, "I have some" reductions and hand-made items merged into a row are lost at the next generation | defect, fixed in the new app: DV-51 |
| Items added by hand are untouched | rule |
| `servings <= 0` contributes nothing | rule |
| Rows are merged in Go map order, so where three or more become one the last bits can differ from run to run. People alone do not matter: one addition per ingredient, person and week | **DV-16**: the rewrite proposes one fixed order (ascending ingredient id, then source order) and the oracle comparison needs a tolerance there only |
| `sort_order` of the rows is the map order | random; never used for display |

Without people and merges the order is fixed: totals are the left-to-right sum in plan order and must match bit for bit.

### Loading and view (`db/shopping.go:341-447`, `app/shopping_view.go`)

- Rows from meals: `ORDER BY LOWER(name), id` (ASCII case folding). The page then sorts all rows again by Go `strings.ToLower(name)`, then row id, stable (`:254-271`). Items of the two kinds may share an id; the stable sort then keeps meal rows first.
- Grouping `none`, `category`, `custom`. Custom: placed rows first by position, others after, by name. Category: by category order, then name; "Other" last. Manual items are always in "Other".
- Three sections: to buy, set aside (ignored, not counted), in the cart (checked).
- Progress `done * 100 / total`, integer division.
- **Pieces shown** (`:385-390`): `int(ceil(total / unit_weight - 0.05))`, 0 when there is no unit weight.
- **Editor** (`:354-368`): opens in pieces if `n = round(total / w) >= 1` and `|total - n*w| < 0.05`.
- **Shares** (`:189-228`): hidden when their sum differs from the row by more than 0.01.
- A manual item is flagged as a duplicate when its text equals a meal row's name, ignoring case and outer spaces (`app/shopping_handlers.go:102-114`).

## R-15 Check before shopping (`db/shopping_precheck.go`)

Up to 500 rows (`app/shopping_precheck.go:10`), all applied or none. A repeated key counts once; a key no longer in the list is skipped.

| Answer | Row from meals | Manual row |
|---|---|---|
| `have` | ignored | ignored |
| `need` | not ignored | not ignored |
| `some`, amount `h` | `left = total - h` (pieces: `h * unit_weight`); `left > 0.05` -> quantity becomes `left`, not ignored; else ignored, quantity kept | same unit required; `left > 0.005` -> quantity and text become `left`; else ignored |

Invalid -> nothing saved, back to the check with a flash: unknown key or answer, `h <= 0`, `h > 1000000` (the form itself stops at 100000), wrong unit, pieces without a unit weight.

## Ownership (R-15, R-16, R-17)

| Target missing or of another user | Answer |
|---|---|
| Item: tick, set aside, correct, edit, delete | 404, text `shopping.item_not_found` (`app/shopping_handlers.go:457,518,542,561,604,668`) |
| List: check before shopping, merge, dismiss, order, add, copy | 404 page (`app/shopping_handlers.go:220-221,244-245,342-343,397-398`, `app/shopping_manual.go:144-145`, `app/shopping_precheck.go`) |
| Undo | flash `shopping.flash.undo_invalid`: the session holds no merge of that list (`app/shopping_handlers.go:312-316`); the 404 page only if the list went after the merge |
| Id not a number | 404 page |
| Id to copy that is not the user's, or is in the same list | skipped (`db/shopping_manual.go:164-167`) |

Except in the check before shopping, input is checked first: a bad number, text or row key on a foreign target gets the input's own answer, not 404.

## R-16 Merge, dismiss, undo (`db/shopping_merge.go`, `db/shopping_undo.go`)

Row keys: `i<ingredient id>`, `u<item id>`, canonical decimal only (`i05` is refused, `:22-32`). A pair key is the two keys in byte order.

| Keep / drop | Condition | Effect |
|---|---|---|
| i / i | same base unit | plan changed (below), merge remembered, list generated again |
| i / u | item has a quantity; same unit, or pieces and the ingredient has a unit weight | `total += Grams(q, unit, ingredient)`; item deleted |
| u / u | both have a quantity, same unit | `round((a+b)*1000)/1000`; dropped item deleted |
| u / i | | refused |

**i / i** in one transaction (`:195-277`): remember drop -> keep; anything merged into drop now points at keep; every plan row of the user with drop, in the weeks covered and in meals without cheats, moves to keep. Recipes are not changed; the remembered merge covers them. A row in pieces:

| Weight of drop, keep | New quantity |
|---|---|
| both > 0 | `q * wd / wk` pieces, evaluated left to right |
| only drop > 0 | `q * wd` in keep's unit |
| drop unknown, keep unknown | same number, keep's unit |
| drop unknown, keep > 0 | unchanged, still pieces |

The generation runs **after** the commit: if it fails, the plan has already changed.
Merging A into B and then B into A leaves a self-merge that is ignored on load (`:293`).

**Undo** (`app/shopping_handlers.go:253-328`): kept in the session for the last merge only, valid while `age <= 3 min`; the toast shows once, the undo itself works for the whole time. It puts back only plan rows that still hold keep's ingredient, restores the merge records and generates again; for manual merges it restores the old numbers (absolute values, so a later change of that row is lost; the new app: DV-50) and inserts the item again with a new id. The household's hand-set quantities are not touched by merge or undo (the new app: DV-49).

**Required of the undo handler of the new app** (to be built with the page): it takes the undo token out of the session in the same write transaction that runs `shopping_plan::undo_merge`, for every kind of merge, so that of two sends only the first finds it. The store refuses a second undo of two ingredients; of an item added by hand it cannot tell one from the first, and would add the item again and take its quantity off again. Go removes the token after the undo, outside its transaction.

**Similar rows** (`app/shopping_similar.go`), offered only among rows to buy, not beyond 400 rows, each row in one notice at most:

1. Tokens: lowercase; text in brackets removed; `àáâä`, `èéêë`, `ìíîï`, `òóôö`, `ùúûü` mapped to the plain vowel; anything other than `a-z` splits; one-letter words and the stopword list (`:11-16`) removed.
2. Similar when all words of the shorter name are in the longer and it has at least 2 words, or both have exactly one word; or at least 2 shared words and `shared / union >= 0.67`.
3. The pair must be addable and not dismissed. Between two ingredients the one used in more plan rows is proposed; equal -> the first.

## R-17 Manual items and corrections

| Input | Rule |
|---|---|
| Quantity | comma or dot; empty = none; `0 < q <= 100000`, finite (`app/shopping_handlers.go:426-436`) |
| Unit | `pz` and `ml` kept, anything else = `g` |
| Text | trimmed, 1-200 characters |

- **Add** (`db/shopping.go:819-862`): with a quantity, the first meal row with the same name (`EqualFold`) takes it if the unit is its base unit, or pieces with a known weight: `total += Grams(...)`, no manual item. Otherwise a manual item, text `<shortest decimal> <unit>`, always with a dot.
- **Repeat protection** (`app/shopping_seen.go`): optional client id <= 64 bytes, per user, 24 h, 5000 entries, in memory; when full of recent ids it is emptied. A repeat answers as a success. A failure releases the id.
- **Correct a meal row** (`:732-769`): pieces need a unit weight (`q * weight`), result <= 1000000.
- **Edit a manual item** (`:775-812`): description plus number and unit, or free text for old items.
- **Tick, set aside**: with `checked` / `ignored` = `0` or `1` the state is set; absent, it flips; anything else 400.
- **Order**: at most 2000 keys; unknown and repeated keys dropped; placed rows not named follow in their old order.
- **Suggestions**: from 2 characters, at most 6; the start of the text or of a word; most used, then latest, then text.
- **Copy**: from the user's other lists, at most 100 ids, ascending id; a text already there is skipped; each goes through Add, one by one, not atomic.

**Answers** (add, correct, edit, tick, set aside, delete):

| Request | Success (`app/shopping_handlers.go:637-643`) | Refused with a flash (`:410-422`) |
|---|---|---|
| `X-Shop-Queue` | 204 | 400, body = the message key |
| htmx | **303** to the list; htmx follows it and swaps `#shop-list` | flash, 204 with `HX-Redirect`: the whole page loads |
| plain | 303 | flash, 303 |

## R-26 Price estimate (`internal/stores/estimate.go`, `app/shopping_view.go:83-140`)

See integrations.md for `Estimate`. The list total adds the cents of the rows that count (not set aside, checked ones included) in the first currency met; rows in another currency are left out of the total but still count among the rows. A row is priced only if its ingredient is linked to a store product with a price; an unavailable product still counts.

## Open points

1. Decided: DV-19 (week selector defect: fixed).
2. Decided 2026-12-24: the variations count (DV-52); a meal with cheats adds nothing (DV-12).
