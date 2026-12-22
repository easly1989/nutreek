# 03 - Rattle / AnTT feasibility for rewriting Nutreek

> **Historical study, superseded by [15-decision-rust.md](15-decision-rust.md) (2026-12-22):** the rewrite is in Rust and uses no part of Rattle or AnTT. The text below is kept as it was.

**STATUS: complete assessment from the public repository `github.com/anthropics/rattle`, commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` ("Initial release", 2026-12-17). Read only: no compiler was built or run.**

## 0. Provenance and conventions

Sources: files of that commit, cited by their path in the repository. A bare `README.md` is the one at its root, and `std/` and `core/` stand for `rattle/library/std/` and `rattle/library/core/`. The documents read are:

- `README.md`, `rattle/README.md`, `rattle/library/std/README.md`, `rattle/compiler/backend/abi/ffi/README.md`, `rattle/examples/zlib/README.md`
- `rattle/docs/`: `GUIDE.md`, `REFERENCE.md`, `BY_HAND.md`, `THREAT_MODEL.md`, `THREAT_MODEL_DETAILS.md`
- the "Trusted base" section of `antt/README.md`

Source was read where a row depends on it: `rattle/library/std/src` (`net`, `os`, `collections/hash_map/random_state.rt`) and `rattle/examples/zlib`. Some files there, such as `net/tcp.rt` and `os/unix/net.rt`, are symbolic links into `rattle/library/third_party/rust/std`, so a search that doesn't follow links has to cover that folder too.

"No code for X" below means that a search of every `.rt` and `.rs` file under `rattle/` at that commit found none. Many folders of `rattle/third_party` (`json`, `sha2`, `serde_json`, `chrono` and others) hold only a license, so their names are not evidence of a library. `rattle/NOTICE` mentions ports of base64, hex, regex and sha2, as the origin of some compiler tests, and says the SHA-256 definitions in `logic/semantics` were first written after reading the sha2 port: the ports themselves are not in the tree. Files that were not opened are listed as such in section 5.

Claims about Nutreek come from the Go code in this repository.

Rating scale (applies to section 2):

- **GREEN**: present in `std`/`core`, usable today.
- **YELLOW**: missing or only partly there, but there is a path of effort L or less that links no foreign code into the binary.
- **RED**: no such path. What is left is an XL port, FFI whose contracts are axioms, or a helper process that Nutreek's deployments don't have today.

Two rules keep the rows comparable. A helper outside the process counts for YELLOW only if Nutreek already supports it: a TLS reverse proxy (`X-Forwarded-Proto` in `internal/app/middleware.go`), an SMTP relay (`NUTREEK_SMTP_TLS=none`) and store plugins reached by URL do, while an egress proxy or an image sidecar doesn't. And a row is rated on its own work: rows that it depends on are named, not inherited.

Effort: S = under 1 week, M = 1-4 weeks, L = 1-3 months, XL = over 3 months, for one engineer who already knows Rattle (**inference**; nothing in the repo gives estimates).

## 1. What Rattle and AnTT are today

### 1.1 Maturity and status

- "Research preview. Not maintained and not accepting contributions." (`README.md`)
- "Rattle is not security audited, so it should not be used for deployment or verification of untrusted or malicious code." (`README.md`)
- "AnTT and Rattle both have known holes, and there may be more. Please do not use either for production use cases." (`README.md`, "Security considerations")
- The repo is 3 artifacts: `rattle/` (language, compiler, program logic, std, examples), `antt/` (proof assistant), `x86-model/` (Lean + AnTT model of x86 and Linux processes). (`README.md`)
- Consequence for Nutreek: Nutreek holds password hashes, passkeys, TOTP secrets and SSO tokens. The authors' own policy excludes this use. Any fix has to be forked, because upstream accepts no contributions.

### 1.2 Platforms and toolchain

- Only x86-64 Linux, no glibc. "We currently only support x86-64 Linux with no glibc." (`README.md`, open questions; `rattle/README.md`, Limitations)
- Verified executables assume an x86-64-v3 processor and a kernel that behaves as Linux 6.18 intends. (`rattle/docs/THREAT_MODEL.md`, "The machine")
- Build host: x86-64 Linux with AVX2, 16 GiB RAM, about 10 GB disk, network, gcc, Bazelisk as `bazel`. (`rattle/README.md`, Getting started)
- No prebuilt compiler is mentioned. Building from source takes 4-6 hours on 12 cores with 32 GiB RAM and needs rustup, Bash 4.4+ and coreutils 8.31+. (`rattle/README.md`, Building from source) Whether prebuilt binaries are published was not checked.
- Build tool is Bazel (rules `rattle_library`, `rattle_binary`, `rattle_exports`, `rattle_join`). There is also a Bazel-free `rattle build --unproved` for fast iteration, with no guarantees. (`rattle/docs/GUIDE.md`, "Setting up a crate"; `rattle/README.md`)
- No package manager and no registry. "Rattle currently assumes a monorepo-like setup driven by Bazel and doesn't provide any package registry." Also no procedural macros and no build scripts. (`README.md`, open questions; `rattle/docs/GUIDE.md`, "What is missing")
- Use from an outside project goes through a Bazel module (`rattle/tests/outside`, per `rattle/README.md`). For Nutreek (Go modules) this means a second build system.
- Windows (the dev host here) is not a target. Dev work would need WSL2 or a Linux container. WSL2 working is **inference**, untested.
- Cost of proofs: the first build checks the logic and std in about 5 minutes on 12 cores. A build re-verifies the whole crate after each edit. `bazel run //PKG:NAME.dev` is incremental. (`rattle/README.md`; `rattle/docs/GUIDE.md`)

### 1.3 Compiler pipeline and backend

