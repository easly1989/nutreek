# Check 4: Go's random sequence

**Verdict: reproduced exactly. OQ-34 can be answered "the same plans as Go".**

## Evidence
- `nutreek-domain/src/go_rand.rs` ports `math/rand` v1 (seed, `Int31n`, `Perm`); `planner.rs` ports the generator.
- `seeded_plans_match_the_oracle` checks the seeded vectors of `oracle/gen`, committed and generated.
- `long_permutations` checks `Perm(1000)` for five seeds, negative ones and one with a refused draw included, against values from Go. A deliberate mistake in the shuffle fails both.

## What P06 and P07 must do
- The seed is the Unix time of the Monday at **UTC** midnight (R-13), whatever the zone of the server.
- Candidates must reach the generator in Go's order: the shuffle moves positions, so another `ORDER BY` gives another plan.
- The table of 607 numbers is copied from Go under its BSD licence (text in `go_rand_table.rs`). The binary and the image must carry that notice by the release (P18).

## Decision for the owner
OQ-34: keep exact equality (recommended: it is done and small), or test the invariants only.

Only CI can prove the arm64 half. These notes were written on Windows, amd64, MSVC, without Docker.
