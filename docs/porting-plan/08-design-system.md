# 08 - Design system

Status: proposal. Companions: [07-ux-ui-redesign.md](07-ux-ui-redesign.md) (flows, IA, accessibility checklist), [mockups/README.md](mockups/README.md) (the three directions that instantiate these tokens).

Scope: the system is **direction-agnostic**: one token schema, three value sets (A, B, C). The owner chose direction A "Calma" on 2026-12-20 (OQ-10): the **tokens of direction A are the baseline**; the B and C value sets are kept for reference only (so the B/C re-checks mentioned below are not needed). Component structure does not change. Per OQ-09 the tokens ship after cutover as a skin on top of the parity UI (roadmap P20); the extra mockup `mockups/direction-a-household.html` covers the household view. All color values and contrast ratios below were computed with WCAG 2.x relative luminance by a script (not estimated); the script is trivial to keep in CI as a test over the token table.

## 1. Principles

1. **Numbers first.** kcal, grams and kg are the content; they get the largest type, tabular figures and the strongest contrast.
2. **One primary action per screen**, placed in the thumb zone (bottom 40% on phones).
3. **Same pattern, same place**: steppers for quantities, sheets for secondary tasks, toasts with Undo for reversible actions.
4. **Color supports, never carries** meaning alone: every state has text or icon.
5. **Tokens, not values**: components read semantic tokens only; palettes swap by `data-theme` and `data-accent` on `<html>`.
6. **Content-adaptive**: Italian strings are longer than English; no fixed-width labels; wrap or truncate with a title, never clip silently.

## 2. Tokens

### 2.1 Architecture

Three layers, all CSS custom properties (so the server-rendered HTML and the PWA shell consume the same file):

- **Primitive** `--nk-p-<hue>-<step>` (palette steps, never used directly in components).
- **Semantic** `--nk-color-<role>` (what components use): `bg`, `surface`, `surface-2`, `text`, `text-muted`, `border`, `border-strong`, `accent`, `accent-fg`, `accent-soft`, `danger`, `warn`, `ok`, `focus`, `track`, and macro roles `macro-p`, `macro-c`, `macro-f`.
- **Component** `--nk-btn-bg`, `--nk-card-radius`, ... only where a component needs an override.

Theme switching: `<html data-theme="light|dark" data-accent="bosco|mare|tramonto|grafite" data-density="comfortable|compact">`. With no `data-theme` the `prefers-color-scheme` media query decides (system mode, F-017). The server renders the attributes from the cookie so there is no flash.

The existing token names (`bg`, `surface`, `surface-2`, `border`, `text`, `muted`, `accent`, `accent-fg`, `accent-soft`, `warn-*`, `danger`, `track`, `prot`, `carb`, `fat`) map 1:1 to the semantic layer, which makes a visual migration of screenshots/tests straightforward.

### 2.2 Palettes (semantic values)

Direction **A** = "Calma" (calm neutral, green accent), **B** = "Dati" (bold, data-dense, indigo/lime accent), **C** = "Organica" (soft, warm, terracotta accent).

