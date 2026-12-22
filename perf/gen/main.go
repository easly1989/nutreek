// Command gen builds the synthetic performance dataset of
// docs/porting-plan/06-performance-strategy.md section 3.3: a SQLite file
// migrated by the embedded Go migrations and filled from a seed. Every name is
// invented and every address is at example.com.
//
//	go run ./perf/gen --seed 1 --out /path/perf.db --secrets /path/outside/the/repo/users.tsv
//
// The same seed, profile and --now give the same rows. The files are not byte
// identical: bcrypt salts every password hash with random bytes, and the
// passwords themselves are random.
package main

import (
	"context"
	"crypto/rand"
	"database/sql"
	"errors"
	"flag"
	"fmt"
	"io/fs"
	"log"
	mrand "math/rand/v2"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/amon2126/nutreek/internal/auth"
	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/off"
)

// profile is one column of the table in 06 section 3.3; counts are per user
// except users and offProducts. 0 users or offProducts = not fixed yet by the
// plan: the flag has to give it.
type profile struct {
	users, ingredients, imported, recipes, weeks, people, shopWeeks, offProducts int
}

var profiles = map[string]profile{
	"small":  {users: 1, ingredients: 300, imported: 30, recipes: 100, weeks: 12, people: 0, shopWeeks: 1, offProducts: 5000},
	"medium": {ingredients: 300, imported: 30, recipes: 100, weeks: 12, people: 3, shopWeeks: 2},
	"large":  {ingredients: 300, imported: 30, recipes: 100, weeks: 12, people: 6, shopWeeks: 4},
}

var (
	userNames   = []string{"Luca", "Sara"}
	peopleNames = []string{"Anna", "Marco", "Giulia", "Pietro", "Elena", "Davide"}
	brands      = []string{"SYNTH FARM", "PIÙ FINTA", "FIXTURE FOODS", "CÀ INVENTATA", "MOCK MARKET"}
	foods       = []string{"Pane integrale", "Rolled oats", "Caffè macinato", "Jalapeño", "Crème fraîche",
		"Yogurt greco", "Petto di pollo", "Chicken breast", "Salmone affumicato", "Baby spinach",
		"Riso basmati", "Olio extravergine", "Lenticchie rosse", "Peanut butter", "Mozzarella",
		"Dark chocolate", "Pesche", "Sweet potatoes", "Ricotta", "Almond milk"}
	qualities = []string{"bio", "classic", "light", "intero", "wholegrain", "senza lattosio", "fresh", "surgelato",
		"family pack", "delicato", "extra", "della casa", "low salt", "al naturale", "premium"}
	dishes = []string{"Zuppa", "Bowl", "Insalata", "Risotto", "Omelette", "Pasta", "Curry", "Wrap", "Porridge", "Stew"}
	styles = []string{"della nonna", "with greens", "piccante", "al forno", "estiva", "quick", "con ceci", "rustica", "lemony", "d'autunno"}
	// meals of a day, in the user's language (demo seed shapes).
	mealNames = map[string][]string{"it": {"Colazione", "Pranzo", "Spuntino", "Cena"}, "en": {"Breakfast", "Lunch", "Snack", "Dinner"}}
	mealTimes = [][2]string{{"07:30", ""}, {"12:30", "13:30"}, {"16:30", ""}, {"20:00", ""}}
)

func main() {
	seed := flag.Uint64("seed", 1, "seed of the generated data")
	name := flag.String("profile", "small", "small, medium or large")
	out := flag.String("out", "", "SQLite file to create (must not exist)")
	secrets := flag.String("secrets", "", "file that receives the generated logins, outside any repository (must not exist)")
	day := flag.String("now", "2026-12-21", "the dataset's today (YYYY-MM-DD)")
	users := flag.Int("users", 0, "number of users (needed for medium and large)")
	products := flag.Int("off-products", 0, "number of OFF products (needed for medium and large)")
	flag.Parse()

	p, ok := profiles[*name]
	if !ok || *out == "" || *secrets == "" {
		flag.Usage()
		os.Exit(2)
	}
	if *users > 0 {
		p.users = *users
	}
	if *products > 0 {
		p.offProducts = *products
	}
	now, err := time.Parse(time.DateOnly, *day)
	if err != nil {
		log.Fatalf("--now: %v", err)
	}
	if err := generate(context.Background(), p, *seed, now, *out, *secrets); err != nil {
		log.Fatal(err)
	}
}

type failure struct{ err error }

// must and get end the run on the first error; generate turns it back into one.
func must(err error) {
	if err != nil {
		panic(failure{err})
	}
}

