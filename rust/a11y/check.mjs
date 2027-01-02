// The accessibility gate of P11: axe in a headless browser on pages the Rust app serves, failing on
// serious and critical findings. A page that gets its handler is added here.
//
// Not all of them are scanned:
// - /login/2fa: needs an account with a second step and a sign-in half done;
// - /reset with its form, /settings/security/email: need a link or a code from a mail, and no mail
//   server is here to receive one;
// - /auth/oidc/link: needs a sign-in provider;
// - what only answers a POST, as new recovery codes and the forms with a refused input (a new API
//   token is scanned);
// - the pages that do not answer 200: a link that no longer works (410) and the 500;
// - Today with NUTREEK_USER_ID: that start has no sign-in, it is not this server;
// - the nutrition plan that a coach gave, to read only: the app has no page to give one yet;
// - the results of OpenFoodFacts in the picker, in the library of ingredients and in a recipe: nothing fills the
//   local copy yet;
// - a recipe with a photo: nothing stores one yet;
// - the prices on the shopping list, with their notice: the app has no page to connect a shop yet;
// - the word "Premium" beside the estimate of the statistics: on this server nothing is premium;
// - the steps of the tour after the first.
//
//   node check.mjs http://127.0.0.1:8080
//
// The app needs an empty database, NUTREEK_SECRET_KEY, NUTREEK_BASE_URL and mail settings, or some of
// the pages are not there: see .github/workflows/rust.yml. All it writes there is made up.
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright";

const base = process.argv[2];
const account = { email: "a11y@example.com", display_name: "Ada", password: "a made-up password" };

const SIGNED_OUT = ["/", "/login", "/register", "/forgot", "/forgot/sent"];
// In this order: the code of the app is asked for after its QR code was shown.
const SIGNED_IN = [
  "/",
  "/shopping-list",
  "/stats",
  "/ingredients",
  "/ingredients/new",
  "/recipes",
  "/recipes/new",
  "/tu",
  "/settings",
  "/settings/aspetto",
  "/settings/orari",
  "/settings/elenchi",
  "/settings/app",
  "/settings/household",
  "/settings/account",
  "/settings/sicurezza",
  "/settings/security/totp",
  "/settings/security/totp/confirm",
  "/settings/security/passkeys/new",
];
const VIEWS = {
  desktop: { viewport: { width: 1280, height: 900 } },
  phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true },
};

const browser = await chromium.launch();
const findings = [];
let scans = 0;

// Two colours of the stylesheet, which the port takes from Go as it is, are below the AA contrast: the
// text of a shopping row set aside (half transparent), and in the dark mode the answer chosen in the
// check before shopping (white on the accent). They are counted, and do not fail; any other does.
const PALE = ".is-ignored .shop-name, .is-ignored .shop-qty, .pc-seg > label:has(input:checked)";
let pale = 0;

async function notPale(page, nodes) {
  const known = await page.evaluate(
    ([targets, selector]) => targets.map((target) => Boolean(document.querySelector(target)?.closest(selector))),
    [nodes.map((n) => n.target[0]), PALE],
  );
  pale += known.filter(Boolean).length;
  return nodes.filter((_, i) => !known[i]);
}

async function scan(page, what) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  scans += 1;
  for (const v of violations) {
    if (v.impact !== "serious" && v.impact !== "critical") continue;
    let { nodes } = v;
    if (v.id === "color-contrast") nodes = await notPale(page, nodes);
    if (nodes.length === 0) continue;
    const where = nodes.map((n) => n.target.join(" ")).slice(0, 5);
    findings.push(`${what}: ${v.impact} ${v.id} (${nodes.length}): ${where.join(" | ")}`);
  }
}

// A redirect or an error would be scanned in place of the page, and pass.
async function open(page, path) {
  const answer = await page.goto(base + path);
  const at = new URL(page.url()).pathname;
  if (answer.status() !== 200 || at !== path.split("?")[0]) {
    throw new Error(`${path}: ${answer.status()} at ${at}, not the page`);
  }
}

// `state` holds the session; without one the visitor is signed out.
async function visitor(view, mode, state) {
  const context = await browser.newContext({
    ...VIEWS[view],
    storageState: state,
    locale: "it-IT",
    reducedMotion: "reduce",
    serviceWorkers: "block",
  });
  await context.addCookies([{ name: "tema_modo", value: mode, url: base }]);
  return context;
}

// The week of today has one dialog to choose what to add, and one for each thing.
async function addDialog(page, row) {
  await page.locator("[data-add-day]:visible").first().click();
  await page.locator("#modal-host dialog[open]").waitFor();
  if (row === undefined) return;
  await page.locator("#modal-host .add-opt").nth(row).click();
  // The workout dialog has a second form, "as yesterday".
  await page.locator("#modal-host dialog[open] form").first().waitFor();
}

// The dialog of a host, once it is open.
async function opened(page, host = "#modal-host") {
  const dialog = page.locator(`${host} dialog[open]`);
  await dialog.waitFor();
  return dialog;
}

// The picker of a meal: `cheat` is its dialog of what was eaten instead. It loads its results by itself.
async function picker(page, meal, cheat = false) {
  const article = page.locator("#day-panel article", { has: page.getByRole("heading", { name: meal }) });
  if (cheat) {
    await article.locator('[data-popover^="meal-menu-"]').click();
    await article.locator('a[hx-get*="cheat=1"]').click();
  } else {
    await article.locator('a[hx-get*="/items/new?start"]').click();
  }
  const dialog = await opened(page);
  await dialog.locator("[data-picker-row]").first().waitFor();
  return dialog;
}

// A row of the picker, added with `quantity`: the dialog closes. Returns the id of what it added.
async function addFood(page, dialog, name, quantity) {
  const row = dialog.locator("[data-picker-row]", { hasText: name });
  await row.locator("summary").click();
  const id = await row.locator("input[name=ref_id]").getAttribute("value");
  await row.locator("input[name=quantity]").fill(quantity);
  await row.locator("form button").click();
  await dialog.waitFor({ state: "detached" });
  return id;
}

// The menu of the row of `name`, with where it can be moved.
async function rowMenu(page, name) {
  const row = page.locator("#day-panel li[data-id]", { hasText: name }).first();
  await row.locator('[data-popover^="move-menu-"]').click();
  await row.locator('[id^="move-targets-"] details').waitFor();
  return row;
}

async function fillQuick(page, fields) {
  const dialog = await opened(page, "#modal-host-2");
  // htmx focuses the first field again as it settles, 20 ms after the swap: a field filled meanwhile
  // stays empty, so they are filled until all hold what was typed.
  const inputs = Object.entries(fields).map(([name, value]) => [dialog.locator(`input[name=${name}]`), value]);
  do {
    for (const [input, value] of inputs) await input.fill(value);
  } while ((await Promise.all(inputs.map(async ([input, value]) => (await input.inputValue()) === value))).includes(false));
  await dialog.locator("form button:not([type=button])").click();
  return dialog;
}

// The dialog of a new workout with what was logged lately and the day before, the parts of it that open
// on demand, the dialog of one that is there, and the water and the refusal of a form on the week.
async function workouts(page, view, mode) {
  const at = (what) => `${what}, ${view}, ${mode}`;
  const fresh = () => open(page, "/");

  await fresh();
  await addDialog(page, 2);
  await page.locator("#modal-host .pick").first().waitFor();
  await page.locator("#modal-host").getByRole("button", { name: "Come ieri" }).waitFor();
  await page.locator("#modal-host input[name=duration_minutes]").fill("40");
  await page.locator("#modal-host [data-wk-estimate]", { hasText: "kcal" }).waitFor();
  await scan(page, at("the workout dialog with an estimate"));
  await page.locator("#modal-host [data-wk-search]").fill("zzzz");
  await page.locator("#modal-host [data-wk-empty]").waitFor();
  await scan(page, at("the workout dialog with no activity found"));
  await page.locator("#modal-host [data-wk-new] summary").click();
  await scan(page, at("the workout dialog with a new activity"));
  await page.locator("#modal-host input[name=new_name]").fill(`Arrampicata ${view} ${mode}`);
  await page.locator("#modal-host input[name=new_kcal]").fill("500");
  await page.locator("#modal-host input[name=new_kcal]").press("Enter");
  await page.locator("#modal-host input[name=activity_id]:checked[data-kcal='500']").waitFor();
  await scan(page, at("the workout dialog with the activity just made"));

  await fresh();
  await page.locator('#day-panel [hx-get^="/allenamento/"][hx-get*="/edit"]:visible').first().click();
  await opened(page);
  await scan(page, at("changing a workout"));

  // What the fields of the dialog do not let through: the form is sent without them.
  await fresh();
  await page.evaluate(async () => {
    const csrf_token = document.querySelector("input[name=csrf_token]").value;
    const body = new URLSearchParams({ csrf_token, activity_id: "1", logged_at: "x" });
    await fetch("/allenamento", { method: "POST", body, redirect: "manual" });
  });
  await fresh();
  await page.getByText("Data non valida", { exact: false }).first().waitFor();
  await scan(page, at("a workout refused"));
}