- Surface Rattle -> front end (**trusted**) -> MIR (fully defined formal semantics) -> borrow checker (Polonius-style) and proof generator -> AnTT checks proofs -> verified backends -> x86-64 Linux ELF. (`README.md`, Overview; `rattle/README.md`, How it works)
- Contracts (`requires`/`ensures`, written in AnTT) become proof obligations over MIR. The compiler discharges routine ones from the borrow checker, and the rest go to a tactic or a handwritten proof. (`rattle/README.md`)
- Backend theorem: carries proofs from MIR to bytes for programs **without foreign code**. (`rattle/README.md`)
- The compiler is written in Rattle and bootstraps from AnTT: AnTT is built with Cargo (Rust), runs a small reference compiler, then the compiler rebuilds itself and two O3 builds must match byte for byte. (`rattle/README.md`, Bootstrapping)
- The final `rattle` executable is **not** verified. It statically links AnTT and musl. (`README.md`)
- Debug info: function names only, no line or unwind tables. (`rattle/docs/GUIDE.md`, "What is missing")

### 1.4 Language

- Rust-like: structs, enums, pattern matching, generics, traits, closures, `async`. Single ownership with `&` and `&mut`. (`rattle/docs/GUIDE.md`)
- Ownership is **linear by default**. A value must be consumed exactly once unless the type implements `Drop` (affine) or `Copy`. Generic `T` is linear unless bounded by `T: Drop`. (`rattle/docs/GUIDE.md`, "Types are linear unless they implement Drop")
- Error handling: `Option`/`Result` exist. **A panic aborts the process** (SIGILL, no unwinding, no destructors). `catch_unwind` never returns `Err`. A stack overflow kills the process silently with SIGTRAP. (`rattle/docs/GUIDE.md`, "Panics abort"; `rattle/library/std/README.md`)
- Arithmetic, indexing and casts create proof obligations. There are no runtime overflow checks. The Rust dialect (`#![dialect(Rust)]` or `.rs` files) turns them back into panics and gives memory-safety proofs with no manual effort. (`rattle/docs/GUIDE.md`, "Starting without proofs")
- Contract kinds: none (no UB, may panic or loop), `requires`, `ensures`, `#[never_panics]`, `#[total]` (terminates; "a system call may block, so total code does no IO"), `#[unconfined]` (may exit and do any IO). (`rattle/docs/GUIDE.md`)
- **Effect on servers:** a `main` that prints must be `unconfined`, so it "can't be total or have an `ensures`". (`rattle/docs/GUIDE.md`) A server can be memory-safe, but its top level can't carry a functional contract. Proofs are about pure or `io`-claimed functions underneath it.
- Missing language features: `static mut`, `union`, `repr(packed)`, `repr(C)` on enums, `asm!`, `core::arch`, `include_bytes!`, proc macros, build scripts. (`rattle/docs/GUIDE.md`; `rattle/docs/REFERENCE.md`)
- Floats: arithmetic must be proved NaN-free. `MaybeNan<f64>` allows NaN. (`rattle/docs/GUIDE.md`) Relevant to nutrition math.

### 1.5 Standard library modules actually present

Crates: `core`, `alloc`, `std`, `os`, `heap`, `arena`, `bump`, `access`, `global` (`rattle/README.md`, Layout). From `rattle/library/std/README.md`:

- Types and collections: `Arc`, `Rc`, `String`, `Vec`, `Box`, `HashMap`/`HashSet`, `BTreeMap`/`BTreeSet`, `BinaryHeap`, `VecDeque`, `LinkedList`, `Cow`, formatting (`format!`, `write!`; `{}` contracts for numbers, bool, char, str, String).
- IO: `io` (`Read`/`Write`/`BufRead`/`Seek`, vectored IO, `StdinSession`/`StdoutSession`), `fs` (`File`, `OpenOptions`, `ReadDir`, metadata, rename, create/remove dir, `fs::logged::Logged` for contract claims), `path`, `env`/`Args`.
- Concurrency: `thread` (`spawn`, `Builder`, scoped threads, `JoinHandle`, `thread_local!`), `sync` (`Mutex`, `RwLock`, `Condvar`, `Once`, `OnceLock`, `LazyLock`, `Barrier`, `KeyedMutex`, `Mutex<T, Leveled>` for proven deadlock freedom), `mpsc` (**only in the Rust dialect**), `task::Waker`.
- System: `time` (`Instant`, `SystemTime`, `Duration`, `sleep`), `signal::Signals` (7 signals), `process` (`id`, `exit`; **no `Command`**), `net` (below), `os::linux` (thin wrappers over **some** syscalls; no `mmap` or `io_uring`).
- Spec files match this list: `std/specs/System/{Fs,Io,Net,NetRanges,NetReading,Linux,Path,Env,Signals,Messages,...}.antt`, `std/proofs/System/Linux/Sockets.antt`, `std/proofs/System/Net/{Addresses,Ipv4,Ipv6,Parsing,Showing,...}.antt`, `Time.antt`, `Vectored`.
- `core`: UTF-8 and UTF-16 (`core/src/str/utf8.rt`, `core/src/char/utf16.rt`), `core/src/char/unicode.rt`, `core/src/third_party/unicode.rt`. Beyond ASCII, case mapping "promise[s] only to return" (`rattle/library/std/README.md`).
- Sockets (`std/src/net/tcp.rt`, `std/src/net/udp.rt`, `std/src/os/unix/net.rt`): `TcpListener` (`bind`, `accept`, `incoming`, `set_nonblocking`; a fixed backlog of 128), `TcpStream` (`connect`, `connect_timeout`, read and write timeouts, `shutdown`, `set_nodelay`), `UdpSocket`, `UnixListener`, `UnixStream` and `UnixDatagram`. `net::dns` is a resolver that reads `/etc/hosts` and `/etc/resolv.conf`.
- Event and entropy calls (`std/src/os/linux.rt`): `epoll_create1`, `epoll_ctl_add`/`_mod`/`_del`, `epoll_wait`, `epoll_pwait`, `poll`, `eventfd2`, `timerfd_create`/`_settime` and `getrandom`. They take raw descriptors and byte buffers. `RandomState` takes its keys from `getrandom` (`std/src/collections/hash_map/random_state.rt`), and so does the DNS resolver.
- Contracts of these are weak. A wrapper's contract "says only which call it made", and "nothing says that `poll` answers for each entry ... or that `recvfrom` gives a sender". Sockets need `unconfined` code. None of the five modules that std's `BUILD.bazel` lists as unproved is a network one. (`rattle/library/std/README.md`; `rattle/library/std/BUILD.bazel`)
- No code for: TLS, X.509, SQLite, HTTP, HMAC, SHA-1, AES, bcrypt, argon2, base64, CRC-32, ECDSA/EdDSA, a JSON parser library, PNG/JPEG, a tz database. There is no usable SHA-256 hash: the compiler holds only round and message-schedule steps (`rattle/compiler/interpreter/src/denotation/sha256.rt`, `rattle/compiler/backend/codegen/baseline/src/vector/sha256.rt`). DEFLATE exists, in both directions, only as the zlib **example** (`rattle/examples/zlib`).

