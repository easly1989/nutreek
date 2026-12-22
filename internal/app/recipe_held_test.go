package app

import (
	"context"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strconv"
	"strings"
	"testing"
	"time"
)

// A recipe that a cheat meal or a nutrition plan still uses is kept, and the message
// says where it is.
func TestRecipeInUseIsNotDeleted(t *testing.T) {
	a := newTestApp(t)
	ctx := context.Background()
	alice := mustCreateTestUser(t, a, "alice@x.com", "password-di-prova")
	monday, _ := time.Parse("2006-01-02", "2026-10-12")
	must := func(id int64, err error) int64 {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	recipe := func(name string) int64 {
		return must(a.Recipes.Create(ctx, alice.ID, name, nil, 1, false))
	}
	cheat, diet, free := recipe("Pizza"), recipe("Porridge"), recipe("Minestra")
	plan, err := a.WeeklyPlans.GetOrCreateForWeek(ctx, alice.ID, monday)
	if err != nil {
		t.Fatal(err)
	}
	meal := must(a.WeeklyPlans.AddMeal(ctx, plan.ID, alice.ID, 2, "Cena"))
	must(a.WeeklyPlans.AddCheat(ctx, meal, alice.ID, &cheat, nil, 1))
	np, err := a.NutritionistPlans.GetOrCreateActivePlan(ctx, alice.ID)
	if err != nil {
		t.Fatal(err)
	}
	insert := func(q string, args ...any) int64 {
		t.Helper()
		res, err := a.Store.DB.Exec(q, args...)
		if err != nil {
			t.Fatal(err)
		}
		id, _ := res.LastInsertId()
		return id
	}
	kind := insert(`INSERT INTO nutritionist_meal_types (plan_id, name) VALUES (?, 'Pranzo')`, np.ID)
	variation := insert(`INSERT INTO nutritionist_meal_variations (meal_type_id, name) VALUES (?, 'A')`, kind)
	must(a.NutritionistPlans.AddItem(ctx, np.ID, variation, &diet, nil, 1, "g"))

	post := func(h http.HandlerFunc, id int64, form url.Values) (code int, flash string) {
		t.Helper()
		r := httptest.NewRequest(http.MethodPost, "/x", strings.NewReader(form.Encode()))
		r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		w := httptest.NewRecorder()
		a.Sessions.LoadAndSave(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			h(w, r)
			flash = a.Sessions.GetString(r.Context(), "flash")
		})).ServeHTTP(w, withIDParam(requestWithUser(r, alice), id))
		return w.Code, flash
	}
	left := func(want int) {
		t.Helper()
		var n int
		if err := a.Store.DB.QueryRow(`SELECT count(*) FROM recipes`).Scan(&n); err != nil {
			t.Fatal(err)
		}
		if n != want {
			t.Fatalf("recipes left = %d, want %d", n, want)
		}
	}

	for id, place := range map[int64]string{cheat: "“Pizza” (", diet: "“Porridge” ("} {
		code, flash := post(a.handleRecipeDelete, id, nil)
		if code != http.StatusSeeOther || !strings.Contains(flash, place) {
			t.Errorf("recipe %d: code %d, flash %q, want it to name %q", id, code, flash, place)
		}
	}
	// One held recipe keeps the whole selection.
	ids := url.Values{"recipe_id": {strconv.FormatInt(cheat, 10), strconv.FormatInt(diet, 10), strconv.FormatInt(free, 10)}}
	code, flash := post(a.handleRecipesBulkDelete, 0, ids)
	if code != http.StatusSeeOther || !strings.Contains(flash, "“Pizza” (") || !strings.Contains(flash, "2026") || !strings.Contains(flash, "“Porridge” (") {
		t.Errorf("bulk: code %d, flash %q", code, flash)
	}
	left(3)

	// Another account's meal keeps a public recipe, without saying whose or when.
	bob := mustCreateTestUser(t, a, "bob@x.com", "password-di-prova")
	shared := must(a.Recipes.Create(ctx, alice.ID, "Focaccia", nil, 1, true))
	bobPlan, err := a.WeeklyPlans.GetOrCreateForWeek(ctx, bob.ID, monday)
	if err != nil {
		t.Fatal(err)
	}
	bobMeal := must(a.WeeklyPlans.AddMeal(ctx, bobPlan.ID, bob.ID, 0, "Cena segreta"))
	must(a.WeeklyPlans.AddCheat(ctx, bobMeal, bob.ID, &shared, nil, 1))
	_, flash = post(a.handleRecipeDelete, shared, nil)
	if !strings.Contains(flash, "account") || strings.Contains(flash, "2026") {
		t.Errorf("another account: flash %q", flash)
	}
	left(4)

	if code, _ := post(a.handleRecipeDelete, free, nil); code != http.StatusSeeOther {
		t.Fatalf("free recipe: code %d", code)
	}
	left(3)
}
