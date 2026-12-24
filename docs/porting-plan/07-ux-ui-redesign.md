# 07 - UX/UI redesign: information architecture, flows, PWA, accessibility

Status: direction A "Calma" was chosen by the owner on 2026-12-20 (OQ-10; `mockups/direction-a.html`, plus `mockups/direction-a-household.html` being added; B and C kept for reference). The redesign ships **after** cutover (OQ-09, decided 2026-12-20): first a parity UI that reproduces the current DOM and flows, then this redesign as a later skin/phase (roadmap P20), so everything below describes the post-cutover target, and at cutover the Go routes and DOM are kept unchanged. Companions: [02-feature-inventory.md](02-feature-inventory.md) (F-001..F-050, the scope), [08-design-system.md](08-design-system.md) (tokens and components), [mockups/](mockups/README.md) (three visual directions for the same screens).

Basis: templates and CSS of the current Go/HTMX app (`internal/web/templates`, `web/tailwind`), the screenshot file names in `docs/screenshots` (not viewed), and the inventory. "Now" below describes the current flow as far as the templates and inventory show it; where only the inventory was available it is stated from F-xxx, not from the UI.

## 1. Goals and constraints

- **All 50 features stay reachable** (section 5 covers each F-id; infra features without UI are in 5.19).
- Mobile first, **one-hand use**: primary actions in the bottom 40% of the screen, no action that needs a corner far from the thumb, targets >= 44x44 CSS px (WCAG 2.2 AA minimum is 24 px; we use 44).
- Daily operations in at most 2-3 taps: log food, scan barcode, weight, water, tick shopping item, move to next day.
- Italian is the primary locale; English second. Strings are catalog keys, never concatenated; layouts tolerate +35% text length.
- Light + dark, `prefers-color-scheme` default, manual override kept (F-017).
- WCAG 2.2 AA, installable PWA, offline capability of today kept (shopping list + week plan queues, F-027/F-020) and extended only where safe (section 7).
- Legacy Italian URLs (`/piano-nutrizionale`, `/allenamento`, `/shopping-list`, `/profile/peso`, ...) remain as redirects to the new routes (contract noted in F-016/F-025). New routes below are indicative; the final route table is fixed in P20, after cutover (until then `contract/routes.tsv`).

## 2. Observations on the current UI (what the redesign fixes)

