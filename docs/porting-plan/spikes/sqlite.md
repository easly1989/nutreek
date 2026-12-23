# Check 5: rusqlite on a database of the Go app

**Verdict: yes, in both directions**, on a `perf/gen` file (57 migrations). **A copy of a real database (OQ-02) passed on 2026-12-23** with `cargo run -p nutreek-store --example roundtrip -- probe <copy>` from `rust/`; the Go app (054095b) then started cleanly on a copy that Rust had written, and the integrity checks passed. The copy must be at migration 57: if it comes from an older release, start the current Go app on it first.

## Evidence
`python3 rust/roundtrip.py`:
1. Rust opens the file: `integrity_check`, `foreign_key_check` and the FTS5 `integrity-check` against the content are clean.
2. Rust writes: a product inserted, one renamed and one deleted (through the FTS triggers), a weight with all its digits and an emoji, water, a recipe.
3. The Go app opens the file, shows those rows, and gives **the same products in the same order** as Rust for 14 searches (accents, apostrophe, prefixes).
4. Go writes; Rust reads it and repeats the checks.

## What P07 must do
- `rust/.cargo/config.toml` compiles SQLite with `DQS=0` and without extensions (09 s1.1). Cargo reads it only when it is started inside `rust/`, so the **start-up check must refuse** a binary without them, as the example does.
- Set `foreign_keys`, `busy_timeout`, WAL and `synchronous=NORMAL` on every connection, as Go's DSN does. Take write transactions with `BEGIN IMMEDIATE`.
- Write dates as Go does: `YYYY-MM-DD` for days.

## Deviations
None to decide.

Only CI can prove the arm64 half, and the round trip with the **pinned image** (here Go was built from this tree, whose code outside `internal/web` is that of the pin apart from a test). These notes were written on Windows, amd64, MSVC, without Docker.
