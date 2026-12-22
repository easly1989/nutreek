package main

import (
	"math"
	"time"

	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/household"
	"github.com/amon2126/nutreek/internal/macros"
	"github.com/amon2126/nutreek/internal/planner"
	"github.com/amon2126/nutreek/internal/tdee"
)

func (g *gen) tdee() {
	zones := []*time.Location{time.UTC, time.UTC, time.FixedZone("", 3600), time.FixedZone("", -5*3600)}
	monday := time.Date(2026, 3, 2, 0, 0, 0, 0, time.UTC)
	week := func() tdee.WeekData {
		return tdee.WeekData{AvgKcal: g.x(800, 4000), StartWeight: g.x(50, 120), EndWeight: g.x(50, 120)}
	}
	w := func(kcal, start, end float64) tdee.WeekData {
		return tdee.WeekData{AvgKcal: kcal, StartWeight: start, EndWeight: end}
	}

	emit := g.fn("tdee.Estimate")
	one := func(d tdee.WeekData) { emit(obj{"week": d}, tdee.Estimate(d), nil) }
	for _, d := range []tdee.WeekData{w(0, 80, 80), w(2000, 0, 80), w(2000, 80, 0), w(2000, 80, 80), w(2000, 80, 79.5), w(2000, 80, 80.5), w(math.NaN(), 80, 80), w(2000, 80, math.Inf(1))} {
		one(d)
	}
	for range g.n {
		one(week())
	}

	emit = g.fn("tdee.EstimateFromHistory")
	hist := func(weeks []tdee.WeekData) {
		v, conf := tdee.EstimateFromHistory(weeks)
		emit(obj{"weeks": weeks}, obj{"tdee": v, "confidence": conf}, nil)
	}
	hist(nil)
	for _, kcal := range []float64{500, math.Nextafter(500, 1e9), math.Nextafter(8000, 0), 8000} { // sanity window, exclusive
		hist([]tdee.WeekData{w(kcal, 80, 80)})
	}
	for n := 1; n <= 6; n++ {
		var weeks []tdee.WeekData
		for i := range n {
			weeks = append(weeks, w(2000+float64(i)*33.3, 80, 80))
		}
		hist(weeks)
	}
	for range g.n {
		var weeks []tdee.WeekData
		for range g.r.IntN(14) {
			weeks = append(weeks, week())
		}
		hist(weeks)
	}

	emit = g.fn("tdee.InterpolateWeight")
	interp := func(logs []domain.WeightLog, at time.Time) {
		emit(obj{"logs": logs, "at": at}, tdee.InterpolateWeight(logs, at), nil)
	}
	log := func(at time.Time, kg float64) domain.WeightLog { return domain.WeightLog{MeasuredAt: at, WeightKg: kg} }
	a, b := log(monday, 80), log(monday.AddDate(0, 0, 10), 78)
	interp(nil, monday)
	for _, d := range []int{-3, 0, 3, 10, 20} {
		interp([]domain.WeightLog{b, a}, monday.AddDate(0, 0, d))
	}
	interp([]domain.WeightLog{a, log(monday, 90)}, monday) // same day twice: the first wins
	// sameDay compares calendar fields in each value's own zone.
	interp([]domain.WeightLog{a, b}, time.Date(2026, 3, 2, 23, 30, 0, 0, zones[3]))
	interp([]domain.WeightLog{a, b}, time.Date(2026, 3, 1, 23, 30, 0, 0, zones[2]))
	for range g.n {
		var logs []domain.WeightLog
		for range g.r.IntN(7) {
			logs = append(logs, log(monday.AddDate(0, 0, g.r.IntN(30)-10), g.x(50, 120)))
		}
		interp(logs, time.Date(2026, 3, 2+g.r.IntN(30)-10, g.r.IntN(2)*g.r.IntN(24), 0, 0, 0, pick(g, zones)))
	}
}

