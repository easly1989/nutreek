package main

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"time"

	"github.com/pressly/goose/v3"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/household"
	"github.com/amon2126/nutreek/internal/planner"
	"github.com/amon2126/nutreek/internal/service"
)

// world is a throwaway database for the rules that read their input from one. Every case has a
// user of its own; the ingredients and the recipes are shared.
type world struct {
	*gen
	ctx         context.Context
	store       *db.Store
	plans       *db.WeeklyPlans
	lists       *db.ShoppingLists
	ingredients []int64
	recipes     []int64
	err         error // the first error; the calls after it do nothing
}

var monday = time.Date(2026, 3, 2, 0, 0, 0, 0, time.UTC)

func openStore(ctx context.Context) (*db.Store, func(), error) {
	dir, err := os.MkdirTemp("", "oracle-gen")
	if err != nil {
		return nil, nil, err
	}
	store, err := db.Open(filepath.Join(dir, "gen.db"))
	if err != nil {
		return nil, nil, errors.Join(err, os.RemoveAll(dir))
	}
	goose.SetLogger(goose.NopLogger())
	closeAll := func() { _, _ = store.Close(), os.RemoveAll(dir) }
	if err := store.Migrate(ctx); err != nil {
		closeAll()
		return nil, nil, err
	}
	return store, closeAll, nil
}

func (w *world) insert(query string, args ...any) int64 {
	if w.err != nil {
		return 0
	}
	var res sql.Result
	if res, w.err = w.store.DB.ExecContext(w.ctx, query, args...); w.err != nil {
		return 0
	}
	id, _ := res.LastInsertId()
	return id
}

func (w *world) check(err error) { w.err = errors.Join(w.err, err) }

func (w *world) user() int64 {
	return w.insert(`INSERT INTO users (email, password_hash, display_name) VALUES (hex(randomblob(16)), '!', 'Test')`)
}

// catalog makes the shared ingredients and recipes.
func (w *world) catalog() {
	owner := w.user()
	for i := range 20 {
		var piece any
		if i%2 == 0 {
			piece = w.f(5, 300)
		}
		w.ingredients = append(w.ingredients, w.insert(`INSERT INTO ingredients (source, created_at, name, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, unit_weight_g)
			VALUES ('local', '2026-01-01', ?, ?, ?, ?, ?, ?, ?)`, fmt.Sprintf("Food %d", i), pick(w.gen, []string{"g", "g", "ml"}), w.f(0, 900), w.f(0, 90), w.f(0, 100), w.f(0, 100), piece))
	}
	for i := range 8 {
		recipe := w.insert(`INSERT INTO recipes (user_id, name, servings, is_public, created_at, updated_at) VALUES (?, ?, ?, 1, '2026-01-01', '2026-01-01')`, owner, fmt.Sprintf("Dish %d", i), 1+w.r.IntN(6))
		w.recipes = append(w.recipes, recipe)
		for range w.r.IntN(4) {
			w.insert(`INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, quantity_unit) VALUES (?, ?, ?, ?)`,
				recipe, pick(w.gen, w.ingredients), w.quantity(), pick(w.gen, []string{"g", "g", "pz"}))
		}
	}
}

// quantity is one the database takes.
func (w *world) quantity() float64 { return w.f(1, 400) }

// food is an ingredient or a recipe, with a quantity and its unit.
func (w *world) food() (recipe, ingredient any, quantity float64, unit string) {
	if w.r.IntN(4) == 0 {
		return pick(w.gen, w.recipes), nil, w.f(1, 4), "g"
	}
	return nil, pick(w.gen, w.ingredients), w.quantity(), pick(w.gen, []string{"g", "g", "ml", "pz"})
}

// plan fills a week of the user with a few meals.
func (w *world) plan(user int64, start time.Time) *domain.WeeklyPlan {
	if w.err != nil {
		return nil
	}
	plan, err := w.plans.GetOrCreateForWeek(w.ctx, user, start)
	if w.check(err); w.err != nil {
		return nil
	}
	for range w.r.IntN(6) {
		reminder := w.r.IntN(10) == 0
		meal := w.insert(`INSERT INTO meals (weekly_plan_id, day_of_week, name, is_reminder) VALUES (?, ?, 'Meal', ?)`, plan.ID, w.r.IntN(7), reminder)
		if reminder {
			continue
		}
		for range w.r.IntN(3) {
			recipe, ingredient, q, unit := w.food()
			w.insert(`INSERT INTO meal_items (meal_id, recipe_id, ingredient_id, quantity, quantity_unit, owner_skip) VALUES (?, ?, ?, ?, ?, ?)`,
				meal, recipe, ingredient, q, unit, w.r.IntN(10) == 0)
		}
		if w.r.IntN(6) == 0 {
			recipe, ingredient, q, _ := w.food()
			w.insert(`INSERT INTO meal_cheat_items (meal_id, recipe_id, ingredient_id, quantity) VALUES (?, ?, ?, ?)`, meal, recipe, ingredient, q)
		}
	}
	return plan
}

