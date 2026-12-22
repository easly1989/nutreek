// Package escape records how Go's html/template escapes hostile values in every context the app's
// templates use, for the Rust templates to do the same (docs/porting-plan/spikes/askama-escaping.md).
package escape

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"html/template"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"text/template/parse"
)

var undefined = regexp.MustCompile(`function "(\w+)" not defined`)

// parsePage parses the page with the layouts and the partials, as web.NewRenderer does. The
// functions of the app are not needed to know the context of a value: each is a stub.
func parsePage(t *testing.T, page string) *template.Template {
	t.Helper()
	const dir = "../../internal/web/templates/"
	files := []string{page}
	for _, sub := range []string{"layouts", "partials"} {
		more, err := filepath.Glob(dir + sub + "/*.html")
		if err != nil || len(more) == 0 {
			t.Fatalf("no %s: %v", sub, err)
		}
		files = append(files, more...)
	}
	funcs := template.FuncMap{}
	for {
		tpl, err := template.New("root").Funcs(funcs).ParseFiles(files...)
		if err == nil {
			return tpl
		}
		m := undefined.FindStringSubmatch(err.Error())
		if m == nil {
			t.Fatal(err)
		}
		funcs[m[1]] = func(...any) string { return "" }
	}
}

// contexts lists where each chain of escapers is used: html/template adds it to every value.
func contexts(t *testing.T) map[string][]string {
	pages, err := filepath.Glob("../../internal/web/templates/pages/*.html")
	if err != nil || len(pages) == 0 {
		t.Fatalf("no pages: %v", err)
	}
	seen, out := map[string]bool{}, map[string][]string{}
	for _, page := range pages {
		tpl := parsePage(t, page)
		// Executing fails for want of data, but after the escaping.
		_ = tpl.ExecuteTemplate(io.Discard, "layout", nil)
		for _, part := range tpl.Templates() {
			if part.Tree == nil || part.Tree.Root == nil {
				continue
			}
			_ = part.Execute(io.Discard, nil)
			walk(part.Tree.Root, func(n *parse.ActionNode) {
				at, _ := part.Tree.ErrorContext(n)
				if key := at + n.String(); !seen[key] {
					seen[key] = true
					chain := escapers(n)
					out[chain] = append(out[chain], at+" "+n.String())
				}
			})
		}
	}
	return out
}

// escapers names the escapers html/template added to the pipeline.
func escapers(n *parse.ActionNode) string {
	var chain []string
	for _, c := range n.Pipe.Cmds {
		if name, ok := strings.CutPrefix(fmt.Sprint(c.Args[0]), "_html_template_"); ok {
			chain = append(chain, name)
		}
	}
	return strings.Join(chain, " ")
}

func walk(n parse.Node, f func(*parse.ActionNode)) {
	list := func(l *parse.ListNode) {
		if l != nil {
			for _, n := range l.Nodes {
				walk(n, f)
			}
		}
	}
	switch n := n.(type) {
	case *parse.ListNode:
		list(n)
	case *parse.ActionNode:
		if len(n.Pipe.Decl) == 0 {
			f(n)
		}
	case *parse.IfNode:
		list(n.List)
		list(n.ElseList)
	case *parse.RangeNode:
		list(n.List)
		list(n.ElseList)
	case *parse.WithNode:
		list(n.List)
		list(n.ElseList)
	}
}

// fixtures has one place for each way the app's templates escape a value.
var fixtures = []struct{ name, before, after string }{
	{"text", `<p>`, `</p>`},
	{"textarea", `<textarea>`, `</textarea>`},
	{"attribute", `<i title="`, `"></i>`},
	{"url", `<a href="`, `"></a>`},
	{"url_path", `<a href="/x/`, `"></a>`},
	{"url_query", `<a href="/x?q=`, `"></a>`},
	{"style", `<i style="width:`, `"></i>`},
	{"script", `<script>f(`, `)</script>`},
	{"script_json", `<script>f(`, `)</script>`},     // the values are given as JSON
	{"script_attribute", `<i data-one="`, `"></i>`}, // data-on... is an event handler to html/template
	{"script_string", `<script>f("`, `")</script>`},
}

