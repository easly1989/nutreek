package main

import (
	"context"
	"crypto/rand"
	"database/sql"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/amon2126/nutreek/internal/auth"
	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/stores"
)

func TestMain(m *testing.M) {
	auth.UseMinimumCostForTests()
	os.Exit(m.Run())
}

// tiny reaches every branch: a second user, a coach, a household, more weeks.
var tiny = profile{users: 2, ingredients: 40, imported: 5, recipes: 10, weeks: 2, people: 2, shopWeeks: 2, offProducts: 50}

// past is far from the real clock, so a CURRENT_TIMESTAMP left behind shows.
var past = time.Date(2000, 1, 10, 0, 0, 0, 0, time.UTC)

func build(t *testing.T, p profile, seed uint64) string {
	t.Helper()
	dir := t.TempDir()
	out := filepath.Join(dir, "perf.db")
	if err := generate(context.Background(), p, seed, past, out, filepath.Join(dir, "users.tsv")); err != nil {
		t.Fatal(err)
	}
	return out
}

func open(t *testing.T, dsn string) *sql.DB {
	t.Helper()
	d, err := sql.Open("sqlite", dsn)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = d.Close() })
	return d
}

// query returns every row as one line, its columns separated by "|".
func query(t *testing.T, d *sql.DB, q string) []string {
	t.Helper()
	rows, err := d.Query(q)
	if err != nil {
		t.Fatalf("%v\n%s", err, q)
	}
	defer rows.Close()
	cols, err := rows.Columns()
	if err != nil {
		t.Fatal(err)
	}
	values := make([]any, len(cols))
	pointers := make([]any, len(cols))
	for i := range values {
		pointers[i] = &values[i]
	}
	var out []string
	for rows.Next() {
		if err := rows.Scan(pointers...); err != nil {
			t.Fatal(err)
		}
		line := make([]string, len(cols))
		for i, v := range values {
			line[i] = fmt.Sprint(v)
		}
		out = append(out, strings.Join(line, "|"))
	}
	if err := rows.Err(); err != nil {
		t.Fatalf("%v\n%s", err, q)
	}
	return out
}

// dump is the logical content of a database: the schema and every row in storage
// order, without the bcrypt hashes, which are salted at random.
func dump(t *testing.T, path string) string {
	t.Helper()
	d := open(t, path)
	out := query(t, d, `SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY type, name`)
	for _, table := range query(t, d, `SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'off\_products\_fts%' ESCAPE '\' ORDER BY name`) {
		columns := query(t, d, fmt.Sprintf(`SELECT CASE name WHEN 'password_hash' THEN '''-''' ELSE '"' || name || '"' END FROM pragma_table_info('%s')`, table))
		out = append(out, table)
		out = append(out, query(t, d, fmt.Sprintf(`SELECT %s FROM %q ORDER BY rowid`, strings.Join(columns, ", "), table))...)
	}
	return strings.Join(out, "\n")
}

func TestSameSeedSameContent(t *testing.T) {
	first := dump(t, build(t, tiny, 7))
	if second := dump(t, build(t, tiny, 7)); first != second {
		a, b := strings.Split(first, "\n"), strings.Split(second, "\n")
		for i := range min(len(a), len(b)) {
			if a[i] != b[i] {
				t.Fatalf("same seed, different content at line %d:\n%s\n%s", i, a[i], b[i])
			}
		}
		t.Fatalf("same seed, %d and %d lines", len(a), len(b))
	}
	if first == dump(t, build(t, tiny, 8)) {
		t.Error("another seed gave the same content")
	}
	if today := time.Now().UTC().Format(time.DateOnly); strings.Contains(first, today) {
		t.Errorf("the real clock (%s) leaked into the dataset", today)
	}
}

func TestSmallProfile(t *testing.T) {
	d := open(t, build(t, profiles["small"], 1))
	for q, want := range map[string]string{
		`SELECT count(*) FROM users`:                              "1",
		`SELECT count(*) FROM ingredients WHERE source = 'local'`: "300",
		`SELECT count(*) FROM recipes`:                            "100",
		`SELECT count(*) FROM weekly_plans`:                       "13", // 12 of history and this one
		`SELECT count(*) FROM household_people`:                   "0",
		`SELECT week_count FROM shopping_lists`:                   "1",
		`SELECT count(*) FROM off_products`:                       "5000",
		// accents are folded, so the search path has something to find
		`SELECT count(*) > 0 FROM off_products_fts WHERE off_products_fts MATCH 'caffe'`: "1",
		`SELECT count(*) FROM pragma_foreign_key_check`:                                  "0",
		`PRAGMA integrity_check`:                                                         "ok",
	} {
		if got := strings.Join(query(t, d, q), "\n"); got != want {
			t.Errorf("%s = %s, want %s", q, got, want)
		}
	}
}

func TestGenerateRefuses(t *testing.T) {
	existing := build(t, tiny, 1)
	outside := t.TempDir()
	for name, paths := range map[string][2]string{
		"existing database":       {existing, filepath.Join(outside, "a.tsv")},
		"logins inside the clone": {filepath.Join(outside, "b.db"), "users.tsv"},
		// db.Open puts the path in a file: URI, where these cut or change it.
		"# in the path": {filepath.Join(outside, "plain.db#x"), filepath.Join(outside, "c.tsv")},
		"? in the path": {filepath.Join(outside, "plain.db?x"), filepath.Join(outside, "d.tsv")},
		"% in the path": {filepath.Join(outside, "plain%41.db"), filepath.Join(outside, "e.tsv")},
	} {
		if err := generate(context.Background(), tiny, 1, past, paths[0], paths[1]); err == nil {
			t.Errorf("%s: no error", name)
		}
	}
	if written, _ := filepath.Glob(filepath.Join(outside, "plain*")); len(written) > 0 {
		t.Errorf("wrote %v", written)
	}
}