// Every dialog and state of the food of a meal, on the week that has some. None of them changes it.
async function food(page, view, mode) {
  const at = (what) => `${what}, ${view}, ${mode}`;
  const fresh = () => open(page, "/");

  await fresh();
  let dialog = await picker(page, "Pranzo");
  await scan(page, at("the picker"));
  await dialog.locator("[data-picker-row] summary").first().click();
  await scan(page, at("the picker with a row open"));
  await dialog.locator("input[name=q]").fill("zzzz");
  await dialog.locator("[data-picker-row]").first().waitFor({ state: "detached" });
  await scan(page, at("the picker with nothing found"));
  await dialog.locator("input[name=q]").fill("8999999999995");
  await dialog.locator('[hx-get^="/quick/ingredient?barcode"]').waitFor();
  await scan(page, at("the picker with a code that is not found"));
  await dialog.locator('[hx-get^="/quick/ingredient?barcode"]').click();
  await opened(page, "#modal-host-2");
  await scan(page, at("a new ingredient with a code"));

  await fresh();
  dialog = await picker(page, "Pranzo");
  await dialog.locator('[data-quick-target="ingredient"]').click();
  await scan(page, at((await opened(page, "#modal-host-2"), "a new ingredient")));
  const quick = await fillQuick(page, { name: "x", kcal: "x", protein: "1", carbs: "1", fat: "1" });
  await quick.getByRole("alert").waitFor();
  await scan(page, at("a new ingredient refused"));

  await fresh();
  dialog = await picker(page, "Pranzo");
  await dialog.locator('[data-picker-tab="recipe"]').click();
  await dialog.locator("[data-picker-row]", { hasText: "Zuppa" }).locator("summary").click();
  await scan(page, at("the picker of recipes"));
  await dialog.locator('[data-quick-target="recipe"]').click();
  await opened(page, "#modal-host-2");
  await scan(page, at("a new recipe"));
  const recipe = await fillQuick(page, { name: "Zuppa", servings: "2" });
  await recipe.getByRole("alert").waitFor();
  await scan(page, at("a new recipe refused"));

  await fresh();
  await picker(page, "Cena", true);
  await scan(page, at("the picker of what was eaten instead"));

  await fresh();
  const meal = await page.locator('#day-panel a[hx-get*="/items/new?start"]').first().getAttribute("hx-get");
  for (const query of ["", "?cheat=1"]) {
    const path = meal.split("?")[0];
    await page.goto(base + path + query);
    await page.locator("main [data-picker-row]").first().waitFor();
    await scan(page, at(`the page of the picker${query}`));
  }

  await fresh();
  let row = await rowMenu(page, "Riso");
  await row.locator('[id^="move-targets-"] summary').click();
  await scan(page, at("the menu of a row"));
  await row.locator('[hx-get*="/replace?"]').click();
  dialog = await opened(page);
  await dialog.locator("input[name=choice]").first().check();
  await scan(page, at("replacing an ingredient"));

  await fresh();
  row = await rowMenu(page, "Zuppa");
  await row.locator('[hx-get*="/customize?"]').click();
  await opened(page);
  await page.locator('#modal-host input[name^="qty_"]').first().waitFor();
  await scan(page, at("the variations of a recipe"));

  // Who eats has no button without a household.
  await fresh();
  const item = await page.locator("#day-panel li[data-id]", { hasText: "Riso" }).first().getAttribute("data-id");
  await page.evaluate((id) => window.htmx.ajax("GET", `/meal-items/${id}/people`, "#modal-host"), item);
  await opened(page);
  await scan(page, at("who eats a row"));
}

const SHOP = "/shopping-list";

// Adds an item by hand to the list of the page: its dialog closes and the list comes back with the row.
async function addItem(page, name, quantity = "", unit = "g") {
  await page.locator('[data-sheet="shop-add"]:visible').click();
  const dialog = page.locator("#shop-add[open]");
  // The suggestions are asked for 200 ms after the text: later than the item, they would stop its refresh.
  const suggested = page.waitForResponse((r) => r.url().includes(`${SHOP}/suggest`));
  await dialog.locator("input[name=description]").fill(name);
  await suggested;
  await dialog.locator("input[name=quantity]").fill(quantity);
  await dialog.locator("select[name=unit]").selectOption(unit);
  await dialog.locator("button.btn-primary").click();
  await dialog.waitFor({ state: "detached" });
  await page.locator('#shop-list li[data-id^="u"]', { hasText: name }).first().waitFor({ state: "attached" });
}

// A form of the list, as a browser without scripts sends it.
async function send(page, path, fields) {
  const status = await page.evaluate(async ([to, more]) => {
    const csrf_token = document.querySelector("input[name=csrf_token]").value;
    const body = new URLSearchParams({ csrf_token, ...more });
    return (await fetch(to, { method: "POST", body })).status;
  }, [path, fields]);
  if (status !== 200) throw new Error(`${path}: ${status}`);
}

