// The built app under a frozen `Object.prototype`, as the desktop app's web view runs it (`"freezePrototype": true` in
// pill/desktop/tauri.conf.json: `Object.freeze(Object.prototype)` before any script). There an ordinary assignment to a
// name the prototype holds (`o["constructor"] = …` on a plain object) throws in a module, and a chunk that does so as it
// is evaluated never loads: code highlighting, diffs and the Terminal were lost to one such line.
//
// The built `dist/` in a real browser, served as a static host serves it (the app's page for a file it has not got), with
// no hub: the sign-in page. Every script chunk the app can import, found from what each names, is imported there.
//
// And there a chunk that throws reloads nothing, while one that is gone still does, each by the engine's own error.
//
//   CHROME=$(sh pill/client/sync/bench/chrome.sh) node --test test/freeze-prototype-chunks.test.mjs
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> BROWSER=webkit node --test test/freeze-prototype-chunks.test.mjs
//
// (With a hub, its screens used: freeze-prototype-live.test.mjs.)

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { launchBrowser } from "./playwright-launch.mjs";

const DIST = resolve(dirname(fileURLToPath(import.meta.url)), "../dist");
const ASSETS = join(DIST, "assets");
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".ttf": "font/ttf", ".png": "image/png" };

/**
 * The chunks the page can import, the entry's own first: those each names as an import (`"./x.js"`, or `assets/x.js` in
 * Vite's preload list), from `index.html` on. The rest of the scripts are workers' (a realm of their own, which nothing
 * freezes) and the frames'.
 */
function chunks() {
  const all = new Set(readdirSync(ASSETS).filter((f) => f.endsWith(".js")));
  const seen = new Set();
  const todo = [...readFileSync(join(DIST, "index.html"), "utf8").matchAll(/assets\/([\w.$-]+\.js)/g)].map((m) => m[1]);
  while (todo.length) {
    const name = todo.pop();
    if (seen.has(name) || !all.has(name)) continue;
    seen.add(name);
    const text = readFileSync(join(ASSETS, name), "utf8");
    // `new URL("x.js", import.meta.url)` and `new Worker("/assets/x.js")` name a worker's: neither form is read here.
    for (const m of text.matchAll(/(?:\bimport\s*\(|\bfrom\s*|\bimport\s*)["'`]\.\/([\w.$-]+\.js)["'`]/g)) todo.push(m[1]);
  }
  return { page: [...seen], rest: [...all].filter((f) => !seen.has(f)) };
}

let server;
let browser;
let origin;
/** Scripts this server answers with instead of a file, by path. */
const own = new Map();

before(async () => {
  assert.ok(existsSync(join(DIST, "index.html")), "a built dist/ (npm run build)");
  server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    if (own.has(path)) return res.writeHead(200, { "content-type": "text/javascript" }).end(own.get(path));
    const at = resolve(join(DIST, path));
    const file = at.startsWith(DIST) && extname(at) && existsSync(at) ? at : join(DIST, "index.html");
    res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", "cache-control": "no-store" }).end(readFileSync(file));
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  origin = `http://127.0.0.1:${server.address().port}`;
  browser = await launchBrowser();
});
after(async () => {
  await browser?.close();
  server?.closeAllConnections();
  await new Promise((r) => (server ? server.close(r) : r()));
});

/** The app at its sign-in page, `Object.prototype` frozen before its first script; `errors` what it threw outside any import. */
async function frozenApp() {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e.stack || e)));
  await page.addInitScript(() => {
    Object.freeze(Object.prototype);
    // Online, whatever this machine's network is (WebKit reads it): offline, the page offers a reload and makes none.
    Object.defineProperty(Navigator.prototype, "onLine", { configurable: true, get: () => true });
    // On `window` in the capture phase, so heard before the app's own.
    window.__preload = [];
    window.addEventListener("vite:preloadError", (e) => window.__preload.push(String(e.payload)), true);
  });
  await page.goto(`${origin}/`);
  await page.waitForFunction(() => !!document.querySelector(".gate"), null, { timeout: 30_000 });
  assert.equal(await page.evaluate(() => Object.isFrozen(Object.prototype)), true);
  return { page, errors };
}

test("every chunk the app can import is evaluated under a frozen Object.prototype", async (t) => {
  const { page: names, rest } = chunks();
  t.diagnostic(`${names.length} chunks the page can import; not the page's: ${rest.join(", ") || "none"}`);
  assert.ok(names.length > 20, `the app's chunks were found (${names.length})`);
  const { page, errors } = await frozenApp();
  const failed = [];
  for (const name of names) {
    const said = await page.evaluate((at) => import(at).then(() => null, (e) => String((e && e.stack) || e)), `/assets/${name}`);
    if (said) failed.push(`${name}: ${said.split("\n").slice(0, 6).join("\n    ")}`);
  }
  assert.deepEqual(failed, [], failed.join("\n"));
  assert.deepEqual(errors, []);
  assert.deepEqual(await page.evaluate(() => window.__preload), []);
  assert.equal(await page.evaluate(() => !!document.querySelector(".u-toast-card[data-update]")), false, "no update is offered");
  await page.close();
});

/** The engine's own error for `path`, sent to the app as Vite's preload helper does: whether the app took it for its own. */
const preloadFails = (page, path) =>
  page.evaluate(async (at) => {
    const payload = await import(at).then(() => null, (e) => e);
    if (!payload) throw new Error(`${at} loaded`);
    const e = new Event("vite:preloadError", { cancelable: true });
    e.payload = payload;
    window.dispatchEvent(e);
    return { said: String(payload), taken: e.defaultPrevented, noted: sessionStorage.getItem("pill.chunk-reload") !== null };
  }, path);

test("a chunk that throws as it is evaluated reloads nothing; one that is gone reloads the page", async (t) => {
  own.set("/assets/throws.js", 'const o = {}; o["constructor"] = 1;');
  own.set("/assets/names.js", "nope;");
  own.set("/assets/a-page.js", "<!doctype html><p>the app</p>");
  const { page } = await frozenApp();
  await page.evaluate(() => (window.__same = true));
  for (const path of ["/assets/throws.js", "/assets/names.js"]) {
    const got = await preloadFails(page, path);
    t.diagnostic(got.said);
    assert.deepEqual({ taken: got.taken, noted: got.noted }, { taken: false, noted: false }, got.said);
  }
  await new Promise((r) => setTimeout(r, 1_500));
  assert.equal(await page.evaluate(() => window.__same), true, "no reload");
  assert.equal(await page.evaluate(() => !!document.querySelector(".u-toast-card[data-update]")), false, "no update is offered");
  await page.close();

  // `gone.js` is answered with the app's page as HTML (a static host's fallback), `a-page.js` with one typed as JavaScript.
  for (const path of ["/assets/gone.js", "/assets/a-page.js"]) {
    const { page } = await frozenApp();
    await page.evaluate(() => (window.__same = true));
    const reloaded = page.waitForEvent("load", { timeout: 15_000 });
    const got = await preloadFails(page, path);
    t.diagnostic(got.said);
    assert.deepEqual({ taken: got.taken, noted: got.noted }, { taken: true, noted: true }, got.said);
    await reloaded;
    assert.equal(await page.evaluate(() => window.__same), undefined, `${path}: the page loaded again`);
    await page.close();
  }
});
