# Check 3: floating point equals the oracle

**Verdict: yes, bit for bit, no deviation to sign.**

## Evidence
- `cargo test -p nutreek-domain --test oracle_vectors`: the 38 numeric functions of `oracle/gen`, compared as bit patterns (any NaN equals any NaN). Seven functions of `gen` have no floating-point result; the test lists them and fails if a new one is in neither list.
- 861 committed vectors; also 185,491 from `--seed 1 --n 5000` and a second seed, run by hand. CI makes 1000 cases for each function.

- Not compared: `macros.Grams` without an ingredient (the types do not allow it); the vectors whose answer is an error, with the class of the error; the texts of an OFF product (code, name, brand, quantity, image); the fields of a replacement other than the id, `SameCategory` and the numbers; the labels of the macro bars; the planner's `DayOfWeek`.

## What P06 must do
- In the JSON of OFF a `null` is Go's empty value, at any depth; serde refuses it for a text or a map. Keep `or_default` of `off.rs` on every such field that is added.
- **Never read a number with serde_json's own parser**: it is 1 unit in the last place off on 15.845814501597575. Use `RawValue` with `str::parse`, as `off.rs` does, or the feature `float_roundtrip`. A deliberate return to the default fails the test.
- No `mul_add`, and keep Go's order of operations: the tests show equality, not that the order is free.
- `math.Max` and `math.Min` keep a NaN, `f64::max` drops it: use `float.rs`.
- Only what these functions need is ported; the seven others and the rules without vectors are still P06.

## Deviations
None. The oracle is Go on **amd64**: on arm64 Go may fuse a multiplication and an addition, Rust does not, so Rust on arm64 equals Go on amd64.

Only CI can prove the arm64 half (CI makes the vectors with the amd64 generator under QEMU). These notes were written on Windows, amd64, MSVC, without Docker.
