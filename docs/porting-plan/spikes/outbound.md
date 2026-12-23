# Spike: push, single sign-on and mail through one guarded client (P04b check 6, S7)

Code: `rust/spikes/outbound/`. Run: `cargo test` there (needs `go` on the PATH). CI: `.github/workflows/spike-outbound.yml`.

## Verdict

**Yes, with one crate changed.** `openidconnect`, `lettre` and `reqwest` work through one egress module. `web-push` does not fit; `web-push-native` replaces it.

| Need | Crate | Result |
|---|---|---|
| Push | `web-push` 0.11 | **no**: its encryption crate (`ece`) always brings OpenSSL, with no switch to leave it out; still on `http` 0.2 |
| Push | `web-push-native` 0.6, without its `vapid` feature | **works**, pure Rust. The VAPID token is signed with `p256` (about 20 lines), because the crate leaves the port out of `aud` and ties the token's life to the TTL |
| Sign-in | `openidconnect` 4.1, without its own HTTP client | **works**, except ES512 |
| Mail | `lettre` 0.11 with `AsyncSmtpConnection` | **works**. `AsyncSmtpTransport` does not: it resolves the name by itself |
| HTTP, TLS | `reqwest` 0.13, `rustls` 0.23 on `aws-lc-rs` | **works**. `rustls` marks its `ring` provider as deprecated (no post-quantum key exchange) |

## Evidence

| Question | Tests | What they show |
|---|---|---|
| (a) push | `tests/push.rs` | VAPID pair made by the library of the Go app and a device in the stored format, new on each run; the message is decrypted with a function first checked on the RFC 8291 example; the signature is verified by another library with the stored public key; headers, 4096-byte body and "device gone" answers as Go |
| (b) sign-in | `tests/oidc.rs` | the cases of `internal/sso/sso_test.go`, plus `client_secret_post`, no usable algorithm list, two keys without `kid`, signed userinfo, issuer with a final slash, several audiences; nine algorithms pass; HS256, `none` and unlisted ones are refused |
| (c) mail | `tests/mail.rs` | `starttls`, `tls`, `none`; no fallback to clear text; no password on a clear connection except to the same machine; wrong or unknown certificate refused |
| (d) guard | `tests/egress.rs`, `tests/proxy.rs` | address list of `main` after easly1989/nutreek#394; one lookup per connection, and the connection goes to the checked address; redirects checked; the name is kept for TLS and `Host`; `HTTPS_PROXY` never used for public-only destinations |

Static musl: the amd64 tests were cross-built on the development PC (Windows, with zig as C compiler) and are static files. **Only CI can show** that they run, that arm64 builds, and that both build in the Alpine image of `rust/Dockerfile`. That job has not run yet. `aws-lc-rs` compiles C code; from its build script, a C compiler and `musl-dev`, which that image already has, are enough (no CMake). No real push service, provider or mail server was contacted.

## What P13 must do

1. Check addresses in **two** places: `reqwest` does not call its resolver when the host is already an address, in the first URL or in a redirect. Keep the `reqwest` client private to the module.
2. Give `lettre` the checked addresses, never the name. Refuse the login on a clear connection ourselves: `lettre` does not.
3. Call `.no_proxy()` for the public-only destinations. Remove the URL from errors: a push endpoint is a secret.
4. Pad push messages: `web-push-native` does not, so their length would show. Spaces after the JSON do it, and the service worker ignores them (`event.data.json()`, `internal/app/pwa_handlers.go:104`).
5. Still to add: the warning for private operator hosts, size limits per destination, HTTP/2 (Go uses it for recipes and sign-in).

`rust/deny.toml` needs the licences `ISC`, `0BSD` and `CDLA-Permissive-2.0` (the last is not in the Linux build), and an exception for RUSTSEC-2023-0071 (below).

## What P10 must do

1. Set the allowed algorithms from the provider's list, without HMAC and `none`; RS256 if nothing is left. Left alone, the crate accepts only RS256.
2. Read the discovery document ourselves: the crate refuses one without an algorithm list, where Go assumes RS256.
3. Try the client secret in the header, then in the form, as Go does. The crate tries only the header, which would lock out clients registered as `client_secret_post`. Try again only when the server refused.
4. Reload the keys: the crate never does. The spike reads them at each sign-in. Try every key that fits: the crate refuses a token without `kid` when two do.
5. Accept other audiences beside ours, as Go. Turn on `accept-rfc3339-timestamps`.
6. Check signed userinfo ourselves, as Go: any asymmetric algorithm, no issuer or audience. The crate allows only RS256 there.

## Decisions

The owner accepted all five on 2026-12-22.

| # | Difference from Go | Decided |
|---|---|---|
| 1 | `web-push-native` instead of `web-push` | yes |
| 2 | **ES512** tokens cannot be verified: 9 of the 10 algorithms of `04` D-05. A provider that signs with ES512 stops working | accepted; P10 documents it |
| 3 | `openidconnect` needs `rsa` 0.9, which has a known timing weakness (RUSTSEC-2023-0071). It concerns private keys; we only verify with public ones | exception in `cargo deny`, for this use only, with the three licences above |
| 4 | With a proxy in the environment, the library also sends operator hosts on `localhost` through it, and reads `ALL_PROXY`. Go does neither | P13 copies Go's rule |
| 5 | A name with one private address among public ones is refused; Go tries the others | refuse, as `04` D-04 says |
