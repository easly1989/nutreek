package main

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/amon2126/nutreek/internal/app"
	"github.com/amon2126/nutreek/internal/config"
	"github.com/amon2126/nutreek/internal/db"
)

// A password reset removes the provider links, so the repository has to be there
// with mail on and OIDC off too: the reset answered 500 without it.
func TestWireSignInWithMailAndNoOIDC(t *testing.T) {
	store, err := db.Open(filepath.Join(t.TempDir(), "test.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = store.Close() })
	if err := store.Migrate(context.Background()); err != nil {
		t.Fatal(err)
	}
	a := &app.App{}
	cfg := &config.Config{SMTPHost: "localhost", SMTPPort: 25, SMTPFrom: "app@example.test", SMTPTLS: "none"}
	if err := wireSignIn(a, cfg, store.DB); err != nil {
		t.Fatal(err)
	}
	if a.PasswordResets == nil || a.Identities == nil {
		t.Fatalf("PasswordResets = %v, Identities = %v, want both", a.PasswordResets, a.Identities)
	}
	if err := a.Identities.UnlinkAll(context.Background(), 1); err != nil {
		t.Fatal(err)
	}
}
