package recipeimport

import (
	"context"
	"errors"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// internalServer stands for a service on the host's network: nothing may reach it.
func internalServer(t *testing.T) (port string, hits *atomic.Int32) {
	t.Helper()
	hits = new(atomic.Int32)
	srv := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { hits.Add(1) }))
	t.Cleanup(srv.Close)
	_, port, _ = net.SplitHostPort(srv.Listener.Addr().String())
	return port, hits
}

func assertRefused(t *testing.T, f *Fetcher, raw string, hits *atomic.Int32) {
	t.Helper()
	if _, err := f.FetchAndParse(testCtx(), raw); !errors.Is(err, ErrInvalidURL) {
		t.Errorf("%q: want ErrInvalidURL, got %v", raw, err)
	}
	if n := hits.Load(); n != 0 {
		t.Errorf("%q: the internal server got %d requests", raw, n)
	}
}

func TestFetchBlocksNonPublicAddresses(t *testing.T) {
	port, hits := internalServer(t)
	for _, raw := range []string{
		"http://100.64.0.1/",
		"http://100.127.255.254/",
		"http://[::ffff:127.0.0.1]:" + port + "/",
		"http://[::ffff:100.64.0.1]/",
		"http://[::ffff:10.0.0.1]/",
		"http://[::%25lo]:" + port + "/",
	} {
		assertRefused(t, NewFetcher(), raw, hits)
	}
}

func TestFetchBlocksRedirectToNonPublicAddress(t *testing.T) {
	port, hits := internalServer(t)
	var redirects atomic.Int32
	public := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		redirects.Add(1)
		http.Redirect(w, r, r.URL.Query().Get("to"), http.StatusFound)
	}))
	defer public.Close()

	targets := []string{
		"http://127.0.0.1:" + port + "/",
		"http://[::ffff:127.0.0.1]:" + port + "/",
		"http://100.64.0.1/",
	}
	for _, to := range targets {
		f := NewFetcher()
		tr := f.HTTP.Transport.(*http.Transport)
		guarded := tr.DialContext
		// Only «public.test» skips the guard: it plays a public site, served locally.
		tr.DialContext = func(ctx context.Context, network, addr string) (net.Conn, error) {
			if strings.HasPrefix(addr, "public.test:") {
				return (&net.Dialer{}).DialContext(ctx, network, public.Listener.Addr().String())
			}
			return guarded(ctx, network, addr)
		}
		assertRefused(t, f, "http://public.test/?to="+to, hits)
	}
	if n := redirects.Load(); int(n) != len(targets) {
		t.Errorf("redirects served: %d, want %d", n, len(targets))
	}
}

// A name whose answer changes between two lookups: public first, loopback after.
// The first fetch is what a check made before connecting gets wrong.
func TestFetchBlocksRebinding(t *testing.T) {
	port, hits := internalServer(t)
	// 192.0.2.1 is a documentation address: allowed, and nobody answers there.
	fakeResolver(t, [4]byte{192, 0, 2, 1}, [4]byte{127, 0, 0, 1})
	raw := "http://rebind.test:" + port + "/"

	ctx, cancel := context.WithTimeout(testCtx(), 300*time.Millisecond)
	defer cancel()
	if _, err := NewFetcher().FetchAndParse(ctx, raw); err == nil {
		t.Error("first fetch: want an error")
	}
	if n := hits.Load(); n != 0 {
		t.Fatalf("first fetch: the internal server got %d requests", n)
	}
	assertRefused(t, NewFetcher(), raw, hits)
}

// fakeResolver replaces the system resolver with a DNS server that gives each
// query for an IPv4 address the next of answers (the last one from then on).
func fakeResolver(t *testing.T, answers ...[4]byte) {
	t.Helper()
	pc, err := net.ListenPacket("udp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	go func() {
		buf := make([]byte, 512)
		for i := 0; ; {
			n, from, err := pc.ReadFrom(buf)
			if err != nil {
				return
			}
			end := 12 // after the header: the name, then type and class
			for end < n && buf[end] != 0 {
				end += int(buf[end]) + 1
			}
			if end += 5; end > n {
				continue
			}
			reply := append([]byte{buf[0], buf[1], 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0}, buf[12:end]...)
			if buf[end-3] == 1 { // type A; other types get no answer
				reply[7] = 1
				ip := answers[min(i, len(answers)-1)]
				i++
				reply = append(reply, 0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 0, 0, 4)
				reply = append(reply, ip[:]...)
			}
			_, _ = pc.WriteTo(reply, from)
		}
	}()
	old := net.DefaultResolver
	net.DefaultResolver = &net.Resolver{PreferGo: true, Dial: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "udp", pc.LocalAddr().String())
	}}
	t.Cleanup(func() {
		net.DefaultResolver = old
		_ = pc.Close()
	})
}
