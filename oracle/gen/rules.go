package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"html"
	"maps"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/demo"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/macros"
	"github.com/amon2126/nutreek/internal/notify"
	"github.com/amon2126/nutreek/internal/off"
	"github.com/amon2126/nutreek/internal/recipeimport"
	"github.com/amon2126/nutreek/internal/service"
	"github.com/amon2126/nutreek/internal/stores"
	"github.com/amon2126/nutreek/internal/tdee"
)

// rules writes the vectors of the rules that need no database.
func (g *gen) rules() {
	g.shopping()
	g.stats()
	g.reminders()
	g.photos()
	g.offTexts()
	g.offSync()
	g.plugins()
	g.recipePages()
	g.people()
}

// words joins a few of the words.
func (g *gen) words(words []string, max int, sep string) string {
	var out []string
	for range g.r.IntN(max + 1) {
		out = append(out, pick(g, words))
	}
	return strings.Join(out, sep)
}

var productWords = []string{"Pasta", "pasta", "integrale", "Grana", "Padano", "PADANO", "di", "con", "Caffè", "caffe", "bio", "(500 g)", "(", ")", "500", "g", "l'olio", "Olio", "d'oliva", "latte", "Müsli", "ß", "Ñandú"}

// ---- shopping (R-14, R-16, R-17, R-26) ----

