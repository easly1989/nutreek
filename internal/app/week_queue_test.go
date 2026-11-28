package app

import (
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

// A refusal to the page's queue is a 422 it can read, not a flash and a redirect it would take
// for a signed-out session.
func TestFlashAndBackQueued(t *testing.T) {
	a := newTestApp(t)
	r := httptest.NewRequest(http.MethodPost, "/meal-items/1/people", nil)
	r.Header.Set("X-Week-Queue", "1")
	w := httptest.NewRecorder()
	a.flashAndBack(w, r, time.Now(), "bad number")
	if w.Code != http.StatusUnprocessableEntity {
		t.Fatalf("got %d, want 422", w.Code)
	}
}

// The page's own queue (week_queue.js) gets 204 and no day; any other request is left to the
// handler.
func TestWeekQueued(t *testing.T) {
	r := httptest.NewRequest(http.MethodPost, "/meal-items/1/delete", nil)
	w := httptest.NewRecorder()
	if weekQueued(w, r) {
		t.Fatal("a request without the header must not be answered")
	}
	r.Header.Set("X-Week-Queue", "1")
	if !weekQueued(w, r) || w.Code != http.StatusNoContent || w.Body.Len() != 0 {
		t.Fatalf("queued: got %d with %d bytes, want an empty 204", w.Code, w.Body.Len())
	}
}
