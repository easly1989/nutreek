package db

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/household"
	"github.com/amon2126/nutreek/internal/macros"
)

// Errors of the shopping repository.
var (
	ErrShoppingListNotFound        = errors.New("lista della spesa non trovata")
	ErrShoppingItemNotFound        = errors.New("voce della lista non trovata")
	ErrShoppingQuantityInvalid     = errors.New("quantità non valida")
	ErrShoppingDescriptionRequired = errors.New("description required")
)

// ShoppingLists is the shopping lists repository.
type ShoppingLists struct {
	db    *sql.DB
	plans *WeeklyPlans
}

// NewShoppingLists builds the repository. It also takes WeeklyPlans because
// Generate needs to load the weekly plans to aggregate them.
func NewShoppingLists(db *sql.DB, plans *WeeklyPlans) *ShoppingLists {
	return &ShoppingLists{db: db, plans: plans}
}

// GetOrCreateList returns the list for (user, weekStart). When it does not
// exist it creates it with the given weekCount; when it exists and weekCount
// differs from the record, it updates the DB (the user changed the number of
// weeks in the dropdown) and says so in Resized: the items are then stale.
// A weekCount below 1 keeps the stored one (1 for a new list).
func (r *ShoppingLists) GetOrCreateList(ctx context.Context, userID int64, weekStart time.Time, weekCount int) (*domain.ShoppingList, error) {
	if weekCount > 4 {
		weekCount = 4
	}
	weekStart = MondayOf(weekStart)
	dateStr := weekStart.Format("2006-01-02")

	if _, err := r.db.ExecContext(ctx,
		`INSERT OR IGNORE INTO shopping_lists (user_id, week_start, week_count) VALUES (?, ?, ?)`,
		userID, dateStr, max(weekCount, 1),
	); err != nil {
		return nil, fmt.Errorf("upsert shopping list: %w", err)
	}
	// Update week_count when the record existed with a different value.
	var resized int64
	if weekCount > 0 {
		res, err := r.db.ExecContext(ctx,
			`UPDATE shopping_lists SET week_count = ? WHERE user_id = ? AND week_start = ? AND week_count != ?`,
			weekCount, userID, dateStr, weekCount,
		)
		if err != nil {
			return nil, fmt.Errorf("update shopping list week_count: %w", err)
		}
		resized, _ = res.RowsAffected()
	}

	row := r.db.QueryRowContext(ctx,
		`SELECT id, user_id, week_start, week_count, created_at
		 FROM shopping_lists WHERE user_id = ? AND week_start = ?`,
		userID, dateStr,
	)
	var list domain.ShoppingList
	var dateScan string
	if err := row.Scan(&list.ID, &list.UserID, &dateScan, &list.WeekCount, &list.CreatedAt); err != nil {
		return nil, fmt.Errorf("read shopping list: %w", err)
	}
	if t, err := time.Parse("2006-01-02", strings.Split(dateScan, "T")[0]); err == nil {
		list.WeekStart = t
	} else {
		list.WeekStart = weekStart
	}
	list.Resized = resized > 0
	return &list, nil
}

