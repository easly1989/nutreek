// Package language checks the codes Accept-Language may use in Rust
// (rust/crates/nutreek-domain/src/language_codes.rs): they are asked of Go, one by one.
//
//	go test ./oracle/language            # the committed codes are those Go knows
//	go test ./oracle/language -update    # write them again
package language

import (
	"flag"
	"fmt"
	"os"
	"strings"
	"testing"

	"github.com/amon2126/nutreek/internal/i18n"
	"golang.org/x/text/language"
)

const golden = "../../rust/crates/nutreek-domain/src/language_codes.rs"

var update = flag.Bool("update", false, "write "+golden)

const (
	letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
	digits  = "0123456789"
)

// codes lists, in order, the texts of n characters of an alphabet that pass keep.
func codes(alphabet string, n int, keep func(string) bool) []string {
	var out []string
	var add func(string)
	add = func(s string) {
		if len(s) < n {
			for _, c := range alphabet {
				add(s + string(c))
			}
		} else if keep(s) {
			out = append(out, s)
		}
	}
	add("")
	return out
}

func TestCodes(t *testing.T) {
	// known: Go parses the tag. A header with one it does not is English as a whole.
	known := func(prefix string) func(string) bool {
		return func(s string) bool {
			_, err := language.Parse(prefix + s)
			return err == nil
		}
	}
	// gives: the code exists and the header around it is answered with this language.
	gives := func(lang, before, after string) func(string) bool {
		exists := known(before)
		return func(s string) bool { return exists(s) && i18n.Match(before+s+after) == lang }
	}

	var b strings.Builder
	b.WriteString("//! Written by `go test ./oracle/language -update`: do not edit. Codes have a fixed width and are\n//! sorted, one after the other.\n")
	list := func(doc, name string, all []string) {
		fmt.Fprintf(&b, "\n/// %s\npub const %s: &str = \"", doc, name)
		text := strings.Join(all, "")
		for len(text) > 0 {
			n := min(96, len(text))
			b.WriteString("\\\n" + text[:n])
			text = text[n:]
		}
		b.WriteString("\";\n")
	}
	list("Languages of two letters.", "LANGUAGES_2", codes(letters, 2, known("")))
	list("Languages of three letters.", "LANGUAGES_3", codes(letters, 3, known("")))
	list("Scripts.", "SCRIPTS", codes(letters, 4, known("und-")))
	list("Regions of two letters.", "REGIONS_2", codes(letters, 2, known("und-")))
	list("Regions of three digits.", "REGIONS_3", codes(digits, 3, known("und-")))
	// Latin is taken for Italian, so it loses only to a language that is taken for English.
	list("Languages whose readers are taken to know English.", "LIKE_ENGLISH_2", codes(letters, 2, gives("en", "", ",la")))
	list("The same, of three letters.", "LIKE_ENGLISH_3", codes(letters, 3, gives("en", "", ",la")))
	// With a region Go looks at the script too, and Latin wins over one written otherwise.
	bare := func(s string) bool { return gives("en", "", ",la")(s) && gives("it", "", "-GB,la")(s) }
	list("Those of LIKE_ENGLISH_2 not written in the Latin script: with a region they are not.", "OTHER_SCRIPT_2", codes(letters, 2, bare))
	list("The same, of three letters.", "OTHER_SCRIPT_3", codes(letters, 3, bare))
	list("Languages whose readers are taken to know Italian.", "LIKE_ITALIAN_2", codes(letters, 2, gives("it", "", "")))
	list("The same, of three letters.", "LIKE_ITALIAN_3", codes(letters, 3, gives("it", "", "")))
	list("Regions where people speak English, for a tag without a language.", "ENGLISH_REGIONS", codes(letters, 2, gives("en", "und-", ",it-CH")))
	list("Regions where people speak Italian.", "ITALIAN_REGIONS", codes(letters, 2, gives("it", "und-", "")))
	list("Regions whose English counts as American.", "AMERICAN_REGIONS", codes(letters, 2, gives("en", "en-", ",it-CH,en-AU")))

	if *update {
		if err := os.WriteFile(golden, []byte(b.String()), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	got, err := os.ReadFile(golden)
	if err != nil {
		t.Fatal(err)
	}
	if strings.ReplaceAll(string(got), "\r\n", "\n") != b.String() {
		t.Errorf("%s is not what Go knows: run with -update", golden)
	}
}
