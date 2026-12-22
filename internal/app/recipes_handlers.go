package app

import (
	"errors"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/justinas/nosurf"

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/i18n"
	"github.com/amon2126/nutreek/internal/macros"
	"github.com/amon2126/nutreek/internal/recipeimport"
	"github.com/amon2126/nutreek/internal/web"
)

// ---- view models -----------------------------------------------------------

type recipesListData struct {
	authPageData
	Rows    []recipeListRow // rows of the current filter, already filtered by Query
	Filter  string          // mine | others | used | public
	Query   string
	Filters []recipeFilter
	MineN   int // totals for the subtitle
	OthersN int
	// ShowPhotos is the user's setting: the photo column of the list (#251).
	ShowPhotos bool
}

// recipeFilter is a filter chip of the recipe list with its count.
type recipeFilter struct {
	Key, Label string
	Count      int
	On         bool
}

// recipeListRow is a row of the list: the recipe, the macros per serving and,
// for the user's own, the count of uses in the weekly plans (it shows an
// informed warning in the delete confirmation).
type recipeListRow struct {
	Recipe     *domain.Recipe
	Mine       bool
	Usages     int
	PerServing macros.Macros
	PhotoETag  string // "" without a photo
}

// recipeFilters lists the filters of the recipe list, in chip order. Label is
// a catalog key.
var recipeFilters = []struct{ Key, Label string }{
	{"mine", "recipes.filter.mine"},
	{"others", "recipes.filter.others"},
	{"used", "recipes.filter.used"},
	{"public", "recipes.filter.public"},
}

// matchRecipeFilter says whether the row belongs to filter key.
func matchRecipeFilter(key string, row recipeListRow) bool {
	switch key {
	case "others":
		return !row.Mine
	case "used":
		return row.Mine && row.Usages > 0
	case "public":
		return row.Mine && row.Recipe.IsPublic
	default: // mine
		return row.Mine
	}
}

// buildRecipesList filters the rows by filter and search (case-insensitive on
// the name) and counts the recipes of every filter, search excluded.
func buildRecipesList(all []recipeListRow, filter, query string) recipesListData {
	valid := false
	for _, f := range recipeFilters {
		valid = valid || f.Key == filter
	}
	if !valid {
		filter = "mine"
	}
	data := recipesListData{Filter: filter, Query: query}
	q := strings.ToLower(query)
	for _, f := range recipeFilters {
		rf := recipeFilter{Key: f.Key, Label: f.Label, On: f.Key == filter}
		for _, row := range all {
			if matchRecipeFilter(f.Key, row) {
				rf.Count++
			}
		}
		data.Filters = append(data.Filters, rf)
	}
	for _, row := range all {
		if row.Mine {
			data.MineN++
		} else {
			data.OthersN++
		}
		if matchRecipeFilter(filter, row) && strings.Contains(strings.ToLower(row.Recipe.Name), q) {
			data.Rows = append(data.Rows, row)
		}
	}
	return data
}

type recipeNewData struct {
	authPageData
	Form  recipeForm
	Error string

	// Fields filled after an import from a URL (schema.org/Recipe).
	ImportError         string   // fetch/parse error, shown in the import panel
	ImportedIngredients []string // ingredient lines detected (to map by hand)
	ImportSource        string   // source URL, shown for reference
}

type recipeForm struct {
	Name        string
	Description string
	Servings    string
	IsPublic    bool
}

// recipeDuplicateData is the view model of the duplicate modal.
type recipeDuplicateData struct {
	authPageData
	SrcID   int64
	SrcName string
	NewName string // prefilled value (default "Copy of X")
	Error   string
}

type recipeEditData struct {
	authPageData
	Recipe     *domain.RecipeWithItems
	Form       recipeForm
	Error      string
	ItemError  string
	CanEdit    bool              // true when the logged-in user is the author
	Total      macros.Macros     // recipe total
	PerServing macros.Macros     // per serving
	Shares     macros.Shares     // energy split per serving
	ItemKcal   map[int64]float64 // kcal of every item (by item id)
	ItemGrams  map[int64]float64 // grams of every item (the «pz» tooltip)
	Edit       qtyEdit           // the quantity editor open without script
	Focus      int64             // item whose quantity takes the focus (?saved=)
	Usages     int               // weekly plan items that use it
	NewItemQty string            // value in the item form after an error
	NewItemIng string            // selected ingredient_id
	PhotoETag  string            // "" without a photo
	PhotoMax   int64             // largest upload the page's script sends
}

// qtyEdit is a recipe row whose quantity editor the page renders open: the
// no-script ?edit=<itemID> link, or a save that failed with the values sent.
type qtyEdit struct {
	ItemID    int64
	Qty, Unit string // "" = the row's own
}

