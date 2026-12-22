package db

import (
	"context"
	"path/filepath"
	"slices"
	"testing"
)

// A foreign key on ingredients that cascades or sets null refuses no delete:
// DeleteUnusedIngredients must check it by hand, so a new one fails here.
func TestIngredientReferencesThatRefuseNothing(t *testing.T) {
	store, err := Open(filepath.Join(t.TempDir(), "test.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = store.Close() })
	if err := store.Migrate(context.Background()); err != nil {
		t.Fatal(err)
	}
	rows, err := store.DB.Query(`SELECT DISTINCT m.name FROM sqlite_master m, pragma_foreign_key_list(m.name) f
		WHERE m.type = 'table' AND f."table" = 'ingredients' AND f.on_delete != 'NO ACTION' ORDER BY 1`)
	if err != nil {
		t.Fatal(err)
	}
	defer rows.Close()
	var got []string
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			t.Fatal(err)
		}
		got = append(got, name)
	}
	// ingredient_allergens is part of the ingredient; the others are checked by hand.
	want := []string{"ingredient_allergens", "ingredient_store_products", "ingredient_user_categories",
		"nutritionist_meal_items", "shopping_list_merges", "shopping_list_shares"}
	if !slices.Equal(got, want) {
		t.Errorf("references = %v, want %v: update DeleteUnusedIngredients", got, want)
	}
}
