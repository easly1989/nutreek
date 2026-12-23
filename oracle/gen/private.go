package main

import (
	"context"
	"time"
	_ "unsafe" // for go:linkname

	"github.com/amon2126/nutreek/internal/db"
	"github.com/amon2126/nutreek/internal/domain"
	"github.com/amon2126/nutreek/internal/macros"
	"github.com/amon2126/nutreek/internal/off"
	"github.com/amon2126/nutreek/internal/service"
)

// Rules that the Go app does not export, called by their linker name. The types they take are
// repeated here field by field: they must stay the same as those of the pinned commit.

//go:linkname buildShoppingView github.com/amon2126/nutreek/internal/app.buildShoppingView
func buildShoppingView(items []domain.ShoppingListItem, user []shoppingUserItemView, cats map[int64]domain.IngredientCategory, grouping string, order map[string]int) shoppingView

//go:linkname withSimilar github.com/amon2126/nutreek/internal/app.shoppingView.withSimilar
func withSimilar(v shoppingView, dismissed map[string]bool, usage map[int64]int) shoppingView

//go:linkname withShares github.com/amon2126/nutreek/internal/app.shoppingView.withShares
func withShares(v shoppingView, people []db.HouseholdPerson, ownerName string, shares map[int64]map[int64]float64) shoppingView

//go:linkname withPrices github.com/amon2126/nutreek/internal/app.shoppingView.withPrices
func withPrices(v shoppingView, links map[int64]db.StoreLink) shoppingView

//go:linkname similarNames github.com/amon2126/nutreek/internal/app.similarNames
func similarNames(a, b string) bool

//go:linkname userItemQuantity github.com/amon2126/nutreek/internal/app.userItemQuantity
func userItemQuantity(text string) (pieces int, amount string)

//go:linkname buildStatsView github.com/amon2126/nutreek/internal/app.buildStatsView
func buildStatsView(in statsInput) statsView

//go:linkname weightTrend github.com/amon2126/nutreek/internal/app.weightTrend
func weightTrend(lang string, delta float64, span time.Duration) string

//go:linkname formatOptFloat github.com/amon2126/nutreek/internal/app.formatOptFloat
func formatOptFloat(v float64) string

//go:linkname validPerson github.com/amon2126/nutreek/internal/db.validPerson
func validPerson(name string, kcal float64) (string, bool)

//go:linkname validReminder github.com/amon2126/nutreek/internal/db.validReminder
func validReminder(r db.Reminder) bool

//go:linkname fit github.com/amon2126/nutreek/internal/photo.fit
func fit(w, h, limit int) (int, int)

//go:linkname span github.com/amon2126/nutreek/internal/photo.span
func span(i, n, m int) (int, int)

//go:linkname buildFTSMatch github.com/amon2126/nutreek/internal/off.buildFTSMatch
func buildFTSMatch(q string) string

//go:linkname significantWords github.com/amon2126/nutreek/internal/off.significantWords
func significantWords(s string) []string

//go:linkname pendingDeltas github.com/amon2126/nutreek/internal/off.pendingDeltas
func pendingDeltas(index []delta, highWater int64) ([]delta, bool)

//go:linkname fetchIndex github.com/amon2126/nutreek/internal/off.(*Syncer).fetchIndex
func fetchIndex(s *off.Syncer, ctx context.Context) ([]delta, error) //nolint:revive // the receiver comes first

//go:linkname oldestFrom github.com/amon2126/nutreek/internal/off.oldestFrom
func oldestFrom(index []delta) int64

//go:linkname bootstrapReason github.com/amon2126/nutreek/internal/off.bootstrapReason
func bootstrapReason(st *off.State, force bool) string

// delta is off.delta.
type delta struct {
	name     string
	from, to int64 //nolint:unused // the layout is what counts
}

// The types of internal/app/shopping_view.go, shopping_similar.go and shopping_handlers.go.

type shoppingView struct {
	Rows           []shoppingRow
	Skipped        []shoppingRow
	Grouping       string
	Groups         []shoppingGroup
	Cart           []shoppingRow
	SkippedPreview shoppingPreview
	CartPreview    shoppingPreview
	Print          []shoppingRow
	Done           int
	Total          int
	Percent        int
	Rest           int
	Prices         shoppingPrices
}

type shoppingPreview struct {
	Names string
	More  int
}

type shoppingPrice struct {
	Cents       int
	Currency    string
	Packs       int
	Pack        string
	Store       string
	Unavailable bool
}

type shoppingPrices struct {
	Total    int
	Currency string
	Priced   int
	Rows     int
	Stores   string
	Any      bool
}

type shoppingGroup struct {
	Name  string
	Other bool
	Rows  []shoppingRow
}

type shoppingRow struct {
	Auto        *shoppingItemView
	User        *shoppingUserItemView
	Category    string
	Pieces      int
	Amount      string
	EditQty     float64
	EditUnit    string
	PieceWeight float64
	Legacy      bool
	ShowCat     bool
	Reorder     bool
	Ignored     bool
	Similar     *shoppingSimilar
	Key         string
	Shares      []shoppingShare
	Price       *shoppingPrice
	_           string // name
	_           int64  // id
	_           int    // catOrder
}

type shoppingItemView struct{ Item domain.ShoppingListItem }

type shoppingUserItemView struct {
	Item      domain.ShoppingUserItem
	Duplicate bool
}

type shoppingShare struct {
	Name  string
	Color int
	Qty   float64
	Unit  string
}

type shoppingMergeOption struct {
	Keep, Drop string
	Name       string
	Primary    bool
}

type shoppingSimilar struct {
	A, B       string
	OtherName  string
	QtyA, QtyB float64
	Sum        float64
	Unit       string
	HasSum     bool
	Options    []shoppingMergeOption
}

// The types of internal/app/stats_view.go.

type statsWeek struct {
	Start       time.Time
	Total       macros.Macros
	DaysLogged  int
	WorkoutKcal float64
	Workouts    int
	Cheats      int
	WaterML     int
	Adherence   float64
	Planned     bool
}

type statsInput struct {
	Lang          string
	Weeks         []statsWeek
	Weights       []domain.WeightLog
	TDEE          *service.TDEEReport
	TargetKcal    float64
	WaterTargetML int
	StreakDays    int
}

type statsTile struct{ Label, Value, Unit, Sub string }

type statsWeekRow struct {
	Start        time.Time
	DaysLogged   int
	PerDay       macros.Macros
	Adherence    float64
	HasAdherence bool
}

type statsCharts struct {
	Labels       []string
	Target       float64
	TDEE         []*float64
	Prot         []float64
	Carb         []float64
	Fat          []float64
	Adherence    []*float64
	Workout      []float64
	Cheats       []float64
	Water        []float64
	WaterTarget  float64
	WeightLabels []string
	Weight       []float64
}

type statsView struct {
	AvgDayKcal float64
	Tiles      []statsTile
	Rows       []statsWeekRow
	Charts     statsCharts

	HasMacro, HasWeight, HasTDEEChart, HasAdherence bool
	HasWorkout, HasCheats, HasWater                 bool
}