// Every dialog and state of the shopping list. The list stays as the setup left it, but for how it is
// grouped, which is set each time.
async function shopping(page, view, mode) {
  const at = (what) => `the shopping list ${what}, ${view}, ${mode}`;
  const grouped = async (group) => {
    await open(page, SHOP);
    await send(page, `${SHOP}/grouping`, { group });
    await open(page, SHOP);
  };
  const row = (name) => page.locator("#shop-list li[data-id]", { hasText: name }).first();
  const menu = async (name) => {
    await row(name).locator('[data-popover^="shop-menu-"]').click();
    await row(name).locator('[id^="shop-menu-"]').waitFor();
  };

  await grouped("none");
  for (const section of ["skipped", "cart"]) await page.locator(`details[data-shop-acc=${section}] summary`).first().click();
  await row("Detersivo").locator(".chip-warn, [data-shop-name]").first().waitFor();
  await page.locator("#shop-list [data-similar]").first().waitFor();
  await scan(page, at("with its sections open"));
  await menu("Riso");
  await scan(page, at("with the menu of a row"));
  await row("Riso").locator("[data-open-sheet]").click();
  await row("Riso").locator("details[data-sheet][open] input[name=quantity]").waitFor();
  await scan(page, at("with the quantity of a row"));

  for (const name of ["Detersivo", "Basilico"]) {
    await open(page, SHOP);
    await menu(name);
    if (name === "Detersivo") await scan(page, at("with the menu of an item added by hand"));
    await row(name).locator("[data-open-sheet]").click();
    await row(name).locator("details[data-sheet][open] input[name=description]").waitFor();
    await scan(page, at(`with ${name} being changed`));
  }

  await open(page, SHOP);
  await page.locator('[data-popover="shop-menu"]').click();
  await page.locator("#shop-menu").waitFor();
  await scan(page, at("with its menu"));
  await page.locator('[data-open-sheet="shop-sheet-copy"]').click();
  await page.locator("#shop-sheet-copy[open] [data-copy-tab]").first().waitFor();
  await scan(page, at("with the lists to copy from"));

  await open(page, SHOP);
  await page.locator('[data-sheet="shop-add"]:visible').click();
  await page.locator("#shop-add[open]").waitFor();
  await scan(page, at("with the dialog of a new item"));
  await page.locator("#shop-add input[name=description]").pressSequentially("Deter");
  await page.locator("#shop-suggest [data-suggest]").first().waitFor();
  await scan(page, at("with suggestions"));

  await open(page, SHOP);
  await page.locator("input[data-shop-search]:visible").fill("zzzz");
  await page.locator("[data-shop-none]").waitFor();
  await scan(page, at("with nothing found"));

  await grouped("category");
  await scan(page, at("by category"));
  await grouped("custom");
  await scan(page, at("in the order of the user"));
  await page.locator("[data-reorder-toggle]").click();
  await page.locator("[data-move]:visible").first().waitFor();
  await scan(page, at("being ordered"));

  const later = new Date(Date.now() + 70 * 86400000).toISOString().slice(0, 10);
  for (const [what, query] of [["of the check before shopping", "?check=1"], ["of an empty week", `?week=${later}`],
    ["of three weeks", `?week=${later}&weeks=3`]]) {
    await open(page, SHOP + query);
    await scan(page, at(what));
  }

  // Merged, then put back for the next view.
  await open(page, SHOP);
  await page.locator('[data-similar] form[action*="/merge?"] button').first().click();
  await page.locator(".toast-undo").waitFor();
  await scan(page, at("with two rows merged"));
  await page.locator(".toast-undo button").click();
  await page.locator('[data-similar] form[action*="/merge?"]').first().waitFor();

  await open(page, `${SHOP}?check=1`);
  const riso = page.locator(".pc-row", { hasText: "Riso" }).first();
  await riso.locator("label", { has: page.locator("input[value=some]") }).click();
  await riso.locator('input[name^="have-"]').fill("x");
  await page.locator("[data-precheck] button").first().click();
  await page.getByText("Alcune risposte non si sono potute applicare", { exact: false }).first().waitFor();
  await scan(page, at("with the check before shopping refused"));

  // The field takes no such number: the form is sent without it.
  await open(page, SHOP);
  const list = await page.locator("#shop-add form").getAttribute("action");
  await page.evaluate(async (to) => {
    const csrf_token = document.querySelector("input[name=csrf_token]").value;
    const body = new URLSearchParams({ csrf_token, description: "Pane", quantity: "x" });
    await fetch(to, { method: "POST", body, redirect: "manual" });
  }, list);
  await open(page, SHOP);
  await page.getByText("Inserisci una quantità maggiore di zero", { exact: false }).first().waitFor();
  await scan(page, at("with a refusal"));
}

const LIBRARY = "/ingredients";

// The dialog of the categories of who is on the list.
async function categories(page) {
  await page.getByRole("button", { name: "Categorie", exact: true }).click();
  await page.locator("#ing-categories[open]").waitFor();
}

// The way to the form of an ingredient, from the list.
async function ingredientPath(page, name) {
  await open(page, `${LIBRARY}?q=${name}`);
  const link = page.locator("#ingredient-results a[href$='/edit']").filter({ hasText: new RegExp(`^${name}$`) });
  return link.first().getAttribute("href");
}

// Every state of the library of ingredients. Nothing in it changes; `other` is the session of an account
// that made none of them.
async function library(page, view, mode, other) {
  const at = (what) => `the library ${what}, ${view}, ${mode}`;
  const search = page.locator("[data-ingredient-search]");
  const filters = page.locator('[data-popover="ing-filters"]');

  await open(page, LIBRARY);
  await categories(page);
  await scan(page, at("with the categories"));
  const trash = page.getByRole("button", { name: "Elimina Dispensa" });
  const question = page.locator("#_confirm-overlay");
  // Both ways out of the question leave the dialog open and give the focus back.
  const kept = async (how) => {
    await question.waitFor({ state: "detached" });
    const back = await trash.evaluate((b) => b === document.activeElement && b.closest("dialog").open);
    if (!back) throw new Error(`after ${how}: the dialog is closed or the focus is elsewhere`);
  };
  await trash.click();
  await question.waitFor();
  await scan(page, at("asking before a category is deleted"));
  await page.locator("#_confirm-cancel").click();
  await kept("Annulla");
  await trash.press("Enter");
  await question.waitFor();
  await page.keyboard.press("Escape");
  await kept("Escape");
  // A dialog closed by no key, as by the back gesture of a phone, takes its question with it.
  await trash.click();
  await question.waitFor();
  await page.locator("#ing-categories").evaluate((d) => d.close());
  await question.waitFor({ state: "detached" });

  await open(page, LIBRARY);
  await page.locator("#ingredient-results nav a").first().click();
  await page.waitForURL("**/ingredients?page=2");
  await scan(page, at("on its second page"));
  await filters.click();
  await page.locator("#ing-filters").waitFor();
  await scan(page, at("with the menu of the filters"));
  const category = await page.locator("#ing-filters select[name=category] option", { hasText: "Dispensa" }).getAttribute("value");
  await page.locator("#ing-filters select[name=category]").selectOption(category);
  await page.waitForURL(`**/ingredients?*category=${category}*`);
  await page.locator("#ingredient-results a", { hasText: "Riso" }).waitFor();
  await filters.click();
  await page.locator("#ing-filters a").waitFor();
  await scan(page, at("with a filter"));
  // The live search keeps the filter.
  await search.fill("zzzz");
  await page.locator("#ingredient-results", { hasText: "zzzz" }).waitFor();
  await scan(page, at("with nothing found"));
  await search.fill("ris");
  await page.locator("#ingredient-results a", { hasText: "Riso" }).waitFor();
  if (await page.locator("#ingredient-results a", { hasText: "Farro" }).count()) throw new Error("the search lost the filter");
  await open(page, `${LIBRARY}?src=off`);
  await scan(page, at("with nothing in a filter"));

  await open(page, `${LIBRARY}/new`);
  await page.locator("details summary").click();
  for (const [name, value] of Object.entries({ name: "x", kcal: "x", protein: "1", carbs: "1", fat: "1", fiber: "2" })) {
    await page.fill(`main input[name=${name}]`, value);
  }
  await page.locator("main label", { has: page.locator("input[name=unit][value=ml]") }).click();
  await page.locator("[data-unit-label]", { hasText: "ml" }).waitFor();
  await page.locator("main label", { has: page.locator("input[name=allergen_ids]") }).first().click();
  await scan(page, at("with a new ingredient being filled"));
  await page.locator(".formbar button").click();
  await page.locator("main").getByRole("alert").waitFor();
  await scan(page, at("with a new ingredient refused"));

  const riso = await ingredientPath(page, "Riso");
  await open(page, riso);
  await scan(page, at("with an ingredient"));
  await page.locator("#move-into").selectOption({ index: 1 });
  await page.locator('form[action$="/move"] button').click();
  await page.locator("#_confirm-overlay").waitFor();
  await scan(page, at("asking before the uses move"));

  const context = await visitor(view, mode, other);
  const theirs = await context.newPage();
  await open(theirs, LIBRARY);
  await scan(theirs, at("of who made nothing"));
  await open(theirs, riso);
  await scan(theirs, at("with an ingredient of another"));
  await context.close();
}

const RECIPES = "/recipes";

// The address of a recipe, from the list that `filter` shows.
async function recipePath(page, name, filter = "mine") {
  await open(page, `${RECIPES}?f=${filter}`);
  const link = page.locator("#recipe-results a.font-semibold").filter({ hasText: new RegExp(`^${name}$`) });
  return link.getAttribute("href");
}

