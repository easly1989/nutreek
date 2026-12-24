-- The start of every scenario of oracle/services: two made-up accounts. The ids are written out, for
-- the scenarios to name them. The password of Alice is set by the Go test.
INSERT INTO users (id, email, password_hash, display_name, created_at, weight_kg, target_kcal, target_protein, target_carbs, target_fat, show_meal_times) VALUES
    (1, 'alice@x.example', 'x', 'Alice "A" <&>', '2026-12-01 10:00:00', 70.5, 2000, 120, 220, 60, 1),
    (2, 'bob@x.example', 'x', 'Bob', '2026-12-01 10:00:00', NULL, NULL, NULL, NULL, NULL, 0);
INSERT INTO ingredients (id, source, name, brand, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by, created_at, unit_weight_g) VALUES
    (1, 'local', 'Oats', NULL, 'g', 380, 13.5, 60.1, 7, 1, '2026-12-01 10:00:00', NULL),
    (2, 'local', 'Egg', 'Farm, "free"', 'g', 143, 12.6, 0.7, 9.5, 1, '2026-12-01 10:00:00', 50),
    (3, 'local', 'Milk', NULL, 'ml', 64, 3.3, 4.8, 3.6, 1, '2026-12-01 10:00:00', NULL),
    (4, 'local', 'Big egg', NULL, 'g', 143, 12.6, 0.7, 9.5, 1, '2026-12-01 10:00:00', 60),
    (5, 'local', 'Rice', NULL, 'g', 350, 7, 78, 0.6, 1, '2026-12-01 10:00:00', NULL),
    (6, 'local', 'Brown rice', NULL, 'g', 340, 7.5, 72, 2.7, 1, '2026-12-01 10:00:00', NULL),
    (7, 'local', 'Bread', NULL, 'g', 265, 9, 49, 3.2, 2, '2026-12-01 10:00:00', NULL);
INSERT INTO ingredient_categories (id, user_id, name, sort_order) VALUES (1, 1, 'Cereals', 0), (2, 1, 'Dairy', 1), (3, 2, 'Bakery', 0);
INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id) VALUES (1, 1, 1), (1, 3, 2);

INSERT INTO recipes (id, user_id, name, description, servings, is_public, created_at, updated_at, is_draft) VALUES
    (1, 1, 'Pancakes', 'Mix, then fry.', 2, 0, '2026-12-01 10:00:00', '2026-12-02 11:30:00', 0),
    (2, 1, 'Rice bowl', NULL, 1, 1, '2026-12-01 10:00:00', '2026-12-01 10:00:00', 0),
    (3, 2, 'Toast', NULL, 1, 1, '2026-12-01 10:00:00', '2026-12-01 10:00:00', 0),
    (4, 2, 'Secret', NULL, 1, 0, '2026-12-01 10:00:00', '2026-12-01 10:00:00', 0),
    (5, 1, 'Pancakes again', NULL, 2, 0, '2026-12-01 10:00:00', '2026-12-01 10:00:00', 1);