| Token | A-light | A-dark | B-light | B-dark | C-light | C-dark |
|---|---|---|---|---|---|---|
| `bg` | `#F6F7F5` | `#121513` | `#FFFFFF` | `#0A0B0D` | `#FBF6EE` | `#1C1814` |
| `surface` | `#FFFFFF` | `#1B1F1C` | `#F2F3F5` | `#14161A` | `#FFFDF9` | `#262019` |
| `surface-2` | `#EDF0EC` | `#242925` | `#E6E8EC` | `#1D2025` | `#F4EBDC` | `#312A21` |
| `text` | `#1B1F1D` | `#E8ECE9` | `#0A0B0D` | `#F5F6F7` | `#2D2A26` | `#F3EBDD` |
| `text-muted` | `#56605A` | `#A3ACA6` | `#474C55` | `#A9AEB7` | `#645C52` | `#B9AE9D` |
| `border` | `#DDE1DD` | `#2F3631` | `#C9CDD3` | `#2A2E35` | `#E9DFD0` | `#3A3228` |
| `border-strong` | `#7A857E` | `#7F8A83` | `#6B717B` | `#7C828C` | `#8A7F70` | `#8C8070` |
| `accent` | `#1F6B4F` | `#6CCB9B` | `#2B3CE0` | `#C6F432` | `#A2481F` | `#F2A477` |
| `accent-fg` | `#FFFFFF` | `#0B1A12` | `#FFFFFF` | `#0A0B0D` | `#FFFFFF` | `#2A1608` |
| `accent-soft` | `#E2F0E8` | `#1F3329` | `#E4E7FF` | `#2A3310` | `#F9E4D6` | `#3D2A1D` |
| `danger` | `#B3261E` | `#FF8A80` | `#B00020` | `#FF8A80` | `#A82A1F` | `#FF9C90` |
| `warn (text)` | `#7A4B00` | `#F5D67A` | `#7A4B00` | `#FFD27A` | `#6E4A00` | `#F5D07A` |
| `ok (text)` | `#1F7A3F` | `#7ED79B` | `#12703A` | `#7ED79B` | `#2F7249` | `#8ED2A5` |
| `macro-p` | `#5B4FC9` | `#B3A9FF` | `#C2185B` | `#FF7AA8` | `#6F4FA3` | `#C9B0F0` |
| `macro-c` | `#9A5B00` | `#F0B955` | `#A64B00` | `#FFB547` | `#8A5A00` | `#EDC060` |
| `macro-f` | `#0B7F73` | `#5ED0C2` | `#0E7490` | `#5CD6F0` | `#2F7249` | `#8ED2A5` |


Notes: `border` is decorative (separators, card edges) and is intentionally low contrast; every **form control border, checkbox, switch outline and focus ring uses `border-strong` or `focus`** to meet 1.4.11. `warn` is a text color (on `surface`); its background chip uses `surface-2` plus an icon. Dark surfaces are not pure black (A and C) to limit halation; B uses near-black for OLED.

### 2.3 Accent presets (F-017)

The four existing accent presets stay as an Appearance option on top of the chosen direction. Preset values below are those of the current app (`input.css`) re-computed against Direction A card surfaces (light `#FFFFFF`, dark `#1B1F1C`; dark-mode text on accent `#0B1A12`); the check must be repeated if the owner picks B or C.

| Preset | Light accent | on white | white text on accent | Dark accent | on dark surface | `#0B1A12` text on accent |
|---|---|---|---|---|---|---|
| bosco (default) | `#276B49` | 6.39 | 6.39 | `#5FBF8C` | 7.40 | 7.96 |
| mare | `#1D6FA5` | 5.43 | 5.43 | `#5AA9E0` | 6.50 | 6.99 |
| tramonto | `#9E4515` | 6.33 | 6.33 | `#F08A4B` | 6.70 | 7.21 |
| grafite | `#3A4150` | 10.23 | 10.23 | `#C9CED6` | 10.55 | 11.35 |

All presets pass 4.5:1 for text and 3:1 for non-text in both modes. Direction A's own default accent (`#1F6B4F` / `#6CCB9B`) replaces "bosco" when A is chosen. Rule for new presets: accent on `surface` >= 4.5 and `accent-fg` on `accent` >= 4.5, in both modes.

### 2.4 Contrast ratios (computed)

Requirements: text pairs >= 4.5:1, non-text (borders of controls, focus ring) >= 3:1. "text on accent-soft" is the case of chips/badges. Macro colors are used as text and as bar fills, so they are held to 4.5:1 against `surface`.