### 1.6 Concurrency and async

- Threads are pthreads; a program ends via libc `exit`. (`rattle/compiler/backend/abi/ffi/README.md`) Proven deadlock freedom exists only for `Mutex<T, Leveled>`, and only if `main` is `#[total]`, which means no IO. (`rattle/docs/GUIDE.md`, "Threads")
- Plain `Mutex`, `Condvar`, `Once`, `mpsc` and stdout are proved memory-safe but **not** proved to wake. "A lost wake ... could hang it." (`rattle/docs/THREAT_MODEL_DETAILS.md`)
- `Condvar` has no timed wait in plain Rattle. The dialect's has one. `recv_timeout` needs an `unconfined` function. (`rattle/library/std/README.md`)
- `async fn`/blocks and pinned futures are language features. `Waker`, `Context` and `Poll` exist in `std::task`. std has the `epoll` calls but **no executor or reactor** over them. The only executors are test programs, such as the proved one of boxed futures in `rattle/tests/dialect/executor`, which does no network IO.
- Thread-spawn failure aborts, except through `Builder`. (`rattle/library/std/README.md`)

### 1.7 What is proved and what is trusted (TCB)

Guarantees for a verified build, if the TCB is correct (`rattle/docs/THREAT_MODEL.md`): no undefined behavior for any input and schedule; `main`'s contract holds; termination if `main` is total, no thread is starved and Linux answers. **Not** guaranteed: time, memory use, side channels (so no constant-time proofs), stack/heap/thread exhaustion (the backend theorem allows a stack overflow at any call, so a program that overflows immediately satisfies any contract), or what files end up holding.

Trusted base:

1. AnTT kernel, elaborator and cache. "No person has read the kernel line by line."
2. The front end (source to MIR). It "silently miscompiles some programs" and accepts some it shouldn't. An audit by AI agents "found dozens of bugs in the front end, foreign code support and contracts. Some are still open and unlisted."
3. The semantics of MIR, the program logic's definitions and the theorem statements, plus **std's contracts**, which rule out use after free and heap overflow.
4. The x86 and Linux models, which are tested but not proved to match real hardware.
5. The driver, and the `rattle` executable (unverified; links AnTT and musl).
6. Bazel, the build rules, caches and SHA-256.

Known holes (`rattle/docs/THREAT_MODEL.md`): stale AnTT caches have accepted false statements; custom axioms can change meaning with build order; editing during a build; misleading contracts (`Some LIMIT` in a pattern binds a new variable); a library that builds can still have a false contract. Contracts and specs must be reviewed by a human.

### 1.8 FFI and how its contracts are treated

(`rattle/compiler/backend/abi/ffi/README.md`; `rattle/docs/THREAT_MODEL.md`, "With foreign code"; `rattle/docs/GUIDE.md`, "What is missing")

- C: `unsafe extern "C" { fn ...; }`. Allowed types are numbers, `bool`, `char`, raw pointers, references, `NonNull`, `extern "C" fn`, `#[repr(C)]` structs, integer-repr enums and slices (as pointer plus length). Variadics need one declaration per argument list. Callbacks and exports use `extern "C" fn` and `#[unsafe(no_mangle)]`.
- Rust: `extern "Rust"` with `#[rust_path]`/`#[rust_name]`. Opaque types are `Box`ed. Parameters are limited to scalars, opaque types, slices of scalars and `&str`. `rattle shims` generates Rust shims so rustc rejects a wrong signature. A Rust panic aborts the process.
- Build: Bazel `cc_deps`/`rust_deps`. "The image is linked with Rust's toolchain and std even if there are only `cc_deps`." Foreign code runs on the caller's stack with a guard, **100 KiB by default** (`--foreign-stack`). Rattle threads are pthreads; libc starts the process.
- **A foreign function's contract is taken as an axiom. No proof checks it. "One false axiom voids every guarantee, including memory safety."** A binary's `.verdict.axioms` lists them. The proof of such a program is only down to MIR, so the backend's handling of it, the linker, libc and everything else in the executable are also trusted. "No theorem covers the resulting executable." The README's open questions list this as unsolved ("Proving FFI").
- Unchecked assumptions on the foreign side: it meets the `requires`, passes valid values, keeps the default float mode, never unwinds past a Rattle frame, and doesn't raise `ulimit -s`.
- **Calls from foreign code into Rattle** (`rattle_exports`/`rattle_join`, a Rattle library inside a C or other host process): "A program that foreign code calls into needs `proved = False`" (`rattle/docs/GUIDE.md`), and a verdict "refuses an `extern "C" fn`". So Rattle can be embedded as a library today, but **only without a verdict**. This decides section 3, option C.
- A Rattle binary can't start processes (no `Command`), but a foreign host, a supervisor or Compose can start it, or start a helper beside it. The two then talk by stdin/stdout or a socket. `rattle/tests/programs/cat` (quick start of `rattle/README.md`) proves a program that copies its input.

### 1.9 AnTT

