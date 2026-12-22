package app

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// Changing the number of weeks recalculates the quantities; a link that names no
// count keeps the one of the list.
func TestShoppingWeekSelectorRecalculates(t *testing.T) {
	a := newTestApp(t)
	ctx := context.Background()
	alice := mustCreateTestUser(t, a, "alice@x.com", "password-di-prova")
	monday, _ := time.Parse("2006-01-02", "2026-10-12")
	pasta, err := a.Ingredients.CreateLocal(ctx, "Pasta", nil, "g", 360, 12, 75, 1, &alice.ID, nil, nil, nil, nil, nil, nil)
	if err != nil {
		t.Fatal(err)
	}
	for _, week := range []time.Time{monday, monday.AddDate(0, 0, 7)} {
		plan, err := a.WeeklyPlans.GetOrCreateForWeek(ctx, alice.ID, week)
		if err != nil {
			t.Fatal(err)
		}
		meal, err := a.WeeklyPlans.AddMeal(ctx, plan.ID, alice.ID, 0, "Pranzo")
		if err != nil {
			t.Fatal(err)
		}
		if _, err := a.WeeklyPlans.AddItem(ctx, meal, alice.ID, nil, &pasta, 100, "g"); err != nil {
			t.Fatal(err)
		}
	}

	open := func(query string, weeks int, grams float64, header ...string) {
		t.Helper()
		r := httptest.NewRequest(http.MethodGet, "/shopping-list?week=2026-10-12"+query, nil)
		for _, h := range header {
			r.Header.Set(h, "1")
		}
		w := httptest.NewRecorder()
		a.Sessions.LoadAndSave(http.HandlerFunc(a.handleShoppingList)).ServeHTTP(w, requestWithUser(r, alice))
		if w.Code != http.StatusOK {
			t.Fatalf("%q: code %d", query, w.Code)
		}
		list, err := a.ShoppingLists.GetOrCreateList(ctx, alice.ID, monday, 0)
		if err != nil {
			t.Fatal(err)
		}
		full, err := a.ShoppingLists.LoadFull(ctx, list.ID, alice.ID)
		if err != nil {
			t.Fatal(err)
		}
		if len(full.Items) != 1 || full.Items[0].TotalQuantity != grams || full.WeekCount != weeks {
			t.Fatalf("%q: weeks %d, items %+v; want %d weeks, %.0f g", query, full.WeekCount, full.Items, weeks, grams)
		}
	}
	open("&weeks=1", 1, 100)
	open("&weeks=2", 2, 200)
	open("", 2, 200)
	open("&weeks=1", 1, 100)
	open("&weeks=2", 1, 100, "X-Shop-Refresh") // an old tab refreshing itself changes nothing

	// The arrows to the other weeks name no count: browsing recalculates nothing.
	r := httptest.NewRequest(http.MethodGet, "/shopping-list?week=2026-10-12&weeks=2", nil)
	w := httptest.NewRecorder()
	a.Sessions.LoadAndSave(http.HandlerFunc(a.handleShoppingList)).ServeHTTP(w, requestWithUser(r, alice))
	for _, week := range []string{"2026-10-05", "2026-10-19"} {
		if body := w.Body.String(); !strings.Contains(body, `href="/shopping-list?week=`+week+`"`) {
			t.Errorf("the arrow to %s carries a count", week)
		}
	}
}