// ---- list ------------------------------------------------------------------

func (a *App) handleRecipesList(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	if user == nil {
		http.Redirect(w, r, a.signInPath(), http.StatusSeeOther)
		return
	}
	all, err := a.Recipes.ListVisible(r.Context(), user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	usages, err := a.Recipes.UsagesByRecipe(r.Context(), user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	perServing, err := a.Recipes.PerServingByRecipe(r.Context(), user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	photos, err := a.Recipes.PhotoETagsByRecipe(r.Context(), user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	rows := make([]recipeListRow, 0, len(all))
	for _, rec := range all {
		rows = append(rows, recipeListRow{
			Recipe:     rec,
			Mine:       rec.UserID == user.ID,
			Usages:     usages[rec.ID],
			PerServing: perServing[rec.ID],
			PhotoETag:  photos[rec.ID],
		})
	}
	q := r.URL.Query()
	data := buildRecipesList(rows, q.Get("f"), strings.TrimSpace(q.Get("q")))
	data.authPageData = a.baseData(r)
	data.ShowPhotos = user.ShowRecipePhotos
	// The live search (HTMX) replaces only the results.
	if r.Header.Get("HX-Request") == "true" && r.Header.Get("HX-Target") == "recipe-results" {
		if err := a.Render.RenderPartial(w, r, http.StatusOK, "recipes_list", "recipe_results", data); err != nil {
			a.serverError(w, r, err)
		}
		return
	}
	if err := a.Render.Render(w, r, http.StatusOK, "recipes_list", data); err != nil {
		a.serverError(w, r, err)
	}
}

// ---- new -------------------------------------------------------------------

func (a *App) handleRecipeNewForm(w http.ResponseWriter, r *http.Request) {
	data := recipeNewData{
		authPageData: a.baseData(r),
		Form:         recipeForm{Servings: "1"},
	}
	if err := a.Render.Render(w, r, http.StatusOK, "recipe_new", data); err != nil {
		a.serverError(w, r, err)
	}
}

// handleRecipeImport handles POST /recipes/import: it downloads the given
// page, extracts the schema.org/Recipe recipe and re-renders /recipes/new with
// the form prefilled. The detected ingredients are free text (schema.org does
// not structure them) and are shown as a reference to map by hand.
func (a *App) handleRecipeImport(w http.ResponseWriter, r *http.Request) {
	srcURL := strings.TrimSpace(r.PostFormValue("import_url"))
	renderImport := func(data recipeNewData) {
		if err := a.Render.Render(w, r, http.StatusOK, "recipe_new", data); err != nil {
			a.serverError(w, r, err)
		}
	}

	if srcURL == "" {
		renderImport(recipeNewData{
			authPageData: a.baseData(r),
			Form:         recipeForm{Servings: "1"},
			ImportError:  a.t(r, "recipes.import.error.empty"),
		})
		return
	}

	parsed, err := recipeimport.NewFetcher().FetchAndParse(r.Context(), srcURL)
	if err != nil {
		a.Logger.Info("recipe import failed", "url", srcURL, "err", err)
		msg := a.t(r, "recipes.import.error.failed")
		if errors.Is(err, recipeimport.ErrNoRecipe) {
			msg = a.t(r, "recipes.import.error.no_recipe")
		} else if errors.Is(err, recipeimport.ErrInvalidURL) {
			msg = a.t(r, "recipes.import.error.invalid_url")
		}
		renderImport(recipeNewData{
			authPageData: a.baseData(r),
			Form:         recipeForm{Servings: "1"},
			ImportError:  msg,
			ImportSource: srcURL,
		})
		return
	}

	// Normalize the fields within the form limits.
	name := parsed.Name
	if !withinLen(name, MaxNameLen) {
		name = truncateRunes(name, MaxNameLen)
	}
	desc := parsed.Description
	if !withinLen(desc, MaxDescriptionLen) {
		desc = truncateRunes(desc, MaxDescriptionLen)
	}
	servings := "1"
	if parsed.Servings > 0 {
		servings = strconv.Itoa(parsed.Servings)
	}

	renderImport(recipeNewData{
		authPageData: a.baseData(r),
		Form: recipeForm{
			Name:        name,
			Description: desc,
			Servings:    servings,
		},
		ImportedIngredients: parsed.Ingredients,
		ImportSource:        srcURL,
	})
}

func (a *App) handleRecipeCreate(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	form := recipeForm{
		Name:        strings.TrimSpace(r.PostFormValue("name")),
		Description: strings.TrimSpace(r.PostFormValue("description")),
		Servings:    strings.TrimSpace(r.PostFormValue("servings")),
		IsPublic:    r.PostFormValue("is_public") == "on",
	}
	if msg := a.validateRecipeMeta(r, form); msg != "" {
		a.renderRecipeNewError(w, r, form, msg)
		return
	}
	servings, _ := strconv.Atoi(form.Servings)
	var descPtr *string
	if form.Description != "" {
		descPtr = &form.Description
	}
	id, err := a.Recipes.Create(r.Context(), user.ID, form.Name, descPtr, servings, form.IsPublic)
	if err != nil {
		if errors.Is(err, db.ErrRecipeNameTaken) {
			a.renderRecipeNewError(w, r, form, a.t(r, "recipes.error.name_taken"))
			return
		}
		a.serverError(w, r, err)
		return
	}
	a.Sessions.Put(r.Context(), "flash", "recipes.flash.created")
	http.Redirect(w, r, "/recipes/"+strconv.FormatInt(id, 10), http.StatusSeeOther)
}

// validateRecipeMeta checks the name, description and servings of a recipe
// form and returns the translated error, or "" when they are valid.
func (a *App) validateRecipeMeta(r *http.Request, form recipeForm) string {
	switch {
	case form.Name == "":
		return a.t(r, "recipes.error.name_required")
	case !withinLen(form.Name, MaxNameLen):
		return a.t(r, "recipes.error.name_too_long", "Max", MaxNameLen)
	case !withinLen(form.Description, MaxDescriptionLen):
		return a.t(r, "recipes.error.description_too_long", "Max", MaxDescriptionLen)
	}
	if servings, err := strconv.Atoi(form.Servings); err != nil || servings <= 0 {
		return a.t(r, "recipes.error.servings")
	}
	return ""
}

func (a *App) renderRecipeNewError(w http.ResponseWriter, r *http.Request, form recipeForm, msg string) {
	data := recipeNewData{authPageData: a.baseData(r), Form: form, Error: msg}
	if err := a.Render.Render(w, r, http.StatusUnprocessableEntity, "recipe_new", data); err != nil {
		a.serverError(w, r, err)
	}
}

// ---- edit / detail ---------------------------------------------------------

func (a *App) handleRecipeEdit(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	q := r.URL.Query()
	edit, _ := strconv.ParseInt(q.Get("edit"), 10, 64)
	saved, _ := strconv.ParseInt(q.Get("saved"), 10, 64)
	a.renderRecipeEdit(w, r, rec, "", "", "", "", qtyEdit{ItemID: edit}, saved)
}

func (a *App) renderRecipeEdit(
	w http.ResponseWriter, r *http.Request,
	rec *domain.RecipeWithItems,
	formError, itemError, newItemQty, newItemIng string,
	edit qtyEdit, focus int64,
) {
	user := userFromContext(r.Context())
	canEdit := user != nil && user.ID == rec.UserID

	// Macro computation: sum item by item, then per serving.
	itemKcal := make(map[int64]float64, len(rec.Items))
	itemGrams := make(map[int64]float64, len(rec.Items))
	for _, it := range rec.Items {
		itemGrams[it.ID] = macros.RecipeItemGrams(it)
		itemKcal[it.ID] = macros.FromIngredient(it.Ingredient, itemGrams[it.ID]).Kcal
	}
	total := macros.ForRecipeItems(rec.Items)
	perServing := macros.PerServing(total, rec.Servings)
	if !canEdit {
		edit = qtyEdit{}
	}

	desc := ""
	if rec.Description != nil {
		desc = *rec.Description
	}
	data := recipeEditData{
		authPageData: a.baseData(r),
		Recipe:       rec,
		Form: recipeForm{
			Name:        rec.Name,
			Description: desc,
			Servings:    strconv.Itoa(rec.Servings),
			IsPublic:    rec.IsPublic,
		},
		Error:      formError,
		ItemError:  itemError,
		CanEdit:    canEdit,
		Total:      total,
		PerServing: perServing,
		Shares:     perServing.EnergyShares(),
		ItemKcal:   itemKcal,
		ItemGrams:  itemGrams,
		Edit:       edit,
		Focus:      focus,
		NewItemQty: newItemQty,
		NewItemIng: newItemIng,
		PhotoMax:   a.photoUploadMaxBytes(),
	}
	etag, err := a.Recipes.PhotoETag(r.Context(), rec.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	data.PhotoETag = etag
	if canEdit {
		usages, err := a.Recipes.CountMealUsages(r.Context(), rec.ID)
		if err != nil {
			a.serverError(w, r, err)
			return
		}
		data.Usages = usages
	}
	status := http.StatusOK
	if formError != "" || itemError != "" {
		status = http.StatusUnprocessableEntity
	}
	if err := a.Render.Render(w, r, status, "recipe_edit", data); err != nil {
		a.serverError(w, r, err)
	}
}

// handleRecipeUpdate handles POST /recipes/{id} (edits the metadata).
func (a *App) handleRecipeUpdate(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	form := recipeForm{
		Name:        strings.TrimSpace(r.PostFormValue("name")),
		Description: strings.TrimSpace(r.PostFormValue("description")),
		Servings:    strings.TrimSpace(r.PostFormValue("servings")),
		IsPublic:    r.PostFormValue("is_public") == "on",
	}
	if msg := a.validateRecipeMeta(r, form); msg != "" {
		a.reRenderEdit(w, r, id, msg, "")
		return
	}
	servings, _ := strconv.Atoi(form.Servings)
	// Draft: saving the metadata is blocked until the user changes the
	// ingredients (add/remove), making the content differ from the other
	// recipes. The message names the recipe it is still identical to, to
	// guide the user.
	if rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID); err == nil && rec.IsDraft {
		simulated := make([]domain.RecipeItem, 0, len(rec.Items))
		for _, it := range rec.Items {
			simulated = append(simulated, it.RecipeItem)
		}
		other, _ := a.Recipes.IdenticalContentRecipe(r.Context(), user.ID, simulated, id)
		msg := a.t(r, "recipes.error.draft")
		if other != "" {
			msg = a.t(r, "recipes.error.draft_same", "Other", other)
		}
		a.reRenderEdit(w, r, id, msg, "")
		return
	}
	var descPtr *string
	if form.Description != "" {
		descPtr = &form.Description
	}
	if err := a.Recipes.Update(r.Context(), id, user.ID, form.Name, descPtr, servings, form.IsPublic); err != nil {
		if errors.Is(err, db.ErrRecipeNameTaken) {
			a.reRenderEdit(w, r, id, a.t(r, "recipes.error.name_taken"), "")
			return
		}
		a.handleRecipeError(w, r, err)
		return
	}
	a.Sessions.Put(r.Context(), "flash", "recipes.flash.updated")
	http.Redirect(w, r, "/recipes/"+strconv.FormatInt(id, 10), http.StatusSeeOther)
}

// handleRecipeAddItem POST /recipes/{id}/items. Accepts one of:
//   - ingredient_id: id of an ingredient already in the local DB.
//   - barcode: OFF code of a product NOT imported yet; the server
//     auto-imports it (idempotent: when already there it fetches the existing one).
//
// The picker_results partial makes the distinction based on the kind of the
// row clicked.
func (a *App) handleRecipeAddItem(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	qtyStr := strings.TrimSpace(r.PostFormValue("quantity"))
	qty, ok := parseItemQuantity(qtyStr)
	if !ok {
		a.reRenderEditItem(w, r, id, a.t(r, "recipes.error.quantity"), qtyStr, r.PostFormValue("ingredient_id"))
		return
	}

	// Resolve the target ingredient. Two ways:
	barcode := strings.TrimSpace(r.PostFormValue("barcode"))
	var ingID int64
	if barcode != "" {
		// Idempotent OFF auto-import.
		resolved, err := a.resolveOFFBarcode(r.Context(), barcode)
		if err != nil {
			a.Logger.Warn("OFF import failed", "barcode", barcode, "err", err)
			a.reRenderEditItem(w, r, id, a.t(r, "recipes.error.off_import"), qtyStr, "")
			return
		}
		ingID = resolved
	} else {
		ingIDStr := r.PostFormValue("ingredient_id")
		parsed, err := strconv.ParseInt(ingIDStr, 10, 64)
		if err != nil || parsed <= 0 {
			a.reRenderEditItem(w, r, id, a.t(r, "recipes.error.select_ingredient"), qtyStr, ingIDStr)
			return
		}
		ingID = parsed
	}

	// The row keeps the unit it was entered in: «pz» counts through the unit
	// weight (#206). A unit the form does not offer is refused.
	unit := strings.TrimSpace(r.PostFormValue("qty_unit"))
	if !validQtyUnit(unit) {
		a.reRenderEditItem(w, r, id, a.t(r, "recipes.error.quantity"), qtyStr, strconv.FormatInt(ingID, 10))
		return
	}

	// Identity check: make sure the resulting state is not identical to
	// another recipe of the user. Load the current items + simulate the add.
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	if unit, err = a.Recipes.StoredUnit(r.Context(), unit, ingID); err != nil {
		a.serverError(w, r, err)
		return
	}
	simulated := make([]domain.RecipeItem, 0, len(rec.Items)+1)
	for _, it := range rec.Items {
		simulated = append(simulated, it.RecipeItem)
	}
	simulated = append(simulated, domain.RecipeItem{IngredientID: ingID, Quantity: qty, QuantityUnit: unit})
	if other, err := a.Recipes.IdenticalContentRecipe(r.Context(), user.ID, simulated, id); err != nil {
		a.serverError(w, r, err)
		return
	} else if other != "" {
		a.reRenderEditItem(w, r, id, a.t(r, "recipes.error.identical_on_add", "Other", other),
			qtyStr, strconv.FormatInt(ingID, 10))
		return
	}

	if _, err := a.Recipes.AddItem(r.Context(), id, user.ID, ingID, qty, unit); err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	// The identity check above guarantees the resulting content differs from
	// every other recipe. When it was a draft, now is the time to promote it.
	if rec.IsDraft {
		if err := a.Recipes.PromoteDraft(r.Context(), id, user.ID); err != nil {
			a.serverError(w, r, err)
			return
		}
	}
	http.Redirect(w, r, "/recipes/"+strconv.FormatInt(id, 10), http.StatusSeeOther)
}

// handleRecipePicker GET /recipes/{id}/picker?q=...
// Renders the picker_results partial in recipe_item mode.
// Uses the same searchMixed as the /ingredients page (local + OFF).
func (a *App) handleRecipePicker(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	// Check that the user is the author (only the author may edit).
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	if rec.UserID != user.ID {
		http.Error(w, a.t(r, "recipes.error.not_author"), http.StatusForbidden)
		return
	}
	q := strings.TrimSpace(r.URL.Query().Get("q"))
	rows, warn, err := a.searchPicker(r.Context(), q, includeOFFParam(r))
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	data := ingredientsListData{
		authPageData: authPageData{CSRFToken: nosurf.Token(r)},
		Rows:         rows,
		Query:        q,
		OFFWarning:   warn,
		PickerKind:   "recipe_item",
		RecipeID:     id,
		SearchedOFF:  includeOFFParam(r),
	}
	if err := a.Render.RenderPartial(w, r, http.StatusOK, "ingredients_list", "picker_results", data); err != nil {
		a.serverError(w, r, err)
	}
}

// handleRecipeRemoveItem POST /recipes/{id}/items/{itemID}/delete (form-driven).
// HTMX swap of the page: 303 redirect to the edit page.
func (a *App) handleRecipeRemoveItem(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	itemID, err := parseID(r, "itemID")
	if err != nil {
		a.notFound(w, r)
		return
	}

	// Identity check: simulate the removal and make sure the resulting state
	// is not identical to another recipe of the user.
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	simulated := make([]domain.RecipeItem, 0, len(rec.Items))
	for _, it := range rec.Items {
		if it.ID == itemID {
			continue
		}
		simulated = append(simulated, it.RecipeItem)
	}
	if other, err := a.Recipes.IdenticalContentRecipe(r.Context(), user.ID, simulated, id); err != nil {
		a.serverError(w, r, err)
		return
	} else if other != "" {
		a.reRenderEdit(w, r, id, "", a.t(r, "recipes.error.identical_on_remove", "Other", other))
		return
	}

	if err := a.Recipes.RemoveItem(r.Context(), itemID, user.ID); err != nil {
		if errors.Is(err, db.ErrRecipeItemNotFound) {
			http.Error(w, a.t(r, "recipes.error.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	// Draft promotion, as in handleRecipeAddItem.
	if rec.IsDraft {
		if err := a.Recipes.PromoteDraft(r.Context(), id, user.ID); err != nil {
			a.serverError(w, r, err)
			return
		}
	}
	http.Redirect(w, r, "/recipes/"+strconv.FormatInt(id, 10), http.StatusSeeOther)
}

// handleRecipeUpdateItem POST /recipes/{id}/items/{itemID}: a row's quantity
// editor (#206), same rules as adding. Back to the page with that row's
// quantity focused (?saved=), or the page again with the editor still open
// and the error.
func (a *App) handleRecipeUpdateItem(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	itemID, err := parseID(r, "itemID")
	if err != nil {
		a.notFound(w, r)
		return
	}
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	if rec.UserID != user.ID {
		http.Error(w, a.t(r, "recipes.error.not_author"), http.StatusForbidden)
		return
	}
	qtyStr := strings.TrimSpace(r.PostFormValue("quantity"))
	unit := strings.TrimSpace(r.PostFormValue("qty_unit"))
	fail := func(msg string) {
		a.renderRecipeEdit(w, r, rec, "", msg, "", "", qtyEdit{ItemID: itemID, Qty: qtyStr, Unit: unit}, 0)
	}
	var item *domain.RecipeItemFull
	for i := range rec.Items {
		if rec.Items[i].ID == itemID {
			item = &rec.Items[i]
		}
	}
	if item == nil {
		http.Error(w, a.t(r, "recipes.error.item_not_found"), http.StatusNotFound)
		return
	}
	qty, ok := parseItemQuantity(qtyStr)
	if !ok || !validQtyUnit(unit) {
		fail(a.t(r, "recipes.error.quantity"))
		return
	}
	if unit, err = a.Recipes.StoredUnit(r.Context(), unit, item.IngredientID); err != nil {
		a.serverError(w, r, err)
		return
	}
	saved := "/recipes/" + strconv.FormatInt(id, 10) + "?saved=" + strconv.FormatInt(itemID, 10)
	if qty == item.Quantity && unit == item.QuantityUnit {
		// Nothing changed: no write, and a draft stays a draft.
		http.Redirect(w, r, saved, http.StatusSeeOther)
		return
	}

	// Identity check on the edited content, as for add and remove.
	simulated := make([]domain.RecipeItem, 0, len(rec.Items))
	for _, it := range rec.Items {
		if it.ID == itemID {
			it.Quantity, it.QuantityUnit = qty, unit
		}
		simulated = append(simulated, it.RecipeItem)
	}
	if other, err := a.Recipes.IdenticalContentRecipe(r.Context(), user.ID, simulated, id); err != nil {
		a.serverError(w, r, err)
		return
	} else if other != "" {
		fail(a.t(r, "recipes.error.identical_on_edit", "Other", other))
		return
	}

	if err := a.Recipes.UpdateItem(r.Context(), id, itemID, user.ID, qty, unit); err != nil {
		if errors.Is(err, db.ErrRecipeItemNotFound) {
			http.Error(w, a.t(r, "recipes.error.item_not_found"), http.StatusNotFound)
			return
		}
		a.serverError(w, r, err)
		return
	}
	if rec.IsDraft {
		if err := a.Recipes.PromoteDraft(r.Context(), id, user.ID); err != nil {
			a.serverError(w, r, err)
			return
		}
	}
	http.Redirect(w, r, saved, http.StatusSeeOther)
}

// handleRecipeDelete POST /recipes/{id}/delete. Counts the occurrences in the
// weekly plans before the delete, because the FK ON DELETE CASCADE
// (migration 0008) removes them silently: the flash tells the user.
func (a *App) handleRecipeDelete(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	if a.refuseHeldRecipes(w, r, []int64{id}) {
		return
	}
	usages, _ := a.Recipes.CountMealUsages(r.Context(), id)
	if err := a.Recipes.Delete(r.Context(), id, user.ID); err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	msg := "recipes.flash.deleted" // a key; the one with a count is translated now
	if usages > 0 {
		msg = a.t(r, "recipes.flash.deleted_used", "Count", usages)
	}
	a.Sessions.Put(r.Context(), "flash", msg)
	http.Redirect(w, r, "/recipes", http.StatusSeeOther)
}

// heldPlacesMax is how many places the refusal names before it just says there are more.
const heldPlacesMax = 5

// defaultPlanName is what the database calls a plan nobody named, in any language.
const defaultPlanName = "Piano Nutrizionista"

// refuseHeldRecipes answers a deletion of recipes that cheat meals or nutrition plans
// still use: nothing is deleted and the message says where to remove them from.
func (a *App) refuseHeldRecipes(w http.ResponseWriter, r *http.Request, ids []int64) bool {
	holds, err := a.Recipes.Holds(r.Context(), ids, userFromContext(r.Context()).ID)
	if err != nil {
		a.serverError(w, r, err)
		return true
	}
	if len(holds) == 0 {
		return false
	}
	lang := i18n.FromContext(r.Context())
	var list strings.Builder
	for i, h := range holds[:min(len(holds), heldPlacesMax)] {
		switch {
		case i == 0:
			list.WriteString("“" + h.Recipe + "” (")
		case h.Recipe != holds[i-1].Recipe:
			list.WriteString("); “" + h.Recipe + "” (")
		default:
			list.WriteString(", ")
		}
		switch day, err := time.Parse("2006-01-02", h.Day); {
		case h.Other:
			list.WriteString(a.t(r, "recipes.flash.held_other"))
		case err == nil:
			list.WriteString(a.t(r, "recipes.flash.held_cheat", "Date", web.ShortDate(lang, day)+" "+strconv.Itoa(day.Year())))
		case h.Plan != "" && h.Plan != defaultPlanName:
			list.WriteString(a.t(r, "recipes.flash.held_plan", "Meal", h.Meal, "Name", h.Plan))
		default:
			list.WriteString(a.t(r, "recipes.flash.held_plan_unnamed", "Meal", h.Meal))
		}
	}
	list.WriteString(")")
	if len(holds) > heldPlacesMax {
		list.WriteString(" …")
	}
	a.Sessions.Put(r.Context(), "flash", a.t(r, "recipes.flash.delete_held", "List", list.String()))
	http.Redirect(w, r, "/recipes", http.StatusSeeOther)
	return true
}

// handleRecipesBulkDelete POST /recipes/bulk-delete. Deletes several recipes
// in a single call. Recipes the user does not own are silently ignored
// (BulkDelete filters by user_id).
func (a *App) handleRecipesBulkDelete(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	if err := r.ParseForm(); err != nil {
		http.Error(w, a.t(r, "recipes.error.invalid_form"), http.StatusBadRequest)
		return
	}
	raw := r.PostForm["recipe_id"]
	ids := make([]int64, 0, len(raw))
	for _, s := range raw {
		if id, err := strconv.ParseInt(s, 10, 64); err == nil && id > 0 {
			ids = append(ids, id)
		}
	}
	if len(ids) == 0 {
		a.Sessions.Put(r.Context(), "flash", "recipes.flash.none_selected")
		http.Redirect(w, r, "/recipes", http.StatusSeeOther)
		return
	}
	if a.refuseHeldRecipes(w, r, ids) {
		return
	}
	usages, _ := a.Recipes.CountMealUsagesMulti(r.Context(), ids)
	n, err := a.Recipes.BulkDelete(r.Context(), ids, user.ID)
	if err != nil {
		a.serverError(w, r, err)
		return
	}
	msg := a.t(r, "recipes.flash.none_deleted")
	if n > 0 {
		msg = a.t(r, "recipes.flash.bulk_deleted", "Count", n)
	}
	if usages > 0 && n > 0 {
		msg += " " + a.t(r, "recipes.flash.bulk_removed", "Count", usages)
	}
	a.Sessions.Put(r.Context(), "flash", msg)
	http.Redirect(w, r, "/recipes", http.StatusSeeOther)
}

// handleRecipeDuplicateForm GET /recipes/{id}/duplicate
// Renders the modal with the "new name" field prefilled to "Copy of X".
func (a *App) handleRecipeDuplicateForm(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	id, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	src, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	a.renderRecipeDuplicateModal(w, r, recipeDuplicateData{
		authPageData: authPageData{CSRFToken: nosurf.Token(r)},
		SrcID:        src.ID,
		SrcName:      src.Name,
		NewName:      a.t(r, "recipes.duplicate.copy_of", "Name", src.Name),
	})
}

// handleRecipeDuplicate POST /recipes/{id}/duplicate
// Validates the new name (required, different from the original, unique) and
// makes a deep copy. Answers with HX-Redirect to the new recipe's edit page.
func (a *App) handleRecipeDuplicate(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	srcID, err := parseID(r, "id")
	if err != nil {
		a.notFound(w, r)
		return
	}
	// Load src first of all so renderErr can pass SrcName and the text
	// the "You are duplicating X" text stays visible on errors too.
	src, err := a.Recipes.GetWithItems(r.Context(), srcID, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}

	newName := strings.TrimSpace(r.PostFormValue("new_name"))

	renderErr := func(msg string) {
		a.renderRecipeDuplicateFormOnly(w, r, recipeDuplicateData{
			authPageData: authPageData{CSRFToken: nosurf.Token(r)},
			SrcID:        srcID,
			SrcName:      src.Name,
			NewName:      newName,
			Error:        msg,
		})
	}

	if newName == "" {
		renderErr(a.t(r, "recipes.error.copy_name_required"))
		return
	}
	if !withinLen(newName, MaxNameLen) {
		renderErr(a.t(r, "recipes.error.name_too_long", "Max", MaxNameLen))
		return
	}
	if strings.EqualFold(newName, src.Name) {
		renderErr(a.t(r, "recipes.error.copy_name_same"))
		return
	}

	newID, err := a.Recipes.Duplicate(r.Context(), srcID, user.ID, newName)
	if err != nil {
		if errors.Is(err, db.ErrRecipeNameTaken) {
			renderErr(a.t(r, "recipes.error.name_taken"))
			return
		}
		a.handleRecipeError(w, r, err)
		return
	}
	a.Sessions.Put(r.Context(), "flash", "recipes.flash.duplicated")
	// HTMX honors HX-Redirect and does a full reload of the given URL.
	w.Header().Set("HX-Redirect", "/recipes/"+strconv.FormatInt(newID, 10))
	w.WriteHeader(http.StatusNoContent)
}

func (a *App) renderRecipeDuplicateModal(w http.ResponseWriter, r *http.Request, data recipeDuplicateData) {
	mdata := modalDialogData{
		Title:     a.t(r, "recipes.duplicate.title"),
		Inner:     "recipe_duplicate_form",
		InnerData: data,
	}
	if err := a.Render.RenderPartial(w, r, http.StatusOK, "recipes_list", "modal_dialog", mdata); err != nil {
		a.serverError(w, r, err)
	}
}

func (a *App) renderRecipeDuplicateFormOnly(w http.ResponseWriter, r *http.Request, data recipeDuplicateData) {
	// 200 (not 422) because HTMX 1.x by default swaps only on 2xx: with 422
	// the response would be ignored and the user would not see the inline warning.
	if err := a.Render.RenderPartial(w, r, http.StatusOK, "recipes_list", "recipe_duplicate_form", data); err != nil {
		a.serverError(w, r, err)
	}
}

// ---- picker ricette --------------------------------------------------------

// recipePickerData is the view model of recipe_picker_results, the recipe
// picker of meals, cheats and nutrition plan variations.
type recipePickerData struct {
	authPageData
	Recipes     []*domain.Recipe
	Query       string
	Kcal        map[int64]float64 // kcal per serving, by recipe id
	VariationID int64             // > 0: a nutrition plan variation
	Cheat       bool              // a cheat instead of a meal item
	MealID      int64
	WeekStart   string
	InDialog    bool // picker in the dialog over the week (HTMX form)
}

// recipePicker loads the recipes visible to the user whose name contains q
// (case-insensitive), with the kcal per serving.
func (a *App) recipePicker(r *http.Request, q string) (recipePickerData, error) {
	user := userFromContext(r.Context())
	recipes, err := a.Recipes.ListVisible(r.Context(), user.ID)
	if err != nil {
		return recipePickerData{}, err
	}
	perServing, err := a.Recipes.PerServingByRecipe(r.Context(), user.ID)
	if err != nil {
		return recipePickerData{}, err
	}
	ql := strings.ToLower(q)
	data := recipePickerData{
		authPageData: authPageData{CSRFToken: nosurf.Token(r)},
		Query:        q,
		Kcal:         make(map[int64]float64, len(recipes)),
	}
	for _, rc := range recipes {
		if strings.Contains(strings.ToLower(rc.Name), ql) {
			data.Recipes = append(data.Recipes, rc)
			data.Kcal[rc.ID] = perServing[rc.ID].Kcal
		}
	}
	return data, nil
}

// ---- helpers ---------------------------------------------------------------

func (a *App) reRenderEdit(w http.ResponseWriter, r *http.Request, id int64, formErr, itemErr string) {
	user := userFromContext(r.Context())
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	a.renderRecipeEdit(w, r, rec, formErr, itemErr, "", "", qtyEdit{}, 0)
}

func (a *App) reRenderEditItem(w http.ResponseWriter, r *http.Request, id int64, itemErr, qty, ingID string) {
	user := userFromContext(r.Context())
	rec, err := a.Recipes.GetWithItems(r.Context(), id, user.ID)
	if err != nil {
		a.handleRecipeError(w, r, err)
		return
	}
	a.renderRecipeEdit(w, r, rec, "", itemErr, qty, ingID, qtyEdit{}, 0)
}

func (a *App) handleRecipeError(w http.ResponseWriter, r *http.Request, err error) {
	switch {
	case errors.Is(err, db.ErrRecipeNotFound):
		a.notFound(w, r)
	case errors.Is(err, db.ErrRecipeForbidden):
		http.Error(w, a.t(r, "recipes.error.forbidden"), http.StatusForbidden)
	default:
		a.serverError(w, r, err)
	}
}

// handleSettingsRecipePhotos POST /settings/recipe-photos: a hidden 0 and, when the
// switch is on, a 1 in show_recipe_photos.
func (a *App) handleSettingsRecipePhotos(w http.ResponseWriter, r *http.Request) {
	user := userFromContext(r.Context())
	if err := r.ParseForm(); err != nil {
		http.Error(w, a.t(r, "week.error.invalid_ids"), http.StatusBadRequest)
		return
	}
	on := false
	for _, v := range r.PostForm["show_recipe_photos"] {
		on = on || v == "1"
	}
	if err := a.Users.SetShowRecipePhotos(r.Context(), user.ID, on); err != nil {
		a.serverError(w, r, err)
		return
	}
	http.Redirect(w, r, "/settings/elenchi", http.StatusSeeOther)
}
