// Package sealed checks that the secrets sealed by Go open in Rust and the reverse
// (rust/crates/nutreek-domain/src/sealed.rs). The key and the texts are made up.
//
//	go test ./oracle/sealed            # Go still opens every text of the recording
//	go test ./oracle/sealed -update    # seal the texts of the Go half again
package sealed

import (
	"encoding/json"
	"flag"
	"os"
	"strings"
	"testing"

	"github.com/amon2126/nutreek/internal/stores"
)

const golden = "../../rust/crates/nutreek-domain/tests/sealed.json"

var update = flag.Bool("update", false, "write "+golden)

type entry struct {
	Text   string `json:"text"`
	Sealed string `json:"sealed"`
}

type recording struct {
	Secret string `json:"secret"`
	// Go is sealed here; Rust is what the test of sealed.rs seals with its fixed nonces.
	Go   []entry `json:"go"`
	Rust []entry `json:"rust"`
}

func TestRecording(t *testing.T) {
	data, err := os.ReadFile(golden)
	if err != nil {
		t.Fatal(err)
	}
	var rec recording
	if err := json.Unmarshal(data, &rec); err != nil {
		t.Fatal(err)
	}
	box, err := stores.NewBox(rec.Secret)
	if err != nil {
		t.Fatal(err)
	}
	if *update {
		rec.Go = nil
		for _, text := range []string{"", "x", "made-up plugin token", "JBSWY3DPEHPK3PXP", "perché no? 🥕", strings.Repeat("long ", 200)} {
			sealed, err := box.Seal(text)
			if err != nil {
				t.Fatal(err)
			}
			rec.Go = append(rec.Go, entry{text, sealed})
		}
		out, err := json.MarshalIndent(rec, "", " ")
		if err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(golden, append(out, '\n'), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if len(rec.Go) == 0 || len(rec.Rust) == 0 {
		t.Fatal("half of the recording is missing")
	}
	for _, e := range append(rec.Go, rec.Rust...) {
		if got, err := box.Open(e.Sealed); err != nil || got != e.Text {
			t.Errorf("Open(%s) = %q, %v, want %q", e.Sealed, got, err, e.Text)
		}
	}
}
