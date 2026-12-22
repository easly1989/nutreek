package main

import (
	"math"

	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/macros"
)

var units = []string{"g", "g", "ml", "pz", "pz", "", "kg"}

func (g *gen) ingredient() domain.Ingredient {
	ing := domain.Ingredient{
		ID:         int64(1 + g.r.IntN(30)),
		Name:       pick(g, []string{"Apple", "Banana", "Oats", "Riso", "Latte", "Zucchero", "Èpsilon", "apple"}),
		Unit:       pick(g, []domain.IngredientUnit{domain.UnitGram, domain.UnitMilliliter}),
		KcalPer100: g.x(0, 900), ProteinPer100: g.x(0, 90), CarbsPer100: g.x(0, 100), FatPer100: g.x(0, 100),
	}
	if g.r.IntN(2) == 0 {
		ing.UnitWeightG = ptr(g.x(1, 300))
	}
	return ing
}

func (g *gen) recipeItems() []domain.RecipeItemFull {
	var out []domain.RecipeItemFull
	for i := range g.r.IntN(4) {
		ing := g.ingredient()
		out = append(out, domain.RecipeItemFull{
			RecipeItem: domain.RecipeItem{ID: int64(i + 1), IngredientID: ing.ID, Quantity: g.x(0, 500), QuantityUnit: pick(g, units)},
			Ingredient: ing,
		})
	}
	return out
}

// mealItem is an ingredient row, a recipe row (maybe customized) or, rarely, neither.
func (g *gen) mealItem(mealID int64) domain.MealItemFull {
	it := domain.MealItemFull{MealItem: domain.MealItem{
		ID: int64(1 + g.r.IntN(1000)), MealID: mealID, Quantity: g.x(0, 400), QuantityUnit: pick(g, units), OwnerSkip: g.r.IntN(10) == 0,
	}}
	switch k := g.r.IntN(10); {
	case k < 6:
		ing := g.ingredient()
		it.IngredientID, it.Ingredient = &ing.ID, &ing
	case k < 9:
		it.Quantity = g.x(0, 4) // servings
		it.Recipe = &domain.Recipe{ID: int64(1 + g.r.IntN(30)), Servings: g.r.IntN(6) - 1}
		it.RecipeID, it.RecipeItems = &it.Recipe.ID, g.recipeItems()
		if g.r.IntN(4) == 0 {
			for range 1 + g.r.IntN(3) {
				c := domain.MealItemCustomization{Quantity: g.x(0, 300)}
				if g.r.IntN(5) > 0 {
					ing := g.ingredient()
					c.IngredientID, c.Ingredient = ing.ID, &ing
				}
				it.Customizations = append(it.Customizations, c)
			}
		}
	}
	return it
}

func (g *gen) meals(max int) []domain.MealWithItems {
	var out []domain.MealWithItems
	for i := range g.r.IntN(max + 1) {
		m := domain.MealWithItems{Meal: domain.Meal{ID: int64(i + 1), IsReminder: g.r.IntN(10) == 0}}
		for range g.r.IntN(3) {
			m.Items = append(m.Items, g.mealItem(m.ID))
		}
		if g.r.IntN(5) == 0 {
			m.Cheats = append(m.Cheats, g.mealItem(m.ID))
		}
		out = append(out, m)
	}
	return out
}

func (g *gen) total() macros.Macros {
	return macros.Macros{Kcal: g.x(0, 3000), Protein: g.x(0, 200), Carbs: g.x(0, 400), Fat: g.x(0, 150)}
}

