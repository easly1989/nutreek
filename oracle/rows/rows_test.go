// Package rows records rows written by the repositories of the Go app, for the Rust tests that read
// them back (rust/crates/nutreek-store/tests/go_rows.rs). Every value is made up.
//
//	go test ./oracle/rows            # Go still reads the recording as recorded
//	go test ./oracle/rows -update    # write the rows again
package rows

import (
	"context"
	"database/sql"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/stores"
)

const (
	golden = "../../rust/crates/nutreek-store/tests/go_rows.json"
	secret = "made-up key of the tests, not a real one"
	text   = "perché \"sì\" 🍝"
)

var update = flag.Bool("update", false, "write "+golden)

// tables that hold the rows, parents first.
var tables = []string{"users", "ingredients", "subscriptions", "user_2fa", "passkeys", "push_subscriptions",
	"notification_settings", "weight_logs", "water_logs", "weekly_plans", "meals", "meal_items"}

type recording struct {
	// Inserts makes the rows; Read is what the Go repositories return for them.
	Inserts []string
	Read    read
}

type read struct {
	User         *domain.User
	Ingredient   *domain.Ingredient
	Subscription *domain.Subscription
	TwoFactor    db.TwoFactorState
	Passkeys     []db.Passkey
	Devices      []db.PushSub
	Settings     db.NotifySettings
	Weights      []domain.WeightLog
	WaterML      int
	WaterLast    time.Time
	Monday       time.Time
	Meal         domain.Meal
	Item         domain.MealItem
}

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

func check(err error) {
	if err != nil {
		panic(err)
	}
}

var (
	monday = time.Date(2026, 12, 21, 0, 0, 0, 0, time.UTC)
	rome   = time.FixedZone("CET", 3600)
)

func write(conn *sql.DB) {
	ctx := context.Background()
	users := db.NewUsers(conn)
	id := must(users.Create(ctx, "Ada@X.example", "$2a$12$made-up", text))
	check(users.UpdateRole(ctx, id, "coach"))
	brand, third, piece := "Mulino", 1.0/3, 55.5
	food := must(db.NewIngredients(conn).CreateOFF(ctx, "2000000000008", "Uova", &brand, domain.UnitGram,
		0.1+0.2, 12.6, third, 9.5, &id, &piece, nil, nil, &third, nil, nil))

	// A time with a zone and a fraction: the driver writes the text.
	expires := time.Date(2027, 3, 1, 0, 30, 0, 123456789, rome)
	check(db.NewSubscriptions(conn).Grant(ctx, id, "manual", &expires, "", text))

	box := must(stores.NewBox(secret))
	mfa := db.NewTwoFactor(conn)
	check(mfa.SetPendingTOTP(ctx, id, must(box.Seal("MADE UP TOTP SEED"))))
	check(mfa.EnableTOTP(ctx, id, 58_000_000))
	check(mfa.StoreEmailCode(ctx, id, "made-up salt", "made-up hash", monday.Add(time.Hour), monday))

	cred := webauthn.Credential{
		ID:                []byte{0, 1, 2, 253, 254, 255},
		PublicKey:         []byte("made-up public key"),
		AttestationType:   "none",
		AttestationFormat: "none",
		Transport:         []protocol.AuthenticatorTransport{protocol.Internal, protocol.Hybrid},
		Flags:             webauthn.CredentialFlags{UserPresent: true, UserVerified: true, BackupEligible: true, BackupState: true},
		Authenticator:     webauthn.Authenticator{AAGUID: make([]byte, 16), SignCount: 7},
	}
	handle := []byte("a made-up handle of 32 bytes \x00\x80\xff")
	check(db.NewPasskeys(conn).Add(ctx, id, handle, cred.ID, text, string(must(json.Marshal(cred))), 7, monday))

	push := db.NewNotifications(conn)
	check(push.AddSub(ctx, id, "https://push.example/send/a%2Fb?x=1", "made-up_p256dh-key", "made-up_auth", "Agent/1 (è)"))
	check(push.SetTimeZone(ctx, id, "Europe/Rome"))

	note := text
	weights := db.NewWeightLogs(conn)
	must(weights.LogWeight(ctx, id, monday, 0.1+71.2, &note))
	must(weights.LogWeight(ctx, id, time.Date(2026, 12, 22, 23, 59, 0, 0, rome), 70, nil))
	check(db.NewWaterLogs(conn).Log(ctx, id, monday, 250))

	plans := db.NewWeeklyPlans(conn)
	plan := must(plans.GetOrCreateForWeek(ctx, id, monday))
	meal := must(plans.AddMealAt(ctx, plan.ID, id, 2, "Pranzo", "12:30", "13:15"))
	must(plans.AddItem(ctx, meal, id, nil, &food, 1.5, "pz"))
}