func (w *world) week(plan *domain.WeeklyPlan) *domain.WeeklyPlanFull {
	if w.err != nil {
		return &domain.WeeklyPlanFull{}
	}
	full, err := w.plans.LoadFull(w.ctx, plan)
	if w.check(err); err != nil {
		return &domain.WeeklyPlanFull{}
	}
	return full
}

// database writes the vectors of the rules that need one.
func (g *gen) database() error {
	ctx := context.Background()
	store, closeAll, err := openStore(ctx)
	if err != nil {
		return err
	}
	defer closeAll()
	w := &world{gen: g, ctx: ctx, store: store, plans: db.NewWeeklyPlans(store.DB)}
	w.lists = db.NewShoppingLists(store.DB, w.plans)
	for _, rule := range []func(){w.generateList, w.mergePlanRows, w.precheck, w.report, w.generateWeek, w.aligned} {
		rule()
		if w.err != nil {
			return w.err
		}
	}
	return nil
}

func (w *world) generateList() {
	emit := w.fn("db.ShoppingLists.Generate")
	w.catalog()
	hh := db.NewHousehold(w.store.DB)
	for range w.n {
		user := w.user()
		if w.r.IntN(4) > 0 {
			w.insert(`UPDATE users SET target_kcal = ? WHERE id = ?`, w.f(1200, 3500), user)
		}
		count := 1 + w.r.IntN(2)
		var plans []*domain.WeeklyPlan
		for i := range count {
			plans = append(plans, w.plan(user, monday.AddDate(0, 0, 7*i)))
		}
		for range w.r.IntN(4) * w.r.IntN(2) {
			person := w.insert(`INSERT INTO household_people (user_id, name, target_kcal) VALUES (?, 'Person', ?)`, user, w.f(500, 6000))
			w.insert(`INSERT INTO household_item_quantities (person_id, meal_item_id, quantity) SELECT ?, i.id, ? FROM meal_items i
				JOIN meals m ON m.id = i.meal_id JOIN weekly_plans p ON p.id = m.weekly_plan_id WHERE p.user_id = ? AND i.id % 5 = ?`, person, w.f(0, 200), user, w.r.IntN(5))
			w.insert(`INSERT INTO household_meal_skips (person_id, meal_id) SELECT ?, m.id FROM meals m
				JOIN weekly_plans p ON p.id = m.weekly_plan_id WHERE p.user_id = ? AND m.id % 5 = ?`, person, user, w.r.IntN(5))
		}
		if w.err != nil {
			return
		}
		list, err := w.lists.GetOrCreateList(w.ctx, user, monday, count)
		if w.check(err); w.err != nil {
			return
		}
		w.check(w.lists.Generate(w.ctx, list.ID, user))
		merges := w.merges(w.rows(list.ID, user))
		for from, to := range merges {
			w.insert(`INSERT INTO shopping_list_merges VALUES (?, ?, ?)`, list.ID, from, to)
		}
		// The rows that are there, before the list is generated again.
		w.check(w.lists.Generate(w.ctx, list.ID, user))
		w.insert(`UPDATE shopping_list_items SET checked = ingredient_id % 2, ignored = ingredient_id % 3 = 0, total_quantity = total_quantity + ? WHERE shopping_list_id = ? AND ingredient_id % 4 > 0`,
			pick(w.gen, []float64{0, 0.005, -0.0099, 0.0101, 0.5}), list.ID)
		before := w.rows(list.ID, user)
		w.check(w.lists.Generate(w.ctx, list.ID, user))
		after := w.rows(list.ID, user)
		shares, err := w.lists.Shares(w.ctx, list.ID, user)
		w.check(err)

		var target sql.NullFloat64
		w.check(w.store.DB.QueryRowContext(w.ctx, `SELECT target_kcal FROM users WHERE id = ?`, user).Scan(&target))
		people, err := hh.List(w.ctx, user)
		w.check(err)
		var weeks []any
		for _, plan := range plans {
			var persons []household.Person
			chosen, err := hh.Week(w.ctx, user, plan.ID)
			w.check(err)
			for _, p := range people {
				persons = append(persons, household.Person{ID: p.ID, Ratio: household.Ratio(p.TargetKcal, target.Float64), Quantities: chosen.Quantities[p.ID], Skipped: chosen.Skips[p.ID]})
			}
			weeks = append(weeks, obj{"days": w.week(plan).Days, "people": persons})
		}
		if w.err != nil {
			return
		}
		emit(obj{"weeks": weeks, "merges": merges, "before": before}, obj{"items": after, "shares": shares}, nil)
	}
}