func (g *gen) shopping() {
	emit := g.fn("app.similarNames")
	similar := func(a, b string) { emit(obj{"a": a, "b": b}, similarNames(a, b), nil) }
	for _, p := range [][2]string{{"", ""}, {"Pasta", "Pasta integrale"}, {"Pasta", "PASTA (500 g)"}, {"Grana Padano", "Grana Padano DOP"}, {"a b", "a b"}, {"Caffè", "caffe"},
		{"uno due tre quattro", "uno due tre cinque"}, {"uno due tre quattro cinque", "uno due tre quattro sei"}, {"Latte)", "(x) latte"}} {
		similar(p[0], p[1])
	}
	for range g.n {
		similar(g.words(productWords, 5, " "), g.words(productWords, 5, " "))
	}

	emit = g.fn("app.userItemQuantity")
	manual := func(text string) {
		pieces, amount := userItemQuantity(text)
		emit(obj{"text": text}, obj{"pieces": pieces, "amount": amount}, nil)
	}
	for _, s := range []string{"", "3 pz", " 3 pz ", "3  pz", "3pz", "0 pz", "-1 pz", "0.01 pz", "2,02 pz", "2.06 pz", "250 g", "un po' pz", "3 pz abbondanti", "1e202 pz", "inf pz", "NaN pz", "1e400 pz", "3 PZ"} {
		manual(s)
	}
	for range g.n {
		manual(fmt.Sprint(g.f(0, 20)) + pick(g, []string{" pz", " pz", " g", " ml", ""}))
	}

	emit = g.fn("app.shoppingView")
	for range g.n {
		var items []domain.ShoppingListItem
		cats, usage, shares, links := map[int64]domain.IngredientCategory{}, map[int64]int{}, map[int64]map[int64]float64{}, map[int64]db.StoreLink{}
		people := []db.HouseholdPerson{{ID: 7, Name: "Ada"}, {ID: 9, Name: "Bea"}}
		var keys []string
		for _, i := range g.r.Perm(12)[:g.r.IntN(8)] {
			id := int64(i + 1)
			ing := g.ingredient()
			ing.ID, ing.Name = id, g.words(productWords[:5], 3, " ")
			it := domain.ShoppingListItem{ID: int64(20 - i), IngredientID: id, TotalQuantity: g.f(1, 1500), Checked: g.r.IntN(4) == 0, Ignored: g.r.IntN(6) == 0, Ingredient: &ing}
			if ing.UnitWeightG = nil; g.r.IntN(2) == 0 { // a whole number of pieces, or nearly
				ing.UnitWeightG = ptr(g.f(5, 300))
				if g.r.IntN(3) > 0 {
					it.TotalQuantity = *ing.UnitWeightG*float64(1+g.r.IntN(6)) + pick(g, []float64{0, 0, 0.04, -0.04, 0.06, -0.06})
				}
			}
			items = append(items, it)
			keys = append(keys, db.RowKeyIngredient(id))
			usage[id] = g.r.IntN(3)
			if c := g.r.IntN(4); c > 0 {
				cats[id] = []domain.IngredientCategory{{}, {Name: "Dairy", SortOrder: 2}, {Name: "Bread", SortOrder: 1}, {Name: "Meat", SortOrder: 1}}[c]
			}
			if g.r.IntN(2) == 0 {
				first := g.f(0, it.TotalQuantity)
				shares[id] = map[int64]float64{0: first, 9: it.TotalQuantity - first + pick(g, []float64{0, 0.009, 0.02})}
			}
			if g.r.IntN(2) == 0 {
				links[id] = db.StoreLink{SizeQty: pick(g, []float64{0, 1, 6, 250, 1000}), SizeUnit: pick(g, []string{"g", "g", "ml", "pz"}), PriceCents: g.r.IntN(2000), HasPrice: g.r.IntN(5) > 0, Currency: pick(g, []string{"EUR", "EUR", "CHF"})}
			}
		}
		var user []shoppingUserItemView
		for i := range g.r.IntN(5) {
			it := domain.ShoppingUserItem{ID: int64(i + 1), Description: g.words(productWords[:5], 3, " ") + " x", Checked: g.r.IntN(4) == 0, Ignored: g.r.IntN(6) == 0}
			if g.r.IntN(4) > 0 {
				it.Quantity, it.Unit = g.f(1, 50), pick(g, []string{"g", "ml", "pz"})
				it.QuantityText = fmt.Sprintf("%v %s", it.Quantity, it.Unit)
			}
			user = append(user, shoppingUserItemView{Item: it})
			keys = append(keys, db.RowKeyUserItem(it.ID))
		}
		order, dismissed := map[string]int{}, map[string]bool{}
		for i, k := range g.r.Perm(len(keys)) {
			if g.r.IntN(3) > 0 {
				order[keys[k]] = i
			}
			if g.r.IntN(4) == 0 {
				dismissed[db.PairKey(keys[k], pick(g, keys))] = true
			}
		}
		grouping := pick(g, []string{db.ShoppingGroupNone, db.ShoppingGroupCategory, db.ShoppingGroupCustom})
		v := buildShoppingView(items, user, cats, grouping, order)
		v = withPrices(withShares(withSimilar(v, dismissed, usage), people, "Me", shares), links)

		row := func(r shoppingRow) obj {
			out := obj{"key": r.Key, "pieces": r.Pieces, "editQty": r.EditQty, "editUnit": r.EditUnit, "shares": len(r.Shares) > 0}
			if r.Price != nil {
				out["cents"], out["packs"] = r.Price.Cents, r.Price.Packs
			}
			if s := r.Similar; s != nil {
				keep := s.Options[0].Keep
				for _, o := range s.Options {
					if o.Primary {
						keep = o.Keep
					}
				}
				out["similar"] = obj{"a": s.A, "b": s.B, "qa": s.QtyA, "qb": s.QtyB, "unit": s.Unit, "keep": keep, "choice": len(s.Options) > 1}
			}
			return out
		}
		rows := func(rows []shoppingRow) []obj {
			out := []obj{}
			for _, r := range rows {
				out = append(out, row(r))
			}
			return out
		}
		groups := []obj{}
		for _, group := range v.Groups {
			names := []string{}
			for _, r := range group.Rows {
				names = append(names, r.Key)
			}
			groups = append(groups, obj{"name": group.Name, "rows": names})
		}
		emit(obj{"items": items, "userItems": user, "categories": cats, "grouping": grouping, "order": order, "dismissed": dismissed, "usage": usage, "shares": shares, "links": links},
			obj{"rows": rows(v.Rows), "skipped": rows(v.Skipped), "cart": rows(v.Cart), "groups": groups, "done": v.Done, "total": v.Total, "percent": v.Percent,
				"priceTotal": v.Prices.Total, "priceCurrency": v.Prices.Currency, "priced": v.Prices.Priced}, nil)
	}

	emit = g.fn("stores.Estimate")
	price := func(need float64, unit string, weight, size float64, sizeUnit string, cents int) {
		total, packs, ok := stores.Estimate(need, unit, weight, size, sizeUnit, cents)
		emit(obj{"need": need, "unit": unit, "weight": weight, "size": size, "sizeUnit": sizeUnit, "cents": cents}, obj{"total": total, "packs": packs, "ok": ok}, nil)
	}
	for _, need := range []float64{0, -1, 1, 250, 500, 500.0000001, 501, 750.0000000001} {
		price(need, "g", 0, 250, "g", 199)
		price(need, "g", 50, 6, "pz", 199)
	}
	for range g.n {
		price(g.f(0, 3000), pick(g, []string{"g", "ml"}), g.f(0, 200), g.f(0, 1000), pick(g, []string{"g", "ml", "pz"}), g.r.IntN(5000))
	}
}

// ---- statistics and profile (R-05, R-10) ----