var hostile = []string{
	"", "plain", "33.5", "#12ab9f", "caffè 🍝", "<script>alert(1)</script>", `"><img src=x onerror=alert(1)>`,
	`' onmouseover='alert(1)`, "javascript:alert(1)", "JaVaScRiPt:alert(1)", " javascript:alert(1)", "java\tscript:alert(1)",
	"data:text/html,<b>x</b>", "vbscript:x", "x:y", "a/b:c", "//evil.example/x", "HTTPS://example.com/a b?x=1&y=è#f",
	"mailto:a@example.com", "/recipes?q=a&b=%2f%zz%", "../../admin?x#y", "</script><!--", `\"; alert(1)//`, "`${alert(1)}`",
	"a\nb\r\tc\v\f\b\x7f", "a\x00b", "\u2028\u2029", "1+1=2 & 3", "&amp; &#34;", "100%", "expression(alert(1))", "EXPression",
	"-moz-binding", "mozbinding", "-moz-bind-ing", "ex pression", "e.x.p.r.e.s.s.i.o.n", "e_xpression", "éxpressioné", "expèression", "red;background:url(x)", "a--b", "/* x */", "url(x)", "[a]{b}@c!$*,()~_-.",
}

type fixture struct {
	Escapers string      `json:"escapers"`
	Cases    [][2]string `json:"cases"` // the value, and what html/template writes for it
}

var update = flag.Bool("update", false, "write the vectors again")

// The vectors of rust/crates/nutreek-web/tests/escape.rs are current, and cover every way the
// app's templates escape a value.
func TestEscapeVectors(t *testing.T) {
	want, covered := map[string]fixture{}, map[string]bool{}
	for _, f := range fixtures {
		tpl := template.Must(template.New("").Parse(f.before + "{{.}}" + f.after))
		values := hostile
		if f.name == "script_string" { // the app only writes an id there
			values = []string{"42", "-42", "0"}
		}
		if f.name == "script_json" {
			values = []string{"0", "-3", "2.5", "true", "false", "null", "[1,2]", `{"a":1}`, `"a"`}
		}
		var got fixture
		for _, v := range values {
			var b strings.Builder
			var value any = v
			if f.name == "script_json" {
				if err := json.Unmarshal([]byte(v), &value); err != nil {
					t.Fatal(err)
				}
			}
			if err := tpl.Execute(&b, value); err != nil {
				t.Fatal(err)
			}
			out := strings.TrimSuffix(strings.TrimPrefix(b.String(), f.before), f.after)
			got.Cases = append(got.Cases, [2]string{v, out})
		}
		walk(tpl.Tree.Root, func(n *parse.ActionNode) { got.Escapers = escapers(n) })
		want[f.name], covered[got.Escapers] = got, true
	}
	for chain, places := range contexts(t) {
		t.Logf("%5d values through %q", len(places), chain)
		if !covered[chain] {
			t.Errorf("no fixture is escaped with %q, as %s is", chain, places[0])
		}
		if chain == "jsstrescaper" { // Rust has no filter for text there
			for _, place := range places {
				if !strings.HasPrefix(place, "recipe_edit.html:") || !strings.Contains(place, "{{.Recipe.ID |") {
					t.Errorf("a value in quotes in a script that is not known to be an integer: %s", place)
				}
			}
		}
	}

	var b bytes.Buffer
	e := json.NewEncoder(&b)
	e.SetIndent("", " ")
	e.SetEscapeHTML(false)
	if err := e.Encode(want); err != nil {
		t.Fatal(err)
	}
	const file = "../../rust/crates/nutreek-web/tests/escape.json"
	if *update {
		if err := os.WriteFile(file, b.Bytes(), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	old, err := os.ReadFile(file)
	if err != nil || !bytes.Equal(bytes.ReplaceAll(old, []byte("\r\n"), []byte("\n")), b.Bytes()) {
		t.Errorf("%s is stale (%v): go test ./oracle/escape -update", file, err)
	}
}