// merges are chains of ingredients merged one into the next. Go adds them in a random order
// (DV-16), which shows as soon as three rows become one: such a chain is left out.
func (w *world) merges(rows map[int64]any) map[int64]int64 {
	out := map[int64]int64{}
	ids := w.r.Perm(len(w.ingredients))
	for len(ids) > 5 && w.r.IntN(4) > 0 {
		chain := ids[:1+w.r.IntN(5)]
		ids = ids[len(chain):]
		present := 0
		for _, i := range chain {
			if rows[w.ingredients[i]] != nil {
				present++
			}
		}
		if present > 2 {
			continue
		}
		for i := range chain { // the last one into itself, which says nothing
			out[w.ingredients[chain[i]]] = w.ingredients[chain[min(i+1, len(chain)-1)]]
		}
	}
	return out
}

// rows are the rows of a list that come from the meals, by ingredient.
func (w *world) rows(list, user int64) map[int64]any {
	out := map[int64]any{}
	if w.err != nil {
		return out
	}
	full, err := w.lists.LoadFull(w.ctx, list, user)
	if w.check(err); err != nil {
		return out
	}
	for _, it := range full.Items {
		out[it.IngredientID] = obj{"quantity": it.TotalQuantity, "checked": it.Checked, "ignored": it.Ignored}
	}
	return out
}

// listItem is a row of the two kinds, made in the database.
func (w *world) listItem(list int64, manual bool) (key string) {
	if manual {
		var q, unit any
		if w.r.IntN(6) > 0 {
			q, unit = w.quantity(), pick(w.gen, []string{"g", "ml", "pz"})
		}
		return db.RowKeyUserItem(w.insert(`INSERT INTO shopping_user_items (shopping_list_id, created_at, description, quantity, unit) VALUES (?, '2026-01-01', 'Item', ?, ?)`, list, q, unit))
	}
	for {
		id := pick(w.gen, w.ingredients)
		var n int
		w.check(w.store.DB.QueryRowContext(w.ctx, `SELECT COUNT(*) FROM shopping_list_items WHERE shopping_list_id = ? AND ingredient_id = ?`, list, id).Scan(&n))
		if n == 0 || w.err != nil {
			w.insert(`INSERT INTO shopping_list_items (shopping_list_id, ingredient_id, total_quantity) VALUES (?, ?, ?)`, list, id, w.quantity())
			return db.RowKeyIngredient(id)
		}
	}
}

func (w *world) newList() (user, list int64) {
	user = w.user()
	return user, w.insert(`INSERT INTO shopping_lists (user_id, week_start) VALUES (?, '2026-03-02')`, user)
}

func (w *world) load(list, user int64) *domain.ShoppingListFull {
	if w.err != nil {
		return &domain.ShoppingListFull{}
	}
	full, err := w.lists.LoadFull(w.ctx, list, user)
	if w.check(err); err != nil {
		return &domain.ShoppingListFull{}
	}
	return full
}

