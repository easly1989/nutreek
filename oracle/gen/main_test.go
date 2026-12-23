package main

import (
	"bytes"
	"encoding/json"
	"maps"
	"math"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"testing"
)

// Product code changed these after the pinned commit (#394, contract/deviations.md
// DV-17): the samples keep the oracle's answers, so a newer build may differ.
// oracle/after-pin holds what publicOnly answers since then.
var changedAfterPin = map[string]bool{
	"notify.publicOnly.jsonl":        true,
	"recipeimport.isBlockedIP.jsonl": true,
}

// -0.0 == 0, so a zero-value test on a struct would drop it.
func TestEncodeKeepsNegativeZero(t *testing.T) {
	type inner struct{ F float64 }
	out, err := json.Marshal(encode(struct{ In inner }{inner{math.Copysign(0, -1)}}))
	if err != nil || string(out) != `{"In":{"F":"0x8000000000000000"}}` {
		t.Fatalf("got %s, %v", out, err)
	}
}

// Two runs of the built generator, each its own process, must write the same files, and
// those must be the committed sample.
func TestDeterministicAndSampleCurrent(t *testing.T) {
	if runtime.GOARCH != "amd64" {
		t.Skip("vectors are generated on amd64 only")
	}
	// The SSRF vectors open IPv6 sockets.
	conn, err := net.ListenPacket("udp6", "[::1]:0")
	if err != nil {
		t.Skipf("no IPv6: %v", err)
	}
	_ = conn.Close()

	dir := t.TempDir()
	bin := filepath.Join(dir, "gen.exe")
	build := exec.Command("go", "build", "-o", bin, ".")
	build.Env = append(os.Environ(), "GOAMD64=v1")
	if out, err := build.CombinedOutput(); err != nil {
		t.Fatalf("build: %v\n%s", err, out)
	}
	read := func(out string) map[string]string {
		entries, err := os.ReadDir(out)
		if err != nil || len(entries) == 0 {
			t.Fatalf("reading %s: %d files, %v", out, len(entries), err)
		}
		files := map[string]string{}
		for _, e := range entries {
			data, err := os.ReadFile(filepath.Join(out, e.Name()))
			if err != nil {
				t.Fatal(err)
			}
			files[e.Name()] = string(data)
		}
		return files
	}
	run := func(name string) map[string]string {
		out := filepath.Join(dir, name)
		if msg, err := exec.Command(bin, "--seed", "1", "--n", "10", "--out", out).CombinedOutput(); err != nil {
			t.Fatalf("run: %v\n%s", err, msg)
		}
		return read(out)
	}
	first := run("a")
	for name, data := range first {
		for _, line := range bytes.Split(bytes.TrimSuffix([]byte(data), []byte("\n")), []byte("\n")) {
			if !json.Valid(line) {
				t.Fatalf("%s: not a JSON line: %s", name, line)
			}
		}
	}
	others := map[string]map[string]string{
		"a second run":   run("b"),
		"oracle/samples": read(filepath.Join("..", "samples")),
	}
	const guard = "notify.publicOnly.jsonl"
	if first[guard] != others["oracle/samples"][guard] && first[guard] != read(filepath.Join("..", "after-pin"))[guard] {
		t.Errorf("%s has neither the answers of the pinned commit nor those of oracle/after-pin", guard)
	}
	for what, other := range others {
		names := maps.Clone(first)
		maps.Copy(names, other)
		for _, name := range slices.Sorted(maps.Keys(names)) {
			if what == "oracle/samples" && changedAfterPin[name] {
				continue
			}
			if first[name] != other[name] {
				t.Errorf("%s differs from %s; to refresh the sample: go run ./oracle/gen --seed 1 --n 10 --out oracle/samples (into an empty folder)", name, what)
			}
		}
	}
}
