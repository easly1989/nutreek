package web

import (
	"io/fs"
	"os"
	"regexp"
	"strings"
	"testing"
)

// A list dragged by dnd.js posts outside any form: without data-csrf on the
// list itself the server answers 403 and the new order is lost.
func TestSortableListsCarryCSRF(t *testing.T) {
	action := regexp.MustCompile(`\{\{.*?\}\}`)
	tag := regexp.MustCompile(`<[a-z]+(?:[^<>"]|"[^"]*")*>`)
	found := 0
	root := os.DirFS("templates")
	err := fs.WalkDir(root, ".", func(path string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return err
		}
		src, err := fs.ReadFile(root, path)
		if err != nil {
			return err
		}
		for _, el := range tag.FindAllString(action.ReplaceAllString(string(src), "x"), -1) {
			if !strings.Contains(el, "data-sortable=") {
				continue
			}
			found++
			if !strings.Contains(el, `data-csrf="x"`) { // "x" stands for a template action
				t.Errorf("%s: sortable list without a CSRF token: %s", path, el)
			}
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if want := 4; found != want { // items, slots, shop, sources
		t.Errorf("found %d sortable lists, want %d: update the count or the tag pattern", found, want)
	}
}