| Pair (foreground on background) | Min | A-light | A-dark | B-light | B-dark | C-light | C-dark |
|---|---|---|---|---|---|---|---|
| text on bg | 4.5 | 15.50 | 15.41 | 19.69 | 18.20 | 13.27 | 14.90 |
| text on surface | 4.5 | 16.66 | 13.98 | 17.73 | 16.74 | 14.05 | 13.61 |
| text-muted on bg | 4.5 | 6.08 | 7.89 | 8.63 | 8.84 | 6.11 | 8.07 |
| text-muted on surface | 4.5 | 6.53 | 7.15 | 7.77 | 8.13 | 6.47 | 7.37 |
| text-muted on surface-2 | 4.5 | 5.68 | 6.35 | 7.04 | 7.33 | 5.56 | 6.47 |
| accent on bg | 4.5 | 5.97 | 9.33 | 7.43 | 15.36 | 5.60 | 8.70 |
| accent on surface | 4.5 | 6.41 | 8.46 | 6.69 | 14.13 | 5.93 | 7.94 |
| accent-fg on accent | 4.5 | 6.41 | 9.10 | 7.43 | 15.36 | 6.03 | 8.51 |
| text on accent-soft | 4.5 | 14.17 | 11.26 | 16.10 | 12.29 | 11.62 | 11.46 |
| accent on accent-soft | 4.5 | 5.46 | 6.81 | 6.08 | 10.38 | 4.91 | 6.69 |
| danger on surface | 4.5 | 6.54 | 7.30 | 6.60 | 7.93 | 6.85 | 7.99 |
| warn (text) on surface | 4.5 | 7.41 | 11.74 | 6.67 | 12.72 | 7.82 | 10.89 |
| ok (text) on surface | 4.5 | 5.37 | 9.59 | 5.56 | 10.42 | 5.70 | 9.14 |
| macro-p on surface | 4.5 | 6.16 | 7.97 | 5.29 | 7.42 | 6.22 | 8.40 |
| macro-c on surface | 4.5 | 5.43 | 9.35 | 5.21 | 10.31 | 5.83 | 9.45 |
| macro-f on surface | 4.5 | 4.89 | 8.95 | 4.83 | 10.64 | 5.70 | 9.14 |
| border-strong on surface | 3.0 | 3.83 | 4.66 | 4.43 | 4.68 | 3.86 | 4.17 |
| border-strong on bg | 3.0 | 3.56 | 5.13 | 4.91 | 5.09 | 3.65 | 4.57 |


Result: every listed pair passes in all six themes (minimum text ratio 4.83 in B-light fat on surface; minimum non-text 3.56 for `border-strong` on `bg` in A-light). `border` (decorative) and `track` (the unfilled part of rings and bars) are below 3:1 by design: the value is always also written as text next to the graphic, so no information depends on the track.

Unit-test suggestion: iterate over the token table and assert the pairs above; fail the build when a theme change drops below the limit.

### 2.5 Typography

| Role | A "Calma" | B "Dati" | C "Organica" |
|---|---|---|---|
| UI / body | Figtree (self-hosted woff2 as today), fallback `ui-sans-serif, system-ui, sans-serif` | `system-ui` stack (zero font cost), `font-feature-settings: "tnum"` | `ui-rounded, "Nunito", system-ui` (Nunito optional, self-hosted) |
| Numbers / data | same family, `font-variant-numeric: tabular-nums` | `ui-monospace, "SF Mono", Menlo, Consolas, monospace` for kcal/g columns | same family, tabular |
| Display (page title, big kcal) | Figtree 700 | system-ui 800, tight tracking -0.02em | `Georgia`/"Fraunces" (optional) serif 600 |

Scale (px at 16 px root, `rem` in code; fluid steps clamp between mobile and desktop):

| Token | Size / line-height | Weight | Use |
|---|---|---|---|
| `--nk-fs-display` | 48/52 (mobile 44/48) | 700-800 | Remaining kcal on Oggi |
| `--nk-fs-h1` | 28/34 | 700 | Page title |
| `--nk-fs-h2` | 22/28 | 650 | Section title |
| `--nk-fs-h3` | 18/24 | 600 | Card title, sheet title |
| `--nk-fs-body` | 16/24 | 400 | Default (never below 16 for inputs: prevents iOS zoom) |
| `--nk-fs-small` | 14/20 | 400-500 | Secondary text, row meta |
| `--nk-fs-caption` | 12.5/16 | 500 | Labels, chips, units (min size; not for essential info) |
| `--nk-fs-num-lg` | 32/36 | 700 | Macro totals, stepper value |
| `--nk-fs-num-md` | 20/24 | 600 | Item kcal |

Rules: max line length 70 ch for prose; text must stay readable at 200% zoom and with user font-size changes (all sizes in `rem`); no all-caps beyond 2-3 word labels; Italian number format via `Intl`/server formatter.

### 2.6 Spacing and sizing

4 px base. Scale `--nk-space-0..12`: 0, 2, 4, 8, 12, 16, 20, 24, 32, 40, 48, 64 px (names `-1`=4 ... ). Layout rhythm: card padding 16 (A/C 20), gap between cards 12-16, page gutter 16 on phones, 24 on tablet, 32 on desktop. Minimum target size 44x44 (`--nk-target: 44px`), compact density keeps 44 for primary and >= 32 with 8 px spacing for secondary (2.5.8 needs 24). Bottom nav height 64 + safe-area inset; sheet max height 92 dvh.

