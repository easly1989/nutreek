package db

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"modernc.org/sqlite"
	sqlite3 "modernc.org/sqlite/lib"
)

// DeleteUnusedIngredients deletes those among ids that nothing refers to any more.
// The database says which: a delete a foreign key refuses is one still in use. The
// references that cascade or set null refuse nothing, so they are checked by hand
// (the allergens are part of the ingredient and go with it). Passes repeat while
// they make progress, for ingredients that only the ones deleted in a pass referred
// to (superseded_by).
func DeleteUnusedIngredients(ctx context.Context, tx *sql.Tx, ids []any) error {
	for progress := true; progress; {
		progress = false
		kept := ids[:0]
		for _, id := range ids {
			res, err := tx.ExecContext(ctx, `DELETE FROM ingredients WHERE id = ?1
				AND NOT EXISTS (SELECT 1 FROM nutritionist_meal_items WHERE ingredient_id = ?1)
				AND NOT EXISTS (SELECT 1 FROM ingredient_user_categories WHERE ingredient_id = ?1)
				AND NOT EXISTS (SELECT 1 FROM ingredient_store_products WHERE ingredient_id = ?1)
				AND NOT EXISTS (SELECT 1 FROM shopping_list_shares WHERE ingredient_id = ?1)
				AND NOT EXISTS (SELECT 1 FROM shopping_list_merges WHERE from_ingredient_id = ?1 OR to_ingredient_id = ?1)`, id)
			var sqlErr *sqlite.Error
			switch {
			case err == nil:
				if n, _ := res.RowsAffected(); n == 0 {
					kept = append(kept, id)
					continue
				}
				progress = true
				// Shopping lists also name an ingredient as text, "i<id>", and
				// SQLite may give the id to the next one.
				for _, q := range []string{
					`DELETE FROM shopping_list_order WHERE row_key = 'i' || ?1`,
					`DELETE FROM shopping_similar_dismissed WHERE key_a = 'i' || ?1 OR key_b = 'i' || ?1`,
				} {
					if _, err := tx.ExecContext(ctx, q, id); err != nil {
						return fmt.Errorf("delete list keys of ingredient %v: %w", id, err)
					}
				}
			case errors.As(err, &sqlErr) && sqlErr.Code() == sqlite3.SQLITE_CONSTRAINT_FOREIGNKEY:
				kept = append(kept, id)
			default:
				return fmt.Errorf("delete unused ingredient %v: %w", id, err)
			}
		}
		ids = kept
	}
	return nil
}
