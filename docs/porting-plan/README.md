# Nutreek porting plan: index

Project: full rewrite of Nutreek (Go nutrition tracker) in Rust, decided by the owner on 2026-12-22 (`15`). Feature parity is mandatory before cutover, and the Go app, at the commit pinned in `oracle/README.md`, stays the oracle.

**`15` wins.** `03` is the study of an earlier choice of language, kept as history. `04`, `05` and `11` were rewritten for Rust on 2026-12-22, the others adapted. Where one of them still disagrees with `15`, follow `15`.

Progress: P00 (audit) and P01 (specs, contracts, oracle tooling) are done, P02 (decision freeze) is in progress. No Rust code exists yet. Numbers marked unverified in the documents are still unverified.

## Reading order

1. `15` (the decision and the stack).
2. `01` and `02` (what exists), then `specs/` (how it behaves).
3. `12` (order of work), `13` (risks) and `14` (what the owner must decide).
4. `04` to `11` as needed per phase, read together with `15`.

## Index

| Doc | Content | Status |
|-----|---------|--------|
| `01-current-state-audit.md` | Audit of the Go app: architecture, data, HTTP/UI, defects (DEF-xx), unverified items (U-xx) | input, done |
| `02-feature-inventory.md` | 50 features (F-001..F-050), business rules (R-01..R-39), priorities | input, done |
| `audit/` (`domain.md`, `database.md`, `http-ui.md`) | Raw audit notes the two documents above are built from | input, done |
| `specs/` | Behaviour specs of the Go app at the oracle commit, state of the U-xx list, errata of this plan | done (P01) |
| `03-rattle-feasibility.md` | Study of the language considered before | closed: Rust decision, 2026-12-22; kept as a record |
| `04-target-architecture.md` | Decisions D-nn, crates, trust boundaries, contract with the Go app, assumptions A-nn, deployment, milestones M0-M7, P04 checks | draft, rewritten for Rust 2026-12-22 |
| `05-formal-verification-strategy.md` | Domain core and correctness (the file keeps its old name; no formal proofs): guarantees per rule family and how each is checked, numbers against the oracle | draft, rewritten for Rust 2026-12-22 |
| `06-performance-strategy.md` | Baseline first, scenarios SC-01..SC-20, hypotheses H-Pn, thresholds set after the baseline | draft |
| `07-ux-ui-redesign.md` | Information architecture, flows, PWA, accessibility gates, owner questions on design | draft |
| `08-design-system.md` | Tokens, components, dark mode, budgets | draft |
| `mockups/` | Three visual directions as static HTML (`direction-a/b/c.html`), `direction-a-household.html` (A, household view), the direction A page set (`a-add-flow`, `a-food-recipes`, `a-plan-shopping`, `a-progress-profile`, `a-account-settings`, `a-auth-admin`) and their `README.md` | A "Calma" chosen 2026-12-20 (OQ-10); B and C kept for reference |
| `09-data-migration.md` | Same SQLite file used in place (decided 2026-12-20): mandatory backup, forward-only migrations under the one Phase A rule (s2.3), compat window; `nutreek-migrate`, gates, cutover runbook, rollback tiers R0-R3; fresh-file import (Option E) kept as fallback only | draft |
| `10-testing-and-parity.md` | Test classes, oracle freeze, differential and DOM comparison, configuration profiles, migration tests, definition of done | draft |
| `11-security-and-reliability.md` | Threat model, hardening, secrets, backups, crash recovery, supply chain, updates, security questions | draft, rewritten for Rust 2026-12-22 |
| `12-implementation-roadmap.md` | Phases P00-P21 (P04a = walking skeleton, P04b = spikes, P13a = outbound base before auth, P20 = redesign after cutover, P21 = Phase B data hardening, by default before P20), dependency graph, sizes, mapping to M0-M7 | draft, adapted to Rust |
| `13-risk-register.md` | 50 risks (technical, functional, project), 15 of them closed by the Rust decision | draft, adapted to Rust |
| `14-open-questions.md` | 62 decisions and experiments, 9 of them closed by the Rust decision | draft, adapted to Rust |
| `15-decision-rust.md` | The decision: reasons, what stays, what goes, stack, code layout, early checks, arm64, proxy, branch name | decided 2026-12-22 |

Outside this folder: `contract/` (routes and deviation register), `oracle/` (pin, vectors, smoke test, census), `perf/gen` (synthetic dataset).

## Cross-document rules

- Ids: `F-` features, `R-` rules, `DEF-`/`U-` audit defects and unknowns, `D-` decisions (04), `A-` assumptions (04 s6), `S` checks of 04 s9 (mapped there to the six checks of `15`), `S-T` spikes of 10 (S-T3 to S-T5 still to do), `SC-` scenarios, `H-P` hypotheses, `DV-` deviations, `Q-M`/`Q-S` older owner questions (09, 11), `P`/`MS-` phases and milestones (12), `RK-` risks (13), `OQ-` open questions (14). Ids are never reused: a closed entry keeps its number.
- **One rule for schema changes before the compatibility window closes:** `09` s2.3. **One deviation register:** `contract/deviations.md`.
- Owner decisions in force: Rust (2026-12-22, `15`); amd64 and arm64 images (OQ-01); no mandatory reverse proxy (OQ-03); integration branch `feat/rust-rewrite` (OQ-57); direction A "Calma" (OQ-10); parity UI first, redesign after cutover (OQ-09); SQLite, same database file in place (OQ-40, OQ-41).
