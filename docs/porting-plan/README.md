# Nutreek porting plan: index

Project: full rewrite of Nutreek (Go nutrition tracker) in Rattle + AnTT. The owner chose this on purpose and accepts the FFI and toolchain risk. Feature parity is mandatory before cutover, and the Go app stays the oracle.

Status of every document below: **draft, needs review**. Nothing described here has been built or compiled. Numbers marked unverified in the documents are still unverified.

## Reading order

1. `01` and `02` (what exists), then `03` (what Rattle can do).
2. `04` (the design), `05` (what is proved), `11` (security) for the architecture picture.
3. `12` (order of work), `13` (risks) and `14` (what the owner must decide).
4. `06`, `07`, `08`, `09`, `10` as needed per phase.

## Index

| Doc | Content | Where | Status |
|-----|---------|-------|--------|
| `01-current-state-audit.md` | Audit of the Go app: architecture, data, HTTP/UI, defects (DEF-xx), unverified items (U-xx) | audit worktree (`hermes-porting-audit`), read-only | draft |
| `02-feature-inventory.md` | 50 features (F-001..F-050), business rules (R-01..R-39), priorities | audit worktree, read-only | draft |
| `audit/` (`domain.md`, `database.md`, `http-ui.md`) | Raw audit notes the two documents above are built from | audit worktree, read-only | draft |
| `03-rattle-feasibility.md` | What Rattle/AnTT is, what std offers (no process spawning, no TLS/HTTP/SQLite), options A-C, spikes S1-S9 | rattle worktree (`hermes-porting-rattle`), read-only | draft |
| `04-target-architecture.md` | Premise, platform facts, decisions D-01..D-18 (including helper services under the supervisor), crates, trust boundaries, assumptions A-01..A-19, deployment, milestones M0-M7 | here | draft, patched for D-18 |
| `05-formal-verification-strategy.md` | What gets proved, tested or assumed; rule families; FFI axiom register; float and numeric oracle rules | here | draft, patched for D-18 |
| `06-performance-strategy.md` | Baseline first, scenarios SC-01..SC-20, hypotheses H-P1..H-P9, optimisation candidates (all unverified), thresholds set after the baseline | here | draft, patched for D-18 |
| `07-ux-ui-redesign.md` | Information architecture, flows, PWA, accessibility gates, owner questions on design | here | draft |
| `08-design-system.md` | Tokens, components, dark mode, budgets | here | draft |
| `mockups/` | Three visual directions as static HTML (`direction-a/b/c.html`) and their `README.md` | here | draft, owner to choose (OQ-10) |
| `09-data-migration.md` | Export/import into a fresh file (Option E), `nutreek-migrate`, gates, cutover runbook, rollback tiers R0-R3 | here | draft, patched for D-18 |
| `10-testing-and-parity.md` | Test classes, oracle freeze, differential and DOM comparison, FX suites (including FX-helper), deviation register, definition of done | here | draft, patched for D-18 |
| `11-security-and-reliability.md` | Threat model, hardening, secrets, backups, crash recovery, supply chain, updates, security questions | here | draft, patched for D-18 |
| `12-implementation-roadmap.md` | Phases P00-P19, showcase PoC (MS-0), dependency graph, sizes, mapping to M0-M7 | here | draft, new |
| `13-risk-register.md` | 50 risks (technical, functional, project) with mitigation and owner decision flag | here | draft, new |
| `14-open-questions.md` | 56 deduplicated decisions and experiments, with options, recommendation and blocked phase | here | draft, new |

## Cross-document rules

- **Helpers are not child processes.** Rattle `std::process` has only `abort`, `exit`, `id` and `ExitCode`. `nt-tls` and `nt-native` are sibling services started by the container supervisor (compose services, or a small s6 init in one container), reached over Unix domain sockets with a framed protocol; health checks and restart policy belong to the supervisor. Canonical text: `04` D-18; related items: `04` A-19, `10` FX-helper, `11` s6.2 and s8.1, `12` P04 and P13, `13` RK-13, `14` OQ-04.
- Ids: `F-` features, `R-` rules, `DEF-`/`U-` audit defects and unknowns, `D-` decisions (04), `A-` assumptions (04, 05), `S`/`S-T` spikes, `SC-` scenarios, `H-P` hypotheses, `DV-` deviations (10), `Q-M`/`Q-S` older owner questions (09, 11), `P`/`MS-` phases and milestones (12), `RK-` risks (13), `OQ-` open questions (14).
- Known inconsistencies still to reconcile in review are listed in `13` RK-39 and `14` OQ-23, OQ-36, OQ-40, OQ-51, OQ-52.
