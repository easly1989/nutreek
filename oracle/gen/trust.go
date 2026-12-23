package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"strconv"
	"strings"
	"time"

	"github.com/amon2126/nutreek/internal/app"
	"github.com/amon2126/nutreek/internal/config"
	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/notify"
	"github.com/amon2126/nutreek/internal/off"
	"github.com/amon2126/nutreek/internal/recipeimport"
	"github.com/amon2126/nutreek/internal/updates"
)

// canned answers every request with the same response, without a network.
type canned struct {
	status int
	body   string
}

func (c canned) RoundTrip(r *http.Request) (*http.Response, error) {
	return &http.Response{StatusCode: c.status, Body: io.NopCloser(strings.NewReader(c.body)), Header: http.Header{}, Request: r}, nil
}

// barcode is n random digits; with good, the last one is the GS1 check digit.
func (g *gen) barcode(n int, good bool) string {
	d := make([]byte, n)
	sum := 0
	for i := range d {
		d[i] = byte('0' + g.r.IntN(10))
	}
	if good {
		for i := n - 2; i >= 0; i -= 2 {
			sum += 3 * int(d[i]-'0')
		}
		for i := n - 3; i >= 0; i -= 2 {
			sum += int(d[i] - '0')
		}
		d[n-1] = byte('0' + (10-sum%10)%10)
	}
	return string(d)
}

// nutrient is a value as OFF may write it: a number, a string or null.
func (g *gen) nutrient(max float64) any {
	switch g.r.IntN(8) {
	case 0:
		return nil
	case 1:
		return pick(g, []string{"", "abc", "NaN", "Inf", "-Inf", "1e400", "-5", "12,5"})
	case 2:
		return strconv.FormatFloat(g.f(0, max), 'f', -1, 64)
	}
	return g.f(0, max)
}

func (g *gen) offProduct() obj {
	nutriments := obj{}
	for _, k := range []string{"energy-kcal", "energy", "proteins", "carbohydrates", "fat", "fiber", "sugars", "saturated-fat", "sodium"} {
		limit := map[string]float64{"energy-kcal": 1000, "energy": 4200}[k]
		if limit == 0 {
			limit = 60
		}
		if g.r.IntN(5) > 0 {
			nutriments[k+pick(g, []string{"_100g", "_100g", ""})] = g.nutrient(limit)
		}
	}
	p := obj{
		"code": g.barcode(13, true), "product_name": "Test product", "brands": pick(g, []string{"", "Acme", "Acme, Other", " Acme "}),
		"quantity":   pick(g, []string{"", "150 g", "6 x 25 g", "1 L"}),
		"nutriments": nutriments, "nutrition_data_per": pick(g, []string{"", "100g", "100ml", "serving"}),
		"serving_quantity": g.nutrient(1200), "serving_quantity_unit": pick(g, []string{"", "g", "ml", "cl"}),
		"serving_size": pick(g, []string{"", "30 g", "1 biscuit (12,5 g)", "250ml", "2000 g"}),
	}
	if g.r.IntN(3) == 0 {
		set := obj{}
		for _, k := range []string{"energy-kcal", "energy-kj", "proteins", "carbohydrates", "fat", "sodium"} {
			if g.r.IntN(3) > 0 {
				unit := pick(g, []string{"g", "g", "mg", "µg", "mcg", "%"})
				if strings.HasPrefix(k, "energy") {
					unit = pick(g, []string{"kcal", "kJ", ""})
				}
				set[k] = obj{"value": g.nutrient(900), "unit": unit}
			}
		}
		p["nutrition"] = obj{"aggregated_set": obj{"per": pick(g, []string{"100g", "100ml", "serving"}), "nutrients": set}}
	}
	if g.r.IntN(4) == 0 {
		p["images"] = obj{"selected": obj{"front": obj{pick(g, []string{"it", "en", "fr", "zz_1"}): obj{"rev": pick(g, []any{"4", 4, 0}), "sizes": obj{"200": obj{}}}}}}
	}
	return p
}

