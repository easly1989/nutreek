package app

import (
	"context"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"
)

// Deleting an account keeps what other accounts have: each gets its own copy of the
// recipes it uses, and the deleted one's ingredients that they use stay without an
// author. The ingredients nobody else uses go with the account.
func TestDeleteAccountKeepsOtherAccountsRows(t *testing.T) {
	a := newTestApp(t)
	ctx := context.Background()
	const password = "password-di-prova"
	alice := mustCreateTestUser(t, a, "alice@x.com", password)
	bob := mustCreateTestUser(t, a, "bob@x.com", password)
	carol := mustCreateTestUser(t, a, "carol@x.com", password)
	monday, _ := time.Parse("2006-01-02", "2026-10-12")
	exec := func(q string, args ...any) int64 {
		t.Helper()
		res, err := a.Store.DB.Exec(q, args...)
		if err != nil {
			t.Fatal(err)
		}
		id, _ := res.LastInsertId()
		return id
	}
	count := func(q string, args ...any) (n int) {
		t.Helper()
		if err := a.Store.DB.QueryRow(q, args...).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n
	}
	meal := func(userID int64) int64 {
		t.Helper()
		plan, err := a.WeeklyPlans.GetOrCreateForWeek(ctx, userID, monday)
		if err != nil {
			t.Fatal(err)
		}
		id, err := a.WeeklyPlans.AddMeal(ctx, plan.ID, userID, 0, "Cena")
		if err != nil {
			t.Fatal(err)
		}
		return id
	}
	variation := func(userID int64) int64 {
		t.Helper()
		np, err := a.NutritionistPlans.GetOrCreateActivePlan(ctx, userID)
		if err != nil {
			t.Fatal(err)
		}
		kind := exec(`INSERT INTO nutritionist_meal_types (plan_id, name) VALUES (?, 'Pranzo')`, np.ID)
		return exec(`INSERT INTO nutritionist_meal_variations (meal_type_id, name) VALUES (?, 'A')`, kind)
	}

	flour := exec(`INSERT INTO ingredients (source, name, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by)
		VALUES ('local', 'Farro', 340, 14, 70, 2, ?)`, alice.ID)
	shared := exec(`INSERT INTO recipes (user_id, name, description, servings, is_public) VALUES (?, 'Focaccia', 'Forno caldo', 4, 1)`, alice.ID)
	exec(`INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES (?, ?, 500, 1, 'g')`, shared, flour)
	exec(`INSERT INTO recipe_photos (recipe_id, photo, thumb, etag) VALUES (?, x'FFD8', x'FFD9', 'e1')`, shared)
	// Bob already has a recipe of that name, whatever its case.
	exec(`INSERT INTO recipes (user_id, name) VALUES (?, 'FOCACCIA')`, bob.ID)

	// Everything that can point at a recipe, for the account that goes and for one that stays.
	for _, u := range []int64{alice.ID, bob.ID} {
		m := meal(u)
		exec(`INSERT INTO meal_items (meal_id, recipe_id, quantity) VALUES (?, ?, 1)`, m, shared)
		exec(`INSERT INTO meal_cheat_items (meal_id, recipe_id, quantity) VALUES (?, ?, 2)`, m, shared)
		exec(`INSERT INTO nutritionist_meal_items (variation_id, recipe_id, quantity) VALUES (?, ?, 1)`, variation(u), shared)
	}
	exec(`INSERT INTO meal_items (meal_id, recipe_id, quantity) VALUES (?, ?, 3)`, meal(carol.ID), shared)
	// A private recipe in a client's meal, under a name of the longest length they already use.
	long := strings.Repeat("è", MaxNameLen)
	private := exec(`INSERT INTO recipes (user_id, name, description) VALUES (?, ?, 'Segreta')`, alice.ID, long)
	exec(`INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity) VALUES (?, ?, 80)`, private, flour)
	exec(`INSERT INTO recipe_photos (recipe_id, photo, thumb, etag) VALUES (?, x'FFD8', x'FFD9', 'e2')`, private)
	exec(`INSERT INTO recipes (user_id, name) VALUES (?, ?)`, bob.ID, long)
	exec(`INSERT INTO meal_items (meal_id, recipe_id, quantity) VALUES (?, ?, 1)`, meal(bob.ID), private)
	exec(`INSERT INTO coach_clients (coach_id, client_id, assigned_plan_id)
		SELECT ?, ?, id FROM nutritionist_plans WHERE user_id = ?`, alice.ID, bob.ID, alice.ID)
	// Ingredients the account made: who else uses each one decides whether it stays.
	made := func(name, source string) int64 {
		t.Helper()
		return exec(`INSERT INTO ingredients (source, name, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by)
			VALUES (?, ?, 100, 1, 1, 1, ?)`, source, name, alice.ID)
	}
	unused := made("Orzo", "local")
	ownOnly := made("Miglio", "local")
	mine := exec(`INSERT INTO recipes (user_id, name) VALUES (?, 'Solo mia')`, alice.ID)
	exec(`INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity) VALUES (?, ?, 10)`, mine, ownOnly)
	planned := made("Riso", "local")
	exec(`INSERT INTO nutritionist_meal_items (variation_id, ingredient_id, quantity) VALUES (?, ?, 70)`, variation(carol.ID), planned)
	filed := made("Avena", "local")
	category := exec(`INSERT INTO ingredient_categories (user_id, name) VALUES (?, 'Mie')`, bob.ID)
	exec(`INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id) VALUES (?, ?, ?)`, bob.ID, filed, category)
	imported := made("Fiocchi", "openfoodfacts")
	list := exec(`INSERT INTO shopping_lists (user_id, week_start) VALUES (?, '2026-10-12')`, bob.ID)
	exec(`INSERT INTO shopping_list_order (shopping_list_id, row_key, position) VALUES (?, 'i' || ?, 0)`, list, unused)
	exec(`INSERT INTO shopping_similar_dismissed (shopping_list_id, key_a, key_b) VALUES (?, 'i' || ?, 'u1')`, list, unused)
	// The account's own references without a cascade of their own.
	tmpl := exec(`INSERT INTO meal_templates (user_id, name) VALUES (?, 'Settimana')`, alice.ID)
	exec(`UPDATE weekly_plans SET template_id = ? WHERE user_id = ?`, tmpl, alice.ID)

	r := httptest.NewRequest(http.MethodPost, "/settings/delete-account", strings.NewReader(url.Values{"password": {password}}.Encode()))
	r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	w := httptest.NewRecorder()
	a.Sessions.LoadAndSave(http.HandlerFunc(a.handleDeleteAccount)).ServeHTTP(w, requestWithUser(r, alice))
	if w.Code != http.StatusSeeOther {
		t.Fatalf("code = %d, want %d", w.Code, http.StatusSeeOther)
	}

	if n := count(`SELECT count(*) FROM users WHERE id = ?`, alice.ID); n != 0 {
		t.Fatal("the account is still there")
	}
	for _, c := range []struct {
		userID int64
		name   string
		rows   int
	}{{bob.ID, "Focaccia (2)", 3}, {carol.ID, "Focaccia", 1}} {
		var id int64
		if err := a.Store.DB.QueryRow(`SELECT r.id FROM recipes r
			JOIN recipe_ingredients ri ON ri.recipe_id = r.id AND ri.ingredient_id = ? AND ri.quantity = 500
			JOIN recipe_photos p ON p.recipe_id = r.id AND p.etag = 'e1'
			WHERE r.user_id = ? AND r.name = ? AND r.description = 'Forno caldo' AND r.servings = 4 AND r.is_public = 0`,
			flour, c.userID, c.name).Scan(&id); err != nil {
			t.Fatalf("copy %q of user %d: %v", c.name, c.userID, err)
		}
		got := count(`SELECT (SELECT count(*) FROM meal_items WHERE recipe_id = ?1)
			+ (SELECT count(*) FROM meal_cheat_items WHERE recipe_id = ?1)
			+ (SELECT count(*) FROM nutritionist_meal_items WHERE recipe_id = ?1)`, id)
		if got != c.rows {
			t.Errorf("rows of user %d on the copy = %d, want %d", c.userID, got, c.rows)
		}
	}
	if n := count(`SELECT count(*) FROM recipes r
		JOIN recipe_ingredients ri ON ri.recipe_id = r.id AND ri.quantity = 80
		JOIN meal_items mi ON mi.recipe_id = r.id
		WHERE r.user_id = ? AND r.name = ? AND r.description IS NULL
		AND NOT EXISTS (SELECT 1 FROM recipe_photos p WHERE p.recipe_id = r.id)`,
		bob.ID, strings.Repeat("è", MaxNameLen-4)+" (2)"); n != 1 {
		t.Error("the private recipe must be copied without description and photo, its name cut to fit")
	}
	if n := count(`SELECT count(*) FROM recipes`); n != 5 {
		t.Errorf("recipes = %d, want Bob's own two and three copies", n)
	}
	for name, id := range map[string]int64{"in a copied recipe": flour, "in a plan": planned, "in a category": filed, "from OpenFoodFacts": imported} {
		if n := count(`SELECT count(*) FROM ingredients WHERE id = ? AND created_by IS NULL`, id); n != 1 {
			t.Errorf("the ingredient %s must stay, without an author", name)
		}
	}
	if n := count(`SELECT count(*) FROM ingredients WHERE id IN (?, ?)`, unused, ownOnly); n != 0 {
		t.Errorf("ingredients nobody else uses left = %d, want none", n)
	}
	if n := count(`SELECT (SELECT count(*) FROM shopping_list_order) + (SELECT count(*) FROM shopping_similar_dismissed)`); n != 0 {
		t.Errorf("list keys of a deleted ingredient left = %d, want none", n)
	}
	if n := count(`SELECT count(*) FROM pragma_foreign_key_check`); n != 0 {
		t.Errorf("foreign key violations: %d", n)
	}
}