func (g *gen) stats() {
	emit := g.fn("app.buildStatsView")
	for range g.n {
		in := statsInput{Lang: "en"}
		report := &service.TDEEReport{}
		for i := range g.r.IntN(6) {
			w := statsWeek{Start: monday.AddDate(0, 0, 7*i), DaysLogged: g.r.IntN(8), WaterML: g.r.IntN(2) * g.r.IntN(20000), Workouts: g.r.IntN(5), Cheats: g.r.IntN(4)}
			if w.DaysLogged > 0 {
				w.Total = macros.Macros{Kcal: g.f(0, 20000), Protein: g.f(0, 1000), Carbs: g.f(0, 2000), Fat: g.f(0, 800)}
			}
			if w.Workouts > 0 {
				w.WorkoutKcal = g.f(0, 2500)
			}
			if w.Planned = g.r.IntN(3) > 0; w.Planned {
				w.Adherence = g.f(0, 100)
			}
			in.Weeks = append(in.Weeks, w)
			if g.r.IntN(2) == 0 {
				report.WeeklyData = append(report.WeeklyData, tdee.WeekData{WeekStart: w.Start, AvgKcal: g.f(0, 3000), StartWeight: g.f(50, 100), EndWeight: g.f(50, 100)})
			}
		}
		in.TDEE = report
		v := buildStatsView(in)
		values := []string{}
		for _, t := range v.Tiles {
			values = append(values, t.Value)
		}
		emit(obj{"weeks": in.Weeks, "report": report.WeeklyData}, obj{"avgDayKcal": v.AvgDayKcal, "tiles": values, "rows": v.Rows, "charts": v.Charts}, nil)
	}

	emit = g.fn("app.weightTrend")
	trend := func(lang string, delta float64, span time.Duration) {
		emit(obj{"lang": lang, "delta": delta, "seconds": int64(span / time.Second)}, weightTrend(lang, delta, span), nil)
	}
	const day = 24 * time.Hour
	for _, lang := range []string{"it", "en"} {
		for _, span := range []time.Duration{0, day, 36*time.Hour - time.Second, 36 * time.Hour, 2 * day, 13 * day, 14 * day, 17 * day, 18 * day, 70 * day} {
			trend(lang, -1.55, span)
		}
		for _, delta := range []float64{0, 0.049, -0.049, 0.05, 1} {
			trend(lang, delta, 7*day)
		}
	}
	for range g.n {
		trend(pick(g, []string{"it", "en"}), g.f(-10, 10), time.Duration(g.r.IntN(100*86400))*time.Second)
	}

	emit = g.fn("app.formatOptFloat")
	for _, v := range []float64{0, 80, 80.5, 80.25, 80.35, 0.05, 2000, 1e15} {
		emit(obj{"v": v}, formatOptFloat(v), nil)
	}
	for range g.n {
		v := g.f(0, 500)
		emit(obj{"v": v}, formatOptFloat(v), nil)
	}
}

// ---- reminders (R-23) ----

