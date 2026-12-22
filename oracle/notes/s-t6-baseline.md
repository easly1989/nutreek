# S-T6: `internal/app` and `internal/db` at the oracle commit

Run on 2026-12-22, detached checkout of `3ed29a0`:

```bash
go test -json -count=1 ./internal/app/... ./internal/db/...
```

| Package | Top-level tests passed | Failed | Skipped | Time |
|---|---|---|---|---|
| `internal/app` | 202 | 0 | 0 | 74 s |
| `internal/db` | 106 | 0 | 0 | 17 s |

Another 518 subtests passed, none failed or skipped. No test needs to be excluded.

Differences from CI, which runs `go test ./... -race` on every pull request: this run was on
windows/amd64 with Go 1.27.5 and without `-race` (no C compiler on the machine). The generated
`tailwind.css` was absent; no test needed it.
