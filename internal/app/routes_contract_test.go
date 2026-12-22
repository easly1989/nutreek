package app

// Generates contract/routes.tsv from the real chi router and fails when the
// committed file differs (see contract/README.md). Rewrite it with:
//
//	go test ./internal/app -run TestRoutesContract -update

import (
	"cmp"
	"flag"
	"fmt"
	"maps"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"runtime"
	"slices"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/go-webauthn/webauthn/webauthn"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/demo"
	"github.com/amon2126/nutreek/internal/sso"
	"github.com/amon2126/nutreek/internal/updates"
)

var updateContract = flag.Bool("update", false, "rewrite contract/routes.tsv")

const routesContract = "../../contract/routes.tsv"

type routeKey struct{ pattern, method string }

// routeGuards maps a function name, of a middleware or of a wrapper around a
// handler, to the guard it is.
var routeGuards = []struct{ fn, guard string }{
	{".requireAuth", "auth"},
	{".requireAPIToken", "api-token"},
	{".requireCoach", "coach"},
	{".requireFeature", "feature"},
	{".requireOwner", "owner"},
	{".requireOwnerMiddleware", "owner"},
	{".requireAdmin", "admin-token"},
	{".(*ipRateLimiter).Middleware", "ratelimit"},
	{".demoCap", "demo-cap"},
}

// globalMiddleware are the router-wide r.Use entries, in order: they are on every
// route, so they are not listed per route (csrf apart). The demo build adds
// limitBody after the first. ".Router.func1" is the compression closure.
var globalMiddleware = []string{
	".Recoverer", ".StripSlashes", ".limitPhotoBody", ".securityHeaders", ".SetHeader",
	".requestIDMiddleware", ".Router.func1", ".requestLogger", ".LoadAndSave", ".csrfMiddleware",
	".loadUserMiddleware", ".languageMiddleware",
}

func funcName(f any) string {
	v := reflect.ValueOf(f)
	if v.Kind() != reflect.Func {
		return fmt.Sprintf("%T", f)
	}
	return runtime.FuncForPC(v.Pointer()).Name()
}

// named reports whether the function name holds fn as a whole name: only a
// closure or method value suffix may follow it.
func named(name, fn string) bool {
	_, after, found := strings.Cut(name, fn)
	return found && (after == "" || after[0] == '.' || after[0] == '-')
}

func guardOf(name string) string {
	for _, g := range routeGuards {
		if named(name, g.fn) {
			return g.guard
		}
	}
	return ""
}

// walkRoutes returns the guards of every route of the router a builds now.
func walkRoutes(t *testing.T, a *App) map[routeKey]string {
	t.Helper()
	mux := a.Router().(*chi.Mux)
	ok := http.HandlerFunc(func(http.ResponseWriter, *http.Request) {})

	want := globalMiddleware
	if a.Demo != nil {
		want = slices.Insert(slices.Clone(want), 1, ".limitBody")
	}
	var names []string
	var csrf func(http.Handler) http.Handler
	for _, mw := range mux.Middlewares() {
		name := funcName(mw)
		names = append(names, name)
		if named(name, ".csrfMiddleware") {
			csrf = mw
		}
	}
	if !slices.EqualFunc(names, want, named) || csrf == nil {
		t.Fatalf("router-wide middleware changed:\n got %s\nwant %s", strings.Join(names, " "), strings.Join(want, " "))
	}

	routes := map[routeKey]string{}
	err := chi.Walk(mux, func(method, pattern string, h http.Handler, mws ...func(http.Handler) http.Handler) error {
		var guards []string
		probe := method
		if pattern == "/static/*" { // r.Handle: one registration, every method
			method, probe = "*", http.MethodPost
		}
		if probe != http.MethodGet {
			// Asked of the middleware itself: does a request without a token pass?
			rec := httptest.NewRecorder()
			csrf(ok).ServeHTTP(rec, httptest.NewRequest(probe, pattern, nil))
			if rec.Code == http.StatusForbidden {
				guards = append(guards, "csrf")
			}
		}

		for _, mw := range mws[len(mux.Middlewares()):] {
			name := funcName(mw)
			switch guard := guardOf(name); guard {
			case "":
				if !named(name, ".SetHeader") {
					t.Errorf("%s %s: unknown middleware %s", method, pattern, name)
				}
			case "feature":
				// The key is inside the closure: the caller switched every feature
				// off, so the redirect to the upgrade page names it.
				req := httptest.NewRequest(http.MethodGet, "/", nil)
				req.Header.Set("HX-Request", "true")
				rec := httptest.NewRecorder()
				mw(ok).ServeHTTP(rec, req)
				_, key, found := strings.Cut(rec.Header().Get("HX-Redirect"), "/upgrade?da=")
				if !found {
					t.Errorf("%s %s: no feature key from requireFeature", method, pattern)
				}
				guards = append(guards, "feature:"+key)
			case "demo-cap":
				// Without a limit demoCap hands next back: no guard then.
				next := &struct{ http.Handler }{}
				if mw(next) != http.Handler(next) {
					guards = append(guards, guard)
				}
			default:
				guards = append(guards, guard)
			}
		}

		name := funcName(h)
		plain := strings.Contains(name, ".handle") && strings.HasSuffix(name, "-fm")
		if guard := guardOf(name); guard != "" {
			guards = append(guards, guard)
		} else if !plain && pattern != "/healthz" && pattern != "/static/*" {
			t.Errorf("%s %s: unknown handler wrapper %s", method, pattern, name)
		}
		routes[routeKey{pattern, method}] = cmp.Or(strings.Join(guards, ","), "-")
		return nil
	})
	if err != nil {
		t.Fatalf("chi.Walk: %v", err)
	}
	return routes
}

