# S16: zone data and daylight saving

**Verdict: the zone data goes into the binary; local times go through `zone::instant`, not through jiff's own rule.**

## Evidence
- `go test ./oracle/zone` records `time.Date` for each quarter of an hour of the days around every clock change of 2010-2025 in 19 zones (midnight changes, half an hour, two hours, Ramadan, the day Apia skipped, old names).
- `cargo test -p nutreek-domain --test zones`: `zone::instant` gives the same on all of them, with the embedded data. jiff's default rule differs on 1036 of those quarters.
- Tried once by hand: all 598 zone names of Go load from jiff's data.

## Decision taken here
Feature `tzdb-bundle-always` of `jiff`: the data of the system is used when there is one, the embedded copy otherwise. The binary then does not depend on the image. New zone rules arrive with an update of `jiff-tzdb` or of the base image.

## What P13 must do
- Build every reminder time with `zone::instant`. A reminder at a time that does not exist, or exists twice, then fires when Go's does.
- jiff accepts names in any case (`europe/rome`), Go on Linux does not; Go also accepts `Local`, jiff does not. A stored `Local` must be read as the server's zone.
- The zone model (OQ-43) stays open; this works with either answer.

## Deviations
None to decide.

Only CI can prove the arm64 half. These notes were written on Windows, amd64, MSVC, without Docker.