### 2.7 Radius

| Token | A | B | C |
|---|---|---|---|
| `--nk-radius-sm` (chips inner, inputs in table) | 8 | 4 | 12 |
| `--nk-radius-md` (buttons, inputs) | 12 | 6 | 16 |
| `--nk-radius-lg` (cards) | 16 | 8 | 24 |
| `--nk-radius-xl` (sheets top corners) | 24 | 12 | 32 |
| `--nk-radius-full` | 999 | 999 | 999 |

### 2.8 Elevation and shadows

Elevation is communicated first by surface color and border, shadow second (shadows are invisible in dark mode).

| Token | Light | Dark | Use |
|---|---|---|---|
| `--nk-shadow-0` | none | none | Cards on `bg` (border only) |
| `--nk-shadow-1` | `0 1px 2px rgb(15 20 30 / .06), 0 1px 1px rgb(15 20 30 / .04)` | `0 0 0 1px` of `border` | Raised cards, sticky bars |
| `--nk-shadow-2` | `0 6px 16px rgb(15 20 30 / .10)` | `0 6px 16px rgb(0 0 0 / .5)` | Popovers, FAB |
| `--nk-shadow-3` | `0 16px 40px rgb(15 20 30 / .16)` | `0 16px 40px rgb(0 0 0 / .6)` | Sheets, dialogs (+ scrim `rgb(0 0 0 / .45)`) |

### 2.9 Breakpoints and layout

| Name | Min width | Layout |
|---|---|---|
| `xs` | 0 (design from 320) | 1 column, bottom nav |
| `sm` | 480 | 1 column, larger gutters |
| `md` | 768 | Rail navigation, 2-column grids (summary + meals) |
| `lg` | 1024 | Sidebar 240, content max 1200, 12-col grid |
| `xl` | 1280 | Optional right context panel 360 |
| `2xl` | 1536 | Content stays centered at 1200-1320 |

Use container queries for components that appear in both a sheet and a page (day card, item row). Prefer `dvh` over `vh` for sheets. Landscape phones use the rail.

### 2.10 Motion

| Token | Value | Use |
|---|---|---|
| `--nk-dur-fast` | 100 ms | hover, press |
| `--nk-dur-base` | 160 ms | toggles, chips, checkbox |
| `--nk-dur-slow` | 240 ms | sheets, dialogs, ring fill (max 400 ms) |
| `--nk-ease-out` | `cubic-bezier(.2,.8,.2,1)` | enter |
| `--nk-ease-in` | `cubic-bezier(.4,0,1,1)` | exit |

Reduced motion: under `prefers-reduced-motion: reduce` all transitions become opacity/instant (<= 1 ms), rings and bars render at final value, skeleton shimmer becomes static, swipe-day transition becomes a cut. Motion never conveys information alone (a tick animation is paired with the state change in text). Nothing loops except the loading spinner and skeleton shimmer.

### 2.11 Layers (z-index)

`base 0`, `sticky 10`, `nav 20`, `popover 30`, `sheet/dialog 40`, `toast 50`, `scanner 60`. Overlays use the top layer (`<dialog>`, popover API) where available, so z-index is only a fallback.

## 3. Iconography

Choice: **Lucide** (ISC licence) as the source set, shipped as a **single inline SVG sprite** (`<symbol>` + `<use>`), 24 px grid, **1.75 px stroke, round caps and joins**, `currentColor`. Reason: the existing sprite in `base.html` is already 24 px stroke style (leaf, week, cart, scan, drop, gym...), so migration is a drop-in replacement of ~45 symbols, no icon font, no external request, tree-shaken per build. Custom icons only for brand (leaf), macros (P/C/F glyphs) and a barcode scan frame.