INSERT INTO recipe_ingredients (id, recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES
    (1, 1, 1, 100, 0, 'g'), (2, 1, 2, 2, 1, 'pz'), (3, 2, 5, 80, 0, 'g'), (4, 2, 2, 1, 1, 'pz'),
    (5, 3, 7, 60, 0, 'g'), (6, 4, 7, 10, 0, 'g'), (7, 5, 1, 100, 0, 'g'), (8, 5, 2, 2, 1, 'pz');

INSERT INTO nutritionist_plans (id, user_id, name, is_active) VALUES (1, 1, 'Mine', 1), (2, 2, 'His', 1);
INSERT INTO nutritionist_meal_types (id, plan_id, name, sort_order) VALUES (1, 1, 'Breakfast', 0), (2, 1, 'Lunch', 1), (3, 1, 'Dinner', 2), (4, 2, 'Lunch', 0);
INSERT INTO nutritionist_meal_variations (id, meal_type_id, name, sort_order) VALUES (1, 1, NULL, 0), (2, 1, 'Eggs', 1), (3, 2, NULL, 0), (4, 2, 'Bowl', 1), (5, 3, NULL, 0), (6, 4, NULL, 0);
INSERT INTO nutritionist_meal_items (id, variation_id, recipe_id, ingredient_id, quantity, quantity_unit, sort_order) VALUES
    (1, 1, NULL, 1, 60, 'g', 0), (2, 1, NULL, 3, 200, 'ml', 1), (3, 2, NULL, 2, 2, 'pz', 0), (4, 3, NULL, 5, 90, 'g', 0),
    (5, 4, 2, NULL, 1.5, 'g', 0), (6, 5, 1, NULL, 1, 'g', 0), (7, 5, NULL, 6, 70, 'g', 1), (8, 6, NULL, 1, 10, 'g', 0);

INSERT INTO meal_templates (id, user_id, name, is_active, created_at) VALUES (1, 1, 'Usual', 1, '2026-12-01 10:00:00'), (2, 2, 'Of Bob', 1, '2026-12-01 10:00:00');
INSERT INTO meal_template_slots (id, template_id, day_of_week, name, sort_order) VALUES (1, 1, -1, 'Breakfast', 0), (2, 1, -1, 'Lunch', 1), (3, 1, 5, 'Brunch', 0), (4, 2, -1, 'Lunch', 0);
INSERT INTO meal_time_defaults (user_id, name, start_time, end_time) VALUES (1, 'Breakfast', '07:30', '08:00'), (1, 'Lunch', '12:30', NULL);

INSERT INTO household_people (id, user_id, name, target_kcal, sort_order, created_at) VALUES (1, 1, 'Guest', 1600, 0, '2026-12-01 10:00:00'), (2, 1, 'Kid', 1200, 1, '2026-12-01 10:00:00'), (3, 2, 'Other', 1500, 0, '2026-12-01 10:00:00');

-- The weeks of 14, 21 (planned) and 28 December (empty) of Alice, and one of Bob.
INSERT INTO weekly_plans (id, user_id, week_start) VALUES (1, 1, '2026-12-14'), (2, 1, '2026-12-21'), (3, 1, '2026-12-28'), (4, 2, '2026-12-21');
INSERT INTO meals (id, weekly_plan_id, day_of_week, name, sort_order, start_time, end_time, is_reminder, note) VALUES
    (1, 1, 0, 'Breakfast', 0, '07:30', '08:00', 0, ''), (2, 1, 2, 'Lunch', 0, '12:30', NULL, 0, ''),
    (10, 2, 0, 'Breakfast', 0, '07:30', '08:00', 0, ''), (11, 2, 0, 'Lunch', 1, NULL, NULL, 0, ''), (12, 2, 0, 'Vitamin', 0, '08:00', NULL, 1, 'one'),
    (13, 2, 1, 'Dinner', 0, '20:00', NULL, 0, ''), (14, 2, 2, 'Lunch', 0, '12:30', NULL, 0, ''), (15, 2, 3, 'Dinner', 0, NULL, NULL, 0, ''),
    (20, 4, 0, 'Lunch', 0, NULL, NULL, 0, '');
INSERT INTO meal_items (id, meal_id, recipe_id, ingredient_id, quantity, sort_order, quantity_unit, owner_skip) VALUES
    (1, 1, NULL, 1, 50, 0, 'g', 0), (2, 2, 1, NULL, 1, 0, 'g', 0),
    (10, 10, NULL, 1, 60, 0, 'g', 0), (11, 10, NULL, 3, 200, 1, 'ml', 0), (12, 11, 1, NULL, 1, 0, 'g', 0), (13, 11, NULL, 5, 80, 1, 'g', 0),
    (14, 13, NULL, 2, 2, 0, 'pz', 0), (15, 13, NULL, 6, 70, 1, 'g', 0), (16, 14, NULL, 5, 100, 0, 'g', 0), (17, 15, NULL, 4, 3, 0, 'pz', 1),
    (20, 20, NULL, 5, 40, 0, 'g', 0);
INSERT INTO meal_item_customizations (id, meal_item_id, ingredient_id, quantity, sort_order) VALUES (1, 2, 1, 33.3, 0);
INSERT INTO meal_cheat_items (id, meal_id, recipe_id, ingredient_id, quantity, sort_order) VALUES (1, 14, 2, NULL, 1, 0), (2, 14, NULL, 1, 30, 1);
INSERT INTO household_item_quantities (person_id, meal_item_id, quantity) VALUES (1, 10, 45), (2, 14, 1);
INSERT INTO household_meal_skips (person_id, meal_id) VALUES (2, 15);

INSERT INTO shopping_lists (id, user_id, week_start, week_count, created_at) VALUES (1, 1, '2026-12-21', 1, '2026-12-20 09:00:00'), (2, 2, '2026-12-21', 1, '2026-12-20 09:00:00');
INSERT INTO shopping_list_items (id, shopping_list_id, ingredient_id, total_quantity, checked, sort_order, ignored) VALUES
    (1, 1, 1, 100, 1, 0, 0), (2, 1, 2, 300, 0, 1, 0), (3, 1, 3, 500, 0, 2, 1), (4, 1, 5, 200, 0, 3, 0), (5, 1, 6, 154, 1, 4, 0), (6, 1, 4, 180, 0, 5, 0), (7, 2, 5, 40, 0, 0, 0);
INSERT INTO shopping_user_items (id, shopping_list_id, description, quantity_text, quantity, unit, checked, ignored, sort_order, created_at) VALUES
    (1, 1, 'Candles', '4 pz', 4, 'pz', 0, 0, 0, '2026-12-20 09:00:00'), (2, 1, 'candles', '2 pz', 2, 'pz', 1, 0, 1, '2026-12-20 09:00:00'),
    (3, 1, 'rice', '50 g', 50, 'g', 0, 0, 2, '2026-12-20 09:00:00'), (4, 1, 'Salt', 'a bag', NULL, NULL, 0, 1, 3, '2026-12-20 09:00:00'), (5, 2, 'Salt', NULL, NULL, NULL, 0, 0, 0, '2026-12-20 09:00:00');

INSERT INTO weight_logs (id, user_id, measured_at, weight_kg, note, created_at) VALUES (1, 1, '2026-12-21', 70.55, 'after <run> & "rest"', '2026-12-21 07:00:00'), (2, 1, '2026-12-14', 71, NULL, '2026-12-14 07:00:00'), (3, 2, '2026-12-21', 90, NULL, '2026-12-21 07:00:00');
INSERT INTO water_logs (id, user_id, logged_at, amount_ml, created_at) VALUES (1, 1, '2026-12-21', 250, '2026-12-21 08:00:00'), (2, 1, '2026-12-21', 500, '2026-12-21 09:00:00'), (3, 1, '2026-12-20', 300, '2026-12-20 09:00:00');
INSERT INTO workout_logs (id, user_id, activity_id, logged_at, duration_minutes, kcal_burned, note, created_at, at_time) VALUES
    (1, 1, 1, '2026-12-21', 30, 287.3, 'slow', '2026-12-21 18:00:00', '18:00'), (2, 1, 2, '2026-12-21', 45, 210, NULL, '2026-12-21 19:00:00', NULL);

-- Bob depends on Alice, so deleting her account copies, moves and keeps rows. Recipe 5 stays unused.
INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, created_by, created_at) VALUES
 (20,'openfoodfacts','Off thing','g',1,1,1,1,1,'2026-12-01 10:00:00'), (21,'local','Lonely','g',1,1,1,1,1,'2026-12-01 10:00:00'),
 (22,'local','Old','g',1,1,1,1,1,'2026-12-01 10:00:00'), (23,'local','Cat','g',1,1,1,1,1,'2026-12-01 10:00:00');