// mergePlanRows merges two rows; for two ingredients, what becomes of the rows of the plan.
func (w *world) mergePlanRows() {
	emit := w.fn("db.ShoppingLists.MergeRows")
	for range w.n {
		user, list := w.newList()
		keys := []string{w.listItem(list, w.r.IntN(2) == 0), w.listItem(list, w.r.IntN(2) == 0)}
		keep, drop := keys[0], keys[w.r.IntN(8)/7^1]
		before := w.load(list, user)
		if w.err != nil {
			return
		}
		var item int64
		plan, err := w.plans.GetOrCreateForWeek(w.ctx, user, monday)
		if w.check(err); w.err != nil {
			return
		}
		quantity, unit := w.quantity(), pick(w.gen, []string{"g", "pz", "pz"})
		if _, id, _ := db.ParseRowKey(drop); drop[0] == 'i' {
			meal := w.insert(`INSERT INTO meals (weekly_plan_id, day_of_week, name) VALUES (?, 0, 'Meal')`, plan.ID)
			item = w.insert(`INSERT INTO meal_items (meal_id, ingredient_id, quantity, quantity_unit) VALUES (?, ?, ?, ?)`, meal, id, quantity, unit)
		}
		_, err = w.lists.MergeRows(w.ctx, list, user, keep, drop)
		var class any
		if errors.Is(err, db.ErrShoppingMergeInvalid) {
			class = "invalid"
		} else {
			w.check(err)
		}
		in := obj{"items": before.Items, "userItems": before.UserItems, "keep": keep, "drop": drop}
		out := obj{}
		if item != 0 {
			in["planQuantity"], in["planUnit"] = quantity, unit
			var q float64
			var u string
			w.check(w.store.DB.QueryRowContext(w.ctx, `SELECT quantity, quantity_unit FROM meal_items WHERE id = ?`, item).Scan(&q, &u))
			out["planQuantity"], out["planUnit"] = q, u
		}
		after := w.load(list, user)
		for _, it := range after.Items {
			if db.RowKeyIngredient(it.IngredientID) == keep {
				out["quantity"] = it.TotalQuantity
			}
		}
		for _, it := range after.UserItems {
			if db.RowKeyUserItem(it.ID) == keep {
				out["quantity"], out["text"] = it.Quantity, it.QuantityText
			}
		}
		emit(in, obj{"class": class, "after": out}, nil)
	}
}

func (w *world) precheck() {
	emit := w.fn("db.ShoppingLists.ApplyPrecheck")
	for range w.n {
		user, list := w.newList()
		var choices []db.PrecheckChoice
		for i := range 1 + w.r.IntN(5) {
			key := w.listItem(list, i%2 == 0)
			c := db.PrecheckChoice{Key: key, State: pick(w.gen, []string{"have", "some", "some", "need"}), Have: w.quantity(), Unit: pick(w.gen, []string{"g", "g", "ml", "pz", " g "})}
			choices = append(choices, c)
		}
		full := w.load(list, user)
		for i := range choices { // most of the answers can be applied
			if w.r.IntN(15) == 0 {
				choices[i].Unit = "kg"
				continue
			}
			for _, it := range full.UserItems {
				if db.RowKeyUserItem(it.ID) == choices[i].Key {
					choices[i].Unit = it.Unit
					choices[i].Have = pick(w.gen, []float64{it.Quantity, it.Quantity - 0.005, it.Quantity - 0.006, choices[i].Have})
					if it.Quantity == 0 {
						choices[i].State = "need"
					}
				}
			}
			for _, it := range full.Items {
				if db.RowKeyIngredient(it.IngredientID) == choices[i].Key {
					choices[i].Unit = string(it.Ingredient.Unit)
					choices[i].Have = pick(w.gen, []float64{it.TotalQuantity, it.TotalQuantity - 0.05, it.TotalQuantity - 0.06, choices[i].Have})
					if it.Ingredient.PieceWeight() > 0 && w.r.IntN(2) == 0 {
						choices[i].Unit, choices[i].Have = "pz", w.f(1, 5)
					}
				}
			}
		}
		switch w.r.IntN(12) {
		case 0:
			choices = append(choices, db.PrecheckChoice{Key: pick(w.gen, []string{"i999999", "u999999", "i05", "x1", ""}), State: "need"})
		case 1:
			choices = append(choices, db.PrecheckChoice{Key: choices[0].Key, State: "maybe"}) // a repeated key counts once
		case 2:
			choices[0].State = pick(w.gen, []string{"", "HAVE"})
		case 3:
			choices[0].State, choices[0].Have = "some", pick(w.gen, []float64{0, -1, 1e6, 1000001})
		}
		if w.err != nil {
			return
		}
		err := w.lists.ApplyPrecheck(w.ctx, list, user, choices)
		if err != nil && !errors.Is(err, db.ErrShoppingPrecheckInvalid) {
			w.check(err)
			return
		}
		after := w.load(list, user)
		emit(obj{"items": full.Items, "userItems": full.UserItems, "choices": choices}, obj{"ok": err == nil, "items": after.Items, "userItems": after.UserItems}, nil)
	}
}

