package app

import (
	"context"
	"encoding/json"
	"errors"
	"math"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
)

// shoppingListData is the view model passed to shopping_list.html.
type shoppingListData struct {
	authPageData
	List      *domain.ShoppingListFull
	View      shoppingView
	CanUndo   bool           // a merge was just made: the toast offers to undo it
	Past      []copyListView // items added by hand to past lists, to copy here
	Check     bool           // the check before shopping (#235) instead of the list
	WeekStart string         // YYYY-MM-DD
	WeekCount int
	NextWeek  string
	PrevWeek  string
	// PricesNotice: the prices on the list are indicative (#277) and the user has not
	// closed the notice, for good or for this visit.
	PricesNotice bool
}

// shoppingUserItemView enriches ShoppingUserItem with the "duplicate" flag:
// true when the description matches (case-insensitive) the name of an auto
// ingredient in the list.
type shoppingUserItemView struct {
	Item      domain.ShoppingUserItem
	Duplicate bool
}

// parseShoppingWeek normalizes the `week` param (default = next Monday) and
// `weeks` (1..4, default 1).
func parseShoppingWeek(r *http.Request) (time.Time, int) {
	weekStart := nextMonday(time.Now())
	if v := strings.TrimSpace(r.URL.Query().Get("week")); v != "" {
		if t, err := time.Parse("2006-01-02", v); err == nil {
			weekStart = db.MondayOf(t)
		}
	}
	if v := strings.TrimSpace(r.PostFormValue("week")); v != "" {
		if t, err := time.Parse("2006-01-02", v); err == nil {
			weekStart = db.MondayOf(t)
		}
	}
	weeks := 1
	for _, v := range []string{r.URL.Query().Get("weeks"), r.PostFormValue("weeks")} {
		if n, err := strconv.Atoi(strings.TrimSpace(v)); err == nil && n >= 1 && n <= 4 {
			weeks = n
		}
	}
	return weekStart, weeks
}

// nextMonday returns the Monday of the current or next week.
// When today is Monday it stays today.
func nextMonday(t time.Time) time.Time {
	m := db.MondayOf(t)
	// When today is in the same week as the computed Monday, that is fine.
	return m
}

