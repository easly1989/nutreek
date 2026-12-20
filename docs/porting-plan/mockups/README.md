# Nutreek redesign: visual directions

Three self-contained HTML files (inline CSS, inline SVG icons, no external assets). Each shows the same three phone screens at 390x844 (Oggi, Aggiungi cibo sheet, Piano settimanale) plus one desktop frame at 1280 px. Open in a browser; the button at the top toggles light/dark (default follows `prefers-color-scheme`; this is the only JavaScript). Sample data is fictional and the kcal/macro totals are computed from the listed items. Contrast ratios for each theme are printed at the bottom of each page and tabulated in `../08-design-system.md` section 2.4.

- **[direction-a.html](direction-a.html) - A "Calma"**: neutral cards on a pale grey-green ground, one green accent, Figtree-style sans. Calorie ring plus three macro bars, centre docked [+] in a 5-slot bottom nav, bottom sheet for quick add, sidebar on desktop (Today with an always-open add panel).
- **[direction-b.html](direction-b.html) - B "Dati"**: maximum contrast, system font with monospace figures, 4-6 px corners, tables with kcal/P/C/G columns. Remaining kcal as a 48 px number with a stacked macro bar, a fixed "Aggiungi cibo" action bar above the bottom nav, full-screen search as a table, week as kcal-vs-target rows; desktop shows the week matrix (top navigation bar, Today panel fixed on the right).
- **[direction-c.html](direction-c.html) - C "Organica"**: warm paper tones, serif headings, very round shapes. Three concentric macro rings with kcal left in the centre, floating pill navigation with a raised [+], floating inset add sheet with a large round stepper, swipeable day cards for the week; desktop uses a slim icon rail and three columns.

Notes
- All three keep: 44 px minimum targets, visible focus outline, `aria-current` navigation, progress bars with `aria-valuetext`, text next to every graphic, `prefers-reduced-motion` and forced-colors rules.
- Shown states are the populated ones; empty/loading/error states are specified in `../07-ux-ui-redesign.md` and `../08-design-system.md`, not drawn.
- The mockups are static: steppers, sheets, tabs and the day strip are not interactive.
- Desktop frames differ per direction on purpose (A and C: Today, B: Week plan); a phone/desktop pair for every screen is left for the chosen direction.