func (w *world) report() {
	emit := w.fn("service.TDEEService.Report")
	s := service.TDEEService{WeightLogs: db.NewWeightLogs(w.store.DB), WeeklyPlans: w.plans}
	const weeks = 4
	for range w.n {
		user := w.user()
		var in []any
		for i := range weeks {
			start := monday.AddDate(0, 0, 7*(i-weeks+1))
			in = append(in, obj{"monday": start, "days": w.week(w.plan(user, start)).Days})
		}
		for range w.r.IntN(5) {
			w.insert(`INSERT OR IGNORE INTO weight_logs (user_id, created_at, measured_at, weight_kg) VALUES (?, '2026-01-01', ?, ?)`, user, monday.AddDate(0, 0, w.r.IntN(35)-28).Format("2006-01-02"), w.f(50, 120))
		}
		if w.err != nil {
			return
		}
		u := &domain.User{ID: user}
		if w.r.IntN(3) > 0 {
			u.BMR, u.TargetKcal = ptr(w.f(1000, 2500)), ptr(w.f(1200, 3500))
		}
		if w.r.IntN(3) > 0 {
			u.ActivityLevel = ptr(pick(w.gen, []string{"sedentary", "light", "moderate", "active", "athlete", "other"}))
		}
		logs, err := s.WeightLogs.ForRange(w.ctx, user, monday.AddDate(0, 0, -7*weeks), monday.AddDate(0, 0, 6))
		w.check(err)
		out, err := s.Report(w.ctx, u, weeks, monday)
		if w.check(err); w.err != nil {
			return
		}
		emit(obj{"weeks": in, "logs": logs, "bmr": u.BMR, "activity": u.ActivityLevel, "target": u.TargetKcal}, out, nil)
	}
}

func (w *world) generateWeek() {
	emit := w.fn("service.PlannerService.GenerateWeek")
	recipes := db.NewRecipes(w.store.DB)
	s := service.PlannerService{WeeklyPlans: w.plans, NutritionistPlans: db.NewNutritionistPlans(w.store.DB), Recipes: recipes}
	hidden := w.insert(`INSERT INTO recipes (user_id, name) VALUES (?, 'Hidden')`, w.user())
	w.insert(`INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity) VALUES (?, ?, 100)`, hidden, w.ingredients[0])
	for range w.n {
		user := w.user()
		plan := w.insert(`INSERT INTO nutritionist_plans (user_id) VALUES (?)`, user)
		for i := range w.r.IntN(5) {
			kind := w.insert(`INSERT INTO nutritionist_meal_types (plan_id, name, sort_order) VALUES (?, ?, ?)`, plan, fmt.Sprintf("Meal %d", i), i)
			for range w.r.IntN(5) {
				variation := w.insert(`INSERT INTO nutritionist_meal_variations (meal_type_id) VALUES (?)`, kind)
				for range w.r.IntN(4) {
					recipe, ingredient, q, unit := w.food()
					if recipe != nil && w.r.IntN(5) == 0 {
						recipe = hidden
					}
					w.insert(`INSERT INTO nutritionist_meal_items (variation_id, recipe_id, ingredient_id, quantity, quantity_unit) VALUES (?, ?, ?, ?, ?)`, variation, recipe, ingredient, q, unit)
				}
			}
		}
		start := monday.AddDate(0, 0, 7*w.r.IntN(50))
		empty := w.r.IntN(6) > 0
		if w.err != nil {
			return
		}
		week, err := w.plans.GetOrCreateForWeek(w.ctx, user, start)
		if w.check(err); w.err != nil {
			return
		}
		if !empty {
			w.insert(`INSERT INTO meals (weekly_plan_id, day_of_week, name) VALUES (?, 0, 'Meal')`, week.ID)
		}
		target := planner.DayTarget{Kcal: w.f(1200, 3500)}
		if w.r.IntN(2) == 0 {
			target.Protein, target.Carbs, target.Fat = w.f(0, 200), w.f(0, 400), w.f(0, 120)
		}
		if w.r.IntN(8) == 0 {
			target.Kcal = pick(w.gen, []float64{0, -1})
		}
		full, err := s.NutritionistPlans.LoadPlanFull(w.ctx, user)
		w.check(err)
		// The dishes the user can see, for the numbers of a serving.
		dishes := map[int64]any{}
		for _, kind := range full.MealTypes {
			for _, v := range kind.Variations {
				for _, it := range v.Items {
					if it.RecipeID == nil {
						continue
					}
					if dish, err := recipes.GetWithItems(w.ctx, *it.RecipeID, user); err == nil {
						dishes[*it.RecipeID] = obj{"servings": dish.Servings, "items": dish.Items}
					}
				}
			}
		}
		err = s.GenerateWeek(w.ctx, user, start, target)
		var class any
		var meals []any
		switch {
		case errors.Is(err, service.ErrNoTarget):
			class = "no_target"
		case errors.Is(err, service.ErrWeekNotEmpty):
			class = "week_not_empty"
		case errors.Is(err, service.ErrNoNutritionistPool):
			class = "no_pool"
		case err != nil:
			w.check(err)
		default:
			for _, day := range w.week(week).Days {
				for _, m := range day {
					var foods []any // which variation it was: its rows are copied
					for _, it := range m.Items {
						foods = append(foods, obj{"recipe": it.RecipeID, "ingredient": it.IngredientID, "quantity": it.Quantity, "unit": it.QuantityUnit})
					}
					meals = append(meals, obj{"day": m.DayOfWeek, "name": m.Name, "order": m.SortOrder, "foods": foods})
				}
			}
		}
		if w.err != nil {
			return
		}
		emit(obj{"plan": full.MealTypes, "dishes": dishes, "target": target, "empty": empty, "monday": start}, obj{"class": class, "meals": meals}, nil)
	}
}