func (g *gen) reminders() {
	clock := func() string { return fmt.Sprintf("%02d:%02d", g.r.IntN(24), g.r.IntN(12)*5) }

	emit := g.fn("notify.InQuiet")
	quiet := func(at, from, to string) {
		local, _ := time.Parse("15:04", at)
		emit(obj{"at": at, "from": from, "to": to}, notify.InQuiet(local, from, to), nil)
	}
	for _, at := range []string{"00:00", "06:59", "07:00", "12:00", "21:59", "22:00", "23:59"} {
		quiet(at, "22:00", "07:00")
		quiet(at, "07:00", "22:00")
		quiet(at, "07:00", "07:00")
	}
	for range g.n {
		quiet(clock(), clock(), clock())
	}

	emit = g.fn("db.validReminder")
	times := []string{"08:00", "08:00", "08:00", "20:00", "00:00", "23:59", "24:00", "8:00", "08:60", "", "08:00 "}
	for range g.n * 3 {
		r := db.Reminder{Kind: pick(g, []string{db.KindWater, db.KindGym, db.KindMeals, db.KindCustom}), Title: pick(g, []string{"", " ", "Pill", strings.Repeat("è", 200), strings.Repeat("è", 201)}),
			Start: pick(g, times), End: pick(g, []string{"20:00", "20:00", "08:00", "07:59", "", "x"}), EveryMin: pick(g, []int{29, 30, 120, 720, 721}),
			Days: pick(g, []int{-1, 0, 1, 127, 127, 128}), LeadMin: pick(g, []int{-1, 0, 30, 240, 241})}
		emit(obj{"reminder": r}, validReminder(r), nil)
	}

	emit = g.fn("notify.Due")
	due := func(r db.Reminder, in notify.Input) {
		zone := in.Now.Location().String()
		emit(obj{"reminder": r, "now": in.Now.Unix(), "zone": zone, "window": int64(in.Window / time.Second), "lang": in.Lang, "meals": in.Meals, "muted": in.Muted, "water": in.Water}, notify.Due(r, in), nil)
	}
	zones := []*time.Location{time.UTC}
	for _, name := range []string{"Europe/Rome", "America/New_York", "Asia/Kolkata", "Pacific/Auckland"} {
		if zone, err := time.LoadLocation(name); err == nil {
			zones = append(zones, zone)
		} else {
			panic(err)
		}
	}
	rome := zones[1]
	reminder := func(kind, start string) db.Reminder {
		return db.Reminder{ID: 5, Kind: kind, Title: "Pill", Enabled: true, Start: start, End: "20:00", EveryMin: 90, Days: 127}
	}
	// The nights the clocks change: 02:00-03:00 does not exist, or comes twice.
	for _, day := range []time.Time{time.Date(2026, 3, 29, 0, 0, 0, 0, time.UTC), time.Date(2026, 10, 25, 0, 0, 0, 0, time.UTC)} {
		for minutes := -90; minutes < 300; minutes += 30 {
			in := notify.Input{Now: day.Add(time.Duration(minutes) * time.Minute).In(rome), Window: 2 * time.Minute, Lang: "it", Meals: []db.MealSlot{{ID: 1, Name: "Snack", Start: "02:30"}}}
			for _, kind := range []string{db.KindWater, db.KindGym, db.KindMeals, db.KindCustom} {
				r := reminder(kind, "02:30")
				due(r, in)
			}
			water := reminder(db.KindWater, "00:00")
			water.End, water.EveryMin = "05:00", 30
			due(water, in)
		}
	}
	for range g.n * 3 {
		r := reminder(pick(g, []string{db.KindWater, db.KindGym, db.KindMeals, db.KindCustom}), clock())
		r.Enabled, r.EveryMin, r.Days, r.LeadMin, r.SkipDone = g.r.IntN(8) > 0, pick(g, []int{30, 90, 120}), pick(g, []int{127, 127, g.r.IntN(128)}), pick(g, []int{0, 5, 30, 240}), g.r.IntN(2) == 0
		date := time.Date(2026, time.Month(1+g.r.IntN(12)), 1+g.r.IntN(28), 0, 0, 0, 0, pick(g, zones))
		var h, m int
		_, _ = fmt.Sscanf(r.Start, "%d:%d", &h, &m)
		if r.Kind == db.KindWater {
			m += r.EveryMin * g.r.IntN(5)
		} else if r.Kind != db.KindCustom {
			m -= r.LeadMin
		}
		in := notify.Input{Window: 2 * time.Minute, Lang: pick(g, []string{"it", "en"}), Muted: map[string]bool{"cena": true}}
		in.Now = time.Date(date.Year(), date.Month(), date.Day(), h, m, 0, 0, date.Location()).Add(time.Duration(g.r.IntN(180)-30) * time.Second)
		for i := range g.r.IntN(4) {
			start := r.Start
			if i > 0 {
				start = clock()
			}
			in.Meals = append(in.Meals, db.MealSlot{ID: int64(i), Name: pick(g, []string{"Pranzo", "CENA", "Spuntino"}), Start: start, Note: pick(g, []string{"", "", "1 pill"})})
		}
		if g.r.IntN(3) > 0 {
			in.Water = &notify.WaterState{Total: g.r.IntN(2500), Target: 2000}
			if g.r.IntN(2) == 0 {
				in.Water.Last = in.Now.Add(-time.Duration(g.r.IntN(7200)) * time.Second)
			}
		}
		due(r, in)
	}
}

// ---- photos (R-34) ----

func (g *gen) photos() {
	side := func() int {
		return pick(g, []int{1, 2, 159, 160, 1199, 1200, 1201, 4000, 16000000, 1 + g.r.IntN(5000)})
	}
	emit := g.fn("photo.fit")
	for range g.n * 2 {
		w, h, limit := side(), side(), pick(g, []int{1200, 1200, 160, 1})
		fw, fh := fit(w, h, limit)
		emit(obj{"w": w, "h": h, "limit": limit}, []int{fw, fh}, nil)
	}
	emit = g.fn("photo.span")
	for range g.n * 2 {
		n, m := pick(g, []int{1, 160, 1200, 1 + g.r.IntN(1200)}), side()
		i := g.r.IntN(n)
		lo, hi := span(i, n, m)
		emit(obj{"i": i, "n": n, "m": m}, []int{lo, hi}, nil)
	}
}

// ---- texts of OpenFoodFacts (R-28, R-29, R-31, R-32) ----