// Every state of the recipes. Nothing in them changes; `other` is the session of an account whose only recipe
// is public, `draft` the address of a draft.
async function recipes(page, view, mode, other, draft) {
  const at = (what) => `the recipes ${what}, ${view}, ${mode}`;
  const asked = async (what) => {
    await page.locator("#_confirm-overlay").waitFor();
    await scan(page, at(what));
    await page.locator("#_confirm-cancel").click();
  };
  const soup = "Risotto";
  const menu = async () => {
    await open(page, RECIPES);
    const row = page.locator("#recipe-results .card > div", { has: page.getByRole("link", { name: soup, exact: true }) });
    await row.locator('[data-popover^="recipe-menu-"]').click();
    await row.locator('[id^="recipe-menu-"]').waitFor();
    return row;
  };

  await open(page, RECIPES);
  await page.locator('[data-popover="recipes-more"]').click();
  await page.locator("#recipes-more").waitFor();
  await scan(page, at("with their menu"));
  let row = await menu();
  await scan(page, at("with the menu of one"));
  await row.locator('button[form^="recipe-delete-"]').click();
  await asked("asking before one is deleted");
  row = await menu();
  await row.locator('[hx-get$="/duplicate"]').click();
  let dialog = await opened(page);
  await scan(page, at("with the dialog of a copy"));
  await dialog.locator("input[name=new_name]").fill(soup);
  await dialog.locator("button.btn-primary").click();
  await dialog.getByRole("alert").waitFor();
  await scan(page, at("with a copy refused"));

  if (view === "desktop") {
    // A phone has no boxes to choose with.
    await open(page, RECIPES);
    const bar = page.locator("[data-recipes-toolbar]");
    await page.locator("[data-recipes-select-all]").check();
    await bar.waitFor();
    await scan(page, at("with all chosen"));
    await page.locator("[data-recipes-clear]").click();
    await bar.waitFor({ state: "hidden" });
    await page.locator("[data-recipes-checkbox]").first().check();
    await bar.locator("button.btn-danger").click();
    await asked("asking before those chosen are deleted");
  }

  await open(page, `${RECIPES}?f=others`);
  await page.locator("#recipe-results a", { hasText: "Torta" }).first().waitFor();
  await scan(page, at("of others"));
  // The live search keeps the filter.
  await page.locator("main input[name=q]").fill("risotto");
  await page.locator("#recipe-results p", { hasText: "risotto" }).waitFor();
  await scan(page, at("with nothing found"));

  await open(page, `${RECIPES}/new`);
  for (const [name, value] of [["name", "Nuova"], ["servings", "x"]]) await page.fill(`main input[name=${name}]`, value);
  await page.locator('main form[action="/recipes"] button').click();
  await page.locator("main").getByRole("alert").waitFor();
  if ((await page.locator("main input[name=servings]").inputValue()) !== "x") throw new Error("what was typed is lost");
  await scan(page, at("with a new one refused"));

  const own = await recipePath(page, soup);
  await open(page, own);
  await scan(page, at("with one"));
  const pieces = page.locator("[data-qty-row]", { hasText: "Farro" });
  await pieces.locator("[data-qty-open]").click();
  await pieces.locator("label", { hasText: "g" }).last().waitFor();
  await scan(page, at("with a quantity being changed"));
  await pieces.locator("input[name=quantity]").fill("x");
  await pieces.locator("button.btn-primary").click();
  await page.locator("main p[role=alert]:not([hidden])").waitFor();
  await scan(page, at("with a quantity refused"));

  await open(page, own);
  const search = page.locator("#recipe-ing-search");
  await search.fill("Farro");
  await page.locator("#picker-results [data-picker-row] summary").first().click();
  await scan(page, at("with an ingredient to add"));
  await search.fill("zzzz");
  await page.locator("#picker-results [data-picker-row]").first().waitFor({ state: "detached" });
  await scan(page, at("with no ingredient found"));
  await page.locator('main button[hx-get="/quick/ingredient"]').click();
  await opened(page);
  await scan(page, at("with a new ingredient"));

  await open(page, own);
  await page.locator('[data-qty-row] [hx-get$="/replace"]').first().click();
  dialog = await opened(page);
  await dialog.locator("input[name=choice]").first().check();
  await scan(page, at("with an ingredient being replaced"));

  await open(page, own);
  await page.locator('[data-popover="recipe-actions"]').click();
  await page.locator("#recipe-actions").waitFor();
  await scan(page, at("with the actions of one"));
  await page.locator("#recipe-actions button").click();
  await asked("asking before the one of the page is deleted");
  await page.locator("main textarea[name=description]").fill("Mezz'ora");
  await page.locator("main input[name=servings]").fill("0");
  await page.locator(`main form[action="${own}"] button`).click();
  await page.locator("main p[role=alert]:not([hidden])").waitFor();
  await scan(page, at("with details refused"));

  await open(page, draft);
  await scan(page, at("with a draft"));
  await open(page, await recipePath(page, "Zuppa"));
  await scan(page, at("with an empty one"));
  await open(page, await recipePath(page, "Torta", "others"));
  if (await page.locator("main form").count()) throw new Error("the recipe of another has a form");
  await scan(page, at("with one of another"));

  const context = await visitor(view, mode, other);
  const theirs = await context.newPage();
  await open(theirs, `${RECIPES}?f=used`);
  await scan(theirs, at("with nothing in a filter"));
  await context.close();
}

const PROFILE = "/profile";
const WEIGHT = "/profile/peso";
const SETUP = "/onboarding";

// Halfway through its transition a button has colours that are not its own.
const settled = (button) => button.evaluate((b) => Promise.all(b.getAnimations().map((a) => a.finished)));

// The profile, the weigh-ins and the setup of an account: of `state`, that has all of them, and of `other`,
// that has none. Nothing in them changes.
async function profile(page, view, mode, other) {
  const at = (what) => `${what}, ${view}, ${mode}`;

  await open(page, PROFILE);
  await page.locator("#tdee-value", { hasText: /\d/ }).waitFor();
  await scan(page, at("the profile"));
  await page.locator("#btn-cut").click();
  await page.locator("#btn-cut.is-on").waitFor();
  await settled(page.locator("#btn-cut"));
  await scan(page, at("the profile with a preset, not saved"));
  await page.locator("#f-tk").fill("2600");
  await page.locator("#rebalance-panel:not(.hidden)").waitFor();
  await scan(page, at("the profile with macros to recalculate"));
  await page.locator("#f-tp").fill("900");
  await page.locator("#err-f-tp:not(.hidden)").waitFor();
  await scan(page, at("the profile with a goal too high"));
  // The script lets no wrong form go: sent as a browser without it does.
  await page.locator("#profile-form").evaluate((form) => form.submit());
  await page.locator("main p[role=alert]").waitFor();
  await scan(page, at("the profile refused"));

  await open(page, WEIGHT);
  await page.locator('[data-chart="weight"] svg').waitFor();
  await scan(page, at("the weigh-ins"));
  await page.locator("#weight-more").click();
  await page.locator("[data-weight-more]:not(.hidden)").first().waitFor();
  await scan(page, at("all the weigh-ins"));
  await page.locator('form[action$="/delete"] button').first().click();
  await page.locator("#_confirm-overlay").waitFor();
  await scan(page, at("asking before a weigh-in is deleted"));
  await open(page, `${WEIGHT}?giorni=30`);
  if (await page.locator("[data-chart]").count()) throw new Error("one weigh-in has a chart");
  await scan(page, at("the weigh-ins without a chart"));
  await page.locator('[data-sheet="weight-add"]').click();
  const dialog = page.locator("#weight-add[open]");
  await dialog.waitFor();
  await scan(page, at("a new weigh-in"));
  await dialog.locator("input[name=weight_kg]").fill("x");
  await Promise.all([page.waitForLoadState("load"), dialog.locator("button.btn-primary").click()]);
  await page.locator("main p[role=alert]").waitFor({ state: "attached" });
  await dialog.waitFor();
  if ((await dialog.locator("input[name=weight_kg]").inputValue()) !== "x") throw new Error("what was typed is lost");
  await scan(page, at("a weigh-in refused"));

  for (let step = 1; step <= 5; step++) {
    await open(page, `${SETUP}?step=${step}`);
    await scan(page, at(`the step ${step} of the setup`));
  }
  await open(page, `${SETUP}?step=2`);
  await page.locator('[data-preset="bulk"]').click();
  await page.locator('[data-preset="bulk"][aria-pressed=true]').waitFor();
  await page.locator("#ob-kcal").fill("2600");
  await page.locator("#ob-rebalance:not(.hidden)").waitFor();
  await settled(page.locator('[data-preset="bulk"]'));
  await scan(page, at("the setup with macros to recalculate"));

  const context = await visitor(view, mode, other);
  const theirs = await context.newPage();
  for (const path of [PROFILE, WEIGHT, `${SETUP}?step=2`, `${SETUP}?step=4`]) {
    await open(theirs, path);
    await scan(theirs, at(`${path} of who has nothing`));
  }
  await context.close();
}