func (g *gen) macros() {
	oats := domain.Ingredient{ID: 1, Name: "Oats", Unit: domain.UnitGram, KcalPer100: 372, ProteinPer100: 13.5, CarbsPer100: 58.7, FatPer100: 7}
	egg := domain.Ingredient{ID: 2, Name: "Egg", Unit: domain.UnitGram, KcalPer100: 143, ProteinPer100: 12.6, CarbsPer100: 0.7, FatPer100: 9.5, UnitWeightG: ptr(60.0)}
	noWeight, zeroWeight := oats, egg
	zeroWeight.UnitWeightG = ptr(0.0)
	edgeQ := append([]float64{1, 33.3, 100, 250, 1e6}, specials...)

	emit := g.fn("macros.FromIngredient")
	from := func(i domain.Ingredient, q float64) {
		emit(obj{"ingredient": i, "quantity": q}, macros.FromIngredient(i, q), nil)
	}
	for _, q := range edgeQ {
		from(oats, q)
	}
	for range g.n {
		from(g.ingredient(), g.x(-10, 1000))
	}

	emit = g.fn("macros.Grams")
	grams := func(q float64, u string, i *domain.Ingredient) {
		emit(obj{"quantity": q, "unit": u, "ingredient": i}, macros.Grams(q, u, i), nil)
	}
	for _, u := range []string{"g", "ml", "pz", "", "kg", "PZ"} {
		for _, i := range []*domain.Ingredient{nil, &egg, &noWeight, &zeroWeight} {
			grams(2, u, i)
		}
	}
	for range g.n {
		i := g.ingredient()
		grams(g.x(-5, 500), pick(g, units), &i)
	}

	emit = g.fn("macros.PerServing")
	per := func(t macros.Macros, s int) { emit(obj{"total": t, "servings": s}, macros.PerServing(t, s), nil) }
	for _, s := range []int{-1, 0, 1, 3, 7, math.MaxInt32} {
		per(macros.Macros{Kcal: 100, Protein: 10, Carbs: 0.1, Fat: 1e-9}, s)
	}
	for range g.n {
		per(g.total(), g.r.IntN(14)-2)
	}

	emit = g.fn("macros.EnergyShares")
	shares := func(m macros.Macros) { emit(obj{"macros": m}, m.EnergyShares(), nil) }
	for _, v := range specials {
		shares(macros.Macros{Protein: v, Carbs: 1})
	}
	shares(macros.Macros{})
	for range g.n {
		shares(g.total())
	}

	emit = g.fn("macros.ForRecipe")
	recipe := func(items []macros.IngredientItem) { emit(obj{"items": items}, macros.ForRecipe(items), nil) }
	recipe(nil)
	recipe([]macros.IngredientItem{{Ingredient: oats, Quantity: 80}, {Ingredient: egg, Quantity: -1}})
	for range g.n {
		var items []macros.IngredientItem
		for range g.r.IntN(6) {
			items = append(items, macros.IngredientItem{Ingredient: g.ingredient(), Quantity: g.x(0, 500)})
		}
		recipe(items)
	}

	emit = g.fn("macros.ForRecipeItems")
	rows := func(items []domain.RecipeItemFull) { emit(obj{"items": items}, macros.ForRecipeItems(items), nil) }
	rows(nil)
	for range g.n {
		rows(g.recipeItems())
	}

	emit = g.fn("macros.ForMealItem")
	item := func(it domain.MealItemFull) { emit(obj{"item": it}, macros.ForMealItem(it), nil) }
	item(domain.MealItemFull{})
	item(domain.MealItemFull{MealItem: domain.MealItem{Quantity: 2, QuantityUnit: "pz"}, Ingredient: &egg})
	item(domain.MealItemFull{MealItem: domain.MealItem{Quantity: 2, QuantityUnit: "pz"}, Ingredient: &noWeight})
	item(domain.MealItemFull{MealItem: domain.MealItem{Quantity: 1, OwnerSkip: true}, Ingredient: &egg})
	item(domain.MealItemFull{MealItem: domain.MealItem{Quantity: 1}, Recipe: &domain.Recipe{Servings: 0}, RecipeItems: []domain.RecipeItemFull{{RecipeItem: domain.RecipeItem{Quantity: 100, QuantityUnit: "g"}, Ingredient: oats}}})
	item(domain.MealItemFull{MealItem: domain.MealItem{Quantity: 1}, Recipe: &domain.Recipe{Servings: 2}, Customizations: []domain.MealItemCustomization{{Quantity: 50}}})
	for range g.n {
		item(g.mealItem(1))
	}

	// The same random meals through the sums of a meal, a day and a week.
	emit = g.fn("macros.ForMeal")
	emit(obj{"items": []domain.MealItemFull{}}, macros.ForMeal(nil), nil)
	for range g.n {
		var items []domain.MealItemFull
		for range g.r.IntN(5) {
			items = append(items, g.mealItem(1))
		}
		emit(obj{"items": items}, macros.ForMeal(items), nil)
	}
	emit = g.fn("macros.ForMealEffective")
	for range g.n {
		m := domain.MealWithItems{Items: []domain.MealItemFull{g.mealItem(1)}}
		if g.r.IntN(2) == 0 {
			m.Cheats = []domain.MealItemFull{g.mealItem(1)}
		}
		emit(obj{"meal": m}, macros.ForMealEffective(m), nil)
	}
	emit = g.fn("macros.ForDay")
	emit(obj{"meals": []domain.MealWithItems{}}, macros.ForDay(nil), nil)
	for range g.n {
		day := g.meals(4)
		emit(obj{"meals": day}, macros.ForDay(day), nil)
	}
	emit = g.fn("macros.ForWeek")
	emit(obj{"days": [7][]domain.MealWithItems{}}, macros.ForWeek([7][]domain.MealWithItems{}), nil)
	for range g.n {
		var days [7][]domain.MealWithItems
		for d := range days {
			days[d] = g.meals(2)
		}
		emit(obj{"days": days}, macros.ForWeek(days), nil)
	}

	emit = g.fn("macros.ForNutritionistVariation")
	for range g.n {
		var items []domain.NutritionistItem
		recipes := map[int64]macros.Macros{}
		for range g.r.IntN(5) {
			it := domain.NutritionistItem{Quantity: g.x(0, 300), QuantityUnit: pick(g, units)}
			switch g.r.IntN(3) {
			case 0:
				i := g.ingredient()
				it.IngredientID, it.Ingredient = &i.ID, &i
			case 1: // a recipe, sometimes missing from the map
				id := int64(1 + g.r.IntN(5))
				it.RecipeID = &id
				if g.r.IntN(4) > 0 {
					recipes[id] = g.total()
				}
			}
			items = append(items, it)
		}
		emit(obj{"items": items, "recipePerServing": recipes}, macros.ForNutritionistVariation(items, recipes), nil)
	}

	emit = g.fn("macros.ScoreDay")
	score := func(meals []domain.MealWithItems) { emit(obj{"meals": meals}, macros.ScoreDay(meals), nil) }
	ate := func(q float64) []domain.MealItemFull {
		return []domain.MealItemFull{{MealItem: domain.MealItem{Quantity: q, QuantityUnit: "g"}, Ingredient: &oats}}
	}
	score(nil)
	for _, c := range [][2]float64{{100, 100}, {100, 0}, {0, 100}, {0, 0}, {100, 200}, {100, 300}, {100, 50}} {
		score([]domain.MealWithItems{{Items: ate(c[0]), Cheats: ate(c[1])}})
	}
	for range g.n {
		score(g.meals(4))
	}

	emit = g.fn("macros.ScoreWeek")
	week := func(days []macros.AdherenceScore) { emit(obj{"days": days}, macros.ScoreWeek(days), nil) }
	week(nil)
	week([]macros.AdherenceScore{{Score: 80}})
	for range g.n {
		var days []macros.AdherenceScore
		for range g.r.IntN(9) {
			d := macros.AdherenceScore{Score: g.f(0, 100)}
			if g.r.IntN(4) > 0 {
				d.PlannedMacros = g.total()
			}
			days = append(days, d)
		}
		week(days)
	}

	emit = g.fn("macros.Streak")
	streak := func(s []float64, t float64) {
		emit(obj{"scores": s, "threshold": t}, macros.Streak(s, t), nil)
	}
	streak(nil, 80)
	streak([]float64{100, 80, 79.999999999, 80}, 80)
	streak([]float64{math.NaN(), math.NaN()}, 80)
	for range g.n {
		var s []float64
		for range g.r.IntN(12) {
			s = append(s, g.x(60, 100))
		}
		streak(s, g.f(60, 100))
	}

	emit = g.fn("macros.ReplacementQuantity")
	repl := func(q float64, u string, old *domain.Ingredient) {
		rq, ru := macros.ReplacementQuantity(q, u, old)
		emit(obj{"quantity": q, "unit": u, "old": old}, obj{"quantity": rq, "unit": ru}, nil)
	}
	for _, u := range []string{"g", "ml", "pz"} {
		repl(2, u, &egg)
		repl(2, u, nil)
	}
	for range g.n {
		i := g.ingredient()
		repl(g.x(0, 500), pick(g, units), &i)
	}

	// Finite values only: the decoder rejects the others (DV-15), and NaN would make the
	// order depend on the sort algorithm.
	emit = g.fn("macros.RankReplacements")
	rank := func(cur macros.Macros, grams float64, curID int64, cands []*domain.Ingredient, same map[int64]bool, limit int) {
		emit(obj{"cur": cur, "grams": grams, "curID": curID, "candidates": cands, "sameCategory": same, "limit": limit},
			macros.RankReplacements(cur, grams, curID, cands, same, limit), nil)
	}
	twin, twinB := oats, oats // equal distance: by name, then input order
	twin.ID, twin.Name, twinB.ID = 3, "oats", 4
	rank(macros.Macros{Kcal: 100}, 100, 1, []*domain.Ingredient{&oats, nil, &twin, &twinB, &egg}, map[int64]bool{2: true}, 0)
	rank(macros.Macros{}, 0, 0, []*domain.Ingredient{&twinB, &twin}, nil, 1)
	for range g.n {
		var cands []*domain.Ingredient
		same := map[int64]bool{}
		for i := range g.r.IntN(8) {
			c := domain.Ingredient{ID: int64(i + 1), Name: pick(g, []string{"a", "b", "B", "é"}),
				KcalPer100: g.f(0, 4) * 100, ProteinPer100: g.f(0, 3), CarbsPer100: g.f(0, 3), FatPer100: g.f(0, 3)}
			cands = append(cands, &c)
			if g.r.IntN(3) == 0 {
				same[c.ID] = true
			}
		}
		cur := macros.Macros{Kcal: g.f(0, 400), Protein: g.f(0, 5), Carbs: g.f(0, 5), Fat: g.f(0, 5)}
		rank(cur, g.f(0, 200), int64(g.r.IntN(8)), cands, same, g.r.IntN(5))
	}
}
