# Nutreek — HTTP surface, UI and security-layer audit

Scope: `internal/app` (router + handlers + middleware; the task text says `internal/web` for the router, but the router lives in `internal/app/router.go`, while `internal/web` holds only the embedded templates/static/renderer), `internal/web`, `internal/auth`, `internal/mfa`, `internal/sso`, `internal/config`, `cmd/`, `internal/i18n` (structure), `docs/env-vars.md`, Dockerfile, docker-compose, Makefile, `.github/workflows`. Domain logic and DB are covered by other audits and only referenced here.

Worktree: `C:\repos\nutreek.worktrees\hermes-porting-audit`. All paths below are relative to the repo root. Line numbers refer to this worktree.

Method note: the route table in §1 was extracted mechanically from `internal/app/router.go` (every `r.Get/Post/Handle/Method` plus conditional mounts) and then each handler's file:line was resolved; gate columns were checked against the surrounding `r.Group/r.With/r.Use` blocks. 237 route registrations (236 method+path pairs plus the `/static/*` catch-all).

Key facts at a glance:

- Go 1.27.2 (`go.mod:3`), chi router, `html/template` embedded in the binary, HTMX 2-style attributes + 36 first-party JS files, Tailwind **v3.4.17** (pinned; never upgrade to v4), SQLite via `modernc.org/sqlite`, sessions with `alexedwards/scs/v2` + `sqlite3store`, CSRF with `justinas/nosurf`, WebAuthn via `go-webauthn`, OIDC via `coreos/go-oidc` + `golang.org/x/oauth2`.
- Two build flavours: normal and `-tags demo` (public sandbox; removes login/register, admin/API, owner features — see §3.8 and `cmd/nutreek/demo_on.go`).
- Several features are **conditionally mounted** (passkeys, 2FA, SMTP password reset, OIDC, update checker, demo). A port must reproduce the mount conditions, not just the paths.

## 1. Route table