const STATS = "/stats";
const HOUSEHOLD = "/settings/household";

// The statistics, the people of the household and where they show: of `family`, that has both, and of `other`,
// that has none. Nothing in them changes.
async function family(view, mode, family, other) {
  const at = (what) => `${what}, ${view}, ${mode}`;
  const context = await visitor(view, mode, family);
  const page = await context.newPage();

  await open(page, STATS);
  for (const chart of ["tdee", "macro", "weight", "adherence", "cheats"]) {
    await page.locator(`[data-chart="${chart}"] svg`).waitFor();
  }
  await page.locator('form[action="/tdee/accept"]').waitFor();
  await scan(page, at("the statistics"));
  await page.locator("#weeks-toggle").click();
  await page.locator("#weeks-toggle[aria-expanded=true]").waitFor();
  if ((await page.locator("tbody tr:visible").count()) !== 12) throw new Error("not all the weeks are shown");
  await scan(page, at("the statistics with all the weeks"));
  // The field sends what the page showed, here another number.
  await page.locator("input[name=estimated_tdee]").evaluate((field) => { field.value = "1234"; });
  await Promise.all([page.waitForEvent("load"), page.locator('form[action="/tdee/accept"] button').click()]);
  await page.locator("#flash-msg", { hasText: "La stima è cambiata" }).waitFor();
  await scan(page, at("an estimate that has changed"));

  await open(page, HOUSEHOLD);
  await scan(page, at("the household"));
  await page.locator('[data-sheet="hh-new"]').click();
  await page.locator("#hh-new[open]").waitFor();
  await scan(page, at("a new person"));
  await page.keyboard.press("Escape");
  await page.locator('[data-sheet^="hh-p"]').first().click();
  const person = page.locator('dialog[id^="hh-p"][open]');
  await person.waitFor();
  await scan(page, at("a person"));
  await person.locator("button.text-danger").click();
  await page.locator("#_confirm-overlay").waitFor();
  await scan(page, at("asking before a person is removed"));
  await page.locator("#_confirm-cancel").click();
  // The fields let no wrong form go: sent without them.
  await page.evaluate(async (to) => {
    const csrf_token = document.querySelector("input[name=csrf_token]").value;
    await fetch(to, { method: "POST", body: new URLSearchParams({ csrf_token }), redirect: "manual" });
  }, HOUSEHOLD);
  await open(page, HOUSEHOLD);
  await page.locator("#flash-msg", { hasText: "Inserisci un nome" }).waitFor();
  await scan(page, at("a person refused"));

  await open(page, "/");
  await scan(page, at("the week of a household"));
  await page.locator('#day-panel [data-popover^="meal-sum-"]').first().click();
  await page.locator('#day-panel [id^="meal-sum-"]:visible').waitFor();
  await scan(page, at("a meal for each person"));
  await open(page, "/");
  await page.locator('#day-panel [hx-get*="/people?"]:visible').first().click();
  await (await opened(page)).locator('input[name^="q_"]').nth(1).waitFor();
  await scan(page, at("who eats how much of a row"));
  await open(page, "/");
  const row = (await picker(page, "Pranzo")).locator("[data-picker-row]").first();
  await row.locator("summary").click();
  await row.locator('input[name^="q_"]:visible').first().waitFor();
  await row.locator('.skip-chip:has(input[name^="skip_"]):visible').nth(1).waitFor();
  await scan(page, at("the picker of a household with a row open"));
  await open(page, SHOP);
  await page.locator("#shop-list details[data-similar] summary").first().click();
  await page.locator("#shop-list details[data-similar][open] li").first().waitFor();
  await scan(page, at("the shopping list with who needs how much"));
  await context.close();

  const without = await visitor(view, mode, other);
  const theirs = await without.newPage();
  await open(theirs, STATS);
  if (await theirs.locator("[data-chart], #chart-data").count()) throw new Error("charts without data");
  await scan(theirs, at("the statistics of who has nothing"));
  await open(theirs, HOUSEHOLD);
  await scan(theirs, at("the household of who has no goal"));
  await without.close();
}

const later = new Date(Date.now() + 140 * 86400000).toISOString().slice(0, 10);

// The templates, and a week without meals that is filled, emptied and given a file. At the end all is as before.
async function templates(page, view, mode, own, empty) {
  const at = (what) => `${what}, ${view}, ${mode}`;
  const said = (text) => page.locator("#flash-msg", { hasText: text }).waitFor();
  const question = page.locator("#_confirm-overlay");
  const sent = (button) => Promise.all([page.waitForEvent("load"), button.click()]);

  await open(page, "/templates/new");
  await scan(page, at("a new template"));
  await page.fill("main input[name=name]", "  ");
  await sent(page.locator("main button.btn-primary"));
  await page.locator("main p[role=alert]").waitFor();
  await scan(page, at("a new template refused"));

  await open(page, own);
  await scan(page, at("a template"));
  await page.locator("[data-day-open]").first().click();
  await page.locator('[data-day-group="0"] input[name=slot_name]:focus').waitFor();
  await scan(page, at("a template with a day opened"));
  await page.locator('[data-day-group="0"] input[name=slot_name]').fill("  ");
  await sent(page.locator('[data-day-group="0"] form button').last());
  await page.locator("main p[role=alert]").waitFor();
  await scan(page, at("a meal refused"));
  await page.fill("aside input[name=name]", "  ");
  await sent(page.locator("aside form button").first());
  await page.locator("aside p[role=alert]").waitFor();
  await scan(page, at("the name of a template refused"));
  if (view === "desktop") {
    // By its handle a meal goes over the one before, and stays there.
    await open(page, own);
    const meals = page.locator('[data-day-group="-1"] [data-id]');
    const order = () => meals.evaluateAll((rows) => rows.map((row) => row.dataset.id).join());
    const before = await order();
    const [from, to] = [await meals.last().locator("[data-grip]").boundingBox(), await meals.first().boundingBox()];
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(from.x + 5, to.y + to.height / 2, { steps: 10 });
    await page.mouse.move(from.x + 5, to.y + 4, { steps: 5 });
    await Promise.all([page.waitForResponse((r) => r.url().endsWith("/reorder") && r.status() === 204), page.mouse.up()]);
    const after = await order();
    await open(page, own);
    if (after === before || after !== (await order())) throw new Error("a meal that was dragged is not in its place");

    // By its button too: one place down, said aloud, and kept (DV-214).
    const [first, second, ...rest] = after.split(",");
    const down = meals.first().locator('[data-move="down"]');
    await Promise.all([page.waitForResponse((r) => r.url().endsWith("/reorder") && r.status() === 204), down.click()]);
    const moved = [second, first, ...rest].join();
    const ends = await meals.evaluateAll((rows) => rows.map((row) => [...row.querySelectorAll("[data-move]")].map((b) => (b.getAttribute("aria-disabled") === "true" ? 1 : 0)).join("")));
    const wanted = ends.map((_, i) => `${i === 0 ? 1 : 0}${i === ends.length - 1 ? 1 : 0}`);
    if (ends.join() !== wanted.join()) throw new Error(`the buttons at the ends are not off: ${ends}`);
    const words = await page.locator("[data-move-status]").textContent();
    if (!words.endsWith(`, 2/${ends.length}`)) throw new Error(`the new place is not said: ${words}`);
    await open(page, own);
    if ((await order()) !== moved) throw new Error("a meal moved by its button is not in its place");
  }

  await open(page, empty);
  await scan(page, at("a template without meals"));
  await page.locator('[data-popover="template-actions"]').click();
  await page.locator("#template-actions").waitFor();
  await scan(page, at("the actions of a template"));

  // Playwright clicks also what is cut at the left edge.
  const onScreen = async (id) => {
    const { x, width } = await page.locator(id).boundingBox();
    if (x < 0 || x + width > VIEWS[view].viewport.width) throw new Error(`${id} is past the edge of the screen`);
  };
  await onScreen("#template-actions");

  const week = `/?start=${later}`;
  const menu = async (path) => {
    await open(page, path);
    await page.locator('[data-popover="week-menu"]').click();
    await page.locator("#week-menu").waitFor();
    await onScreen("#week-menu");
  };
  await open(page, week);
  await scan(page, at("a week to fill"));
  await sent(page.locator('form[action="/week/apply-template"] button'));
  await said("Template applicato");
  await scan(page, at("a week filled"));
  await open(page, own);
  await page.locator('[data-popover="template-actions"]').click();
  await page.locator("#template-actions button").click();
  await question.waitFor();
  await scan(page, at("asking before a template is deleted"));
  await sent(page.locator("#_confirm-ok"));
  await said("non si può eliminare");
  await scan(page, at("a template in use"));

  await menu(week);
  await scan(page, at("the menu of a week"));
  // The row of the buttons has another width in English.
  await send(page, "/language", { lang: "en" });
  await menu(week);
  await scan(page, at("the menu of a week in English"));
  await send(page, "/language", { lang: "it" });
  await menu(week);
  await page.setInputFiles("#csv-file", { name: "a.csv", mimeType: "text/csv", buffer: Buffer.from(
    "giorno,pasto,tipo,nome,quantita,unita\nLunedi,Merenda,ingrediente,Riso,5,g\nLunedi,Pranzo,ingrediente,Niente,5,g\n") });
  await sent(page.locator("#week-menu button[type=submit]"));
  await said("lunedi/Merenda");
  await scan(page, at("a file with nothing for the week"));
  await menu(week);
  await page.locator("#week-menu button.text-danger").click();
  await question.waitFor();
  await scan(page, at("asking before a week is emptied"));
  await page.keyboard.press("Escape");
  await question.waitFor({ state: "detached" });
  await menu(week);
  await page.locator("#week-menu button.text-danger").click();
  await sent(page.locator("#_confirm-ok"));
  await said("svuotata");
}

