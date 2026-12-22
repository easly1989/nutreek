package db

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"strings"

	"modernc.org/sqlite"
	sqlite3 "modernc.org/sqlite/lib"

	"github.com/amon2126/nutreek/internal/domain"
)

// ErrUserNotFound is returned by the Get methods when the row does not exist.
var ErrUserNotFound = errors.New("user non trovato")

// ErrEmailAlreadyUsed is returned by CreateUser when the email already exists.
var ErrEmailAlreadyUsed = errors.New("email gia' registrata")

// Users is the users repository.
type Users struct {
	db *sql.DB
}

func NewUsers(db *sql.DB) *Users {
	return &Users{db: db}
}

// Create inserts a new user and returns the id the DB assigned.
// When the email is already taken it returns ErrEmailAlreadyUsed.
func (u *Users) Create(ctx context.Context, email, passwordHash, displayName string) (int64, error) {
	email = strings.ToLower(strings.TrimSpace(email))
	res, err := u.db.ExecContext(ctx,
		`INSERT INTO users (email, password_hash, display_name) VALUES (?, ?, ?)`,
		email, passwordHash, displayName,
	)
	if err != nil {
		if isUniqueViolation(err) {
			return 0, ErrEmailAlreadyUsed
		}
		return 0, fmt.Errorf("insert user: %w", err)
	}
	id, err := res.LastInsertId()
	if err != nil {
		return 0, fmt.Errorf("last insert id: %w", err)
	}
	return id, nil
}

// GetByEmail returns the user with the given email or ErrUserNotFound.
func (u *Users) GetByEmail(ctx context.Context, email string) (*domain.User, error) {
	email = strings.ToLower(strings.TrimSpace(email))
	row := u.db.QueryRowContext(ctx,
		`SELECT id, email, password_hash, display_name, created_at,
		        weight_kg, height_cm, birth_year, sex,
		        target_kcal, target_protein, target_carbs, target_fat,
		        bmi, bmr, activity_level, onboarding_completed_at, tour_dismissed_at,
		        water_target_ml, role, locale, keep_awake, show_meal_times, workouts_in_goal, show_recipe_photos
		 FROM users WHERE email = ?`, email,
	)
	return scanUser(row)
}

// Count returns how many users there are.
func (u *Users) Count(ctx context.Context) (int, error) {
	var n int
	err := u.db.QueryRowContext(ctx, `SELECT count(*) FROM users`).Scan(&n)
	return n, err
}

// GetByID returns the user with the given id or ErrUserNotFound.
func (u *Users) GetByID(ctx context.Context, id int64) (*domain.User, error) {
	row := u.db.QueryRowContext(ctx,
		`SELECT id, email, password_hash, display_name, created_at,
		        weight_kg, height_cm, birth_year, sex,
		        target_kcal, target_protein, target_carbs, target_fat,
		        bmi, bmr, activity_level, onboarding_completed_at, tour_dismissed_at,
		        water_target_ml, role, locale, keep_awake, show_meal_times, workouts_in_goal, show_recipe_photos
		 FROM users WHERE id = ?`, id,
	)
	return scanUser(row)
}

// UserProfileInput collects the fields the profile page can update.
// nil pointers mean "do not change / clear the value".
type UserProfileInput struct {
	WeightKg      *float64
	HeightCm      *float64
	BirthYear     *int
	Sex           *string
	TargetKcal    *float64
	TargetProtein *float64
	TargetCarbs   *float64
	TargetFat     *float64
	BMI           *float64
	BMR           *float64
	ActivityLevel *string
	WaterTargetML int
}

// UpdateProfile updates the user's profile data.
func (u *Users) UpdateProfile(ctx context.Context, id int64, p UserProfileInput) error {
	_, err := u.db.ExecContext(ctx,
		`UPDATE users SET
		   weight_kg      = ?,
		   height_cm      = ?,
		   birth_year     = ?,
		   sex            = ?,
		   target_kcal    = ?,
		   target_protein = ?,
		   target_carbs   = ?,
		   target_fat     = ?,
		   bmi            = ?,
		   bmr            = ?,
		   activity_level = ?,
		   -- 0 = sentinella "non modificare" cosi' i flussi che non gestiscono
		   -- l'idratazione (es. onboarding) non azzerano il target esistente.
		   water_target_ml = CASE WHEN ? > 0 THEN ? ELSE water_target_ml END
		 WHERE id = ?`,
		p.WeightKg, p.HeightCm, p.BirthYear, p.Sex,
		p.TargetKcal, p.TargetProtein, p.TargetCarbs, p.TargetFat,
		p.BMI, p.BMR, p.ActivityLevel, p.WaterTargetML, p.WaterTargetML,
		id,
	)
	if err != nil {
		return fmt.Errorf("update user profile: %w", err)
	}
	return nil
}

