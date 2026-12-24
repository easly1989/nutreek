# 15. Decision: the rewrite is in Rust

**Decided by the owner on 2026-12-22: Rust only.** This replaces the premise of documents 03 to 14 ("full rewrite in Rattle"). Where an older text still disagrees with this page, this page wins.

## Why

Rattle is published as a research preview: not maintained, not accepting contributions, not security audited, not for production use (`03`, section 1.1). Nutreek holds password hashes, passkeys, TOTP secrets and SSO tokens. A rewrite must not depend on a language that may never become usable for that, so no part of it uses Rattle or AnTT. `03` stays as the record of the study.

## What stays

- Feature parity with the Go app before it is replaced; one change at a time; redesign after cutover (OQ-09, OQ-10).
- The same SQLite file, taken over in place (OQ-40, OQ-41).
- The oracle at a pinned commit (`oracle/README.md`), the route contract, the specs, the deviation register, the synthetic dataset and the census from P01. None of them depends on the language of the new app.

## What goes

Proofs and contracts checked by AnTT, the FFI axiom register, the `nt-tls` and `nt-native` helper services and their sockets, the toolchain fork, the x86-64-v3 CPU requirement. Correctness comes from types, golden vectors against the oracle, property tests and the parity harness.

## Stack

Choices made at plan stage, cheap to change until P04 confirms them.

| Need | Choice |
|---|---|
| Toolchain | stable Rust, pinned in `rust-toolchain.toml` |
| HTTP | `axum` on `tokio`, `tower` layers |
| Outbound HTTP and TLS | `reqwest` on `rustls` |
| Time zones | `jiff` |
| Database | `rusqlite` with bundled SQLite (FTS5), hand-written SQL |
| Templates | `askama`, keeping the current DOM, HTMX and Tailwind 3.4.17 |
| Passwords and second factor | `bcrypt` (cost 12), `totp-rs`, `passkey-auth` (owner, 2026-12-22; `spikes/passkeys.md`) |
| SSO, mail, push | `openidconnect`, `lettre`, `web-push-native` |
| Sealed store tokens | `aes-gcm`, same stored format as Go |
| Images | `image`, `kamadak-exif` |
| Build | static musl binary, distroless image |
| CI | `cargo fmt`, `clippy -D warnings`, `cargo test`, `cargo deny` |

## Code layout

A Cargo workspace in `rust/`, beside the Go code until cutover, so the oracle stays buildable:

- `nutreek-domain`: pure rules (nutrition, portions, planner, parsers of user text). No I/O, `#![forbid(unsafe_code)]`.
- `nutreek-store`: SQLite repositories.
- `nutreek-web`: routes, middleware, templates.
- `nutreek`: the binary and its configuration, with the same `NUTREEK_*` variables.

## To verify early (P04)

1. Passkeys stored by `go-webauthn` can be read and used in Rust (done: `spikes/passkeys.md`).
2. `askama` reproduces the DOM of the Go pages closely enough for the comparison of `10`.
3. Floating point results match the oracle bit for bit on the golden vectors.
4. Go's random sequence, where a result depends on it (OQ-34).
5. `rusqlite` opens a copy of a real database, and the Go app can still open it afterwards.
6. `web-push` and `openidconnect` work with the stored keys and the current provider settings.

## Also decided by the owner on 2026-12-22

- **arm64 comes back** (reverses OQ-01): the release image stays `linux/amd64` and `linux/arm64`, as the Go image is today. It had been dropped because Rattle was x86-64 only.
- **No mandatory reverse proxy** (OQ-03): the app behaves as the Go app and also serves a bare port. DV-14 is withdrawn.
- **The integration branch is `feat/rust-rewrite`**, formerly `feat/rattle-rewrite`.
