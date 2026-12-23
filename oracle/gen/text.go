package main

import (
	"database/sql"
	"fmt"
	"html"
	"math"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing/fstest"
	"time"

	_ "modernc.org/sqlite"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/i18n"
	"github.com/amon2126/nutreek/internal/web"
)

const isoDay = "2006-01-02"

var langs = []string{"it", "en"}

// formats are the display formats of specs/formats.md. Most are private to internal/web: a
// template of ours calls them, and the HTML escaping of the page is undone.
func (g *gen) formats() error {
	page := ""
	for name, call := range map[string]string{
		"num": "num .v", "dec": "dec .v .digits", "delta": "delta .v .digits", "deltaTone": "deltaTone .v .goodUp .digits",
		"money": "money .cents .currency", "liters": "liters .ml", "ringDash": "ringDash .pct", "dayLabel": "dayLabel .day",
		"weeksRange": "weeksRange .start .weeks",
	} {
		page += fmt.Sprintf(`{{define %q}}{{%s}}{{end}}`, name, call)
	}
	r, err := web.NewRenderer(fstest.MapFS{
		"templates/layouts/base.html": {Data: []byte(`{{define "layout"}}{{end}}`)},
		"templates/pages/page.html":   {Data: []byte(page)},
	})
	if err != nil {
		return err
	}
	show := func(lang, name string, data obj) string {
		w, req := httptest.NewRecorder(), httptest.NewRequest(http.MethodGet, "/", nil)
		if err := r.RenderPartial(w, req.WithContext(i18n.WithLang(req.Context(), lang)), 200, "page", name, data); err != nil {
			panic(err)
		}
		return html.UnescapeString(w.Body.String())
	}

	// Below 2^63: beyond, the conversion to an integer depends on the processor.
	numbers := []float64{0, math.Copysign(0, -1), 0.125, 0.25, 0.375, 0.05, 0.049999, 0.5, 1.005, 1.5, 2.5, 3.5, -2.5, -0.04, -0.5, 999.5, 1000,
		1234.5, 1234567.891, -1234.5, 5e-324, 1e-9, 9.95, 99.995, 1e15, 123456789012345678}
	number := func(emit func(v float64)) {
		for _, v := range numbers {
			emit(v)
		}
		for range g.n {
			emit(g.f(-3000, 3000))
			emit(math.Ldexp(float64(g.r.IntN(4001)-2000), -g.r.IntN(5))) // exact ties
		}
	}
	emit := g.fn("web.num")
	number(func(v float64) {
		for _, lang := range langs {
			emit(obj{"lang": lang, "v": v}, show(lang, "num", obj{"v": v}), nil)
		}
	})
	for _, name := range []string{"dec", "delta"} {
		emit := g.fn("web." + name)
		number(func(v float64) {
			for digits := range 3 {
				lang := pick(g, langs)
				emit(obj{"lang": lang, "v": v, "digits": digits}, show(lang, name, obj{"v": v, "digits": digits}), nil)
			}
		})
	}
	emitTone := g.fn("web.deltaTone")
	number(func(v float64) {
		in := obj{"v": v, "goodUp": g.r.IntN(2) == 0, "digits": g.r.IntN(2)}
		emitTone(in, show("it", "deltaTone", in), nil)
	})

	emit = g.fn("web.money")
	money := func(cents int, currency string) {
		for _, lang := range langs {
			in := obj{"lang": lang, "cents": cents, "currency": currency}
			emit(in, show(lang, "money", in), nil)
		}
	}
	for _, cents := range []int{0, 1, 109, -5, -109, 100000, 123456789} {
		for _, currency := range []string{"EUR", "USD", "GBP", "CHF", ""} {
			money(cents, currency)
		}
	}
	for range g.n {
		money(g.r.IntN(2_000_000)-1_000_000, pick(g, []string{"EUR", "USD", "GBP", "CHF"}))
	}

	emit = g.fn("web.liters")
	liters := func(ml int) {
		lang := pick(g, langs)
		emit(obj{"lang": lang, "ml": ml}, show(lang, "liters", obj{"ml": ml}), nil)
	}
	for _, ml := range []int{0, 1, 5, 15, 250, 1000, 1125, 2005, 1234567, -250} {
		liters(ml)
	}
	for range g.n {
		liters(g.r.IntN(6000))
	}

	emit = g.fn("web.ringDash")
	ring := func(pct float64) { emit(obj{"pct": pct}, show("it", "ringDash", obj{"pct": pct}), nil) }
	for _, pct := range []float64{-1, 0, 0.01, 50, 99.99, 100, 250, math.Inf(1)} {
		ring(pct)
	}
	for range g.n {
		ring(g.f(0, 130))
	}

	emit = g.fn("strconv.FormatFloat")
	number(func(v float64) {
		out := obj{}
		for _, digits := range []int{-1, 0, 1, 3} {
			out[strconv.Itoa(digits)] = strconv.FormatFloat(v, 'f', digits, 64)
		}
		emit(obj{"v": v}, out, nil)
	})

	emit = g.fn("web.dayName")
	for _, lang := range langs {
		for day := -2; day <= 7; day++ {
			emit(obj{"lang": lang, "day": day}, obj{"name": web.DayName(lang, day), "label": show(lang, "dayLabel", obj{"day": day})}, nil)
		}
	}
	emit = g.fn("web.ShortDate")
	for month := range 12 {
		for _, lang := range langs {
			day := time.Date(2026, time.Month(month+1), 1+g.r.IntN(28), 0, 0, 0, 0, time.UTC)
			emit(obj{"lang": lang, "date": day.Format(isoDay)}, web.ShortDate(lang, day), nil)
		}
	}
	emit = g.fn("web.weeksRange")
	weeks := func(start time.Time, n int) {
		for _, lang := range langs {
			emit(obj{"lang": lang, "start": start.Format(isoDay), "weeks": n}, show(lang, "weeksRange", obj{"start": start, "weeks": n}), nil)
		}
	}
	for _, s := range []string{"2026-10-12", "2025-09-29", "2025-12-29", "2024-02-26"} {
		start, _ := time.Parse(isoDay, s)
		for n := range 5 {
			weeks(start, n)
		}
	}
	for range g.n {
		weeks(db.MondayOf(g.day()), 1+g.r.IntN(4))
	}
	return nil
}