- Sizes: 16 (inline with text), 20 (default in buttons and rows), 24 (nav, FAB, headers). Never scaled by non-integer factors.
- Icons are decorative (`aria-hidden="true"`) when a text label is adjacent; icon-only buttons carry `aria-label` and `title`.
- Nav icons: filled variant for the active tab in addition to the label and `aria-current` (not only color).
- Needed set (current sprite + new): leaf, calendar-week, utensils (meal), bowl (recipes), apple/carrot (ingredients), clipboard-list (plan), shopping-cart, chart-bar, scale (weight), settings, user, users (household/coach), shield, bell, droplet, dumbbell, scan-barcode, camera, search, plus, minus, check, x, chevrons, more-horizontal/vertical, trash, grip, copy, link, download, upload, printer, refresh, moon, sun, flame (kcal), info, help-circle, lock, key, fingerprint (passkey), mail, star (premium), wifi-off, cloud-sync.

## 4. Component catalogue

Conventions for all tables: **States** listed are the ones that must be designed and tested; every interactive component also has `:focus-visible` (2 px `focus` outline, 2 px offset) and a disabled state with `aria-disabled` (still focusable when it explains why).

### 4.1 Buttons

| Variant | Use | Look |
|---|---|---|
| `primary` | one per view (Aggiungi, Salva) | `accent` fill, `accent-fg` text |
| `secondary` | alternatives | `surface-2` fill or outline `border-strong` |
| `tertiary` (ghost) | low-emphasis, toolbars | text `accent`, hover `accent-soft` |
| `danger` | destructive | `danger` outline; solid only inside the confirm dialog |
| `icon` | toolbars, steppers | 44x44, round or radius-md |
| `fab` | Add [+] (docked or floating) | 56-64 px, `accent`, shadow-2 |

Sizes: `md` 44 px (default), `lg` 52 px (sheet primary action, full width on phones), `sm` 36 px (dense tables, desktop only, never the only way). States: default, hover, pressed (scale .98 unless reduced motion), focus-visible, disabled, loading (spinner replaces icon, label stays, `aria-busy`, width does not jump), success flash (check icon 1.2 s, with text change in live region). Labels are verbs ("Aggiungi a Pranzo"). Primary actions in sheets are pinned at the bottom with safe-area padding.

### 4.2 Inputs

- **Text / email / password / search**: label above (always visible), optional hint, error text with icon; height 48 (comfortable) / 44 (compact); font 16; radius-md; border `border-strong`; error border `danger` + 2 px; password has show/hide button (44 px). Search has leading search icon, trailing clear button and optional scan button.
- **Select**: native `<select>` styled on phones (best picker), custom listbox only for searchable lists (combobox).
- **Textarea**, **Date**, **Time**: native types (`type="date"`, `type="time"`), `inputmode` set on numerics, `autocomplete` tokens.
- **States**: default, hover, focus, filled, error, disabled, read-only, loading (async validation).
- **Combobox** (food search): input + listbox, `aria-activedescendant`, results count live region, loading row, empty row with action.

### 4.3 Number stepper (grams, kg, minutes, servings)

Anatomy: `[-]  value unit  [+]` with the value as editable `<input inputmode="decimal">` (role spinbutton), buttons 48x48, step configurable (g: 5 / 10, kg: 0.1, min: 5, porzioni: 0.5). Behaviours: tap +/-, long-press repeat with acceleration (after 500 ms, 100 ms interval; stops on release/blur; keyboard: arrows, PageUp/PageDown x10, Home/End min/max), direct typing, clamp with message ("Massimo 5000 g"), presets row below (chips 50/100/150/200 g; for recipes "1 porzione"), unit toggle **g / ml / pz** as segmented control, live result line "= 62 kcal | P 1,3 C 5,5 F 0,3" in a polite live region (debounced 400 ms). Sizes: `lg` in sheets (value 32 px), `md` in rows (inline edit in item row). States: default, focus, min/max reached (button `aria-disabled`), invalid, readonly, loading (recompute).

### 4.4 Chips

| Type | Use | Behaviour |
|---|---|---|
| Filter | Tutti / Miei / Ricette | toggle, `aria-pressed`, single or multi |
| Choice (presets) | 50 / 100 / 150 g | radio semantics |
| Recent / suggestion | last foods with last quantity | one-tap action, label "Yogurt greco 170 g" |
| Status | Premium, Pubblico, Bozza, OFF | non-interactive, icon + text |
| Macro | P 31 g / C 12 g / F 8 g | letter + value, color from macro role |

Height 36 visual with 44 hit area (padding/pseudo-element), radius-full, selected = `accent-soft` fill + `accent` border + check icon.