UPDATE ingredients SET superseded_by = 21 WHERE id = 22;
INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id) VALUES (2, 23, 3);
INSERT INTO shopping_list_order (shopping_list_id, row_key, position) VALUES (2,'i21',0),(2,'i5',1);
INSERT INTO shopping_similar_dismissed (shopping_list_id, key_a, key_b) VALUES (2,'i21','u5'),(2,'i22','u5'),(2,'i5','u5');
INSERT INTO recipes (id, user_id, name, description, servings, is_public, created_at, updated_at, is_draft) VALUES
 (6,2,'Pancakes','own',1,0,'2026-12-01 10:00:00','2026-12-01 10:00:00',0), (7,2,'Pancakes (2)',NULL,1,0,'2026-12-01 10:00:00','2026-12-01 10:00:00',0);
UPDATE recipes SET description = 'public words' WHERE id = 2;
INSERT INTO recipe_photos (recipe_id, photo, thumb, etag) VALUES (1,x'01',x'02','a'),(2,x'03',x'04','b');
-- An old week, so that the statistics of Bob do not change.
INSERT INTO weekly_plans (id, user_id, week_start) VALUES (5, 2, '2025-01-06');
INSERT INTO meals (id, weekly_plan_id, day_of_week, name, sort_order, start_time, end_time, is_reminder, note) VALUES (30, 5, 0, 'Lunch', 0, NULL, NULL, 0, '');
INSERT INTO meal_items (id, meal_id, recipe_id, ingredient_id, quantity, sort_order, quantity_unit) VALUES (30,30,1,NULL,1,1,'g');
INSERT INTO meal_cheat_items (id, meal_id, recipe_id, ingredient_id, quantity, sort_order) VALUES (10,30,2,NULL,1,0),(11,30,1,NULL,2,1);
INSERT INTO nutritionist_meal_items (id, variation_id, recipe_id, ingredient_id, quantity, quantity_unit, sort_order) VALUES (20,6,2,NULL,1,'g',1);