func (g *gen) day() time.Time {
	return time.Date(1+g.r.IntN(9998), 1, 1+g.r.IntN(366), 0, 0, 0, 0, time.UTC)
}

// mangle changes, drops or doubles a few characters.
func (g *gen) mangle(s, alphabet string) string {
	r := []rune(s)
	for range g.r.IntN(3) {
		if i := g.r.IntN(len(r) + 1); i == len(r) {
			r = append(r, pick(g, []rune(alphabet)))
		} else {
			r[i] = pick(g, []rune(alphabet))
		}
	}
	return string(r)
}

// parsers are the readers of text: numbers, days and the times of the database.
func (g *gen) parsers() error {
	// Every reader of a form calls ParseFloat after turning commas into dots. NaN and Inf are
	// written as Go reads them: DV-15 refuses them.
	emit := g.fn("strconv.ParseFloat")
	float := func(s string) {
		v, err := strconv.ParseFloat(strings.ReplaceAll(s, ",", "."), 64)
		emit(obj{"text": s}, obj{"ok": err == nil, "value": v}, nil)
	}
	for _, s := range []string{"", " ", "0", "-0", "1", "1,5", "1.5", "1,234.5", "1.234,5", "1.234", ".5", "5.", ",5", "5,", ".", ",", "+5", "-5", "+-5", "--5", "+", "1e3", "1E3",
		"1e", "1e+", "1e+3", "1,5e-3", "e3", ".e3", "1e400", "-1e400", "1e-400", "1e99999999999999999999", "1.7976931348623157e308", "1.7976931348623159e308", "5e-324", "2e-324",
		"NaN", "nan", "+nan", "-NaN", "Inf", "inf", "+Inf", "-inf", "INFINITY", "infinit", "infinity1", "1_000", "_1", "1_", "0x1p4", "0X1.8P1", "0x1", "0x", "0x_1p4", "0x1_0p4", "0b1", "0o7",
		" 1", "1 ", "\t1", "1\n", "1 000", "1'000", "１", "٣", "½", "∞", "1€", "12g", "0,1", "0.30000000000000004", "15.845814501597575", "9007199254740993", "1\x00",
		"00012", strings.Repeat("9", 400), "0." + strings.Repeat("0", 400) + "1", strings.Repeat("1", 40) + "," + strings.Repeat("7", 40)} {
		float(s)
	}
	for range g.n {
		s := strconv.FormatFloat(g.f(-1000, 1000), pick(g, []byte{'f', 'e'}), g.r.IntN(20)-1, 64)
		if g.r.IntN(2) == 0 {
			s = strings.ReplaceAll(s, ".", ",")
		}
		float(s)
		float(g.mangle(s, "0123456789.,eE+-_ xpnaif"))
	}

	emit = g.fn("time.Parse.day")
	day := func(s string) {
		var out any
		if t, err := time.Parse(isoDay, s); err == nil {
			out = t.Format(isoDay)
		}
		emit(obj{"text": s}, out, nil)
	}
	for _, s := range []string{"", "2026-12-23", "2026-1-5", "26-12-23", "2026-02-29", "2024-02-29", "1900-02-29", "2000-02-29", "2026-13-01", "2026-00-10", "2026-04-31", "2026-04-00",
		"20261223", "2026/12/23", " 2026-12-23", "2026-12-23 ", "2026-12-23T00:00:00Z", "0000-01-01", "0001-01-01", "9999-12-31", "10000-01-01", "-2026-12-23", "-002026-12-23",
		"+002026-12-23", "2026-W52-3", "2026-12-23[UTC]", "２０２６-12-23"} {
		day(s)
	}
	for range g.n {
		s := g.day().Format(isoDay)
		day(s)
		day(g.mangle(s, "0123456789-T "))
	}

	emit = g.fn("time.Parse.clock")
	clock := func(s string) {
		var out any
		if t, err := time.Parse("15:04", s); err == nil {
			out = t.Format("15:04")
		}
		emit(obj{"text": s}, out, nil)
	}
	for _, s := range []string{"", ":", "9:05", "09:05", "9:5", "0:00", "00:00", "23:59", "24:00", "12:60", "012:30", "12:300", "-1:00", "+1:00", " 9:05", "9:05 ", "9:05:00", "09.05", "0905", "9:05pm", "٩:05"} {
		clock(s)
	}
	for range g.n {
		clock(g.mangle(fmt.Sprintf("%d:%02d", g.r.IntN(26), g.r.IntN(62)), "0123456789: "))
	}

	emit = g.fn("db.MondayOf")
	monday := func(t time.Time) { emit(obj{"date": t.Format(isoDay)}, db.MondayOf(t).Format(isoDay), nil) }
	for d := range 15 {
		monday(time.Date(2025, 12, 22+d, 0, 0, 0, 0, time.UTC))
		monday(time.Date(2024, 2, 22+d, 0, 0, 0, 0, time.UTC))
	}
	monday(time.Date(9999, 12, 31, 0, 0, 0, 0, time.UTC))
	for range g.n {
		monday(g.day().AddDate(1, 0, 0))
	}

	return g.storedTimes()
}

