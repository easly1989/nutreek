# Nutreek redesign: visual directions

**Owner decision 2026-12-20 (OQ-10): direction A "Calma" is chosen.** B and C are kept for reference only. The redesign is applied after cutover (phase P20 in `../12-implementation-roadmap.md`); the first release is the parity UI.

Three self-contained HTML files (inline CSS, inline SVG icons, no external assets). Each shows the same three phone screens at 390x844 (Oggi, Aggiungi cibo sheet, Piano settimanale) plus one desktop frame at 1280 px. Open in a browser; the button at the top toggles light/dark (default follows `prefers-color-scheme`; this is the only JavaScript). Sample data is fictional and the kcal/macro totals are computed from the listed items. Contrast ratios for each theme are printed at the bottom of each page and tabulated in `../08-design-system.md` section 2.4.

- **[direction-a.html](direction-a.html) - A "Calma" (chosen)**: neutral cards on a pale grey-green ground, one green accent, Figtree-style sans. Calorie ring plus three macro bars, centre docked [+] in a 5-slot bottom nav, bottom sheet for quick add, sidebar on desktop (Today with an always-open add panel).
- **[direction-b.html](direction-b.html) - B "Dati" (reference only)**: maximum contrast, system font with monospace figures, 4-6 px corners, tables with kcal/P/C/G columns. Remaining kcal as a 48 px number with a stacked macro bar, a fixed "Aggiungi cibo" action bar above the bottom nav, full-screen search as a table, week as kcal-vs-target rows; desktop shows the week matrix (top navigation bar, Today panel fixed on the right).
- **[direction-c.html](direction-c.html) - C "Organica" (reference only)**: warm paper tones, serif headings, very round shapes. Three concentric macro rings with kcal left in the centre, floating pill navigation with a raised [+], floating inset add sheet with a large round stepper, swipeable day cards for the week; desktop uses a slim icon rail and three columns.

Notes
- All three keep: 44 px minimum targets, visible focus outline, `aria-current` navigation, progress bars with `aria-valuetext`, text next to every graphic, `prefers-reduced-motion` and forced-colors rules.
- Shown states are the populated ones; empty/loading/error states are specified in `../07-ux-ui-redesign.md` and `../08-design-system.md`, not drawn.
- The mockups are static: steppers, sheets, tabs and the day strip are not interactive.
- Desktop frames differ per direction on purpose (A and C: Today, B: Week plan); a phone/desktop pair for every screen is left for the chosen direction.

## Household (Famiglia) in direction A

**[direction-a-household.html](direction-a-household.html)** - multi-person extension of direction A (same tokens, CSS, light/dark toggle; plus one identity colour for the second person, always paired with initials and name). All sample data is fictional: two invented people, Luca (account owner, base, 2.400 kcal/day, P 160 g, C 270 g, G 75 g) and Sara (1.700 kcal/day, factor x0,71), and generic Italian foods with plausible per-100 g values; kcal and macro totals are computed from the listed quantities. Specified in `../07-ux-ui-redesign.md` section 5.8.

