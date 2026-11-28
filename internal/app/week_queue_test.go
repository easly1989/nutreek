package app

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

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
