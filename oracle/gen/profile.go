package main

import (
	"math"
	"time"

	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/macros"
	"github.com/amon2126/nutreek/internal/profile"
)

var (
	sexes  = []string{"M", "F", "M", "F", "", "x"}
	levels = []string{"sedentary", "light", "moderate", "active", "athlete", "", "Active"}
)

func (g *gen) profile() {
	around := func(v float64) []float64 { return []float64{math.Nextafter(v, 0), v, math.Nextafter(v, 1e9)} }

	emit := g.fn("domain.WorkoutKcal")
	workout := func(perHour float64, minutes int, kg float64) {
		emit(obj{"kcalPerHour": perHour, "minutes": minutes, "weightKg": kg}, domain.WorkoutKcal(perHour, minutes, kg), nil)
	}
	for _, m := range []int{-1, 0, 1, 3, 30, 45, 1440, math.MaxInt32} {
		workout(490, m, 70)
		workout(490, m, 0)
	}
	for _, v := range specials {
		workout(v, 30, 80)
		workout(300, 30, v)
	}
	workout(3, 1, 0) // x.x5 boundaries
	workout(9, 1, 0)
	for range g.n {
		workout(g.x(50, 1200), g.r.IntN(300), g.x(30, 180))
	}

	emit = g.fn("profile.BMI")
	bmi := func(kg, cm float64) { emit(obj{"weightKg": kg, "heightCm": cm}, profile.BMI(kg, cm), nil) }
	for _, v := range specials {
		bmi(70, v)
		bmi(v, 175)
	}
	for range g.n {
		bmi(g.x(30, 200), g.x(100, 220))
	}

	emit = g.fn("profile.BMICategory")
	cat := func(v float64) { emit(obj{"bmi": v}, profile.BMICategory(v), nil) }
	for _, b := range []float64{18.5, 25, 30} {
		for _, v := range around(b) {
			cat(v)
		}
	}
	for _, v := range specials {
		cat(v)
	}
	for range g.n {
		cat(g.x(10, 50))
	}

	emit = g.fn("profile.BMR")
	bmr := func(kg, cm float64, age int, sex string) {
		emit(obj{"weightKg": kg, "heightCm": cm, "age": age, "sex": sex}, profile.BMR(kg, cm, age, sex), nil)
	}
	for _, s := range sexes {
		bmr(70, 175, 30, s)
		bmr(0, 0, 0, s)
	}
	for range g.n {
		bmr(g.x(30, 200), g.x(100, 220), g.r.IntN(140)-5, pick(g, sexes))
	}

	emit = g.fn("profile.ActivityFactor")
	for _, l := range levels {
		emit(obj{"code": l}, profile.ActivityFactor(l), nil)
	}

	emit = g.fn("profile.TDEE")
	tdee := func(b, f float64) { emit(obj{"bmr": b, "factor": f}, profile.TDEE(b, f), nil) }
	for _, v := range specials {
		tdee(v, 1.4)
	}
	for range g.n {
		tdee(g.x(800, 3000), profile.ActivityFactor(pick(g, levels)))
	}

	emit = g.fn("profile.ProteinWeight")
	pw := func(kg, cm float64, sex string) {
		emit(obj{"weightKg": kg, "heightCm": cm, "sex": sex}, profile.ProteinWeight(kg, cm, sex), nil)
	}
	for _, s := range sexes {
		for _, cm := range []float64{-1, 0, 150, 152.4, 180} {
			pw(120, cm, s)
		}
	}
	for _, kg := range around(30 * 1.8 * 1.8) {
		pw(kg, 180, "M")
		pw(kg, 180, "F")
	}
	for range g.n {
		pw(g.x(40, 220), g.x(120, 210), pick(g, sexes))
	}

	// CanComputeIndices reads the clock for the age: only birth years whose answer cannot
	// change for decades are used.
	emit = g.fn("profile.CanComputeIndices")
	can := func(kg, cm *float64, year *int, sex *string) {
		emit(obj{"weightKg": kg, "heightCm": cm, "birthYear": year, "sex": sex}, profile.CanComputeIndices(kg, cm, year, sex), nil)
	}
	years := []*int{nil, ptr(-1), ptr(0), ptr(1), ptr(1800), ptr(1890), ptr(1920), ptr(1960), ptr(2000), ptr(2015), ptr(2100)}
	sexPtrs := []*string{nil, ptr("M"), ptr("F"), ptr(""), ptr("x")}
	nums := []*float64{nil, ptr(-1.0), ptr(0.0), ptr(70.0), ptr(175.0), ptr(math.NaN()), ptr(math.Inf(1))}
	for _, y := range years {
		can(ptr(70.0), ptr(175.0), y, ptr("M"))
	}
	for _, s := range sexPtrs {
		can(ptr(70.0), ptr(175.0), ptr(1960), s)
	}
	for _, v := range nums {
		can(v, ptr(175.0), ptr(1960), ptr("F"))
		can(ptr(70.0), v, ptr(1960), ptr("F"))
	}
	for range g.n {
		can(pick(g, nums), pick(g, nums), pick(g, years), pick(g, sexPtrs))
	}

	emit = g.fn("profile.BuildMacroProgress")
	progress := func(a macros.Macros, k, p, c, f *float64) {
		emit(obj{"actual": a, "kcal": k, "protein": p, "carbs": c, "fat": f}, profile.BuildMacroProgress(a, k, p, c, f), nil)
	}
	progress(macros.Macros{Kcal: 100}, nil, nil, nil, nil)
	progress(macros.Macros{Kcal: 100}, ptr(0.0), nil, nil, nil)
	progress(macros.Macros{Kcal: 2000, Protein: 101}, ptr(2000.0), ptr(100.0), ptr(-1.0), nil)
	for range g.n {
		target := func() *float64 {
			if g.r.IntN(3) == 0 {
				return nil
			}
			return ptr(g.x(0, 3000))
		}
		progress(g.total(), target(), target(), target(), target())
	}

	emit = g.fn("domain.Subscription.IsActive")
	now := time.Date(2026, 3, 4, 12, 0, 0, 0, time.UTC)
	cet := time.FixedZone("", 3600)
	active := func(s *domain.Subscription, at time.Time) {
		var in any
		if s != nil {
			in = obj{"Status": s.Status, "ExpiresAt": s.ExpiresAt}
		}
		emit(obj{"subscription": in, "now": at}, s.IsActive(at), nil)
	}
	active(nil, now)
	for _, status := range []string{"active", "revoked", "expired", "", "Active"} {
		active(&domain.Subscription{Status: status}, now)
		for _, d := range []time.Duration{-time.Hour, -1, 0, 1, time.Hour} {
			active(&domain.Subscription{Status: status, ExpiresAt: ptr(now.Add(d))}, now)
		}
	}
	active(&domain.Subscription{Status: "active", ExpiresAt: ptr(now.In(cet))}, now)
	for range g.n {
		s := &domain.Subscription{Status: pick(g, []string{"active", "active", "revoked"})}
		if g.r.IntN(3) > 0 {
			s.ExpiresAt = ptr(now.Add(time.Duration(g.r.IntN(200)-100) * time.Minute))
		}
		active(s, now.Add(time.Duration(g.r.IntN(200)-100)*time.Minute))
	}
}