func (g *gen) off() {
	emit := g.fn("off.NormalizeBarcode")
	norm := func(s string) {
		code, ok := off.NormalizeBarcode(s)
		emit(obj{"input": s}, obj{"code": code, "ok": ok}, nil)
	}
	for _, s := range []string{"", " ", "96385074", "4006381333931", "036000291452", "4006381333932", "40063813339", "400638133393a", " 4006 3813\t33931\n", "00000000", "0000000000000", "１２３４５６７０"} {
		norm(s)
	}
	for range g.n {
		s := g.barcode(pick(g, []int{7, 8, 12, 13, 14}), g.r.IntN(5) > 0)
		if g.r.IntN(10) == 0 {
			i := g.r.IntN(len(s))
			s = s[:i] + pick(g, []string{" ", "-", "x"}) + s[i:]
		}
		norm(s)
	}

	emit = g.fn("off.ParseUnitWeightG")
	unit := func(s string) { emit(obj{"quantity": s}, off.ParseUnitWeightG(s), nil) }
	for _, s := range []string{"", "150 g", "200g", " 150 G ", "6 × 25 g", "6x 30g", "6 X 25 g", "1,5 g", "1.5 g", "0 g", "-5 g", "1 L", "1 kg", "150 gr", "150 ml", "1e3 g", "2 x 3 x 4 g", "150 g e", strings.Repeat("9", 400) + " g"} {
		unit(s)
	}
	for range g.n {
		unit(pick(g, []string{"", "4 x ", "4×", "x "}) + fmt.Sprint(g.r.IntN(2000)) + pick(g, []string{"", ",5", ".25", "."}) +
			pick(g, []string{"", " ", "  "}) + pick(g, []string{"g", "g", "G", "kg", "ml", "gr", ""}))
	}

	// The plausibility rules (R-28) are private: they are reached through the barcode lookup.
	emit = g.fn("off.Client.GetByBarcode")
	get := func(code string, status int, body string) {
		c := off.NewClient(nil, "http://off.invalid", slog.New(slog.DiscardHandler))
		c.HTTP = &http.Client{Transport: canned{status, body}}
		p, err := c.GetByBarcode(context.Background(), code)
		var class any
		switch {
		case errors.Is(err, off.ErrNotFound):
			class = "not_found"
		case err != nil && strings.Contains(err.Error(), "decode OFF response"):
			class = "decode"
		case err != nil:
			class = "upstream"
		}
		emit(obj{"code": code, "status": status, "body": body}, p, class)
	}
	product := func(p obj) {
		body, _ := json.Marshal(obj{"status": 1, "product": p})
		get("4006381333931", 200, string(body))
	}
	get("1", 404, "")
	get("1", 500, "boom")
	get("1", 200, "not json")
	get("1", 200, `{"status":0}`)
	get("1", 200, `{"status":1,"product":{}}`)
	full := func(kcal, prot, carbs, fat any) obj {
		return obj{"code": "4006381333931", "nutriments": obj{"energy-kcal_100g": kcal, "proteins_100g": prot, "carbohydrates_100g": carbs, "fat_100g": fat}}
	}
	for _, v := range []any{899.999, 900, 900.001, "900", "NaN", "-Inf", -1, nil} {
		product(full(v, 1, 1, 1))
	}
	for _, fat := range []any{5, 5.000001, 4.999999, "5"} { // macros at the 105 g bound
		product(full(100, 50, 50, fat))
	}
	product(obj{"nutriments": obj{"energy_100g": 418.4, "proteins": 1, "carbohydrates": 1, "fat": 1}})
	// null, for every field with a number and at every depth.
	get("4006381333931", 200, `{"status":1,"product":null}`)
	for _, field := range []string{"nutriments", "quantity", "serving_quantity", "serving_quantity_unit", "serving_size", "nutrition_data_per", "nutrition"} {
		p := full(100, 1, 2, 3)
		p["quantity"], p["serving_quantity"], p["serving_quantity_unit"], p["serving_size"] = "150 g", 30, "g", "40 g"
		p[field] = nil
		product(p)
	}
	set := func(change func(set, nutrients, fat obj)) {
		n := obj{"energy-kcal": obj{"value": 200, "unit": "kcal"}, "proteins": obj{"value": 4, "unit": "g"}, "carbohydrates": obj{"value": 5, "unit": "g"}}
		fat := obj{"value": 6, "unit": "g"}
		n["fat"] = fat
		s := obj{"per": "100g", "nutrients": n}
		change(s, n, fat)
		for _, p := range []obj{{}, full(100, 1, 2, 3)} { // without and with something to fall back on
			p["nutrition"] = obj{"aggregated_set": s}
			product(p)
		}
	}
	set(func(s, _, _ obj) { s["per"] = nil })
	set(func(s, _, _ obj) { s["nutrients"] = nil })
	set(func(_, n, _ obj) { n["fat"] = nil })
	set(func(_, _, fat obj) { fat["unit"] = nil })
	set(func(_, _, fat obj) { fat["value"] = nil })
	product(obj{"nutrition": obj{"aggregated_set": nil}})
	// Fields in another case or written twice: the last one that is not null counts.
	for _, p := range []string{`"Brands":"A"`, `"brands":"A","brands":"B"`, `"BRANDS":"A","brands":"B"`, `"brands":"A","Brands":"B"`, `"brands":"A","brands":null`, `"brands":1,"brands":"B"`, `"brands":"\ud83c"`,
		`"Quantity":"150 g","SERVING_QUANTITY":30,"serving_quantity":null`, `"nutrition":{"Aggregated_Set":{"PER":"100g","Nutrients":{"fat":{"Value":6,"VALUE":7,"Unit":"g"}}}}`} {
		get("4006381333931", 200, `{"status":1,"product":{"code":"4006381333931",`+p+`}}`)
	}
	for _, front := range []string{`"it":{"rev":1e400,"sizes":{"200":1}},"en":{"rev":"4","sizes":{"200":{}}}`, `"it":{"rev":"1e400","sizes":{"200":1}},"en":{"rev":4,"sizes":{"200":{}}}`, `"it":{"rev":"x"},"en":{"rev":4,"sizes":{"200":{}}}`,
		`"it":{"rev":""},"en":{"rev":4,"sizes":{"200":{}}}`, `"it":{"rev":" 4"},"en":{"rev":4,"sizes":{"200":{}}}`, `"it":{"rev":true},"en":{"rev":4,"sizes":{"200":{}}}`, `"it":{"rev":5,"Rev":6,"sizes":{"200":1e400}}`, `"it":{"rev":"x","Rev":"4","sizes":{"200":{}}}`, `"it":null,"de":{"rev":4.0,"sizes":{"200":{}}},"fr":{"rev":4,"sizes":{"200":null}}`} {
		get("4006381333931", 200, `{"status":1,"product":{"code":"4006381333931","images":{"selected":{"front":{`+front+`}}}}}`)
	}
	for range g.n {
		product(g.offProduct())
	}
}