### 4.5 Cards

- **Summary card** (Oggi): kcal remaining (display), ring, macro bars, adherence badge. Variants per direction (A ring + bars, B stacked bar + table figures, C concentric rings).
- **Meal card**: header (name, time, kcal, "..." menu that can preset the meal in the Add sheet), item rows (no footer add or cheat buttons: adding is the global [+]), planned vs eaten state.
- **Stat tile**: label, value (num-lg), delta with arrow + text, optional sparkline.
- **Action card**: title, sentence, one button (empty states, upgrade, install).
- States: default, pressed (if link), loading skeleton, error (inline retry), collapsed/expanded. Card as link: single `<a>` stretches via `::after`, inner controls stay separate.

### 4.6 Lists and rows

Row anatomy: leading (checkbox / icon / thumbnail 40-56), primary text (1 line, ellipsis with `title`), secondary text (brand, quantity), trailing (value, kcal, chevron or "..."). Row min height 56 (comfortable) / 48 (compact). Variants: item row (food in meal), shopping row (checkbox trailing option), settings row (label + value + chevron), search result row (source badge). Swipe actions are optional accelerators; the "..." action sheet is always present. Reorder: grip handle + "Sposta su/giu" in the menu. Dividers `border`; grouped lists in a card with radius-lg. States: default, pressed, selected, checked (strikethrough + muted + "Preso" text for AT), disabled, dragging, loading (skeleton), error (inline message under row).

### 4.7 Tables

Used only for dense data: stats table alternative to charts, admin users, week plan overview on desktop, macro breakdown. `<table>` with `<caption>`, `<th scope>`, right-aligned tabular numbers, sticky header on scroll, zebra optional. Below `md` a table becomes a **card list** (each row a card with label/value pairs) or scrolls horizontally inside a focusable region (`tabindex="0"`, `role="region"`, `aria-label`) for numeric tables that need comparison. Sort buttons inside `th` with `aria-sort`.

### 4.8 Bottom sheet

Phone: slides from bottom, radius-xl top, grabber (decorative), title + close button (44), content scrolls, **primary action pinned at the bottom**, snap points: 50% / 92 dvh (Add sheet starts at 92 for keyboard room). Desktop: same component becomes a centered dialog 480-560 or a right drawer (context panel). Implementation: native `<dialog>` with `showModal`, `::backdrop` scrim, focus trap, Esc, swipe-down to dismiss (also a visible Close button), restores focus; `inert` background; respects visual viewport for the on-screen keyboard. Only one level; further steps replace the content with a Back button (`aria-label="Indietro"`). States: opening, open, dirty (closing asks "Scartare le modifiche?" only if a form is dirty), loading content (skeleton), error.

### 4.9 Dialog (confirm / alert)

Centered, max 420 wide, `role="alertdialog"` for destructive confirmations, title (what), body (consequence with counts), two buttons (Annulla left/secondary, verb right/danger or primary). Initial focus on Annulla for destructive actions. Replaces `hx-confirm`. Never used for forms longer than 2 fields (use sheet or page).

### 4.10 Popover / menu

Menu button (`aria-haspopup`, `aria-expanded`), items 44 px, arrow-key navigation, typeahead, Esc closes and returns focus, destructive item last and separated. On phones menus with > 4 items open as an action sheet.

### 4.11 Toast

Bottom, above the nav (`bottom: nav + 12`), max width 480, `role="status"` (errors `role="alert"`), text + optional action (Undo / Riprova) + close; auto-dismiss 5 s (8 s with action), pause on hover/focus, queue max 3, swipe to dismiss; persistent variant for "Offline, N modifiche in attesa" is the sync chip, not a toast. Colors: neutral inverted surface (text >= 4.5 on it), icon for success/error.

### 4.12 Tabs

Horizontal tabs for peers on one page (Statistiche metrics, Libreria sub-sections, Admin). `role="tablist/tab/tabpanel"`, arrows move, Home/End, activation follows focus for instant panels, manual activation if panel loads from server. Overflow scrolls horizontally with fade edges and the selected tab scrolled into view. Selected = text `accent` + 2 px underline (+ bold weight, so not color-only). Min 44 px.

### 4.13 Segmented control

