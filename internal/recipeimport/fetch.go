package recipeimport

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/amon2126/nutreek/internal/notify"
)

// DefaultTimeout limits the page fetch to 10s (the user waits inline).
const DefaultTimeout = 10 * time.Second

// maxBodyBytes limits the body read to 5 MB: more than enough for any recipe
// page, and it protects against huge responses.
const maxBodyBytes = 5 << 20

// userAgent identifies Nutreek; some sites reject requests without a UA.
const userAgent = "NutreekRecipeImporter/1.0 (+https://github.com/easly1989/nutreek)"

// ErrInvalidURL means a scheme other than http/https or a non-public host.
var ErrInvalidURL = errors.New("URL non valido: usa http(s) verso un sito pubblico")

// Fetcher downloads and parses a recipe from a URL. It exposes Parse via
// FetchAndParse so the caller does not handle the HTTP directly.
type Fetcher struct {
	HTTP *http.Client
}

// NewFetcher builds a Fetcher with a sane timeout and SSRF protection: the same
// client as web push and the store plugins, which checks every address it dials
// (so redirects too) and uses no proxy. Unlike them it follows a few redirects.
func NewFetcher() *Fetcher {
	c := notify.SafeClient(DefaultTimeout)
	c.Transport.(*http.Transport).ForceAttemptHTTP2 = true
	c.CheckRedirect = func(req *http.Request, via []*http.Request) error {
		if len(via) >= 5 {
			return errors.New("troppi redirect")
		}
		return validateURL(req.URL)
	}
	return &Fetcher{HTTP: c}
}

// FetchAndParse downloads the page and extracts the structured recipe.
func (f *Fetcher) FetchAndParse(ctx context.Context, rawURL string) (*ParsedRecipe, error) {
	u, err := url.Parse(strings.TrimSpace(rawURL))
	if err != nil {
		return nil, ErrInvalidURL
	}
	if err := validateURL(u); err != nil {
		return nil, err
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u.String(), nil)
	if err != nil {
		return nil, fmt.Errorf("build request: %w", err)
	}
	req.Header.Set("User-Agent", userAgent)
	req.Header.Set("Accept", "text/html,application/xhtml+xml")

	defer f.HTTP.CloseIdleConnections() // a Fetcher lives for one import
	resp, err := f.HTTP.Do(req)
	if errors.Is(err, notify.ErrNotPublic) {
		return nil, fmt.Errorf("%w: %w", ErrInvalidURL, err)
	}
	if err != nil {
		return nil, fmt.Errorf("fetch pagina: %w", err)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("la pagina ha risposto %d", resp.StatusCode)
	}

	body, err := io.ReadAll(io.LimitReader(resp.Body, maxBodyBytes))
	if err != nil {
		return nil, fmt.Errorf("lettura body: %w", err)
	}
	return Parse(body)
}

// validateURL accepts only http/https URLs with a host. Whether the address is
// public is checked when connecting, on the address actually dialled.
func validateURL(u *url.URL) error {
	if (u.Scheme != "http" && u.Scheme != "https") || u.Hostname() == "" {
		return ErrInvalidURL
	}
	return nil
}
