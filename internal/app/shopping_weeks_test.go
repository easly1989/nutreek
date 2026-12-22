package app

import (
	"context"
	"net/http"
	"net/http/httptest"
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

	open := func(query string, weeks int, grams float64) {
		t.Helper()
		r := httptest.NewRequest(http.MethodGet, "/shopping-list?week=2026-10-12"+query, nil)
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
}