const PLAN = "/piano-nutrizionale";

// The nutrition plan, from the meals of the template to a week made from it. At the end no variation is left.
async function plan(page, view, mode, empty, other) {
  const at = (what) => `the nutrition plan ${what}, ${view}, ${mode}`;
  const sent = (button) => Promise.all([page.waitForEvent("load"), button.click()]);
  const meal = (name) => page.locator("main section", { has: page.getByRole("heading", { name, exact: true }) });
  const variation = (name) => page.locator("[data-var]", { hasText: name });
  const shown = (name) => variation(name).locator("[id^=var-items-]");
  const make = async (of, name) => {
    await meal(of).locator("[data-new-variation]").click();
    await page.fill("#var-new[open] input[name=name]", name);
    await sent(page.locator("#var-new button.btn-primary"));
  };
  const adding = async (name) => {
    if (!(await shown(name).isVisible())) await variation(name).locator("[data-var-toggle]").click();
    await shown(name).locator('[hx-get$="/add-food"]').click();
    const dialog = await opened(page);
    await dialog.locator("[data-picker-row]").first().waitFor();
    return dialog;
  };

  const context = await visitor(view, mode, other);
  const none = await context.newPage();
  await open(none, PLAN);
  await scan(none, at("without a template in use"));
  await none.locator('[data-popover="tpl-menu"]').click();
  await none.locator("#tpl-menu").waitFor();
  await scan(none, at("with no template to choose"));
  await context.close();

  await open(page, PLAN);
  await send(page, `${empty}/activate`, {});
  await open(page, PLAN);
  await scan(page, at("with an empty template"));
  await page.locator('[data-popover="tpl-menu"]').click();
  await page.locator("#tpl-menu").waitFor();
  await scan(page, at("with the templates to choose"));
  await sent(page.locator("#tpl-menu button", { hasText: "Settimana tipo" }));
  await meal("Brunch").waitFor();
  await scan(page, at("with no variation"));

  await meal("Pranzo").locator("[data-new-variation]").click();
  await page.locator("#var-new[open] [data-var-new-meal]", { hasText: "Pranzo" }).waitFor();
  await scan(page, at("with a new variation"));
  await page.locator("#var-new [data-modal-close]").first().click();
  await page.locator("#var-new[open]").waitFor({ state: "detached" });
  await make("Pranzo", "Veloce");
  await make("Cena", "");
  const closed = await page.locator("[data-var] > [id^=var-items-]").evaluateAll((panels) => panels.map((panel) => panel.hidden));
  if (closed.join() !== "false,true") throw new Error("the first variation alone should be open");
  await scan(page, at("with two variations"));

  let dialog = await adding("Veloce");
  await scan(page, at("with a food to add"));
  await dialog.locator("[data-picker-row] summary").first().click();
  await scan(page, at("with the row of a food open"));
  await dialog.locator("[data-ingredient-search]").fill("zzzz");
  await dialog.locator("[data-picker-row]").first().waitFor({ state: "detached" });
  await scan(page, at("with no food found"));
  await dialog.locator("[data-ingredient-search]").fill("8999999999995");
  await dialog.locator('[hx-get^="/quick/ingredient?barcode"]').click();
  await opened(page, "#modal-host-2");
  await scan(page, at("with a new ingredient over the picker"));
  await page.locator("#modal-host-2 [data-modal-close]").first().click();
  await page.locator("#modal-host-2 dialog").waitFor({ state: "detached" });
  await dialog.locator("[data-ingredient-search]").fill("Riso");
  let row = dialog.locator("[data-picker-row]", { has: page.getByText("Riso", { exact: true }) });
  await row.locator("summary").click();
  await row.locator("input[name=quantity]").fill("80,5");
  await sent(row.locator("form button"));
  await shown("Veloce").getByText("80,5 g").waitFor();

  dialog = await adding("Veloce");
  await dialog.locator('[data-nutr-tab="recipe"]').click();
  row = dialog.locator("[data-picker-row]", { hasText: "Risotto" });
  await row.locator("summary").click();
  await scan(page, at("with a recipe to add"));
  await sent(row.locator("form button"));
  await shown("Veloce").getByText("Risotto").waitFor();
  await scan(page, at("with two foods"));

  await page.evaluate(async () => {
    const csrf_token = document.querySelector("input[name=csrf_token]").value;
    await fetch("/nutrizionista/items", { method: "POST", body: new URLSearchParams({ csrf_token }), redirect: "manual" });
  });
  await open(page, PLAN);
  await page.locator("#flash-msg", { hasText: "Variante non valida" }).waitFor();
  await scan(page, at("with a refusal"));

  // A week that can be filled from it.
  await open(page, `/?start=${new Date(Date.parse(later) + 7 * 86400000).toISOString().slice(0, 10)}`);
  await page.locator('form[action="/week/generate"] button:enabled').waitFor();
  await scan(page, at("to fill a week"));

  await open(page, PLAN);
  const actions = async (name) => {
    await variation(name).first().locator('[data-popover^="var-menu-"]').click();
    const menu = variation(name).first().locator("[id^=var-menu-]");
    await menu.waitFor();
    return menu;
  };
  let menu = await actions("Veloce");
  await scan(page, at("with the actions of a variation"));
  await menu.locator("input[name=name]").fill("Lenta");
  await sent(menu.locator('form[action$="/rename"] button'));
  menu = await actions("Lenta");
  await sent(menu.locator('form[action$="/duplicate"] button'));
  await variation("Lenta (copia)").waitFor();
  if (!(await shown("Lenta (copia)").isVisible())) await variation("Lenta (copia)").locator("[data-var-toggle]").click();
  await sent(shown("Lenta (copia)").locator("form button").first());
  if ((await shown("Lenta (copia)").locator("form").count()) !== 1) throw new Error("a food was not removed");
  for (const name of ["Lenta (copia)", "Lenta", "Variante principale"]) {
    menu = await actions(name);
    await menu.locator('form[action$="/delete"] button').click();
    await page.locator("#_confirm-overlay").waitFor();
    if (name === "Lenta") await scan(page, at("asking before a variation is deleted"));
    await sent(page.locator("#_confirm-ok"));
  }
  if (await page.locator("[data-var]").count()) throw new Error("a variation is left in the plan");
}