// ssrfAddresses are the edges of every range either guard names, plus random ones.
func (g *gen) ssrfAddresses() []netip.Addr {
	var out []netip.Addr
	add := func(a netip.Addr) {
		if a.IsValid() {
			out = append(out, a)
			if a.Is4() {
				out = append(out, netip.AddrFrom16(a.As16())) // IPv4-mapped form
			}
		}
	}
	for _, s := range []string{
		"0.0.0.0/8", "10.0.0.0/8", "100.64.0.0/10", "127.0.0.0/8", "169.254.0.0/16", "172.16.0.0/12", "192.0.0.0/24",
		"192.168.0.0/16", "198.18.0.0/15", "224.0.0.0/4", "240.0.0.0/4",
		"::/96", "::1/128", "64:ff9b::/96", "100::/64", "fc00::/7", "fe80::/10", "ff00::/8",
		"64:ff9b:1::/48", "2001::/32", "2002::/16", "fec0::/10", // refused since #394 (DV-17)
	} {
		p := netip.MustParsePrefix(s)
		b := p.Addr().AsSlice()
		for i := p.Bits(); i < len(b)*8; i++ {
			b[i/8] |= 0x80 >> (i % 8)
		}
		last, _ := netip.AddrFromSlice(b)
		add(p.Addr().Prev())
		add(p.Addr())
		add(last)
		add(last.Next())
	}
	for _, s := range []string{"8.8.8.8", "1.1.1.1", "203.0.113.5", "192.0.2.1", "2001:db8::1", "2606:4700:4700::1111", "2002:7f00:1::"} {
		add(netip.MustParseAddr(s))
	}
	for range g.n {
		var b [16]byte
		for i := range b {
			b[i] = byte(g.r.IntN(256))
		}
		if g.r.IntN(3) > 0 {
			add(netip.AddrFrom4([4]byte(b[:4])))
		} else {
			add(netip.AddrFrom16(b))
		}
	}
	return out
}

