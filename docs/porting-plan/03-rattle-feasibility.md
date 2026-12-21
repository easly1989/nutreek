# 03 - Rattle / AnTT feasibility for rewriting Nutreek

**STATUS: complete assessment from a local snapshot of `github.com/anthropics/rattle` (main, fetched 2026-12-20). Documentation-level only: no compiler was built or run.**

## 0. Provenance and conventions

Sources (local copies in `...\cache\scratch\rattle-src\`, upstream path in parentheses):

| Local file | Upstream path |
|---|---|
| `README.md` | `README.md` |
| `rattle_README.md` | `rattle/README.md` |
| `rattle_docs_GUIDE.md` | `rattle/docs/GUIDE.md` |
| `rattle_docs_REFERENCE.md` | `rattle/docs/REFERENCE.md` |
| `rattle_docs_BY_HAND.md` | `rattle/docs/BY_HAND.md` |
| `rattle_docs_THREAT_MODEL.md` | `rattle/docs/THREAT_MODEL.md` |
| `rattle_docs_THREAT_MODEL_DETAILS.md` | `rattle/docs/THREAT_MODEL_DETAILS.md` |
| `ffi_README.md` | `rattle/compiler/backend/abi/ffi/README.md` |
| `std_README.md` | `rattle/library/std/README.md` |
| `tree.txt` | file list of the whole repo (names only) |

Not available locally: the `.rt` source of `std`, the AnTT README/overview, the spec files' contents, the example READMEs, `x86-model/` docs. Anything that depends on those is marked **not found in local sources**.

Caveat on `tree.txt`: it lists `rattle/library/std/{specs,proofs}` and `rattle/library/{os,alloc}/src`, but **no `rattle/library/std/src/*.rt` files**. So "no file named tls/sqlite/..." below is evidence from file names plus the READMEs, not from reading std's code.

Rating scale (applies to section 2):

- **GREEN**: present in `std`/`core` with specs, usable today.
- **YELLOW**: not present, but there is a documented path (pure Rattle port, or FFI to C/Rust) with no blocker seen in the docs.
- **RED**: not present, and the path is XL, has a hard blocker, or makes the trusted base huge.

Effort: S = under 1 week, M = 1-4 weeks, L = 1-3 months, XL = over 3 months, for one engineer who already knows Rattle (**inference**; nothing in the repo gives estimates).

## 1. What Rattle and AnTT are today

### 1.1 Maturity and status

- "Research preview. Not maintained and not accepting contributions." (`README.md`, upstream `README.md`)
- "Rattle is not security audited, so it should not be used for deployment or verification of untrusted or malicious code." (`README.md`)
- "AnTT and Rattle both have known holes, and there may be more. Please do not use either for production use cases." (`README.md`, "Security considerations")
- The repo is 3 artifacts: `rattle/` (language, compiler, program logic, std, examples), `antt/` (proof assistant), `x86-model/` (Lean + AnTT model of x86 and Linux processes). (`README.md`)
- Consequence for Nutreek: Nutreek holds password hashes, passkeys, TOTP secrets and SSO tokens. The authors' own policy excludes this use. Any fix has to be forked, because upstream accepts no contributions.

### 1.2 Platforms and toolchain

- Only x86-64 Linux, no glibc. "We currently only support x86-64 Linux with no glibc." (`README.md`, open questions; `rattle_README.md`, Limitations)
- Verified executables assume an x86-64-v3 processor and a kernel that behaves as Linux 6.18 intends. (`rattle_docs_THREAT_MODEL.md`, "The machine")
- Build host: x86-64 Linux with AVX2, 16 GiB RAM, about 10 GB disk, network, gcc, Bazelisk as `bazel`. (`rattle_README.md`, Getting started)
- No prebuilt compiler is mentioned. Building from source takes 4-6 hours on 12 cores with 32 GiB RAM and needs rustup, Bash 4.4+ and coreutils 8.31+. (`rattle_README.md`, Building from source) Whether prebuilt binaries are published is **not found in local sources**.
- Build tool is Bazel (rules `rattle_library`, `rattle_binary`, `rattle_exports`, `rattle_join`). There is also a Bazel-free `rattle build --unproved` for fast iteration, with no guarantees. (`rattle_docs_GUIDE.md`, "Setting up a crate"; `rattle_README.md`)
- No package manager and no registry. "Rattle currently assumes a monorepo-like setup driven by Bazel and doesn't provide any package registry." Also no procedural macros and no build scripts. (`README.md`, open questions; `rattle_docs_GUIDE.md`, "What is missing")
- Use from an outside project goes through a Bazel module (`rattle/tests/outside`, per `rattle_README.md`). For Nutreek (Go modules) this means a second build system.
- Windows (the dev host here) is not a target. Dev work would need WSL2 or a Linux container. WSL2 working is **inference**, untested.
- Cost of proofs: the first build checks the logic and std in about 5 minutes on 12 cores. A build re-verifies the whole crate after each edit. `bazel run //PKG:NAME.dev` is incremental. (`rattle_README.md`; `rattle_docs_GUIDE.md`)

### 1.3 Compiler pipeline and backend

- Surface Rattle -> front end (**trusted**) -> MIR (fully defined formal semantics) -> borrow checker (Polonius-style) and proof generator -> AnTT checks proofs -> verified backends -> x86-64 Linux ELF. (`README.md`, Overview; `rattle_README.md`, How it works)
- Contracts (`requires`/`ensures`, written in AnTT) become proof obligations over MIR. The compiler discharges routine ones from the borrow checker, and the rest go to a tactic or a handwritten proof. (`rattle_README.md`)
- Backend theorem: carries proofs from MIR to bytes for programs **without foreign code**. (`rattle_README.md`; `compiler/backend/refinement/README.md` is not local)
- The compiler is written in Rattle and bootstraps from AnTT: AnTT is built with Cargo (Rust), runs a small reference compiler, then the compiler rebuilds itself and two O3 builds must match byte for byte. (`rattle_README.md`, Bootstrapping)
- The final `rattle` executable is **not** verified. It statically links AnTT and musl. (`README.md`)
- Debug info: function names only, no line or unwind tables. (`rattle_docs_GUIDE.md`, "What is missing")

### 1.4 Language

- Rust-like: structs, enums, pattern matching, generics, traits, closures, `async`. Single ownership with `&` and `&mut`. (`rattle_docs_GUIDE.md`)
- Ownership is **linear by default**. A value must be consumed exactly once unless the type implements `Drop` (affine) or `Copy`. Generic `T` is linear unless bounded by `T: Drop`. (`rattle_docs_GUIDE.md`, "Types are linear unless they implement Drop")
- Error handling: `Option`/`Result` exist. **A panic aborts the process** (SIGILL, no unwinding, no destructors). `catch_unwind` never returns `Err`. A stack overflow kills the process silently with SIGTRAP. (`rattle_docs_GUIDE.md`, "Panics abort"; `std_README.md`)
- Arithmetic, indexing and casts create proof obligations. There are no runtime overflow checks. The Rust dialect (`#![dialect(Rust)]` or `.rs` files) turns them back into panics and gives memory-safety proofs with no manual effort. (`rattle_docs_GUIDE.md`, "Starting without proofs")
- Contract kinds: none (no UB, may panic or loop), `requires`, `ensures`, `#[never_panics]`, `#[total]` (terminates; "a system call may block, so total code does no IO"), `#[unconfined]` (may exit and do any IO). (`rattle_docs_GUIDE.md`)
- **Effect on servers:** a `main` that prints must be `unconfined`, so it "can't be total or have an `ensures`". (`rattle_docs_GUIDE.md`) A server can be memory-safe, but its top level can't carry a functional contract. Proofs are about pure or `io`-claimed functions underneath it.
- Missing language features: `static mut`, `union`, `repr(packed)`, `repr(C)` on enums, `asm!`, `core::arch`, `include_bytes!`, proc macros, build scripts. (`rattle_docs_GUIDE.md`; `rattle_docs_REFERENCE.md`)
- Floats: arithmetic must be proved NaN-free. `MaybeNan<f64>` allows NaN. (`rattle_docs_GUIDE.md`) Relevant to nutrition math.

### 1.5 Standard library modules actually present

Crates: `core`, `alloc`, `std`, `os`, `heap`, `arena`, `bump`, `access`, `global` (`rattle_README.md` layout; `tree.txt`). From `std_README.md`:

- Types and collections: `Arc`, `Rc`, `String`, `Vec`, `Box`, `HashMap`/`HashSet`, `BTreeMap`/`BTreeSet`, `BinaryHeap`, `VecDeque`, `LinkedList`, `Cow`, formatting (`format!`, `write!`; `{}` contracts for numbers, bool, char, str, String).
- IO: `io` (`Read`/`Write`/`BufRead`/`Seek`, vectored IO, `StdinSession`/`StdoutSession`), `fs` (`File`, `OpenOptions`, `ReadDir`, metadata, rename, create/remove dir, `fs::logged::Logged` for contract claims), `path`, `env`/`Args`.
- Concurrency: `thread` (`spawn`, `Builder`, scoped threads, `JoinHandle`, `thread_local!`), `sync` (`Mutex`, `RwLock`, `Condvar`, `Once`, `OnceLock`, `LazyLock`, `Barrier`, `KeyedMutex`, `Mutex<T, Leveled>` for proven deadlock freedom), `mpsc` (**only in the Rust dialect**), `task::Waker`.
- System: `time` (`Instant`, `SystemTime`, `Duration`, `sleep`), `signal::Signals` (7 signals), `process` (`id`, `exit`; **no `Command`**), `net` (address types and parsing, **sockets**, `net::dns` resolver), `os::linux` (thin wrappers over **some** syscalls; no `mmap`, `mprotect`, `sigaltstack`, `io_uring`).
- Spec files in `tree.txt` match this list: `std/specs/System/{Fs,Io,Net,NetRanges,NetReading,Linux,Path,Env,Signals,Messages,...}.antt`, `std/proofs/System/Linux/Sockets.antt`, `std/proofs/System/Net/{Addresses,Ipv4,Ipv6,Parsing,Showing,...}.antt`, `Time.antt`, `Vectored`.
- `core`: UTF-8 and UTF-16 (`core/src/str/utf8.rt`, `char/utf16.rt`), `char/unicode.rt`, `third_party/unicode.rt`. Beyond ASCII, case mapping "promise[s] only to return" (`std_README.md`).
- Sockets: the README mentions `recvfrom`, `send_to`, `poll`, `send_message`/`receive_message`, and tests tagged `needs_loopback`. Contracts are weak: "nothing says that `poll` answers for each entry ... or that `recvfrom` gives a sender". Sockets need `unconfined` code. (`std_README.md`)
- Name search of `tree.txt` found no file for: TLS, SSL, SQLite, HMAC, AES, bcrypt, argon2, base64, HTTP, TCP framing, PNG/JPEG, tz database. SHA-256 exists only inside the compiler (`compiler/interpreter/src/denotation/sha256.rt`, `compiler/lemmas/src/Sha256.antt`, `compiler/backend/codegen/baseline/src/vector/sha256.rt`). It is not a library crate. DEFLATE exists only as the zlib **example** (`rattle/examples/zlib/format/src/deflate.rt`).

### 1.6 Concurrency and async

- Threads are pthreads; a program ends via libc `exit`. (`ffi_README.md`) Proven deadlock freedom exists only for `Mutex<T, Leveled>`, and only if `main` is `#[total]`, which means no IO. (`rattle_docs_GUIDE.md`, "Threads")
- Plain `Mutex`, `Condvar`, `Once`, `mpsc` and stdout are proved memory-safe but **not** proved to wake. "A lost wake ... could hang it." (`rattle_docs_THREAT_MODEL_DETAILS.md`)
- `Condvar` has no timed wait in plain Rattle. The dialect's has one. `recv_timeout` needs an `unconfined` function. (`std_README.md`)
- `async fn`/blocks and pinned futures are language features. `Waker` and `Task` exist in `std::task`. An executor, reactor, or `epoll`/`io_uring` wrapper was **not found in local sources**.
- Thread-spawn failure aborts, except through `Builder`. (`std_README.md`)

### 1.7 What is proved and what is trusted (TCB)

Guarantees for a verified build, if the TCB is correct (`rattle_docs_THREAT_MODEL.md`): no undefined behavior for any input and schedule; `main`'s contract holds; termination if `main` is total, no thread is starved and Linux answers. **Not** guaranteed: time, memory use, side channels (so no constant-time proofs), stack/heap/thread exhaustion (the backend theorem allows a stack overflow at any call, so a program that overflows immediately satisfies any contract), or what files end up holding.

Trusted base:

1. AnTT kernel, elaborator and cache. "No person has read the kernel line by line."
2. The front end (source to MIR). It "silently miscompiles some programs" and accepts some it shouldn't. An audit by AI agents "found dozens of bugs in the front end, foreign code support and contracts. Some are still open and unlisted."
3. The semantics of MIR, the program logic's definitions and the theorem statements, plus **std's contracts**, which rule out use after free and heap overflow.
4. The x86 and Linux models, which are tested but not proved to match real hardware.
5. The driver, and the `rattle` executable (unverified; links AnTT and musl).
6. Bazel, the build rules, caches and SHA-256.

Known holes (`rattle_docs_THREAT_MODEL.md`): stale AnTT caches have accepted false statements; custom axioms can change meaning with build order; editing during a build; misleading contracts (`Some LIMIT` in a pattern binds a new variable); a library that builds can still have a false contract. Contracts and specs must be reviewed by a human.

### 1.8 FFI and how its contracts are treated

(`ffi_README.md`; `rattle_docs_THREAT_MODEL.md`, "With foreign code"; `rattle_docs_GUIDE.md`, "What is missing")

- C: `unsafe extern "C" { fn ...; }`. Allowed types are numbers, `bool`, `char`, raw pointers, references, `NonNull`, `extern "C" fn`, `#[repr(C)]` structs, integer-repr enums and slices (as pointer plus length). Variadics need one declaration per argument list. Callbacks and exports use `extern "C" fn` and `#[unsafe(no_mangle)]`.
- Rust: `extern "Rust"` with `#[rust_path]`/`#[rust_name]`. Opaque types are `Box`ed. Parameters are limited to scalars, opaque types, slices of scalars and `&str`. `rattle shims` generates Rust shims so rustc rejects a wrong signature. A Rust panic aborts the process.
- Build: Bazel `cc_deps`/`rust_deps`. "The image is linked with Rust's toolchain and std even if there are only `cc_deps`." Foreign code runs on the caller's stack with a guard, **100 KiB by default** (`--foreign-stack`). Rattle threads are pthreads; libc starts the process.
- **A foreign function's contract is taken as an axiom. No proof checks it. "One false axiom voids every guarantee, including memory safety."** A binary's `.verdict.axioms` lists them. The proof of such a program is only down to MIR, so the backend's handling of it, the linker, libc and everything else in the executable are also trusted. "No theorem covers the resulting executable." The README's open questions list this as unsolved ("Proving FFI").
- Unchecked assumptions on the foreign side: it meets the `requires`, passes valid values, keeps the default float mode, never unwinds past a Rattle frame, and doesn't raise `ulimit -s`.
- **Calls from foreign code into Rattle** (`rattle_exports`/`rattle_join`, a Rattle library inside a C or other host process): "A program that foreign code calls into needs `proved = False`" (`rattle_docs_GUIDE.md`), and a verdict "refuses an `extern "C" fn`". So Rattle can be embedded as a library today, but **only without a verdict**. This decides section 3, option C.
- A Rattle binary can't start processes (no `Command`), but a foreign host can start a Rattle binary and talk to it by stdin/stdout. `tests/programs/cat` (README quick start) proves a program that copies its input.

### 1.9 AnTT

- A dependent type theory and proof assistant "similar to Agda or Lean". It implements Cartesian cubical type theory with higher inductive types. (`README.md`; `rattle_docs_GUIDE.md`)
- Written in Rust (Cargo; the "production implementation of AnTT in Rust" is trusted), with a checked library `antt/lib` and `antt/mathlib` (over 230,000 theorems translated from Lean's Mathlib; a 1.4 GB proof of the Generalized Riemann Hypothesis, "not peer-reviewed yet"). (`README.md`)
- It can also run programs. It is the bootstrap stage for the compiler. (`rattle_README.md`)
- Useful for Nutreek: state specs such as "kcal total = sum of weight x kcal per 100 g / 100 with correct rounding" over naturals or reals. `examples/rounding`, `examples/ray_tracer` (specification proved over real numbers down to floating point) and `examples/exprc` (a verified compiler whose theorem is one line) show the style. The example READMEs are not local, so their details are **not found in local sources**.
- AnTT's own trusted base is described in `antt/README.md#trusted-base`, which is not local.

### 1.10 Known limits (consolidated)

- x86-64 Linux only. AnTT, Bazel and Rust are needed to build.
- Std is incomplete: no process spawning, partial syscalls, many contracts missing ("you can't prove anything that depends on what some iterators yield"). All but a few modules are proved safe. (`rattle_docs_GUIDE.md`)
- The proof generator can fail on valid code, and very large functions can hit AnTT's step limit.
- Large types can abort at run time even in verified programs. Stack depth is not provable.
- `HashMap` default hasher has a fixed seed. Use `RandomState` for attacker-chosen keys. (`std_README.md`)
- Time and memory bounds, liveness and constant time are unprovable. (`README.md`, open questions)
- `Rc`/`Arc` equality compares contents, so cyclic values overflow the stack.

## 2. Capability matrix

**Totals: GREEN 3 / YELLOW 14 / RED 5 (22 rows).**

| # | Nutreek need | Rating | Evidence | Workaround | Trust-boundary impact | Effort |
|---|---|---|---|---|---|---|
| 1 | HTTP server | YELLOW | std has sockets, `poll`, `net` addresses, vectored IO (`std_README.md`; `proofs/System/Linux/Sockets.antt`). No HTTP crate in `tree.txt`. Socket contracts are weak. No executor, no `epoll`. | Hand-written HTTP/1.1 parser and router in pure Rattle (parser is a good verified target), thread per connection. TLS terminated by a reverse proxy (Caddy/nginx) in front. | Server `main` must be `unconfined`, so there is no top-level contract. Memory safety and a verified request parser are still possible. Liveness unprovable. | L |
| 2 | Outbound HTTPS (OpenFoodFacts, recipe import) | RED | No TLS or X.509 in std or tree. DNS resolver exists (`net::dns`). | (a) FFI to C TLS lib or Rust `rustls` through `extern "Rust"` shims. (b) Sidecar/egress proxy doing TLS, with Rattle speaking plaintext HTTP to localhost. (c) Pure Rattle TLS 1.3 + X.509 + trust store: XL. | (a) TLS library is entirely axiom territory. Rustls plus ring/aws-lc become TCB. (b) TLS outside the process. Parsing of responses stays in Rattle. | L (FFI) / XL (pure) |
| 3 | SQLite with FTS5 | YELLOW | No SQLite in tree. C FFI is documented (`ffi_README.md`). | Compile the SQLite amalgamation with `-DSQLITE_ENABLE_FTS5` in `cc_deps`, and write a safe Rattle wrapper (opaque handle, owned statement types). Or `rusqlite` (bundled) via `extern "Rust"`. Set `--foreign-stack` above 100 KiB. | All DB behavior is axioms, so the DB layer is trusted. Rattle gives safe-wrapper typing and verified query-building and row-decoding code. | L |
| 4 | Password hashing (bcrypt/argon2) | YELLOW | No implementation in tree. | FFI to libsodium/libargon2, or port argon2id (needs BLAKE2b) in pure Rattle. | FFI: axioms. Pure: functional spec checkable against RFC 9106 vectors, but "nothing about side channels" is provable. | M |
| 5 | HMAC (SHA-1/256) | YELLOW | SHA-256 exists only inside the compiler (`compiler/.../sha256.rt`), not as a std module. | Port SHA-1/SHA-256/HMAC into a Nutreek crate (specs can follow FIPS 180-4). Reuse the compiler's SHA-256 code as a starting point. | Pure Rattle, so it is verified for memory safety and functional correctness. Constant-time is unprovable. | S-M |
| 6 | AES-GCM secret sealing | YELLOW | No AES in tree. `asm fn` is verified against its contract, but `core::arch` is missing. | Pure software AES (table-based, so cache-timing leaky) or FFI to libsodium/BoringSSL. A verified `asm fn` using AES-NI is possible but expensive. | FFI: axioms for a security-critical primitive. Pure: correct but not side-channel safe. | M-L |
| 7 | TOTP | YELLOW | Built from HMAC-SHA1 plus `SystemTime` (exists), base32 (not found). | Pure Rattle over row 5. | Pure and verifiable (RFC 6238 vectors). | S |
| 8 | WebAuthn passkeys | RED | No CBOR, COSE, ECDSA/EdDSA/RSA, or base64url. | CBOR and COSE parsers in pure Rattle (good verified targets) plus signature verification via FFI (libsodium for Ed25519, OpenSSL/BoringSSL for P-256) or a sidecar verifier. | Signature verification is the security core and ends up as an axiom. | XL |
| 9 | OIDC SSO with JWT | RED | Needs rows 1, 2, 11 plus RS256/ES256 signature verification and JWKS fetch. None are present. | Same as rows 2 and 8. Compose from a JSON parser, base64url and FFI-backed signatures. | Token validation is the whole point. Verified JWT-claims logic is possible, with the signature as an axiom. | XL |
| 10 | SMTP | RED | Sockets exist. TLS and STARTTLS don't, and no SASL or MIME. | Relay through a local MTA over plaintext on localhost or a Unix socket (then YELLOW, M). Direct to a provider needs row 2. | Credentials and message integrity depend on the relay or TLS library. | L (direct) / M (relay) |
| 11 | JSON | YELLOW | No JSON crate in tree. | Hand-written parser and printer in pure Rattle. Verify "parse after print = id" and "never panics". | Pure, fully verifiable. | M |
| 12 | HTML templating | YELLOW | Formatting exists. No `include_str`, no proc macros, no build scripts, so no compile-time templates. | Runtime template engine in Rattle, or typed builder functions with a verified escaping function. | Pure. Escaping correctness can be proved (XSS safety is a good spec). | M |
| 13 | Image decode and resize | RED | No image codecs in tree. The zlib example has verified DEFLATE compressor and decompressor, but no PNG/JPEG codecs. | FFI to libjpeg-turbo/libpng/libwebp/libvips (or Rust `image` crate through shims), or an image-resize sidecar. | Image parsers are the worst attack surface. All of it becomes axiom territory in-process. A sidecar contains the risk. | L |
| 14 | gzip | YELLOW | Verified **compressor and decompressor** for the `zlib` format (RFC 1950/1951, Adler-32 checksum) exist as an example in three variants: lean-zip translation, faster, and hand-written AVX-512 (`rattle/examples/zlib`, `README.md`). The gzip wrapper itself (RFC 1952: header, CRC32, ISIZE) is not covered. | Reuse the zlib example crate for DEFLATE both ways. Write only the small gzip header/CRC32 wrapper in Rattle, or FFI to zlib. A reverse proxy can compress responses. | Both DEFLATE directions are proved. Only the gzip wrapper adds scope. | S |
| 15 | Filesystem | GREEN | `std::fs`, `File`, `OpenOptions`, `ReadDir`, rename, metadata, `fs::logged::Logged`, `Path`, with specs under `std/specs/System/{Fs,Files,Path}` (`std_README.md`). | None. Limits: no `mmap`, no creation time, `home_dir` reads `/etc/passwd`. | A verified IO claim covers the program's own system calls only. | S |
| 16 | Timers and background jobs | YELLOW | Clocks and `sleep` exist but need `unconfined` code. Plain `Condvar` has no timed wait. No timer wheel or cron library. | Worker threads with `sleep`-loops, or the dialect's timed `Condvar`. A scheduler in a Nutreek crate. | Jobs can't carry termination proofs (they do IO). | M |
| 17 | Threads and concurrency (async excluded) | GREEN | `thread`, scoped threads, `Mutex`, `RwLock`, `Condvar`, `Once`, `thread_local!`, `mpsc` (dialect only) (`std_README.md`). Deadlock-freedom proofs exist for `Leveled` mutexes. | Use the dialect's `mpsc` for job queues. The async executor is missing, so use threads. | Plain locks are proved memory-safe only. A lost wake can hang. | S |
| 18 | Time and timezones | YELLOW | `Instant`, `SystemTime`, `Duration` with exact nanosecond arithmetic (`specs/System/Time.antt`). No calendar and no tz database. | Port a civil-time library. Parse TZif files from `/usr/share/zoneinfo` (mounted in the Docker image) via `fs`. | Pure after the file read. Calendar math is a good verified target. | M-L |
| 19 | Unicode and i18n | YELLOW | UTF-8/UTF-16 and basic char tables in `core`. Non-ASCII case mapping "promise[s] only to return". No normalization, collation, locale or plural rules. | Own message catalogs, with plural rules hand-ported. NFC/NFKC and case folding tables ported or FFI. FTS tokenizing stays in SQLite. | Mostly pure. | M |
| 20 | Embedded static assets | YELLOW | No `include_bytes!`, no build scripts, no proc macros (`rattle_docs_GUIDE.md`). | Ship assets in the image and read them at start-up (loses "single binary"), or generate an `.rt` file with byte arrays from a script. A `vec!` of about 200,000 elements hits the macro step limit, so use `Vec::from([..])` (`std_README.md`). | None. Pure data. | S (runtime read) / M (generated) |
| 21 | Logging | GREEN | `println!`/`eprintln!`, `format!`, stdout/stderr, `io::write` (`std_README.md`). | Small structured-log crate. | Logging code must be `unconfined`, so it can't live inside verified pure functions. Keep it in the shell layer. | S |
| 22 | Sessions and CSPRNG | YELLOW | Session store maps are available (`HashMap`+`Mutex`). A CSPRNG source: `RandomState` implies an entropy source in std ("making one of those is IO"), but no `getrandom` wrapper was found locally. | Read `/dev/urandom` via `File`. Cookie signing needs row 5. | Entropy quality is trusted. Token comparison is not constant-time. | S-M |

## 3. Architecture options

Three options, evaluated on: what stays formally verified, trusted base, cost, and the project's own advice.

### Option A: Full Rattle (everything in Rattle, pure)

- Needs rows 2, 8, 9, 10 and 13 written natively: TLS 1.3 and X.509, ECDSA/Ed25519 verification, CBOR/COSE, image codecs, SMTP. **Inference:** this is multi-person-year work, and no library exists.
- Pros: the strongest story. Memory safety across the whole program, plus functional contracts where we write them. A single toolchain, a single static binary.
- Cons: a verified TLS or WebAuthn implementation needs proofs the repo has no precedent for (zlib decoding is the closest precedent). The trusted base still includes the front end (silently miscompiles some programs), the machine model and the unproved `rattle` executable. The top-level server can't have a contract, and constant-time can't be proved. Rattle can't start processes, so there is no sidecar escape hatch.
- **What stays verified:** everything written in Rattle, down to MIR and the backend theorem, assuming the TCB. Not feasible as a first move.

### Option B: Rattle with C/Rust FFI for SQLite, TLS, crypto and images

- Pros: closest to "rewrite in Rattle". Rattle owns HTTP, routing, JSON, templating, domain logic and the safe wrappers. Existing battle-tested libraries do the heavy lifting.
- Cons:
  - **One false axiom voids every guarantee, including memory safety**, and nothing checks axioms. SQLite, rustls/OpenSSL and image libraries have huge APIs, so the axioms are large and hard to get right.
  - A program with foreign code gets a weaker verdict: "verified down to MIR" only, and the linker, libc and backend handling are trusted too. The README lists "Proving FFI" as an open problem.
  - The foreign stack is 100 KiB by default and image linking uses Rust's toolchain. Constructors and signals have caveats. Foreign threads and `fork` are warned about (`ffi_README.md`).
  - Bazel + rustup + a 4-6 hour first build, and a second build system next to Go.
- **What stays verified:** the pure Rattle crates (JSON, parsers, domain math), but a false axiom can still break them. Honest summary: Rattle then provides typed wrappers and verified logic, not an end-to-end proof.

### Option C: Verified Rattle domain core plus a Go (or Rust) shell

- Keep the Go server for HTTP, TLS, SQLite, sessions, crypto, WebAuthn, OIDC, SMTP, images, gzip and templates, all of which are mature there.
- Extract a pure **domain core** into Rattle. Candidates: nutrition arithmetic (kcal and macros per serving, unit conversion, recipe scaling and rounding), portion and meal-plan rules, input validators, and parsers for untrusted text (JSON-LD/recipe import, quantity strings, CSV/barcode formats). These are the parts where a proof pays off, and they need no unsupported std features.
- Boundary choices:
  1. **Separate process over stdin/stdout or a Unix socket (recommended).** The Rattle binary has no foreign code, so it keeps a full verdict and an IO claim over its reads and writes (the `cat` program is the pattern). Go starts and supervises it (`os/exec`). Cost: a framing protocol, serialization (a verified parser on the Rattle side), a supervisor with restart, latency in the tens of microseconds per call (**inference**).
  2. **In-process C ABI** (`rattle_exports` plus `rattle_join`, called through cgo). Lower latency, but "a program that foreign code calls into needs `proved = False`". The result is **unverified** code, which defeats the point. It also has hazards with goroutine stacks, `-z nodelete` shared objects and dynamic linking against a glibc/musl image. Not recommended.
- Pros: small attack surface for Rattle's weaknesses. Nutreek's current security-critical code (passwords, tokens, passkeys) stays on the audited Go ecosystem, in line with Rattle's "do not use for production" notice. Incremental, reversible, and the Go tests act as a differential oracle. The core's theorem is a full-strength verdict because no foreign code is linked.
- Cons: the shell, TLS, SQLite, auth and so on are **not verified**. The boundary is a new trust and failure point (protocol bugs, a crashed core, a stack overflow aborting the core process). The guarantee is "this function is correct", not "Nutreek is correct". Two toolchains (Go and Bazel) in CI and Docker, x86-64-only for the core binary (**no ARM images**), and the Docker host must satisfy the model's assumptions (Linux 6.18-like kernel, no seccomp blocking needed calls).
- **What stays verified:** the core binary's memory safety and its functional contracts (given the TCB in section 1.7). Everything in Go is as safe as before and no safer.

### Recommendation

**Option C, scoped as a spike-gated pilot, not a rewrite.** Reasons:

- Rows 2, 8, 9, 10 and 13 are RED and would need either XL work or the FFI axioms that destroy the guarantee Rattle is being adopted for.
- The authors say not to deploy Rattle for security-sensitive use, and upstream is unmaintained. A rewrite of the auth stack now would bet a production app on a research preview.
- C is the only option where the verified part keeps a full verdict (no foreign code, process boundary), so the proof is worth having.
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
| S6 | Rust/C FFI feasibility (only if B is still considered) | Link the SQLite amalgamation with FTS5 behind a safe wrapper. Read the printed `.verdict.axioms`. | An FTS5 `MATCH` query works. The axiom list is readable and small enough to review. Record the foreign-stack setting needed. | M |
| S7 | TLS decision | Evaluate `rustls` via `extern "Rust"` shims vs a sidecar for outbound HTTPS. | An OpenFoodFacts fetch succeeds with the documented trust boundary. | M-L |
| S8 | Crypto vectors | HMAC-SHA1/256, SHA-256, base32 and TOTP in pure Rattle against RFC vectors. | All RFC 4231/6238 vectors pass. Proof of "no UB, never panics". | S-M |
| S9 | Upstream risk | Check issue tracker and fork policy (not local). Fix a known front-end miscompile in a fork as a drill. | Written decision on who maintains a fork. | S |

## 5. Verified facts vs inferences

### Verified in local sources (quoted or directly stated)

- Research preview, unmaintained, no contributions, not security audited, "do not use for production". (`README.md`)
- x86-64 Linux only, no glibc. Bazel-driven monorepo. No package registry, proc macros, build scripts or `include_bytes!`. (`README.md`; `rattle_README.md`; `rattle_docs_GUIDE.md`; `rattle_docs_REFERENCE.md`)
- Build needs AVX2, 16 GiB (32 GiB and 4-6 h for bootstrap). (`rattle_README.md`)
- Front end is trusted and has known silent miscompilations. AnTT kernel is new and not line-by-line human-read. The x86/Linux model is tested, not proved. The `rattle` executable is unverified. (`rattle_docs_THREAT_MODEL.md`)
- Panics abort. Stack overflow aborts and is allowed by the backend theorem. No time, memory or side-channel guarantees. (`rattle_docs_THREAT_MODEL.md`; `rattle_docs_GUIDE.md`)
- FFI contracts are axioms, unchecked, and a false one voids all guarantees. A program with foreign code is verified to MIR only. A program called by foreign code needs `proved = False`. (`ffi_README.md`; `rattle_docs_GUIDE.md`; `rattle_docs_THREAT_MODEL.md`)
- Rust and C FFI mechanisms and their type restrictions. Foreign stack default 100 KiB. (`ffi_README.md`)
- std contents as listed in section 1.5: `fs`, `io`, threads and locks, sockets and `net::dns`, `time`, collections, formatting. No `Command`. (`std_README.md`)
- The zlib example decompresses DEFLATE with a verified implementation. (`README.md`; `tree.txt`)
- SHA-256 exists inside the compiler. No library crate for TLS/SQLite/HMAC/AES/argon2/base64/JSON/HTTP/image/tzdata by file name in `tree.txt`.

### Inferences (not confirmed by anything local)

- All effort estimates (S/M/L/XL) and the 10,000 req/s and latency figures.
- That WSL2 works as a Rattle build or run host, and that the Docker default seccomp profile permits verified binaries.
- That `std` has no TLS or JSON or crypto code at all. The tree lacks `std/src`, so this is based on READMEs, specs and file names.
- That a `getrandom` wrapper or an entropy source exists for CSPRNG use beyond `RandomState`'s implied one.
- That linking SQLite's amalgamation or rustls through Bazel `cc_deps`/`rust_deps` works without surprises. The docs describe the mechanism, but no example in local files uses a large library.
- That the `.rs` dialect can compile arbitrary third-party Rust, which is not claimed. Only a Rust dialect for Rattle's own code is.
- That Go can supervise a Rattle process cleanly. This is ordinary OS behavior, but untested here.
- That Nutreek has no ARM deployment targets. Nutreek's deployment matrix was not part of this input, so it should be checked.

### Not found in local sources

- Whether prebuilt `rattle` binaries are published, and any version number or release tag.
- The contents of `std/src`, the specs, the example READMEs, `antt/README.md#trusted-base`, `antt/docs/overview.md`, `x86-model/` claims.
- The open-issue list and the full "known holes" in AnTT's soundness record.
- An async executor, `epoll`, timers, or a CSPRNG API in std.