func (g *gen) offTexts() {
	names := []string{"", " ", "YOGURT GRECO 0%", "YOGURT GRECo", "ÈÈÈÈ", "ABC", "ABCD", "ab  cd\t\n e", "latte, ;:-.", "ßtraße", "ǆ", "éclair", "...", "-- x --", "ΣΑΣΣ", "ᾀᾗᾧᾳῃῳᾈ", "ὒΐŉǰ", "İSTANBUL", "中文中文中文", "\u00a0Latte\u2003intero\u00a0",
		strings.Repeat("a", 200), strings.Repeat("è", 201), strings.Repeat("a", 199) + ". b", "1234 5678", "A1B2C3D4", "ªªªª", "ⅣⅣⅣⅣ"}
	parts := []string{"LATTE", "Latte", "latte", "intero", "della", "D'ITALIA", "0%", ",", "-", ".", "\t", "Grana/Padano", "(DOP)", "bio", "È", "perché", "\"x\"", "a*", "OR", "１２", "½"}

	emit := g.fn("db.NormalizeOFFName")
	name := func(s string) { emit(obj{"name": s}, db.NormalizeOFFName(s), nil) }
	for _, s := range names {
		name(s)
	}
	for range g.n {
		name(g.words(parts, 6, pick(g, []string{" ", "", "  "})))
	}

	emit = g.fn("db.NormalizeOFFBrand")
	for _, s := range []string{"", " ", ",", " ,Acme", "Acme", " Acme  Food , Other", "\u00a0Acme\u00a0"} {
		emit(obj{"brand": s}, db.NormalizeOFFBrand(&s), nil)
	}

	emit = g.fn("off.significantWords")
	words := func(s string) { emit(obj{"text": s}, append([]string{}, significantWords(s)...), nil) }
	for _, s := range append(names, "è è però", "abc\u00a0", "\u00a0ab\u00a0 x", "la le lo") {
		words(s)
	}
	for range g.n {
		words(g.words(parts, 6, " "))
	}

	emit = g.fn("off.buildFTSMatch")
	match := func(s string) { emit(obj{"text": s}, buildFTSMatch(s), nil) }
	for _, s := range append(names, "all'avena", `"grana" NOT padano*`, "col:x", "a\x00b", "e\u0301", "٣ x²") {
		match(s)
	}
	for range g.n {
		match(g.words(parts, 6, " "))
	}

	emit = g.fn("off.ThumbURL")
	thumb := func(s string) { emit(obj{"url": s}, off.ThumbURL(s), nil) }
	const host = "https://images.openfoodfacts.org"
	for _, s := range []string{"", host, host + "/images/x.jpg", "HTTPS://images.openfoodfacts.org/images/x.jpg", " https://static.openfoodfacts.org/images/x.jpg ", "http://images.openfoodfacts.org/images/x.jpg",
		host + ":443/images/x.jpg", host + ":/images/x.jpg", "https://u@images.openfoodfacts.org/images/x.jpg", "https://IMAGES.openfoodfacts.org/images/x.jpg", "https://evil.test/images/x.jpg",
		host + "/images/../x", host + "/other/x.jpg", host + "/%69mages/x.jpg", host + "/images/a b.jpg", host + "/images/è.jpg", host + "/images/%C3%A8.jpg", host + "/images/%zz.jpg", host + "/images/x.jpg?", host + "/images/x.jpg?a=b c&d=<>",
		host + "/images/x.jpg#f", host + "/images/x.jpg#a b%20", host + "/images/x.jpg#", host + "/images/x.jpg??", host + "/images/[x]\"<>^`{|}\\.jpg", host + "/images/!'()*;.jpg", host + "/images/a%2Fb c", "//images.openfoodfacts.org/images/x", host + "/images/\x01"} {
		thumb(s)
	}
	for range g.n {
		thumb("https://" + pick(g, []string{"images", "static", "other"}) + ".openfoodfacts.org" + g.words([]string{"/images/", "/images/", "/", "a", "%20", "%", " ", "?", "#", "è", "[", "(", "!", "\"", "+"}, 8, ""))
	}

	emit = g.fn("off.FrontImageURL")
	for _, code := range []string{"", " 4006381333931 ", "96385074", "1", "40063813339310000", "4006a", "-1", "１２３"} {
		emit(obj{"barcode": code, "lang": "it", "rev": "4"}, off.FrontImageURL(code, "it", "4"), nil)
	}

	emit = g.fn("html.UnescapeString")
	unescape := func(s string) { emit(obj{"text": s}, html.UnescapeString(s), nil) }
	for _, s := range []string{"", "&", "&&", "&;", "&#", "&#;", "&#x", "&#x;", "&#5", "&#55", "&#5;", "&#0;", "&#128;", "&#x9f;", "&#xD800;", "&#x110000;", "&#99999999999;", "&#xe0", "&#XE0;", "&amp", "&amp;", "&ampx", "&amp=", "&quot;a&quot;", "&notit;", "&notin;", "&nosuch;", "&nosuch",
		"&Egrave;", "&egrave", "&NotEqualTilde;", "&acE;", "&nGt;", "&nLt;", "&lt;p&gt;", "&amp;lt;", "è&agrave;è"} {
		unescape(s)
	}
	for range g.n {
		unescape(g.words([]string{"&", "#", "x", "amp", "lt", "quot", ";", "39", "224", "e0", "not", "it", "a", " ", "copy", "é"}, 8, ""))
	}
}