2-4 mutually exclusive options that change the view of the same data (Chiaro | Scuro | Sistema; g | ml | pz; 4 | 8 | 12 settimane; Cibo | Ricette). Radio group semantics (`role="radiogroup"`, arrows), equal width, selected = filled `surface` + text `text` + border `accent`; min height 44.

### 4.14 Switch, checkbox, radio

Switch: 52x32 track with text label on the left and state word "Attivo/Disattivo" in the accessible name; `border-strong` outline; knob has an icon (check) when on. Checkbox/radio: 24 visual in a 44 hit area, label clickable. Shopping checkbox 28 visual / 48 hit.

### 4.15 Progress: rings and macro bars

- **Calorie ring**: SVG circle, stroke 12-14 (display) / 6 (compact), `role="progressbar"` `aria-valuenow/min/max` + `aria-valuetext="1.095 di 2.100 kcal, ne restano 1.005"`; center text = remaining kcal; over target: ring completes and switches to `warn` with an explicit "+120 kcal oltre" text, not red alone. Track = `track` token.
- **Macro rings/bars** (P, C, F): label with letter and name, grams eaten / target, fill in macro color, optional marker for target; each is `progressbar`. Direction C stacks three concentric rings, A and B use bars.
- **Water**: segmented dots or a bar, "1,2 / 2,0 L".
- Rendering: animate-in once (reduced motion: none); values update without full re-animation; numbers are text, never only inside SVG (`<text>` is aria-hidden when the progressbar has a value text).

### 4.16 Charts

Library: hand-rolled SVG (as `charts.js` today) or SVG rendered by the server; no canvas (a11y, theming via CSS variables). Types: **line** (weight, TDEE, with optional 7-day moving average as dashed second series), **bar** (weekly kcal, with target line), **stacked bar** (macro split), **small multiples/sparklines** in stat tiles. Palette: macro roles for P/C/F, `accent` for primary series, `text-muted` for reference/target lines, series distinguished additionally by dash pattern or marker shape. Grid lines `border`; axis labels >= 12 px `text-muted`; y-axis starts at zero for bars, not for weight. A11y: `role="img"` + `aria-label` summary, visible text summary above, "Mostra tabella" toggle with the same data in a `<table>`, pointer and keyboard (arrow keys move through points) show a value card pinned under the chart. Empty: dashed baseline with "Nessun dato" text. Loading: skeleton block of same height.

### 4.17 Navigation components

- **Bottom nav**: 4 destinations + docked Add; height 64 + inset; item = icon 24 + label 12.5/14 px; `aria-current="page"`; active = filled icon + accent text + top indicator bar; badge with `aria-label`.
- **Rail** (tablet): 72 px, same items stacked.
- **Sidebar** (desktop): 240 px, groups with headings, collapsible children, search field at top, Add button, user block at bottom; collapse to rail with tooltip labels (also `aria-label`).
- **Top bar**: title, date navigator (prev / label / next / "Oggi"), search, sync chip, avatar. Sticky, shrinks on scroll.
- **Day strip**: 7 items (weekday abbreviation, date number, kcal dot/percent), roving tabindex, today marked with text "Oggi", selected filled.
- **Breadcrumb/back**: back link at top-left on sub-pages (settings); `<nav aria-label="Percorso">` on desktop.

#### 4.17.1 Bottom nav and primary action: center slot variants

The bottom nav has four fixed tabs (Oggi, Settimana, Spesa, Tu) and a center slot whose content depends on the page (rules in 07, section 3.2.1):

- **Add**: docked round button, plus icon, `aria-label` such as "Aggiungi cibo", opens the add flow. Only on Oggi, Settimana and the household day view.
- **Contextual action**: same docked button with the icon of the page action (plus, sparkle, scale, book for "Aggiungi al diario") and a short visible label under it; the `aria-label` states the action ("Nuova ricetta", "Genera settimana", "Registra peso"). It may be disabled with a reason (Famiglia at 6 of 6).
- **Empty**: no slot; the nav switches to four equal columns and nothing is docked. Used on editors, scanner, wizards, settings and Tu.

On desktop the same action is one labelled button (icon + short label) in the sidebar or page header, never both. Auth, landing and error pages render no app nav.

### 4.18 Feedback and state components