// Generate recomputes the shopping_list_items by aggregating the ingredients
// of the plans of weekCount consecutive weeks starting at list.WeekStart.
// It ignores meal_cheat_items (cheats have already been eaten). Recipes are
// expanded into ingredients via
// RecipeItem.Quantity * (mealItem.Quantity / Recipe.Servings), and quantities
// are summed per ingredient_id. Items are DELETEd then INSERTed, but
// checked=true is kept when the ingredient existed with the same quantity
// (within an epsilon of 0.01).
func (r *ShoppingLists) Generate(ctx context.Context, listID, userID int64) error {
	// Ownership + load the list.
	var owner int64
	var weekStartStr string
	var weekCount int
	err := r.db.QueryRowContext(ctx,
		`SELECT user_id, week_start, week_count FROM shopping_lists WHERE id = ?`, listID,
	).Scan(&owner, &weekStartStr, &weekCount)
	if errors.Is(err, sql.ErrNoRows) {
		return ErrShoppingListNotFound
	}
	if err != nil {
		return fmt.Errorf("load shopping list: %w", err)
	}
	if owner != userID {
		return ErrShoppingListNotFound
	}
	weekStart, err := time.Parse("2006-01-02", strings.Split(weekStartStr, "T")[0])
	if err != nil {
		return fmt.Errorf("parse week_start: %w", err)
	}
	if weekCount < 1 {
		weekCount = 1
	}

	// Aggregate the ingredients over every week covered. The household's people (#238)
	// add what they eat; shares keeps who needs what, for the detail on a row.
	totals := make(map[int64]float64)           // ingredientID -> total quantity
	shares := make(map[int64]map[int64]float64) // ingredientID -> person (0 = the owner) -> quantity
	add := func(ingID, person int64, q float64) {
		totals[ingID] += q
		if shares[ingID] == nil {
			shares[ingID] = map[int64]float64{}
		}
		shares[ingID][person] += q
	}
	hh := NewHousehold(r.db)
	people, err := hh.List(ctx, userID)
	if err != nil {
		return err
	}
	var ownerTarget sql.NullFloat64
	if len(people) > 0 {
		if err := r.db.QueryRowContext(ctx, `SELECT target_kcal FROM users WHERE id = ?`, userID).Scan(&ownerTarget); err != nil {
			return fmt.Errorf("load owner target: %w", err)
		}
	}
	for w := 0; w < weekCount; w++ {
		ws := weekStart.AddDate(0, 0, 7*w)
		plan, err := r.plans.GetOrCreateForWeek(ctx, userID, ws)
		if err != nil {
			return fmt.Errorf("load plan week %s: %w", ws.Format("2006-01-02"), err)
		}
		full, err := r.plans.LoadFull(ctx, plan)
		if err != nil {
			return fmt.Errorf("load full week %s: %w", ws.Format("2006-01-02"), err)
		}
		for d := 0; d < 7; d++ {
			for _, meal := range full.Days[d] {
				if meal.HasCheats() {
					continue // cheats are ignored: already eaten, nothing to buy
				}
				for _, it := range meal.Items {
					if it.OwnerSkip {
						continue // the owner does not eat it (#353)
					}
					if it.Ingredient != nil {
						// Items in pieces are bought by weight: «2 pz» of apples = 300 g.
						add(it.Ingredient.ID, 0, macros.Grams(it.Quantity, it.QuantityUnit, it.Ingredient))
					}
					if it.Recipe != nil && it.Recipe.Servings > 0 {
						scale := it.Quantity / float64(it.Recipe.Servings)
						for _, ri := range it.RecipeItems {
							add(ri.IngredientID, 0, macros.RecipeItemGrams(ri)*scale)
						}
					}
				}
			}
		}
		if len(people) == 0 {
			continue
		}
		week, err := hh.Week(ctx, userID, plan.ID)
		if err != nil {
			return err
		}
		for _, p := range people {
			person := household.Person{ID: p.ID, Ratio: household.Ratio(p.TargetKcal, ownerTarget.Float64),
				Quantities: week.Quantities[p.ID], Skipped: week.Skips[p.ID]}
			need := map[int64]float64{}
			for d := 0; d < 7; d++ {
				person.Needs(full.Days[d], need)
			}
			for ingID, q := range need {
				add(ingID, p.ID, q)
			}
		}
	}

	// An ingredient the user merged into another counts as that one.
	merges, err := r.loadMerges(ctx, listID)
	if err != nil {
		return err
	}
	for from := range merges {
		q, ok := totals[from]
		if !ok {
			continue
		}
		// Follow a chain (A into B, B into C) to its end, with a guard against a loop.
		to := merges[from]
		for i := 0; i < 8; i++ {
			next, more := merges[to]
			if !more || next == from {
				break
			}
			to = next
		}
		if to != from {
			totals[to] += q
			delete(totals, from)
			for person, pq := range shares[from] {
				if shares[to] == nil {
					shares[to] = map[int64]float64{}
				}
				shares[to][person] += pq
			}
			delete(shares, from)
		}
	}

	// Load the existing checked flags to merge them.
	existing := make(map[int64]struct {
		Quantity float64
		Checked  bool
		Ignored  bool
	})
	rows, err := r.db.QueryContext(ctx,
		`SELECT ingredient_id, total_quantity, checked, ignored
		 FROM shopping_list_items WHERE shopping_list_id = ?`, listID,
	)
	if err != nil {
		return fmt.Errorf("load existing items: %w", err)
	}
	for rows.Next() {
		var ingID int64
		var qty float64
		var checked, ignored int
		if err := rows.Scan(&ingID, &qty, &checked, &ignored); err != nil {
			rows.Close()
			return fmt.Errorf("scan existing item: %w", err)
		}
		existing[ingID] = struct {
			Quantity float64
			Checked  bool
			Ignored  bool
		}{qty, checked == 1, ignored == 1}
	}
	rows.Close()

	tx, err := r.db.BeginTx(ctx, nil)
	if err != nil {
		return fmt.Errorf("begin tx: %w", err)
	}
	defer func() { _ = tx.Rollback() }()

	if _, err := tx.ExecContext(ctx,
		`DELETE FROM shopping_list_items WHERE shopping_list_id = ?`, listID,
	); err != nil {
		return fmt.Errorf("clear items: %w", err)
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM shopping_list_shares WHERE shopping_list_id = ?`, listID); err != nil {
		return fmt.Errorf("clear shares: %w", err)
	}

	if len(totals) == 0 {
		return tx.Commit()
	}

	stmt, err := tx.PrepareContext(ctx,
		`INSERT INTO shopping_list_items (shopping_list_id, ingredient_id, total_quantity, checked, ignored, sort_order) VALUES (?, ?, ?, ?, ?, ?)`,
	)
	if err != nil {
		return fmt.Errorf("prepare insert: %w", err)
	}
	defer stmt.Close()

	idx := 0
	for ingID, qty := range totals {
		// Keep checked when the quantity is the same (epsilon 0.01).
		checked := 0
		if prev, ok := existing[ingID]; ok && prev.Checked {
			if diff := qty - prev.Quantity; diff < 0.01 && diff > -0.01 {
				checked = 1
			}
		}
		// An ignored item stays ignored, whatever its quantity becomes.
		ignored := 0
		if prev, ok := existing[ingID]; ok && prev.Ignored {
			ignored = 1
		}
		if _, err := stmt.ExecContext(ctx, listID, ingID, qty, checked, ignored, idx); err != nil {
			return fmt.Errorf("insert item: %w", err)
		}
		idx++
	}
	if len(people) > 0 { // the detail for a row: who needs how much
		for ingID, byPerson := range shares {
			for person, q := range byPerson {
				if _, err := tx.ExecContext(ctx,
					`INSERT INTO shopping_list_shares (shopping_list_id, ingredient_id, person_id, quantity) VALUES (?, ?, ?, ?)`,
					listID, ingID, person, q); err != nil {
					return fmt.Errorf("insert share: %w", err)
				}
			}
		}
	}
	return tx.Commit()
}

// Shares returns, for each ingredient of a list, what each person needs of it
// (person id 0 = the account owner). Empty for a household of one.
func (r *ShoppingLists) Shares(ctx context.Context, listID, userID int64) (map[int64]map[int64]float64, error) {
	rows, err := r.db.QueryContext(ctx, `
		SELECT s.ingredient_id, s.person_id, s.quantity
		FROM shopping_list_shares s
		JOIN shopping_lists l ON l.id = s.shopping_list_id
		WHERE s.shopping_list_id = ? AND l.user_id = ?`, listID, userID)
	if err != nil {
		return nil, fmt.Errorf("load shares: %w", err)
	}
	defer rows.Close()
	out := map[int64]map[int64]float64{}
	for rows.Next() {
		var ing, person int64
		var q float64
		if err := rows.Scan(&ing, &person, &q); err != nil {
			return nil, err
		}
		if out[ing] == nil {
			out[ing] = map[int64]float64{}
		}
		out[ing][person] = q
	}
	return out, rows.Err()
}

// LoadFull loads the list, the auto items (with Ingredient resolved, sorted
// alphabetically) and the user items. Ownership is required.
func (r *ShoppingLists) LoadFull(ctx context.Context, listID, userID int64) (*domain.ShoppingListFull, error) {
	var list domain.ShoppingList
	var dateScan string
	err := r.db.QueryRowContext(ctx,
		`SELECT id, user_id, week_start, week_count, created_at
		 FROM shopping_lists WHERE id = ?`, listID,
	).Scan(&list.ID, &list.UserID, &dateScan, &list.WeekCount, &list.CreatedAt)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, ErrShoppingListNotFound
	}
	if err != nil {
		return nil, fmt.Errorf("load list: %w", err)
	}
	if list.UserID != userID {
		return nil, ErrShoppingListNotFound
	}
	if t, err := time.Parse("2006-01-02", strings.Split(dateScan, "T")[0]); err == nil {
		list.WeekStart = t
	}
	out := &domain.ShoppingListFull{ShoppingList: list}

	// Auto items + ingredients in a JOIN, sorted alphabetically by name.
	itemRows, err := r.db.QueryContext(ctx, `
		SELECT sli.id, sli.shopping_list_id, sli.ingredient_id, sli.total_quantity, sli.checked, sli.ignored, sli.sort_order,
		       i.id, i.source, i.off_barcode, i.name, i.brand, i.unit,
		       i.kcal_per_100, i.protein_per_100, i.carbs_per_100, i.fat_per_100,
		       i.created_by, i.created_at, i.last_verified_at, i.superseded_by, i.unit_weight_g
		FROM shopping_list_items sli
		JOIN ingredients i ON i.id = sli.ingredient_id
		WHERE sli.shopping_list_id = ?
		ORDER BY LOWER(i.name), i.id
	`, listID)
	if err != nil {
		return nil, fmt.Errorf("load list items: %w", err)
	}
	for itemRows.Next() {
		var it domain.ShoppingListItem
		var ing domain.Ingredient
		var src, unit string
		var checked, ignored int
		err := itemRows.Scan(
			&it.ID, &it.ShoppingListID, &it.IngredientID, &it.TotalQuantity, &checked, &ignored, &it.SortOrder,
			&ing.ID, &src, &ing.OFFBarcode, &ing.Name, &ing.Brand, &unit,
			&ing.KcalPer100, &ing.ProteinPer100, &ing.CarbsPer100, &ing.FatPer100,
			&ing.CreatedBy, &ing.CreatedAt, &ing.LastVerifiedAt, &ing.SupersededBy, &ing.UnitWeightG,
		)
		if err != nil {
			itemRows.Close()
			return nil, fmt.Errorf("scan list item: %w", err)
		}
		it.Checked = checked == 1
		it.Ignored = ignored == 1
		ing.Source = domain.IngredientSource(src)
		ing.Unit = domain.IngredientUnit(unit)
		it.Ingredient = &ing
		out.Items = append(out.Items, it)
	}
	itemRows.Close()

	// User items.
	userRows, err := r.db.QueryContext(ctx, `
		SELECT id, shopping_list_id, description, COALESCE(quantity_text, ''), COALESCE(quantity, 0), COALESCE(unit, ''), checked, ignored, sort_order, created_at
		FROM shopping_user_items
		WHERE shopping_list_id = ?
		ORDER BY sort_order, id
	`, listID)
	if err != nil {
		return nil, fmt.Errorf("load user items: %w", err)
	}
	for userRows.Next() {
		var it domain.ShoppingUserItem
		var checked, ignored int
		if err := userRows.Scan(&it.ID, &it.ShoppingListID, &it.Description, &it.QuantityText, &it.Quantity, &it.Unit, &checked, &ignored, &it.SortOrder, &it.CreatedAt); err != nil {
			userRows.Close()
			return nil, fmt.Errorf("scan user item: %w", err)
		}
		it.Checked = checked == 1
		it.Ignored = ignored == 1
		out.UserItems = append(out.UserItems, it)
	}
	userRows.Close()

	orderRows, err := r.db.QueryContext(ctx,
		`SELECT row_key, position FROM shopping_list_order WHERE shopping_list_id = ?`, listID)
	if err != nil {
		return nil, fmt.Errorf("load list order: %w", err)
	}
	defer orderRows.Close()
	out.Order = map[string]int{}
	for orderRows.Next() {
		var key string
		var pos int
		if err := orderRows.Scan(&key, &pos); err != nil {
			return nil, fmt.Errorf("scan list order: %w", err)
		}
		out.Order[key] = pos
	}
	if err := orderRows.Err(); err != nil {
		return nil, fmt.Errorf("read list order: %w", err)
	}
	orderRows.Close()
	if out.Dismissed, err = r.loadDismissed(ctx, listID); err != nil {
		return nil, err
	}

	return out, nil
}

// SetItemChecked sets the checked state of an auto item. Unlike ToggleItem it can be
// sent twice: the queue of the browser may repeat a request that was answered late.
func (r *ShoppingLists) SetItemChecked(ctx context.Context, itemID, userID int64, checked bool) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_list_items
		SET checked = ?
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, checked, itemID, userID)
	if err != nil {
		return fmt.Errorf("set item checked: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// SetUserItemChecked is SetItemChecked for an item added by hand.
func (r *ShoppingLists) SetUserItemChecked(ctx context.Context, itemID, userID int64, checked bool) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_user_items
		SET checked = ?
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, checked, itemID, userID)
	if err != nil {
		return fmt.Errorf("set user item checked: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// ToggleItem flips the checked state of an auto item.
func (r *ShoppingLists) ToggleItem(ctx context.Context, itemID, userID int64) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_list_items
		SET checked = CASE checked WHEN 1 THEN 0 ELSE 1 END
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, itemID, userID)
	if err != nil {
		return fmt.Errorf("toggle item: %w", err)
	}
	n, _ := res.RowsAffected()
	if n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// AddUserItem inserts a manual item. Description is required, qty is free
// text. SortOrder = MAX+1 within the list.
func (r *ShoppingLists) AddUserItem(ctx context.Context, listID, userID int64, description, qtyText string) (int64, error) {
	description = strings.TrimSpace(description)
	if description == "" {
		return 0, fmt.Errorf("descrizione obbligatoria")
	}
	// Ownership.
	var owner int64
	err := r.db.QueryRowContext(ctx, `SELECT user_id FROM shopping_lists WHERE id = ?`, listID).Scan(&owner)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, ErrShoppingListNotFound
	}
	if err != nil {
		return 0, fmt.Errorf("list owner: %w", err)
	}
	if owner != userID {
		return 0, ErrShoppingListNotFound
	}
	var nextOrder int
	if err := r.db.QueryRowContext(ctx,
		`SELECT COALESCE(MAX(sort_order)+1, 0) FROM shopping_user_items WHERE shopping_list_id = ?`,
		listID,
	).Scan(&nextOrder); err != nil {
		return 0, fmt.Errorf("compute sort_order: %w", err)
	}
	var qtyPtr *string
	if s := strings.TrimSpace(qtyText); s != "" {
		qtyPtr = &s
	}
	res, err := r.db.ExecContext(ctx,
		`INSERT INTO shopping_user_items (shopping_list_id, description, quantity_text, sort_order) VALUES (?, ?, ?, ?)`,
		listID, description, qtyPtr, nextOrder,
	)
	if err != nil {
		return 0, fmt.Errorf("insert user item: %w", err)
	}
	return res.LastInsertId()
}

// ToggleItemIgnored flips «ignored» on an auto item.
func (r *ShoppingLists) ToggleItemIgnored(ctx context.Context, itemID, userID int64) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_list_items
		SET ignored = CASE ignored WHEN 1 THEN 0 ELSE 1 END
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, itemID, userID)
	if err != nil {
		return fmt.Errorf("toggle ignored item: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// SetItemIgnored sets «ignored» on an item from the meals; sent twice, it changes nothing more.
func (r *ShoppingLists) SetItemIgnored(ctx context.Context, itemID, userID int64, ignored bool) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_list_items
		SET ignored = ?
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, ignored, itemID, userID)
	if err != nil {
		return fmt.Errorf("set ignored item: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// SetUserItemIgnored is SetItemIgnored for a manual item.
func (r *ShoppingLists) SetUserItemIgnored(ctx context.Context, itemID, userID int64, ignored bool) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_user_items
		SET ignored = ?
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, ignored, itemID, userID)
	if err != nil {
		return fmt.Errorf("set ignored user item: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// ToggleUserItemIgnored flips «ignored» on a manual item.
func (r *ShoppingLists) ToggleUserItemIgnored(ctx context.Context, itemID, userID int64) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_user_items
		SET ignored = CASE ignored WHEN 1 THEN 0 ELSE 1 END
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, itemID, userID)
	if err != nil {
		return fmt.Errorf("toggle ignored user item: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// ToggleUserItem flips checked on a manual item.
func (r *ShoppingLists) ToggleUserItem(ctx context.Context, itemID, userID int64) error {
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_user_items
		SET checked = CASE checked WHEN 1 THEN 0 ELSE 1 END
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, itemID, userID)
	if err != nil {
		return fmt.Errorf("toggle user item: %w", err)
	}
	n, _ := res.RowsAffected()
	if n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// RemoveUserItem deletes a manual item.
func (r *ShoppingLists) RemoveUserItem(ctx context.Context, itemID, userID int64) error {
	res, err := r.db.ExecContext(ctx, `
		DELETE FROM shopping_user_items
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, itemID, userID)
	if err != nil {
		return fmt.Errorf("delete user item: %w", err)
	}
	n, _ := res.RowsAffected()
	if n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// ReorderUserItems stores the order of a list's user items.
func (r *ShoppingLists) ReorderUserItems(ctx context.Context, listID, userID int64, ids []int64) error {
	var owner int64
	err := r.db.QueryRowContext(ctx, `SELECT user_id FROM shopping_lists WHERE id = ?`, listID).Scan(&owner)
	if errors.Is(err, sql.ErrNoRows) {
		return ErrShoppingListNotFound
	}
	if err != nil {
		return fmt.Errorf("list owner: %w", err)
	}
	if owner != userID {
		return ErrShoppingListNotFound
	}
	currentIDs, err := scanInt64Set(ctx, r.db,
		`SELECT id FROM shopping_user_items WHERE shopping_list_id = ?`, listID)
	if err != nil {
		return fmt.Errorf("load current user items: %w", err)
	}
	if !sameInt64Set(currentIDs, ids) {
		return ErrReorderMismatch
	}
	return runReorderTx(ctx, r.db,
		`UPDATE shopping_user_items SET sort_order = ? WHERE id = ? AND shopping_list_id = ?`,
		ids, listID)
}

// maxShoppingQuantity bounds a quantity once pieces are turned into grams.
const maxShoppingQuantity = 1000000

// RowKeyIngredient and RowKeyUserItem are the keys the list order uses.
func RowKeyIngredient(ingredientID int64) string { return "i" + strconv.FormatInt(ingredientID, 10) }
func RowKeyUserItem(itemID int64) string         { return "u" + strconv.FormatInt(itemID, 10) }

// SaveOrder stores the order the user gave some rows of the list: keys, first
// to last. Rows not named (the ones in the cart, which the page does not send)
// follow them in their old order; keys that match no row of the list are
// ignored.
func (r *ShoppingLists) SaveOrder(ctx context.Context, listID, userID int64, keys []string) error {
	full, err := r.LoadFull(ctx, listID, userID)
	if err != nil {
		return err
	}
	valid := map[string]bool{}
	for _, it := range full.Items {
		valid[RowKeyIngredient(it.IngredientID)] = true
	}
	for _, it := range full.UserItems {
		valid[RowKeyUserItem(it.ID)] = true
	}
	ordered := make([]string, 0, len(valid))
	seen := map[string]bool{}
	for _, k := range keys {
		if valid[k] && !seen[k] {
			ordered = append(ordered, k)
			seen[k] = true
		}
	}
	rest := make([]string, 0, len(full.Order))
	for k := range full.Order {
		if valid[k] && !seen[k] {
			rest = append(rest, k)
		}
	}
	sort.Slice(rest, func(i, j int) bool { return full.Order[rest[i]] < full.Order[rest[j]] })
	ordered = append(ordered, rest...)

	tx, err := r.db.BeginTx(ctx, nil)
	if err != nil {
		return fmt.Errorf("begin tx: %w", err)
	}
	defer func() { _ = tx.Rollback() }()
	if _, err := tx.ExecContext(ctx, `DELETE FROM shopping_list_order WHERE shopping_list_id = ?`, listID); err != nil {
		return fmt.Errorf("clear list order: %w", err)
	}
	for i, k := range ordered {
		if _, err := tx.ExecContext(ctx,
			`INSERT INTO shopping_list_order (shopping_list_id, row_key, position) VALUES (?, ?, ?)`, listID, k, i); err != nil {
			return fmt.Errorf("store list order: %w", err)
		}
	}
	return tx.Commit()
}

// UpdateItemQuantity sets the total quantity of an auto item, so the user can
// correct what the meals computed. unit is g, ml or pz: pieces are turned into
// the ingredient's unit with its weight per piece (without one they are
// refused). Regenerating the list recomputes the quantity from the meals.
func (r *ShoppingLists) UpdateItemQuantity(ctx context.Context, itemID, userID int64, quantity float64, unit string) error {
	if quantity <= 0 || (unit != "g" && unit != "ml" && unit != "pz") {
		return ErrShoppingQuantityInvalid
	}
	if unit == "pz" {
		var weight sql.NullFloat64
		err := r.db.QueryRowContext(ctx, `
			SELECT i.unit_weight_g FROM shopping_list_items s
			JOIN ingredients i ON i.id = s.ingredient_id
			WHERE s.id = ? AND s.shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
		`, itemID, userID).Scan(&weight)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrShoppingItemNotFound
		}
		if err != nil {
			return fmt.Errorf("read piece weight: %w", err)
		}
		if !weight.Valid || weight.Float64 <= 0 {
			return ErrShoppingQuantityInvalid
		}
		quantity *= weight.Float64
	}
	if quantity > maxShoppingQuantity {
		return ErrShoppingQuantityInvalid
	}
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_list_items SET total_quantity = ?
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, quantity, itemID, userID)
	if err != nil {
		return fmt.Errorf("update item quantity: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// UpdateUserItem changes a manual item: its description and its quantity. With
// a unit (g, ml or pz) the quantity is a number, 0 meaning none; with an empty
// unit it is the free text freeText, kept for items typed before quantities
// had units.
func (r *ShoppingLists) UpdateUserItem(ctx context.Context, itemID, userID int64, description string, quantity float64, unit, freeText string) error {
	description = strings.TrimSpace(description)
	if description == "" {
		return ErrShoppingDescriptionRequired
	}
	var qtyPtr *float64
	var unitPtr *string
	text := strings.TrimSpace(freeText)
	if unit == "" {
		if quantity != 0 {
			return ErrShoppingQuantityInvalid
		}
	} else {
		if quantity < 0 || (unit != "g" && unit != "ml" && unit != "pz") {
			return ErrShoppingQuantityInvalid
		}
		text = formatManualQuantity(quantity, unit)
		if quantity > 0 {
			qtyPtr, unitPtr = &quantity, &unit
		}
	}
	var textPtr *string
	if text != "" {
		textPtr = &text
	}
	res, err := r.db.ExecContext(ctx, `
		UPDATE shopping_user_items SET description = ?, quantity_text = ?, quantity = ?, unit = ?
		WHERE id = ?
		  AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)
	`, description, textPtr, qtyPtr, unitPtr, itemID, userID)
	if err != nil {
		return fmt.Errorf("update user item: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrShoppingItemNotFound
	}
	return nil
}

// AddManualItem adds a manual item with a numeric quantity in g, ml or pz.
// When the description matches (case-insensitive) an ingredient already in
// the list, and the quantity can be expressed in that ingredient's unit
// (pieces need a unit weight), it is added to that row and merged is true;
// otherwise it becomes a manual item with the quantity formatted as text.
func (r *ShoppingLists) AddManualItem(ctx context.Context, listID, userID int64, description string, quantity float64, unit string) (merged bool, err error) {
	description = strings.TrimSpace(description)
	if description == "" {
		return false, fmt.Errorf("descrizione obbligatoria")
	}
	if quantity < 0 || (unit != "g" && unit != "ml" && unit != "pz") {
		return false, ErrShoppingQuantityInvalid
	}
	full, err := r.LoadFull(ctx, listID, userID)
	if err != nil {
		return false, err
	}
	if quantity > 0 {
		for _, it := range full.Items {
			ing := it.Ingredient
			if ing == nil || !strings.EqualFold(strings.TrimSpace(ing.Name), description) {
				continue
			}
			if unit == "pz" && ing.PieceWeight() <= 0 {
				break
			}
			if unit != "pz" && unit != string(ing.Unit) {
				break
			}
			add := macros.Grams(quantity, unit, ing)
			if _, err := r.db.ExecContext(ctx,
				`UPDATE shopping_list_items SET total_quantity = total_quantity + ? WHERE id = ?`, add, it.ID); err != nil {
				return false, fmt.Errorf("merge manual item: %w", err)
			}
			return true, nil
		}
	}
	id, err := r.AddUserItem(ctx, listID, userID, description, formatManualQuantity(quantity, unit))
	if err != nil {
		return false, err
	}
	if quantity > 0 {
		if _, err := r.db.ExecContext(ctx,
			`UPDATE shopping_user_items SET quantity = ?, unit = ? WHERE id = ?`, quantity, unit, id); err != nil {
			return false, fmt.Errorf("store manual quantity: %w", err)
		}
	}
	return false, nil
}

// formatManualQuantity renders «200 g» / «3 pz»; empty when there is no quantity.
func formatManualQuantity(q float64, unit string) string {
	if q <= 0 {
		return ""
	}
	return strconv.FormatFloat(q, 'f', -1, 64) + " " + unit
}