// ---- the local copy of OpenFoodFacts (R-30) ----

func (g *gen) offSync() {
	emit := g.fn("off.pendingDeltas")
	pending := func(lines []string, highWater int64) {
		s := off.NewSyncer(nil, "", "http://off.invalid", nil)
		s.HTTP = &http.Client{Transport: canned{200, strings.Join(lines, "\n")}}
		index, err := fetchIndex(s, context.Background())
		if err != nil {
			panic(err)
		}
		names := func(ds []delta) []string {
			out := []string{}
			for _, d := range ds {
				out = append(out, d.name)
			}
			return out
		}
		deltas, ok := pendingDeltas(index, highWater)
		emit(obj{"index": strings.Join(lines, "\n"), "highWater": highWater}, obj{"index": names(index), "pending": names(deltas), "ok": ok, "oldest": oldestFrom(index)}, nil)
	}
	file := func(from, to int) string { return fmt.Sprintf("openfoodfacts_products_%d_%d.json.gz", from, to) }
	pending(nil, 5)
	pending([]string{file(1, 5), " " + file(5, 9) + "\r", file(9, 9), file(9, 8), "x" + file(9, 12), file(9, 12) + "x", "openfoodfacts_products_9_99999999999999999999.json.gz", "openfoodfacts_products_+9_12.json.gz", ""}, 3)
	pending([]string{file(5, 9)}, 9)
	pending([]string{file(5, 9)}, 4)
	for range g.n {
		var lines []string
		at := g.r.IntN(5)
		for range g.r.IntN(8) {
			to := at + 1 + g.r.IntN(5)
			lines = append([]string{file(at, to)}, lines...)
			at = to
			switch g.r.IntN(12) {
			case 0:
				at++ // a hole
			case 1:
				at-- // an overlap
			}
		}
		pending(lines, int64(g.r.IntN(at+3)))
	}

	emit = g.fn("off.bootstrapReason")
	now := time.Now()
	for _, force := range []bool{false, true} {
		for _, version := range []int{1, off.ParserVersion, 3} {
			for _, highWater := range []bool{false, true} {
				for _, hours := range []int{-1, 0, 30*24 - 1, 30*24 + 1} {
					st := off.State{ParserVersion: version}
					if highWater {
						st.HighWater = &now
					}
					if hours >= 0 {
						st.LastBootstrapAt = ptr(now.Add(-time.Duration(hours) * time.Hour))
					}
					emit(obj{"forced": force, "version": version, "highWater": highWater, "hours": hours}, bootstrapReason(&st, force), nil)
				}
			}
		}
	}
}

// ---- store plugins (R-25) ----