// handleShoppingList GET /shopping-list?week=YYYY-MM-DD&weeks=N
func (a *App) handleShoppingList(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	weekStart, weeks := parseShoppingWeek(r)
	// Links to a list name no count, and the page's own refresh may carry an old one:
	// both keep the list's count, only the selector changes it.
	if r.URL.Query().Get("weeks") == "" || r.Header.Get("X-Shop-Refresh") != "" {
		weeks = 0
	}
	list, err := a.ShoppingLists.GetOrCreateList(r.Context(), user.ID, weekStart, weeks)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	weeks = list.WeekCount
	// When the list has no auto items yet, generate it on demand on the first
	// load. Also when the user changes the weeks dropdown.
	full, err := a.ShoppingLists.LoadFull(r.Context(), list.ID, user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	if len(full.Items) == 0 || list.Resized {
		if err := a.ShoppingLists.Generate(r.Context(), list.ID, user.ID); err != nil {
			a.serverError(w, r, err)
			return
		}
		full, err = a.ShoppingLists.LoadFull(r.Context(), list.ID, user.ID)
		if err != nil {
			a.serverError(w, r, err)
			return
		}
	}
	// Compute the duplicate flags: a user item whose description matches
	// (case-insensitive) the name of an auto item in the list.
	autoNames := make(map[string]bool, len(full.Items))
	for _, it := range full.Items {
		if it.Ingredient != nil {
			autoNames[strings.ToLower(strings.TrimSpace(it.Ingredient.Name))] = true
		}
	}
	userViews := make([]shoppingUserItemView, 0, len(full.UserItems))
	for _, ui := range full.UserItems {
		userViews = append(userViews, shoppingUserItemView{
			Item:      ui,
			Duplicate: autoNames[strings.ToLower(strings.TrimSpace(ui.Description))],
		})
	}

	ingIDs := make([]int64, 0, len(full.Items))
	for _, it := range full.Items {
		ingIDs = append(ingIDs, it.IngredientID)
	}
	cats, err := a.Categories.CategoriesForIngredients(r.Context(), user.ID, ingIDs)
	if err != nil {
		a.serverError(w, r, err)
		return
	}

	grouping, err := a.Users.ShoppingGrouping(r.Context(), user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	usage, err := a.ShoppingLists.IngredientUsage(r.Context(), user.ID, ingIDs)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	past, err := a.ShoppingLists.PastManualLists(r.Context(), user.ID, weekStart, copyListsMax)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	people, err := a.Household.List(r.Context(), user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	shares, err := a.ShoppingLists.Shares(r.Context(), list.ID, user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	var links map[int64]db.StoreLink
	notice := false
	if a.StorePlugins != nil {
		if links, err = a.StorePlugins.Links(r.Context(), user.ID, ingIDs); err != nil {
			a.serverError(w, r, err)
			return
		}
		hidden, herr := a.StorePlugins.PricesNoticeHidden(r.Context(), user.ID)
		if herr != nil {
			a.serverError(w, r, herr)
			return
		}
		notice = !hidden && !a.Sessions.GetBool(r.Context(), sessionKeyPricesNoticeClosed)
	}
	data := shoppingListData{
		authPageData: a.baseData(r),
		List:         full,
		Past:         pastCopyLists(past, full.UserItems),
		Check:        r.URL.Query().Get("check") == "1",
		View:         buildShoppingView(full.Items, userViews, cats, grouping, full.Order).withSimilar(full.Dismissed, usage).withShares(people, user.DisplayName, shares).withPrices(links),
		CanUndo:      r.Header.Get("X-Shop-Refresh") == "" && a.showMergeToast(r, list.ID), // the page's own refresh must not use up the toast
		WeekStart:    weekStart.Format("2006-01-02"),
		WeekCount:    weeks,
		PrevWeek:     weekStart.AddDate(0, 0, -7).Format("2006-01-02"),
		NextWeek:     weekStart.AddDate(0, 0, 7).Format("2006-01-02"),
	}
	data.PricesNotice = notice && data.View.Prices.Any
	// The page's own refresh asks for the list alone: the rest of the page has not changed.
	render := func() error { return a.Render.Render(w, r, http.StatusOK, "shopping_list", data) }
	if r.Header.Get("X-Shop-Refresh") != "" {
		render = func() error { return a.Render.RenderPartial(w, r, http.StatusOK, "shopping_list", "shop_list", data) }
	}
	if err := render(); err != nil {
		a.serverError(w, r, err)
	}
}

// handleShoppingGrouping POST /shopping-list/grouping
// Body: group (none or category). Saves how the user wants every shopping list
// grouped and goes back to the list.
func (a *App) handleShoppingGrouping(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	if err := a.Users.SetShoppingGrouping(r.Context(), user.ID, r.PostFormValue("group")); err != nil {
		if errors.Is(err, db.ErrShoppingGroupInvalid) {
			http.Error(w, a.t(r, "shopping.group_invalid"), http.StatusBadRequest)
			return
		}
		a.serverError(w, r, err)
		return
	}
	http.Redirect(w, r, shoppingListURL(r), http.StatusSeeOther)
}

// handleShoppingOrder POST /shopping-list/{id}/order
// Body: ids, the row keys the user dragged into order, comma separated. It
// saves the order and answers 204: the page already shows it.
func (a *App) handleShoppingOrder(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	listID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	keys := strings.Split(r.PostFormValue("ids"), ",")
	if len(keys) > 2000 {
		http.Error(w, a.t(r, "week.error.invalid_ids"), http.StatusBadRequest)
		return
	}
	if err := a.ShoppingLists.SaveOrder(r.Context(), listID, user.ID, keys); err != nil {
		if errors.Is(err, db.ErrShoppingListNotFound) {
			a.notFound(w, r)
			return
		}
		a.serverError(w, r, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// handleShoppingMerge POST /shopping-list/{id}/merge
// Body: keep, drop (row keys). Merges two similar rows of the list.
func (a *App) handleShoppingMerge(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	listID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	undo, err := a.ShoppingLists.MergeRows(r.Context(), listID, user.ID, r.PostFormValue("keep"), r.PostFormValue("drop"))
	switch {
	case err == nil:
		a.rememberMergeUndo(r, undo)
		http.Redirect(w, r, shoppingListURL(r), http.StatusSeeOther)
	case errors.Is(err, db.ErrShoppingListNotFound):
		a.notFound(w, r)
	case errors.Is(err, db.ErrShoppingMergeInvalid):
		a.shoppingFlashBack(w, r, shoppingListURL(r), "shopping.flash.merge_invalid")
	default:
		a.serverError(w, r, err)
	}
}

// mergeUndoKey is the session key of the last merge, kept for a few minutes so
// it can be undone from the toast.
const mergeUndoKey = "shop_merge_undo"

type mergeUndoState struct {
	Undo  *db.MergeUndo
	At    int64
	Shown bool // the toast has been shown once: it does not come back after other actions
}

// rememberMergeUndo keeps what a merge changed in the session.
func (a *App) rememberMergeUndo(r *http.Request, undo *db.MergeUndo) {
	if undo == nil {
		return
	}
	b, err := json.Marshal(mergeUndoState{Undo: undo, At: time.Now().Unix()})
	if err != nil {
		return
	}
	a.Sessions.Put(r.Context(), mergeUndoKey, string(b))
}

// pendingMergeUndo is the merge of this list that can still be undone: the
// last one, made less than three minutes ago.
func (a *App) pendingMergeUndo(r *http.Request, listID int64) (*db.MergeUndo, mergeUndoState) {
	raw := a.Sessions.GetString(r.Context(), mergeUndoKey)
	if raw == "" {
		return nil, mergeUndoState{}
	}
	var st mergeUndoState
	if json.Unmarshal([]byte(raw), &st) != nil || st.Undo == nil || st.Undo.ListID != listID || time.Since(time.Unix(st.At, 0)) > 3*time.Minute {
		return nil, mergeUndoState{}
	}
	return st.Undo, st
}

// showMergeToast says whether the page offers the undo toast now: once, on the
// first page that follows the merge.
func (a *App) showMergeToast(r *http.Request, listID int64) bool {
	undo, st := a.pendingMergeUndo(r, listID)
	if undo == nil || st.Shown {
		return false
	}
	st.Shown = true
	if b, err := json.Marshal(st); err == nil {
		a.Sessions.Put(r.Context(), mergeUndoKey, string(b))
	}
	return true
}

// handleShoppingMergeUndo POST /shopping-list/{id}/merge/undo
// Puts back the last merge of the list (the toast's «Undo»).
func (a *App) handleShoppingMergeUndo(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	listID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	undo, _ := a.pendingMergeUndo(r, listID)
	if undo == nil {
		a.shoppingFlashBack(w, r, shoppingListURL(r), "shopping.flash.undo_invalid")
		return
	}
	switch err := a.ShoppingLists.UndoMerge(r.Context(), listID, user.ID, undo); {
	case err == nil:
		a.Sessions.Remove(r.Context(), mergeUndoKey)
		http.Redirect(w, r, shoppingListURL(r), http.StatusSeeOther)
	case errors.Is(err, db.ErrShoppingListNotFound):
		a.notFound(w, r)
	case errors.Is(err, db.ErrShoppingMergeInvalid):
		a.shoppingFlashBack(w, r, shoppingListURL(r), "shopping.flash.undo_invalid")
	default:
		a.serverError(w, r, err)
	}
}

// handleShoppingSimilarDismiss POST /shopping-list/{id}/similar/dismiss
// Body: a, b (row keys). Keeps two similar rows apart: they are not offered again.
func (a *App) handleShoppingSimilarDismiss(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	listID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	switch err := a.ShoppingLists.DismissSimilar(r.Context(), listID, user.ID, r.PostFormValue("a"), r.PostFormValue("b")); {
	case err == nil:
		http.Redirect(w, r, shoppingListURL(r), http.StatusSeeOther)
	case errors.Is(err, db.ErrShoppingListNotFound):
		a.notFound(w, r)
	case errors.Is(err, db.ErrShoppingMergeInvalid):
		http.Error(w, a.t(r, "week.error.invalid_ids"), http.StatusBadRequest)
	default:
		a.serverError(w, r, err)
	}
}

// handleAddShoppingUserItem POST /shopping-list/{id}/user-items
// Body: description, quantity_text. Adds a manual item.
// HX-Request: the redirect to the list is followed by htmx, which swaps #shop-list;
// an error leaves a flash and reloads the page (shoppingFlashBack).
func (a *App) handleAddShoppingUserItem(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	listID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	desc := strings.TrimSpace(r.PostFormValue("description"))
	qty, ok := parseShoppingQuantity(r.PostFormValue("quantity"))
	unit := r.PostFormValue("unit")
	if unit != "pz" && unit != "ml" {
		unit = "g"
	}
	back := shoppingListURL(r)
	if !ok {
		a.shoppingFlashBack(w, r, back, "shopping.flash.quantity_invalid")
		return
	}
	if desc == "" {
		a.shoppingFlashBack(w, r, back, "shopping.flash.description_required")
		return
	}
	if !withinLen(desc, MaxNameLen) {
		a.shoppingFlashBack(w, r, back, "shopping.flash.description_too_long")
		return
	}
	// The queue of the page sends a client id (cid): a request it sends again, because the first
	// answer came late, must not add the item twice (an item that repeats one from the meals adds
	// to its quantity).
	cid := r.PostFormValue("cid")
	if len(cid) > 64 {
		http.Error(w, "cid too long", http.StatusBadRequest)
		return
	}
	if cid != "" && !shopAddsSeen.claim(user.ID, cid) {
		shoppingDone(w, r, back)
		return
	}
	if _, err := a.ShoppingLists.AddManualItem(r.Context(), listID, user.ID, desc, qty, unit); err != nil {
		if cid != "" {
			shopAddsSeen.release(user.ID, cid)
		}
		if errors.Is(err, db.ErrShoppingListNotFound) {
			a.notFound(w, r)
			return
		}
		a.serverError(w, r, err)
		return
	}
	shoppingDone(w, r, back)
}

// shoppingFlashBack leaves a flash message and sends the user back to the
// list. An htmx request gets HX-Redirect, so the whole page loads and shows
// the message; the swap that follows a success only takes #shop-list.
func (a *App) shoppingFlashBack(w http.ResponseWriter, r *http.Request, back, key string) {
	if r.Header.Get("X-Shop-Queue") != "" { // the queue sent a value the form would have refused: nothing to flash, the change is dropped
		http.Error(w, key, http.StatusBadRequest)
		return
	}
	a.Sessions.Put(r.Context(), "flash", key)
	if r.Header.Get("HX-Request") == "true" {
		w.Header().Set("HX-Redirect", back)
		w.WriteHeader(http.StatusNoContent)
		return
	}
	http.Redirect(w, r, back, http.StatusSeeOther)
}

// parseShoppingQuantity reads an optional positive number (comma or dot).
// Empty is valid and means 0 (no quantity).
func parseShoppingQuantity(raw string) (float64, bool) {
	raw = strings.ReplaceAll(strings.TrimSpace(raw), ",", ".")
	if raw == "" {
		return 0, true
	}
	q, err := strconv.ParseFloat(raw, 64)
	if err != nil || math.IsNaN(q) || math.IsInf(q, 0) || q <= 0 || q > 100000 {
		return 0, false
	}
	return q, true
}

// handleShoppingItemQuantity POST /shopping-list/items/{id}/quantity
// Body: quantity, qty_unit (g, ml or pz). Corrects the quantity computed from
// the meals; pieces are turned into the ingredient's unit.
func (a *App) handleShoppingItemQuantity(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	itemID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	back := shoppingListURL(r)
	qty, ok := parseShoppingQuantity(r.PostFormValue("quantity"))
	if !ok || qty == 0 {
		a.shoppingFlashBack(w, r, back, "shopping.flash.quantity_invalid")
		return
	}
	if err := a.ShoppingLists.UpdateItemQuantity(r.Context(), itemID, user.ID, qty, shoppingUnit(r.PostFormValue("qty_unit"))); err != nil {
		switch {
		case errors.Is(err, db.ErrShoppingItemNotFound):
			http.Error(w, a.t(r, "shopping.item_not_found"), http.StatusNotFound)
		case errors.Is(err, db.ErrShoppingQuantityInvalid):
			a.shoppingFlashBack(w, r, back, "shopping.flash.quantity_invalid")
		default:
			a.serverError(w, r, err)
		}
		return
	}
	shoppingDone(w, r, back)
}

// shoppingUnit keeps a unit the list knows (g, ml or pz) and reads anything
// else as grams.
func shoppingUnit(u string) string {
	if u == "pz" || u == "ml" {
		return u
	}
	return "g"
}

// handleShoppingUserItemEdit POST /shopping-list/user-items/{id}/edit
// Body: description, quantity, qty_unit; or quantity_text for an item whose
// quantity is free text. Changes an item added by hand.
func (a *App) handleShoppingUserItemEdit(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	itemID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	back := shoppingListURL(r)
	desc := strings.TrimSpace(r.PostFormValue("description"))
	if desc == "" {
		a.shoppingFlashBack(w, r, back, "shopping.flash.description_required")
		return
	}
	if !withinLen(desc, MaxNameLen) {
		a.shoppingFlashBack(w, r, back, "shopping.flash.description_too_long")
		return
	}
	var (
		qty      float64
		unit     string
		freeText string
	)
	if r.PostForm.Has("quantity_text") {
		freeText = strings.TrimSpace(r.PostFormValue("quantity_text"))
		if !withinLen(freeText, MaxNameLen) {
			a.shoppingFlashBack(w, r, back, "shopping.flash.description_too_long")
			return
		}
	} else {
		var ok bool
		if qty, ok = parseShoppingQuantity(r.PostFormValue("quantity")); !ok {
			a.shoppingFlashBack(w, r, back, "shopping.flash.quantity_invalid")
			return
		}
		unit = shoppingUnit(r.PostFormValue("qty_unit"))
	}
	if err := a.ShoppingLists.UpdateUserItem(r.Context(), itemID, user.ID, desc, qty, unit, freeText); err != nil {
		if errors.Is(err, db.ErrShoppingItemNotFound) {
			http.Error(w, a.t(r, "shopping.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	shoppingDone(w, r, back)
}

// handleToggleShoppingUserItem POST /shopping-list/user-items/{id}/toggle
func (a *App) handleToggleShoppingUserItem(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	itemID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	if err := a.shoppingCheck(r, func() error { return a.ShoppingLists.ToggleUserItem(r.Context(), itemID, user.ID) },
		func(on bool) error { return a.ShoppingLists.SetUserItemChecked(r.Context(), itemID, user.ID, on) }); err != nil {
		if errors.Is(err, errShoppingCheckInvalid) {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		if errors.Is(err, db.ErrShoppingItemNotFound) {
			http.Error(w, a.t(r, "shopping.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	shoppingCheckDone(w, r)
}

// handleRemoveShoppingUserItem POST /shopping-list/user-items/{id}/delete
func (a *App) handleRemoveShoppingUserItem(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	itemID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	if err := a.ShoppingLists.RemoveUserItem(r.Context(), itemID, user.ID); err != nil {
		if errors.Is(err, db.ErrShoppingItemNotFound) {
			http.Error(w, a.t(r, "shopping.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	shoppingCheckDone(w, r)
}

// handleShoppingGenerate POST /shopping-list/generate?week=YYYY-MM-DD&weeks=N
func (a *App) handleShoppingGenerate(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	weekStart, weeks := parseShoppingWeek(r)
	list, err := a.ShoppingLists.GetOrCreateList(r.Context(), user.ID, weekStart, weeks)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	if err := a.ShoppingLists.Generate(r.Context(), list.ID, user.ID); err != nil {
		a.serverError(w, r, err)
		return
	}
	a.Sessions.Put(r.Context(), "flash", "shopping.flash.regenerated")
	http.Redirect(w, r, shoppingListURL(r), http.StatusSeeOther)
}

// handleShoppingToggle POST /shopping-list/items/{id}/toggle
// Always goes back to the list: the checked item changes group and the
// progress changes, so HTMX follows the redirect and takes its list (hx-select).
func (a *App) handleShoppingToggle(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	itemID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	if err := a.shoppingCheck(r, func() error { return a.ShoppingLists.ToggleItem(r.Context(), itemID, user.ID) },
		func(on bool) error { return a.ShoppingLists.SetItemChecked(r.Context(), itemID, user.ID, on) }); err != nil {
		if errors.Is(err, errShoppingCheckInvalid) {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		if errors.Is(err, db.ErrShoppingItemNotFound) {
			http.Error(w, a.t(r, "shopping.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	shoppingCheckDone(w, r)
}

// shoppingCheck runs the change of a tick: with a «checked» field (0 or 1) it sets the
// state, which a repeated request leaves as it is; without one it flips it, as the
// form of a browser without scripts does.
func (a *App) shoppingCheck(r *http.Request, toggle func() error, set func(bool) error) error {
	switch r.PostFormValue("checked") {
	case "1":
		return set(true)
	case "0":
		return set(false)
	case "":
		return toggle()
	}
	return errShoppingCheckInvalid
}

// errShoppingCheckInvalid is a «checked» field that is neither 0 nor 1: refused, not read as a flip.
var errShoppingCheckInvalid = errors.New("shopping: checked must be 0 or 1")

// shoppingCheckDone answers a change of the list. The page's queue (shop_queue.js) sends
// the header and takes the list itself afterwards, so it gets no redirect to follow.
func shoppingCheckDone(w http.ResponseWriter, r *http.Request) {
	shoppingDone(w, r, shoppingListURL(r))
}

func shoppingDone(w http.ResponseWriter, r *http.Request, back string) {
	if r.Header.Get("X-Shop-Queue") != "" {
		w.WriteHeader(http.StatusNoContent)
		return
	}
	http.Redirect(w, r, back, http.StatusSeeOther)
}

// shoppingItemAction runs one change on an item of the user's list and goes
// back to the list: the ignore toggles of the swipe and the buttons.
func (a *App) shoppingItemAction(w http.ResponseWriter, r *http.Request, toggle func(ctx context.Context, itemID, userID int64) error, set func(ctx context.Context, itemID, userID int64, on bool) error) {
	user := userFromContext(r.Context())
	itemID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	// «ignored» (0 or 1) sets the state, which a repeated request leaves as it is; without it the state flips.
	do := func() error { return toggle(r.Context(), itemID, user.ID) }
	switch r.PostFormValue("ignored") {
	case "1":
		do = func() error { return set(r.Context(), itemID, user.ID, true) }
	case "0":
		do = func() error { return set(r.Context(), itemID, user.ID, false) }
	case "":
	default:
		http.Error(w, "ignored must be 0 or 1", http.StatusBadRequest)
		return
	}
	if err := do(); err != nil {
		if errors.Is(err, db.ErrShoppingItemNotFound) {
			http.Error(w, a.t(r, "shopping.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	shoppingCheckDone(w, r)
}

// handleShoppingIgnore POST /shopping-list/items/{id}/ignore
func (a *App) handleShoppingIgnore(w http.ResponseWriter, r *http.Request) {
	a.shoppingItemAction(w, r, a.ShoppingLists.ToggleItemIgnored, a.ShoppingLists.SetItemIgnored)
}

// handleShoppingUserItemIgnore POST /shopping-list/user-items/{id}/ignore
func (a *App) handleShoppingUserItemIgnore(w http.ResponseWriter, r *http.Request) {
	a.shoppingItemAction(w, r, a.ShoppingLists.ToggleUserItemIgnored, a.ShoppingLists.SetUserItemIgnored)
}

// shoppingListURL is the address of the list the request comes from,
// rebuilt from the validated week/weeks (never copied from the input).
func shoppingListURL(r *http.Request) string {
	weekStart, weeks := parseShoppingWeek(r)
	return "/shopping-list?week=" + weekStart.Format("2006-01-02") + "&weeks=" + strconv.Itoa(weeks)
}