func scanUser(row *sql.Row) (*domain.User, error) {
	var user domain.User
	err := row.Scan(
		&user.ID, &user.Email, &user.PasswordHash, &user.DisplayName, &user.CreatedAt,
		&user.WeightKg, &user.HeightCm, &user.BirthYear, &user.Sex,
		&user.TargetKcal, &user.TargetProtein, &user.TargetCarbs, &user.TargetFat,
		&user.BMI, &user.BMR, &user.ActivityLevel, &user.OnboardingCompletedAt, &user.TourDismissedAt,
		&user.WaterTargetML, &user.Role, &user.Locale, &user.KeepAwake, &user.ShowMealTimes, &user.WorkoutsInGoal, &user.ShowRecipePhotos,
	)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, ErrUserNotFound
	}
	if err != nil {
		return nil, fmt.Errorf("scan user: %w", err)
	}
	return &user, nil
}

// UpdateRole changes the user's role ('user' | 'coach').
func (u *Users) UpdateRole(ctx context.Context, id int64, role string) error {
	if role != domain.RoleUser && role != domain.RoleCoach {
		return fmt.Errorf("ruolo non valido: %q", role)
	}
	_, err := u.db.ExecContext(ctx, `UPDATE users SET role = ? WHERE id = ?`, role, id)
	return err
}

// CompleteOnboarding marks the setup wizard as completed for the user.
func (u *Users) CompleteOnboarding(ctx context.Context, id int64) error {
	_, err := u.db.ExecContext(ctx,
		`UPDATE users SET onboarding_completed_at = CURRENT_TIMESTAMP WHERE id = ?`, id)
	return err
}

// ResetOnboarding clears the wizard completion timestamp (for the quick guide).
func (u *Users) ResetOnboarding(ctx context.Context, id int64) error {
	_, err := u.db.ExecContext(ctx,
		`UPDATE users SET onboarding_completed_at = NULL WHERE id = ?`, id)
	return err
}

// DismissTour marks the guided tour as dismissed by the user.
func (u *Users) DismissTour(ctx context.Context, id int64) error {
	_, err := u.db.ExecContext(ctx,
		`UPDATE users SET tour_dismissed_at = CURRENT_TIMESTAMP WHERE id = ?`, id)
	return err
}

// ResetTour clears the tour timestamp (so it can start again).
func (u *Users) ResetTour(ctx context.Context, id int64) error {
	_, err := u.db.ExecContext(ctx,
		`UPDATE users SET tour_dismissed_at = NULL WHERE id = ?`, id)
	return err
}

// SetLocale saves the user's interface language ("" follows the browser).
func (u *Users) SetLocale(ctx context.Context, id int64, locale string) error {
	_, err := u.db.ExecContext(ctx, `UPDATE users SET locale = ? WHERE id = ?`, locale, id)
	return err
}