// storedTimes are what the driver makes of the texts found in date columns.
func (g *gen) storedTimes() error {
	conn, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		return err
	}
	defer func() { _ = conn.Close() }()
	conn.SetMaxOpenConns(1)
	if _, err := conn.Exec(`CREATE TABLE t (x TIMESTAMP)`); err != nil {
		return err
	}
	emit := g.fn("sqlite.time")
	read := func(text string) {
		var v, out any
		if _, err := conn.Exec(`DELETE FROM t; INSERT INTO t VALUES (?)`, text); err != nil {
			panic(err)
		}
		if err := conn.QueryRow(`SELECT x FROM t`).Scan(&v); err != nil {
			panic(err)
		}
		if t, ok := v.(time.Time); ok {
			out = t.UTC().Format(time.RFC3339Nano)
		}
		emit(obj{"text": text}, out, nil)
	}
	for _, s := range []string{"", "soon", "2026-12-31", "2026-12-31 23:59:59", "2026-12-31T23:59:59Z", "2026-11-04T00:00:00Z", "2026-12-31 23:59", "2026-12-31 23:59:59.5",
		"2026-12-31 23:59:59 +0000 UTC", "2026-12-31 23:59:59.123456789 +0100 CET m=+0.000000001", "2026-07-01 08:00:00 -0330 -0330", "2026-12-31 23:59:59+02:00",
		"2026-12-31T23:59:59.25-05:00", "2026-02-30 10:00:00", "2026-12-31 24:00:00", "2026-12-31 23:60:00", "0001-01-01 00:00:00 +0000 UTC"} {
		read(s)
	}
	for range g.n {
		t := time.Unix(g.r.Int64N(4e9), int64(g.r.IntN(2))*g.r.Int64N(1e9)).In(pick(g, []*time.Location{time.UTC, time.FixedZone("CET", 3600), time.FixedZone("", -10800), time.FixedZone("", -12600)}))
		read(t.String())
		read(t.UTC().Format("2006-01-02 15:04:05"))
		read(t.UTC().Format(time.RFC3339Nano))
	}
	return nil
}

