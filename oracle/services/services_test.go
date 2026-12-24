// Package services records what requests to the Go app change in the database, for the services of the
// rewrite (rust/crates/nutreek-store/tests/go_states.rs). Every value is made up.
//
//	go test ./oracle/services            # Go still does what is recorded
//	go test ./oracle/services -update    # record again
package services

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"mime/multipart"
	"net/http"
	"net/http/cookiejar"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"testing"

	"github.com/alexedwards/scs/v2"
	"golang.org/x/crypto/bcrypt"

	"github.com/amon2126/nutreek/internal/app"
	"github.com/amon2126/nutreek/internal/config"
	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/service"
	"github.com/amon2126/nutreek/internal/stores"
	"github.com/amon2126/nutreek/internal/web"
)

const (
	dir      = "../../rust/crates/nutreek-store/tests/states/"
	password = "made-up password"
)

var update = flag.Bool("update", false, "write "+dir+"states.json")

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

func check(err error) {
	if err != nil {
		panic(err)
	}
}

type request struct{ method, path, body string }

func get(path string) request        { return request{"GET", path, ""} }
func post(path, form string) request { return request{"POST", path, form} }

// The scenarios, all as Alice. The Rust test has the same names.
var scenarios = map[string][]request{
	"week generate":           {post("/week/generate?start=2026-12-28", "")},
	"week generate not empty": {post("/week/generate?start=2026-12-21", "")},
	"week template":           {post("/week/apply-template?start=2026-12-28", "template_id=1")},
	"week template not empty": {post("/week/apply-template?start=2026-12-21", "template_id=1")},
	"week copy":               {post("/week/copy-previous?start=2026-12-28", "")},
	"week copy not empty":     {post("/week/copy-previous?start=2026-12-21", "")},
	"week reset":              {post("/week/reset?start=2026-12-21", "")},
	"reminder":                {post("/reminders?start=2026-12-21", "day_of_week=1&name=Tablet&note=half&start_time=09:00&end_time=")},

	"shopping generate":            {post("/shopping-list/generate?week=2026-12-21&weeks=1", "")},
	"shopping two weeks":           {post("/shopping-list/generate?week=2026-12-14&weeks=2", "")},
	"shopping more weeks":          {get("/shopping-list?week=2026-12-21&weeks=2")},
	"shopping weeks stay":          {get("/shopping-list?week=2026-12-21&weeks=2"), get("/shopping-list?week=2026-12-21")},
	"shopping merge plan":          {post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=i6")},
	"shopping merge pieces":        {post("/shopping-list/1/merge?week=2026-12-21", "keep=i2&drop=i4")},
	"shopping merge pieces weight": {post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=i2")},
	"shopping merge into row":      {post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=u3")},
	"shopping merge items":         {post("/shopping-list/1/merge?week=2026-12-21", "keep=u1&drop=u2")},
	"shopping merge refused":       {post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=u1")},
	"shopping undo plan": {
		post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=i6"),
		post("/shopping-list/1/merge/undo?week=2026-12-21", ""),
	},
	"shopping undo chain": {
		post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=i6"),
		post("/shopping-list/1/merge?week=2026-12-21", "keep=i1&drop=i5"),
		post("/shopping-list/1/merge/undo?week=2026-12-21", ""),
	},
	"shopping undo into row": {
		post("/shopping-list/1/merge?week=2026-12-21", "keep=i5&drop=u3"),
		post("/shopping-list/1/merge/undo?week=2026-12-21", ""),
	},
	"shopping undo items": {
		post("/shopping-list/1/merge?week=2026-12-21", "keep=u1&drop=u2"),
		post("/shopping-list/1/merge/undo?week=2026-12-21", ""),
	},

	"household people":     {post("/meal-items/14/people?start=2026-12-21", "q_owner=3&qty_unit=pz&q_1=2&skip_2=1")},
	"household auto":       {post("/meal-items/10/people?start=2026-12-21", "q_1=&q_2=")},
	"household unit":       {post("/meal-items/14/people?start=2026-12-21", "q_owner=120&qty_unit=g&q_1=2&skip_2=1")},
	"household owner skip": {post("/meal-items/10/people?start=2026-12-21", "skip_owner=1&q_owner=60&qty_unit=g")},
	"household owner back": {post("/meal-items/17/people?start=2026-12-21", "q_owner=3&qty_unit=pz")},
	"household bad number": {post("/meal-items/14/people?start=2026-12-21", "q_owner=3&qty_unit=pz&q_1=x")},

	"ingredient move":        {post("/ingredients/1/move", "into=5")},
	"ingredient move pieces": {post("/ingredients/2/move", "into=4")},
	"ingredient move unit":   {post("/ingredients/1/move", "into=3")},
	"ingredient create":      {post("/ingredients", "name=Barley&brand=&unit=g&kcal=354&protein=12.5&carbs=73&fat=2.3&fiber=17&category_id=1&allergen_ids=1&allergen_ids=3")},
	"ingredient save":        {post("/ingredients/1", "name=Oats&brand=Mill&unit=g&kcal=381&protein=13.5&carbs=60.1&fat=7&default_quantity=40&category_id=2&allergen_ids=1")},

	"recipe add":       {post("/recipes/1/items", "ingredient_id=3&quantity=150&qty_unit=ml")},
	"recipe update":    {post("/recipes/1/items/2", "quantity=3&qty_unit=pz")},
	"recipe replace":   {post("/recipes/1/items/2/replace", "choice=ing:4")},
	"recipe remove":    {post("/recipes/1/items/2/delete", "")},
	"recipe draft":     {post("/recipes/5/items/8", "quantity=3&qty_unit=pz")},
	"recipe duplicate": {post("/recipes/3/duplicate", "new_name=My toast")},
	"recipe delete":    {post("/recipes/5/delete", "")},
	"recipe held":      {post("/recipes/2/delete", "")},
	"recipes held":     {post("/recipes/bulk-delete", "recipe_id=2&recipe_id=5")},

	"profile":         {post("/profile", "weight_kg=71,5&height_cm=&birth_year=&sex=F&activity_level=moderate&water_target_ml=2500&target_kcal=2100&target_protein=&target_carbs=200&target_fat=0")},
	"profile refused": {post("/profile", "weight_kg=5&target_kcal=2100")},
	"profile NaN":     {post("/profile", "weight_kg=NaN&target_kcal=2100")},
	"profile Inf":     {post("/profile", "weight_kg=70&target_carbs=Inf")},
	"expenditure":     {post("/tdee/accept", "estimated_tdee=2345.6")},
	"onboarding body": {
		post("/profile", "weight_kg=70&height_cm=180&target_kcal=2000"),
		post("/onboarding", "step=1&weight_kg=80&height_cm=x&birth_year=&sex=Q&activity_level=nope"),
	},
	"onboarding nothing": {post("/onboarding", "step=1"), post("/onboarding", "step=2"), post("/onboarding", "step=3&template_name=+")},
	"onboarding targets": {post("/onboarding", "step=2&target_kcal=1900&target_protein=-1&target_carbs=0&target_fat=")},
	"onboarding name":    {post("/onboarding", "step=3&template_name=+First+")},

	"settings": {
		post("/settings/keep-awake", "keep_awake=1"), post("/settings/show-meal-times", "show_meal_times=0"),
		post("/settings/workouts-in-goal", "workouts_in_goal=1"), post("/settings/recipe-photos", "show_recipe_photos=0"),
		post("/language", "lang=it"), post("/shopping-list/grouping", "group=category"),
	},
	"account delete":        {post("/settings/delete-account", "password="+url.QueryEscape(password))},
	"meal time":             {post("/settings/meal-times", "name=Dinner&start_time=19:30&end_time=20:15")},
	"household add":         {post("/settings/household", "name=+Aunt+&target_kcal=1700")},
	"household edit":        {post("/settings/household/1", "name=Uncle&target_kcal=1650")},
	"household delete":      {post("/settings/household/1/delete", "")},
	"household skip a meal": {post("/meals/10/people/1/skip?start=2026-12-21", "skip=1")},

	"weight again":    {post("/profile/peso", "measured_at=2026-12-21&weight_kg=69.9&note=")},
	"weight":          {post("/profile/peso", "measured_at=2026-12-22&weight_kg=70,2&note=hi")},
	"water":           {post("/water?start=2026-12-21", "date=2026-12-22&amount_ml=330")},
	"workout":         {post("/allenamento?start=2026-12-21", "activity_id=2&logged_at=2026-12-22&duration_minutes=50&at_time=18:15&note=")},
	"workout edit":    {post("/allenamento/1", "activity_id=2&duration_minutes=20&at_time=")},
	"workout copy":    {post("/allenamento/copy?start=2026-12-21", "logged_at=2026-12-22")},
	"activity create": {post("/allenamento/attivita?start=2026-12-21", "new_name=Climbing&new_kcal=505,5")},

	"client add":    {post("/coach/clients", "email=bob@x.example")},
	"client self":   {post("/coach/clients", "email=alice@x.example")},
	"client nobody": {post("/coach/clients", "email=nobody@x.example")},

	"export week": {get("/week/2026-12-21/export")},
	"export user": {get("/settings/export")},
	"export user without logs": {
		post("/profile/peso/1/delete", ""), post("/profile/peso/2/delete", ""),
		post("/water/delete-last", "date=2026-12-21"), post("/water/delete-last", "date=2026-12-21"), post("/water/delete-last", "date=2026-12-20"),
		post("/allenamento/1/delete", ""), post("/allenamento/2/delete", ""),
		get("/settings/export"),
	},
	"import week": {{"FILE", "/week/2026-12-21/import", "day,meal,kind,name,quantity,unit\n" +
		"Lunedi,breakfast,ingrediente,rice,\"12,5\",g\n" +
		" MARTEDI ,Dinner,ingrediente,Egg,2,pz\n" +
		"Martedi,Dinner,ingrediente,Rice,2,pz\n" +
		"Lunedi,Vitamin,ingrediente,Rice,5,g\n" +
		"Lunedi,Supper,ingrediente,Rice,5,g\n" +
		"Lunedi,Supper,ingrediente,Rice,6,g\n" +
		"Lunedi,Lunch,ingrediente,Caviar,5,g\n" +
		"Lunedi,Lunch,ricetta,Pancakes,1,porzioni\n" +
		"Lunedi,Lunch,ingrediente,Rice,-5,g\n" +
		"Someday,Lunch,ingrediente,Rice,5,g\n" +
		"Lunedi,Lunch,ingrediente,Rice,1e400,g\n" +
		"Lunedi,Lunch,ingrediente,Rice,NaN,g\n" +
		"Lunedi,Lunch,ingrediente,Rice,Inf,g\n" +
		"Lunedi,Lunch,ingrediente,Rice,99999999,kg\n"}},
	"import nonsense": {{"FILE", "/week/2026-12-21/import", "day,meal\nLunedi,\"Lunch\n"}},
}

func newApp(t *testing.T, seed string) (*sql.DB, *httptest.Server) {
	store := must(db.Open(filepath.Join(t.TempDir(), "nutreek.db")))
	t.Cleanup(func() { _ = store.Close() })
	check(store.Migrate(context.Background()))
	conn := store.DB
	must(conn.Exec(seed))
	hash := must(bcrypt.GenerateFromPassword([]byte(password), bcrypt.MinCost))
	must(conn.Exec("UPDATE users SET password_hash = ?, role = 'coach' WHERE id = 1", string(hash)))

	users, weeks, recipes := db.NewUsers(conn), db.NewWeeklyPlans(conn), db.NewRecipes(conn)
	plans, coach := db.NewNutritionistPlans(conn), db.NewCoachRepository(conn)
	a := &app.App{
		Cfg:                    &config.Config{},
		Store:                  store,
		Users:                  users,
		Ingredients:            db.NewIngredients(conn),
		Recipes:                recipes,
		MealTemplates:          db.NewMealTemplates(conn),
		WeeklyPlans:            weeks,
		MealItemCustomizations: db.NewMealItemCustomizations(conn),
		ShoppingLists:          db.NewShoppingLists(conn, weeks),
		WeightLogs:             db.NewWeightLogs(conn),
		WorkoutLogs:            db.NewWorkoutLogs(conn),
		WaterLogs:              db.NewWaterLogs(conn),
		Categories:             db.NewCategories(conn),
		Notifications:          db.NewNotifications(conn),
		Identities:             db.NewIdentities(conn),
		PasswordResets:         db.NewPasswordResets(conn),
		TwoFactor:              db.NewTwoFactor(conn),
		Passkeys:               db.NewPasskeys(conn),
		Household:              db.NewHousehold(conn),
		StorePlugins:           db.NewStorePlugins(conn),
		StoreClient:            stores.NewClient(true),
		NutritionistPlans:      plans,
		Features:               db.NewFeatures(conn),
		Subscriptions:          db.NewSubscriptions(conn),
		Coach:                  coach,
		APITokens:              db.NewAPITokens(conn, users),
		TDEE:                   &service.TDEEService{WeightLogs: db.NewWeightLogs(conn), WeeklyPlans: weeks},
		Planner:                &service.PlannerService{WeeklyPlans: weeks, NutritionistPlans: plans, Recipes: recipes, Coach: coach},
		Sessions:               scs.New(),
		Render:                 must(web.NewRenderer(web.Templates())),
		Logger:                 slog.New(slog.NewTextHandler(io.Discard, nil)),
	}
	server := httptest.NewServer(a.Router())
	t.Cleanup(server.Close)
	return conn, server
}

// browser sends the requests of someone who is signed in.
type browser struct {
	http.Client
	base, token string
}

func (b *browser) send(r request) (int, string) {
	var body io.Reader
	kind := "application/x-www-form-urlencoded"
	switch r.method {
	case "POST":
		form := must(url.ParseQuery(r.body))
		form.Set("csrf_token", b.token)
		body = strings.NewReader(form.Encode())
	case "FILE":
		var data bytes.Buffer
		form := multipart.NewWriter(&data)
		check(form.WriteField("csrf_token", b.token))
		must(must(form.CreateFormFile("csv_file", "week.csv")).Write([]byte(r.body)))
		check(form.Close())
		body, kind, r.method = &data, form.FormDataContentType(), "POST"
	}
	req := must(http.NewRequest(r.method, b.base+r.path, body))
	req.Header.Set("Origin", b.base)
	req.Header.Set("Referer", b.base+"/")
	req.Header.Set("Content-Type", kind)
	req.Header.Set("Accept-Language", "en")
	res := must(b.Do(req))
	defer func() { _ = res.Body.Close() }()
	return res.StatusCode, string(must(io.ReadAll(res.Body)))
}

var tokenField = regexp.MustCompile(`name="csrf_token" value="([^"]+)"`)

func signIn(server *httptest.Server) *browser {
	b := &browser{base: server.URL}
	b.Jar = must(cookiejar.New(nil))
	b.CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }
	_, page := b.send(get("/login"))
	b.token = strings.ReplaceAll(tokenField.FindStringSubmatch(page)[1], "&#43;", "+")
	status, page := b.send(post("/login", "email=alice@x.example&password="+url.QueryEscape(password)))
	if status != http.StatusSeeOther {
		panic(fmt.Sprint("sign in: ", status, page))
	}
	return b
}

// The tables the services write. Of the columns, these may differ from one run to another: a time of
// now, the hash above, and the ids and the order of the rows of a list, which Go takes from a map.
var tables = []string{
	"users", "ingredients", "ingredient_allergens", "ingredient_categories", "ingredient_user_categories",
	"recipes", "recipe_ingredients", "recipe_photos", "nutritionist_plans", "nutritionist_meal_types",
	"nutritionist_meal_variations", "nutritionist_meal_items", "meal_templates", "meal_template_slots",
	"meal_time_defaults", "weekly_plans", "meals", "meal_items", "meal_item_customizations",
	"meal_cheat_items", "household_people", "household_item_quantities", "household_meal_skips",
	"shopping_lists", "shopping_list_items", "shopping_list_merges", "shopping_list_order",
	"shopping_list_shares", "shopping_similar_dismissed", "shopping_user_items", "weight_logs",
	"water_logs", "workout_activities", "workout_logs", "coach_clients", "reminders", "subscriptions",
}

func isLeftOut(table, column string) bool {
	return column == "created_at" || column == "updated_at" || column == "assigned_at" || column == "password_hash" || column == "role" ||
		table == "shopping_list_items" && (column == "id" || column == "sort_order")
}

// dump is one line for each row: the table, then each column that is not NULL.
func dump(conn *sql.DB) (out []string) {
	for _, table := range tables {
		var columns, values []string
		rows := must(conn.Query("SELECT name FROM pragma_table_info(?)", table))
		for rows.Next() {
			var name string
			check(rows.Scan(&name))
			if !isLeftOut(table, name) {
				columns = append(columns, name)
				// Go prints the floats: SQLite rounds them its own way.
				values = append(values, "CASE typeof("+name+") WHEN 'real' THEN "+name+" ELSE quote("+name+") END")
			}
		}
		check(rows.Err())
		rows = must(conn.Query("SELECT " + strings.Join(values, ", ") + " FROM " + table))
		var lines []string
		for rows.Next() {
			row, into := make([]any, len(columns)), make([]any, len(columns))
			for i := range row {
				into[i] = &row[i]
			}
			check(rows.Scan(into...))
			line := table
			for i, v := range row {
				if f, ok := v.(float64); ok {
					v = strconv.FormatFloat(f, 'f', -1, 64) + "f"
				}
				if v != "NULL" {
					line += fmt.Sprintf(" %s=%s", columns[i], v)
				}
			}
			lines = append(lines, line)
		}
		check(rows.Err())
		slices.Sort(lines)
		out = append(out, lines...)
	}
	return out
}

type state struct {
	// Changes has the rows that went, with a "-", and the new ones, with a "+".
	Changes []string
	// Body is the file of an export.
	Body string `json:",omitempty"`
}

var exportedAt = regexp.MustCompile(`"exported_at":"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ"`)

func run(t *testing.T, seed string, requests []request) (s state) {
	conn, server := newApp(t, seed)
	b := signIn(server)
	before := dump(conn)
	for _, r := range requests {
		status, body := b.send(r)
		if status >= 500 || status == http.StatusNotFound || status == http.StatusForbidden {
			t.Errorf("%s %s: %d", r.method, r.path, status)
		}
		if strings.Contains(r.path, "export") {
			s.Body = exportedAt.ReplaceAllString(body, `"exported_at":"now"`)
		}
	}
	after := dump(conn)
	s.Changes = []string{}
	for _, row := range before {
		if !slices.Contains(after, row) {
			s.Changes = append(s.Changes, "- "+row)
		}
	}
	for _, row := range after {
		if !slices.Contains(before, row) {
			s.Changes = append(s.Changes, "+ "+row)
		}
	}
	return s
}

func TestStates(t *testing.T) {
	seed := string(must(os.ReadFile(dir + "seed.sql")))
	got := map[string]state{}
	for name, requests := range scenarios {
		t.Run(name, func(t *testing.T) { got[name] = run(t, seed, requests) })
	}
	if *update {
		var out bytes.Buffer
		enc := json.NewEncoder(&out)
		enc.SetEscapeHTML(false)
		enc.SetIndent("", " ")
		check(enc.Encode(got))
		check(os.WriteFile(dir+"states.json", out.Bytes(), 0o644))
		return
	}
	var want map[string]state
	check(json.Unmarshal(must(os.ReadFile(dir+"states.json")), &want))
	if len(want) != len(scenarios) {
		t.Errorf("%d scenarios recorded, %d here", len(want), len(scenarios))
	}
	for name, s := range got { // with -run, the ones that ran
		if !reflect.DeepEqual(s, want[name]) {
			t.Errorf("%s: got %+v\nwant %+v", name, s, want[name])
		}
	}
}