// SetKeepAwake saves whether the phone screen stays on while a page is open.
func (u *Users) SetKeepAwake(ctx context.Context, id int64, on bool) error {
	v := 0
	if on {
		v = 1
	}
	res, err := u.db.ExecContext(ctx, `UPDATE users SET keep_awake = ? WHERE id = ?`, v, id)
	if err != nil {
		return fmt.Errorf("save keep awake: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrUserNotFound
	}
	return nil
}

// SetShowMealTimes saves whether the printed week and the CSV export get a column
// with the meal times (#236).
func (u *Users) SetShowMealTimes(ctx context.Context, id int64, on bool) error {
	v := 0
	if on {
		v = 1
	}
	res, err := u.db.ExecContext(ctx, `UPDATE users SET show_meal_times = ? WHERE id = ?`, v, id)
	if err != nil {
		return fmt.Errorf("save show meal times: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrUserNotFound
	}
	return nil
}

// SetWorkoutsInGoal saves whether the kcal burned by a day's workouts raise that
// day's goal (#251). Off by default: they stay an estimate beside the day.
func (u *Users) SetWorkoutsInGoal(ctx context.Context, id int64, on bool) error {
	v := 0
	if on {
		v = 1
	}
	res, err := u.db.ExecContext(ctx, `UPDATE users SET workouts_in_goal = ? WHERE id = ?`, v, id)
	if err != nil {
		return fmt.Errorf("save workouts in goal: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrUserNotFound
	}
	return nil
}

// SetShowRecipePhotos saves whether the recipe list shows the photos (#251).
func (u *Users) SetShowRecipePhotos(ctx context.Context, id int64, on bool) error {
	v := 0
	if on {
		v = 1
	}
	res, err := u.db.ExecContext(ctx, `UPDATE users SET show_recipe_photos = ? WHERE id = ?`, v, id)
	if err != nil {
		return fmt.Errorf("save show recipe photos: %w", err)
	}
	if n, _ := res.RowsAffected(); n == 0 {
		return ErrUserNotFound
	}
	return nil
}

// ShoppingGrouping returns how the user wants the shopping list grouped:
// ShoppingGroupNone, ShoppingGroupCategory or ShoppingGroupCustom.
func (u *Users) ShoppingGrouping(ctx context.Context, id int64) (string, error) {
	var g string
	err := u.db.QueryRowContext(ctx, `SELECT shopping_group FROM users WHERE id = ?`, id).Scan(&g)
	if errors.Is(err, sql.ErrNoRows) {
		return ShoppingGroupNone, ErrUserNotFound
	}
	if err != nil {
		return ShoppingGroupNone, fmt.Errorf("read shopping grouping: %w", err)
	}
	return g, nil
}

// SetShoppingGrouping saves the shopping list grouping; anything but a known
// value is refused.
func (u *Users) SetShoppingGrouping(ctx context.Context, id int64, group string) error {
	if group != ShoppingGroupNone && group != ShoppingGroupCategory && group != ShoppingGroupCustom {
		return ErrShoppingGroupInvalid
	}
	_, err := u.db.ExecContext(ctx, `UPDATE users SET shopping_group = ? WHERE id = ?`, group, id)
	return err
}

// The shopping list groupings.
const (
	ShoppingGroupNone     = "none"
	ShoppingGroupCategory = "category"
	ShoppingGroupCustom   = "custom"
)

// ErrShoppingGroupInvalid is returned for a grouping the list does not know.
var ErrShoppingGroupInvalid = errors.New("invalid shopping grouping")

// Delete deletes the user and, through FK cascades, all their data. What other
// accounts have is kept: each gets a copy of the recipes its meals and plans use,
// and the ingredients of the user's that they use stay in the catalog without an
// author. The ones nobody else uses are deleted.
func (u *Users) Delete(ctx context.Context, id int64) error {
	tx, err := u.db.BeginTx(ctx, nil)
	if err != nil {
		return fmt.Errorf("begin tx: %w", err)
	}
	defer func() { _ = tx.Rollback() }()
	if err := handOverRecipes(ctx, tx, id); err != nil {
		return err
	}
	made, err := forgetIngredientAuthor(ctx, tx, id)
	if err != nil {
		return err
	}
	// The user's own plans go first: were their recipes deleted before them, the
	// SET NULL on their items would break the items' CHECK.
	if _, err := tx.ExecContext(ctx, `DELETE FROM nutritionist_plans WHERE user_id = ?`, id); err != nil {
		return fmt.Errorf("delete nutrition plans: %w", err)
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM users WHERE id = ?`, id); err != nil {
		return fmt.Errorf("delete user: %w", err)
	}
	// Only now: what still refers to them belongs to other accounts.
	if err := DeleteUnusedIngredients(ctx, tx, made); err != nil {
		return err
	}
	return tx.Commit()
}

// forgetIngredientAuthor clears the author of the user's ingredients and returns
// the ids of the hand-made ones. Products imported from OpenFoodFacts are the
// shared catalog's, whoever imported them.
func forgetIngredientAuthor(ctx context.Context, tx *sql.Tx, userID int64) ([]any, error) {
	rows, err := tx.QueryContext(ctx, `UPDATE ingredients SET created_by = NULL WHERE created_by = ?
		RETURNING id, source`, userID)
	if err != nil {
		return nil, fmt.Errorf("forget ingredient author: %w", err)
	}
	defer rows.Close()
	var local []any
	for rows.Next() {
		var id int64
		var source string
		if err := rows.Scan(&id, &source); err != nil {
			return nil, fmt.Errorf("scan ingredient: %w", err)
		}
		if source == "local" {
			local = append(local, id)
		}
	}
	return local, rows.Err()
}

// handOverRecipes copies each recipe of owner to every other account that uses it,
// and points that account's meals and plans at its copy.
func handOverRecipes(ctx context.Context, tx *sql.Tx, owner int64) error {
	const (
		theirMeals = `SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE wp.user_id = ?3`
		theirPlans = `SELECT v.id FROM nutritionist_meal_variations v
			JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
			JOIN nutritionist_plans np ON np.id = t.plan_id WHERE np.user_id = ?3`
	)
	rows, err := tx.QueryContext(ctx, `
		SELECT wp.user_id, r.id, r.name FROM meal_items i
		JOIN recipes r ON r.id = i.recipe_id
		JOIN meals m ON m.id = i.meal_id
		JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
		WHERE r.user_id = ?1 AND wp.user_id != ?1
		UNION
		SELECT wp.user_id, r.id, r.name FROM meal_cheat_items i
		JOIN recipes r ON r.id = i.recipe_id
		JOIN meals m ON m.id = i.meal_id
		JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
		WHERE r.user_id = ?1 AND wp.user_id != ?1
		UNION
		SELECT np.user_id, r.id, r.name FROM nutritionist_meal_items i
		JOIN recipes r ON r.id = i.recipe_id
		JOIN nutritionist_meal_variations v ON v.id = i.variation_id
		JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
		JOIN nutritionist_plans np ON np.id = t.plan_id
		WHERE r.user_id = ?1 AND np.user_id != ?1
		ORDER BY 1, 2`, owner)
	if err != nil {
		return fmt.Errorf("recipes used by others: %w", err)
	}
	defer rows.Close()
	type use struct {
		user, recipe int64
		name         string
	}
	var uses []use
	for rows.Next() {
		var h use
		if err := rows.Scan(&h.user, &h.recipe, &h.name); err != nil {
			return fmt.Errorf("scan recipe use: %w", err)
		}
		uses = append(uses, h)
	}
	if err := rows.Err(); err != nil {
		return err
	}

	for _, h := range uses {
		newID, err := copyRecipeTo(ctx, tx, h.recipe, h.user, h.name)
		if err != nil {
			return err
		}
		for _, q := range []string{
			`UPDATE meal_items SET recipe_id = ?1 WHERE recipe_id = ?2 AND meal_id IN (` + theirMeals + `)`,
			`UPDATE meal_cheat_items SET recipe_id = ?1 WHERE recipe_id = ?2 AND meal_id IN (` + theirMeals + `)`,
			`UPDATE nutritionist_meal_items SET recipe_id = ?1 WHERE recipe_id = ?2 AND variation_id IN (` + theirPlans + `)`,
		} {
			if _, err := tx.ExecContext(ctx, q, newID, h.recipe, h.user); err != nil {
				return fmt.Errorf("point at recipe copy: %w", err)
			}
		}
	}
	return nil
}

// UpdatePassword replaces the user's password hash.
func (u *Users) UpdatePassword(ctx context.Context, id int64, newHash string) error {
	_, err := u.db.ExecContext(ctx, `UPDATE users SET password_hash = ? WHERE id = ?`, newHash, id)
	return err
}

// ListAll returns every user ordered by sign-up date.
func (u *Users) ListAll(ctx context.Context) ([]*domain.User, error) {
	rows, err := u.db.QueryContext(ctx,
		`SELECT id, email, password_hash, display_name, created_at,
		        weight_kg, height_cm, birth_year, sex,
		        target_kcal, target_protein, target_carbs, target_fat,
		        bmi, bmr, activity_level, onboarding_completed_at, tour_dismissed_at,
		        water_target_ml, role, locale, keep_awake, show_meal_times, workouts_in_goal, show_recipe_photos
		 FROM users ORDER BY created_at DESC`)
	if err != nil {
		return nil, fmt.Errorf("list all users: %w", err)
	}
	defer rows.Close()
	var out []*domain.User
	for rows.Next() {
		var user domain.User
		err := rows.Scan(
			&user.ID, &user.Email, &user.PasswordHash, &user.DisplayName, &user.CreatedAt,
			&user.WeightKg, &user.HeightCm, &user.BirthYear, &user.Sex,
			&user.TargetKcal, &user.TargetProtein, &user.TargetCarbs, &user.TargetFat,
			&user.BMI, &user.BMR, &user.ActivityLevel, &user.OnboardingCompletedAt, &user.TourDismissedAt,
			&user.WaterTargetML, &user.Role, &user.Locale, &user.KeepAwake, &user.ShowMealTimes, &user.WorkoutsInGoal, &user.ShowRecipePhotos,
		)
		if err != nil {
			return nil, fmt.Errorf("scan user: %w", err)
		}
		out = append(out, &user)
	}
	return out, rows.Err()
}

// isUniqueViolation recognizes SQLite's error codes for a UNIQUE constraint.
// modernc.org/sqlite exposes *sqlite.Error with Code() int.
func isUniqueViolation(err error) bool {
	var sqlErr *sqlite.Error
	if !errors.As(err, &sqlErr) {
		return false
	}
	code := sqlErr.Code()
	return code == sqlite3.SQLITE_CONSTRAINT_UNIQUE || code == sqlite3.SQLITE_CONSTRAINT_PRIMARYKEY
}