func TestRoutesContract(t *testing.T) {
	a := newTestApp(t)
	// cmd/nutreek/main.go always sets it; newTestApp does not.
	a.Updates = updates.New(db.NewInstanceSettings(a.Store.DB), "test", false)
	// For the requireFeature probe: gating on, every feature switched off.
	a.Cfg.PremiumEnabled = true
	if _, err := a.Store.DB.Exec("UPDATE features SET enabled = 0"); err != nil {
		t.Fatal(err)
	}
	invalidateFeatureCache()
	t.Cleanup(invalidateFeatureCache)

	// The optional parts of main.go that mount routes.
	walk := func(baseURL, smtp, oidc bool) map[routeKey]string {
		a.WebAuthn, a.Mailer, a.SSO = nil, nil, nil
		if baseURL {
			a.WebAuthn = &webauthn.WebAuthn{}
		}
		if smtp {
			a.Mailer = &fakeSender{}
		}
		if oidc {
			a.SSO = sso.New(sso.Config{Issuer: "https://idp.example.test"}, nil)
		}
		return walkRoutes(t, a)
	}
	minimal := walk(false, false, false)
	baseURL := walk(true, false, false)
	smtp := walk(true, true, false)
	oidc := walk(true, false, true)
	all := walk(true, true, true)
	// Each option's routes are those missing when only that one is off.
	without := []struct {
		env    string
		routes map[routeKey]string
	}{
		// config.Load refuses SMTP and OIDC without it, so without it is minimal.
		{"NUTREEK_BASE_URL", minimal},
		{"NUTREEK_SMTP_HOST", oidc},
		{"NUTREEK_OIDC_ISSUER", smtp},
	}

	// What applyDemo (cmd/nutreek/demo_on.go, -tags demo) changes for the router.
	a.Updates = nil
	a.Demo = demo.New(a.Store.DB, demo.Config{})
	a.DemoLimits = DemoLimits{MaxUsers: 1, StartsPerHour: 1, MaxBody: 1 << 20, MaxIngredients: 1, MaxRecipes: 1}
	demoBuild := walk(true, true, true)

	union := maps.Clone(all)
	maps.Copy(union, demoBuild)
	keys := slices.SortedFunc(maps.Keys(union), func(x, y routeKey) int {
		return cmp.Or(cmp.Compare(x.pattern, y.pattern), cmp.Compare(x.method, y.method))
	})

	var b strings.Builder
	fmt.Fprintf(&b, "# Generated by internal/app/routes_contract_test.go; do not edit. See contract/README.md.\n")
	fmt.Fprintf(&b, "# Routes per configuration: minimal %d, base-url %d, base-url+smtp %d, base-url+oidc %d, all %d, demo build %d; rows (union) %d.\n",
		len(minimal), len(baseURL), len(smtp), len(oidc), len(all), len(demoBuild), len(keys))
	b.WriteString("method\tpattern\tguard\tdemo\trequires\n")
	for _, k := range keys {
		normal, inNormal := all[k]
		guard, inDemo := demoBuild[k]
		demoFlag := "yes"
		switch {
		case !inDemo:
			guard, demoFlag = normal, "no"
		case !inNormal:
			demoFlag = "only"
		case strings.ReplaceAll(guard, ",demo-cap", "") != normal:
			t.Errorf("%s %s: guard %q in the normal build, %q in the demo", k.method, k.pattern, normal, guard)
		}
		var requires []string
		for _, o := range without {
			if _, ok := o.routes[k]; inNormal && !ok {
				requires = append(requires, o.env)
			}
		}
		fmt.Fprintf(&b, "%s\t%s\t%s\t%s\t%s\n", k.method, k.pattern, guard, demoFlag, cmp.Or(strings.Join(requires, ","), "-"))
	}
	if t.Failed() {
		return
	}

	got := b.String()
	if *updateContract {
		if err := os.WriteFile(routesContract, []byte(got), 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(routesContract)
	if err != nil {
		t.Fatalf("%v (create it with -update)", err)
	}
	if got != string(want) {
		gotLines, wantLines := strings.Split(got, "\n"), strings.Split(string(want), "\n")
		for _, l := range gotLines {
			if !slices.Contains(wantLines, l) {
				t.Errorf("in the router, not in the file: %s", l)
			}
		}
		for _, l := range wantLines {
			if !slices.Contains(gotLines, l) {
				t.Errorf("in the file, not in the router: %s", l)
			}
		}
		t.Error("contract/routes.tsv is out of date: run go test ./internal/app -run TestRoutesContract -update")
	}
}