func (g *gen) plugins() {
	emit := g.fn("stores.CleanURL")
	clean := func(s string) {
		for _, private := range []bool{false, true} {
			u, err := stores.CleanURL(s, private)
			emit(obj{"url": s, "private": private}, obj{"url": u, "ok": err == nil}, nil)
		}
	}
	for _, s := range []string{"", "https://shop.test", " https://shop.test/// ", "HTTPS://shop.test/a", "http://shop.test", "ftp://shop.test", "https://", "https:///x", "https:shop.test", "shop.test", "https://u@shop.test", "https://@shop.test", "https://shop.test?",
		"https://shop.test?a", "https://shop.test/#", "https://shop.test/#a", "https://shop.test/??", "https://shop.test:8080/a", "https://shop.test:/a", "https://shop.test:x/a", "https://[::1]/a", "https://[::1]:80/", "https://[::1", "https://[fe80::1%25eth0]/", "https://[fe80::1%25]/", "https://[1.2.3.4]/",
		"https://sh op.test", "https://shop.test/a b", "https://shop.test/%zz", "https://shop.test/%2f/", "https://sh%6fp.test", "https://sh%25p.test", "https://sh%2541p.test/", "https://sh%C3%A8p.test", "https://shèp.test", "https://a:b:c/", "https://shop.test\x7f", "https://shop.test/\n", "://x", "1https://x", "https://x/#%zz", "https://a\\b/",
		"https://shop.test/" + strings.Repeat("a", 282), "https://shop.test/" + strings.Repeat("a", 283)} {
		clean(s)
	}
	for range g.n {
		clean(pick(g, []string{"https://", "http://", "https:", "//"}) + g.words([]string{"shop", ".", "test", ":", "80", "/", "?", "#", "@", "%", "%20", "[", "]", " ", "è", "\"", "<", "|"}, 7, ""))
	}
	for range g.n { // a host in brackets, with the name of a network card
		clean("https://[" + pick(g, []string{"::1", "fe80::1", "::ffff:1.2.3.4", "1::2::3"}) + pick(g, []string{"", "%25", "%25", "%25", "%"}) +
			g.words([]string{"eth0", "%25", "%20", "%01", "%2f", "%41", "%C3", "è", ":", "[", "]", "/", "@", " ", "\"", "<", "{", "%", "-", "."}, 4, "") + pick(g, []string{"]", "]", "]:80", "]x", ""}) + "/")
	}

	var body string
	client := stores.NewClient(true)
	call := func() (context.Context, string, string) {
		client.HTTP = &http.Client{Transport: canned{200, body}}
		return context.Background(), "http://plugin.invalid", "token"
	}
	class := func(err error) any {
		switch {
		case err == nil:
			return nil
		case errors.Is(err, stores.ErrBadProduct):
			return "bad_product"
		}
		return "malformed"
	}
	value := func(hi float64) any {
		return pick(g, []any{g.f(0, hi), g.f(0, hi), g.f(0, hi), g.f(0, hi), g.f(0, hi), hi, 0, nil, -1, hi * 1.01})
	}
	product := func() obj {
		p := obj{"id": pick(g, []any{"p1", "p1", "p1", " p1 ", "", strings.Repeat("a", 201)}), "name": pick(g, []any{"Pasta", " Pasta ", "Pasta", strings.Repeat("è", 201), "", nil}), "brand": pick(g, []any{"Acme", nil, strings.Repeat("b", 120)}),
			"size":  pick(g, []any{obj{"quantity": g.f(1, 1000), "unit": pick(g, []string{"g", "ml", "pz", "kg", ""})}, obj{"quantity": 0.001, "unit": "g"}, obj{"quantity": 1e6 + 1, "unit": "g"}, nil}),
			"price": value(100000), "currency": pick(g, []any{"eur", "CHF", "", nil, "euro", "ßab"}), "available": pick(g, []any{true, false, nil}), "unit_weight_g": pick(g, []any{nil, 0.1, 0.09, 5000, 5001, g.f(1, 300)})}
		if g.r.IntN(6) > 0 {
			p["nutrition"] = obj{"kcal": value(1000), "protein": g.f(0, 100), "carbs": g.f(0, 100), "fat": g.f(0, 100), "fiber": value(100), "sugars": value(100), "saturated_fat": value(100), "sodium": value(100)}
		}
		for _, k := range slices.Sorted(maps.Keys(p)) { // a field left out
			if g.r.IntN(20) == 0 {
				p[k] = nil
			}
		}
		return p
	}
	text := func(v any) string {
		out, _ := json.Marshal(v)
		return string(out)
	}
	odd := []string{"", "null", "[]", "{}", "1", `{"id":1}`, `{"ID":"p1","NAME":"x"}`, `{"id":"p1","name":"x","price":"1"}`, `{"id":"p1","name":"x","price":1e400}`, `{"id":"p1","name":"x","size":[]}`, `{"id":"p1","name":"x","nutrition":{"kcal":"1"}}`, `{"id":"p1","name":"\ud800x"}`, `{"id":"p1","name":"x"} x`,
		`{"id":"p1","name":"x","price":0.285,"unit_weight_g":0.1,"nutrition":{"kcal":0,"protein":0,"carbs":0,"fat":0}}`, `{"id":"p1","name":"x","price":1.005}`}

	emit = g.fn("stores.Client.Product")
	one := func() {
		ctx, base, token := call()
		p, err := client.Product(ctx, base, token, "p1")
		emit(obj{"body": body, "id": "p1"}, obj{"product": p, "class": class(err)}, nil)
	}
	for _, body = range odd {
		one()
	}
	for range g.n {
		body = text(product())
		one()
	}

	emit = g.fn("stores.Client.Search")
	search := func() {
		ctx, base, token := call()
		ps, err := client.Search(ctx, base, token, "x")
		ids := []string{}
		for _, p := range ps {
			ids = append(ids, p.ID+"|"+p.Name)
		}
		emit(obj{"body": body}, obj{"products": ids, "class": class(err)}, nil)
	}
	for _, body = range []string{"{}", "null", "[]", `{"products":null}`, `{"products":{}}`, `{"products":[null]}`, `{"products":[{"id":1}]}`} {
		search()
	}
	for range g.n {
		products := []obj{}
		for range g.r.IntN(3) * g.r.IntN(15) {
			products = append(products, product())
		}
		body = text(obj{"products": products})
		search()
	}

	emit = g.fn("stores.Client.Availability")
	for range g.n {
		products := []obj{}
		for i := range g.r.IntN(5) {
			products = append(products, obj{"id": fmt.Sprint(i % 3), "price": value(100000), "available": pick(g, []any{true, false, nil})})
		}
		body = text(obj{"products": products})
		ctx, base, token := call()
		out, err := client.Availability(ctx, base, token, []string{"0"})
		emit(obj{"body": body}, obj{"products": out, "class": class(err)}, nil)
	}
}

