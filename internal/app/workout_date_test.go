package app

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// The stored date of a workout is read: the deletion goes back to its week, makes
// no plan for year 1, and the export carries the real date.
func TestWorkoutDateOnExportAndDelete(t *testing.T) {
	a := newTestApp(t)
	ctx := context.Background()
	alice := mustCreateTestUser(t, a, "alice@x.com", "password-di-prova")
	acts, err := a.WorkoutLogs.ListActivities(ctx)
	if err != nil {
		t.Fatal(err)
	}
	wednesday, _ := time.Parse("2006-01-02", "2026-10-14")
	add := func() int64 {
		t.Helper()
		id, err := a.WorkoutLogs.CreateWorkoutLog(ctx, alice.ID, acts[0].ID, wednesday, 30, "", nil)
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	serve := func(h http.HandlerFunc, r *http.Request) *httptest.ResponseRecorder {
		w := httptest.NewRecorder()
		a.Sessions.LoadAndSave(h).ServeHTTP(w, r)
		return w
	}

	id := add()
	w := serve(a.handleUserDataExport, requestWithUser(httptest.NewRequest(http.MethodGet, "/x", nil), alice))
	if !strings.Contains(w.Body.String(), "2026-10-14T00:00:00Z") || strings.Contains(w.Body.String(), "0001-01-01") {
		t.Errorf("export without the workout date: %s", w.Body.String())
	}

	del := func(id int64, htmx bool) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodPost, "/x", nil)
		if htmx {
			r.Header.Set("HX-Request", "true")
		}
		return serve(a.handleWorkoutLogDelete, withIDParam(requestWithUser(r, alice), id))
	}
	w = del(id, false)
	if want := "/?start=2026-10-12&day=2026-10-14"; w.Header().Get("Location") != want {
		t.Errorf("redirect = %q, want %q", w.Header().Get("Location"), want)
	}
	if w = del(add(), true); w.Code != http.StatusOK {
		t.Fatalf("delete with HTMX: code %d", w.Code)
	}
	var junk int
	if err := a.Store.DB.QueryRow(`SELECT count(*) FROM weekly_plans WHERE week_start < '2000-01-01'`).Scan(&junk); err != nil {
		t.Fatal(err)
	}
	if junk != 0 {
		t.Errorf("%d weekly plans made for year 1", junk)
	}
}
