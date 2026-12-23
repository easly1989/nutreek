// Command gen writes golden vectors from the Go domain code: one JSONL file per function,
// floats as IEEE-754 bit patterns, the same bytes for the same --seed and --n.
package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"hash/fnv"
	"log"
	"math"
	"math/rand/v2"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"runtime/debug"
	"time"
)

type obj = map[string]any

type gen struct {
	seed  uint64
	n     int // random cases per function, after the hand-written ones
	r     *rand.Rand
	files map[string]*bytes.Buffer
}

// fn starts a function's vectors. Its random stream depends only on the seed and the name,
// so adding a function does not change the others.
func (g *gen) fn(name string) func(in obj, out, errClass any) {
	h := fnv.New64a()
	_, _ = h.Write([]byte(name))
	g.r = rand.New(rand.NewPCG(g.seed, h.Sum64()))
	buf := &bytes.Buffer{}
	g.files[name] = buf
	e := json.NewEncoder(buf)
	e.SetEscapeHTML(false)
	return func(in obj, out, errClass any) {
		if err := e.Encode(obj{"fn": name, "in": encode(in), "out": encode(out), "err": errClass}); err != nil {
			log.Fatalf("%s: %v", name, err)
		}
	}
}

// encode turns a value into what encoding/json writes with sorted keys: floats as
// Float64bits hex, times as RFC 3339, structs as objects keyed by Go field name, without
// the fields that are nil, "" or the zero time. A zero struct is written: IsZero would
// take -0.0 inside it for 0.
func encode(v any) any { return enc(reflect.ValueOf(v)) }

func enc(v reflect.Value) any {
	if !v.IsValid() {
		return nil
	}
	if t, ok := v.Interface().(time.Time); ok {
		return t.Format(time.RFC3339Nano)
	}
	switch v.Kind() {
	case reflect.Float64:
		return fmt.Sprintf("0x%016x", math.Float64bits(v.Float()))
	case reflect.Pointer, reflect.Interface:
		if v.IsNil() {
			return nil
		}
		return enc(v.Elem())
	case reflect.Slice, reflect.Array:
		out := make([]any, v.Len())
		for i := range out {
			out[i] = enc(v.Index(i))
		}
		return out
	case reflect.Map:
		out := obj{}
		for it := v.MapRange(); it.Next(); {
			out[fmt.Sprint(it.Key().Interface())] = enc(it.Value())
		}
		return out
	case reflect.Struct:
		out := obj{}
		fields(v, out)
		return out
	}
	return v.Interface()
}

func fields(v reflect.Value, out obj) {
	for i := range v.NumField() {
		f, val := v.Type().Field(i), v.Field(i)
		switch {
		case !f.IsExported():
		case f.Anonymous:
			fields(val, out)
		default:
			switch val.Kind() {
			case reflect.Pointer, reflect.Slice, reflect.Map, reflect.String:
				if val.IsZero() {
					continue
				}
			}
			if t, ok := val.Interface().(time.Time); ok && t.IsZero() {
				continue
			}
			out[f.Name] = enc(val)
		}
	}
}

// ---- random inputs ----

var specials = []float64{0, math.Copysign(0, -1), -1, 0.5, 1e-9, 5e-324, 1e308, math.NaN(), math.Inf(1), math.Inf(-1)}

func pick[T any](g *gen, s []T) T { return s[g.r.IntN(len(s))] }

// f is a number in [lo,hi), often a round one as a person would type it.
func (g *gen) f(lo, hi float64) float64 {
	v := lo + g.r.Float64()*(hi-lo)
	switch g.r.IntN(3) {
	case 0:
		return math.Round(v)
	case 1:
		return math.Round(v*10) / 10
	}
	return v
}

// x is f with, now and then, a value nobody should type.
func (g *gen) x(lo, hi float64) float64 {
	if g.r.IntN(20) == 0 {
		return pick(g, specials)
	}
	return g.f(lo, hi)
}

func ptr[T any](v T) *T { return &v }

func generate(seed uint64, n int) (map[string]*bytes.Buffer, error) {
	g := &gen{seed: seed, n: n, files: map[string]*bytes.Buffer{}}
	g.macros()
	g.profile()
	g.tdee()
	g.planner()
	g.household()
	g.off()
	g.ssrf()
	g.i18n()
	if err := g.formats(); err != nil {
		return nil, err
	}
	if err := g.parsers(); err != nil {
		return nil, err
	}
	if err := g.semver(); err != nil {
		return nil, err
	}
	if err := g.premium(); err != nil {
		return nil, err
	}
	g.rules()
	if err := g.database(); err != nil {
		return nil, err
	}
	return g.files, nil
}

// goamd64 is the level this binary was built for, "" when the build did not record it.
func goamd64() string {
	info, ok := debug.ReadBuildInfo()
	if !ok {
		return ""
	}
	for _, s := range info.Settings {
		if s.Key == "GOAMD64" {
			return s.Value
		}
	}
	return ""
}

func main() {
	seed := flag.Uint64("seed", 1, "seed of the random cases")
	out := flag.String("out", "", "output directory (required)")
	n := flag.Int("n", 1000, "random cases per function")
	flag.Parse()
	if *out == "" {
		log.Fatal("--out is required")
	}
	// The oracle is amd64 at the default level (doc 05 s6.1): others may fuse x*y+z.
	if level := goamd64(); runtime.GOARCH != "amd64" || level != "v1" {
		log.Fatalf("vectors must be generated with GOARCH=amd64 GOAMD64=v1, not %s %q", runtime.GOARCH, level)
	}
	files, err := generate(*seed, *n)
	if err != nil {
		log.Fatal(err)
	}
	if err := os.MkdirAll(*out, 0o755); err != nil {
		log.Fatal(err)
	}
	for name, buf := range files {
		if err := os.WriteFile(filepath.Join(*out, name+".jsonl"), buf.Bytes(), 0o644); err != nil {
			log.Fatal(err)
		}
	}
	log.Printf("%d functions written to %s", len(files), *out)
}