func (g *gen) planner() {
	slot := func() planner.Slot {
		s := planner.Slot{Name: pick(g, []string{"Colazione", "Pranzo", "Cena", "Spuntino"})}
		for i := range g.r.IntN(6) {
			m := macros.Macros{Kcal: g.x(0, 900), Protein: g.x(0, 60), Carbs: g.x(0, 120), Fat: g.x(0, 50)}
			if i > 0 && g.r.IntN(5) == 0 { // a tie: the shuffled order decides
				m = s.Variations[0].Macros
			}
			s.Variations = append(s.Variations, planner.Variation{ID: int64(i + 1), Macros: m})
		}
		return s
	}
	day := func() []planner.Slot {
		var out []planner.Slot
		for range g.r.IntN(6) {
			out = append(out, slot())
		}
		return out
	}
	target := func() planner.DayTarget {
		t := planner.DayTarget{Kcal: g.x(1200, 3500)}
		if g.r.IntN(2) == 0 {
			t.Protein, t.Carbs, t.Fat = g.x(0, 200), g.x(0, 400), g.x(0, 120)
		}
		return t
	}
	seed := func() int64 {
		if g.r.IntN(2) == 0 { // what the service passes: a Monday, in Unix seconds
			return 1767571200 + int64(g.r.IntN(520))*7*86400
		}
		return int64(g.r.Uint64())
	}

	emit := g.fn("planner.GenerateDay")
	one := func(slots []planner.Slot, t planner.DayTarget, s int64) {
		emit(obj{"slots": slots, "target": t, "seed": s}, planner.GenerateDay(slots, t, s), nil)
	}
	tie := planner.Slot{Name: "a", Variations: []planner.Variation{{ID: 1}, {ID: 2}, {ID: 3}, {ID: 4}}}
	nan := planner.Slot{Name: "n", Variations: []planner.Variation{{ID: 1, Macros: macros.Macros{Kcal: math.NaN()}}, {ID: 2, Macros: macros.Macros{Kcal: math.Inf(1)}}}}
	for _, s := range []int64{0, 1, -1, 89482311, math.MaxInt32, math.MaxInt64, math.MinInt64} {
		one([]planner.Slot{tie, {Name: "empty"}, tie}, planner.DayTarget{Kcal: 2000}, s)
		one([]planner.Slot{tie}, planner.DayTarget{}, s)
		one([]planner.Slot{nan}, planner.DayTarget{Kcal: 2000}, s)
	}
	one(nil, planner.DayTarget{Kcal: 2000}, 1)
	for range g.n {
		one(day(), target(), seed())
	}

	emit = g.fn("planner.Generate")
	week := func(days [][]planner.Slot, t planner.DayTarget, s int64) {
		emit(obj{"daySlots": days, "target": t, "seed": s}, planner.Generate(days, t, s), nil)
	}
	week(nil, planner.DayTarget{Kcal: 2000}, 1)
	week([][]planner.Slot{{tie}, {tie}, {}, {tie}, {tie}, {tie}, {tie}}, planner.DayTarget{Kcal: 2000}, 1767571200)
	for range g.n {
		same := day()
		week([][]planner.Slot{same, same, same, same, same, same, same}, target(), seed())
	}
}

func (g *gen) person(meals []domain.MealWithItems) household.Person {
	p := household.Person{ID: 1, Ratio: pick(g, []float64{1, 0.5, 0.75, 1.25, 2, g.f(0.2, 3)}),
		Quantities: map[int64]float64{}, Skipped: map[int64]bool{}}
	for _, m := range meals {
		if g.r.IntN(6) == 0 {
			p.Skipped[m.ID] = true
		}
		for _, it := range m.Items {
			if g.r.IntN(6) == 0 {
				p.Quantities[it.ID] = g.x(0, 200)
			}
		}
	}
	return p
}

func (g *gen) household() {
	emit := g.fn("household.Ratio")
	ratio := func(p, b float64) { emit(obj{"person": p, "base": b}, household.Ratio(p, b), nil) }
	for _, v := range specials {
		ratio(v, 2000)
		ratio(1800, v)
	}
	for range g.n {
		ratio(g.x(500, 6000), g.x(500, 6000))
	}

	emit = g.fn("household.RoundTo")
	round := func(q, s float64) { emit(obj{"q": q, "step": s}, household.RoundTo(q, s), nil) }
	for _, q := range append([]float64{2.5, 7.5, 12.5, 0.125, 0.375, 0.1, 0.49999999999999994}, specials...) {
		round(q, household.StepGrams)
		round(q, household.StepServings)
		round(1, q)
	}
	for range g.n {
		round(g.x(0, 600), pick(g, []float64{household.StepGrams, household.StepPieces, household.StepServings, g.x(0, 10)}))
	}

	emit = g.fn("household.Person.Quantity")
	qty := func(p household.Person, it domain.MealItemFull) {
		emit(obj{"person": p, "item": it}, obj{"step": household.Step(it), "auto": p.Auto(it), "manual": p.Manual(it),
			"quantity": p.Quantity(it), "factor": p.Factor(it), "macros": p.ItemMacros(it)}, nil)
	}
	for _, r := range []float64{0.1, 0.5, 1, 1.5} {
		for _, u := range []string{"g", "pz", "ml"} {
			for _, q := range []float64{0, 1, 2.5, 100} {
				qty(household.Person{Ratio: r}, domain.MealItemFull{MealItem: domain.MealItem{ID: 1, Quantity: q, QuantityUnit: u}})
			}
		}
	}
	for range g.n {
		it := g.mealItem(1)
		qty(g.person([]domain.MealWithItems{{Meal: domain.Meal{ID: 1}, Items: []domain.MealItemFull{it}}}), it)
	}

	emit = g.fn("household.Person.DayMacros")
	for range g.n {
		meals := g.meals(3)
		p := g.person(meals)
		emit(obj{"person": p, "meals": meals}, p.DayMacros(meals), nil)
	}

	emit = g.fn("household.Person.Needs")
	for range g.n {
		meals := g.meals(3)
		p := g.person(meals)
		into := map[int64]float64{}
		p.Needs(meals, into)
		emit(obj{"person": p, "meals": meals}, into, nil)
	}
}
