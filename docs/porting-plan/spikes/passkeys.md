# P04b check 1: Go passkeys in Rust

## Verdict

**No, not for every algorithm.** The stored format is no obstacle: key, counter, flags and user handle all read back. But `webauthn-rs` 0.6.3 verifies only three of the ten algorithms the Go app accepts. The owner chose `passkey-auth` (last section).

| Passkey made by the Go app | `webauthn-rs` 0.6.3 | `passkey-auth` 0.3.2 |
|---|---|---|
| ES256, ES384, RS256 (2048 bits) | signs in | signs in |
| RS256 (3072 bits) | refused while reading the key: the CBOR converter takes only 2048 bits (its signature check has no such limit in the source; not tried) | signs in |
| ES512 | converts, then every signature is refused | signs in |
| EdDSA | refused: not implemented | signs in |
| RS384, RS512, PS256, PS384, PS512 | refused: key not read | signs in |
| RS256 under 2048 or over 4096 bits | refused: key not read | **refused** |
| PS256 with a salt longer than the hash | refused: key not read | **refused** |

**Small deviation from Go:** Go accepts the last two rows (tested with 1024 and 4352 bits), `passkey-auth` does not. By its source the RSA limits are 2048-4096 bits for RS256 and 2048-8192 for the other RSA algorithms, and PS384 and PS512 also want a salt as long as the hash, as RFC 8230 requires. Such a passkey must be added again.

The `main` branch of `webauthn-rs` had the same gaps on 2026-12-22. Its 0.5 line needs OpenSSL and has no RS384, RS512 or PS* either.

**Static musl build:** neither library uses OpenSSL or any C code (`cargo tree --target all -e no-dev -i cc` finds nothing; without `-e no-dev` it finds the SQLite of the test). A program with both links from Windows into a static x86_64 musl binary. Running it, and the arm64 build, are proved only by the CI job.

## Evidence

Run again with `cargo test -- --nocapture` in `rust/spikes/passkeys` (needs Go), or the workflow `spike-passkeys.yml`, which runs the same test inside a static musl binary on amd64 and arm64.

- `internal/app/passkey_spike_test.go` (build tag `spike`) is the virtual authenticator. For each algorithm it adds a passkey and signs in once through the app's real routes, so Go accepts all of them and the row is one a sign-in has rewritten. It then copies the SQLite file. Keys are synthetic and never written.
- `rust/spikes/passkeys` makes the challenge, reads the `passkeys` table, converts the row and checks the answers. Where a library supports the algorithm: eight sign-ins with a rising counter, or with a counter that stays 0 (a synced passkey), are accepted, and so is the synced passkey when it is no longer backed up; an old counter, a changed backup eligibility and another key's signature are refused, each with its own error.
- `passkey-auth` also refuses, each with its error: a wrong challenge, origin or RP ID, no user verification, no user presence, a missing or wrong user handle.
- The refusals of `webauthn-rs` are asserted by name: a version that supports more turns the test red.

Not covered: a real authenticator, and adding a passkey in Rust (P10 tests it with an authenticator in software).

## What P10 must do

1. **Convert** as in `src/lib.rs`: `publicKey` is padded standard base64 of the COSE key, the backup flags come from `flags`, the counter from the `sign_count` column (the JSON leaves out a zero).
2. **Find the account itself**: row by credential id, then compare the user handle byte for byte. The lookup of `webauthn-rs` accepts only a UUID, and Go handles are 32 random bytes. For the same reason its `start_passkey_registration` cannot add a passkey to an existing account; `webauthn-rs-core`, which its authors advise against using directly, can.
3. **Keep the Go JSON** while a return to Go is possible: change only the flags and `signCount` in `credential`, and keep the conditional `UPDATE` of `db/passkeys.go`, which stops two sign-ins with the same count. A passkey added in Rust must be written in the same JSON shape, or Go cannot use it after a return.
4. **With `passkey-auth`**: set `require_user_verification(true)`, `require_user_handle(true)` and `authenticator_attachment(Attachment::Any)`: by default the first two are off and only the device's own authenticator is offered. Put the handle of the row found in the state's `user_handle` before finishing, or a wrong one is not noticed. Enable the features of the spike's `Cargo.toml` and their `allow_*` switches, change `residentKey` from `preferred` to `required`, and test registration: it reads only the attestation formats `none`, `packed` and `fido-u2f`.

## Decision

**The owner chose `passkey-auth` on 2026-12-22.** All ten algorithms of `04` keep working, except the rare RSA key sizes and the PSS salt length named above, which Go accepts and the library refuses. The library is young, has one maintainer and no outside audit that we know of, and it decides who signs in.

So P10 pins the exact version (0.3.2 was tested) and reviews its source before using it, and again at every upgrade. The spike test keeps both libraries and can be run again.

## Source review of 0.3.2 (2026-12-25)

**Verdict: use with conditions.** All of these hold in `rust/crates/nutreek-web/src/auth/passkeys.rs`:

1. User verification and a user handle are required, any authenticator may be used, every algorithm of the features is switched on, and base64 is strict (`passkey.js` sends it without padding).
2. The origin is that of the parsed base URL and the RP ID is its host name: a path, upper case and `:443` do not count.
3. The state of a ceremony stays on the server, one for signing in and one for adding, and is removed before its answer is checked, whether that is right or not. The library makes the challenge.
4. Adding: `resident_key` is set to `required`. The library never looks at whose registration it is: the account and its handle are compared first. Known passkeys are excluded, the id and the key come from what the library returns, and the row is inserted, never replaced.
5. Signing in: no list of passkeys goes out. The row is found by credential id, its handle goes into the state, and the count and both backup flags are given. The account is that of the row. A conditional `UPDATE` that changes nothing is a refusal.
6. The client gets one generic error: those of the library carry text of the client and the expected origin, and go only to the log. No `panic = "abort"`.
7. The version is pinned. `p521` stays at 0.14.1 or later and `ecdsa` at 0.17.1 or later; `rust/deny.toml` refuses older ones, and `cargo deny` runs in CI.

An attestation the library cannot read is refused (DV-95). None is asked for, and the AAGUID decides nothing.

**Not checked:** nothing was run, the crate was not compared with its repository, and the arithmetic of the curves and big numbers and most dependencies were not read.