func get[T any](v T, err error) T {
	must(err)
	return v
}

type food struct {
	id   int64
	unit string // g, ml or pz
}

type generator struct {
	ctx     context.Context
	db      *sql.DB
	rng     *mrand.Rand
	p       profile
	today   time.Time
	secrets *os.File
}

func inRepository(path string) bool {
	dir := filepath.Dir(get(filepath.Abs(path)))
	for {
		if _, err := os.Stat(filepath.Join(dir, ".git")); err == nil {
			return true
		}
		if dir == filepath.Dir(dir) {
			return false
		}
		dir = filepath.Dir(dir)
	}
}

func generate(ctx context.Context, p profile, seed uint64, now time.Time, out, secrets string) (err error) {
	defer func() {
		if r := recover(); r != nil {
			f, ok := r.(failure)
			if !ok {
				panic(r)
			}
			err = f.err
		}
	}()
	if p.users < 1 || p.offProducts < p.users*p.imported {
		return fmt.Errorf("need --users and --off-products (at least %d per user)", p.imported)
	}
	// db.Open puts the path in a file: URI: these would cut or change it, and the
	// Stat below would look at another file than the one written.
	if strings.ContainsAny(out, "#?%") {
		return fmt.Errorf("%s: the database path cannot hold #, ? or %%", out)
	}
	if _, err := os.Stat(out); !errors.Is(err, fs.ErrNotExist) {
		return fmt.Errorf("%s exists or cannot be read: give a new file", out)
	}
	if inRepository(secrets) {
		return fmt.Errorf("%s is inside a repository: keep the logins outside", secrets)
	}
	f, err := os.OpenFile(secrets, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	defer func() { err = errors.Join(err, f.Close()) }()

	store, err := db.Open(out)
	if err != nil {
		return err
	}
	defer func() { err = errors.Join(err, store.Close()) }()
	must(store.Migrate(ctx))

	g := &generator{ctx: ctx, db: store.DB, rng: mrand.New(mrand.NewPCG(seed, 0)), p: p, today: now, secrets: f}
	g.products()
	var users, plans []int64
	for i := range p.users {
		id, plan := g.user(i)
		users, plans = append(users, id), append(plans, plan)
	}
	if len(users) > 1 { // a coach needs someone else to coach
		coach := db.NewCoachRepository(g.db)
		must(db.NewUsers(g.db).UpdateRole(ctx, users[0], domain.RoleCoach))
		must(coach.AddClient(ctx, users[0], users[1]))
		must(coach.AssignPlan(ctx, users[0], users[1], plans[0]))
	}
	g.settle()
	_, err = g.db.ExecContext(ctx, `PRAGMA wal_checkpoint(TRUNCATE)`)
	return err
}

func (g *generator) exec(query string, args ...any) {
	_, err := g.db.ExecContext(g.ctx, query, args...)
	must(err)
}

func (g *generator) ids(query string, args ...any) []int64 {
	rows := get(g.db.QueryContext(g.ctx, query, args...))
	defer rows.Close()
	var out []int64
	for rows.Next() {
		var id int64
		must(rows.Scan(&id))
		out = append(out, id)
	}
	must(rows.Err())
	return out
}

// label is the i-th unique name made of a word of a and one of b.
func label(a, b []string, i int) string {
	s := a[i%len(a)] + " " + b[(i/len(a))%len(b)]
	if n := i / (len(a) * len(b)); n > 0 {
		s += " " + strconv.Itoa(n+1)
	}
	return s
}

// macros returns kcal, protein, carbs and fat per 100 g inside the bounds of
// R-28 (kcal <= 900, protein+carbs+fat <= 105).
func (g *generator) macros() (kcal, protein, carbs, fat float64) {
	protein = float64(g.rng.IntN(300)) / 10
	carbs = float64(g.rng.IntN(500)) / 10
	fat = float64(g.rng.IntN(200)) / 10
	return float64(int(4*protein + 4*carbs + 9*fat)), protein, carbs, fat
}

func barcode(i int) string { return fmt.Sprintf("200%010d", i) }

// products fills the local OpenFoodFacts copy; the triggers keep its FTS index.
func (g *generator) products() {
	tx := get(g.db.BeginTx(g.ctx, nil))
	defer func() { _ = tx.Rollback() }()
	ins := get(tx.PrepareContext(g.ctx, `INSERT INTO off_products (barcode, product_name, brands, quantity,
		kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, has_full_nutrients, serving_g, updated_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)`))
	defer ins.Close()
	for i := range g.p.offProducts {
		kcal, protein, carbs, fat := g.macros()
		_, err := ins.ExecContext(g.ctx, barcode(i), label(foods, qualities, i), brands[g.rng.IntN(len(brands))],
			fmt.Sprintf("%d g", 100*(1+g.rng.IntN(10))), kcal, protein, carbs, fat, 5*(2+g.rng.IntN(40)), g.today.Unix())
		must(err)
	}
	_, err := tx.ExecContext(g.ctx, `UPDATE off_sync_state SET last_synced_at = ?, products_count = ?, parser_version = ? WHERE id = 1`,
		g.today.Unix(), g.p.offProducts, off.ParserVersion)
	must(err)
	must(tx.Commit())
}

// user creates the i-th account with everything it owns and returns its id and
// its active nutrition plan.
func (g *generator) user(i int) (userID, planID int64) {
	ctx := g.ctx
	name := "Utente " + strconv.Itoa(i+1)
	email := fmt.Sprintf("user%d@example.com", i+1)
	if i < len(userNames) {
		name, email = userNames[i], userNames[i]+"@example.com" // Create lowercases it
	}
	locale := []string{"it", "en"}[i%2]
	password := rand.Text()
	users := db.NewUsers(g.db)
	userID = get(users.Create(ctx, email, get(auth.HashPassword(password)), name))
	_, err := fmt.Fprintf(g.secrets, "%s\t%s\n", get(users.GetByID(ctx, userID)).Email, password)
	must(err)

	weight, height, born, kcal := 60+float64(g.rng.IntN(300))/10, 165.0+float64(g.rng.IntN(20)), 1980+g.rng.IntN(20), 1800+100*float64(g.rng.IntN(8))
	must(users.UpdateProfile(ctx, userID, db.UserProfileInput{WeightKg: &weight, HeightCm: &height, BirthYear: &born, TargetKcal: &kcal, WaterTargetML: 2000}))
	must(users.SetLocale(ctx, userID, locale))
	must(users.CompleteOnboarding(ctx, userID))
	must(users.DismissTour(ctx, userID))
	must(db.NewSubscriptions(g.db).Grant(ctx, userID, "manual", nil, "", ""))

	foodList := g.foods(i, userID)
	recipes := g.recipes(userID, foodList, i == 0)
	names := mealNames[locale]
	planID = g.nutrition(userID, names, foodList, recipes)

	templates := db.NewMealTemplates(g.db)
	tpl := get(templates.Create(ctx, userID, "Settimana tipo"))
	must(templates.SetActive(ctx, tpl, userID))
	weekly := db.NewWeeklyPlans(g.db)
	for n, meal := range names {
		get(templates.AddSlot(ctx, tpl, userID, -1, meal))
		must(weekly.SetMealTimeDefault(ctx, userID, meal, mealTimes[n][0], mealTimes[n][1]))
	}

	g.weeks(userID, planID, names, foodList, recipes)
	g.logs(userID, weight)
	g.shopping(userID)
	return userID, planID
}

func (g *generator) foods(user int, userID int64) []food {
	ctx := g.ctx
	ingredients, categories := db.NewIngredients(g.db), db.NewCategories(g.db)
	var cats []int64
	for _, c := range []string{"Frutta e verdura", "Proteins", "Latticini", "Pantry", "Snack"} {
		cats = append(cats, get(categories.CreateCategory(ctx, userID, c)))
	}
	allergens := g.ids(`SELECT id FROM allergen_tags ORDER BY id`)

	var out []food
	add := func(id int64, unit string) {
		cat := cats[g.rng.IntN(len(cats))]
		must(categories.SetIngredientCategory(ctx, userID, id, &cat))
		if g.rng.IntN(5) == 0 {
			must(categories.SetIngredientAllergens(ctx, id, []int64{allergens[g.rng.IntN(len(allergens))]}))
		}
		out = append(out, food{id, unit})
	}
	for n := range g.p.ingredients {
		unit, stored := domain.UnitGram, "g"
		var pieceG *float64
		switch {
		case n%9 == 8:
			unit, stored = domain.UnitMilliliter, "ml"
		case n%7 == 6:
			w := float64(20 + 10*g.rng.IntN(20))
			pieceG, stored = &w, "pz"
		}
		var brand *string
		if n%3 == 0 {
			brand = &brands[g.rng.IntN(len(brands))]
		}
		kcal, protein, carbs, fat := g.macros()
		add(get(ingredients.CreateLocal(ctx, label(foods, qualities, n), brand, unit, kcal, protein, carbs, fat,
			&userID, pieceG, nil, nil, nil, nil, nil)), stored)
	}
	for n := range g.p.imported {
		i := user*g.p.imported + n
		kcal, protein, carbs, fat := g.macros()
		add(get(ingredients.CreateOFF(ctx, barcode(i), label(foods, qualities, i), &brands[g.rng.IntN(len(brands))],
			domain.UnitGram, kcal, protein, carbs, fat, &userID, nil, nil, nil, nil, nil, nil)), "g")
	}
	return out
}

// amount is a quantity that makes sense in the unit of f.
func (g *generator) amount(f food) float64 {
	if f.unit == "pz" {
		return float64(1 + g.rng.IntN(3))
	}
	return float64(5 * (4 + g.rng.IntN(46)))
}

func (g *generator) recipes(userID int64, foodList []food, public bool) []int64 {
	recipes := db.NewRecipes(g.db)
	var out []int64
	for n := range g.p.recipes {
		id := get(recipes.Create(g.ctx, userID, label(dishes, styles, n), nil, 1+g.rng.IntN(4), public && n%10 == 0))
		for _, k := range g.rng.Perm(len(foodList))[:min(len(foodList), 3+g.rng.IntN(4))] {
			get(recipes.AddItem(g.ctx, id, userID, foodList[k].id, g.amount(foodList[k]), foodList[k].unit))
		}
		out = append(out, id)
	}
	return out
}

// meal is the content of one meal: a serving of a recipe, or a few foods.
func (g *generator) meal(foodList []food, recipes []int64) []db.GeneratedMealItem {
	if len(recipes) > 0 && g.rng.IntN(3) == 0 {
		return []db.GeneratedMealItem{{RecipeID: &recipes[g.rng.IntN(len(recipes))], Quantity: 1, QuantityUnit: "g"}}
	}
	var items []db.GeneratedMealItem
	for range 1 + g.rng.IntN(3) {
		f := foodList[g.rng.IntN(len(foodList))]
		items = append(items, db.GeneratedMealItem{IngredientID: &f.id, Quantity: g.amount(f), QuantityUnit: f.unit})
	}
	return items
}

// nutrition makes the active plan and one more in the library.
func (g *generator) nutrition(userID int64, names []string, foodList []food, recipes []int64) int64 {
	ctx := g.ctx
	plans := db.NewNutritionistPlans(g.db)
	var active int64
	for n, name := range []string{"Piano attivo", "Training days"} {
		plan := get(plans.CreatePlan(ctx, userID, name))
		if n == 0 {
			active = plan
			must(plans.SetActivePlan(ctx, userID, plan))
		}
		for _, meal := range names {
			mealType := get(plans.CreateMealType(ctx, plan, meal))
			for _, variant := range []string{"A", "B"} {
				variation := get(plans.CreateVariation(ctx, plan, mealType, &variant))
				for _, it := range g.meal(foodList, recipes) {
					get(plans.AddItem(ctx, plan, variation, it.RecipeID, it.IngredientID, it.Quantity, it.QuantityUnit))
				}
			}
		}
	}
	return active
}

// weeks plans the history, the current week and the weeks the shopping list
// reaches, with cheats on past days and the household's people.
func (g *generator) weeks(userID, planID int64, names []string, foodList []food, recipes []int64) {
	ctx := g.ctx
	weekly, household := db.NewWeeklyPlans(g.db), db.NewHousehold(g.db)
	var people []int64
	for n := range g.p.people {
		people = append(people, get(household.Add(ctx, userID, peopleNames[n%len(peopleNames)], 1400+100*float64(g.rng.IntN(12)))))
	}
	for w := g.p.weeks; w > -g.p.shopWeeks; w-- {
		start := db.MondayOf(g.today).AddDate(0, 0, -7*w)
		week := get(weekly.GetOrCreateForWeek(ctx, userID, start))
		must(weekly.SetSourcePlan(ctx, week.ID, planID))
		var meals []db.GeneratedMeal
		for day := range 7 {
			for n, name := range names {
				meals = append(meals, db.GeneratedMeal{DayOfWeek: day, Name: name, SortOrder: n, Items: g.meal(foodList, recipes)})
			}
		}
		must(weekly.CreateMeals(ctx, week.ID, userID, meals))
		mealIDs := g.ids(`SELECT id FROM meals WHERE weekly_plan_id = ? ORDER BY day_of_week, sort_order`, week.ID)

		if w > 0 {
			f := foodList[g.rng.IntN(len(foodList))]
			get(weekly.AddCheat(ctx, mealIDs[g.rng.IntN(len(mealIDs))], userID, nil, &f.id, g.amount(f)))
			continue
		}
		items := g.ids(`SELECT i.id FROM meal_items i JOIN meals m ON m.id = i.meal_id WHERE m.weekly_plan_id = ? ORDER BY i.id`, week.ID)
		for _, person := range people {
			must(household.SetSkip(ctx, userID, person, mealIDs[g.rng.IntN(len(mealIDs))], true))
			for range 3 {
				must(household.SetQuantity(ctx, userID, person, items[g.rng.IntN(len(items))], float64(g.rng.IntN(3))))
			}
		}
	}
}

// logs writes water, workouts and weigh-ins for every past day up to today.
func (g *generator) logs(userID int64, weight float64) {
	ctx := g.ctx
	water, weights, workouts := db.NewWaterLogs(g.db), db.NewWeightLogs(g.db), db.NewWorkoutLogs(g.db)
	activities := g.ids(`SELECT id FROM workout_activities WHERE user_id IS NULL ORDER BY id`)
	first := db.MondayOf(g.today).AddDate(0, 0, -7*g.p.weeks)
	for day, n := first, 0; !day.After(g.today); day, n = day.AddDate(0, 0, 1), n+1 {
		for range 3 {
			must(water.Log(ctx, userID, day, 250*(1+g.rng.IntN(3))))
		}
		if wd := day.Weekday(); wd == time.Monday || wd == time.Thursday || wd == time.Saturday {
			get(workouts.CreateWorkoutLog(ctx, userID, activities[g.rng.IntN(len(activities))], day, 30+5*g.rng.IntN(12), "18:30", nil))
		}
		if n%3 == 0 {
			get(weights.LogWeight(ctx, userID, day, float64(int(10*weight)+g.rng.IntN(11)-5)/10, nil))
		}
	}
}

func (g *generator) shopping(userID int64) {
	lists := db.NewShoppingLists(g.db, db.NewWeeklyPlans(g.db))
	list := get(lists.GetOrCreateList(g.ctx, userID, db.MondayOf(g.today), g.p.shopWeeks))
	must(lists.Generate(g.ctx, list.ID, userID))
	for _, item := range []string{"Caffè", "Dish soap", "Acqua frizzante"} {
		get(lists.AddUserItem(g.ctx, list.ID, userID, item, "2"))
	}
}

// settle removes what differs between two runs: Generate inserts the shopping
// rows and their shares in map order, and many columns default to the current
// time.
func (g *generator) settle() {
	tx := get(g.db.BeginTx(g.ctx, nil))
	defer func() { _ = tx.Rollback() }()
	_, err := tx.ExecContext(g.ctx, `
		CREATE TEMP TABLE sorted AS SELECT * FROM shopping_list_items;
		DELETE FROM shopping_list_items;
		INSERT INTO shopping_list_items (shopping_list_id, ingredient_id, total_quantity, checked, ignored, sort_order)
			SELECT shopping_list_id, ingredient_id, total_quantity, ingredient_id % 5 = 0, ignored,
				row_number() OVER (PARTITION BY shopping_list_id ORDER BY ingredient_id) - 1
			FROM sorted ORDER BY shopping_list_id, ingredient_id;
		DROP TABLE sorted;
		CREATE TEMP TABLE sorted AS SELECT * FROM shopping_list_shares;
		DELETE FROM shopping_list_shares;
		INSERT INTO shopping_list_shares SELECT * FROM sorted ORDER BY shopping_list_id, ingredient_id, person_id;
		DROP TABLE sorted;`)
	must(err)
	must(tx.Commit())

	columns := [][2]string{{"ingredients", "last_verified_at"}, {"users", "onboarding_completed_at"}, {"users", "tour_dismissed_at"}}
	rows := get(g.db.QueryContext(g.ctx, `SELECT m.name, p.name FROM sqlite_schema m, pragma_table_info(m.name) p
		WHERE m.type = 'table' AND p.dflt_value IN ('CURRENT_TIMESTAMP', 'datetime(''now'')')`))
	defer rows.Close()
	for rows.Next() {
		var c [2]string
		must(rows.Scan(&c[0], &c[1]))
		columns = append(columns, c)
	}
	must(rows.Err())
	stamp := g.today.Add(12 * time.Hour).Format(time.DateTime)
	for _, c := range columns {
		g.exec(fmt.Sprintf(`UPDATE %q SET %q = ? WHERE %q IS NOT NULL`, c[0], c[1], c[1]), stamp)
	}
}
