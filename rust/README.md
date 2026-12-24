# Nutreek in Rust: walking skeleton

P04a of [the roadmap](../docs/porting-plan/12-implementation-roadmap.md): the Today page, read only,
on the SQLite file of the Go app. There is **no sign-in**: it shows the page of the user in
`NUTREEK_USER_ID` to whoever reaches the port, so keep it on loopback and never on real data.

| Crate | What it holds |
|---|---|
| `nutreek-domain` | the rules, number and date formats, readers of typed text, translations (embedded from `internal/`), sealed secrets and the address guard, checked on the vectors of `oracle/samples` |
| `nutreek-store` | the SQLite file: connections, migrations, backup, the queries of every table and the services on top of them (`planning`, `shopping_plan`, `onboarding`, `report`, `export`, `features`), each one transaction. The page still uses the read-only connection of `src/skeleton.rs` |
| `nutreek-web` | routes, templates and `/static` (embedded from `internal/`) |
| `nutreek` | the binary; its variables are listed in `src/main.rs` |

```bash
cd rust && cargo test                 # NUTREEK_VECTORS=<dir> for a bigger set of oracle/gen
python3 rust/compare.py               # the same pages from Go and from Rust, compared
python3 rust/roundtrip.py             # a database written by Go, then Rust, then Go
```

The checks of P04b have a note each in [spikes](../docs/porting-plan/spikes).

To open the page (`make tailwind` first, for the styles):

```bash
day=$(date +%F)
go run ./perf/gen --seed 1 --now "$day" --out <dir>/nutreek.db --secrets <dir outside the repository>/users.tsv
cd rust && NUTREEK_DB_PATH=<dir>/nutreek.db NUTREEK_USER_ID=1 cargo run --release   # http://127.0.0.1:8080
```

Or in a container. SQLite keeps an index next to a WAL file even to read it: the directory must be
writable by user 65532.

```bash
docker build -f rust/Dockerfile -t nutreek-rust .
docker run --rm -p 127.0.0.1:8080:8080 -v <dir>:/data -e NUTREEK_USER_ID=1 nutreek-rust
```