// ---- recipes of web pages (R-33) ----

func (g *gen) recipePages() {
	emit := g.fn("recipeimport.Parse")
	parse := func(page string) {
		r, err := recipeimport.Parse([]byte(page))
		emit(obj{"page": page}, obj{"recipe": r, "found": err == nil}, nil)
	}
	script := func(json string) string { return `<script type="application/ld+json">` + json + `</script>` }
	const cake = `{"@type":"Recipe","name":" Cake ","recipeYield":"4 servings","recipeIngredient":["200 g flour"," ",3,"2 eggs"]}`
	for _, page := range []string{"", "<html></html>", script(""), script("null"), script(cake), script("[" + cake + "]"), script(`{"@graph":[{"@type":"WebPage"},` + cake + `]}`), script(`{"@graph":` + cake + `}`), script("x") + script(cake),
		script(html.EscapeString(cake)), "<SCRIPT id='a' TYPE = 'application/LD+json' x>" + cake + "</SCRIPT>", `<script type=application/ld+json>` + cake + `</script>`, "<\u017fcript type=\"application/ld+json\">" + cake + "</script>",
		script(`{"@type":["Thing","recipe"],"name":["","B"],"description":5,"ingredients":"salt"}`), script(`{"@type":"Recipe","@TYPE":"x"}`), script(`{"@type":"Recipes"}`), script(`{"@type":"Recipe","mainEntity":1}`),
		script(`{"@type":"x","mainEntity":` + cake + `}`), script(`{"@type":"Recipe","name":"a","name":"b"}`), script(`{"@type":"Recipe","name":"a\u00a0b &amp; \ud83c\udf55 \ud800"}`), script("{\"@type\":\"Recipe\",\"name\":\"a\nb\"}"), script(cake + ","),
		script(strings.Repeat("[", 100) + cake + strings.Repeat("]", 100))} {
		parse(page)
	}
	for _, yield := range []string{"4", "4.9", "-3", "1e30", "0", `"4"`, `"per 6 persone"`, `"-6"`, `"4-6"`, `"no"`, `"99999999999999999999"`, `["x","0","5"]`, `[["7"]]`, "true", "null", "{}", `"٤"`} {
		parse(script(`{"@type":"Recipe","recipeYield":` + yield + `}`))
	}
	for range g.n {
		page := g.words([]string{"<script type=\"application/ld+json\">", "<script type='application/ld+json'>", "</script>", cake, cake, "[", "]", `{"@graph":`, "}", ",", "&quot;", "<p>", "\n"}, 9, "")
		parse(page)
	}
}

// ---- people and nights (R-19, R-37) ----

func (g *gen) people() {
	emit := g.fn("db.validPerson")
	for _, name := range []string{"", " ", "Ada", " Ada ", strings.Repeat("è", 60), " " + strings.Repeat("è", 60) + " ", strings.Repeat("a", 61)} {
		for _, kcal := range []float64{499.99, 500, 2000, 6000, 6000.01} {
			trimmed, ok := validPerson(name, kcal)
			emit(obj{"name": name, "kcal": kcal}, obj{"name": trimmed, "ok": ok}, nil)
		}
	}

	emit = g.fn("demo.NextNightly")
	night := func(at time.Time) { emit(obj{"now": at}, demo.NextNightly(at), nil) }
	three := time.Date(2026, 12, 31, demo.PurgeHourUTC, 0, 0, 0, time.UTC)
	for _, by := range []time.Duration{-time.Nanosecond, 0, time.Nanosecond, -4 * time.Hour, 20 * time.Hour} {
		night(three.Add(by))
	}
	for range g.n {
		night(three.Add(time.Duration(g.r.IntN(400*86400)) * time.Second).In(time.FixedZone("", 3600*(g.r.IntN(25)-12))))
	}
}
