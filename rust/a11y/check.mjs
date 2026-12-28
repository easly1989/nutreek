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
// - the ways to fill an empty week: the account has a meal by the time the week is scanned;
// - the rows of the people in the food of a household, and who eats how much with them: the app has no
//   page to add a person yet, so the dialog is scanned with the owner alone;
// - the results of OpenFoodFacts in the picker: nothing fills the local copy yet;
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
  "/tu",
  "/settings",
  "/settings/aspetto",
  "/settings/orari",
  "/settings/elenchi",
  "/settings/app",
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

async function scan(page, what) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  scans += 1;
  for (const v of violations) {
    if (v.impact !== "serious" && v.impact !== "critical") continue;
    const where = v.nodes.map((n) => n.target.join(" ")).slice(0, 5);
    findings.push(`${what}: ${v.impact} ${v.id} (${v.nodes.length}): ${where.join(" | ")}`);
  }
}

// A redirect or an error would be scanned in place of the page, and pass.
async function open(page, path) {
  const answer = await page.goto(base + path);
  const at = new URL(page.url()).pathname;
  if (answer.status() !== 200 || at !== path) {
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
// The recipe made above is empty, and no page of the app fills one yet: variations give its row in the
// meal the ingredients, and the dialog of the variations its fields.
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
const state = await first.storageState();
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
        }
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
console.log(`a11y: ${scans} scans, ${findings.length} serious or critical findings`);
process.exitCode = findings.length ? 1 : 0;