func (g *gen) ssrf() {
	ctx := context.Background()

	// The dial guard is private, so it is asked through the client's dialer. A UDP
	// "connect" runs the guard and sends no packet.
	emit := g.fn("notify.publicOnly")
	dial := notify.SafeClient(time.Second).Transport.(*http.Transport).DialContext
	for _, a := range g.ssrfAddresses() {
		conn, err := dial(ctx, "udp", netip.AddrPortFrom(a, 9).String())
		if conn != nil {
			_ = conn.Close()
		}
		blocked := err != nil && strings.Contains(err.Error(), "is not public")
		// Past the guard, connect may still fail for lack of a route: that is "allowed".
		var sys *os.SyscallError
		if err != nil && !blocked && !(errors.As(err, &sys) && strings.HasPrefix(sys.Syscall, "connect")) {
			panic(fmt.Sprintf("dial %s: cannot tell whether the guard ran: %v", a, err))
		}
		emit(obj{"ip": a.String()}, obj{"blocked": blocked}, nil)
	}

	// A literal address needs no DNS, and the canned transport replaces the fetch.
	emit = g.fn("recipeimport.isBlockedIP")
	f := recipeimport.NewFetcher()
	f.HTTP.Transport = canned{status: 200}
	for _, a := range g.ssrfAddresses() {
		_, err := f.FetchAndParse(ctx, "http://"+netip.AddrPortFrom(a, 80).String()+"/")
		if !errors.Is(err, recipeimport.ErrInvalidURL) && !errors.Is(err, recipeimport.ErrNoRecipe) {
			panic(fmt.Sprintf("fetch %s: %v", a, err))
		}
		emit(obj{"ip": a.String()}, obj{"blocked": errors.Is(err, recipeimport.ErrInvalidURL)}, nil)
	}
}

type noSettings struct{}

func (noSettings) Get(context.Context, string) (string, bool, error) { return "", false, nil }
func (noSettings) Set(context.Context, string, string) error         { return nil }

func (g *gen) semver() error {
	emit := g.fn("updates.IsRelease")
	release := func(v string) { emit(obj{"version": v}, updates.IsRelease(v), nil) }
	odd := []string{"", "v", "1.2.3", "V1.2.3", "v1.2", "v1.2.3.4", "v1.2.x", "v1.-2.3", "v-1.2.3", "v+1.2.3", "v01.02.003", "v1..3", " v1.2.3", "v1.2.3 ",
		"v1.2.3-rc1", "v1.2.3+build", "dev", "latest-abc1234", "v99999999999999999999.0.0"}
	for _, v := range odd {
		release(v)
	}
	version := func() string {
		return fmt.Sprintf("v%d.%d.%d%s", g.r.IntN(3), g.r.IntN(12), g.r.IntN(12), pick(g, []string{"", "", "", "-rc1", "-rc2", "+b1"}))
	}
	for range g.n {
		release(pick(g, []string{version(), pick(g, odd) + version()}))
	}

	// newer is private: a check against a local version list shows its answer.
	var latest string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		_ = json.NewEncoder(w).Encode(obj{"stable": obj{"version": latest, "published": "2026-01-01T00:00:00Z"}})
	}))
	defer srv.Close()
	emit = g.fn("updates.newer")
	var failed error
	newer := func(l, current string) {
		latest = l
		s := updates.New(noSettings{}, current, true)
		s.SetURL(srv.URL)
		st, err := s.Check(context.Background())
		if err = errors.Join(err, st.Err); err != nil || st.Latest != l {
			failed = fmt.Errorf("updates.Check(%q, %q): latest %q: %w", l, current, st.Latest, err)
			return
		}
		emit(obj{"a": l, "b": current}, st.Available, nil)
	}
	edges := []string{"v1.0.0", "v1.0.0-rc1", "v1.0.0-rc2", "v1.0.0+b1", "v1.0.1", "v1.1.0", "v2.0.0", "v1.10.0", "v1.9.0"}
	for _, a := range edges {
		for _, b := range edges {
			newer(a, b)
		}
	}
	for range g.n {
		newer(version(), version())
	}
	return failed
}