func readAll(conn *sql.DB) read {
	ctx := context.Background()
	const id = 1
	plans := db.NewWeeklyPlans(conn)
	plan := must(plans.GetOrCreateForWeek(ctx, id, monday))
	meal := must(plans.LoadFull(ctx, plan)).Days[2][0]
	r := read{
		User:         must(db.NewUsers(conn).GetByID(ctx, id)),
		Ingredient:   must(db.NewIngredients(conn).GetByID(ctx, 1)),
		Subscription: must(db.NewSubscriptions(conn).GetByUser(ctx, id)),
		TwoFactor:    must(db.NewTwoFactor(conn).Get(ctx, id)),
		Passkeys:     must(db.NewPasskeys(conn).List(ctx, id)),
		Devices:      must(db.NewNotifications(conn).Subs(ctx, id)),
		Settings:     must(db.NewNotifications(conn).Settings(ctx, id)),
		Weights:      must(db.NewWeightLogs(conn).ListWeightLogs(ctx, id, 10)),
		Monday:       plan.WeekStart,
		Meal:         meal.Meal,
		Item:         meal.Items[0].MealItem,
	}
	var err error
	r.WaterML, r.WaterLast, err = db.NewWaterLogs(conn).StateOn(ctx, id, monday)
	check(err)
	// Passkeys are read in the zone of the machine.
	for i := range r.Passkeys {
		r.Passkeys[i].CreatedAt = r.Passkeys[i].CreatedAt.UTC()
	}
	return r
}

// inserts writes each row as SQLite prints it: the exact text, bytes and digits.
func inserts(conn *sql.DB) (out []string) {
	for _, table := range tables {
		columns := []string{}
		rows := must(conn.Query("SELECT name FROM pragma_table_info(?)", table))
		for rows.Next() {
			var name string
			check(rows.Scan(&name))
			columns = append(columns, name)
		}
		check(rows.Err())
		// Not concat_ws: a NULL is the word NULL.
		values := "quote(" + strings.Join(columns, ") || ', ' || quote(") + ")"
		rows = must(conn.Query("SELECT " + values + " FROM " + table + " ORDER BY rowid"))
		for rows.Next() {
			var row string
			check(rows.Scan(&row))
			out = append(out, fmt.Sprintf("INSERT INTO %s (%s) VALUES (%s)", table, strings.Join(columns, ", "), row))
		}
		check(rows.Err())
	}
	return out
}

func open(t *testing.T) *sql.DB {
	store := must(db.Open(filepath.Join(t.TempDir(), "nutreek.db")))
	t.Cleanup(func() { _ = store.Close() })
	check(store.Migrate(context.Background()))
	return store.DB
}

func TestRecording(t *testing.T) {
	if *update {
		conn := open(t)
		write(conn)
		out := must(json.MarshalIndent(recording{inserts(conn), readAll(conn)}, "", " "))
		check(os.WriteFile(golden, append(out, '\n'), 0o644))
	}
	data := must(os.ReadFile(golden))
	var rec recording
	check(json.Unmarshal(data, &rec))
	conn := open(t)
	for _, insert := range rec.Inserts {
		if _, err := conn.Exec(insert); err != nil {
			t.Fatalf("%s: %v", insert, err)
		}
	}
	got := must(json.Marshal(readAll(conn)))
	want := must(json.Marshal(rec.Read))
	if string(got) != string(want) {
		t.Errorf("Go reads\n%s\nwant\n%s", got, want)
	}
}