| # | Current | Problem | Redesign answer |
|---|---|---|---|
| 1 | Home `/` is the weekly planner with day tabs; there is no single "today" screen with remaining calories | Daily use needs scroll + tab hopping; macro totals are per day card | New **Oggi** screen: remaining kcal and macros first, then meals of the day |
| 2 | 4 sections (Settimana, Spesa, Libreria, Progressi) + `/tu` hub reached via an avatar | Weight, water, workout, barcode live 2-3 levels deep (`/profile/peso`, `/allenamento`, picker tab) | Global **Add** sheet gives one-tap entry to food, scan, weight, water, workout |
| 3 | Add food = dialog with tabs, double debounce, barcode in a picker tab | Many steps, small tap areas, quantity typed on a numeric keypad | One **bottom sheet**: search first, scan button inside the search field, quantity stepper with presets |
| 4 | `modal-host` / `modal-host-2` stacked dialogs | Dialog-on-dialog, focus handling by hand | Max one overlay level; secondary steps push inside the sheet |
| 5 | Inline scripts, CSP `unsafe-inline` (F-001, F-014) | Security + a11y gaps | Declarative components, no inline script/style; a strict CSP becomes possible after cutover (until then Go's CSP stays, `10` DV-03) |
| 6 | Shopping list HTML about 300 KB (F-015/F-027) | Slow on phones | Sections collapsed by default, virtualised/lazy rendering, delta updates |
| 7 | Offline only through localStorage queues; no offline page | Unclear sync state, 403 on stale CSRF token on replay (http-ui 2.7) | Visible sync chip, IndexedDB outbox with idempotency key, no CSRF-token replay (section 7) |
| 8 | Settings are one long page + `/tu` hub | Hard to find, destructive action next to routine ones | Settings split in grouped lists, destructive zone last and confirmed by password |

## 3. Information architecture

### 3.1 Map

```
Oggi (Today)            /                      home for signed-in users
Piano (Plan)            /piano                 week plan, templates, generation, nutrition plan
Spesa (Shopping)        /spesa                 shopping list
Libreria (Library)      /libreria              Ricette | Ingredienti | Modelli | Piano nutrizionale
Progressi (Progress)    /progressi             Statistiche | Peso | TDEE | Allenamenti | Acqua
[+] Aggiungi            global sheet           Cibo, Scansiona, Peso, Acqua, Allenamento, Promemoria, Voce spesa, Pasto
Cerca (global search)   top bar / Ctrl+K       foods, recipes, pages, settings, actions
Tu (account)            /tu                    Profilo, Famiglia, Notifiche, Negozi, Sicurezza, Dati, Aspetto, Lingua, Piano/upgrade
Coach                   /coach                 only role = coach
Admin                   /admin                 only owner (404 otherwise)
Public                  /, /accedi, /registrati, /demo     signed-out
```

Signed-out visitors get the landing page at `/` (F-004); signed-in users get Oggi at the same URL (as today).

### 3.2 Navigation by breakpoint

| Breakpoint | Pattern | Contents |
|---|---|---|
| Mobile (< 768) | **Bottom navigation** (5 slots) + top bar | Tabs: Oggi, Piano, **[+]**, Spesa, Libreria. The centre/primary slot is the Add action (a button, not a page). Top bar: title/date (left), search icon, avatar (opens Tu). Progressi is reached from the Oggi weight/trend card and from Tu; it is a weekly, not daily, destination. |
| Tablet (768-1023) | **Navigation rail** (icons + labels, 72 px) | Oggi, Piano, Spesa, Libreria, Progressi; Add as a filled button on top of the rail; search field in top bar |
| Desktop (>= 1024) | **Sidebar** 240 px, collapsible to rail | Sections as in 3.1 with expandable Libreria and Progressi children; persistent search field (Ctrl+K); Add button above the list; Tu at the bottom with avatar; collapse state kept in a cookie and applied server side (no flash) |
| Wide (>= 1280) | Sidebar + content + optional **context panel** | Oggi: right panel with quick add search always open; Piano: day detail panel |

Rules: nav items are links (`<a>`) with `aria-current="page"`; max 5 bottom slots; labels always visible; badge (dot or count) allowed on Spesa (items left) and Tu (update/premium notices) with a text alternative.

#### 3.2.1 Contextual center action (owner decision)

The center slot of the bottom nav (phone) and the primary button of the sidebar/top bar (desktop) is not a global [+]. It appears only where adding something makes sense; elsewhere it becomes a contextual action for that page, or disappears (the nav then shows 4 tabs evenly). Progressi is not a tab: it is reached from Oggi and Tu. Icon + short label on desktop, icon + `aria-label` on phone. Sheets and dialogs keep the action of the underlying page.

| Page | Center / primary action |
|---|---|
| Oggi, Settimana (presets the selected day), household day view | + Aggiungi cibo (opens the add flow) |
| Ingredient detail, recipe detail | Aggiungi al diario (add flow with the item preselected) |
| Ingredient list | + Nuovo ingrediente |
| Recipe library | + Nuova ricetta |
| Barcode scanner, recipe editor, ingredient editor, import from URL | none (the scanner is the action; forms have their own Salva) |
| Own nutrition plan | Genera settimana (sparkle icon) |
| Coach plan (read-only) | Duplica come mio piano |
| Plan generation wizard | none |
| Templates list | + Nuovo modello |
| Spesa | + Aggiungi alla lista (free item) |
| Stores and prices | + Nuovo negozio |
| Progressi: Statistiche, Peso, its empty and error states | Registra peso (scale icon) |
| Allenamenti | + Allenamento |
| Acqua | + Bicchiere (250 ml) |
| Profile/goals, onboarding, premium pages, locked-feature sheet | none |
| Product tour (runs over Oggi) | + Aggiungi cibo |
| Coach: client list (and its empty state) | + Aggiungi cliente (F-046 coach mode manages `coach_clients`) |
| Coach: client detail | Assegna piano |
| Tu hub, appearance, meals and times, profile, data export/import, security, 2FA, delete account, help | none |
| Notifiche | + Nuovo promemoria |
| API tokens / Passkeys | + Nuovo token / + Aggiungi passkey |
| Famiglia | + Aggiungi persona (disabled at 6 of 6) |
| Admin pages | none (signup is open; admins do not create or invite users today) |
| Auth pages, landing, error pages | no app nav at all; the demo banner sits on normal app pages, which keep their own action |

### 3.3 Global search and command palette

- Entry: search icon (top bar), `/` or `Ctrl/Cmd+K`, pull-down on Oggi is not used (conflicts with browser refresh).
- One input; results grouped: **Azioni** (Aggiungi cibo, Scansiona, Registra peso, ...), **Alimenti** (own + shared + OFF), **Ricette**, **Pagine e impostazioni**. Prefix filters: `r:` ricette, `i:` ingredienti, `>` azioni.
- Selecting a food opens the add sheet pre-filled for the current meal; selecting a page navigates.
- Backed by the existing search limits (60/min/IP, F-021/F-031); local results (recent, own) show instantly, OFF results stream after 300 ms idle (replaces the double debounce).
- `role="combobox"` + `listbox`, `aria-activedescendant`, results count announced in a polite live region.

### 3.4 Quick-add (the Add sheet)

Bottom sheet on phone, two-column dialog on desktop (drawn in `mockups/a-add-flow.html`). **The single global [+] is the only entry point for adding food**: docked in the bottom nav on phone, primary "Aggiungi" button (key `N`) on desktop. Meal cards no longer carry "+ Aggiungi" or "Registra uno sgarro" buttons (see 5.1).

```
Step 1   [ Cerca cibo o ricetta...        ][scan]
         [ Ingredienti | Ricette | Recenti ]      results list (kcal / 100 g)
Step 2   Giorno   [Ieri] [Oggi*] [Domani] [Altro...]
         Pasto    [Colazione] [Spuntino mattina] [Pranzo*] [Spuntino pomeriggio] [Cena]   (* preselected)
         Quantita  [ - ]  90 g  [ + ]   presets            per person (only if household > 1):
         Luca (base) 90 g | Sara: [Fattore x0,71 -> 64 g] [Personalizzata] [Non lo mangia]
         Sgarro  [switch]  "Mangiato al posto del piano: nei totali conta solo lo sgarro e il pasto non entra nella spesa."
Step 3   [ Aggiungi a Pranzo ]  -> sheet closes, toast "Pasta integrale aggiunta a Pranzo" + Annulla
```

- Default day is today; default meal is the slot nearest to the current time (or the meal the user came from), shown as a chip group the user can change before confirming. The confirm label repeats the meal ("Aggiungi a Pranzo").
- Per-person quantities follow the household rules of 5.8 (base, factor, custom, "non lo mangia") and are hidden for single-person accounts.
- **Sgarro** switch: a cheat is what was eaten **instead of** the planned meal, exactly as in the current app (`macros.ForMealEffective`, `internal/db/shopping.go`). As soon as a meal has one cheat, **all its planned items stop counting**: the day totals use only the cheats, and the **whole meal** is skipped when the shopping list is generated. The planned items stay visible, struck through. With the switch on, the per-person block is hidden: a cheat has one quantity and the other people get it scaled by their factor. Same server actions as today (add item to meal, record cheat item); only the entry UI changes.
- **Nothing is lost**: the meal's own "..." menu (first two entries "Aggiungi a Pranzo", "Aggiungi uno sgarro a Pranzo"; the full menu is in 5.1) or a long press on the meal card opens the same sheet with the meal preset (and the Sgarro switch on for the second entry).
- With an empty search field, "Recenti" lists the last foods with their last quantity; one tap adds with that quantity to the preselected meal and shows a toast with Undo (5 s). "Aggiungi e continua" keeps the sheet open for the next item.
- Other quick actions (Scansiona, Peso, Acqua +250, Allenamento, Promemoria, Voce spesa, Pasto) stay in the global [+] menu of 3.1 as a row above the search results.

### 3.5 Tu (account hub) and settings structure

`/tu` is a grouped list (replaces the `/tu` + `/settings` split): **Profilo e obiettivi** (profile, body indices, targets, meal times), **Famiglia** (household), **Notifiche**, **Negozi e prezzi**, **Sicurezza** (password, 2FA, passkeys, SSO), **Dati** (export, import, API tokens), **Aspetto e lingua**, **Piano e funzioni** (premium), **Aiuto** (tour, update how-to), **Esci**, and last **Zona pericolosa** (delete account). Each group is a page reachable by URL; a search field filters settings.

## 4. Cross-cutting UX rules

- **Optimistic UI + undo** for all single-tap operations (tick, add, delete, move); confirmation dialogs only for irreversible/bulk operations (delete account, bulk delete recipes, reset week, regenerate list).
- **Loading**: skeletons that match the final layout for lists (> 300 ms), inline spinners on buttons, top progress bar for navigation. Never block the screen. `aria-busy` on the region, status announced politely.
- **Empty states**: illustration-free, one sentence + one primary action + optional secondary link (examples per feature below).
- **Errors**: inline next to the field (text + icon + `aria-describedby`), form-level summary at top with links to fields, page-level error card with Retry; network error becomes the **offline chip**, not a modal. 429 becomes a toast "Troppi tentativi, riprova tra N s" with countdown. 403 feature gate becomes the upgrade card.
- **Sync chip** (top bar, only when relevant): "Offline - 3 modifiche in attesa" / "Sincronizzazione..." / "Aggiornato". Text, not color-only.
- **Numbers**: tabular figures, Italian formatting (`1.234,5`), units always visible (g, kcal, ml, kg). Grams entered with a stepper (step 5 / 10, long-press repeats, direct typing allowed, `inputmode="decimal"`).
- **Gestures are shortcuts, never the only way**: swipe between days, swipe on a shopping row (right = "Ignora" / "Ripristina", left = delete, only for items added by hand; as today) and drag-reorder (SortableJS today) each have a button/menu equivalent (WCAG 2.5.1, 2.5.7 dragging alternative: "Sposta su/giu" and "Sposta in..." menu).
- **Confirm dialog** replaces `hx-confirm`; destructive button uses danger color and verb ("Elimina ricetta"), never "OK".
- **Premium-gated** features appear normally with a small "Premium" badge; tapping without access opens the upgrade card (F-045), never a dead end.
- **Demo mode** (F-048): band at top with role switch; capped actions explain the cap inline.

## 5. Feature by feature

Format per feature: **Now** (current flow), **New** (new flow), **Mobile**, **States** (empty / loading / error). Priority tags come from 02.

### 5.1 Dashboard and day view (F-020, F-023, F-022, F-026, F-001)

**F-020 Weekly planner dashboard -> split into Oggi (day) and Piano (week)**
- Now: `/` shows the week with day tabs (`/days/{date}`, OOB pill swap, push-url), meals and items per day, macro bars, household columns, add menu (meal / reminder / workout), swipe between days, week actions (template, copy previous, reset, generate).
- New (Oggi, `/`):
  1. Header: date with prev/next day arrows and "Oggi" reset; sync chip.
  2. **Summary card**: kcal remaining as the big number (goal minus eaten, plus burned kcal when "workouts in goal" is on, F-026), ring with eaten/goal, three macro bars (P/C/F) with grams eaten/target, adherence badge (F-022).
  3. **Meals of the day**: one card per meal (name, time, kcal); items as rows (name, quantity, kcal); planned-not-eaten vs eaten shown with a check state. Meal cards have **no "+ Aggiungi" or "Registra uno sgarro" buttons**: adding goes through the single global [+] (3.4); the card header has only a "..." menu (min 44 px) with "Aggiungi a <pasto>" and "Aggiungi uno sgarro a <pasto>", which open the Add sheet with that meal preset (long press on the card does the same), followed by every other action the meal has today: **"Cambia l'ora"** (start and optional end; changing it reorders the meals of the day), **who eats** (one entry per person of the household, "Sara salta questo pasto" / "Sara mangia questo pasto"), **"Annulla sgarro"** (only when the meal has cheats, with confirmation) and **"Elimina pasto"** (with confirmation, last, in the danger color). Same server actions as today (`/meals/{mealID}/time`, `/meals/{mealID}/people/{personID}/skip`, `/meals/{mealID}/cheat/clear`, delete). Meals and items keep their drag-and-drop reorder, with "Sposta su / giù" and "Sposta in..." as the alternative.
  4. **Quick tiles**: Acqua (progress + `+250 ml`, undo), Peso (last value, "Registra"), Allenamento (minutes, kcal burned), Streak.
  5. **Cheat state** (drawn in `mockups/a-add-flow.html`, frame 3b): the meal gets the chip "Sgarro" (icon and text, not only color); the planned rows stay in place, struck through and muted, with only move and delete left; below them a block "Mangiato al posto del piano" lists the cheats with their kcal, each with delete, and the button "Annulla sgarro". The kcal of the meal and the day totals count only the cheats.
  6. **Reminders of the week** (stored as rows of `meals` with `is_reminder`): a dashed card with bell, time, name and note, in time order between the meals; no food, no kcal, no effect on adherence, totals or shopping; its time and note can be edited, and it can be deleted.
- New (Piano, `/piano?settimana=2026-12-21`): week header (range, prev/next, "Questa settimana"), **day strip** (7 chips with kcal dot and today marker), selected-day detail below; desktop shows the 7 days as a grid. Week menu (...): Applica modello, Copia settimana precedente, Genera dal piano nutrizionale [premium], Azzera settimana, Esporta/Importa settimana.
- Mobile: swipe left/right changes day (plus arrows and day-strip tap); summary card collapses to a sticky compact bar (kcal left + 3 macro numbers) when scrolled; Add is the only [+], docked in the bottom nav (no per-meal add buttons); item row actions in a trailing "..." menu (min 44 px) opening an action sheet (Modifica quantita, Sostituisci, Sposta, Personalizza, Persone, Elimina).
- States: empty day -> "Nessun pasto per oggi" + buttons "Aggiungi pasto" / "Copia da ieri" / "Applica modello"; loading -> summary skeleton + 3 meal skeletons; error -> inline retry card, last cached day shown read-only with "Dati non aggiornati" if available. 409 on reorder -> toast "Il pasto e cambiato altrove, ricarico" and refresh.

**F-023 Move item, customize, cheat meals, household split**
- Now: per-item dialogs `/meal-items/{id}/move|customize|people`, `/meals/{id}/cheat/*`, skip person per meal.
- New: item action sheet. *Sposta*: choose day (7-day strip) then meal; one confirm. *Personalizza* (recipe items): list of recipe ingredients with steppers, "Ripristina ricetta". *Sgarro*: from the meal "..." menu -> same food search sheet with the "Sgarro" switch on; the meal shows the cheat state of 5.1 until "Annulla sgarro". *Persone*: list of household members with stepper each (0 = non mangia) and a "Salta pasto" switch per person.
- Mobile: all as bottom sheets with one level; steppers 44 px.
- States: no household members -> "Persone" hidden; quantity 0 shows "Non mangia"; error on save keeps sheet open with inline message.

**F-022 Adherence, streaks, replacement ranking**
- Now: score on dashboard/stats; replacement list inside replace dialog.
- New: adherence as a small badge on the day summary ("Aderenza 92%" with text, not color only) and as a weekly line in Progressi; streak chip on Oggi. "Sostituisci" opens a sheet listing ranked alternatives with delta kcal/P/C/F against the current item and one-tap swap.
- States: no plan yet -> badge hidden (not 0%) with hint "Pianifica la settimana"; no alternatives -> "Nessun sostituto simile, cerca manualmente" + search field.

**F-026 Workouts, water, daily goal**
- Now: `/allenamento*` dialog (activity list + minutes + time, recents, "come ieri", new activity), water widget on day card (`POST /water`, delete last), settings for water target and workouts-in-goal.
- New: Add sheet > Allenamento: recents as chips (one tap logs same minutes), search of activities, minutes stepper (5 min), live kcal estimate (uses body weight, 70 kg fallback is shown in the hint), "Come ieri" button. Water: tile with `+250`, `+500` and custom stepper; "Annulla" for last entry via toast and tile menu. Water target and workouts-in-goal live under Tu > Profilo e obiettivi.
- Mobile: water `+250` reachable from the Oggi tile and from the home-screen shortcut.
- States: no workouts -> "Nessun allenamento oggi" + "Registra"; unknown weight -> inline note linking to weight entry; error -> keep input and show retry.

**F-001 App shell and navigation**
- Now: collapsible sidebar, bottom tab bar, flash/error/offline toasts, `modal-host` x2, update banner, demo band.
- New: section 3 navigation; one **toast region** (`role="status"`, bottom above nav, stacked, 5 s, pause on hover/focus, Undo action), one **dialog/sheet host**, banner slots for update (owner), demo and the new-version notice of a page left open across an update (every user, today `updates.js`); skip link "Vai al contenuto"; landmarks `header`, `nav`, `main`, `aside`.
- Mobile: safe-area insets respected; nav hides on scroll down only if the user setting "nav a scomparsa" is on (default off, avoids hidden primary controls).
- Kept from today: larger preview of a product image on hover (`zoom.js`, mouse only), long names that scroll slowly in their box and are cut with an ellipsis under reduced motion (`marquee.js`), forms that empty themselves and take the focus back after a success so several entries can be typed in a row (`reset.js`).
- States: route error pages 404/500 reuse the same card layout with "Torna a Oggi" and "Cerca".

### 5.2 Food and ingredient search, barcode scanner, OpenFoodFacts (F-021, F-031, F-032, F-019)

**F-021 Item picker and replace dialogs**
- Now: dialog with tabs (ingredients/recipes), live search with double debounce, barcode button, store prices, quantity form, replace dialog.
- New (Add sheet, section 3.4): search field with scan icon; segmented filter **Tutti | Miei | Ricette | Open Food Facts**; result rows: name, brand, per-100 g kcal, source icon + text ("OFF", "Mio", "Condiviso"); tap -> quantity step: unit toggle **g / ml / pz** (pz only if unit weight set, F-019), stepper, presets (50/100/150/200, plus "1 porzione" for recipes), live kcal + P/C/F, meal and day selectors, primary button "Aggiungi a Pranzo". "Aggiungi e continua" keeps the sheet open for the next item.
- Mobile: sheet 90% height, search field pinned top, primary button pinned bottom within thumb zone, keyboard-aware (visual viewport); results list scrolls.
- States: before typing -> Recenti + Preferiti; no results -> "Nessun risultato per 'xyz'" with buttons "Crea alimento" (quick create, prefilled name) and "Cerca su Open Food Facts" (if not already included); loading -> 4 row skeletons; error (429/offline) -> inline notice, local recents still usable; offline -> only recents/own cached foods, OFF disabled with explanation.

**F-031 Ingredients catalog, categories, OFF import**
- Now: `/ingredients*` list with filters, create/edit, categories (per user), allergens, barcode, quick-create dialogs `/quick/ingredient`.
- New: Libreria > Ingredienti: search, filter chips (Miei, Condivisi, categoria, allergene), sort; rows show kcal/100 g and macros; tap -> detail page (values per 100 g, unit weight, allergens as chips with text, barcode, "usato in N ricette"). Edit form in sections (Nome e marca, Valori per 100 g, Pezzo, Categoria, Allergeni, Codice a barre) with live validation (negative values warn, ALL-CAPS normalisation preview). Detail "..." menu: **Sposta gli usi** (today `/ingredients/{id}/move`): choose another ingredient with the same unit; the uses in the own meals, cheats, recipes, nutrition plan and customizations move to it, and the result says how many moved and how many stayed (rows in pieces when the piece weights differ). Categories managed in a side list ("Gestisci categorie") with reorder buttons. Quick-create is the same form reduced to name + kcal + P/C/F, opened from the Add sheet.
- Mobile: single-column form, sticky save bar, numeric inputs with `inputmode="decimal"`.
- States: empty library -> "Aggiungi il primo alimento o importa da Open Food Facts"; save error inline; duplicate name hint ("Esiste gia, usalo") with link.

**F-032 OpenFoodFacts product database**
- Now: local OFF subset used by search/barcode; admin sync card; off-aligned flag.
- New: OFF results are labelled and can be **imported** with one tap ("Salva nei miei alimenti") or used directly; product detail shows source, last sync date and image (hot-linked, with `alt`), a "Segnala dato sbagliato" link to OFF. Admin sync status lives in Admin (5.18).
- States: OFF not synced yet -> notice "Database prodotti in preparazione" in the filter; lookup timeout (10 s) -> "Prodotto non raggiungibile, riprova o inseriscilo a mano".

**F-019 Piece (unit weight)**
- New: pz appears as a unit only when the ingredient has a unit weight; row shows "2 pz (= 100 g)"; if the unit weight is removed while in use the editor warns with the count of affected items before saving.

**Barcode scanner (inside F-021/F-031)**
- Now: `scanner` dialog (video, manual code field, native BarcodeDetector or ZXing WASM ponyfill), needs HTTPS/localhost.
- New: full-screen camera view launched from the scan icon in the search field, from [+] > Scansiona, from `b`, and from a PWA home-screen shortcut. Steps: camera opens, viewfinder with torch toggle, detection vibrates (if supported) and resolves the code -> product card (name, kcal/100 g) as a bottom sheet over the camera -> quantity step -> "Aggiungi". Manual code entry is a visible field under the viewfinder (not hidden), accepts paste, validates EAN-8/13/UPC checksum.
- Mobile: scanning area in the upper half; buttons (torch, manual, close) in the lower half; works in portrait and landscape.
- States: permission denied -> explanation + manual entry; no camera -> manual entry only; not found locally -> live OFF lookup; still not found -> "Prodotto sconosciuto: crealo" with the barcode prefilled; loading -> "Cerco il prodotto..." with `aria-live`; offline -> code saved to a small "da risolvere" list (outbox, section 7) and the user can enter the product manually.

### 5.3 Recipes (F-028, F-029, F-030)

**F-028 Recipes library**
- Now: list with live search, create/edit with item quantity editor, duplicate, bulk delete, per-serving nutrition, public sharing.
- New: Libreria > Ricette: search, filter chips (Tutte, Mie, Pubbliche, Bozze), card/list toggle with photo thumbnail, kcal per porzione and P/C/F. Detail: photo, servings stepper (rescales view only), ingredient list with quantities, nutrition per serving and total, actions: **Aggiungi al piano** (opens day+meal picker), Duplica, Modifica, Condividi (toggle public), Elimina. Edit: name, servings, description, ingredients (search + stepper rows, reorder buttons), live nutrition panel at the top (sticky on desktop right column, collapsible on phone). Bulk mode: long-press/checkbox "Seleziona" -> Elimina N.
- States: empty -> "Crea la tua prima ricetta" + "Importa da URL"; delete shows impact ("Usata in 4 pasti del piano") and requires confirmation (DEF-05); 403 on someone else's recipe -> read-only view with "Duplica nella mia libreria"; servings <= 0 -> inline error.

**F-029 Recipe import from URL**
- Now: POST `/recipes/import`, prefills form.
- New: "Importa da URL" in the recipes "+" menu; paste field (with clipboard paste button), progress text, result opens the edit form prefilled with a banner "Controlla gli ingredienti: non sono ancora collegati al catalogo" and, per line, a "Collega" button that opens catalog search.
- States: fetch error/timeout -> inline error with reason class (non raggiungibile, nessuna ricetta trovata, troppo grande); demo -> disabled with explanation.

**F-030 Recipe photos**
- New: photo slot on the recipe form (camera or gallery), client-side resize before upload, crop preview, required alt text field defaulting to the recipe name; remove button. States: unsupported format/too big -> inline message with limits; upload progress bar.

### 5.4 Nutrition plan and plan generation (F-024, F-025)

**F-025 Nutritionist plan editor**
- Now: `/piano-nutrizionale` with meal types, variations, foods; live picker.
- New: Libreria > Piano nutrizionale. Structure shown as accordion: **Tipo di pasto** (Colazione, ...) > **Varianti** > **Alimenti** with quantities. Each food added via the same Add-sheet search (mode "piano"). Summary line per variation (kcal, P/C/F) and per plan (average day). Reorder with buttons + drag. One active plan; coach-assigned plan is shown read-only with a badge (F-046).
- Mobile: accordion sections, add buttons at the end of each section within thumb reach.
- States: empty -> wizard card "Inserisci i pasti del tuo piano" with a template of 4 meal types; recipe used in plan cannot be deleted -> message names the plan items (DEF-03).

**F-024 Weekly templates and generation**
- Now: `/templates*`, buttons apply template / copy previous / reset / generate (premium auto_plan).
- New: in Piano week menu: **Applica modello** (list with kcal per day preview), **Copia settimana precedente**, **Azzera settimana** (confirm with count of items lost), **Genera dal piano nutrizionale** [premium]. Generation is a sheet: pre-checks shown as a checklist (obiettivo kcal impostato, varianti presenti, settimana vuota) each with a fix link; button "Genera"; result is a preview week with "Rigenera" and "Conferma". Templates managed in Libreria > Modelli (list, edit slots by day and meal, rename, delete with warning if applied before, DEF-04).
- States: pre-check failing -> button disabled with the failed condition named; generation in progress -> progress text; error -> retry, nothing is saved; premium locked -> upgrade card.

### 5.5 Macros, TDEE, profile and onboarding (F-018, F-033, F-035)

**F-018 Macro computation**
- New: every kcal/macro number comes from one component set (ring, bars, chips) with consistent order **P - C - F** and color + letter + number (never color only). Rounding at display only: kcal integer, macros 1 decimal when < 10 g else integer (rule to confirm with domain owner).

**F-033 Onboarding, profile, body indices**
- Now: 5-step wizard computing TDEE/macros, profile page, product tour (Shepherd).
- New onboarding (5 short steps, one question group per screen, progress "Passo 2 di 5", Back always available, answers kept if the app closes): 1 Obiettivo (perdere / mantenere / aumentare), 2 Dati (sesso, eta, altezza, peso), 3 Attivita (4 levels with descriptions), 4 Risultato (BMR, TDEE, kcal target, macro split with editable steppers and "Perche questi numeri?" disclosure), 5 Preferenze (pasti, allergeni, lingua, tema). Skippable at any step ("Completa dopo"); result screen leads to Oggi with the product tour offered, not forced.
- Profile (Tu > Profilo e obiettivi): sections Dati personali, Indici (BMI, BMR, TDEE shown as read-only cards with explanation), Obiettivi (kcal, P/C/F with split slider + numeric inputs that stay in sync and always add up to the kcal target with a visible remainder), Acqua, Allenamenti nel budget (switch).
- Tour: 5 coach marks, keyboard accessible, restartable from Tu > Aiuto; uses dialog semantics, not tooltips that vanish.
- States: invalid input inline (height 100-250 cm etc.); partial profile -> Oggi shows a "Completa il profilo" card; the two TDEE multiplier tables (DEF-18) are surfaced as one choice, "Fattore attivita".

**F-035 Statistics and adaptive TDEE**
- Now: `/stats` charts (weekly averages kcal/macros, workouts, cheats, water, adherence, weight, TDEE series), adaptive TDEE suggestion with accept button [premium].
- New: Progressi > Statistiche: range segmented control (4 / 8 / 12 settimane), metric tabs (Calorie, Macro, Peso, Acqua, Allenamenti, Aderenza), each with one chart + a text summary above ("Media 2.040 kcal, -60 rispetto alla settimana scorsa") and a data table toggle ("Mostra tabella") for accessibility. TDEE card: estimated TDEE, confidence (25/50/75/100) as text + bar, explanation, buttons "Accetta nuovo obiettivo" / "Non ora".
- Mobile: charts full width, 220 px high, touch to read a value in a tooltip-card pinned under the chart (not hover only); metric tabs scroll horizontally.
- States: not enough data -> "Servono almeno 1 giorno registrato e 2 pesate" with links to both; loading -> chart skeleton; error -> retry; premium locked -> teaser card.

### 5.6 Weight tracking (F-034)

- Now: `/profile/peso*` page with one weigh-in per day (upsert), chart, delete, trend sentence.
- New: **fast path**: Oggi weight tile > number stepper prefilled with the last value (0.1 kg step, long-press repeat, direct typing) > "Salva" (2 taps). Also [+] > Peso and shortcut `w`. Progressi > Peso: chart (line with 7-day moving average drawn as second line, flagged as computed), range control, list of entries with edit/delete, trend sentence ("In 8 settimane: -1,8 kg"). Second entry same day updates the first and the toast says "Peso di oggi aggiornato".
- Mobile: stepper full width, date defaults to today with "ieri" chip.
- States: first use -> "Registra il primo peso"; value outside 0-500 or implausible jump (> 5 kg in a day) -> confirm warning; offline -> queued (outbox) with chip "In attesa".

### 5.7 Shopping list (F-027)

- Now: `/shopping-list` from 1-4 weeks; sections to buy / not needed / in cart; tick, ignore, quantity sheets, manual items, merge-similar with undo, copy from past lists, grouping **none / category / own order** (`shopping_list.html`; there is no grouping by store), price estimate per store, precheck with three answers ("Ce l'ho", "Un po'" with the quantity, "Serve"), progress card, search, collapsible sections, manual reorder, swipe, print, keep-awake; offline queue with `cid`.
- New flow in the store (the main use):
  1. Tab Spesa opens the current list; top shows progress ("14 su 32") and a week/weeks selector (chip "Questa settimana", "+ settimana").
  2. Grouped by category (collapsible), or not grouped, or in the user's own order; each row: big checkbox (48 px hit area), name, quantity, optional price; **tap the row to tick** (moves to "Nel carrello" with a short animation; Undo toast); long-press or "..." for Quantita, Ignora ("Non serve"), Sposta, Dettagli.
  3. Sections "Non servono" and "Nel carrello" are closed by default, show the first names, and stay as the user left them after every update. Swipe right ignores or restores, swipe left deletes a manual item.
  4. Bottom area: search/add field (typing filters the rows, a section with a match opens; "Aggiungi" adds the text as a manual item) with quantity stepper + unit and suggestion list (idempotent adds via client id); barcode scan to add a product.
  5. Header menu: **Controllo pre-spesa** (precheck, see below), Unisci simili (shows pairs, undo), **Raggruppa per (Nessuno / Categoria / Mio ordine)**, Riordina (only with "Mio ordine"), Stima prezzo [stores], Copia dalle liste precedenti, Rigenera dai pasti, Stampa, Tieni acceso lo schermo, Condividi (text copy, new).
     - **Mio ordine**: "Riordina" shows a grip for dragging and up/down buttons on each row; the order is saved per list. Grouping by store would be a new feature: it is not in the current app and is not part of this redesign.
     - **Controllo pre-spesa**: every row has three choices, "Ce l'ho" (not needed), "Un po'" (opens a field "Ne ho" with quantity and unit, g / ml or pz; the list asks only for the rest) and "Serve". "Fine" applies all of them or none.
  6. Persons shares (household) appear as a filter "Di chi" when shares exist.
- Mobile: row height >= 56 px, checkbox on the right for right-handed thumb (setting "Mano sinistra" mirrors it), keep-awake toggle (F-036) in header menu, sync chip always visible when queued.
- Offline: fully usable (section 7.3): tick/add/ignore/quantity queued, server merge wins on conflict with a toast "Alcune modifiche erano gia state applicate".
- States: empty -> "Pianifica la settimana per generare la lista" + "Vai al piano" + "Aggiungi voce"; loading -> row skeletons (lists > 100 rows render progressively); error -> list stays on screen with banner; stale generated list when the plan changed -> banner "Il piano e cambiato: aggiorna la lista" (no silent rewrite); everything ticked -> celebratory-free confirmation "Spesa completata" with "Archivia" option.

### 5.8 Household (F-038)

- Now: `/settings/household*` up to 6 people with own kcal target; per-item people dialog; shopping shares.
- New: Tu > Famiglia: list of people (name, kcal target, color + initials badge), add/edit sheet (name, kcal target, color), delete with consequences text. On Oggi/Piano a **persona selector** (segmented: Io, Anna, Marco) switches the view; "Tutti" shows columns on desktop and stacked totals on phone. Quantities scaled by ratio shown with "(x0,8)" hint.
- States: none -> "Aggiungi chi mangia con te" card (shown once); at limit 6 -> add button disabled with explanation.

### 5.9 Coach mode and premium (F-046, F-045)

**F-046 Coach mode**
- New: `/coach` visible only for role coach: client list (name, last activity, adherence), client detail (read plan, assign plan from own library), plan library list. A "Stai vedendo il piano di X" banner on client views. States: no clients -> invite instructions; client not found -> 404 card with text.

**F-045 Premium gating**
- New: `/piano-e-funzioni` (was `/upgrade`): feature list with state (Incluso, Premium, Non disponibile), expiry date, contact/instructions (no payment). Gated actions open the same card as a sheet. Owner bypass indicated with a badge. States: instance with premium off -> page says "Tutte le funzioni sono incluse".

### 5.10 Profile, settings, appearance, language (F-036, F-016, F-017)

**F-036 Settings hub**
- Now: long page with sections: appearance, meal times, lists, app, account, security, export, tokens, delete.
- New: see 3.5. **Meal times** page: list of meal names with time pickers (add, rename, remove, reorder, CSV-like import kept as "Importa orari" textarea). **Liste** (shopping defaults), **App** (keep awake / Wake Lock, recipe photos, "Mano sinistra", "Barra di navigazione fissa"). **Account**: email (read-only), change password (current + new + confirm, strength hint, show/hide), **Zona pericolosa**: delete account requires typing the password and the word ELIMINA; explains what is deleted and that data can be exported first (button inline).
- Mobile: each group is its own page with a back link; switches have 44 px height and text labels.
- States: save feedback inline "Salvato" (live region) because most toggles auto-save; failed save reverts the switch and shows error; deletion failure (DEF-02) shows a clear message instead of a 500.

**F-016 Language**
- New: Tu > Aspetto e lingua: Italiano, English, "Come il browser". Applies immediately; `lang` attribute set; URL stays; footer language links on public pages.

**F-017 Appearance**
- New: segmented control **Chiaro | Scuro | Sistema**; accent presets **Bosco, Mare, Tramonto, Grafite** as swatches with names (radio group), each checked for contrast in both modes (08 section 2.3); live preview card; manifest `theme_color` follows (7.1). Density option **Comoda | Compatta** (compact reduces row height to 44 px, still meeting target size).

### 5.11 Authentication, MFA, SSO (F-005..F-011)

General: forms single column, labels always visible, `autocomplete` tokens (`email`, `current-password`, `new-password`, `one-time-code`), password show/hide button, no CAPTCHA, error summary on top; screens centered card on desktop, full-bleed on phone; "Accedi" and "Registrati" cross-links; language switch in footer.

- **F-005 Register** - Now: email, name, password -> auto sign-in -> onboarding. New: same 3 fields + passwords rules hint (8-72, live counter), after success goes to onboarding step 1. States: duplicate email -> "Esiste gia un account: accedi" with link (422 mapped to field error); 429 -> countdown.
- **F-006 Login/logout** - Now: email+password, redirect to MFA when enabled. New: fields, "Password dimenticata?" (only if mail configured), alternative buttons "Accedi con passkey" and "Accedi con <provider SSO>" (only if configured), logout in Tu. States: wrong credentials -> single message "Email o password non corretti"; rate limit -> countdown; session expired -> after re-login returns to the previous page.
- **F-007 Session invalidation on password change** - New: after password change the user sees "Le altre sessioni sono state chiuse"; a signed-out device lands on login with the note "Sessione scaduta".
- **F-008 Password reset** - Now: `/forgot`, `/forgot/sent`, `/reset/{token}`. New: same three screens; the "sent" screen never reveals if the address exists; expired token screen offers a new request. States: mail not configured -> link hidden.
- **F-009 Two-factor** - Now: `/login/2fa` (TOTP, email code, recovery code), setup under security. New login step: one screen "Inserisci il codice" with a 6-box `one-time-code` input (single input underneath for screen readers), tabs/links "Usa un codice via email" and "Usa un codice di recupero"; remaining attempts and lockout (5 failures -> 5 min) shown as text. Setup wizard in Tu > Sicurezza: 1 scan QR (with the secret as text and copy), 2 confirm with code, 3 show the 10 recovery codes (copy, download .txt, "Li ho salvati" checkbox required). Disable needs password.
- **F-010 Passkeys** - New: Tu > Sicurezza > Passkey list (name, created, last used), "Aggiungi passkey" (password re-check), rename, delete (max 10). Login button "Accedi con passkey" with conditional UI autofill. States: unsupported browser -> row hidden with note; ceremony cancelled -> neutral message.
- **F-011 SSO** - New: provider button on login/register; link screen "Collega l'account esistente" asks password (and MFA if enabled); error screen explains "email non verificata dal provider". Only one provider.

### 5.12 Notifications and reminders (F-040)

- Now: `/settings/notifications*`, `POST /week/reminder`, Web Push subscribe/test, quiet hours, meal mutes.
- New: Tu > Notifiche: first card "Questo dispositivo" (switch to enable push; explains permission; "Invia una prova"), then **Promemoria** list (acqua, palestra, pasti, personalizzati) with time, days, switch; add via sheet (type, time, days, text); **Ore silenziose** (from-to pickers, wrap-around supported); per-meal mute switches. Reminders can also be created from Piano/Oggi through [+] > Promemoria.
- Mobile: iOS requires installed PWA for push; the card shows "Installa l'app per ricevere le notifiche" with steps when not installed.
- States: permission denied -> instructions per browser; no VAPID keys on server -> section hidden with admin note; push unsupported -> explain; test sent -> toast; failed (410) -> subscription removed and card shows "Riattiva".

### 5.13 Stores, prices (F-039)

- New: Tu > Negozi e prezzi: list of stores (built-in + custom) with enable switch, reorder buttons, "Prova connessione"; add custom store form (name, URL templates, token field masked, never shown again); in Spesa the price estimate is a sheet "Stima spesa" (per store, total in whole packs, unavailable items listed). States: no SECRET_KEY on server -> custom stores disabled with explanation; test failure shows reason (timeout, 4xx); disabled in demo.

### 5.14 Import / export (F-037)

- New: Tu > Dati: **Esporta i miei dati** (JSON, size and contents listed; note that export currently covers profile, weight/water/workout logs and recipes), **Esporta settimana** and **Importa settimana** as CSV (from Piano week menu, file picker or drag-drop on desktop). The format stays today's: fixed Italian columns `giorno,pasto,tipo,nome,quantita,unita,kcal,proteine,carbs,grassi` (plus `ora` when meal times are shown), reminders as `promemoria` rows, cheats exported in place of the plan. The import **adds** the ingredients to meals that exist with the same name and day, replaces nothing, skips recipes and reminders, and names what it did not find; a preview ("Aggiungerai 21 alimenti; 2 non trovati") is new. States: invalid file -> error naming the first failing field; large file -> progress; success toast with link to the week.

### 5.15 API tokens (F-042)

- New: Tu > Dati > Token API [premium]: list (name, created, last used), "Crea token" sheet; token shown once with copy button and warning; revoke with confirm. Short docs link. States: premium locked -> upgrade card; none -> "Nessun token".

### 5.16 PWA, push, updates (F-041, F-047)

- F-041: install prompt flow in section 7; settings "App" shows install state.
- F-047 (owner): update banner "Nuova versione disponibile" in Tu and Admin (not on every page), button "Come aggiornare" (steps page), dismiss for 24 h. Not shown to non-owners. State: check failed -> neutral "Controllo non riuscito" in Admin only.
- New-version notice (every user, F-001/F-041): a page left open during an update learns it from `X-Nutreek-Build` on the next answer and offers "Ricarica", as today; see 7.4.

### 5.17 Public and demo (F-004, F-048)

- **F-004 Landing**: single scrolling page: hero (one sentence, "Prova la demo" + "Accedi" + "Registrati"), three feature blocks with real screenshots (light/dark by `prefers-color-scheme`, `<picture>`), self-hosting note. No carousel. Registration is open unless the operator closes it (`14` OQ-20); then "Registrati" is not shown.
- **F-048 Demo**: start page with "Inizia la demo" (and role choice user/coach/client); persistent thin band "Demo - i dati vengono cancellati" with role switch; blocked/capped actions show inline "Non disponibile nella demo".

### 5.18 Admin and owner (F-043, F-044, F-032 sync, F-045 admin)

- **F-044 Owner panel** (`/admin`): tabs **Panoramica** (OFF sync card, update notice, instance info), **Funzioni** (feature switches + premium flag per feature), **Utenti** (table: email, role, premium until, actions; search; grant/revoke premium sheet with date; role change confirm), **Come aggiornare**. Tables become card lists on phone. States: non-owner -> 404; OFF sync running -> progress text + last result; sync failed -> error with timestamp and "Riprova".
- **F-043 Admin token endpoints**: no UI; the panel exposes "Riconcilia ingredienti" and "Aggiorna database OFF" buttons that call the same service. Machine endpoints keep their contract (`X-Admin-Token`).

### 5.19 Features without a UI surface (kept, listed for completeness)

| ID | Feature | UX note |
|---|---|---|
| F-002 | Static assets, cache busting | Build fingerprint reused as service-worker version (7.2) |
| F-003 | Health check | none |
| F-012 | Rate limiting | surfaces as the 429 toast / form message with countdown |
| F-013 | CSRF | invisible; failures show "Sessione scaduta, ricarica" with Retry that keeps the form values |
| F-014 | Security headers, logging | Go's CSP at cutover; a strict CSP is possible later because the redesigned pages have no inline scripts or handlers (`11` 2.2) |
| F-015 | Compression | none |
| F-049 | Boot, scheduling, ops | none (docs) |
| F-050 | Build, release, CI | build produces a single CSS file from the design tokens; visual and a11y checks in CI (section 8) |

## 6. Keyboard shortcuts

Single-key shortcuts only fire when focus is not in an input/textarea/select/contenteditable, never override browser/AT shortcuts, and can be turned off in Tu > App (WCAG 2.1.4). `?` opens the shortcut list (a dialog).

| Keys | Action |
|---|---|
| `/` or `Ctrl/Cmd+K` | Global search / command palette |
| `n` or `a` | Add food (open Add sheet) |
| `b` | Scan barcode |
| `w` | Register weight |
| `h` | Water +250 ml (toast with Undo) |
| `g` then `o` / `p` / `s` / `l` / `r` | Go to Oggi / Piano / Spesa / Libreria / Progressi |
| `t` | Jump to today |
| `[` / `]` or `Alt+Left` / `Alt+Right` | Previous / next day (Oggi) or week (Piano) |
| `j` / `k` | Next / previous row in lists |
| `Space` | Tick the focused shopping row |
| `e` / `Delete` | Edit / delete focused item (delete is undoable) |
| `Ctrl/Cmd+Enter` | Submit current sheet or form |
| `Esc` | Close sheet/dialog/menu, return focus to the trigger |
| `?` | Show shortcuts |

Menus, tabs, segmented controls, comboboxes and listboxes follow the WAI-ARIA Authoring Practices keys (arrows, Home/End, Enter/Space, Esc).

## 7. PWA plan

### 7.1 Manifest (`/manifest.webmanifest`, dynamic per user accent as today)

- `id: "/"`, `name: "Nutreek"`, `short_name: "Nutreek"`, `lang` from locale, `start_url: "/?source=pwa"`, `scope: "/"`, `display: "standalone"`, `display_override: ["standalone","minimal-ui"]`, `orientation: "any"` (portrait preferred, landscape allowed for scanner and tablets), `background_color` and `theme_color` from the current mode and accent; `<meta name="theme-color">` twice with `media="(prefers-color-scheme: ...)"` plus the one set by the user override.
- Icons: 192, 512, maskable 512 (safe zone 80%), monochrome SVG for themed icons, Apple touch icon 180, per accent as today (bosco, mare, tramonto, grafite). Screenshots (narrow and wide) for the richer install UI.
- `shortcuts`: Aggiungi cibo (`/?aggiungi=cibo`), Scansiona codice (`/scan`), Registra peso (`/?aggiungi=peso`), Spesa (`/spesa`), Acqua +250 (`/?aggiungi=acqua`), each with 96 px icon.
- `categories: ["health","food","lifestyle"]`. No `share_target` in v1 (possible later: share a recipe URL to import).

### 7.2 Service worker and caching

Cache name = build fingerprint (as today: `nutreek-static-<version>`), so deploy invalidates.

| Resource | Strategy | Notes |
|---|---|---|
| `/static/*` fingerprinted (CSS, JS, fonts, icons, WASM scanner) | **Cache-first**, precache the shell set at install | add long `Cache-Control: immutable` server side (today none) |
| App shell HTML (navigations) | **Network-first, 3 s timeout, fallback to cached shell/offline page** | only for pages marked offline-capable (Spesa, Piano current week, Oggi last view); content is user specific, so cached per user id and purged on logout |
| JSON/HTML fragments for Oggi, Piano, Spesa | **Stale-while-revalidate** into a per-user runtime cache, max 30 entries / 7 days | shown with "Dati non aggiornati (ore 18:42)" when from cache |
| OFF/food search, barcode lookups | Network-only; recents/own foods from IndexedDB | no caching of third-party product images except thumbnails already viewed (max 50) |
| Auth, MFA, settings, admin, exports, API, POST/PUT/DELETE | **Network-only**, never cached | |
| Push | `push` and `notificationclick` handlers as today (tag, renotify, data.url) | |

Never cache responses with `Cache-Control: no-store`, `Set-Cookie`, or auth pages. On logout: clear runtime caches and the IndexedDB outbox warns if non-empty ("Hai 2 modifiche non sincronizzate: sincronizza prima / esci comunque").

### 7.3 Offline scope

- **Today (kept):** shopping list actions (tick, ignore, quantity, add manual item with `cid` idempotency) and week plan actions (`X-Week-Queue`, 204 semantics) queue and replay with exponential backoff 1-30 s, on `online` and on visibility change.
- **Change:** move the queues from `localStorage` to an **IndexedDB outbox** with entries `{id (uuid), type, payload, createdAt, attempts}`, replayed through Background Sync where supported and by foreground retry elsewhere. Each request carries an `Idempotency-Key` (generalises `cid`). **Auth for replay uses the session cookie, not a stored CSRF token** (the new stack should use SameSite=Lax + custom-header/Origin check so a replay after hours does not 403, fixing the stale-token problem in http-ui 2.7). 401 -> keep queue, show "Accedi per sincronizzare"; 4xx other -> drop with a visible "Non applicata" entry the user can inspect; 409 -> server state wins, user informed.
- **Safe additions:** logging water and weight offline (small, append/upsert, idempotent by date), checking/unchecking, read-only view of the last loaded Oggi/Piano/Spesa, last 8 recents for food add (adding a known food offline to the diary via the outbox, quantities computed locally from cached per-100 g values).
- **Not offline:** OFF search/barcode lookup (unknown codes go to the "da risolvere" list), recipe import, photo upload, auth flows, premium/admin screens, plan generation, anything that needs server-side computation of shared state (templates apply, copy week).
- UI: offline chip in top bar; disabled actions say why ("Richiede connessione"); outbox page in Tu > Aiuto > Sincronizzazione.

### 7.4 Update flow

1. New SW installs in the background (`skipWaiting` is NOT called automatically).
2. A non-blocking toast/banner "Aggiornamento disponibile - Aggiorna" appears when idle (not while a sheet is open or the outbox is flushing).
3. On tap: `postMessage(SKIP_WAITING)`, page reloads on `controllerchange`; unsaved form state is preserved by the sheet draft in `sessionStorage`.
4. Check for updates on launch, on visibility change, and every 6 h. Version fingerprint sent as `X-Nutreek-Build`; server mismatch on a fetch also triggers the banner.

### 7.5 Install

- Capture `beforeinstallprompt`; show a dismissible card in Tu > App ("Installa Nutreek") and after the 3rd visit as a small row on Oggi (once, remember dismissal 30 days). iOS Safari: instructions card ("Condividi > Aggiungi a Home"). No full-screen interstitials.

## 8. Accessibility checklist (WCAG 2.2 AA)

Design time
- [ ] Text contrast >= 4.5:1 (>= 3:1 large text >= 24 px or 18.66 px bold), UI components and graphic objects >= 3:1 (1.4.3, 1.4.11); computed pairs in 08 section 2.4 for every direction, light and dark.
- [ ] Information never by color alone: macros have letter + value, states have icon + text, charts have labels/patterns and a data table (1.4.1).
- [ ] Reflow at 320 px and 400% zoom, no horizontal scroll except data tables/charts with a table alternative (1.4.10); text spacing override safe (1.4.12); works at 200% text size.
- [ ] Orientation not locked (1.3.4); input purpose via `autocomplete` (1.3.5).
- [ ] Target size >= 44x44 px for primary controls, >= 24x24 minimum with spacing everywhere (2.5.8).
- [ ] Focus visible: 2 px outline + 2 px offset, contrast >= 3:1 against both adjacent colors; focus not obscured by sticky bars/bottom nav (2.4.11): use `scroll-padding` equal to bar heights.
- [ ] Dragging has a button alternative (2.5.7); gestures have alternatives (2.5.1); no path-based gestures; motion/shake none (2.5.4).
- [ ] Consistent navigation and help placement (3.2.3, 3.2.6); consistent identification of controls (3.2.4); do not ask again for entered data, use drafts and prefill (3.3.7); accessible authentication: no cognitive test, paste allowed in password and code fields, passkeys and password managers supported (3.3.8).

Build time
- [ ] Semantic landmarks, one `h1` per page, ordered headings, skip link; page `title` changes per route and the route change moves focus to `h1` (2.4.2, 2.4.3).
- [ ] Every control has an accessible name; icon-only buttons have `aria-label`; decorative SVG `aria-hidden`.
- [ ] Forms: visible `<label>`, `aria-describedby` for hints/errors, `aria-invalid`, error summary focus, required marked in text (3.3.1-3.3.3).
- [ ] Dialogs and sheets: native `<dialog>` with `showModal`, focus trapped, `aria-labelledby`, Esc closes, focus returns to trigger, background inert, body scroll locked (2.1.2).
- [ ] Live regions: toasts `role="status"`, errors `role="alert"` (sparingly), list/result counts polite, sync chip polite (4.1.3).
- [ ] Custom widgets follow APG: tabs, combobox, listbox, menu button, switch (`role="switch"` or checkbox), segmented = radio group, stepper = `spinbutton` with `aria-valuenow/min/max` and visible +/- buttons, progress ring = `role="progressbar"` with name and value text.
- [ ] Charts: text summary, `<table>` alternative, no tooltips only on hover, keyboard focusable data points or a table toggle.
- [ ] `prefers-reduced-motion` removes transitions > 150 ms, parallax, auto-play, ring/bars animate-in; `prefers-contrast: more` increases border strength; forced-colors mode keeps focus and borders via `currentColor`/system colors.
- [ ] Language: `<html lang>` per locale, `lang` attribute on mixed-language snippets (English product names from OFF).
- [ ] No timeouts shorter than 20 s without warning; toasts with Undo stay >= 5 s and pause on hover/focus (2.2.1); session timeout warning with extend option.
- [ ] Camera scanner: manual alternative always visible; no flashing > 3 per second.

Verification
- [ ] Automated: axe-core in CI on key routes in light and dark, Lighthouse a11y >= 95, contrast unit test over the token table (script computes the pairs).
- [ ] Manual per release: keyboard-only pass of the 10 core flows (log food, scan, weight, water, tick shopping, add shopping item, change day, apply template, login+2FA, onboarding), VoiceOver (iOS) and TalkBack (Android) on Oggi, Add sheet, Spesa; 200% zoom and 320 px reflow; reduced motion; Windows high contrast.
- [ ] Acceptance gate: no new violation of WCAG 2.2 AA in the checklist before merge.

## 9. Open questions for the owner

1. Visual direction: **DECIDED 2026-12-20: direction A "Calma"** (`mockups/direction-a.html`, household view in `mockups/direction-a-household.html`); B and C are kept for reference only. Applied after cutover as a skin on the parity UI (OQ-09).
2. Bottom nav: keep Libreria as a tab (proposed) or give the slot to Progressi?
3. Keep the four accent presets (assumed yes, F-017) or drop to one brand accent plus mode?
4. Weight 7-day moving average: new computed series (not in the current app; inventory says first-vs-last delta only). Confirm it is wanted before it is specified (`14` OQ-13).
5. Shopping: confirm the stale-list banner replaces silent regeneration, and the offline policy "server wins on conflict".
6. Offline logging of food from recents (new capability) is optional; confirm it is within "safe" scope.
7. Macro rounding rule (7.x F-018) to confirm with the domain owner; do not change stored values.
8. Replay-auth design (7.3) depends on the new stack's CSRF strategy (`04` D-09; `14` OQ-17, OQ-18).