// premium is the decision table of HasFeature (R-20), every combination, on a throwaway
// database. The feature list is cached for the whole process, so the cases where it cannot
// be read come first, and one process runs this once.
func (g *gen) premium() error {
	ctx := context.Background()
	store, closeAll, err := openStore(ctx)
	if err != nil {
		return err
	}
	defer closeAll()
	closed, removeClosed, err := openStore(ctx)
	if err != nil {
		return err
	}
	defer removeClosed()
	if err := closed.Close(); err != nil {
		return err
	}
	features, subs, users := db.NewFeatures(store.DB), db.NewSubscriptions(store.DB), db.NewUsers(store.DB)

	// coach_mode: premium, off. auto_plan: free, off.
	if err := errors.Join(features.SetEnabled(ctx, "coach_mode", false),
		features.SetPremium(ctx, "auto_plan", false), features.SetEnabled(ctx, "auto_plan", false)); err != nil {
		return err
	}
	keys := []string{"api_access", "micronutrients", "coach_mode", "auto_plan", "no_such_feature"}
	list, err := features.List(ctx)
	if err != nil {
		return err
	}

	const ownerEmail = "owner@example.test"
	type person struct {
		user *domain.User
		sub  any
	}
	past, future := time.Date(2000, 1, 1, 0, 0, 0, 0, time.UTC), time.Date(2999, 1, 1, 0, 0, 0, 0, time.UTC)
	people := []person{{}, {user: &domain.User{ID: 1000, Email: "Owner@Example.test"}}, {user: &domain.User{ID: 1001, Email: " owner@example.test "}}}
	for i, s := range []struct {
		status  string
		expires *time.Time
	}{{}, {"active", nil}, {"active", &future}, {"active", &past}, {"revoked", &future}} {
		email := fmt.Sprintf("user%d@example.test", i)
		id, err := users.Create(ctx, email, "!", "Test")
		if err != nil {
			return err
		}
		p := person{user: &domain.User{ID: id, Email: email}}
		if s.status != "" {
			p.sub = obj{"Status": s.status, "ExpiresAt": s.expires}
			if err := subs.Grant(ctx, id, "manual", s.expires, "", ""); err != nil {
				return err
			}
			if s.status == "revoked" {
				if err := subs.Revoke(ctx, id); err != nil {
					return err
				}
			}
		}
		people = append(people, p)
	}

	emit := g.fn("app.HasFeature")
	for _, dbError := range []string{"features", "subscriptions", ""} {
		a := &app.App{Cfg: &config.Config{}, Features: features, Subscriptions: subs}
		switch dbError {
		case "features":
			a.Features = db.NewFeatures(closed.DB)
		case "subscriptions":
			a.Subscriptions = db.NewSubscriptions(closed.DB)
		}
		for _, premium := range []bool{false, true} {
			for _, owner := range []string{ownerEmail, ""} {
				a.Cfg.PremiumEnabled, a.Cfg.OwnerEmail = premium, owner
				for _, p := range people {
					for _, key := range keys {
						var email, feature, errIn any
						if p.user != nil {
							email = p.user.Email
						}
						for _, f := range list {
							if f.Key == key {
								feature = obj{"Enabled": f.Enabled, "IsPremium": f.IsPremium}
							}
						}
						if dbError != "" {
							errIn = dbError
						}
						emit(obj{"premiumEnabled": premium, "ownerEmail": owner, "userEmail": email, "subscription": p.sub,
							"key": key, "feature": feature, "dbError": errIn}, a.HasFeature(ctx, p.user, key), nil)
					}
				}
			}
		}
	}
	return nil
}
