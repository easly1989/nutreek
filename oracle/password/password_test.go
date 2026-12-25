// Package password checks that the password hashes of Go are read by Rust and the reverse
// (rust/crates/nutreek-domain/src/password.rs). The passwords are made up.
//
//	go test ./oracle/password            # Go still reads every hash of the recording
//	go test ./oracle/password -update    # hash the passwords of the Go half again
package password

import (
	"encoding/json"
	"flag"
	"os"
	"strings"
	"testing"

	"golang.org/x/crypto/bcrypt"

	"github.com/amon2126/nutreek/internal/auth"
)

const golden = "../../rust/crates/nutreek-domain/tests/password.json"

var update = flag.Bool("update", false, "write "+golden)

type entry struct {
	Password string `json:"password"`
	Hash     string `json:"hash"`
}

type recording struct {
	// Rust is what the test of password.rs hashes with its fixed salts.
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
	if *update {
		rec.Go = nil
		full := strings.Repeat("0123456789ab", 6)
		for _, password := range []string{"8 bytes!", full, "nul\x00inside", "nul at the end\x00", "perché no? 🥕"} {
			hash, err := auth.HashPassword(password)
			if err != nil {
				t.Fatal(err)
			}
			rec.Go = append(rec.Go, entry{password, hash})
			if password == full { // only the first 72 bytes count
				rec.Go = append(rec.Go, entry{password + " and more", hash})
			}
		}
		for _, cost := range []int{4, 10, 13} {
			hash, err := bcrypt.GenerateFromPassword([]byte("another cost"), cost)
			if err != nil {
				t.Fatal(err)
			}
			rec.Go = append(rec.Go, entry{"another cost", string(hash)})
		}
		// The same algorithm under its later name.
		rec.Go = append(rec.Go, entry{rec.Go[0].Password, "$2b$" + rec.Go[0].Hash[4:]})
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
		if err := auth.VerifyPassword(e.Hash, e.Password); err != nil {
			t.Errorf("%q against %s: %v", e.Password, e.Hash, err)
		}
		if err := auth.VerifyPassword(e.Hash, "x"+e.Password); err != auth.ErrInvalidCredentials {
			t.Errorf("a wrong password against %s: %v", e.Hash, err)
		}
	}
}