// word is n random letters.
func (g *gen) word(n int) string {
	b := make([]byte, n)
	for i := range b {
		b[i] = byte('a' + g.r.IntN(26))
	}
	return string(b)
}

func (g *gen) i18n() {
	emit := g.fn("i18n.T")
	// Some of the placeholders in use: go-i18n writes "<no value>" for the others.
	names := []string{"Name", "Kcal", "Range", "Date", "Value", "Servings"}
	keys := []string{"plan.variants", "updates.ago.hours", "week.summary"}
	plural := []string{"admin.overview.coaches", "coach.plans.client_count", "demo.band", "demo.entry.lifetime", "demo.limit.ingredients", "demo.limit.recipes",
		"demo.notice.lifetime", "ingredients.results.count", "picker.servings", "plan.variants", "recipes.delete.used", "recipes.edit.usage", "recipes.flash.bulk_deleted",
		"recipes.flash.bulk_removed", "recipes.flash.deleted_used", "recipes.list.mine", "recipes.list.others", "recipes.servings", "shopping.copy_n", "shopping.print_items",
		"shopping.suggest_uses", "stats.tile.days_clean", "stats.trend.days", "stats.trend.weeks", "stats.weight.count", "templates.edit.meals", "updates.ago.days",
		"updates.ago.hours", "updates.ago.minutes", "week.copy_desc", "week.flash.imported", "week.summary"}
	// The committed sample asks for few texts, so that a change to a translation seldom touches it.
	// Larger sets, such as the one CI makes, have them all.
	all := g.n > 10
	if all {
		keys = plural
	}
	text := func(lang, key string, count any) {
		in, args := obj{"lang": lang, "key": key}, []any{}
		for _, name := range names {
			args = append(args, name, "{{.Count}} <"+name+">")
		}
		if count != nil {
			in["count"], args = count, append(args, "Count", count)
		}
		emit(in, i18n.T(lang, key, args...), nil)
	}
	for _, lang := range langs {
		for _, key := range keys {
			for _, count := range []any{nil, 0, 1, -1, 2, 1000000} {
				text(lang, key, count)
			}
		}
		text(lang, "no.such.key", nil)
		text(lang, "no.such.key", 1)
	}
	if all {
		keys = i18n.Keys("en")
	}
	for range g.n {
		text(pick(g, langs), pick(g, keys), pick(g, []any{nil, nil, 1, 5}))
	}

	emit = g.fn("i18n.Match")
	match := func(header string) { emit(obj{"header": header}, i18n.Match(header), nil) }
	for _, h := range []string{"", " ", ",", "*", "it", "IT", "it-IT", "it_IT", "ita", "eng", "it-CH", "it-IT,it;q=0.9,en-US;q=0.8,en;q=0.7", "en-US,en;q=0.9,it;q=0.8", "it-it",
		"de-DE,de;q=0.9", "de-DE,it;q=0.5", "de,en;q=0.5,it;q=0.4", "fr-CH, fr;q=0.9, en;q=0.8, de;q=0.7, *;q=0.5", "not a header", "it;q=0", "it;q=0,en", "it;q=0.1,en;q=0.2",
		"en;q=0.5,it;q=0.5", "it;q=abc", "de;q=abc,it", "it;q=", "it;", "it;level=1", "it;q=0.5;x=1", "it; q=0.5", "it;q =0.5", "it;q= 0.5", "it;q=-1", "it;q=2,en;q=1", "it;q=1e-60,en;q=0.1",
		"it;q=1e39", "it;q=Inf,en;q=9", "italian", "english,italian", "Italian", "deutsch,it", "en-GB,it", "en-GB,it;q=0.8,en;q=0.7", "it-CH,en", "it-CH,en-GB", "it-CH,en-CA", "it-CH,en-GB,it", "it-CH,en-GB,en;q=0.1",
		"en-GB,it-CH", "en-GB,it-CH,en-AU", "en-CA,it-CH,en-AU", "en-AS,it-CH,en-AU", "it-CH,en-AS", "it-CH,en-AS,it-CH", "it-CH,en-GB,it-CH", "en-PH,it-CH,en-AU", "la", "la,en-GB", "de,la", "sw,it", "cy-GB,it-CH", "it-Latn-IT", "it-Cyrl", "it-Cyrl,en", "it-IT-u-ca-gregory", "it-u", "it-x-a", "it-x", "x-foo,it",
		"i,it", "it-", "-it", "it--IT", "it-toolongsubtag", "it-4", "i t", "ìt", "it-380", "de-ita", "zh-Hant-TW,it", strings.Repeat("it-", 1001) + "it", strings.Repeat("de,", 500) + "it",
		// Codes that do not exist, and tags without a language of ours.
		"xx", "xx-IT,it", "de,xx;q=0.1,it", "it,xx;q=0", "xxx,it", "it-xxx", "it-ZQ", "it-Abcd,it", "it-999", "it-4a5", "qaa,it", "und", "und,it", "und-CH,it", "und-GB,it-CH", "und-GB,la", "la,und-GB", "und-Latn", "und-Latn-IT", "und-US,it", "und-IT,en", "und-SM,en-GB", "und-IS,it-CH", "und-NZ,it-CH", "und-GB,it-CH,und", "en-GB,it-CH,en-Cyrl", "la,cy", "ta-IN,la", "bn-BD,la", "km-KH,la", "ta,la", "bn-Latn-BD,la", "bn-Beng,la", "la,ta-IN", "cy-GB,la",
		"it;q=nan", "it;q=+nan", "it;q=-nan", "de;q=0.1,en;q=nan,it", "en;q=0.5,it-CH;q=nan,en;q=0.9,it", "it;q=0_5", "it;q=0._5", "it;q=1e0_1", "it;q=_1", "it;q=1__0", "it;q=1_", "sco,it-CH", "it-und",
		// Left different (DV-23).
		"it-variant,it", "und-IS,la", "it-380,en", "it-380,en,it-CH", "en-GB-oed,it", "i-klingon", "it;q=0x1p-1", "ha-SD,la",
		"xx,it", "it,xx", "it-XX", "it-ABCD", "it-variant", "en-USA,it", "und-IT", "und-SM", "cy,la", "i-klingon,it"} {
		match(h)
	}
	tags := []string{"it", "it-IT", "it-CH", "en", "en-US", "en-GB", "en-AU", "en-CA", "en-PH", "en-PR", "en-IN", "de", "de-DE", "fr", "fr-CH", "es", "pt-BR", "ru", "zh-CN", "zh-Hant-TW", "ar", "el", "sw", "cy-GB", "ga", "hi-IN", "*", "la", "cy", "bn", "bn-BD", "ta-IN", "und", "und-IT", "und-SM", "und-GB", "und-US", "und-CH"}
	for range g.n {
		var h []string
		for range 1 + g.r.IntN(5) {
			tag := pick(g, tags)
			if g.r.IntN(12) == 0 { // often a code that does not exist
				tag = g.word(2 + g.r.IntN(2))
				if g.r.IntN(2) == 0 {
					tag = pick(g, []string{"it-", "en-"}) + g.word(2)
				}
			}
			h = append(h, tag+pick(g, []string{"", "", ";q=0.9", ";q=0.8", ";q=0.8", ";q=0.5", ";q=0_5", ";q=nan", ";q=0"}))
		}
		match(strings.Join(h, pick(g, []string{",", ", "})))
	}
}