// aligned edits an imported ingredient: does it still say what OpenFoodFacts says (R-32)?
func (w *world) aligned() {
	emit := w.fn("db.Ingredients.Update")
	repo := db.NewIngredients(w.store.DB)
	for i := range w.n {
		opt := func(hi float64) *float64 {
			if w.r.IntN(3) == 0 {
				return nil
			}
			return ptr(w.f(0, hi))
		}
		brand := pick(w.gen, []*string{nil, ptr("Acme")})
		id, err := repo.CreateOFF(w.ctx, fmt.Sprint(i), "Test food", brand, domain.UnitGram, w.f(0, 900), w.f(0, 90), w.f(0, 90), w.f(0, 90), nil, opt(300), nil, opt(50), opt(50), opt(50), opt(3))
		if w.check(err); w.err != nil {
			return
		}
		old, err := repo.GetByID(w.ctx, id)
		if w.check(err); w.err != nil {
			return
		}
		e := *old
		by := []float64{0, 0.0004, 0.0006, 0.005, 0.009, 0.011}
		move := func(v *float64) *float64 {
			if v == nil || w.r.IntN(12) == 0 {
				return pick(w.gen, []*float64{nil, nil, nil, ptr(1.0)})
			}
			return ptr(*v + pick(w.gen, by[:2+w.r.IntN(5)]))
		}
		e.KcalPer100, e.FatPer100 = e.KcalPer100+pick(w.gen, by), e.FatPer100+pick(w.gen, by)
		e.UnitWeightG, e.FiberPer100, e.SodiumPer100 = move(e.UnitWeightG), move(e.FiberPer100), move(e.SodiumPer100)
		switch w.r.IntN(12) {
		case 0:
			e.Name = " Test food "
		case 1:
			e.Name = "test food"
		case 2:
			e.Brand = ptr(pick(w.gen, []string{"", "acme", "Acme"}))
		case 3:
			e.Unit = domain.UnitMilliliter
		}
		pieces := w.f(1, 5)
		recipe := w.insert(`INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, quantity_unit) VALUES (?, ?, ?, 'pz')`, w.recipes[0], id, pieces)
		w.check(repo.Update(w.ctx, id, e.Name, e.Brand, e.Unit, e.KcalPer100, e.ProteinPer100, e.CarbsPer100, e.FatPer100, e.UnitWeightG, nil, e.FiberPer100, e.SugarsPer100, e.SaturatedFatPer100, e.SodiumPer100))
		var q float64
		var unit string
		w.check(w.store.DB.QueryRowContext(w.ctx, `SELECT quantity, quantity_unit FROM recipe_ingredients WHERE id = ?`, recipe).Scan(&q, &unit))
		after, err := repo.GetByID(w.ctx, id)
		if w.check(err); w.err != nil {
			return
		}
		old.CreatedAt, old.LastVerifiedAt, e.CreatedAt, e.LastVerifiedAt = time.Time{}, nil, time.Time{}, nil // the clock
		emit(obj{"old": old, "new": e, "pieces": pieces}, obj{"aligned": after.OFFAligned, "quantity": q, "unit": unit}, nil)
	}
}