Source: `internal/app/router.go` (`Router()` ~line 36-489). 237 registrations (236 method+path plus `/static/*`). Gate legend: *public* = no `requireAuth` (handler may still branch on session), *auth* = inside `requireAuth` group, *owner* = `requireOwnerMiddleware` (404 for non-owner), limiters are per IP unless said. Column "Mounted only when" = conditional registration. `back` = redirect to Referer/`next` through `localPath()` (open-redirect guard). Notes column is condensed from handler doc comments (tpl = template#block rendered; redir = redirect target; hdr = header involved). Handler files live in `internal/app/`. A bare `/` handler for signed-out visitors renders `home` (or `demo_entry`).

| # | Method | Path | Handler (file:line) | Gate | Mounted only when | Returns / notes |
|---|---|---|---|---|---|---|
| 1 | HANDLE | `/static/*` | inline @router.go:81 | public |  |  |
| 2 | GET | `/manifest.webmanifest` | `handleManifest` (pwa_handlers.go:24) | public |  | color and icons follow the user's theme (the tema_colore cookie), the splash background the dark mode.; JSON |
| 3 | GET | `/sw.js` | `handleServiceWorker` (pwa_handlers.go:131) | public |  |  |
| 4 | GET | `/healthz` | inline @router.go:87 | public |  |  |
| 5 | GET | `/` | `handleDashboard` (plan_handlers.go:513) | public |  | handles GET / for logged-in users: it shows the current week or the one given by ?start=; tpl: dashboard |
| 6 | POST | `/language` | `handleLanguage` (i18n.go:74) | public |  | (POST /language) saves the language picked in Settings or on a public page: "" follows the browser; redir: localPath(r.PostFormValue(next) |
| 7 | POST | `/demo/session` | inline @router.go:104 | public; StartsPerHour/IP if >0 | demo build only |  |
| 8 | POST | `/demo/as` | `handleDemoAs` (demo_handlers.go:59) | auth | demo build only | signs the visitor in as user_id, one of their own demo group, with no password (#187); anyone else is 404; redir: to |
| 9 | GET | `/login` | `handleLoginForm` (auth_handlers.go:108) | public | non-demo | ; tpl: login; redir: / |
| 10 | POST | `/login` | `handleLogin` (auth_handlers.go:118) | public; 5 attempts/min/IP, every attempt counted, never reset | non-demo | ; tpl: login; redir: /; StatusTooManyRequests |
| 11 | GET | `/register` | `handleRegisterForm` (auth_handlers.go:194) | public | non-demo | ; tpl: register; redir: / |
| 12 | POST | `/register` | `handleRegister` (auth_handlers.go:204) | public; 5/min/IP | non-demo | ; tpl: register; redir: /onboarding |
| 13 | POST | `/login/passkey/begin` | `handlePasskeyLoginBegin` (passkey_handlers.go:108) | public; 20/min/IP (passkey limiter) | non-demo, passkeys on | the challenge for a sign-in; StatusTooManyRequests |
| 14 | POST | `/login/passkey/finish` | `handlePasskeyLoginFinish` (passkey_handlers.go:128) | public; 20/min/IP (passkey limiter) | non-demo, passkeys on | checks the signature and signs the person in |
| 15 | GET | `/login/2fa` | `handleMFAForm` (twofactor_handlers.go:162) | public (pending-MFA session); 10/min/IP (mfa limiter) + 5-failure DB lock | non-demo, 2FA on | the code to type.; tpl: mfa; redir: /login |
| 16 | POST | `/login/2fa` | `handleMFA` (twofactor_handlers.go:212) | public (pending-MFA session); 10/min/IP (mfa limiter) + 5-failure DB lock | non-demo, 2FA on | checks the code; tpl: mfa; redir: /,/login; StatusTooManyRequests |
| 17 | POST | `/login/2fa/email` | `handleMFAEmail` (twofactor_handlers.go:186) | public (pending-MFA session); 10/min/IP (mfa limiter) + 5-failure DB lock | non-demo, 2FA on | sends the email code again.; redir: /login,/login/2fa,/login/2fa?m=email&sent=1 |
| 18 | GET | `/forgot` | `handleForgotForm` (recovery_handlers.go:68) | public; /forgot POST 5/min/IP + 1/min per email | non-demo, SMTP on | asks for the email of the account.; tpl: forgot; redir: / |
| 19 | POST | `/forgot` | `handleForgot` (recovery_handlers.go:81) | public; /forgot POST 5/min/IP + 1/min per email | non-demo, SMTP on | always answers the same, whether the account exists or not; tpl: forgot; redir: /forgot/sent; StatusTooManyRequests |
| 20 | GET | `/forgot/sent` | `handleForgotSent` (recovery_handlers.go:169) | public; /forgot POST 5/min/IP + 1/min per email | non-demo, SMTP on | the same page for everyone.; tpl: forgot_sent |
| 21 | GET | `/reset/{token}` | `handleResetForm` (recovery_handlers.go:176) | public (token in path) | non-demo, SMTP on | the page to choose a new password, if the link still works.; tpl: reset,reset_expired |
| 22 | POST | `/reset/{token}` | `handleReset` (recovery_handlers.go:197) | public (token in path) | non-demo, SMTP on | sets the password and uses the link up; tpl: reset,reset_expired; redir: /login |
| 23 | GET | `/auth/oidc/start` | `handleSSOStart` (sso_handlers.go:55) | 20/min IP | non-demo, OIDC on | sends the browser to the provider; redir: /,target |
| 24 | GET | `/auth/oidc/callback` | `handleSSOCallback` (sso_handlers.go:85) | 20/min IP | non-demo, OIDC on | the provider sends the person back with a code; redir: /auth/oidc/link |
| 25 | GET | `/auth/oidc/link` | `handleSSOLinkForm` (sso_handlers.go:225) | public | non-demo, OIDC on | asks for the password of the account.; tpl: sso_link; redir: /login |
| 26 | POST | `/auth/oidc/link` | `handleSSOLink` (sso_handlers.go:239) | public (pending link in session); shares the login limiter 5/min/IP | non-demo, OIDC on | with the right password the identity is linked for good and the person is signed in.; tpl: sso_link; redir: /login; StatusConflict,StatusTooManyRequests |
| 27 | POST | `/logout` | `handleLogout` (auth_handlers.go:268) | public |  | ; redir: a.signInPath() |
| 28 | GET | `/ingredients` | `handleIngredientsList` (ingredients_handlers.go:399) | auth |  | ; tpl: ingredients_list |
| 29 | GET | `/ingredients/search` | `handleIngredientsSearchPartial` (ingredients_handlers.go:435) | auth; 60/min IP |  | answers HTMX with just the results partial; tpl: ingredients_list#ingredient_results |
| 30 | GET | `/ingredients/new` | `handleIngredientNewForm` (ingredients_handlers.go:918) | auth |  | ; tpl: ingredient_new |
| 31 | POST | `/ingredients` | `handleIngredientCreate` (ingredients_handlers.go:934) | auth; demo cap ingredients |  | ; tpl: ingredient_new; redir: /ingredients |
| 32 | GET | `/ingredients/{id}/edit` | `handleIngredientEditForm` (ingredients_handlers.go:1175) | auth |  | ; tpl: ingredient_edit |
| 33 | POST | `/ingredients/{id}` | `handleIngredientUpdate` (ingredients_handlers.go:1322) | auth |  | ; tpl: ingredient_edit; redir: /ingredients |
| 34 | POST | `/ingredients/{id}/move` | `handleIngredientMoveUses` (ingredients_handlers.go:1251) | auth |  | field into: every use of the ingredient in the viewer's own data moves to the ingredient they chose.; redir: back |
| 35 | POST | `/ingredients/off-import` | `handleIngredientOFFImport` (ingredients_handlers.go:1015) | auth |  | imports by barcode from the "Importa" button; redir: /ingredients |
| 36 | POST | `/ingredients/categories` | `handleCategoryCreate` (categories_handlers.go:14) | auth |  | ; redir: /ingredients |
| 37 | POST | `/ingredients/categories/{id}/delete` | `handleCategoryDelete` (categories_handlers.go:35) | auth |  | ; redir: /ingredients |
| 38 | GET | `/quick/ingredient` | `handleQuickIngredientForm` (quick_handlers.go:39) | auth |  | returns the dialog with the empty form (or filled with errors after a failed POST); tpl: ingredients_list#modal_dialog |
| 39 | POST | `/quick/ingredient` | `handleQuickIngredientCreate` (quick_handlers.go:77) | auth; demo cap ingredients |  | creates the ingredient; tpl: ingredients_list#quick_ingredient_form; hdr: HX-Trigger; StatusNoContent |
| 40 | GET | `/quick/recipe` | `handleQuickRecipeForm` (quick_handlers.go:140) | auth |  | ; tpl: ingredients_list#modal_dialog |
| 41 | POST | `/quick/recipe` | `handleQuickRecipeCreate` (quick_handlers.go:172) | auth; demo cap recipes |  | ; tpl: ingredients_list#quick_recipe_form; hdr: HX-Trigger; StatusNoContent |
| 42 | GET | `/recipes` | `handleRecipesList` (recipes_handlers.go:163) | auth |  | [HTMX]; tpl: recipes_list,recipes_list#recipe_results; redir: a.signInPath(); hdr: HX-Request,HX-Target |
| 43 | GET | `/recipes/new` | `handleRecipeNewForm` (recipes_handlers.go:217) | auth |  | ; tpl: recipe_new |
| 44 | POST | `/recipes/import` | `handleRecipeImport` (recipes_handlers.go:231) | auth | non-demo | handles POST /recipes/import: it downloads the given page, extracts the schema.org/Recipe recipe and re-renders /recipes/new with ; tpl: recipe_new |
| 45 | POST | `/recipes` | `handleRecipeCreate` (recipes_handlers.go:292) | auth; demo cap recipes |  | ; tpl: recipe_new; redir: /recipes/+strconv.FormatInt(id |
| 46 | POST | `/recipes/bulk-delete` | `handleRecipesBulkDelete` (recipes_handlers.go:791) | auth |  | Deletes several recipes in a single call; redir: /recipes |
| 47 | GET | `/recipes/{id}` | `handleRecipeEdit` (recipes_handlers.go:348) | auth |  | ; tpl: recipe_edit |
| 48 | GET | `/recipes/{id}/picker` | `handleRecipePicker` (recipes_handlers.go:584) | auth |  | Renders the picker_results partial in recipe_item mode; tpl: ingredients_list#picker_results; StatusForbidden |
| 49 | GET | `/recipes/{id}/duplicate` | `handleRecipeDuplicateForm` (recipes_handlers.go:828) | auth |  | Renders the modal with the "new name" field prefilled to "Copy of X".; tpl: recipes_list#modal_dialog |
| 50 | POST | `/recipes/{id}/duplicate` | `handleRecipeDuplicate` (recipes_handlers.go:851) | auth; demo cap recipes |  | Validates the new name (required, different from the original, unique) and makes a deep copy; tpl: recipes_list#recipe_duplicate_form; hdr: HX-Redirect; StatusNoContent |
| 51 | POST | `/recipes/{id}` | `handleRecipeUpdate` (recipes_handlers.go:439) | auth |  | handles POST /recipes/{id} (edits the metadata).; redir: /recipes/+strconv.FormatInt(id |
| 52 | POST | `/recipes/{id}/delete` | `handleRecipeDelete` (recipes_handlers.go:768) | auth |  | Counts the occurrences in the weekly plans before the delete, because the FK ON DELETE CASCADE (migration 0008) removes them silen; redir: /recipes |
| 53 | POST | `/recipes/{id}/items` | `handleRecipeAddItem` (recipes_handlers.go:497) | auth |  | Accepts one of: - ingredient_id: id of an ingredient already in the local DB; redir: /recipes/+strconv.FormatInt(id |
| 54 | POST | `/recipes/{id}/items/{itemID}` | `handleRecipeUpdateItem` (recipes_handlers.go:680) | auth |  | a row's quantity editor (#206), same rules as adding; tpl: recipe_edit; redir: saved; StatusForbidden |
| 55 | POST | `/recipes/{id}/items/{itemID}/delete` | `handleRecipeRemoveItem` (recipes_handlers.go:623) | auth |  | (form-driven); redir: /recipes/+strconv.FormatInt(id |
| 56 | GET | `/recipes/{id}/items/{itemID}/replace` | `handleRecipeReplaceForm` (replace_handlers.go:349) | auth |  | [HTMX] the dialog.; tpl: dashboard#replace_dialog; redir: /recipes/+strconv.FormatInt(rec.ID; hdr: HX-Request |
| 57 | GET | `/recipes/{id}/items/{itemID}/replace/results` | `handleRecipeReplaceResults` (replace_handlers.go:364) | auth |  | ; tpl: dashboard#replace_results |
| 58 | POST | `/recipes/{id}/items/{itemID}/replace` | `handleRecipeReplaceItem` (replace_handlers.go:377) | auth |  | field choice; redir: saved |
| 59 | GET | `/recipes/{id}/photo` | `handleRecipePhoto` (recipe_photo_handlers.go:143) | auth |  | and handleRecipePhotoThumb GET /recipes/{id}/photo/thumb serve the JPEG to whoever may see the recipe. |
| 60 | GET | `/recipes/{id}/photo/thumb` | `handleRecipePhotoThumb` (recipe_photo_handlers.go:147) | auth |  |  |
| 61 | POST | `/recipes/{id}/photo` | `handleRecipePhotoUpload` (recipe_photo_handlers.go:66) | auth |  | (multipart, field photo); redir: back; StatusNoContent |
| 62 | POST | `/recipes/{id}/photo/delete` | `handleRecipePhotoDelete` (recipe_photo_handlers.go:129) | auth |  | ; redir: /recipes/+strconv.FormatInt(id |
| 63 | GET | `/onboarding` | `handleOnboardingPage` (onboarding_handlers.go:27) | auth |  | shows the wizard's current step.; tpl: onboarding; redir: / |
| 64 | POST | `/onboarding` | `handleOnboardingStep` (onboarding_handlers.go:70) | auth |  | handles the submit of every step.; redir: /,/onboarding?step=1+restartSuffix,/onboarding?step=2+restar |
| 65 | POST | `/tour/dismiss` | `handleTourDismiss` (tour_handlers.go:7) | auth |  | marks the tour as dismissed; StatusNoContent |
| 66 | POST | `/tour/restart` | `handleTourRestart` (tour_handlers.go:14) | auth |  | clears the dismissed flag and goes back to the dashboard.; redir: / |
| 67 | GET | `/piano-nutrizionale` | `handlePianoNutrizionale` (nutritionist_handlers.go:72) | auth |  | ; tpl: piano_nutrizionale |
| 68 | GET | `/templates` | `handleTemplatesList` (templates_handlers.go:84) | auth |  | handleTemplatesList: the template list lives in the «Template settimanali» tab of the nutrition plan (#122); /templates redirects ; redir: /piano-nutrizionale?tab=template |
| 69 | GET | `/templates/new` | `handleTemplateNewForm` (templates_handlers.go:88) | auth |  | ; tpl: template_new |
| 70 | POST | `/templates` | `handleTemplateCreate` (templates_handlers.go:95) | auth |  | ; tpl: template_new; redir: /templates/+strconv.FormatInt(id |
| 71 | GET | `/templates/{id}` | `handleTemplateEdit` (templates_handlers.go:114) | auth |  | ; tpl: template_edit |
| 72 | POST | `/templates/{id}` | `handleTemplateRename` (templates_handlers.go:165) | auth |  | ; tpl: template_edit; redir: /templates/+strconv.FormatInt(id |
| 73 | POST | `/templates/{id}/activate` | `handleTemplateActivate` (templates_handlers.go:284) | auth |  | ; redir: localPath(r.PostFormValue(next) |
| 74 | POST | `/templates/{id}/delete` | `handleTemplateDelete` (templates_handlers.go:299) | auth |  | ; redir: /piano-nutrizionale?tab=template |
| 75 | POST | `/templates/{id}/slots` | `handleTemplateAddSlot` (templates_handlers.go:191) | auth |  | ; redir: /templates/+strconv.FormatInt(id |
| 76 | POST | `/templates/{id}/slots/{slotID}/delete` | `handleTemplateRemoveSlot` (templates_handlers.go:221) | auth |  | ; redir: /templates/+strconv.FormatInt(id |
| 77 | POST | `/templates/{id}/days/{day}/slots/reorder` | `handleReorderTemplateSlots` (templates_handlers.go:248) | auth |  | [HTMX] Body: ids=12,9,15; redir: /templates/+strconv.FormatInt(id; hdr: HX-Request; StatusConflict,StatusNoContent |
| 78 | POST | `/week/apply-template` | `handleApplyTemplate` (plan_handlers.go:637) | auth |  | instantiates the meals.; redir: /?start=+formatDate(weekStart) |
| 79 | POST | `/week/generate` | `handleGeneratePlan` (planner_handlers.go:16) | auth; feature:auto_plan |  | generates the week's plan automatically, drawing from the pool of variations of the nutrition plan and aiming at the user's macro ; redir: /?start=+formatDate(weekStart) |
| 80 | POST | `/week/copy-previous` | `handleCopyPrevious` (plan_handlers.go:686) | auth |  | Clones meals + meal_items from the previous week's plan into the current plan; redir: /?start=+formatDate(weekStart) |
| 81 | POST | `/week/reset` | `handleResetWeek` (plan_handlers.go:727) | auth |  | deletes every meal of the current week; redir: /?start=+formatDate(weekStart) |
| 82 | GET | `/days/{date}` | `handleDayCard` (plan_handlers.go:1212) | auth |  | returns the full card (+ the OOB day card) for the given day; tpl: dashboard#day_card_with_pill_oob |
| 83 | POST | `/meals` | `handleAddMeal` (plan_handlers.go:800) | auth |  | adds a manual meal to the current plan.; hdr: HX-Request |
| 84 | GET | `/week/add` | `handleAddChooser` (add_handlers.go:87) | auth |  | ; tpl: dashboard#modal_dialog; hdr: HX-Request |
| 85 | GET | `/week/meal` | `handleAddMealForm` (add_handlers.go:92) | auth |  | ; tpl: dashboard#modal_dialog; hdr: HX-Request |
| 86 | GET | `/week/workout` | `handleAddWorkoutForm` (add_handlers.go:98) | auth |  | with the activity and minutes of a recent workout (activity, minutes) to start from.; tpl: dashboard#modal_dialog; hdr: HX-Request |
| 87 | GET | `/week/reminder` | `handleReminderForm` (meal_time_handlers.go:28) | auth |  | [HTMX] the dialog.; tpl: dashboard#modal_dialog; redir: weekDayURL(weekStart; hdr: HX-Request |
| 88 | POST | `/reminders` | `handleAddReminder` (meal_time_handlers.go:54) | auth |  | fields day_of_week, name, note, start_time, end_time.; hdr: HX-Request |
| 89 | POST | `/meals/{mealID}/time` | `handleMealTime` (meal_time_handlers.go:95) | auth |  | fields start_time and end_time: changes a meal's time; the day comes back sorted by it.; hdr: HX-Request |
| 90 | POST | `/meals/reorder` | `handleReorderMeals` (plan_handlers.go:1145) | auth |  | Body: ids=12,9,15  (form-encoded); hdr: HX-Request; StatusConflict |
| 91 | POST | `/meals/{mealID}/delete` | `handleRemoveMeal` (plan_handlers.go:844) | auth |  | ; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 92 | GET | `/meals/{mealID}/items/new` | `handleAddItemForm` (plan_handlers.go:1250) | auth |  | [HTMX]; tpl: meal_item_new,meal_item_new#meal_picker_dialog; hdr: HX-Request |
| 93 | GET | `/meals/{mealID}/picker` | `handleMealPicker` (plan_handlers.go:990) | auth |  | Renders the picker partial (live HTMX) with the filtered rows; tpl: ingredients_list#picker_results,ingredients_list#recipe_picker_results |
| 94 | POST | `/meals/{mealID}/items` | `handleAddMealItem` (plan_handlers.go:871) | auth |  | recipe XOR ingredient; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 95 | POST | `/meals/{mealID}/items/reorder` | `handleReorderMealItems` (plan_handlers.go:1176) | auth |  | ; redir: /?start=+formatDate(weekStart); hdr: HX-Request; StatusConflict |
| 96 | POST | `/meal-items/{itemID}` | `handleUpdateMealItem` (plan_handlers.go:1103) | auth |  | the quantity editor of an item (#206), servings for a recipe, quantity and unit for an ingredient; redir: /?start=+formatDate(weekStart); hdr: HX-Request; StatusConflict |
| 97 | POST | `/meal-items/{itemID}/delete` | `handleRemoveMealItem` (plan_handlers.go:1073) | auth |  | ; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 98 | GET | `/meal-items/{itemID}/move` | `handleMealItemMoveMenu` (move_handlers.go:38) | auth |  | the menu panel of a row, loaded when it opens.; tpl: dashboard#move_menu |
| 99 | POST | `/meal-items/{itemID}/move` | `handleMealItemMove` (move_handlers.go:85) | auth |  | [HTMX] The form names where the row goes: meal_id (a meal of the same week), with ids, the meal's rows in their new order, when it; tpl: dashboard#day_card_with_pill_oob; redir: weekDayURL(weekStart; hdr: HX-Request |
| 100 | GET | `/meal-items/{itemID}/replace` | `handleMealItemReplaceForm` (replace_handlers.go:239) | auth |  | [HTMX] the dialog (HTMX into #modal-host).; tpl: dashboard#replace_dialog; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 101 | GET | `/meal-items/{itemID}/replace/results` | `handleMealItemReplaceResults` (replace_handlers.go:262) | auth |  | ; tpl: dashboard#replace_results |
| 102 | POST | `/meal-items/{itemID}/replace` | `handleMealItemReplace` (replace_handlers.go:279) | auth |  | field choice; hdr: HX-Request |
| 103 | GET | `/meal-items/{itemID}/customize` | `handleMealItemCustomizeForm` (customize_handlers.go:37) | auth |  | Renders the customization dialog for a recipe item.; tpl: dashboard#modal_dialog |
| 104 | POST | `/meal-items/{itemID}/customize` | `handleMealItemCustomizeSave` (customize_handlers.go:61) | auth |  | Saves the item's custom variations; hdr: HX-Redirect; StatusNoContent |
| 105 | POST | `/meal-items/{itemID}/customize/reset` | `handleMealItemCustomizeReset` (customize_handlers.go:110) | auth |  | Removes every customization, restoring the base recipe.; hdr: HX-Redirect; StatusNoContent |
| 106 | POST | `/meals/{mealID}/cheat/items` | `handleAddMealCheat` (cheat_handlers.go:15) | auth |  | recipe XOR ingredient; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 107 | POST | `/meals/{mealID}/cheat/clear` | `handleClearMealCheats` (cheat_handlers.go:122) | auth |  | Removes every cheat of the meal, bringing it back to its "official" state.; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 108 | POST | `/meal-cheat-items/{cheatID}/delete` | `handleRemoveMealCheat` (cheat_handlers.go:89) | auth |  | ; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 109 | GET | `/profile` | `handleProfilePage` (profile_handlers.go:104) | auth |  | shows the personal profile.; tpl: profile |
| 110 | POST | `/profile` | `handleProfileSave` (profile_handlers.go:126) | auth |  | validates and saves the profile data.; tpl: profile; redir: /profile |
| 111 | GET | `/profile/peso` | `handleWeightPage` (weight_handlers.go:45) | auth |  | ; tpl: weight |
| 112 | POST | `/profile/peso` | `handleWeightLog` (weight_handlers.go:88) | auth |  | ; tpl: weight; redir: /profile/peso |
| 113 | POST | `/profile/peso/{id}/delete` | `handleWeightLogDelete` (weight_handlers.go:135) | auth |  | ; redir: /profile/peso |
| 114 | POST | `/allenamento` | `handleWorkoutLog` (workout_handlers.go:20) | auth |  | adds a workout to the day; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 115 | POST | `/allenamento/copy` | `handleWorkoutCopy` (workout_handlers.go:197) | auth |  | repeats the workouts of the day before the date logged_at on that date («As yesterday»).; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 116 | POST | `/allenamento/attivita` | `handleWorkoutActivityCreate` (workout_handlers.go:237) | auth |  | [HTMX] adds an activity of the user's own from the workout dialog («New activity…») and gives the dialog back with it selected, ke; tpl: dashboard#modal_dialog; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 117 | GET | `/allenamento/{id}/edit` | `handleWorkoutEditForm` (workout_handlers.go:113) | auth |  | [HTMX] the dialog that changes the activity and the minutes of a workout.; tpl: dashboard#modal_dialog; redir: weekDayURL(weekStart; hdr: HX-Request |
| 118 | POST | `/allenamento/{id}` | `handleWorkoutLogUpdate` (workout_handlers.go:150) | auth |  | changes the activity and the minutes of a workout; the kcal are worked out again.; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 119 | POST | `/allenamento/{id}/delete` | `handleWorkoutLogDelete` (workout_handlers.go:78) | auth |  | deletes a workout.; hdr: HX-Request |
| 120 | POST | `/water` | `handleWaterLog` (water_handlers.go:17) | auth |  | logs a water intake for the date and answers with the updated widget (HTMX outerHTML on #water-widget-{date}).; tpl: dashboard#water_widget |
| 121 | POST | `/water/delete-last` | `handleWaterDelete` (water_handlers.go:37) | auth |  | undoes the day's last quick log; tpl: dashboard#water_widget |
| 122 | GET | `/stats` | `handleStats` (stats_handlers.go:31) | auth |  | ; tpl: stats |
| 123 | POST | `/tdee/accept` | `handleAcceptTDEESuggestion` (tdee_handlers.go:11) | auth; feature:tdee_adaptive |  | updates the user's target_kcal with the estimated TDEE sent in the form (hidden field "estimated_tdee").; redir: /stats |
| 124 | GET | `/week/{start}/export` | `handleWeekExport` (export_handlers.go:20) | auth |  | ; file download |
| 125 | POST | `/week/{start}/import` | `handleWeekImport` (export_handlers.go:109) | auth |  | ; redir: /?start=+formatDate(weekStart) |
| 126 | GET | `/nutrizionista` | `handleNutritionistPage` (nutritionist_handlers.go:27) | auth |  | ; redir: /piano-nutrizionale |
| 127 | GET | `/nutrizionista/picker` | `handleNutritionistPicker` (nutritionist_handlers.go:388) | auth |  | live search for the inline picker in the Piano Pasti tab; tpl: ingredients_list#picker_results,ingredients_list#recipe_picker_results |
| 128 | POST | `/nutrizionista/meal-types` | `handleNutritionistCreateMealType` (nutritionist_handlers.go:184) | auth |  | ; redir: /piano-nutrizionale |
| 129 | POST | `/nutrizionista/meal-types/{id}/delete` | `handleNutritionistDeleteMealType` (nutritionist_handlers.go:204) | auth |  | ; redir: /piano-nutrizionale |
| 130 | POST | `/nutrizionista/variations` | `handleNutritionistCreateVariation` (nutritionist_handlers.go:223) | auth |  | ; redir: /piano-nutrizionale |
| 131 | POST | `/nutrizionista/variations/{id}/delete` | `handleNutritionistDeleteVariation` (nutritionist_handlers.go:252) | auth |  | ; redir: /piano-nutrizionale |
| 132 | GET | `/nutrizionista/variations/{id}/add-food` | `handleNutritionistAddFoodForm` (nutritionist_handlers.go:348) | auth |  | [HTMX] the dialog with the picker for a variant of the user's plan; tpl: dashboard#modal_dialog; redir: /piano-nutrizionale; hdr: HX-Request |
| 133 | POST | `/nutrizionista/variations/{id}/rename` | `handleNutritionistRenameVariation` (nutritionist_handlers.go:273) | auth |  | an empty name goes back to the main variant.; redir: /piano-nutrizionale |
| 134 | POST | `/nutrizionista/variations/{id}/duplicate` | `handleNutritionistDuplicateVariation` (nutritionist_handlers.go:304) | auth |  | a copy with the same items, named after the original.; redir: /piano-nutrizionale |
| 135 | POST | `/nutrizionista/items` | `handleNutritionistAddItem` (nutritionist_handlers.go:435) | auth |  | ; redir: /piano-nutrizionale |
| 136 | POST | `/nutrizionista/items/{id}/delete` | `handleNutritionistDeleteItem` (nutritionist_handlers.go:510) | auth |  | ; redir: /piano-nutrizionale |
| 137 | GET | `/profile/off-status` | `handleOwnerOFFStatus` (owner_handlers.go:51) | auth + owner (404 for others) | non-demo | the current state of the OFF sync; JSON |
| 138 | POST | `/profile/off-sync` | `handleOwnerOFFRefresh` (owner_handlers.go:103) | auth + owner (404 for others) | non-demo | triggers an OFF sync in the background; StatusAccepted,StatusConflict; JSON |
| 139 | GET | `/shopping-list` | `handleShoppingList` (shopping_handlers.go:74) | auth |  | ; tpl: shopping_list,shopping_list#shop_list |
| 140 | GET | `/shopping-list/suggest` | `handleShoppingSuggest` (shopping_manual.go:101) | auth |  | The items added by hand before that match what is being typed, as a fragment for the list under the field.; tpl: shopping_list#shop_suggest |
| 141 | POST | `/shopping-list/{id}/copy` | `handleShoppingCopy` (shopping_manual.go:121) | auth |  | Body: item (repeated), ids of items added by hand to other lists; redir: back; hdr: HX-Redirect,HX-Request; StatusNoContent |
| 142 | POST | `/shopping-list/{id}/precheck` | `handleShoppingPrecheck` (shopping_precheck.go:16) | auth |  | Body: row (repeated, the row keys) and, for each, st-<key> (have, some or need) plus have-<key> and unit-<key> for «some»; redir: back; hdr: HX-Redirect,HX-Request; StatusNoContent |
| 143 | POST | `/shopping-list/generate` | `handleShoppingGenerate` (shopping_handlers.go:571) | auth |  | ; redir: shoppingListURL(r) |
| 144 | POST | `/shopping-list/grouping` | `handleShoppingGrouping` (shopping_handlers.go:191) | auth |  | Body: group (none or category); redir: shoppingListURL(r) |
| 145 | POST | `/shopping-list/{id}/order` | `handleShoppingOrder` (shopping_handlers.go:207) | auth |  | Body: ids, the row keys the user dragged into order, comma separated; StatusNoContent |
| 146 | POST | `/shopping-list/{id}/merge` | `handleShoppingMerge` (shopping_handlers.go:232) | auth |  | Body: keep, drop (row keys); redir: back,shoppingListURL(r); hdr: HX-Redirect,HX-Request; StatusNoContent |
| 147 | POST | `/shopping-list/{id}/merge/undo` | `handleShoppingMergeUndo` (shopping_handlers.go:305) | auth |  | Puts back the last merge of the list (the toast's «Undo»).; redir: back,shoppingListURL(r); hdr: HX-Redirect,HX-Request; StatusNoContent |
| 148 | POST | `/shopping-list/{id}/similar/dismiss` | `handleShoppingSimilarDismiss` (shopping_handlers.go:332) | auth |  | [HTMX] Body: a, b (row keys); redir: shoppingListURL(r) |
| 149 | POST | `/shopping-list/items/{id}/toggle` | `handleShoppingToggle` (shopping_handlers.go:590) | auth |  | Always goes back to the list: the checked item changes group and the progress changes, so HTMX follows the redirect and takes its |
| 150 | POST | `/shopping-list/items/{id}/ignore` | `handleShoppingIgnore` (shopping_handlers.go:678) | auth |  |  |
| 151 | POST | `/shopping-list/user-items/{id}/ignore` | `handleShoppingUserItemIgnore` (shopping_handlers.go:683) | auth |  |  |
| 152 | POST | `/shopping-list/items/{id}/quantity` | `handleShoppingItemQuantity` (shopping_handlers.go:441) | auth |  | Body: quantity, qty_unit (g, ml or pz); redir: back; hdr: HX-Redirect,HX-Request; StatusNoContent |
| 153 | POST | `/shopping-list/{id}/user-items` | `handleAddShoppingUserItem` (shopping_handlers.go:355) | auth |  | Body: description, quantity_text; redir: back; hdr: HX-Redirect,HX-Request; StatusNoContent |
| 154 | POST | `/shopping-list/{id}/prices` | `handleShoppingPrices` (stores_handlers.go:268) | auth |  | asks the stores the current price and availability of the products behind the list's ingredients, and goes back to it.; redir: shoppingListURL(r) |
| 155 | POST | `/shopping-list/prices-notice` | `handlePricesNotice` (stores_handlers.go:368) | auth |  | closes the notice about indicative prices, for this visit (forever=0) or for good (forever=1).; redir: shoppingListURL(r) |
| 156 | POST | `/shopping-list/user-items/{id}/toggle` | `handleToggleShoppingUserItem` (shopping_handlers.go:528) | auth |  |  |
| 157 | POST | `/shopping-list/user-items/{id}/edit` | `handleShoppingUserItemEdit` (shopping_handlers.go:480) | auth |  | Body: description, quantity, qty_unit; or quantity_text for an item whose quantity is free text; redir: back; hdr: HX-Redirect,HX-Request; StatusNoContent |
| 158 | POST | `/shopping-list/user-items/{id}/delete` | `handleRemoveShoppingUserItem` (shopping_handlers.go:552) | auth |  |  |
| 159 | GET | `/upgrade` | `handleUpgradePage` (admin_panel_handlers.go:297) | auth |  | an information page about the premium features; tpl: upgrade |
| 160 | GET | `/tu` | `handleTuPage` (tu_handlers.go:8) | auth |  | the You page, behind the avatar; tpl: tu |
| 161 | GET | `/settings` | `handleSettingsPage` (settings_handlers.go:107) | auth |  | the index of the pages of Settings.; tpl: settings |
| 162 | GET | `/settings/{section:(aspetto | orari | elenchi | app | account\|sicurezza)}` \| `handleSettingsSection` (settings_handlers.go:117) \| auth \|  \| one page of Settings (aspetto, orari, elenchi, app or account); another name is a 404.; tpl: settings |
| 163 | POST | `/settings/keep-awake` | `handleSettingsKeepAwake` (settings_handlers.go:65) | auth |  | [HTMX] Body: keep_awake (repeated: a hidden 0 and, when the switch is on, a 1); redir: /settings/aspetto; hdr: HX-Request; StatusNoContent |
| 164 | GET | `/settings/notifications` | `handleNotificationsPage` (notifications_handlers.go:39) | auth |  | ; tpl: notifications |
| 165 | POST | `/settings/notifications/reminder` | `handleNotificationsReminder` (notifications_handlers.go:108) | auth |  | field kind (water, gym, meals or custom, with id for one that exists).; redir: /settings/notifications#+kind |
| 166 | POST | `/settings/notifications/delete` | `handleNotificationsCustomDelete` (notifications_handlers.go:166) | auth |  | field id.; redir: /settings/notifications#custom |
| 167 | POST | `/settings/notifications/quiet` | `handleNotificationsQuiet` (notifications_handlers.go:182) | auth |  | quiet_on (a hidden 0 and a 1), quiet_from, quiet_to.; redir: /settings/notifications#silenzio |
| 168 | POST | `/notifications/subscribe` | `handleNotificationsSubscribe` (notifications_handlers.go:214) | auth |  | (JSON, the CSRF token in the header): adds the device and keeps the browser's time zone.; StatusNoContent |
| 169 | POST | `/notifications/unsubscribe` | `handleNotificationsUnsubscribe` (notifications_handlers.go:240) | auth |  | (JSON {endpoint}).; StatusNoContent |
| 170 | POST | `/notifications/test` | `handleNotificationsTest` (notifications_handlers.go:256) | auth |  | sends a notification to the user's devices. |
| 171 | GET | `/settings/household` | `handleHouseholdPage` (household_handlers.go:38) | auth |  | ; tpl: household |
| 172 | POST | `/settings/household` | `handleHouseholdSave` (household_handlers.go:73) | auth |  | (add) and /settings/household/{id} (change): fields name and target_kcal.; redir: /settings/household |
| 173 | POST | `/settings/household/{id}` | `handleHouseholdSave` (household_handlers.go:73) | auth |  | (add) and /settings/household/{id} (change): fields name and target_kcal.; redir: /settings/household |
| 174 | POST | `/settings/household/{id}/delete` | `handleHouseholdDelete` (household_handlers.go:105) | auth |  | ; redir: /settings/household |
| 175 | GET | `/meal-items/{itemID}/people` | `handleHouseholdItemForm` (household_handlers.go:178) | auth |  | [HTMX] the dialog (HTMX into #modal-host).; tpl: dashboard#household_item_dialog; redir: /?start=+formatDate(weekStart); hdr: HX-Request |
| 176 | POST | `/meal-items/{itemID}/people` | `handleHouseholdItemSave` (household_handlers.go:299) | auth |  | one field q_<person id> for each person: empty is the automatic quantity, a number is theirs (0 = not eaten).; hdr: HX-Request |
| 177 | POST | `/meals/{mealID}/people/{personID}/skip` | `handleHouseholdMealSkip` (household_handlers.go:411) | auth |  | field skip (1 = does not eat the meal, 0 = eats it).; hdr: HX-Request |
| 178 | GET | `/settings/stores` | `handleStoresPage` (stores_handlers.go:91) | auth | non-demo | ; tpl: stores |
| 179 | POST | `/settings/stores` | `handleStoresSave` (stores_handlers.go:104) | auth | non-demo | (connect) and /settings/stores/{id} (change): fields name, url and token; on a change an empty token keeps the one stored.; redir: /settings/stores |
| 180 | POST | `/settings/stores/order` | `handleStoresOrder` (stores_handlers.go:216) | auth | non-demo | the sources in a new order (ids=off,3,2, from the drag and the arrows); the answer is the list as saved.; tpl: stores#store_sources |
| 181 | POST | `/settings/stores/builtin/{id}` | `handleStoresBuiltin` (stores_handlers.go:341) | auth | non-demo | connects an integrated store; redir: /settings/stores |
| 182 | POST | `/settings/stores/{id}` | `handleStoresSave` (stores_handlers.go:104) | auth | non-demo | (connect) and /settings/stores/{id} (change): fields name, url and token; on a change an empty token keeps the one stored.; redir: /settings/stores |
| 183 | POST | `/settings/stores/{id}/delete` | `handleStoresDelete` (stores_handlers.go:169) | auth | non-demo | ; redir: /settings/stores |
| 184 | POST | `/settings/stores/{id}/test` | `handleStoresTest` (stores_handlers.go:239) | auth | non-demo | searches the plugin for a common word and says what came back, so a wrong address or token shows at once.; redir: /settings/stores |
| 185 | POST | `/settings/stores/{key}/enabled` | `handleStoresEnabled` (stores_handlers.go:190) | auth | non-demo | turns a source on or off; the key is a plugin's id or "off".; redir: /settings/stores |
| 186 | POST | `/settings/meal-times` | `handleSettingsMealTime` (meal_time_handlers.go:121) | auth |  | fields name, start_time and end_time: the time a meal name gets when it is created (also changes one).; redir: /settings/orari |
| 187 | POST | `/settings/meal-times/delete` | `handleSettingsMealTimeDelete` (meal_time_handlers.go:137) | auth |  | field name.; redir: /settings/orari |
| 188 | POST | `/settings/show-meal-times` | `handleSettingsShowMealTimes` (meal_time_handlers.go:148) | auth |  | a hidden 0 and, when the switch is on, a 1 in show_meal_times.; redir: /settings/orari |
| 189 | POST | `/settings/workouts-in-goal` | `handleSettingsWorkoutsInGoal` (workout_handlers.go:284) | auth |  | a hidden 0 and, when the switch is on, a 1 in workouts_in_goal.; redir: /settings/elenchi |
| 190 | POST | `/settings/recipe-photos` | `handleSettingsRecipePhotos` (recipes_handlers.go:1003) | auth |  | a hidden 0 and, when the switch is on, a 1 in show_recipe_photos.; redir: /settings/elenchi |
| 191 | GET | `/settings/export` | `handleUserDataExport` (settings_handlers.go:200) | auth |  | ; JSON; file download |
| 192 | POST | `/settings/password` | `handleChangePassword` (settings_handlers.go:275) | auth | non-demo | ; tpl: settings; redir: /settings/account?ok=password; StatusTooManyRequests |
| 193 | GET | `/settings/security/totp` | `handleTOTPScan` (twofactor_handlers.go:412) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | step 1, the QR code; tpl: sec_totp_scan |
| 194 | GET | `/settings/security/totp/confirm` | `handleTOTPConfirmForm` (twofactor_handlers.go:458) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | step 2, the code from the app.; tpl: sec_totp_confirm |
| 195 | POST | `/settings/security/totp/confirm` | `handleTOTPConfirm` (twofactor_handlers.go:475) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | a right code turns the app on.; tpl: sec_totp_confirm |
| 196 | POST | `/settings/security/totp/disable` | `handleTOTPDisable` (twofactor_handlers.go:511) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on |  |
| 197 | POST | `/settings/security/email/start` | `handleEmailStart` (twofactor_handlers.go:535) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | mails a code to confirm the address works.; redir: /settings/security/email |
| 198 | GET | `/settings/security/email` | `handleEmailForm` (twofactor_handlers.go:553) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | the code that was mailed.; tpl: sec_email |
| 199 | POST | `/settings/security/email/confirm` | `handleEmailConfirm` (twofactor_handlers.go:565) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | a right code turns the email step on.; tpl: sec_email |
| 200 | POST | `/settings/security/email/disable` | `handleEmailDisable` (twofactor_handlers.go:596) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on |  |
| 201 | POST | `/settings/security/codes` | `handleCodesRegenerate` (twofactor_handlers.go:611) | auth; password re-check where noted (5/min/user) | non-demo, 2FA on | a new set, the old one is void. |
| 202 | GET | `/settings/security/passkeys/new` | `handlePasskeyNew` (passkey_handlers.go:194) | auth | non-demo, passkeys on | the name and the password, then the browser asks.; tpl: sec_passkey_new |
| 203 | POST | `/settings/security/passkeys/begin` | `handlePasskeyAddBegin` (passkey_handlers.go:204) | auth | non-demo, passkeys on | JSON {name, password}; StatusForbidden |
| 204 | POST | `/settings/security/passkeys/finish` | `handlePasskeyAddFinish` (passkey_handlers.go:254) | auth | non-demo, passkeys on | stores the new passkey. |
| 205 | POST | `/settings/security/passkeys/{id}/delete` | `handlePasskeyDelete` (passkey_handlers.go:291) | auth | non-demo, passkeys on | asks for the password. |
| 206 | POST | `/settings/delete-account` | `handleDeleteAccount` (settings_handlers.go:242) | auth | non-demo | ; tpl: settings; redir: /; StatusTooManyRequests |
| 207 | POST | `/settings/api-tokens` | `handleSettingsAPITokenCreate` (settings_handlers.go:157) | auth; feature:api_access | non-demo | ; tpl: settings; redir: /settings/account |
| 208 | POST | `/settings/api-tokens/{id}/revoke` | `handleSettingsAPITokenRevoke` (settings_handlers.go:185) | auth | non-demo | ; redir: /settings/account |
| 209 | GET | `/coach` | `handleCoachDashboard` (coach_handlers.go:39) | auth + role=coach (404) + feature:coach_mode |  | clients, plan library and assignments.; tpl: coach_dashboard |
| 210 | POST | `/coach/clients` | `handleCoachAddClient` (coach_handlers.go:75) | auth + role=coach (404) + feature:coach_mode |  | adds a client by email, or in the demo by client_id among the coach's group. |
| 211 | POST | `/coach/clients/{id}/remove` | `handleCoachRemoveClient` (coach_handlers.go:122) | auth + role=coach (404) + feature:coach_mode |  |  |
| 212 | POST | `/coach/clients/{id}/assign-plan` | `handleCoachAssignPlan` (coach_handlers.go:142) | auth + role=coach (404) + feature:coach_mode |  | assigns (or removes, with an empty plan_id) a plan from the coach's library to the client. |
| 213 | POST | `/coach/plans` | `handleCoachCreatePlan` (coach_handlers.go:181) | auth + role=coach (404) + feature:coach_mode |  | creates a plan in the library. |
| 214 | POST | `/coach/plans/{id}/open` | `handleCoachOpenPlan` (coach_handlers.go:197) | auth + role=coach (404) + feature:coach_mode |  | makes the plan active and opens the /piano-nutrizionale editor (the editor always works on the active plan).; redir: /piano-nutrizionale |
| 215 | POST | `/coach/plans/{id}/rename` | `handleCoachRenamePlan` (coach_handlers.go:216) | auth + role=coach (404) + feature:coach_mode |  |  |
| 216 | POST | `/coach/plans/{id}/delete` | `handleCoachDeletePlan` (coach_handlers.go:240) | auth + role=coach (404) + feature:coach_mode |  | inactive plans only. |
| 217 | GET | `/api/v1/me` | `handleAPIMe` (api_handlers.go:63) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 218 | GET | `/api/v1/week` | `handleAPIWeek` (api_handlers.go:83) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 219 | GET | `/api/v1/ingredients` | `handleAPIIngredients` (api_handlers.go:136) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 220 | GET | `/api/v1/activities` | `handleAPIActivities` (api_handlers.go:271) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 221 | POST | `/api/v1/water` | `handleAPILogWater` (api_handlers.go:174) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 222 | POST | `/api/v1/weight` | `handleAPILogWeight` (api_handlers.go:203) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 223 | POST | `/api/v1/workout` | `handleAPILogWorkout` (api_handlers.go:233) | Bearer API token + feature:api_access (JSON 401/403); NOT in the CSRF exemption (see §2.3 / §7 R-1) | non-demo | ; JSON |
| 224 | POST | `/admin/reconcile-ingredients` | `handleAdminReconcile` (admin_handlers.go:32) | X-Admin-Token header (404 if NUTREEK_ADMIN_TOKEN empty, 403 if wrong) + 30/min/IP; CSRF-exempt via `/admin/*` glob | non-demo | runs a manual RunOnce of the reconciler and returns the stats as JSON; JSON |
| 225 | POST | `/admin/refresh-off-dump` | `handleAdminOFFRefresh` (admin_off_handlers.go:38) | X-Admin-Token header (404 if NUTREEK_ADMIN_TOKEN empty, 403 if wrong) + 30/min/IP; CSRF-exempt via `/admin/*` glob | non-demo | starts a CSV bootstrap of the OFF data in a separate goroutine (it does not block the response); StatusAccepted,StatusConflict; JSON |
| 226 | GET | `/admin/off-status` | `handleAdminOFFStatus` (admin_off_handlers.go:16) | X-Admin-Token header (404 if NUTREEK_ADMIN_TOKEN empty, 403 if wrong) + 30/min/IP; CSRF-exempt via `/admin/*` glob | non-demo | returns the current state of the local OFF copy (last sync, bootstrap and delta, products_count, any error); JSON |
| 227 | GET | `/admin/panel` | `handleAdminPanel` (admin_panel_handlers.go:50) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | ; tpl: admin_panel |
| 228 | GET | `/admin/panel/features` | `handleAdminFeatures` (admin_panel_handlers.go:102) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | the features now live in the Overview; the old address redirects there.; redir: /admin/panel#funzionalita |
| 229 | POST | `/admin/panel/features/{key}/toggle` | `handleAdminFeatureToggle` (admin_panel_handlers.go:106) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | ; redir: /admin/panel#funzionalita |
| 230 | POST | `/admin/panel/features/{key}/premium` | `handleAdminFeaturePremium` (admin_panel_handlers.go:128) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | ; redir: /admin/panel#funzionalita |
| 231 | GET | `/admin/panel/users` | `handleAdminUsers` (admin_panel_handlers.go:174) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | ; tpl: admin_users |
| 232 | POST | `/admin/panel/users/{id}/premium` | `handleAdminUserGrantPremium` (admin_panel_handlers.go:228) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | grants (or reactivates) the premium subscription; redir: /admin/panel/users |
| 233 | POST | `/admin/panel/users/{id}/premium/revoke` | `handleAdminUserRevokePremium` (admin_panel_handlers.go:255) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | revokes the premium subscription (the row stays for auditing).; redir: /admin/panel/users |
| 234 | POST | `/admin/panel/users/{id}/role` | `handleAdminUserRole` (admin_panel_handlers.go:270) | auth + owner (404 for others); CSRF applies to POSTs | non-demo | changes the user's role ('user' / 'coach').; redir: /admin/panel/users |
| 235 | GET | `/admin/update` | `handleUpdateHowTo` (updates_handlers.go:62) | auth + owner (404 for others); CSRF applies to POSTs | non-demo, updates svc | how to update, as a page: the dialog's content for a browser without JS (#167).; tpl: update_howto |
| 236 | POST | `/admin/panel/updates/check` | `handleUpdateCheck` (updates_handlers.go:73) | auth + owner (404 for others); CSRF applies to POSTs | non-demo, updates svc | «Check now».; redir: /admin/panel#aggiornamenti |
| 237 | POST | `/admin/panel/updates/toggle` | `handleUpdateToggle` (updates_handlers.go:83) | auth + owner (404 for others); CSRF applies to POSTs | non-demo, updates svc | «Check every day»; turning it on checks at once.; redir: /admin/panel#aggiornamenti |

Route-table observations:

- **No JSON REST outside `/api/v1`, `/admin/*` (3 token endpoints), `/profile/off-status|off-sync`, `/notifications/*`, passkey/begin|finish and the PWA files**; everything else is HTML (full page, fragment, or 303 redirect with a session flash). HTMX fragments are sent by the same URLs as full pages, branching on `HX-Request` (e.g. `GET /recipes`, `GET /`).
- Static: `/static/*` = `http.FileServer(http.FS(web.Static()))` (router.go:81); `/healthz` returns plain `ok` (router.go:87) and is what `-healthcheck` calls. There is **no** webhook endpoint (no payment/mail webhooks) and **no** websocket/SSE route.
- Method conventions: mutations are always `POST` (even delete/update, `/{id}/delete`); no PUT/PATCH/DELETE routes exist.
- Duplicate registrations: `/settings/household` and `/settings/household/{id}`, `/settings/stores` and `/settings/stores/{id}` share one handler (create vs. update by presence of `{id}`).
- Italian path segments to preserve for URL parity: `/allenamento*`, `/piano-nutrizionale`, `/nutrizionista*`, `/profile/peso`, `/tu`, and settings sections `aspetto|orari|elenchi|app|account|sicurezza` (route regex at router.go; any other section name → 404).
- Admin panel anchors are Italian too (`#funzionalita`, `#aggiornamenti`).


---

## 2. Middleware chain, sessions, cookies, CSRF, rate limiting, headers, CORS

### 2.1 Global chain (order of `r.Use`, `internal/app/router.go:36-76`)

Outermost first:

| # | Middleware | Source | Behaviour |
|---|---|---|---|
| 1 | `chi middleware.Recoverer` | router.go:39 | Turns panics into 500 (chi default plain text, not the styled 500 page). |
| 2 | `limitBody(DemoLimits.MaxBody)` | router.go:40-42, demo_handlers.go:103 | **Demo only**, when MaxBody>0 (default 1 MiB, `NUTREEK_DEMO_MAX_BODY`). 413 if `Content-Length` over max, else `http.MaxBytesReader`. |
| 3 | `chi middleware.StripSlashes` | router.go:43 | `/foo/` → `/foo` internally (no redirect). |
| 4 | `limitPhotoBody` | recipe_photo_handlers.go:22 | Only for `POST /recipes/*/photo`: caps body at `maxPhotoBytes + 64 KiB` **before** nosurf reads the multipart body. |
| 5 | `securityHeaders` | router.go:20-34 | See §2.5. |
| 6 | `SetHeader("X-Nutreek-Build", web.StaticVersion())` | router.go:46 | Every response carries the 12-hex SHA-256 fingerprint of the embedded `/static` tree. `updates.js` compares it to `body[data-build]` after HTMX requests to say "app updated, reload". |
| 7 | `requestIDMiddleware` | router.go:459 | Accepts inbound `X-Request-ID` if 1–64 chars `[A-Za-z0-9_-]`, else generates 8 random bytes hex; echoes in `X-Request-ID`; stores in context. |
| 8 | gzip `middleware.Compress(5, text/html, text/css, text/javascript, application/javascript, application/json, image/svg+xml)` wrapped so that requests with a `Range` header bypass compression | router.go:50-65 | Shopping list is ~300 KB HTML. Images/fonts/manifest are not compressed (manifest type is `application/manifest+json`). |
| 9 | `a.requestLogger` | middleware.go:104 | One `slog` INFO line `http` per request: method, `logPath(path)` (path with tokens masked — see `logPath`), status, bytes (pre-compression), duration_ms. |
| 10 | `a.Sessions.LoadAndSave` | router.go:68 | SCS session load/save. |
| 11 | `a.csrfMiddleware` (nosurf) | middleware.go:19-50 | See §2.3. |
| 12 | `a.loadUserMiddleware` | middleware.go:55 | Loads user by `user_id` from session; invalidates session if password fingerprint mismatch (§3.4); demo: records activity. |
| 13 | `languageMiddleware` | i18n.go:~18-40 | Resolves language: signed-in user's `Locale` → `lang` cookie → `Accept-Language` match → English. Puts it in request context (`i18n.WithLang`). Runs after loadUser on purpose. |

Then `r.NotFound(a.notFound)` (styled 404, router.go:76), static, manifest, sw, healthz, routes.

Per-route middleware (only these exist): `requireAuth` (redirect 303 to `signInPath()` — `/login`, or `/` in demo), `requireOwnerMiddleware` / `requireOwner` (404 for non-owners), `requireFeature(key)`, `requireAPIToken`, `requireAdmin` (X-Admin-Token), per-IP rate limiters, `demoCap(...)` (demo-only create caps), a coach-role check (`coach_handlers.go`, 404 for non-coach).

### 2.2 Sessions & cookies

| Cookie | Set by | Attributes | Content / lifetime |
|---|---|---|---|
| `nutreek_session` | SCS (`cmd/nutreek/main.go:126-133`) | HttpOnly, SameSite=Lax, Path=/, `Secure` iff `NUTREEK_ENV=prod` | Opaque session token; data in SQLite (`sqlite3store.New(store.DB)`, the SCS `sessions` table, migrated by goose). **Lifetime 30 days absolute, idle timeout 7 days.** Demo build overrides: Lifetime 24 h, IdleTimeout = `NUTREEK_DEMO_IDLE` (default 2 h) (`demo_on.go`). `RenewToken` on login/register/SSO/passkey/MFA success (fixation protection). |
| nosurf CSRF cookie (default name `csrf_token`) | nosurf | HttpOnly, SameSite=Lax, Path=/, Secure iff prod, MaxAge 12 h | Per-session masked token; form field `csrf_token` (also header `X-CSRF-Token` accepted by nosurf, unused by the app). |
| `lang` | `handleLanguage` (i18n.go:~87) | HttpOnly, Path=/ | Language for signed-out pages. |
| `tema_modo` (`chiaro`/`scuro`/`sistema`), `tema_colore` (`bosco`/`mare`/`tramonto`/`grafite`) | `theme.js` client-side (and read server-side in `appearance.go`) | not HttpOnly (JS writes them) | Appearance; server renders `data-mode`/`data-accent` on `<html>` so no flash. Legacy `theme` cookie (`forest/ocean/sunset/mono`) is still read and mapped. |

Session keys used (grep `sessionKey*`): `user_id`, pw-stamp (`sessionKeyPwStamp`), `flash` (an i18n key, popped at render time), pending-MFA keys, passkey ceremony data (5 min), SSO state/nonce/verifier + pending link (10 min), demo welcome flag. Exact key names: see `internal/app/helpers.go` / the handler files (not individually listed — unverified).

Session secret: `NUTREEK_SESSION_KEY` (hex, ≥32 bytes) is parsed into `cfg.SessionKey` (config.go:221-243) — **but no non-test code outside config.go reads `SessionKey`** (grep of `*.SessionKey` returned nothing). SCS uses server-side storage with random tokens, so the key is effectively unused today (yet prod startup and compose insist on it). Flagged in §7.

### 2.3 CSRF

- nosurf wraps everything after Sessions. All state-changing forms embed `<input type="hidden" name="csrf_token" value="{{.CSRFToken}}">` (`base.html` has the token available for scripts too; `tour.js` and the queue scripts read it).
- Failure → 403 `CSRF verification failed`, logged at WARN with the nosurf reason (middleware.go:38-45).
- TLS detection for the same-origin Referer check: `r.TLS != nil` or `X-Forwarded-Proto: https` (middleware.go:32-37), so it works behind Caddy/Traefik.
- Exemptions: `ExemptGlob("/admin/*")` and `ExemptGlob("/api/*")` (middleware.go:47-48). nosurf matches with `path.Match`, where `*` does **not** cross `/`. I verified with a Go snippet: `/api/*` does NOT match `/api/v1/water`, `/admin/*` does NOT match `/admin/panel/features/x/toggle`, and `/admin/*` DOES match `/admin/reconcile-ingredients`, `/admin/off-status`, `/admin/refresh-off-dump`. Consequences:
  - **`/admin/panel/**` (session-authenticated owner panel) is correctly CSRF-protected** (and its forms carry tokens).
  - **`POST /api/v1/water|weight|workout` are *not* exempt**: a Bearer-token client without a CSRF cookie/token gets 403 from nosurf before reaching the handler. The code comment at router.go:408 ("exempt from CSRF") is wrong in effect. No test in `internal/app` POSTs to `/api/v1/*` with a Bearer token (`api/v1` appears only in `demo_lockdown_test.go` — which tests demo lockdown of `GET /api/v1/me` — and a few i18n tests). Likely a latent bug; the port should decide deliberately (exempt `/api/v1/` properly). See §7 R-1.
  - HTMX requests carry the token only through hidden inputs in the form (or `hx-include="[name=csrf_token]"` in a few places, e.g. `meal_item_customize_form.html`); there is no global `hx-headers`. The two background queues (`shop_queue.js`, `week_queue.js`) replay the form body (which includes `csrf_token`) from `localStorage`; a stale token (12 h cookie) produces 403 and the queue keeps the item and asks for a reload.

### 2.4 Rate limiting (all in-memory, per process, reset on restart)

Implementation: `ipRateLimiter` (rate_limit.go) = fixed window per key, first hit opens the bucket; prune at most once per window; 429 with `auth.error.too_many_requests`. Key = `remoteIP(r)` = `bucketIP(clientIP(r))`: IPv6 addresses are bucketed by /64; `clientIP` honours `X-Forwarded-For` **only** when the TCP peer is a trusted proxy (loopback or listed in `NUTREEK_TRUSTED_PROXIES`), reads the chain right-to-left, stops at the first unparsable entry; logs a one-time warning when XFF arrives from an unlisted private address.

| Limiter | Limit | Where |
|---|---|---|
| login | 5/min/IP — every attempt counted, **never reset on success** (#338) | `handleLogin` direct call, app.go:118 |
| register | 5/min/IP | router.go:107 (middleware) |
| forgot (IP) | 5/min/IP; plus per-email 1/min (keyed by email, same limiter type) | app.go:137-138 |
| MFA code entry / resend | 10/min/IP **and** DB lockout: `MaxMFAFailures=5` failures → `MFALock=5 min` (db/two_factor.go:15-16) | app.go:140 |
| passkey login begin/finish | 20/min/IP | app.go:141 |
| password re-check (`pwTries`) for security settings (passkey add/delete, 2FA toggles, codes regen) | 5/min (keyed per user per comments in the table of §1) | app.go:142 |
| SSO start/callback | 20/min/IP | router.go:129 |
| ingredient/recipe/store search | 60/min/IP (`searchLimiter`, router.go:138) | search endpoints |
| admin token endpoints | 30/min/IP | router.go:423 |
| demo `POST /demo/session` | `DemoLimits.StartsPerHour` (default 10)/hour/IP | router.go:100-103 |

The stale comment on `reset()` ("called after a successful login") contradicts #338; `reset` is not used by login any more.

### 2.5 Security headers (`router.go:20-34`) — on every response

```
X-Frame-Options: DENY
X-Content-Type-Options: nosniff
Referrer-Policy: strict-origin-when-cross-origin
Permissions-Policy: camera=(self), microphone=()
Content-Security-Policy: default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval';
  style-src 'self' 'unsafe-inline'; img-src 'self' data: https://<off.ThumbHost>; font-src 'self'
```

- **No HSTS and no X-XSS-Protection** are sent (the app leaves HSTS to the reverse proxy). `'unsafe-inline'` for scripts is required by inline `<script>` blocks in `base.html` and several pages. `wasm-unsafe-eval` is for the ZXing barcode WebAssembly reader. No `connect-src`/`frame-ancestors` beyond `default-src 'self'` + `X-Frame-Options`.
- Tests: `internal/app/security_headers_test.go`.

Other response headers by design: `Cache-Control: no-cache` on `/manifest.webmanifest` and `/sw.js`; `Vary: Cookie` on the manifest; `X-Nutreek-Build` and `X-Request-ID` everywhere; HTMX response headers used by the app: `HX-Redirect` (requireFeature 403 for HTMX; `reset.js` mentions it), `HX-Trigger`/`HX-Retarget` may exist in handlers (not exhaustively checked). Static files are served by `http.FileServer(http.FS(web.Static()))` with no explicit `Cache-Control` (embedded FS files have zero mtime → no `Last-Modified`/ETag); caching of `/static` is done by the service worker only (unverified in browsers).

### 2.6 CORS

None. grep for `Access-Control`/`cors` in non-test Go code finds nothing. The API is same-origin/Bearer; no preflight handling. A port that wants third-party browser clients would have to add it.

### 2.7 Special request headers (client ↔ server contract)

| Header | Sent by | Server behaviour |
|---|---|---|
| `HX-Request: true` | HTMX | `requireFeature` answers 403 + `HX-Redirect: /upgrade?da=<key>`; many handlers return fragments vs. full pages. |
| `X-Week-Queue: 1` | `week_queue.js` | `plan_handlers.go:450,750`: handler answers **204** instead of re-rendering the day (page already painted it). |
| `X-Shop-Queue: 1` | `shop_queue.js` | `shopping_handlers.go:411,638`: 204/no flash; refused values are silently dropped. |
| `X-Shop-Refresh: 1` | `shop_queue.js` idle refresh | `shopping_handlers.go:171,180`: returns list HTML without consuming the "merge undo" toast. |
| `X-Admin-Token` | ops scripts | `requireAdmin` constant-time compare to `NUTREEK_ADMIN_TOKEN`; empty token ⇒ endpoint 404. |
| `Authorization: Bearer <token>` | API clients | `requireAPIToken` → `APITokens.Authenticate`. |
| `X-Forwarded-For`, `X-Forwarded-Proto` | proxy | client IP (trusted proxies only), CSRF TLS detection. |
| `X-Request-ID` | proxy/client | echoed if sane. |

---

## 3. AuthN / AuthZ

### 3.1 Local login / signup (`internal/app/auth_handlers.go`, `internal/auth/password.go`)

- **Password hashing**: bcrypt, cost **12** (`auth/password.go`, var `bcryptCost`; tests set `bcrypt.MinCost` via `UseMinimumCostForTests`). Policy: **8–72 bytes** (`len(password)`, bytes not runes; no complexity rules). `VerifyPassword` returns `ErrInvalidCredentials` on mismatch.
- **Login** (`handleLogin`, line 118): rate-limit → `Users.GetByEmail(email)` (email trimmed; case-sensitivity decided in the DB layer — not verified here) → bcrypt compare. Same message `auth.error.invalid_credentials` for unknown user and wrong password (enumeration-safe message, but *timing* differs: no dummy hash for unknown emails — see §7). Status 401 on failure, 429 when limited. If 2FA is configured for the user (`TwoFactor.Get().Enabled()`) → `startMFA` (pending session, redirect to `/login/2fa`), else `RenewToken`, store `user_id` + pw-stamp, flash `auth.flash.logged_in`, 303 `/`.
- **Register** (`handleRegister`, line 204): requires email, display_name, password; `net/mail.ParseAddress` on email; `display_name` ≤ 64 chars; password policy above; `Users.Create` (`ErrEmailAlreadyUsed` → `auth.error.email_taken`, 422); then `RenewToken`, log in, 303 `/onboarding`. Registration is open to anyone (no invitation, no email verification, no captcha); rate limit 5/min/IP.
- **Logout**: `POST /logout` → `Sessions.Destroy` → `signInPath()`.
- **Password-stamp invalidation**: sessions store `pwStamp(user.PasswordHash)`; `loadUserMiddleware` drops the login if the stamp differs (password change/reset logs every other session out). Sessions created before the stamp existed are also dropped. Skipped in demo build (no passwords).
- **Change password**: `POST /settings/password` (settings_handlers.go; 5/min via `pwTries`); **delete account**: `POST /settings/delete-account` (password required; 429 path exists).
- **Owner**: `isOwner(u)` = `strings.EqualFold(u.Email, cfg.OwnerEmail)` (owner_handlers.go:18). No DB role; changing `NUTREEK_OWNER_EMAIL` changes ownership.
- **Roles**: DB column `users.role` ∈ {`user`,`coach`}; owner changes it at `POST /admin/panel/users/{id}/role`. Coach pages require role=coach (404 otherwise) **and** feature `coach_mode`.

### 3.2 Password reset by email (`recovery_handlers.go`; mounted only if SMTP configured: `a.mailOn()`)

`/forgot` (GET form, POST submit, GET `/forgot/sent`), `/reset/{token}` (GET/POST). `resetTTL = 1 h`, `resetGap = 15 min` (an existing younger link is not replaced). Per-IP 5/min and per-email 1/min. Always shows the same "sent" page (anti-enumeration). Token comes in the path (log masking via `logPath`). A successful reset changes the hash ⇒ all sessions die (pw-stamp). Expired/invalid → `reset_expired` page. Email text from `mail.json` catalogs. Tests: `recovery_test.go`.

### 3.3 MFA (`internal/mfa/mfa.go`, `twofactor_handlers.go`, `db/two_factor.go`)

- **TOTP**: RFC 6238, HMAC-SHA1, 6 digits, 30 s period, accepted window ±1 step, replay protection through `lastStep` (a step ≤ last used is refused), constant-time comparison of all three candidates. Secret: random base32 (`NewSecret`), shown as QR **SVG** generated server-side (`QRSVG`) plus grouped text key (`FormatKey`); otpauth URI via `URI`.
- **Recovery codes**: 10 per set (`RecoveryCodes`), two groups of five characters from an alphabet without look-alikes, stored salted+hashed (`NewSalt`, `HashCode`), constant-time `Equal`; regenerate at `POST /settings/security/codes` (old set voided).
- **Email codes**: 6-digit numeric (`NewEmailCode`), TTL 10 min (`emailCodeTTL`), 1/min resend (via the mfa limiter and `handleMFAEmail`); enabling flow `email/start` → `email/confirm`.
- **Flow**: password OK → `startMFA` puts a pending record in the session (`mfaPendingTTL = 10 min`) and 303 `/login/2fa`; code entry `POST /login/2fa` tries TOTP, then email code, then recovery code; failures counted in DB: **5 failures → 5-minute lock** (`MaxMFAFailures`, `MFALock`); success → `RenewToken` + full login. Routes mounted whenever `a.TwoFactor != nil` (main.go:201 always sets it, so effectively always outside demo); enabling the **authenticator app** needs `NUTREEK_SECRET_KEY` (docs/env-vars.md:26; handler check not read in detail). Not available in demo.
- Settings pages: `sec_totp_scan`, `sec_totp_confirm`, `sec_email`, `sec_codes`, entry points in `settings.html`. Enabling/disabling asks for the password (5/min).
- Tests: `internal/mfa/mfa_test.go`, `internal/app/twofactor_test.go`.

### 3.4 Passkeys (WebAuthn) (`passkey_handlers.go`, `static/js/passkey.js`)

Mounted when `a.passkeyOn()` (WebAuthn configured: requires `NUTREEK_BASE_URL`; RP ID = hostname of base URL, RP origin = base URL, display name "Nutreek"; main.go:207). Max 10 passkeys per user, ceremony state in the session with 5-minute TTL (`passkeyCeremonyTTL`). Login: `POST /login/passkey/begin|finish` (public, 20/min/IP) — a passkey login skips MFA. Settings: `GET /settings/security/passkeys/new` (name + password form), JSON `POST .../begin` (`{name,password}`) and `.../finish`, `POST .../{id}/delete` (asks password). JS converts base64url ↔ ArrayBuffer and calls `navigator.credentials`. Tests: `passkey_test.go`.

### 3.5 SSO / OIDC (`internal/sso/sso.go`, `sso_handlers.go`; mounted when `NUTREEK_OIDC_ISSUER` set)

Single generic OIDC provider (Authelia/Keycloak/Authentik style) — **one** provider, configured by env: issuer discovery, scopes `openid profile email`, authorization-code flow with **PKCE S256** and nonce check; id_token claims, falls back to UserInfo; **requires `email_verified == true`** (missing ⇒ refused). Callback matching an existing user email: if `NUTREEK_OIDC_AUTO_CREATE=false` the person must confirm with the local password at `/auth/oidc/link` (pending link in session, `ssoLinkTTL = 10 min`) — otherwise a new account is created when AutoCreate is true and no account matches. Start/callback limited 20/min/IP. Login button label = `NUTREEK_OIDC_NAME`. Verified in `sso_handlers.go`: a callback for an **already-linked** identity (`finishSSOSignIn`, ~line 117) and an auto-created account sign in **without local MFA**; the password-confirmed link path (`handleSSOLink`, ~line 281) **does** run `startMFA` when the user has 2FA. New accounts get a random 32-byte-hex password nobody sees and are sent to `/onboarding`. An existing account with the same email is never auto-linked: registration does not verify emails, so linking needs the account password (rate limited, not reset on success). Tests: `internal/sso/sso_test.go`, `internal/app/sso_test.go`, `internal/config/config_oidc_test.go`.

### 3.6 API tokens (`api_handlers.go`, `middleware.go:138`, `settings_handlers.go:157-185`)

Created/revoked in Settings → Account (`POST /settings/api-tokens`, requires feature `api_access` — only the *create* route has `requireFeature`; revoke deliberately doesn't). Token is shown once; stored hashed (`APITokens.Authenticate(plain)`; hash algorithm in DB layer — not verified). `/api/v1/*`: `requireAPIToken` (401 JSON `missing token` / `invalid token`, 500 `internal error`) → `requireFeature("api_access")` (JSON 403 when blocked; non-HTML/non-HTMX branch — rest of function not read) → forced `Content-Type: application/json`. No per-token scopes, no rate limit on `/api/v1`.

### 3.7 Admin token endpoints (`admin_handlers.go`, `admin_off_handlers.go`)

`POST /admin/reconcile-ingredients`, `POST /admin/refresh-off-dump`, `GET /admin/off-status`: `X-Admin-Token` constant-time compare with `NUTREEK_ADMIN_TOKEN` (whitespace-trimmed); empty config ⇒ 404; wrong ⇒ 403 `invalid admin token`; limiter 30/min/IP. CSRF-exempt via `/admin/*` glob (works for these three because they are one segment deep).

### 3.8 Premium feature gating

- `HasFeature(ctx, user, key)` (features.go:66): (1) `PremiumEnabled=false` ⇒ **always true** (default; `NUTREEK_PREMIUM_ENABLED=false`); (2) owner ⇒ true; (3) feature row `enabled=false` ⇒ false for everyone (kill switch); (4) `is_premium=false` ⇒ true; (5) premium ⇒ requires `Subscriptions.IsActive(user)`; no user ⇒ false; (6) **DB error ⇒ true** (permissive); (7) unknown key ⇒ true.
- Feature list cached in process for **60 s** (`featureCacheTTL`), invalidated on owner toggles (`invalidateFeatureCache`). Multi-instance deployments would lag up to 60 s.
- `requireFeature(key)` (features.go:101): denied → HTMX request (`HX-Request: true`) gets 403 + `HX-Redirect: /upgrade?da=<key>`; request with `Accept: text/html` gets 303 to `/upgrade?da=<key>`; otherwise JSON 403 (rest of function). `GET /upgrade` renders `upgrade.html`.
- **Feature keys** (seeded by migration `0023_features.sql`): `tdee_adaptive` (premium), `auto_plan` (premium), `coach_mode` (premium), `api_access` (premium), `micronutrients` (non-premium). Gating in code: `auto_plan` → `POST /week/generate` (router.go:213); `tdee_adaptive` → `POST /tdee/accept` (router.go:270); `api_access` → `POST /settings/api-tokens` (router.go:378) and all `/api/v1/*`; `coach_mode` → whole `/coach` group (router.go:391). Templates receive `.Features` map for `auto_plan, tdee_adaptive, api_access, coach_mode` only (`premiumFeatureKeys`, auth_handlers.go:53) to hide/lock UI. **`micronutrients` is seeded but nothing in the code checks it** (grep) — dead flag.
- Owner UI: `/admin/panel/features` (toggle `enabled`, toggle `is_premium`), `/admin/panel/users` (grant/revoke premium subscription, change role). Subscriptions are manual (no payment provider found in this scope).
- Owner-only vs. premium vs. role are three independent gates.

### 3.9 Per-user scoping

Every handler under `r.Group(requireAuth)` takes `user := userFromContext(ctx)` and passes `user.ID` to the repository (`Recipes.GetWithItems(ctx, id, user.ID)`, etc.); foreign IDs yield 404/403 (`editableRecipe` → 403 `recipes.error.not_author` when the recipe is visible but not yours — recipes can be shared/viewed by others in the library; ingredients have ownership checks, see `ingredient_ownership_test.go`, `nutritionist_ownership_test.go`). Coach↔client relation: coach routes check client assignment (`coach_handlers.go`). Scoping correctness lives in the DB layer; I verified only the handler side for a sample (recipes, ingredients, coach) — the audit of other handlers relies on tests listed in §6.

### 3.10 Demo build differences (`cmd/nutreek/demo_on.go`, `internal/demo`)

`applyDemo`: refuses to start on a DB that has real users (`demo.Prepare`), session Lifetime 24 h/Idle `NUTREEK_DEMO_IDLE`, clears `OwnerEmail` and `AdminToken`, `PremiumEnabled=false` (everything open), backups off, update checker and push notifier set to nil, `db.ScopeCatalog(store.DB, demo.Peers)` (shared catalog scoped per group), `db.HideProducts`, `a.Demo = svc`, `a.DemoLimits`, then `go svc.Run` (idle sweep ticker + nightly purge of every demo group at **03:00 UTC**, `demo/purge.go:17`). Routes removed in demo: login/register/passkey/2FA/forgot/SSO, admin/API (`mountAdminAndAPI`), stores settings, password/delete-account/api-tokens, recipe import, off-status/sync, update pages. Routes added: `POST /demo/session` (rate-limited), `POST /demo/as` (switch between users in the visitor's own demo group, no password). CI tests the demo tag (`go test -tags demo ./cmd/nutreek/`).

---

## 4. UI inventory

### 4.1 Rendering architecture (`internal/web/render.go`, `embed.go`, `pwa.go`)

- All assets are `//go:embed`-ed (templates, static, i18n locales, migrations). `web.Templates()` / `web.Static()`; no external files at runtime.
- `Renderer` builds one template set **per language × page**: each page = `layouts/base.html` + all `partials/*.html` + `pages/<name>.html`; `t` function bound to the language; pages define blocks `title`, `content`, optional `scripts`, `topbar_actions`, `page_width`. `Render(w, r, status, page, data)` for full pages; partial rendering for HTMX fragments (named `define` blocks e.g. `day_card`, `shop_list`, `picker_results`).
- Template funcs include `t`, `navTo`/`navSection`, `build` (static version), money/number formatters (`format_test.go`, `render_test.go`).
- Page data structs embed `authPageData` from `baseData(r)` (auth_handlers.go:55): `User, CSRFToken, Flash (popped session flash, translated), Appearance, ActiveNav, ShowTour (dashboard only, when `TourDismissedAt==nil`), IsOwner, SSOName, PasskeyOn, MailOn, TwoFactorOn, Features, Update (owner update card), Demo*`.
- Layout (`base.html`, 381 lines): left sidebar on desktop (collapsible, state kept in `localStorage` and read in `<head>` before first paint) with 4 sections — **Week `/`, Shopping `/shopping-list`, Library `/recipes`, Progress `/stats`** — plus bottom tab bar on phones (same 4), topbar actions, flash toast, error toast area (`htmx:responseError` → 429 "too many" / server code, `htmx:sendError` → offline toast), shared `#modal-host` / `#modal-host-2` / `#scanner` dialogs, update banner/dialog, demo band, SVG icon sprite, tour data. Public pages (`login`, `register`, `home`, …) are rendered with `Bare`/no sidebar.
- Static ids: modals are `<dialog data-modal>` inserted into `[data-modal-host]`; `modal.js` auto-`showModal()`s.

### 4.2 Pages (internal/web/templates/pages) — user flow, forms, HTMX

(forms/csrf counts from a scan; "hx" lists the HTMX attributes found in the template itself — most interaction attributes also live in the partials in §4.3.)

| Template | Route(s) | Flow / content | Forms & validation | HTMX / JS |
|---|---|---|---|---|
| `home` | `GET /` signed-out (non-demo) | marketing landing with 4 screenshots (`static/img/home-settimana*.webp`, en/it, phone/desktop) | none | — |
| `demo_entry` | `GET /` signed-out (demo) | "start demo" | 1 form → `POST /demo/session` | — |
| `login` | `/login` | email+password, passkey button, SSO button, links to register/forgot | 1 form; server errors 401/429 rendered in-page | `passkey.js`, `pw_toggle` partial |
| `register` | `/register` | email, display name, password | server validation 422 (required, email syntax, name ≤ 64, password 8–72) | `pw_toggle` |
| `forgot`, `forgot_sent`, `reset`, `reset_expired` | recovery | | 1 form each | |
| `mfa` | `/login/2fa` | code entry; "send email code"; recovery-code option | 3 forms | — |
| `sso_link` | `/auth/oidc/link` | confirm password to link identity | 1 form | |
| `onboarding` | `/onboarding` | 5-step wizard (sex/age/height/weight/goal/activity → TDEE, macros) | 5 form fragments (`onboarding_step1..5`) with hidden carry-over; JS (`profile.js`, 18 KB, estimates TDEE live) | |
| `dashboard` | `/` signed-in | **Week view**: week navigation (`?start=`), day tabs (`#timeline-pills`), day panel (`#day-panel section[data-day]`), week totals; per-day meals, items, workouts, water, cheat items, household columns | add-menu, week actions (apply template, copy previous, reset, auto-generate [premium]) | day tabs `hx-get=/days/{date}` → `#day-panel` innerHTML + OOB pill + `hx-push-url`; add button → `#modal-host`; `day_tabs.js`, `day_swipe.js`, `week_queue.js`, `dnd.js`, `household.js`, `tour.js` |
| `meal_item_new` | `/meals/{id}/items/new` | picker dialog body: tabs (ingredients / recipes / quick create), search, barcode scan | | `#modal-host-2`, `trigger=load`, `picker.js`, `ingredient_search.js`, `scanner.js` |
| `shopping_list` | `/shopping-list` | generated from the week; sections (to buy / not needed / in cart), tick, ignore, quantity sheets, manual items, merge similar (with undo toast), copy to another week, grouping (category/store), price/store compare, precheck ("do I have it?"), progress card, reorder, swipe | 18 forms (all HTMX) | `hx-target="#shop-list"`+`hx-select="#shop-list"`+`hx-swap=outerHTML` (13×); search suggest `hx-trigger="input changed delay:200ms"` → `#shop-suggest`; `shop_queue.js` (offline queue), `shop_sections.js`, `shop_progress.js`, `sheet.js`, `swipe.js`, `reorder.js`, `manual.js`, `precheck.js`, `busy_bar.js` |
| `recipes_list` | `/recipes` | library tab; live search `hx-get=/recipes` `input changed delay:200ms, search` → `#recipe-results` outerHTML + `hx-push-url`; bulk delete; import | 3 forms | duplicate dialog via `#modal-host` |
| `recipe_new`, `recipe_edit` | | name, servings, steps, items; photo upload (resized client side to JPEG); item replace dialog; duplicate dialog; quick ingredient dialog | server validation, ownership 403 | `recipe_photo.js`, `replace.js`, `picker.js`, `scanner.js` |
| `ingredients_list`, `ingredient_new`, `ingredient_edit` | `/ingredients*` | own + shared catalog, categories, OFF import, search with local+OFF debounce | many numeric fields incl. optional micronutrients (`ingredient_fields` partial) | `ingredient_search.js` (double debounce: local every keystroke, OFF after typing stops) |
| `templates`: `template_new`, `template_edit` | `/templates*` | weekly plan templates, slots per day, activate | 6 forms | `dnd.js` reorder |
| `piano_nutrizionale` | `/piano-nutrizionale`, `/nutrizionista*` | nutritionist plan: meal types, variations, foods; add-food dialog | 6 forms | `#modal-host`, `plan_food_picker` |
| `profile` | `/profile` | body data, goals, macro split, kcal target (live calc) | 1 big form | `profile.js` |
| `weight` | `/profile/peso` | weight log + chart + range | 2 forms | `charts.js` (inline SVG from `<script type=application/json id=chart-data>`) |
| `stats` | `/stats` | progress tabs, charts, adaptive-TDEE card | 1 form | `charts.js` |
| `settings` | `/settings`, `/settings/{section}` (aspetto/…, inline route) | appearance (mode × accent), language, units/options (meal times, workouts in goal, keep awake), security (password, 2FA, passkeys), API tokens, export, app install, delete account, stores link, household link, notifications link | 16 forms | `theme.js`, `pwa.js`, `awake.js`, `confirm.js`, `profile.js` |
| `stores` | `/settings/stores` | price sources: built-in + custom (URL templates), order, enable, "test" | 8 forms | |
| `household` | `/settings/household` | people sharing meals (names, kcal share) | 3 forms | |
| `notifications` | `/settings/notifications` | device card (push subscribe), reminders (days/time/message), quiet hours | 7 forms | `notifications.js`; sw.js push handler |
| `sec_totp_scan`, `sec_totp_confirm`, `sec_email`, `sec_codes`, `sec_passkey_new` | `/settings/security/*` | 2FA/passkey setup | | `passkey.js` |
| `upgrade` | `/upgrade?da=` | explains premium (no payment flow) | none | |
| `admin_panel`, `admin_users` | `/admin/panel*` | owner overview (OFF sync card, features, updates), users/premium/role | 4+3 forms | `off_sync.js`, `updates.js` |
| `update_howto` | `/admin/update` | how to update the container | | |
| `coach_dashboard` | `/coach` | clients, plan library, assignment | 8 forms | |
| `tu` | `/tu` | "You" page: account hub (sign out, links, owner update card) | 2 forms | `updates.js` |
| `error_404`, `error_500` | | styled errors via `error_page` partial | | |

(`/week/{start}/export|import`, `/settings/export` serve file downloads/uploads, no page.)

### 4.3 Partials (internal/web/templates/partials) — HTMX fragments

`add_chooser` (the "+ add" dialog: meal / reminder / workout forms), `day_card` (433 lines: day, meals, items, macro bars, `week_totals`, `day_card_with_pill_oob`), `day_pill`, `water_widget` (`hx-post=/water` and `/water/delete-last` → `#water-widget-{date}` outerHTML), `household` (per-item people dialog), `ingredient_fields`, `ingredient_results`, `picker_results` (rows, barcode block, sections, store price), `recipe_picker_results`, `plan_food_picker`, `quick_ingredient_form` / `quick_recipe_form` (`hx-post` → `target=this`, swap `outerHTML`), `recipe_duplicate_form`, `meal_item_customize_form`, `move_menu`, `replace` (dialog + results, `hx-trigger=load` to fetch suggestions), `reminder_form`, `modal_dialog`, `password_toggle`, `chart_text`, `subnav` (library/progress tabs), `admin_tabs`, `error_page`, `tour_data`, `update_howto`.

HTMX inventory (from the scan; counts approximate and template-source level): ~72 `hx-swap` (outerHTML ×38, innerHTML ×33, none ×1), ~70 `hx-target` (`#modal-host` ×20, `#shop-list` ×13, `closest section[data-day]` ×11, `#day-panel section[data-day]` ×8, `this` ×5, `#modal-host-2` ×4), ~40 `hx-post`, ~32 `hx-get`, 14 `hx-select`, 7 `hx-trigger` (load ×3, `input changed delay:200ms` ×2, click once, change), 2 `hx-swap-oob`, 2 `hx-push-url`, 2 `hx-include`, 2 `hx-confirm`. The dominant pattern: **a POST returns the re-rendered day card (`section[data-day]`) or the whole `#shop-list`, swapped as outerHTML** — i.e. server-rendered fragments are the unit of interaction; any port must produce equivalent fragments or an equivalent client-side model. Plain redirect-after-POST (303 + flash) is used for non-HTMX settings forms.

### 4.4 JavaScript (internal/web/static/js; no bundler, loaded by `<script src>` in `base.html` and per-page `scripts` blocks)

Vendored: `htmx.min.js` (48 KB), `sortable.min.js` (SortableJS, drag&drop), `shepherd.min.js` + `css/shepherd.css` (onboarding tour), `vendor/barcode-detector/ponyfill.js` + `zxing_reader.wasm` (1.09 MB, barcode polyfill; versions in `VERSIONS.txt`). First-party (purpose from file headers):

`awake.js` Screen Wake Lock toggle · `busy_bar.js` top progress bar for HTMX requests waiting >250 ms · `charts.js` SVG line/bar charts from JSON data, theme via CSS tokens · `confirm.js` replaces `hx-confirm`/`data-confirm` with a styled dialog · `day_swipe.js` swipe between days (touch) · `day_tabs.js` day tab selection after OOB swap · `dnd.js` generic Sortable wrapper (`data-sortable`, POST new order) · `household.js` quantity/kcal mode per meal (persisted in `localStorage`) · `ingredient_search.js` double debounce · `manual.js` manual shopping items suggestions & copy sheet · `marquee.js` auto-scrolling long names · `modal.js` `<dialog>` host handling · `notifications.js` push subscribe/unsubscribe/test, device state machine · `off_sync.js` owner OFF-sync status polling · `passkey.js` WebAuthn · `picker.js` ingredient picker rows, g/ml↔piece conversion, live kcal · `precheck.js` pre-shopping check · `profile.js` onboarding/profile live TDEE & macro calc · `pwa.js` SW registration + install hints · `recipe_photo.js` client-side resize to JPEG · `reorder.js` arrow reorder · `replace.js` replace-ingredient dialog · `reset.js` `data-reset-on-success` forms · `scanner.js` barcode scanner (see below) · `sheet.js` quantity editors · `shop_progress.js` animated progress card · `shop_queue.js` (31 KB) offline-tolerant mutation queue for the shopping list · `shop_sections.js` section open-state & search · `sidebar.js` · `swipe.js` swipe rows (right = ignore, left = delete manual) · `theme.js` appearance + shell commands · `tour.js` Shepherd tour (starts only on `/` when `data-show-tour`) · `updates.js` update card, build-change notice · `week_queue.js` queue for day mutations · `workout_form.js` · `zoom.js` image hover preview.

**Barcode scanner** (`scanner.js`): a `[data-scan-for="#input"]` button opens `#scanner` dialog with the rear camera (`getUserMedia`, needs HTTPS or localhost; CSP `Permissions-Policy: camera=(self)`); uses native `BarcodeDetector` or the vendored ZXing WebAssembly ponyfill; on a valid code it fills the search field and dispatches the `search` event so the HTMX search fires; picker rows also offer `GET /quick/ingredient?barcode=` (create from OFF). Tests: `search_barcode_test.go`, `quick_barcode_test.go`.

**Offline-tolerant queues** (`shop_queue.js` key `nutreek.shop.queue`, `week_queue.js` key `nutreek.week.queue` in `localStorage`): the UI is updated optimistically; requests are replayed serially with `fetch` + headers `X-Shop-Queue`/`X-Week-Queue`, timeout 15 s, exponential back-off 1→30 s, retried on `online`/visibility; 401/403/redirect ⇒ keep queue and ask for reload; 404/other 4xx ⇒ drop; shopping "add item" carries a client id `cid` that the server remembers for a day (idempotency, `shopping_seen.go`); idle refresh after 6 s with header `X-Shop-Refresh`. Only a whitelisted set of URL patterns is queueable (regexes in the files). This is the most intricate client behaviour in the app and the main thing a redesign could break.

### 4.5 PWA

- `GET /manifest.webmanifest` (pwa_handlers.go:24): dynamic JSON (`application/manifest+json`, `Cache-Control: no-cache`, `Vary: Cookie`): `id=/`, `name/short_name=Nutreek`, localized `description`, `lang`, `start_url=/`, `scope=/`, `display=standalone`, `theme_color` from accent cookie (`web.AccentColor`), `background_color` `#F7F8FA` (light) / `#16181C` (dark), icons `icon-{accent}-192|512.png` + `maskable-{accent}-512.png` (4 accents × sizes in `static/icons`, plus `apple-*-180.png`, `favicon-*-32.png`).
- `GET /sw.js` (pwa_handlers.go:131): generated; cache name `nutreek-static-<StaticVersion>`; `install` → `skipWaiting`; `activate` deletes older `nutreek-static-*` caches and `clients.claim()`; `fetch`: **only GET same-origin `/static/*`**, cache-first (fill on miss); pages, API, POST always network. Plus push handlers: `push` event → `showNotification(title, {body, tag, renotify:!!tag, icon, badge, data:{url}})`; `notificationclick` focuses/navigates/opens the target URL. No offline page, no background sync.
- Web Push (VAPID keys generated at first start, stored in DB `instance_settings`; `notify.WebPush` sender with SSRF-safe client; reminders ticker `a.Notify.Run`). Routes `/notifications/subscribe|unsubscribe|test`.
- Tests: `pwa_handlers_test.go`, `internal/web/pwa_test.go`.

### 4.6 i18n (structure only)

`internal/i18n`: `Languages = [it (Italiano), en (English)]`, `Default = "it"` (only for a context without a language), `fallback = "en"`; `Match(Accept-Language)` via `golang.org/x/text/language` matcher with English first (so unknown ⇒ English). Catalogs: `internal/i18n/locales/{en,it}/*.json` — 34 area files per language (admin, auth, coach, common, demo, format, household, ingredients, layout, mail, meal_times, move, notifications, notify, onboarding, picker, plan, profile, public, recipes, reference, replace, security, settings, shopping, stats, stores, templates, … — listed names are examples) embedded; go-i18n v2 localizers per language; `T(lang,key,args…)`, `TOr`; missing key in `it` falls back to `en`. `cmd/i18ncheck` fails CI on catalog errors (same rules as `TestCatalogs`) and prints per-language missing keys as warnings (`::warning::` under GitHub Actions); community languages can be added by adding a folder (`docs/translating.md`). User-facing flash/error messages are i18n **keys** stored in the session (`flash`) and translated at render time. Several routes/URLs are Italian (`/allenamento`, `/piano-nutrizionale`, `/nutrizionista`, `/tu`, `/profile/peso`) and cookie/appearance names (`tema_modo`, `bosco`, …) are Italian — URL and cookie names are part of the external contract (bookmarks, PWA installs).

---

## 5. Config, build, release, CI, background work

### 5.1 Environment variables (`internal/config/config.go`, `internal/demo/demo.go`; doc: `docs/env-vars.md`)

Empty string is treated as unset for `getenv`-based values. Parse errors abort startup.

| Variable | Default | Effect |
|---|---|---|
| `NUTREEK_ENV` | `dev` | `dev` or `prod`; prod ⇒ Secure cookies, SESSION_KEY mandatory. Other value ⇒ error. |
| `NUTREEK_ADDR` | `:8080` | listen address |
| `NUTREEK_DB_PATH` | `./data/nutreek.db` | SQLite file (compose: `/data/nutreek.db`) |
| `NUTREEK_SESSION_KEY` | — | hex ≥ 64 chars (32 bytes); **required in prod**; in dev an ephemeral key is generated (warning). Error messages for this one are in Italian. (Not actually consumed beyond config — §7.) |
| `NUTREEK_SECRET_KEY` | — (optional) | if set must be ≥ 16 chars (config.go:140-143). Key = SHA-256 of it (`internal/stores/secret.go`); seals store-plugin tokens (#239) and authenticator-app TOTP secrets (#335) in the DB (docs/env-vars.md:26). Without it no store can be connected and the TOTP app cannot be enabled. |
| `NUTREEK_ADMIN_TOKEN` | empty | enables `/admin/*` token endpoints |
| `NUTREEK_OWNER_EMAIL` | empty | email (case-insens.) of the instance owner |
| `NUTREEK_BASE_URL` | empty | absolute http(s) URL, trailing `/` trimmed; required for SMTP, OIDC, WebAuthn (RP ID/origin) |
| `NUTREEK_TRUSTED_PROXIES` | unset | comma list of IPs/CIDRs, or `none`; refuses `/0` and mixing `none`; IPv4-mapped IPv6 normalised; unset ⇒ only loopback trusted (rate_limit.go:184-198, verified) |
| `NUTREEK_OFF_BASE_URL` | `https://world.openfoodfacts.org` | OFF API |
| `NUTREEK_OFF_CSV_URL` | `https://static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz` | OFF full dump |
| `NUTREEK_OFF_DELTA_URL` | `https://static.openfoodfacts.org/data/delta/` | OFF deltas |
| `NUTREEK_OFF_SYNC_ENABLED` / `_INTERVAL` | `true` / `24h` | scheduler for the local OFF copy |
| `NUTREEK_RECONCILE_ENABLED` / `_INTERVAL` | `true` / `24h` | reconciler of ingredients vs OFF (batch 50, min age 7 d — hard-coded in main.go) |
| `NUTREEK_BACKUP_ENABLED` / `_DIR` / `_INTERVAL` / `_KEEP` | `false` / `./data/backups` / `24h` / `7` | scheduled SQLite backups, keep N |
| `NUTREEK_PREMIUM_ENABLED` | `false` | turn on premium gating (§3.8) |
| `NUTREEK_UPDATE_CHECK` | `true` | owner update checker (GitHub releases; `a.Updates`) |
| `NUTREEK_STORES_ALLOW_PRIVATE` | `false` | allow custom price-source URLs to private IPs (SSRF guard off) |
| `NUTREEK_SMTP_HOST` / `_PORT` / `_USER` / `_PASSWORD` / `_FROM` / `_TLS` | – / `587` / – / – / – / `starttls` (`tls`,`none`) | email (reset, 2FA email); host needs BASE_URL and FROM |
| `NUTREEK_OIDC_ISSUER` / `_CLIENT_ID` / `_CLIENT_SECRET` / `_NAME` / `_AUTO_CREATE` | – / – / – / `Single sign-on` / `false` | OIDC; issuer needs BASE_URL, ID, secret |
| `NUTREEK_DEMO_IDLE` | `2h` | demo build only: session idle |
| `NUTREEK_DEMO_MAX_USERS` / `_STARTS_PER_HOUR` / `_MAX_BODY` / `_MAX_INGREDIENTS` / `_MAX_RECIPES` | `200` / `10` / `1048576` / `300` / `100` | demo caps (positive ints) |

CLI flags (`cmd/nutreek/main.go:44-46`, `demo_on.go`): `-healthcheck` (GET `http://localhost<addr>/healthz`, 3 s timeout, exit 0/1; used by compose because the image is distroless), `-version`, and in the demo build `-demo-seed <email>` + `-demo-seed-lang en|it` (seed README screenshots, then exit). Version is injected with `-ldflags -X main.version=$VERSION`.

Config validation interplay (config.go:204-219): SMTP host ⇒ needs BASE_URL and FROM; OIDC issuer ⇒ needs BASE_URL, client ID and secret; SESSION_KEY prod-required; SECRET_KEY optional (≥16 if present).

`cmd/i18ncheck`: stand-alone catalog checker (see §4.6). Count: 34 `NUTREEK_*` variables parsed in `config.Load` + 6 demo variables in `internal/demo` = 40; `docs/env-vars.md` has 41 lines mentioning `NUTREEK_` (an earlier working note of "46" was not confirmed). Exact doc↔code diff not performed — §7.

### 5.2 Boot sequence and background goroutines (`cmd/nutreek/main.go:run`)

1. `config.Load` → signal context (SIGINT/SIGTERM) → `db.Open` → `store.Migrate` (goose, embedded) → optional `demoCommand` (seed & exit).
2. SCS manager with sqlite3store; renderer; repos; OFF client/syncer/reconciler; services (WebAuthn if BASE_URL, OIDC `sso.New` if issuer, SMTP mailer, TwoFactor, updates checker, VAPID keys + push notifier); `applyDemo` (no-op in the normal build, `demo_off.go`).
3. Goroutines:
   - `runBackupScheduler` (ticker `BackupInterval`, files via `db.BackupFileName`, retention `BackupKeep`) if `BackupEnabled` (after demo override).
   - `a.Updates.Run` (update checker, owner-only feature) if non-nil.
   - `a.Notify.Run` (reminder ticker; sends Web Push) if non-nil.
   - HTTP server goroutine (`ReadHeaderTimeout 10 s`; **no Read/Write/Idle timeouts**).
   - `reconciler.Run(ctx, ReconcileInterval)` if enabled.
   - `off.SyncScheduler.Run` if `OFFSyncEnabled`.
   - Demo: `svc.Run` (idle sweep + 03:00 UTC purge).
4. Shutdown: context cancel → `srv.Shutdown` with 10 s timeout.

### 5.3 Build & run

- `Makefile` targets (110 lines): `help`, `setup` (downloads Tailwind standalone CLI), `tailwind`, `tailwind-watch`, `generate`, `dev`, `build`, `test`, `docker`, `docker-up`, `clean`. `internal/web/static/css/tailwind.css` is **generated, not committed** (only `shepherd.css` is in git) — built from `web/tailwind/input.css` + `tailwind.config.js` (which scans templates **and** JS for class names).
- `Dockerfile` (3 stages): (1) `alpine:3.24` downloads the Tailwind CLI `v3.4.17` (arg `TAILWIND_VERSION`, amd64/arm64) and builds CSS; (2) `golang:1.27-alpine` copies the generated CSS over the source, `CGO_ENABLED=0 go build [-tags demo] -ldflags "-s -w -X main.version=$VERSION"`; build args `VERSION`, `DEMO`; (3) `gcr.io/distroless/static:nonroot`, `EXPOSE 8080`, `USER nonroot`, `VOLUME /data`, `ENTRYPOINT /app/nutreek`. `internal/web/dockerfile_test.go` guards Dockerfile invariants.
- `docker-compose.yml`: image `ghcr.io/easly1989/nutreek:latest` (+`build: .`), port 8080, `./data:/data`, env: ADDR, DB_PATH, ENV=prod, SESSION_KEY (required, compose refuses without it), OFF_BASE_URL, RECONCILE_*, ADMIN_TOKEN; `restart: unless-stopped`; healthcheck `/app/nutreek -healthcheck` every 30 s. Compose does not pass optional vars (`SECRET_KEY`, `BASE_URL`, `OWNER_EMAIL`, SMTP, OIDC, `TRUSTED_PROXIES`) — users must add them to enable stores/TOTP app/passkeys/mail/SSO/owner panel. Note behind a reverse proxy in another container, `TRUSTED_PROXIES` must be set or all clients share one rate-limit bucket (rate_limit.go:184-198).

### 5.4 CI / release (`.github/workflows`)

- `ci.yml` (push to any branch, PR to main): **test** (`go test ./... -race -count=1 -timeout 20m`, `go test -tags demo ./cmd/nutreek/ …`, `go run ./cmd/i18ncheck`), **lint** (golangci-lint v2.14.0, normal + `--build-tags demo`), **build** (`CGO_ENABLED=0 go build ./cmd/nutreek`; docker build without push), **security** (govulncheck@latest on Go stable).
- `release.yml` (release published / manual dispatch): buildx + QEMU, multi-arch `linux/amd64,linux/arm64`, push `ghcr.io/easly1989/nutreek:latest`, `:<version>` and `:vX.Y` minor tag, `VERSION` build arg (`latest-<sha7>` when no version); job `publish-version` (non-prerelease) runs `.github/scripts/publish-version.sh` to record the release in `versions.json` (the update checker's source — not read).
- `docker-demo.yml` (release non-prerelease / manual): builds amd64 with `DEMO=1`, pushes `:demo` and `:demo-<label>`, then optionally deploys to Northflank via API (`NORTHFLANK_API_TOKEN` secret, project/service vars).
- Branch/PR conventions (CLAUDE.md): Conventional Commits, one issue → one branch → one PR, `Closes #N`, never push `main`.

---

## 6. Feature entries

### F-HTTP-01 App shell, layout and navigation
- **Description:** Shared layout for every signed-in page: collapsible sidebar (Week, Shopping, Library, Progress), phone bottom tab bar, topbar actions, flash toast, error/offline toasts, modal hosts, icon sprite, update banner, demo band.
- **Routes:** all page routes
- **Templates:** layouts/base.html (381 lines), partials/subnav, admin_tabs, error_page, modal_dialog
- **Code:** internal/web/render.go, internal/app/auth_handlers.go (baseData), static/js/sidebar.js, modal.js, theme.js, busy_bar.js, confirm.js
- **Data touched:** users (Locale, TourDismissedAt), session flash
- **Edge cases:** sidebar state read in `<head>` from localStorage to avoid flash; `htmx:responseError` 429 → rate-limit toast; `htmx:sendError` → offline toast; `hx-confirm` replaced by styled dialog.
- **Tests:** render_test.go (internal/web), language_test.go
- **Issues/criticisms:** Inline scripts need CSP `unsafe-inline`; layout is the main redesign target.

### F-HTTP-02 Static assets and cache busting
- **Description:** Embedded static tree served at /static; build fingerprint exposed as X-Nutreek-Build and as SW cache name.
- **Routes:** GET /static/*
- **Templates:** —
- **Code:** internal/web/embed.go, internal/web/pwa.go (StaticVersion), internal/app/router.go:46,81
- **Data touched:** —
- **Edge cases:** No Cache-Control on /static (embedded FS, no mtime); `tailwind.css` must be generated before `go build`.
- **Tests:** internal/web/pwa_test.go, dockerfile_test.go
- **Issues/criticisms:** `internal/web/static/css/tailwind.css` is not committed: a plain `go build` without `make tailwind` serves a page without CSS (unverified how embed behaves when missing).

### F-HTTP-03 Health check
- **Description:** Liveness + DB ping; plus CLI `-healthcheck`.
- **Routes:** GET /healthz
- **Templates:** —
- **Code:** router.go:87, cmd/nutreek/main.go:84-96
- **Data touched:** pings SQLite
- **Edge cases:** 503 `db down` on ping failure; 200 body on success (exact body not read).
- **Tests:** main_test.go (internal/app) — unverified that it covers healthz
- **Issues/criticisms:** Not authenticated, not rate limited.

### F-HTTP-04 Landing / signed-out home and demo entry
- **Description:** Marketing page for visitors; in the demo build a start-demo page.
- **Routes:** GET /
- **Templates:** pages/home, demo_entry
- **Code:** plan_handlers.go:513 (handleDashboard branches on session), demo_handlers.go
- **Data touched:** —
- **Edge cases:** Same URL serves the dashboard when signed in.
- **Tests:** demo_test.go, language_test.go
- **Issues/criticisms:** Homepage screenshots are static webp per language/device.

### F-HTTP-05 Local registration
- **Description:** Create account with email, display name, password; auto sign-in; redirect to onboarding.
- **Routes:** GET/POST /register
- **Templates:** pages/register, partials/password_toggle
- **Code:** auth_handlers.go:194-264, auth/password.go
- **Data touched:** users
- **Edge cases:** Email via net/mail; name ≤ 64; password 8–72 bytes; duplicate email 422; 5/min/IP; no email verification; flash via session.
- **Tests:** auth_handlers_test.go, rate_limit_test.go
- **Issues/criticisms:** Open signup on every instance (no invite/captcha/verification).

### F-HTTP-06 Local login and logout
- **Description:** Email + password sign-in, session renewal, redirect to MFA when enabled; logout destroys the session.
- **Routes:** GET/POST /login, POST /logout
- **Templates:** pages/login
- **Code:** auth_handlers.go:108-292, rate_limit.go
- **Data touched:** users, sessions, two_factor (via TwoFactor.Get)
- **Edge cases:** Identical error for unknown/wrong; 5 attempts/min/IP never reset on success; 429 JSON-less page; password stamp stored in session.
- **Tests:** auth_handlers_test.go, login_limiter_test.go
- **Issues/criticisms:** No dummy bcrypt for unknown emails → timing oracle for account existence (inferred from the code path; not measured).

### F-HTTP-07 Session invalidation on password change
- **Description:** Session carries a fingerprint of the password hash; any mismatch logs the session out.
- **Routes:** (middleware)
- **Templates:** —
- **Code:** middleware.go:55-100 (loadUserMiddleware), helpers pwStamp
- **Data touched:** users.password_hash, sessions
- **Edge cases:** Sessions without a stamp are dropped; demo skips it.
- **Tests:** auth_handlers_test.go (partially, unverified)
- **Issues/criticisms:** Stamp function and exact comparison not individually re-read.

### F-HTTP-08 Password reset by email
- **Description:** Forgot → emailed link (1 h) → set new password; same response for all addresses.
- **Routes:** GET/POST /forgot, GET /forgot/sent, GET/POST /reset/{token}
- **Templates:** pages/forgot, forgot_sent, reset, reset_expired
- **Code:** recovery_handlers.go, internal/mail (not in scope)
- **Data touched:** password_resets (token stored as SHA-256), users
- **Edge cases:** resetTTL 1 h; resetGap 15 min; per-IP 5/min + per-email 1/min; mounted only with SMTP (+BASE_URL, FROM); token in URL path.
- **Tests:** recovery_test.go
- **Issues/criticisms:** Token in path may leak into proxy logs (app masks it in its own log via logPath).

### F-HTTP-09 Two-factor authentication (TOTP, email code, recovery codes)
- **Description:** Second step after password: authenticator app, emailed code, or one of 10 recovery codes; setup/disable pages with password re-check.
- **Routes:** GET/POST /login/2fa, POST /login/2fa/email, /settings/security/totp*, /settings/security/email*, POST /settings/security/codes
- **Templates:** pages/mfa, sec_totp_scan, sec_totp_confirm, sec_email, sec_codes
- **Code:** twofactor_handlers.go, internal/mfa/mfa.go, db/two_factor.go
- **Data touched:** two_factor (secrets sealed with SECRET_KEY), recovery codes
- **Edge cases:** TOTP ±1 step, replay protection by last step; 5 failures → 5 min lock; pending-MFA session 10 min; email code 10 min, 1/min; QR is server-generated SVG.
- **Tests:** twofactor_test.go, internal/mfa/mfa_test.go
- **Issues/criticisms:** Passkey and linked-SSO logins skip MFA by design (verify intent). Authenticator app requires SECRET_KEY, unclear UX if missing (not read).

### F-HTTP-10 Passkeys (WebAuthn)
- **Description:** Passwordless sign-in and management of up to 10 passkeys per user.
- **Routes:** POST /login/passkey/begin|finish; GET /settings/security/passkeys/new; POST .../begin|finish|{id}/delete
- **Templates:** pages/sec_passkey_new
- **Code:** passkey_handlers.go, static/js/passkey.js, go-webauthn
- **Data touched:** passkeys table, session ceremony data
- **Edge cases:** Needs BASE_URL; RP ID = host; ceremony TTL 5 min; add/delete need password re-check (5/min); 20/min/IP on login.
- **Tests:** passkey_test.go
- **Issues/criticisms:** Requires HTTPS/localhost; RP origin is a single BaseURL.

### F-HTTP-11 Single sign-on (OIDC)
- **Description:** One configurable OIDC provider with PKCE, nonce, email_verified requirement, link-by-password flow, optional auto-create.
- **Routes:** GET /auth/oidc/start|callback, GET/POST /auth/oidc/link
- **Templates:** pages/sso_link, login (button)
- **Code:** sso_handlers.go, internal/sso/sso.go
- **Data touched:** user_identities (via db.Identities), users
- **Edge cases:** State/nonce/verifier in session; link pending 10 min; refuses unverified email; 20/min/IP.
- **Tests:** sso_test.go (app and internal/sso), config_oidc_test.go
- **Issues/criticisms:** Only one provider; linked identity bypasses local MFA.

### F-HTTP-12 Rate limiting and client IP
- **Description:** In-memory per-IP fixed-window limiters, IPv6 /64 bucketing, trusted-proxy aware client IP.
- **Routes:** (cross-cutting)
- **Templates:** —
- **Code:** rate_limit.go, config.ParseProxies
- **Data touched:** none (memory)
- **Edge cases:** Reset on restart, not shared across instances; default trusts only loopback.
- **Tests:** rate_limit_test.go, trusted_proxies_test.go, login_limiter_test.go
- **Issues/criticisms:** Reverse proxy in a sibling container without TRUSTED_PROXIES collapses all clients into one bucket.

### F-HTTP-13 CSRF protection
- **Description:** nosurf token on every form; exemptions for /admin/* and /api/* globs.
- **Routes:** (cross-cutting)
- **Templates:** hidden csrf_token in every form
- **Code:** middleware.go:19-50
- **Data touched:** —
- **Edge cases:** See §2.3: glob exemption is single-segment only, so /api/v1/* is NOT exempt.
- **Tests:** auth_handlers_test.go (token handling, unverified); no test for API POST
- **Issues/criticisms:** Likely bug: POST /api/v1/* with Bearer token only is rejected 403.

### F-HTTP-14 Security headers and request logging
- **Description:** CSP, frame, nosniff, referrer, permissions headers; request id; structured request log with token masking.
- **Routes:** (cross-cutting)
- **Templates:** —
- **Code:** router.go:20-34, middleware.go:104+, requestIDMiddleware
- **Data touched:** —
- **Edge cases:** No HSTS (proxy's job).
- **Tests:** security_headers_test.go
- **Issues/criticisms:** CSP allows inline scripts/styles.

### F-HTTP-15 Response compression
- **Description:** gzip level 5 for text types; skipped for Range requests.
- **Routes:** (cross-cutting)
- **Templates:** —
- **Code:** router.go:50-65
- **Data touched:** —
- **Edge cases:** Shopping list HTML ~300 KB.
- **Tests:** compress_test.go
- **Issues/criticisms:** —

### F-HTTP-16 Language selection and i18n runtime
- **Description:** Per-user locale or cookie or Accept-Language; Italian/English catalogs; i18n keys in session flash.
- **Routes:** POST /language
- **Templates:** partials in layout (language selector in settings/public pages)
- **Code:** i18n.go, internal/i18n, cmd/i18ncheck
- **Data touched:** users.locale
- **Edge cases:** "" = follow browser; `next` sanitised by localPath; cookie 1 year.
- **Tests:** language_test.go, local_path_test.go, i18n_*_test.go, i18n catalog tests
- **Issues/criticisms:** Italian URLs and cookie values remain part of the contract.

### F-HTTP-17 Appearance (theme mode + accent)
- **Description:** Light/dark/system × four accents; cookie-based, rendered server-side.
- **Routes:** (cookies tema_modo, tema_colore); settings page
- **Templates:** pages/settings (aspetto)
- **Code:** appearance.go, static/js/theme.js
- **Data touched:** cookies only
- **Edge cases:** Legacy `theme` cookie still read.
- **Tests:** appearance_test.go
- **Issues/criticisms:** —

### F-HTTP-18 Weekly planner dashboard
- **Description:** Main screen: week navigation, day tabs, meals and items per day, macro totals, household columns, swipe between days.
- **Routes:** GET / ?start=, GET /days/{date}, POST /meals, /meals/reorder, /meals/{id}/delete, /meals/{id}/time, /meals/{id}/items*, /meal-items/{id}*, /week/add|meal|workout|reminder, POST /reminders
- **Templates:** pages/dashboard, partials/day_card, day_pill, add_chooser, reminder_form
- **Code:** plan_handlers.go (≈1250 lines), add_handlers.go, meal_time_handlers.go, static/js/day_tabs.js, day_swipe.js, dnd.js, week_queue.js
- **Data touched:** plans, meals (reminders are meals rows with is_reminder = 1), meal_items
- **Edge cases:** 409 on reorder conflicts; X-Week-Queue → 204; OOB pill swap; push-url on day change.
- **Tests:** plan_handlers_test.go, plan_select_test.go, plan_kcal_test.go, day_swipe_test.go, week_queue_test.go, meal_time_handlers_test.go
- **Issues/criticisms:** Largest handler file; heavy fragment logic is the hardest piece to port.

### F-HTTP-19 Item picker and replace dialogs
- **Description:** Add ingredient/recipe to a meal via live picker (tabs, barcode, store prices); replace an item with suggestions.
- **Routes:** GET /meals/{id}/items/new, /meals/{id}/picker, /meal-items/{id}/replace*, /recipes/{id}/items/{id}/replace*
- **Templates:** meal_item_new, partials/picker_results, replace
- **Code:** plan_handlers.go, replace_handlers.go, picker.js, replace.js, ingredient_search.js, scanner.js
- **Data touched:** ingredients, recipes, OFF cache
- **Edge cases:** Dialog loaded into #modal-host-2; search limited 60/min/IP.
- **Tests:** meal_picker_test.go, picker_quantity_test.go, search_picker_test.go, search_dedupe_test.go, replace_handlers_test.go, search_barcode_test.go
- **Issues/criticisms:** —

### F-HTTP-20 Meal item move, customize, cheat meals, household split
- **Description:** Move an item to another meal/day; per-item recipe customisations; mark off-plan items (cheats); per-person quantities.
- **Routes:** /meal-items/{id}/move|customize*|people, /meals/{id}/cheat/*, /meal-cheat-items/{id}/delete, /meals/{id}/people/{pid}/skip
- **Templates:** partials/move_menu, meal_item_customize_form, household
- **Code:** move_handlers.go, customize_handlers.go, cheat_handlers.go, household_handlers.go, household.js
- **Data touched:** meal_items, customizations, cheats, household_people
- **Edge cases:** HX-Redirect/204 outcomes; quantity 0 = not eaten.
- **Tests:** move_handlers_test.go, household_handlers_test.go, qty_edit_test.go
- **Issues/criticisms:** —

### F-HTTP-21 Weekly templates and plan generation
- **Description:** Weekly templates with slots (apply, copy previous week, reset, auto-generate [premium auto_plan]).
- **Routes:** /templates*, POST /week/apply-template|copy-previous|reset|generate
- **Templates:** pages/template_new, template_edit
- **Code:** templates_handlers.go, plan_handlers.go, planner_handlers.go
- **Data touched:** templates, slots, plans
- **Edge cases:** Generate gated by `auto_plan`; reorder via dnd.js.
- **Tests:** plan_handlers_test.go (partial); require_feature_test.go
- **Issues/criticisms:** Generator algorithm lives in domain layer (other audit).

### F-HTTP-22 Nutritionist plan editor
- **Description:** Plan of meal types, variations and foods used by the generator; picker with live search.
- **Routes:** /piano-nutrizionale, /nutrizionista/*
- **Templates:** pages/piano_nutrizionale, partials/plan_food_picker
- **Code:** nutritionist_handlers.go
- **Data touched:** nutritionist plan tables
- **Edge cases:** `/nutrizionista` redirects to `/piano-nutrizionale`.
- **Tests:** nutritionist_ownership_test.go
- **Issues/criticisms:** —

### F-HTTP-23 Workouts and water log
- **Description:** Log/copy/edit/delete workouts, create custom activities, quick water log with undo.
- **Routes:** /allenamento*, POST /water, /water/delete-last
- **Templates:** partials/water_widget, add_chooser workout form
- **Code:** workout_handlers.go, water_handlers.go, workout_form.js
- **Data touched:** workout_logs, activities, water_logs
- **Edge cases:** Water widget swaps outerHTML on #water-widget-{date}.
- **Tests:** (no dedicated test found by file name; unverified)
- **Issues/criticisms:** —

### F-HTTP-24 Shopping list
- **Description:** Generated list from the week with ticking, ignoring, quantities, manual items, merge/undo, grouping, ordering, copy to another week, pre-shopping check, price lookup, progress card; offline queue.
- **Routes:** /shopping-list*, /shopping-list/{id}/*, /shopping-list/items/*, /shopping-list/user-items/*
- **Templates:** pages/shopping_list (shop_list, shop_suggest blocks)
- **Code:** shopping_handlers.go, shopping_manual.go, shopping_precheck.go, stores_handlers.go, static/js/shop_*.js, sheet.js, swipe.js, reorder.js, manual.js, precheck.js
- **Data touched:** shopping lists/items/user items, shopping_seen (cid idempotency)
- **Edge cases:** Queue headers; 204 responses; cid idempotent for 1 day; merge undo toast consumed once; X-Shop-Refresh does not consume it.
- **Tests:** shopping_*_test.go (edit, flash, manual, merge, precheck, seen, similar, view), shop_progress_test.go
- **Issues/criticisms:** Most complex client↔server contract; offline semantics must be kept in a redesign.

### F-HTTP-25 Recipes library
- **Description:** List with live search, create, edit, items with quantity editor, duplicate, bulk delete, import from URL (schema.org), photos.
- **Routes:** /recipes*
- **Templates:** pages/recipes_list, recipe_new, recipe_edit
- **Code:** recipes_handlers.go, recipe_photo_handlers.go, recipe_photo.js
- **Data touched:** recipes, recipe_items, photos
- **Edge cases:** Ownership 403; photo size cap before CSRF; import disabled in demo; demo caps.
- **Tests:** recipes_list_test.go, recipe_photo_test.go, ingredient_ownership_test.go
- **Issues/criticisms:** Import fetches arbitrary URLs (SSRF handling in other layer, unverified here).

### F-HTTP-26 Ingredients catalog and OFF import
- **Description:** Own and shared ingredients with categories, search, barcode, OFF import, quick-create dialogs, move uses.
- **Routes:** /ingredients*, /quick/ingredient, /quick/recipe
- **Templates:** pages/ingredients_list, ingredient_new, ingredient_edit, partials/ingredient_fields, quick_*
- **Code:** ingredients_handlers.go (1300+ lines), categories_handlers.go, quick_handlers.go
- **Data touched:** ingredients, categories, OFF tables
- **Edge cases:** Search 60/min/IP; HX-Trigger on quick create; validation rules in ingredient_validation_test.
- **Tests:** ingredient_*_test.go, quick_barcode_test.go, search_*_test.go, off_thumb_test.go
- **Issues/criticisms:** —

### F-HTTP-27 Onboarding wizard, profile and weight
- **Description:** Five-step onboarding computing TDEE/macros, profile editing, weight log with chart, tour.
- **Routes:** /onboarding, /profile, /profile/peso*, /tour/*
- **Templates:** pages/onboarding, profile, weight
- **Code:** onboarding_handlers.go, profile_handlers.go, weight_handlers.go, tour_handlers.go, profile.js, tour.js, charts.js
- **Data touched:** users profile columns, weight_logs
- **Edge cases:** Step state carried in hidden fields; tour starts once.
- **Tests:** onboarding_save_test.go, onboarding_tdee_test.go, goal_kcal_test.go, weight_range_test.go
- **Issues/criticisms:** —

### F-HTTP-28 Statistics and adaptive TDEE
- **Description:** Progress charts and adaptive-TDEE suggestion with accept button [premium tdee_adaptive].
- **Routes:** GET /stats, POST /tdee/accept
- **Templates:** pages/stats
- **Code:** stats_handlers.go, tdee_handlers.go, charts.js
- **Data touched:** logs aggregates
- **Edge cases:** Accept gated.
- **Tests:** stats_view_test.go, require_feature_test.go
- **Issues/criticisms:** —

### F-HTTP-29 Settings hub
- **Description:** Sections aspetto/orari/elenchi/app/account/sicurezza, meal times, keep-awake, workouts-in-goal, recipe photos, export, password, delete account.
- **Routes:** /settings*
- **Templates:** pages/settings
- **Code:** settings_handlers.go, meal_time_handlers.go, workout_handlers.go, recipes_handlers.go
- **Data touched:** users, settings
- **Edge cases:** Password change/delete need password and are limited 5/min; export is JSON download.
- **Tests:** settings_keep_awake_test.go, settings_limit_test.go, export_handlers_test.go, meal_time_handlers_test.go
- **Issues/criticisms:** —

### F-HTTP-30 Data export/import
- **Description:** User data JSON export; per-week export/import.
- **Routes:** GET /settings/export, GET /week/{start}/export, POST /week/{start}/import
- **Templates:** —
- **Code:** export_handlers.go, settings_handlers.go:200
- **Data touched:** user data
- **Edge cases:** File download; import validates format (not read in detail).
- **Tests:** export_handlers_test.go
- **Issues/criticisms:** Import format stability is part of parity.

### F-HTTP-31 Household members
- **Description:** People who share meals with kcal targets and per-item splits.
- **Routes:** /settings/household*
- **Templates:** pages/household
- **Code:** household_handlers.go
- **Data touched:** household_people
- **Edge cases:** —
- **Tests:** household_handlers_test.go
- **Issues/criticisms:** —

### F-HTTP-32 Price stores (plugins) and prices
- **Description:** Connect built-in/custom store plugins (URL templates + sealed token), order/enable/test, fetch prices for the list.
- **Routes:** /settings/stores*, POST /shopping-list/{id}/prices, /shopping-list/prices-notice
- **Templates:** pages/stores
- **Code:** stores_handlers.go, internal/stores (not in scope)
- **Data touched:** store connections (sealed)
- **Edge cases:** Needs SECRET_KEY; private addresses blocked unless STORES_ALLOW_PRIVATE; disabled in demo.
- **Tests:** stores_handlers_test.go, stores_builtin_test.go
- **Issues/criticisms:** —

### F-HTTP-33 Notifications and Web Push
- **Description:** Reminders (water, gym, meals, custom), quiet hours, device subscription, test push, service worker push handler.
- **Routes:** /settings/notifications*, POST /notifications/*
- **Templates:** pages/notifications
- **Code:** notifications_handlers.go, notifications.js, pwa_handlers.go (sw.js), internal/notify
- **Data touched:** push_subscriptions, reminders, instance_settings (VAPID)
- **Edge cases:** Subscribe sends CSRF in X-CSRF-Token header; 204 responses.
- **Tests:** notifications_handlers_test.go
- **Issues/criticisms:** Disabled in demo.

### F-HTTP-34 PWA manifest and service worker
- **Description:** Dynamic manifest by theme; versioned SW caching /static, push handlers, install hints.
- **Routes:** GET /manifest.webmanifest, GET /sw.js
- **Templates:** —
- **Code:** pwa_handlers.go, web/pwa.go, pwa.js
- **Data touched:** —
- **Edge cases:** no-cache; Vary: Cookie.
- **Tests:** pwa_handlers_test.go, internal/web/pwa_test.go
- **Issues/criticisms:** No offline page; offline only for /static + queues in localStorage.

### F-HTTP-35 API tokens and REST API v1
- **Description:** Personal API tokens [premium api_access], JSON endpoints me, week, ingredients, activities, log water/weight/workout.
- **Routes:** /settings/api-tokens*, /api/v1/*
- **Templates:** settings (account)
- **Code:** api_handlers.go, settings_handlers.go:157-185
- **Data touched:** api_tokens
- **Edge cases:** Bearer auth; no scopes; not in demo.
- **Tests:** (none found for the API itself)
- **Issues/criticisms:** CSRF exemption gap (§2.3) and zero test coverage.

### F-HTTP-36 Admin token endpoints
- **Description:** Machine endpoints: reconcile ingredients, OFF dump refresh/status.
- **Routes:** /admin/reconcile-ingredients, /admin/refresh-off-dump, /admin/off-status
- **Templates:** —
- **Code:** admin_handlers.go, admin_off_handlers.go
- **Data touched:** OFF/ingredient tables
- **Edge cases:** 404 if token unset; 403 if wrong; 30/min/IP.
- **Tests:** demo_lockdown_test.go (lockdown only)
- **Issues/criticisms:** Little direct test coverage.

### F-HTTP-37 Owner panel (features, users, premium, role, updates, OFF sync)
- **Description:** Owner-only overview: OFF sync card, feature toggles, user list with premium grant/revoke and role change, update check and howto.
- **Routes:** /admin/panel*, /admin/update, /profile/off-status|off-sync
- **Templates:** pages/admin_panel, admin_users, update_howto
- **Code:** admin_panel_handlers.go, owner_handlers.go, updates_handlers.go, off_sync.js, updates.js
- **Data touched:** features, subscriptions, users.role, instance_settings
- **Edge cases:** 404 for non-owners; feature cache invalidated on toggle.
- **Tests:** updates_test.go, require_feature_test.go
- **Issues/criticisms:** Ownership is purely env-based (OWNER_EMAIL).

### F-HTTP-38 Premium gating
- **Description:** Feature flags with per-feature premium flag; global switch PREMIUM_ENABLED; upgrade info page.
- **Routes:** GET /upgrade; requireFeature on routes
- **Templates:** pages/upgrade
- **Code:** features.go
- **Data touched:** features, subscriptions
- **Edge cases:** See §3.8; permissive on DB error; unknown key allowed.
- **Tests:** require_feature_test.go
- **Issues/criticisms:** No payment integration; `micronutrients` flag is unused.

### F-HTTP-39 Coach mode
- **Description:** Coach role manages clients and a library of plans assigned to them [premium coach_mode].
- **Routes:** /coach*
- **Templates:** pages/coach_dashboard
- **Code:** coach_handlers.go
- **Data touched:** coach_clients, plans
- **Edge cases:** 404 unless role=coach; demo allows client by id inside the group.
- **Tests:** demo_coach_test.go
- **Issues/criticisms:** —

### F-HTTP-40 Upgrade/update notice for owner
- **Description:** Checks GitHub-based versions.json; owner sees update card and 'how to update'.
- **Routes:** owner panel routes
- **Templates:** partials/update_howto
- **Code:** internal/updates (other scope), updates_handlers.go, updates.js
- **Data touched:** instance_settings
- **Edge cases:** Off with NUTREEK_UPDATE_CHECK=false and in demo.
- **Tests:** updates_test.go
- **Issues/criticisms:** —

### F-HTTP-41 Demo mode (build tag)
- **Description:** Public sandbox with disposable users, per-IP start limit, per-group catalog scoping, caps, nightly purge.
- **Routes:** POST /demo/session, /demo/as; removed routes
- **Templates:** pages/demo_entry, demo band
- **Code:** cmd/nutreek/demo_on.go, demo_off.go, internal/demo, demo_handlers.go
- **Data touched:** demo groups, users
- **Edge cases:** 03:00 UTC purge; idle sweep; body-size limit; seed CLI flags.
- **Tests:** demo_test.go, demo_as_test.go, demo_lockdown_test.go, demo_products_test.go, demo_coach_test.go
- **Issues/criticisms:** Two binaries from one source: both must be ported (or one runtime flag).

### F-HTTP-42 Boot, scheduling and operations
- **Description:** Config load, migrations, backup scheduler, OFF sync, reconciler, update checker, notifier, graceful shutdown, healthcheck flag, i18ncheck tool.
- **Routes:** —
- **Templates:** —
- **Code:** cmd/nutreek/main.go, cmd/i18ncheck, internal/config
- **Data touched:** SQLite file, backups dir
- **Edge cases:** HTTP server has only ReadHeaderTimeout (10 s).
- **Tests:** internal/config/*_test.go, cmd/nutreek tests
- **Issues/criticisms:** —

### F-HTTP-43 Build, release and CI
- **Description:** Tailwind pinned v3.4.17, multi-stage Docker build (amd64/arm64), GHCR publishing, versions.json, demo image deploy, lint/vuln scan.
- **Routes:** —
- **Templates:** —
- **Code:** Dockerfile, docker-compose.yml, Makefile, .github/workflows/*.yml
- **Data touched:** —
- **Edge cases:** Demo workflow optionally deploys to Northflank.
- **Tests:** internal/web/dockerfile_test.go
- **Issues/criticisms:** —

## 7. Unverified or unclear points, risks

Risks (ranked):

- **R-1 CSRF vs API.** `/api/*` glob does not cover `/api/v1/*` (verified with `path.Match` in a scratch Go program and nosurf's `exempt.go`). Bearer-only POSTs (`/api/v1/water|weight|workout`) therefore hit CSRF checks. No test covers it. Decide deliberately in the port.
- **R-2 Unused session key.** `NUTREEK_SESSION_KEY` is mandatory in prod and in compose but `cfg.SessionKey` is never consumed outside config. A port can drop or reuse it (e.g. cookie signing), but operators' existing env files contain it.
- **R-3 Client contract of the offline queues** (`shop_queue.js`, `week_queue.js`): headers, 204 semantics, `cid` idempotency, CSRF-token reuse, 4xx drop rules. A redesign must keep or consciously replace it.
- **R-4 Conditional mounting** (SMTP, OIDC, passkeys, TOTP app, updates, demo) means the route table varies by config/build. Parity tests must cover each combination.
- **R-5 Security posture gaps to decide on:** no HSTS, CSP `unsafe-inline`, no login timing equalisation, registration without email verification, per-process in-memory rate limits, only `ReadHeaderTimeout` on the server, SSO/passkey bypass of local MFA.
- **R-6 Italian URL/cookie names** (`/allenamento`, `/piano-nutrizionale`, `tema_modo`, ...) are persisted in bookmarks/PWA installs.
- `micronutrients` feature key is seeded but never checked.

Unverified / not read:

- Exact `HasFeature` code lines were taken from a read of `features.go` earlier in the session and from the earlier summary; re-check line numbers before relying on them.
- Session key names beyond SSO ones (`sso_*`, `user_id`, `flash`, password stamp) and MFA/passkey pending keys.
- `db` layer behaviours referenced here: email case-sensitivity in `GetByEmail`, API token hash algorithm, `two_factor` encryption details, `Identities` table names.
- `requireAPIToken`/`requireFeature` JSON-branch full code; `HX-Trigger`/`HX-Retarget` use per handler (a grep earlier found ~27 matches of HX-Trigger/Header().Set but I did not tabulate them).
- Whether `internal/web/static/css/tailwind.css` absence breaks `go build` (embed pattern) — not tested (no build allowed).
- `/healthz` success body text.
- Counts: HTMX attribute counts come from a regex scan over templates and may include a few matches in comments; JS file sizes quoted from directory listing.
- Number of environment variables: 34 in `config.Load` + 6 demo = 40 (docs file mentions 41 lines); earlier working figure of 46 is not confirmed.
- Static-file caching headers in browsers (none set by app).
- I did not read every handler body; per-handler validation rules beyond those cited are in the handler files and their tests.
- Scope note: the task text puts the router in `internal/web`; in this repo it is `internal/app/router.go`.
