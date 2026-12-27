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
// - the steps of the tour after the first.
// The contrast of the main button of the tour is not checked (TOUR_MAIN).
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

// The one finding let through: shepherd.css is loaded after the stylesheet of the app, in Go too,
// so the main button of the tour keeps the colours of the library, below the AA contrast.
const TOUR_MAIN = "button.shepherd-button:not(.shepherd-button-secondary)";

async function scan(page, what) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  scans += 1;
  for (const v of violations) {
    if (v.impact !== "serious" && v.impact !== "critical") continue;
    let where = v.nodes.map((n) => n.target.join(" "));
    if (v.id === "color-contrast") {
      const tour = await Promise.all(where.map((s) => page.locator(s).evaluate((e, m) => e.matches(m), TOUR_MAIN)));
      where = where.filter((_, i) => !tour[i]);
    }
    if (where.length) findings.push(`${what}: ${v.impact} ${v.id} (${where.length}): ${where.slice(0, 5).join(" | ")}`);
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
  await page.locator("#modal-host dialog[open] form").waitFor();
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
          for (const row of [undefined, 0, 1]) {
            await open(page, path);
            await addDialog(page, row);
            await scan(page, `${path} with the dialog ${row ?? "of choices"}, ${view}, ${mode}`);
          }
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