// An account with a meal, a reminder, a meal time and a token, so that the lists have a row.
const first = await visitor("desktop", "chiaro");
const setup = await first.newPage();
await open(setup, "/register");
for (const [name, value] of Object.entries(account)) await setup.fill(`main input[name=${name}]`, value);
await Promise.all([setup.waitForURL("**/onboarding"), setup.press("main input[name=password]", "Enter")]);
// The tour opens on the first week seen, until it is ended: scanned now, in every view and mode.
const fresh = await first.storageState();
for (const view of Object.keys(VIEWS)) {
  for (const mode of ["chiaro", "scuro"]) {
    const context = await visitor(view, mode, fresh);
    const page = await context.newPage();
    await open(page, "/");
    await page.locator(".shepherd-element").first().waitFor();
    await scan(page, `/ with the tour, ${view}, ${mode}`);
    await open(page, RECIPES);
    await scan(page, `the recipes of who made none, ${view}, ${mode}`);
    await open(page, LIBRARY);
    await categories(page);
    await scan(page, `the library with no category yet, ${view}, ${mode}`);
    await context.close();
  }
}
// Its end is saved.
await open(setup, "/");
await setup.locator(".shepherd-element").first().waitFor();
await Promise.all([setup.waitForResponse("**/tour/dismiss"), setup.keyboard.press("Escape")]);
for (const [row, fields] of [[0, { name: "Pranzo", start_time: "12:30" }], [1, { name: "Acqua", start_time: "08:00" }]]) {
  await addDialog(setup, row);
  for (const [name, value] of Object.entries(fields)) await setup.fill(`#modal-host input[name=${name}]`, value);
  await setup.press("#modal-host input[name=name]", "Enter");
  await setup.locator("#day-panel").getByText(fields.name, { exact: true }).first().waitFor();
}
// A row of an ingredient and one of a recipe, another ingredient to put in their place, and a meal
// where something else was eaten.
await addDialog(setup, 0);
await setup.fill("#modal-host input[name=name]", "Cena");
await setup.fill("#modal-host input[name=start_time]", "20:00");
await setup.press("#modal-host input[name=name]", "Enter");
await setup.locator("#day-panel").getByText("Cena", { exact: true }).first().waitFor();
await open(setup, "/");
await setup.locator('#day-panel a[hx-get*="/items/new?start"]').first().click();
let picking = await opened(setup);
for (const [name, unit_weight_g] of [["Riso", ""], ["Farro", "60"]]) {
  await picking.locator('[data-quick-target="ingredient"]').click();
  await fillQuick(setup, { name, kcal: "350", protein: "7", carbs: "78", fat: "1", unit_weight_g });
  await picking.locator("[data-picker-row]", { hasText: name }).waitFor();
}
const riso = await addFood(setup, picking, "Riso", "80");
picking = await picker(setup, "Pranzo");
await picking.locator('[data-picker-tab="recipe"]').click();
await picking.locator('[data-quick-target="recipe"]').click();
await fillQuick(setup, { name: "Zuppa", servings: "2" });
await addFood(setup, picking, "Zuppa", "1");
picking = await picker(setup, "Cena", true);
await addFood(setup, picking, "Farro", "50");
// The recipe made above is empty: variations give its row in the meal the ingredients, and the dialog of the
// variations its fields.
await open(setup, "/");
const soup = await setup.locator("#day-panel li[data-id]", { hasText: "Zuppa" }).first().getAttribute("data-id");
const saved = await setup.evaluate(async ([item, ingredient]) => {
  const csrf_token = document.querySelector("input[name=csrf_token]").value;
  const body = new URLSearchParams({ csrf_token, [`qty_${ingredient}`]: "80" });
  const answer = await fetch(`/meal-items/${item}/customize`, { method: "POST", body, headers: { "HX-Request": "true" } });
  return answer.status;
}, [soup, riso]);
if (saved !== 204) throw new Error(`the variations of the recipe: ${saved}`);
// A workout today and one yesterday, for the recent ones and "as yesterday", and water up to the goal.
await open(setup, "/");
await addDialog(setup, 2);
await setup.fill("#modal-host input[name=duration_minutes]", "45");
await setup.fill("#modal-host input[name=at_time]", "18:30");
await setup.press("#modal-host input[name=duration_minutes]", "Enter");
await setup.locator('#day-panel [hx-get^="/allenamento/"]:visible').first().waitFor();
const logged = await setup.evaluate(async () => {
  const csrf_token = document.querySelector("input[name=csrf_token]").value;
  const day = new Date(Date.now() - 86400000);
  const two = (n) => String(n).padStart(2, "0");
  const logged_at = `${day.getFullYear()}-${two(day.getMonth() + 1)}-${two(day.getDate())}`;
  const body = new URLSearchParams({ csrf_token, activity_id: "7", logged_at, duration_minutes: "30" });
  return (await fetch("/allenamento", { method: "POST", body, headers: { "HX-Request": "true" } })).status;
});
if (logged !== 200) throw new Error(`the workout of yesterday: ${logged}`);
await open(setup, "/");
const water = setup.locator('#day-panel [id^="water-widget-"]:visible');
for (let i = 1; i <= 4; i++) {
  await water.getByRole("button", { name: "+500 ml" }).click();
  await water.locator("strong", { hasText: new RegExp(`^${i * 0.5}`.replace(".", "[.,]")) }).waitFor();
}
// Two lists of the past to copy from, and one with rows of every kind: in the cart, set aside, that look
// like others, and with a quantity as text.
for (const [days, items] of [[14, [["Spugne", "1", "pz"]]], [7, [["Detersivo", "2", "pz"], ["Carta", "", "g"]]],
  [0, [["Detersivo", "3", "pz"], ["Basilico", "", "g"], ["Riso", "2", "pz"], ["Pane", "500", "g"], ["Pane fresco", "1", "pz"],
    ["Mele", "1,5", "pz"], ["Mele (rosse)", "2", "pz"]]]]) {
  const day = new Date(Date.now() - days * 86400000).toISOString().slice(0, 10);
  await open(setup, `${SHOP}?week=${day}`);
  for (const item of items) await addItem(setup, ...item);
}
await open(setup, SHOP);
const typed = (name) => setup.locator('#shop-list li[data-id^="u"]', { hasText: name }).first();
const form = (name, action) => typed(name).locator(`form[action*="/${action}?"]`).first().getAttribute("action");
await send(setup, await form("Basilico", "edit"), { description: "Basilico", quantity_text: "un mazzo" });
await send(setup, await form("Pane", "toggle"), { checked: "1" });
await send(setup, await form("Pane fresco", "ignore"), { ignored: "1" });
await open(setup, "/settings/orari");
await setup.click("[data-mt-add]");
await setup.fill("#mt-dialog [data-mt-name]", "Pranzo");
await setup.fill("#mt-dialog [data-mt-start]", "12:30");
await Promise.all([setup.waitForLoadState("load"), setup.click("#mt-dialog .btn-primary")]);
await setup.getByText("Pranzo", { exact: true }).waitFor();
await open(setup, "/settings/account");
await setup.fill("#token input[name=name]", "Home Assistant");
await setup.press("#token input[name=name]", "Enter");
await setup.locator("#token code").waitFor();
await scan(setup, "/settings/account with a new token");
// A category with an ingredient in it, and more than a page of ingredients.
await send(setup, `${LIBRARY}/categories`, { name: "Dispensa" });
await open(setup, LIBRARY);
const pantry = await setup.locator("#ing-filters select[name=category] option", { hasText: "Dispensa" }).getAttribute("value");
const plain = { unit: "g", kcal: "350", protein: "7", carbs: "78", fat: "1" };
await send(setup, (await ingredientPath(setup, "Riso")).replace("/edit", ""), { ...plain, name: "Riso", category_id: pantry, allergen_ids: "1" });
for (let i = 1; i <= 50; i++) await send(setup, LIBRARY, { ...plain, name: `Scorta ${i}` });
// A recipe with an ingredient in grams and one in pieces, and a copy of it, which is a draft.
const farro = (await ingredientPath(setup, "Farro")).split("/")[2];
await send(setup, RECIPES, { name: "Risotto", servings: "2", description: "In mezz'ora", is_public: "on" });
const risotto = await recipePath(setup, "Risotto");
await send(setup, `${risotto}/items`, { ingredient_id: riso, quantity: "160", qty_unit: "g" });
await send(setup, `${risotto}/items`, { ingredient_id: farro, quantity: "2", qty_unit: "pz" });
await open(setup, risotto);
await setup.locator('main [hx-get$="/duplicate"]').click();
await (await opened(setup)).locator("input[name=new_name]").fill("Bozza");
await setup.locator("#modal-host button.btn-primary").click();
await setup.getByRole("heading", { name: "Bozza" }).waitFor();
const draft = new URL(setup.url()).pathname; // no list shows it
// A body with its goals, a template, and weigh-ins: one of today, the others too old for the shortest chart.
await open(setup, PROFILE);
await send(setup, PROFILE, { weight_kg: "80,5", height_cm: "180", birth_year: "1990", sex: "M", activity_level: "light",
  target_kcal: "2000", target_protein: "150", target_carbs: "200", target_fat: "60" });