// TestCensus runs oracle/census/census.sql as sqlite3 would, on a copy with a
// row of every stored format, and checks that it shows shapes and no content.
func TestCensus(t *testing.T) {
	ctx := context.Background()
	path := build(t, tiny, 1)

	store, err := db.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	token, err := db.NewAPITokens(store.DB, db.NewUsers(store.DB)).Create(ctx, 1, "Phone of Luca")
	must(err)
	box, err := stores.NewBox(rand.Text())
	must(err)
	sealed, err := box.Seal(rand.Text())
	must(err)
	second := db.NewTwoFactor(store.DB)
	must(second.SetPendingTOTP(ctx, 1, sealed))
	must(second.ReplaceRecoveryCodes(ctx, 1, []string{"abcde-fghjk"}))
	must(db.NewPasskeys(store.DB).Add(ctx, 1, []byte("handle"), []byte("credential"), "Laptop of Luca",
		`{"id":"c2VjcmV0","authenticator":{"signCount":3},"luca@example.com":{"Zuppa":1}}`, 3, past))
	must(db.NewIdentities(store.DB).Link(ctx, 1, "https://sso.example.com", "subject-of-luca"))
	// Written by the driver from a time.Time: the layout the plan calls unverified (U-29).
	expires := past.AddDate(1, 0, 0).Add(1500 * time.Millisecond)
	must(db.NewSubscriptions(store.DB).Grant(ctx, 1, "manual", &expires, "", "note about Luca"))
	// A text in a date column must come out masked.
	_, err = store.DB.Exec(`UPDATE users SET tour_dismissed_at = 'Luca Zuppa 12' WHERE id = 1`)
	must(err)
	must(store.Close())

	// Names can hold content too: hand-made tables and unknown JSON keys. A
	// plain connection leaves foreign keys off, so orphan rows can be planted.
	rw := open(t, path)
	for _, q := range []string{
		`CREATE TABLE "Zuppa" (id INTEGER PRIMARY KEY)`,
		`CREATE TABLE "luca@example.com" (p INTEGER REFERENCES "Zuppa"(id))`,
		`INSERT INTO "luca@example.com" VALUES (1)`,
		`INSERT INTO meals (weekly_plan_id, day_of_week, name) VALUES (999999, 0, 'x')`,
	} {
		_, err = rw.Exec(q)
		must(err)
	}
	must(rw.Close())

	script, err := os.ReadFile("../../oracle/census/census.sql")
	must(err)
	var sqlOnly strings.Builder
	for line := range strings.Lines(string(script)) {
		if !strings.HasPrefix(line, "--") {
			sqlOnly.WriteString(line)
		}
	}
	ro := open(t, "file:"+filepath.ToSlash(path)+"?mode=ro")
	var lines []string
	for statement := range strings.SplitSeq(sqlOnly.String(), ";") {
		if strings.TrimSpace(statement) != "" {
			lines = append(lines, query(t, ro, statement)...)
		}
	}
	output := strings.Join(lines, "\n")

	for _, want := range []string{
		"meta|goose_version|57",
		"check|integrity_check ok|1",
		"check|foreign_key_check total|2",
		"check|foreign_key_check meals -> weekly_plans|1",
		"check|foreign_key_check other -> other|1",
		"unexpected_table|count|2",
		"rows|users|2",
		"users|role coach|1",
		"users|with a passkey|1",
		"users|distinct OIDC issuers|1",
		"time|users.created_at \\| text \\| 9999-99-99 99:99:99|2",
		"time|users.tour_dismissed_at \\| text \\| aaaa aaaaa 99|1",
		"time|subscriptions.expires_at \\| text \\| 9999-99-99 99:99:99.9 +9999 aaa|1",
		"unix|passkeys.created_at \\| integer \\| in range|1",
		"format|users.password_hash \\| $2a$04$ \\| length 60|2",
		"format|api_tokens.token_hash \\| hex \\| length 64|1",
		"format|recovery_codes.salt \\| hex \\| length 24|1",
		"format|user_2fa.totp_secret \\| base64",
		"passkey|json field $.id|1",
		"passkey|json field $.authenticator.signCount|1",
		"passkey|json field other|2",
		"passkey|user_handle bytes 6|1",
	} {
		// The census writes " | " inside an item; "\\|" above stands for it.
		if want = strings.ReplaceAll(want, "\\|", "|"); !strings.Contains(output, want) {
			t.Errorf("missing %q", want)
		}
	}
	for _, secret := range []string{"luca", "Luca", "Zuppa", "example.com", "Anna", "Caffè", "SYNTH", "c2VjcmV0", "abcde", sealed, token} {
		if strings.Contains(output, secret) {
			t.Errorf("the census shows %q", secret)
		}
	}
	if t.Failed() || testing.Verbose() {
		t.Log("\n" + output)
	}
}
