// Package router records what chi and its middleware answer to requests on the app's routes: the
// router of the Rust server is tested against it (rust/crates/nutreek-web/tests/router.rs).
//
//	go test ./oracle/router            # the recording still holds
//	go test ./oracle/router -update    # write it again
//
// The handlers are stand-ins that name their route, so that this needs no database. The middleware
// is the one of internal/app/router.go that shapes answers, in its order.
package router

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"flag"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"slices"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/go-chi/chi/v5/middleware"
)

const golden = "../../rust/crates/nutreek-web/tests/router.json"

var update = flag.Bool("update", false, "write "+golden)

type recording struct {
	// Routes has a line for each probe of the routing: method, target, status, Allow, body.
	Routes []string `json:"routes"`
	// Responses has the probes of the middleware.
	Responses []response `json:"responses"`
}

type response struct {
	Target         string              `json:"target"`
	AcceptEncoding string              `json:"accept_encoding"`
	Status         int                 `json:"status"`
	Headers        map[string][]string `json:"headers"`
	Body           string              `json:"body"` // after decompression
}

func header(name, value string) func(http.Handler) http.Handler {
	return func(next http.Handler) http.Handler {
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			w.Header().Add(name, value)
			next.ServeHTTP(w, r)
		})
	}
}

// guard stands for requireAPIToken: a request without "?key" is refused.
func guard(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !r.URL.Query().Has("key") {
			http.Error(w, "no key", http.StatusUnauthorized)
			return
		}
		next.ServeHTTP(w, r)
	})
}

// named answers with the pattern of the route and the values of its parameters.
func named(pattern string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		out := pattern
		params := chi.RouteContext(r.Context()).URLParams
		for i, key := range params.Keys {
			if key != "*" {
				out += " " + key + "=" + params.Values[i]
			}
		}
		_, _ = io.WriteString(w, out)
	}
}

// routes reads method and pattern of every route of the app.
func routes(t *testing.T) [][2]string {
	raw, err := os.ReadFile("../../contract/routes.tsv")
	if err != nil {
		t.Fatal(err)
	}
	var out [][2]string
	for line := range strings.Lines(string(raw)) {
		if f := strings.Split(line, "\t"); len(f) == 5 && f[0] != "method" {
			out = append(out, [2]string{f[0], f[1]})
		}
	}
	return out
}

func app(t *testing.T) http.Handler {
	r := chi.NewRouter()
	r.Use(middleware.Recoverer)
	r.Use(middleware.StripSlashes)
	r.Use(header("X-Before", "yes"))
	r.Use(middleware.Compress(5, "text/html", "application/json"))
	r.Use(header("Vary", "Cookie")) // the session
	r.Use(header("Vary", "Cookie")) // nosurf
	r.NotFound(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusNotFound)
		_, _ = io.WriteString(w, "the 404 page")
	})
	api := func(chi.Router) {}
	for _, route := range routes(t) {
		method, pattern := route[0], route[1]
		if rest, ok := strings.CutPrefix(pattern, "/api/v1"); ok {
			before := api
			api = func(r chi.Router) { before(r); r.Method(method, rest, named(pattern)) }
		} else if method == "*" {
			r.Handle(pattern, named(pattern))
		} else {
			r.Method(method, pattern, named(pattern))
		}
	}
	r.Route("/api/v1", func(r chi.Router) { r.Use(guard); api(r) })

	r.Get("/probe/panic", func(http.ResponseWriter, *http.Request) { panic("probe") })
	for path, kind := range map[string]string{
		"html": "text/html; charset=utf-8", "json": "application/json", "image": "image/png",
	} {
		r.Get("/probe/"+path, func(w http.ResponseWriter, _ *http.Request) {
			w.Header().Set("Content-Type", kind)
			_, _ = io.WriteString(w, "short")
		})
	}
	return r
}

// targets has a path for every pattern, and the odd ones.
func targets(t *testing.T) []string {
	out := []string{
		"/recipes/7/", "/recipes/7//", "//recipes/7", "/recipes//edit", "/recipes//", "/Recipes/7", "/recipes/7?x=/",
		"/recipes/a%2Fb", "/recipes/a%20b", "/recipes/%C3%A8", "/recipes/%41", "/recipes/a+b", "/recipes/7/nothing",
		"/recipes/7%2Fedit", "/%72ecipes/7", "/recipes/../healthz", "/recipes/./7", "/recipes/7;a=b",
		"/static", "/static/", "/static/a/../b", "/static/a//b", "/settings/", "/settings/nothing", "/settings/app/",
		"/settings/aspetto", "/settings/orari", "/settings/elenchi", "/settings/account", "/settings/sicurezza",
		"/api/v1", "/api/v1/", "/api/v1/nothing", "/api/v1/nothing?key", "/api/v1?key", "/api/v1/?key", "/api/v2?key",
		"/nothing", "/nothing/at/all/",
	}
	for _, route := range routes(t) {
		var parts []string
		for part := range strings.SplitSeq(route[1], "/") {
			switch {
			case strings.HasPrefix(part, "{section:"):
				part = "app"
			case strings.HasPrefix(part, "{"):
				part = "7"
			case part == "*":
				part = "a/b.css"
			}
			parts = append(parts, part)
		}
		target := strings.Join(parts, "/")
		if strings.HasPrefix(target, "/api/v1") {
			out = append(out, target)
			target += "?key"
		}
		out = append(out, target)
	}
	slices.Sort(out)
	return slices.Compact(out)
}

func TestRecording(t *testing.T) {
	h := app(t)
	serve := func(method, target, encoding string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, target, nil)
		if encoding != "" {
			req.Header.Set("Accept-Encoding", encoding)
		}
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		return w
	}

	var got recording
	for _, target := range targets(t) {
		for _, method := range []string{"GET", "HEAD", "POST", "PUT"} {
			w := serve(method, target, "")
			allow := slices.Clone(w.Header()["Allow"])
			slices.Sort(allow)
			body := w.Body.String()
			if method == "HEAD" { // net/http does not send it
				body = ""
			}
			got.Routes = append(got.Routes, strings.Join([]string{
				method, target, http.StatusText(w.Code), strings.Join(slices.Compact(allow), ","), strings.TrimSpace(body),
			}, "\t"))
		}
	}
	for _, path := range []string{"html", "json", "image", "panic"} {
		for _, encoding := range []string{"", "gzip", "gzip, deflate, br, zstd", "deflate", "br", "gzip;q=0", "*"} {
			w := serve("GET", "/probe/"+path, encoding)
			res := response{"/probe/" + path, encoding, w.Code, map[string][]string{}, ""}
			for _, name := range []string{"Content-Encoding", "Content-Type", "Vary", "X-Before"} {
				if v := w.Header()[name]; v != nil {
					res.Headers[strings.ToLower(name)] = v
				}
			}
			body := io.Reader(w.Body)
			if w.Header().Get("Content-Encoding") == "gzip" {
				var err error
				if body, err = gzip.NewReader(body); err != nil {
					t.Fatal(err)
				}
			}
			raw, err := io.ReadAll(body)
			if err != nil {
				t.Fatal(err)
			}
			if w.Header().Get("Content-Encoding") != "deflate" {
				res.Body = string(raw)
			}
			got.Responses = append(got.Responses, res)
		}
	}

	out, err := json.MarshalIndent(got, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	out = append(out, '\n')
	if *update {
		if err := os.WriteFile(golden, out, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	want, err := os.ReadFile(golden)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(out, bytes.ReplaceAll(want, []byte("\r\n"), []byte("\n"))) {
		t.Errorf("chi answers differently from %s: read the difference, then run with -update", golden)
	}
}
