package app

import (
	"bytes"
	"context"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
)

// strconv reads "NaN" and "Inf" as numbers: no form takes them.
func TestNumberFieldsRefuseNaNAndInf(t *testing.T) {
	a := newTestApp(t)
	ctx := context.Background()
	alice := mustCreateTestUser(t, a, "alice@x.com", "password-di-prova")
	monday, _ := time.Parse("2006-01-02", "2026-10-12")
	if _, err := a.Ingredients.CreateLocal(ctx, "Pasta", nil, "g", 360, 12, 75, 1, &alice.ID, nil, nil, nil, nil, nil, nil); err != nil {
		t.Fatal(err)
	}
	plan, err := a.WeeklyPlans.GetOrCreateForWeek(ctx, alice.ID, monday)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := a.WeeklyPlans.AddMeal(ctx, plan.ID, alice.ID, 0, "Pranzo"); err != nil {
		t.Fatal(err)
	}

	serve := func(h http.HandlerFunc, r *http.Request) int {
		w := httptest.NewRecorder()
		a.Sessions.LoadAndSave(h).ServeHTTP(w, requestWithUser(r, alice))
		return w.Code
	}
	post := func(h http.HandlerFunc, form url.Values) int {
		r := httptest.NewRequest(http.MethodPost, "/x", strings.NewReader(form.Encode()))
		r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		return serve(h, r)
	}
	importCSV := func(qty string) {
		var body bytes.Buffer
		mw := multipart.NewWriter(&body)
		f, _ := mw.CreateFormFile("csv_file", "week.csv")
		_, _ = f.Write([]byte("giorno,pasto,tipo,nome,quantita,unita\nlunedi,Pranzo,ingrediente,Pasta," + qty + ",g\n"))
		_ = mw.Close()
		r := httptest.NewRequest(http.MethodPost, "/x", &body)
		r.Header.Set("Content-Type", mw.FormDataContentType())
		rc := chi.NewRouteContext()
		rc.URLParams.Add("start", "2026-10-12")
		serve(a.handleWeekImport, r.WithContext(context.WithValue(r.Context(), chi.RouteCtxKey, rc)))
	}
	count := func(table string) int {
		t.Helper()
		var n int
		if err := a.Store.DB.QueryRow(`SELECT count(*) FROM ` + table).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n
	}
	activities := count("workout_activities")

	for _, bad := range []string{"NaN", "Inf", "+Inf"} {
		for _, field := range []string{"weight_kg", "height_cm", "target_kcal", "target_protein", "target_carbs", "target_fat"} {
			if code := post(a.handleProfileSave, url.Values{field: {bad}}); code != http.StatusUnprocessableEntity {
				t.Errorf("profile %s=%s: code %d, want 422", field, bad, code)
			}
		}
		if code := post(a.handleWeightLog, url.Values{"measured_at": {"2026-10-12"}, "weight_kg": {bad}}); code != http.StatusUnprocessableEntity {
			t.Errorf("weight %s: code %d, want 422", bad, code)
		}
		if code := post(a.handleAcceptTDEESuggestion, url.Values{"estimated_tdee": {bad}}); code != http.StatusBadRequest {
			t.Errorf("tdee %s: code %d, want 400", bad, code)
		}
		// Refused before the variation is looked up: an accepted number answers with its error.
		if code := post(a.handleNutritionistAddItem, url.Values{"variation_id": {"999"}, "ingredient_id": {"1"}, "quantity": {bad}}); code != http.StatusSeeOther {
			t.Errorf("nutrition plan %s: code %d, want 303", bad, code)
		}
		if code := post(a.handleWorkoutActivityCreate, url.Values{"new_name": {"Attivita " + bad}, "new_kcal": {bad}}); code != http.StatusSeeOther {
			t.Errorf("activity %s: code %d, want 303", bad, code)
		}
		importCSV(bad)
	}
	if n := count("workout_activities"); n != activities {
		t.Errorf("activities: %d added", n-activities)
	}
	if n := count("meal_items"); n != 0 {
		t.Errorf("CSV import: %d rows added", n)
	}
}