- **Skeleton**: shapes equal to final layout, shimmer 1.4 s (static under reduced motion), `aria-hidden` plus region `aria-busy`.
- **Empty state**: icon (decorative) + sentence + primary button + optional link.
- **Banner**: full width inline (update, demo, stale list, premium), icon + text + action + dismiss; levels info/warn/error.
- **Sync chip**: "Offline - 3 in attesa" / "Sincronizzo..." / hidden when synced; button opens the outbox page.
- **Badge/avatar**: initials in colored circle with text label (household colors come from a 7-color palette checked 3:1 against surface, always with initials).

### 4.19 Domain components (Nutreek-specific)

| Component | Description |
|---|---|
| `nk-food-row` | name, brand, source chip, kcal/100 g; search result and library row |
| `nk-item-row` | food in a meal: name, quantity (tap to edit with inline stepper), kcal, macros on wide screens, status eaten/planned, "..." |
| `nk-meal-card` | see 4.5 |
| `nk-macro-summary` | ring/bars + numbers, three layouts per direction |
| `nk-quick-add` | Add sheet (search, recents, tiles) |
| `nk-scanner` | full-screen camera, torch, manual code, result sheet |
| `nk-day-strip`, `nk-week-grid` | day navigation and desktop week matrix |
| `nk-shop-row` | tick, quantity, price, group header with progress |
| `nk-person-switch` | household segmented selector with avatars |
| `nk-trend-text` | sentence "In 8 settimane: -1,8 kg" next to the chart |

## 5. Naming conventions

- **CSS**: prefix `nk-`, BEM-lite: block `nk-card`, element `nk-card__title`, modifier `nk-card--summary`; states by attributes, not extra classes: `[aria-pressed]`, `[aria-selected]`, `[aria-current]`, `[aria-expanded]`, `[aria-busy]`, `[data-state="open|closed|loading|error"]`. No utility soup in markup for components; utilities limited to layout helpers (`nk-stack`, `nk-cluster`, `nk-grid`, `nk-sr-only`).
- **Tokens**: `--nk-<category>-<role>[-<variant>]`: `--nk-color-accent`, `--nk-space-4`, `--nk-radius-md`, `--nk-fs-h2`, `--nk-dur-base`. Macro roles are `macro-p|c|f` (not "protein/carbs/fat" in code identifiers shown to users; labels P, C, G in Italian: **P**roteine, **C**arboidrati, **G**rassi; English UI P/C/F; the token names stay language-neutral).
- **Components in `askama`**: one template or macro per component, parameters mirror the BEM block; files `components/<area>/<name>`; one story/fixture per state.
- **i18n keys**: `<area>.<screen>.<element>` (`oggi.summary.remaining`), no sentence concatenation, plurals via ICU/catalog rules, units are separate keys (`unit.g`, `unit.kcal`).
- **Icons**: `i-<name>` kebab-case, matching Lucide names where possible.
- **Test ids**: `data-testid="<component>-<part>"`; accessibility queries (role, name) preferred in tests.
- **Files**: `tokens.css` (the only place with raw values), `base.css` (reset, typography), `components/*.css`, `themes/{a,b,c}.css`. Raw hex values outside `tokens.css`/`themes` fail lint.

## 6. Implementation notes

- Delivery: plain CSS custom properties + small component CSS, no CSS-in-JS and no runtime framework requirement; works with the `askama` templates. Tailwind (v3 today) is not required; if the team keeps it, the config maps the semantic names exactly as the current `tailwind.config.js` does (`bg-surface`, `text-muted`, `ring-accent`).
- Strict CSP is possible: no inline styles; dynamic values (ring percentage) use `style` via CSS custom properties set through the CSSOM or `<progress>`-like attributes with `attr()` fallbacks; decide with the CSP change after cutover (`14` OQ-31).
- Fonts: at most one variable font file per direction (woff2, latin subset, `font-display: swap`, preload), 40 KB budget.
- Performance budgets: CSS <= 40 KB gz, JS shell <= 60 KB gz excluding scanner WASM (loaded on demand), LCP < 2.5 s on mid phone over 4G, INP < 200 ms.
- Dark mode: tokens only; images (landing screenshots) use `<picture>` with `prefers-color-scheme`; user photos are not dimmed.
- Print: shopping list has a print stylesheet (current "Stampa") - no nav, black on white, checkboxes drawn.
- Mockups use only inline CSS variables from section 2.2 and are the visual reference for A/B/C.
