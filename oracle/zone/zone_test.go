// Package zone records what time.Date answers on the days when the clocks change, for the times
// that do not exist or exist twice (rust/crates/nutreek-domain/src/zone.rs).
//
//	go test ./oracle/zone            # the recording still holds
//	go test ./oracle/zone -update    # write it again
package zone

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

const golden = "../../rust/crates/nutreek-domain/tests/zones.json"

var update = flag.Bool("update", false, "write "+golden)

// Zones that change at midnight, by half an hour, by two hours, downwards in summer, twice more for
// Ramadan, by a whole day (Apia, 2011), at different UTC instants, or not at all; and old names.
var zones = []string{
	"Europe/Rome", "Europe/London", "Europe/Dublin", "America/New_York", "America/Havana", "America/Santiago",
	"America/Sao_Paulo", "Asia/Beirut", "Africa/Cairo", "Africa/Casablanca", "Australia/Lord_Howe",
	"Antarctica/Troll", "Pacific/Chatham", "Pacific/Apia", "Asia/Kolkata", "Asia/Calcutta", "Europe/Kiev", "US/Eastern", "UTC",
}

// The years are past, so that new rules do not change the recording.
const from, to = 2010, 2025

// day gives the offset time.Date chose for each quarter of an hour, as "offset in minutes * times".
func day(d time.Time, loc *time.Location) string {
	out, last, n := "", 0, 0
	flush := func() {
		if n > 0 {
			out += fmt.Sprintf("%d*%d ", last, n)
		}
	}
	for q := range 96 {
		wall := d.Add(time.Duration(q) * 15 * time.Minute)
		got := time.Date(d.Year(), d.Month(), d.Day(), 0, q*15, 0, 0, loc)
		offset := int(wall.Sub(got) / time.Minute)
		if offset != last {
			flush()
			last, n = offset, 0
		}
		n++
	}
	flush()
	return out[:len(out)-1]
}

func TestRecording(t *testing.T) {
	// The data that comes with Go, not the one of this machine.
	root, err := exec.Command("go", "env", "GOROOT").Output()
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("ZONEINFO", filepath.Join(strings.TrimSpace(string(root)), "lib", "time", "zoneinfo.zip"))
	got := map[string]map[string]string{}
	for _, name := range zones {
		loc, err := time.LoadLocation(name)
		if err != nil {
			t.Fatal(err)
		}
		days := map[string]string{}
		for d := time.Date(from, 1, 1, 0, 0, 0, 0, time.UTC); d.Year() <= to; d = d.AddDate(0, 0, 1) {
			_, before := d.Add(-24 * time.Hour).In(loc).Zone()
			_, after := d.Add(48 * time.Hour).In(loc).Zone()
			if before != after || d.YearDay() == 1 {
				days[d.Format("2006-01-02")] = day(d, loc)
			}
		}
		got[name] = days
	}
	out, err := json.MarshalIndent(got, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	out = append(out, '\n')
	if *update {
		if err := os.WriteFile(golden, out, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	want, err := os.ReadFile(golden)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(out, bytes.ReplaceAll(want, []byte("\r\n"), []byte("\n"))) {
		t.Errorf("time.Date answers differently from %s: read the difference, then run with -update", golden)
	}
}