await send(setup, SETUP, { step: "3", template_name: "Settimana tipo" });
await open(setup, `/?start=${later}`);
const own = `/templates/${await setup.locator("select[name=template_id] option", { hasText: "Settimana tipo" }).getAttribute("value")}`;
for (const [day_of_week, slot_name] of [["-1", "Colazione"], ["-1", "Pranzo"], ["-1", "Cena"], ["5", "Brunch"]]) {
  await send(setup, `${own}/slots`, { day_of_week, slot_name });
}
await open(setup, own);
await setup.locator('form[action$="/activate"] button').first().click();
await setup.locator("h1 .chip").waitFor();
await open(setup, "/templates/new");
await setup.fill("main input[name=name]", "Vuota");
await setup.press("main input[name=name]", "Enter");
await setup.waitForURL(/\/templates\/\d+$/);
const empty = new URL(setup.url()).pathname;
for (const [i, days] of [100, 90, 80, 70, 60, 50, 40, 0].entries()) {
  const measured_at = new Date(Date.now() - days * 86400000).toISOString().slice(0, 10);
  await send(setup, WEIGHT, { measured_at, weight_kg: `${84 - i / 2}`, note: i % 2 ? "" : "Dopo la palestra" });
}
const state = await first.storageState();
// Another account, that made none of them, with a recipe that all can see.
const second = await visitor("desktop", "chiaro");
const joining = await second.newPage();
await open(joining, "/register");
for (const [name, value] of Object.entries({ ...account, email: "a11y-2@example.com", display_name: "Ugo" })) {
  await joining.fill(`main input[name=${name}]`, value);
}
await Promise.all([joining.waitForURL("**/onboarding"), joining.press("main input[name=password]", "Enter")]);
await open(joining, LIBRARY);
await send(joining, `${LIBRARY}/categories`, { name: "Mia" });
await open(joining, `${RECIPES}/new`);
await send(joining, RECIPES, { name: "Torta", servings: "4", description: "Uova e riso.", is_public: "on" });
await send(joining, `${await recipePath(joining, "Torta")}/items`, { ingredient_id: riso, quantity: "200", qty_unit: "g" });
const other = await second.storageState();
await second.close();
// A third one, with a person beside and ten weeks of meals, the same but for a cheat; and a weight for each Monday.
const third = await visitor("desktop", "chiaro");
const sara = await third.newPage();
await open(sara, "/register");
for (const [name, value] of Object.entries({ ...account, email: "a11y-3@example.com", display_name: "Sara" })) {
  await sara.fill(`main input[name=${name}]`, value);
}
await Promise.all([sara.waitForURL("**/onboarding"), sara.press("main input[name=password]", "Enter")]);
await open(sara, PROFILE);
await send(sara, PROFILE, { weight_kg: "64", height_cm: "168", birth_year: "1990", sex: "F", activity_level: "light",
  target_kcal: "2000" });
await open(sara, "/");
await sara.locator(".shepherd-element").first().waitFor();
await Promise.all([sara.waitForResponse("**/tour/dismiss"), sara.keyboard.press("Escape")]);
await open(sara, HOUSEHOLD);
await sara.locator('[data-sheet="hh-new"]').click();
await sara.fill("#hh-new input[name=name]", "Luca");
await sara.fill("#hh-new input[name=target_kcal]", "2400");
await Promise.all([sara.waitForEvent("load"), sara.locator("#hh-new button.btn-primary").click()]);
await sara.locator('[data-sheet^="hh-p"]', { hasText: "Luca" }).waitFor();
const today = new Date(new Date().toLocaleDateString("sv") + "T00:00:00Z");
const monday = (ago) => new Date(today - (((today.getUTCDay() + 6) % 7) + 7 * ago) * 86400000).toISOString().slice(0, 10);
for (let ago = 9; ago >= 0; ago--) {
  const start = monday(ago);
  await send(sara, WEIGHT, { measured_at: start, weight_kg: `${64 - (9 - ago) / 20}` });
  if (ago < 9) {
    await send(sara, "/week/copy-previous", { start });
    continue;
  }
  for (let day = 0; day < 7; day++) {
    for (const [name, start_time, quantity] of [["Colazione", "08:00", "90"], ["Pranzo", "13:00", "150"], ["Cena", "20:00", "190"]]) {
      await send(sara, `/meals?start=${start}`, { start, day_of_week: day, name, start_time });
      const date = new Date(Date.parse(start) + day * 86400000).toISOString().slice(0, 10);
      await open(sara, `/?start=${start}&day=${date}`);
      const meal = await sara.locator("#day-panel article[data-id]", { hasText: name }).first().getAttribute("data-id");
      await send(sara, `/meals/${meal}/items?start=${start}`, { kind: "ingredient", ref_id: riso, quantity });
      if (day === 2 && name === "Cena") {
        await send(sara, `/meals/${meal}/cheat/items?start=${start}`, { kind: "ingredient", ref_id: riso, quantity: "400" });
      }
    }
  }
}
await open(sara, SHOP);
const household = await third.storageState();
await third.close();
await first.close();

for (const view of Object.keys(VIEWS)) {
  for (const mode of ["chiaro", "scuro"]) {
    for (const [paths, session] of [[SIGNED_OUT, undefined], [SIGNED_IN, state]]) {
      const context = await visitor(view, mode, session);
      const page = await context.newPage();
      for (const path of paths) {
        await open(page, path);
        await scan(page, `${path}, ${view}, ${mode}`);
        if (session && path === "/") {
          for (const row of [undefined, 0, 1, 2]) {
            await open(page, path);
            await addDialog(page, row);
            await scan(page, `${path} with the dialog ${row ?? "of choices"}, ${view}, ${mode}`);
          }
          await workouts(page, view, mode);
          await food(page, view, mode);
          await shopping(page, view, mode);
        }
        if (path === LIBRARY) await library(page, view, mode, other);
        if (path === RECIPES) await recipes(page, view, mode, other, draft);
        if (path === "/tu") await profile(page, view, mode, other);
        if (path === "/settings/app") {
          await templates(page, view, mode, own, empty);
          await plan(page, view, mode, empty, other);
        }
        if (path === "/settings") await family(view, mode, household, other);
        if (path === "/settings/orari") {
          await page.click("[data-mt-add]");
          await page.locator("#mt-dialog[open]").waitFor();
          await scan(page, `${path} with the dialog, ${view}, ${mode}`);
        }
      }
      await context.close();
    }
  }
}
await browser.close();

for (const finding of findings) console.log(finding);
console.log(`a11y: ${scans} scans, ${findings.length} serious or critical findings, ${pale} known pale texts`);
process.exitCode = findings.length ? 1 : 0;