1. Phone - Oggi, "Tutti": segmented person switcher (Tutti / Luca / Sara), per-person kcal bars, per-meal kcal chips, items with a Luca and a Sara quantity column (underline = custom value, dash = does not eat), a "..." menu per meal (no per-meal add or cheat buttons), water row.
2. Phone - quantity bottom sheet (Salmone): Luca base stepper; Sara radio "Segue il fattore (x0,71 = 114 g)" / "Quantità personalizzata" / "Non lo mangia", with the live meal kcal per person.
3. Phone - Oggi filtered on Sara: own ring vs 1.700 kcal, only her items (Luca's quantity as a hint), a meal with no items collapsed to a row.
4. Phone - Tu > Famiglia: people list with goal and factor, 2 of 6 slots meter, "Aggiungi persona", how-it-works card, link to Profilo.
5. Desktop 1280 px - day as a table: one column per person, meal rows and item rows aligned across people, per-person kcal vs goal in the header, week strip (kcal of Luca), Luca macro bars, water, legend.

Not in the sample data, so placeholders: water amount, which Sara quantities are custom overrides, Sara macro targets (shown as "non impostati"), Sara's week kcal (strip shows Luca only). Per-meal macro breakdown per person, the add/edit-person sheet and the 6-of-6 state are not drawn. Interactions are static (only the theme toggle has JavaScript).

## Add flow in direction A

**[a-add-flow.html](a-add-flow.html)** - the single global [+] (docked in the phone bottom nav, primary "Aggiungi" button on desktop) is the only entry point for adding food; the per-meal "Aggiungi" and "Registra uno sgarro" buttons are removed from every meal card (also in `direction-a.html` and the household file). Same fictional people and foods as above. Specified in `../07-ux-ui-redesign.md` sections 3.4 and 5.1.

0. Phone - Oggi: meal cards with only a "..." menu, opened on Pranzo with all its actions: add, add a cheat, change the time, who eats or skips (Luca, Sara), delete the meal; [+] highlighted.
1. Phone - sheet step 1: search field with barcode button, tabs Ingredienti / Ricette / Recenti, results with kcal per 100 g.
2. Phone - sheet step 2: day chips (default Oggi), meal chips (Colazione, Spuntino mattina, Pranzo, Spuntino pomeriggio, Cena; preselected from the current time), quantity stepper with presets, per-person quantities (factor / custom / does not eat; only when the household has more than one person), "Sgarro" switch with a short explanation (eaten instead of the plan: only the cheat counts in the totals, the whole meal is left out of the shopping list), confirm button "Aggiungi a Pranzo".
3. Phone - back on Oggi: new row highlighted, totals updated, toast with Annulla.
   - 3b. Phone - Pranzo with a cheat: planned rows struck through, block "Mangiato al posto del piano", "Annulla sgarro", totals that count only the cheat.
4. Desktop 1280 px - the same flow as a two-column dialog (search and results left, details right) over the day view; Invio adds, Esc closes.

Long press on a meal card, or the meal's own "..." menu, still opens the same sheet with the meal preset (and Sgarro on for the sgarro entry), so no capability is lost and the server actions are unchanged. `direction-b.html` and `direction-c.html` (reference only) still show their original per-meal add buttons; only the names were anonymised.

## Contextual center action

The center [+] of the phone bottom nav is no longer global. Following the table in `07-ux-ui-redesign.md` section 3.2.1, it means "Aggiungi cibo" on Oggi, Settimana and the household day, "Aggiungi al diario" on ingredient and recipe detail, "Nuovo ingrediente" / "Nuova ricetta" in the library, "Genera settimana" on the own plan, "Aggiungi alla lista" on Spesa, and disappears (4 even tabs) on editors, scanner, import, profile, settings and admin pages. All page files (phone and desktop frames) follow the table.

## Page set in direction A

Every other screen of the app, on the same tokens, frames and navigation as `direction-a.html`. Each file starts with a coverage table (screen, feature ids, current routes) and includes at least one empty and one error state. All data is fictional (Luca and Sara, generic foods, `example.com` addresses).

| File | Screens | Covers |
|---|---|---|
| [a-food-recipes.html](a-food-recipes.html) | 14 phone, 3 desktop | ingredient search and detail, custom ingredient, barcode scanner, recipe library, detail, editor, import from URL |
| [a-plan-shopping.html](a-plan-shopping.html) | 17 phone, 4 desktop | week view and menu, own and coach plan, plan generation, templates, shopping list (13b: pantry check with "Un po'" and quantity; 13c: own order), stores and prices |
| [a-progress-profile.html](a-progress-profile.html) | 20 phone, 3 desktop | statistics and TDEE, weight, workouts, water, profile and goals, onboarding, tour, coach, premium gating |
| [a-account-settings.html](a-account-settings.html) | 22 phone, 4 desktop | Tu hub, appearance and language, meals and times, notifications, data export and import, API tokens, security (password, TOTP, recovery codes, passkeys, SSO), account deletion, PWA install, update and offline banners |
| [a-auth-admin.html](a-auth-admin.html) | 25 phone, 5 desktop | login, register, password reset, MFA challenge, SSO link, error pages, landing and demo, admin |

Not checked yet: only a few frames per file were looked at in a screenshot; the rest was checked by DOM measurement (no overflow). Open points: Progressi has no bottom-nav slot (reached from Oggi and Tu), the "Recenti" tab in the add flow has no drawn list, and some feature ids in the coverage tables were not re-checked against the inventory.