- A dependent type theory and proof assistant "similar to Agda or Lean". It implements Cartesian cubical type theory with higher inductive types. (`README.md`; `rattle/docs/GUIDE.md`)
- Written in Rust (Cargo; the "production implementation of AnTT in Rust" is trusted), with a checked library `antt/lib` and `antt/mathlib` (over 230,000 theorems translated from Lean's Mathlib; a 1.4 GB proof of the Generalized Riemann Hypothesis, which "has not been peer-reviewed yet"). (`README.md`)
- It can also run programs. It is the bootstrap stage for the compiler. (`rattle/README.md`)
- Useful for Nutreek: state specs such as "kcal total = sum of weight x kcal per 100 g / 100 with correct rounding" over naturals or reals. `rattle/examples/rounding`, `rattle/examples/ray_tracer` (specification proved over real numbers down to floating point) and `rattle/examples/exprc` (a verified compiler whose theorem is one line) show the style.
- AnTT's own trusted base (`antt/README.md`, "Trusted base"): the fast kernel, the serializer and other code that passes terms to it, caches from earlier runs, enabled native extensions, some third-party crates and the Rust toolchain. `antt-core` can recheck the terms with a slow kernel.

### 1.10 Known limits (consolidated)

- x86-64 Linux only. AnTT, Bazel and Rust are needed to build.
- Std is incomplete: no process spawning, partial syscalls, many contracts missing ("you can't prove anything that depends on what some iterators yield"). All but a few modules are proved safe. (`rattle/docs/GUIDE.md`)
- The proof generator can fail on valid code, and very large functions can hit AnTT's step limit.
- Large types can abort at run time even in verified programs. Stack depth is not provable.
- `HashMap` default hasher has a fixed seed. Use `RandomState` for attacker-chosen keys. (`rattle/library/std/README.md`)
- Time and memory bounds, liveness and constant time are unprovable. (`README.md`, open questions)
- `Rc`/`Arc` equality compares contents, so cyclic values overflow the stack.

## 2. Capability matrix

**Totals: GREEN 3 / YELLOW 22 / RED 5 (30 rows).** RED: 2, 3, 8, 9 and 23.

| # | Nutreek need | Rating | Evidence | Workaround | Trust-boundary impact | Effort |
|---|---|---|---|---|---|---|
| 1 | HTTP server | YELLOW | std has `TcpListener`, `TcpStream` with timeouts, threads, and `epoll` calls (section 1.5). No HTTP code and no executor. Socket contracts are weak. | Hand-written HTTP/1.1 parser and router in pure Rattle (parser is a good verified target), thread per connection with read and write timeouts. It also needs cookies, multipart uploads (photos, CSV) and graceful shutdown. TLS terminated by a reverse proxy in front, as today. | Server `main` must be `unconfined`, so there is no top-level contract. Memory safety and a verified request parser are still possible. Liveness unprovable. | M-L |
| 2 | Outbound HTTPS (OpenFoodFacts, recipe import, OIDC, Web Push) | RED | `TcpStream` and a DNS resolver exist. No TLS or X.509. | (a) FFI to C TLS lib or Rust `rustls` through `extern "Rust"` shims. (b) A new egress proxy doing TLS, started by Compose, with Rattle speaking plaintext HTTP to it. (c) Pure Rattle TLS 1.3 + X.509 + trust store: XL. | (a) TLS library is entirely axiom territory. Rustls plus ring/aws-lc become TCB. (b) TLS and the certificate check sit outside the process, and the SSRF check moves there too (row 30). Parsing of responses stays in Rattle. | L (FFI) / M (proxy) / XL (pure) |
| 3 | SQLite with FTS5 | RED | No SQLite code. C FFI is documented (`rattle/compiler/backend/abi/ffi/README.md`). | Compile the SQLite amalgamation with `-DSQLITE_ENABLE_FTS5` in `cc_deps`, and write a safe Rattle wrapper (opaque handle, owned statement types). Or `rusqlite` (bundled) via `extern "Rust"`. Set `--foreign-stack` above 100 KiB. A migration runner that continues goose's version table is needed too (section 2.1). A pure engine that reads the same file format, WAL and FTS5 is XL. | All DB behavior is axioms, so the DB layer is trusted, and the whole binary loses its end-to-end verdict. Rattle gives safe-wrapper typing and verified query-building and row-decoding code. | L (FFI) / XL (pure) |
| 4 | Password hashing (bcrypt) | YELLOW | No implementation. Nutreek stores bcrypt hashes at cost 12 (`internal/auth/password.go`). | Port **bcrypt** (Blowfish key schedule, its own base64 alphabet) in pure Rattle: it is required, since stored hashes can only be verified with it. argon2id is optional and later, by rehashing at a successful sign-in; it can't replace bcrypt at cutover. FFI is the alternative. | Pure: checkable against bcrypt test vectors and hashes made by the Go build, but "nothing about side channels" is provable. FFI: axioms. | M |
| 5 | HMAC (SHA-1/256) | YELLOW | No usable SHA-256 hash: the compiler holds only round and message-schedule steps (`rattle/compiler/interpreter/src/denotation/sha256.rt`, `rattle/compiler/backend/codegen/baseline/src/vector/sha256.rt`). | Port SHA-1/SHA-256/HMAC into a Nutreek crate (specs can follow FIPS 180-4). | Pure Rattle, so it is verified for memory safety and functional correctness. Constant-time is unprovable. | S-M |
| 6 | AES-GCM secret sealing | YELLOW | No AES code. `asm fn` is verified against its contract, but `core::arch` is missing. | Pure software AES-256-GCM (table-based, so cache-timing leaky), SHA-256 from row 5 for the key, and base64. A verified `asm fn` using AES-NI is possible but expensive. FFI to libsodium/BoringSSL is the alternative. The format has to stay that of `internal/stores/secret.go` (section 2.1). | FFI: axioms for a security-critical primitive. Pure: correct but not side-channel safe. | M-L |
| 7 | TOTP | YELLOW | Built from HMAC-SHA1 plus `SystemTime` (exists), base32 (no code). | Pure Rattle over row 5; stored secrets are sealed (row 6). The enrolment QR code is row 26. | Pure and verifiable (RFC 6238 vectors). | S |
| 8 | WebAuthn passkeys | RED | No CBOR, COSE, ECDSA/EdDSA/RSA, or base64url. | CBOR and COSE parsers in pure Rattle (good verified targets) plus signature verification via FFI (libsodium for Ed25519, OpenSSL/BoringSSL for P-256) or a sidecar verifier. | Signature verification is the security core and ends up as an axiom. | XL |
| 9 | OIDC SSO with JWT | RED | Needs rows 1, 2, 11 plus RS256/ES256 signature verification and JWKS fetch. None are present. | Same as rows 2 and 8. Compose from a JSON parser, base64url and FFI-backed signatures. | Token validation is the whole point. Verified JWT-claims logic is possible, with the signature as an axiom. | XL |
| 10 | SMTP | YELLOW | Sockets exist. TLS and STARTTLS don't, and no SASL or MIME code. | Relay through a local MTA over plaintext, which `NUTREEK_SMTP_TLS=none` already supports. `starttls` (the default) and `tls` straight to a provider need row 2, so an operator who uses them has to add a relay. | Credentials and message integrity depend on the relay or TLS library. | M (relay) / L plus row 2 (direct) |
| 11 | JSON | YELLOW | No JSON parser library. | Hand-written parser and printer in pure Rattle. Verify "parse after print = id" and "never panics". | Pure, fully verifiable. | M |
| 12 | HTML templating | YELLOW | Formatting exists. No `include_str`, no proc macros, no build scripts, so no compile-time templates. | Runtime template engine in Rattle, or typed builder functions with a verified escaping function. | Pure. Escaping correctness can be proved (XSS safety is a good spec). | M |
| 13 | Image decode and resize | YELLOW | No image codecs. The zlib example inflates whole buffers, which is enough for PNG. | `internal/photo` needs only JPEG and PNG decoding, a box filter and a JPEG encoder: port those in pure Rattle (baseline and progressive JPEG). Alternatives: FFI to libjpeg-turbo/libpng (or the Rust `image` crate through shims), or a new resize sidecar started by Compose. | Pure: memory safety on the worst attack surface is proved. A panic aborts the whole server, though, so the decoder must be proved `#[never_panics]`, or a crafted upload takes the site down. FFI: all of it becomes axiom territory in-process. A sidecar contains the risk. | L |
| 14 | gzip: response compression | YELLOW | A verified **compressor and decompressor** for the `zlib` format (RFC 1950/1951, Adler-32) exists as an example in three variants: lean-zip translation, faster, and hand-written AVX-512 (`rattle/examples/zlib`). Both work on whole buffers. The gzip wrapper (RFC 1952: header, CRC-32, ISIZE) is not covered. | Reuse the example's `deflate` on a whole response and write the gzip header and CRC-32 in Rattle. The reverse proxy can also compress. Streaming decompression is row 25. | DEFLATE is proved. Only the gzip wrapper adds scope. | S |
| 15 | Filesystem | GREEN | `std::fs`, `File`, `OpenOptions`, `ReadDir`, rename, metadata, `fs::logged::Logged`, `Path`, with specs under `std/specs/System/{Fs,Files,Path}` (`rattle/library/std/README.md`). | None. Limits: no `mmap`, no creation time, `home_dir` reads `/etc/passwd`. | A verified IO claim covers the program's own system calls only. | S |
| 16 | Timers and background jobs | YELLOW | Clocks and `sleep` exist but need `unconfined` code, and `os::linux` has `timerfd` calls. Plain `Condvar` has no timed wait. No timer wheel or cron library. | Worker threads with `sleep`-loops, or the dialect's timed `Condvar`. A scheduler in a Nutreek crate. | Jobs can't carry termination proofs (they do IO). | M |
| 17 | Threads and concurrency (async excluded) | GREEN | `thread`, scoped threads, `Mutex`, `RwLock`, `Condvar`, `Once`, `thread_local!`, `mpsc` (dialect only) (`rattle/library/std/README.md`). Deadlock-freedom proofs exist for `Leveled` mutexes. | Use the dialect's `mpsc` for job queues. std has no async executor, so use threads. | Plain locks are proved memory-safe only. A lost wake can hang. | S |
| 18 | Time and timezones | YELLOW | `Instant`, `SystemTime`, `Duration` with exact nanosecond arithmetic (`std/specs/System/Time.antt`). No calendar and no tz database. | Port a civil-time library. Parse TZif files from `/usr/share/zoneinfo` (mounted in the Docker image) via `fs`. | Pure after the file read. Calendar math is a good verified target. | M-L |
| 19 | Unicode and i18n | YELLOW | UTF-8/UTF-16 and basic char tables in `core`. Non-ASCII case mapping "promise[s] only to return". No normalization, collation, locale or plural rules. | Own message catalogs, with plural rules hand-ported. NFC/NFKC and case folding tables ported or FFI. FTS tokenizing stays in SQLite. | Mostly pure. | M |
| 20 | Embedded static assets | YELLOW | No `include_bytes!`, no build scripts, no proc macros (`rattle/docs/GUIDE.md`). | Ship assets in the image and read them at start-up (loses "single binary"), or generate an `.rt` file with byte arrays from a script. A `vec!` of about 200,000 elements hits the macro step limit, so use `Vec::from([..])` (`rattle/library/std/README.md`). | None. Pure data. | S (runtime read) / M (generated) |
| 21 | Logging | GREEN | `println!`/`eprintln!`, `format!`, stdout/stderr, `io::write` (`rattle/library/std/README.md`). | Small structured-log crate. | Logging code must be `unconfined`, so it can't live inside verified pure functions. Keep it in the shell layer. | S |
| 22 | Sessions and CSPRNG | YELLOW | Entropy is there: `os::linux::getrandom`, which `RandomState` uses. No session store. Nutreek keeps sessions in SQLite (`sessions` table, SCS `sqlite3store`), so they survive a restart. | A small loop over `getrandom` for tokens, and a session store on the same table through row 3. An in-memory map would sign everybody out at each restart. SCS writes the session data in Go's `gob` format: read that subset, or accept one forced sign-in at cutover (section 2.1). | Entropy quality is trusted. `getrandom`'s contract says only that the call was made. Token comparison is not provably constant-time. | S-M |
| 23 | Web Push notifications | RED | `internal/notify` signs with VAPID (JWT ES256, ECDSA P-256), encrypts with `aes128gcm` (ECDH P-256, HKDF-SHA-256, AES-128-GCM), POSTs over HTTPS through an SSRF-guarded dialer and runs a one-minute ticker that works in each user's time zone. None of the cryptography exists in Rattle. | P-256 signing and key agreement in pure Rattle (shared with row 8) or by FFI, HKDF over row 5, AES-GCM from row 6. Delivery also needs rows 2, 16, 18 and 30. The "what is due" logic is pure and a good verified target. | Unlike signature verification, this handles private keys, and constant time is unprovable. FFI: axioms. | XL (pure) / L (FFI) |
| 24 | Integrated store plugins | YELLOW | `cmd/nutreek/main.go` loads `nutreek-store-plugins`, a Go module, as in-process `http.Handler`s (`builtin://<id>`). A Rattle binary can't link it. | Run it as a separate Go process: the module already ships that server (`cmd/nutreek-store-plugins`, bearer token), and Nutreek already speaks the protocol to plugins by URL (`docs/store-plugins.md`). Stored `builtin://` rows need a mapping to it, and its loopback address needs an exception to row 30's guard that doesn't lift it for other plugins. Porting it means its HTML scraping, its regexes and row 2. | The Go process stays outside the proofs, and does its own outbound HTTPS. Its answers are untrusted input to the JSON parser. | M (separate process) / L plus row 2 (port) |
| 25 | gzip: streaming inflate for the OpenFoodFacts sync | YELLOW | `internal/off/dump.go` streams the full CSV export (~0.8 GB compressed) and the daily deltas (20-80 MB each) through a gzip reader. The zlib example takes the whole input and output as slices, and its README says that it lacks streaming. | A resumable inflate with a 32 KiB window plus CRC-32 in pure Rattle, starting from the example's tables and reference decoder. Buffering the export whole is not an option on a small host. The download itself needs row 2. | The example's theorem is about whole buffers, so a chunked version needs a new specification and proof. In the Rust dialect it can start with memory safety only, but there a panic on a bad stream aborts the server. | M-L |
| 26 | QR code for TOTP enrolment | YELLOW | `internal/mfa` encodes the `otpauth://` address as a QR code (level M) and draws it as inline SVG. No QR code in Rattle. | Port an encoder: byte mode, Reed-Solomon, masks, the versions that such addresses need. | Pure. Decoding the result back is a good specification. | S-M |
| 27 | CSV read and write | YELLOW | Week export and import (`internal/app/export_handlers.go`), and the OpenFoodFacts export: tab-separated, lazy quotes, no line limit (`internal/off/bootstrap.go`). No CSV code in Rattle. | A streaming reader and a writer in pure Rattle, with Go's lazy-quote behavior checked by differential tests. | Pure, fully verifiable. | S |
| 28 | Regular expressions | YELLOW | No regex library. Nutreek uses a few fixed patterns: the JSON-LD `<script>` block and the servings number (`internal/recipeimport`), quantities and file names (`internal/off`), `HH:MM` (`internal/db/meal_times.go`). | Hand-written matchers for each pattern instead of an engine. | Pure. Linear time, which Go's engine gives today, has to come from the code: time bounds are unprovable. | S |
| 29 | CSRF protection | YELLOW | nosurf: a token in a cookie and in each form, plus `Sec-Fetch-Site`, `Origin` and `Referer` checks, with `/admin/*` and `/api/*` exempt (`internal/app/middleware.go`). Nothing like it in Rattle. | A middleware over rows 1 and 22 with the same cookie, form field and exemptions. | Pure logic: "no unsafe method passes without a matching token" is a provable contract. | S |
| 30 | SSRF filtering of outbound addresses | YELLOW | `Ipv4Addr` has `is_loopback`, `is_private`, `is_link_local` and `is_multicast`; `Ipv6Addr` has `is_loopback`, `is_unique_local`, `is_unicast_link_local` and `is_multicast`. `internal/notify/client.go` checks the address at dial time and also blocks CGNAT, NAT64, reserved and other ranges; `internal/recipeimport/fetch.go` checks a separate look-up before connecting, with a shorter list. | One checked connect: resolve, test each address against the full list, then connect to that same address. Repeat it for each redirect. | Pure predicate, provable against the list. If row 2 uses an egress proxy, the proxy resolves the name, so it has to enforce this instead. | S |

### 2.1 Cutover criterion: an existing database must keep working

Any option that replaces the Go server has to open a current `nutreek.db` and serve it with nothing lost. These formats are therefore requirements, not choices:

| Data | Format today | What a port must do |
|---|---|---|
| Passwords | bcrypt, cost 12 | Verify them (row 4) |
| Sessions | `sessions` table: token, `gob` blob, expiry | Read them, or announce one forced sign-in (row 22) |
| Store plugin tokens | base64 of nonce + AES-256-GCM ciphertext, key = SHA-256 of `NUTREEK_SECRET_KEY` (`internal/stores/secret.go`) | Open and seal the same bytes (row 6) |
| VAPID keys | `vapid_public` and `vapid_private` in `instance_settings`, base64url | Reuse them. With new keys the push services refuse the old subscriptions, and each device has to subscribe again (row 23) |
| Second factor and API tokens | TOTP secrets: base32, sealed with the same AES-256-GCM box as the store tokens; SHA-256 hashes of salted recovery codes and of API tokens | Same encodings (rows 5, 6 and 7) |
| Passkeys | go-webauthn's credential as JSON | Parse that JSON (rows 8 and 11) |
| Schema | 57 goose migrations and goose's version table, FTS5 tables with triggers, WAL, incremental auto-vacuum | Continue from any released version without rerunning a migration (row 3) |

The test is a copy of a database written by the last Go release: sign in, open a stored token, send a push, search the products, then go back to the Go release on the same file. Option C passes by construction, since Go keeps the database.

## 3. Architecture options

Three options, evaluated on: what stays formally verified, trusted base, cost, and the project's own advice.

### Option A: Full Rattle (everything in Rattle, pure)

- Needs every RED row written natively: TLS 1.3 and X.509 (2), a database engine that reads SQLite's file format and FTS5 (3), ECDSA/Ed25519/RSA verification with CBOR/COSE and JWT (8, 9), and P-256 signing and key agreement (23). On top come the YELLOW ports, image codecs among them. **Inference:** this is multi-person-year work, and no library exists.
- Pros: the strongest story. Memory safety across the whole program, plus functional contracts where we write them. A single toolchain, a single static binary (but for the store plugins, row 24).
- Cons: a verified TLS or WebAuthn implementation needs proofs the repo has no precedent for (zlib compression and decompression is the closest precedent). The trusted base still includes the front end (silently miscompiles some programs), the machine model and the unproved `rattle` executable. The top-level server can't have a contract, and constant-time can't be proved. Compose or a supervisor could start helper processes for TLS or images, but each one gives up part of "everything in Rattle".
- **arm64 is dropped: a certain regression** (see "arm64" below).
- **What stays verified:** everything written in Rattle, down to MIR and the backend theorem, assuming the TCB. Not feasible as a first move.

### Option B: Rattle with C/Rust FFI for SQLite, TLS, crypto and images

- Pros: closest to "rewrite in Rattle". Rattle owns HTTP, routing, JSON, templating, domain logic and the safe wrappers. Existing battle-tested libraries do the heavy lifting.
- Cons:
  - **One false axiom voids every guarantee, including memory safety**, and nothing checks axioms. SQLite, rustls/OpenSSL and image libraries have huge APIs, so the axioms are large and hard to get right.
  - A program with foreign code gets a weaker verdict: "verified down to MIR" only, and the linker, libc and backend handling are trusted too. The README lists "Proving FFI" as an open problem.
  - The foreign stack is 100 KiB by default and image linking uses Rust's toolchain. Constructors and signals have caveats. Foreign threads and `fork` are warned about (`rattle/compiler/backend/abi/ffi/README.md`).
  - Bazel + rustup + a 4-6 hour first build, and a second build system next to Go.
  - **arm64 is dropped: a certain regression** (see "arm64" below).
  - The database has to pass section 2.1 through a new wrapper and a new migration runner.
- **What stays verified:** the pure Rattle crates (JSON, parsers, domain math), but a false axiom can still break them. Honest summary: Rattle then provides typed wrappers and verified logic, not an end-to-end proof.

### Option C: Verified Rattle domain core plus a Go (or Rust) shell

- Keep the Go server for HTTP, TLS, SQLite, sessions, crypto, WebAuthn, OIDC, SMTP, images, gzip and templates, all of which are mature there.
- Extract a pure **domain core** into Rattle. Candidates: nutrition arithmetic (kcal and macros per serving, unit conversion, recipe scaling and rounding), portion and meal-plan rules, input validators, and parsers for untrusted text (JSON-LD/recipe import, quantity strings, CSV/barcode formats). These are the parts where a proof pays off, and they need no unsupported std features.
- Boundary choices:
  1. **Separate process over stdin/stdout (recommended).** The Rattle binary has no foreign code, so it keeps a full verdict and an IO claim over its reads and writes (the `cat` program is the pattern). A Unix socket works too, but sockets need `unconfined` code, so the IO claim is lost. Go starts and supervises it (`os/exec`). Cost: a framing protocol, serialization (a verified parser on the Rattle side), a supervisor with restart, latency in the tens of microseconds per call (**inference**).
  2. **In-process C ABI** (`rattle_exports` plus `rattle_join`, called through cgo). Lower latency, but "a program that foreign code calls into needs `proved = False`". The result is **unverified** code, which defeats the point. It also has hazards with goroutine stacks, `-z nodelete` shared objects and dynamic linking against a glibc/musl image. Not recommended.
- Pros: small attack surface for Rattle's weaknesses. Nutreek's current security-critical code (passwords, tokens, passkeys) stays on the audited Go ecosystem, in line with Rattle's "do not use for production" notice. Incremental, reversible, and the Go tests act as a differential oracle. The core's theorem is a full-strength verdict because no foreign code is linked.
- Cons: the shell, TLS, SQLite, auth and so on are **not verified**. The boundary is a new trust and failure point (protocol bugs, a crashed core, a stack overflow aborting the core process). The guarantee is "this function is correct", not "Nutreek is correct". Two toolchains (Go and Bazel) in CI and Docker, and the Docker host must satisfy the model's assumptions (Linux 6.18-like kernel, no seccomp blocking needed calls).
- **arm64 is dropped here too: a certain regression**, because the core binary is x86-64 only even though the Go shell isn't (see "arm64" below).
- **What stays verified:** the core binary's memory safety and its functional contracts (given the TCB in section 1.7). Everything in Go is as safe as before and no safer.

### arm64: a certain regression in A, B and C

`.github/workflows/release.yml` publishes every release for `linux/amd64,linux/arm64`, and both READMEs advertise amd64 + arm64. Rattle builds only for x86-64 Linux, so every option ends the arm64 image (Raspberry Pi and other ARM hosts). The verified binaries also assume x86-64-v3 (AVX2), so some older amd64 machines that run today's image fall outside as well. The one way around it, shipping option C's core for arm64 in Go too, means two implementations to keep equal, and the decision below rules it out.

**Decision: the owner has chosen x86-64 only.** Compatibility strategy:

1. Announce it at least one release ahead, and make the switch in a major version with the CPU requirement in its notes.
2. Keep the last multi-arch release published under its own version tag, so arm64 users can pin it. State that it gets no further fixes, or for how long it does.
3. Move `:latest` to amd64 only in that major version. On arm64 a pull then fails with no matching manifest, and the running container and its data stay as they are.
4. Document the move to an x86-64 host: stop the container, copy the `/data` volume, start the last multi-arch release there, then upgrade. SQLite's file format doesn't depend on the architecture.
5. Check for AVX2 before any Rattle code runs and exit with a clear message (in option C the Go server does it; in A and B it needs a small launcher, since the image has no shell), and update `release.yml`, `README.md` and `README.it.md` in the same change.

### Recommendation

**Option C, scoped as a spike-gated pilot, not a rewrite.** Reasons:

- Rows 2, 3, 8, 9 and 23 are RED: each needs XL work, FFI axioms that destroy the guarantee Rattle is being adopted for, or a helper process that self-hosters don't run today. Option C leaves all five in Go.
- The authors say not to deploy Rattle for security-sensitive use, and upstream is unmaintained. A rewrite of the auth stack now would bet a production app on a research preview.
- C is the only option that is feasible and where the verified part keeps a full verdict (no foreign code, process boundary), so the proof is worth having. It is also the only one that leaves the existing database untouched (section 2.1).
- If the spikes in section 4 fail (S1-S3), the fallback is to keep Go and treat Rattle as an offline tool for writing specifications. No code is lost.

Revisit Option B only for specific leaf components (for example, a sandboxed image-resize helper or CBOR/COSE parser) after the pilot, and only with axioms reviewed line by line.

## 4. Spikes needed before committing

| # | Spike | Goal | Success criterion | Effort |
|---|---|---|---|---|
| S1 | Toolchain on Linux | Build `rattle` from source in a Linux container or WSL2 (x86-64, AVX2, 32 GiB), then `echo hello \| bazel run //tests/programs/cat`. Record wall time, disk and whether the Docker default seccomp profile lets a verified binary run. | Hello-world and the quick-start tests pass. A reproducible Dockerfile builds the compiler in a CI-sized job. Clean time recorded. | M |
| S2 | Prebuilt compiler artifact | Decide how CI gets `build/rattle` without a 4-6 h bootstrap (cache, artifact registry). Check whether the Bazel cache can be shared safely (the docs warn against untrusted caches). | Nutreek CI builds the core in under 20 min with a cached toolchain. | M |
| S3 | Pure function with a contract | Port one pure Nutreek function (kcal/macros per serving including rounding) with `requires`/`ensures` and a proof. | Build verifies. Output equals Go on a fixed corpus of at least 10,000 vectors (differential test). Proof effort measured in hours. | M |
| S4 | Process boundary | Rattle binary with a verified `main` that reads framed requests on stdin and writes responses on stdout. A Go test calls it through `os/exec` under load. | 10,000 req/s locally, no leak, graceful crash/restart in Go, and the core's `io` claim passes the verdict. | M |
| S5 | Verified parser on untrusted input | Parse a recipe JSON-LD subset or quantity strings. Prove "never panics" and "print after parse = input" on its grammar. Fuzz alongside. | Verdict passes. 1M fuzz inputs with zero aborts. Measure stack depth behavior on adversarial nesting. | M-L |
| S6 | Rust/C FFI feasibility (only if B is still considered) | Link the SQLite amalgamation with FTS5 behind a safe wrapper. Read the printed `.verdict.axioms`. | An FTS5 `MATCH` query works on a copy of a database written by the current Go release, and Go can still open the file afterwards (section 2.1). The axiom list is readable and small enough to review. Record the foreign-stack setting needed. | M |
| S7 | TLS decision (only if B is still considered) | Evaluate `rustls` via `extern "Rust"` shims vs a sidecar for outbound HTTPS. | An OpenFoodFacts fetch succeeds with the documented trust boundary. | M-L |
| S8 | Crypto vectors | HMAC-SHA1/256, SHA-256, base32 and TOTP in pure Rattle against RFC vectors. | All RFC 4231/6238 vectors pass. Proof of "no UB, never panics". | S-M |
| S9 | Upstream risk | Check the issue tracker and fork policy (not reviewed here). Fix a known front-end miscompile in a fork as a drill. | Written decision on who maintains a fork. | S |

## 5. Verified facts vs inferences

### Verified at the cited commit (quoted or directly stated)

- Research preview, unmaintained, no contributions, not security audited, "do not use for production". (`README.md`)
- x86-64 Linux only, no glibc. Bazel-driven monorepo. No package registry, proc macros, build scripts or `include_bytes!`. (`README.md`; `rattle/README.md`; `rattle/docs/GUIDE.md`; `rattle/docs/REFERENCE.md`)
- Build needs AVX2, 16 GiB (32 GiB and 4-6 h for bootstrap). (`rattle/README.md`)
- Front end is trusted and has known silent miscompilations. AnTT kernel is new and not line-by-line human-read. The x86/Linux model is tested, not proved. The `rattle` executable is unverified. (`rattle/docs/THREAT_MODEL.md`)
- Panics abort. Stack overflow aborts and is allowed by the backend theorem. No time, memory or side-channel guarantees. (`rattle/docs/THREAT_MODEL.md`; `rattle/docs/GUIDE.md`)
- FFI contracts are axioms, unchecked, and a false one voids all guarantees. A program with foreign code is verified to MIR only. A program called by foreign code needs `proved = False`. (`rattle/compiler/backend/abi/ffi/README.md`; `rattle/docs/GUIDE.md`; `rattle/docs/THREAT_MODEL.md`)
- Rust and C FFI mechanisms and their type restrictions. Foreign stack default 100 KiB. (`rattle/compiler/backend/abi/ffi/README.md`)
- std contents as listed in section 1.5: `fs`, `io`, threads and locks, TCP, UDP and Unix sockets with listeners, `net::dns`, `epoll`, `timerfd` and `getrandom` calls, `time`, collections, formatting. No `Command` and no async executor. (`rattle/library/std/README.md`; `rattle/library/std/src`)
- The zlib example compresses and decompresses with verified implementations, on whole buffers only. (`rattle/examples/zlib/README.md`; `rattle/examples/zlib/zip/src/lib.rt`)
- The compiler holds SHA-256 round and schedule steps, not a hash function. No library code for TLS, SQLite, HTTP, HMAC, AES, bcrypt, argon2, base64, CRC-32, ECDSA, JSON, images or tz data (search described in section 0).
- Nutreek publishes arm64 images today, and every option drops them. (`.github/workflows/release.yml`; `README.md`)

### Inferences (not confirmed by the sources)

- All effort estimates (S/M/L/XL) and the 10,000 req/s and latency figures.
- That WSL2 works as a Rattle build or run host, and that the Docker default seccomp profile permits verified binaries.
- That a thread per connection over `TcpListener` is enough for Nutreek's load. Nothing was built or measured.
- That linking SQLite's amalgamation or rustls through Bazel `cc_deps`/`rust_deps` works without surprises. The docs describe the mechanism, but no example that was read uses a large library.
- That the `.rs` dialect can compile arbitrary third-party Rust, which is not claimed. Only a Rust dialect for Rattle's own code is.
- That Go can supervise a Rattle process cleanly. This is ordinary OS behavior, but untested here.

### Not checked

- Whether prebuilt `rattle` binaries are published. `rattle/README.md` describes only building from source, and the repository has no tags.
- The specs and proofs of `std` beyond the files cited, the READMEs of the examples other than zlib, `rattle/compiler/backend/refinement/README.md`, `antt/docs/overview.md`, and the claims of `x86-model/`.
- The open-issue list and the full "known holes" in AnTT's soundness record.
