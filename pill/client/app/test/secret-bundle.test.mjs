// The secret intake form's own bundle (VC-3, Spec Addendum: `secrets.pill.link`): built by `vite.secrets.config.ts`,
// it is one page and its assets, under a strict policy of its own, holding the form and the end-to-end client alone:
// no app code, no storage, no worker, no service worker. Built here, then read.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DIST = join(APP, "dist-secrets");
const DEPLOY = resolve(APP, "../../scripts/deploy-app-pages.py");

test("the secret form builds into a bundle of its own, holding nothing of the app", () => {
  execFileSync(process.execPath, [join(APP, "node_modules/vite/bin/vite.js"), "build", "-c", "vite.secrets.config.ts", "--logLevel", "error"], { cwd: APP, stdio: "inherit" });
  assert.ok(existsSync(join(DIST, "index.html")), "index.html, which Pages serves for /<hub_id>");
  assert.ok(!existsSync(join(DIST, "404.html")));
  const html = readFileSync(join(DIST, "index.html"), "utf8");
  assert.ok(!/<script(?![^>]*\bsrc=)[^>]*>/.test(html), "no inline script");
  assert.match(html, /<meta name="referrer" content="no-referrer"/);
  const assets = readdirSync(join(DIST, "assets"));
  const js = assets.filter((f) => f.endsWith(".js")).map((f) => readFileSync(join(DIST, "assets", f), "utf8")).join("\n");
  const bytes = assets.filter((f) => f.endsWith(".js")).reduce((n, f) => n + statSync(join(DIST, "assets", f)).size, 0);
  assert.ok(bytes < 200_000, `the form's script is small: ${bytes} bytes`);
  for (const bad of ["localStorage", "sessionStorage", "indexedDB", "serviceWorker", "new Worker(", "IdbDisk"]) assert.ok(!js.includes(bad), `the bundle names ${bad}`);
  // Nothing of the app: its shell, its sync engine, its settings.
  for (const app of ["Pill-E", "pill.hub", "Search settings", "class Engine", "MultiLine"]) assert.ok(!js.includes(app), `the bundle holds ${app}`);
  // What it is for: the end-to-end client and the form.
  for (const own of ["secret_intake", "cc-number", "otpauth"]) assert.ok(js.includes(own), `the bundle holds ${own}`);
  // Every icon it draws, and no other of the app's.
  const named = readdirSync(join(APP, "src/secret-form")).filter((f) => /\.tsx?$/.test(f)).flatMap((f) => [...readFileSync(join(APP, "src/secret-form", f), "utf8").matchAll(/["'`]([ih]-[a-z][a-z0-9-]*)["'`]/g)].map((m) => m[1]));
  const drawn = [...js.matchAll(/<symbol id=\\?"([^"\\]+)/g)].map((m) => m[1]);
  assert.ok(drawn.length > 5 && new Set(drawn).size === drawn.length, `${drawn.length} icons, each once`);
  assert.deepEqual(drawn.toSorted(), [...new Set(named)].toSorted(), "the icons the form names are the ones it brings");
  // Its own strict policy beside it.
  const headers = readFileSync(join(DIST, "_headers"), "utf8");
  for (const rule of ["default-src 'none'", "script-src 'self'", "worker-src 'none'", "form-action 'none'", "frame-ancestors 'none'", "Referrer-Policy: no-referrer", "Cache-Control: no-store"]) assert.ok(headers.includes(rule), rule);
  // What a stable release publishes to secrets.pill.link (.github/workflows/deploy-app-pages.yml): the deploy's own check
  // takes this build, and it says what it was built from, which is read and never published.
  const deploy = (...args) => spawnSync("python3", ["-I", DEPLOY, "--project", "pill-secrets", "--dist", DIST, ...args], { encoding: "utf8" });
  const checked = deploy("--check");
  assert.equal(checked.status, 0, checked.stderr);
  // As a release's build is checked: against its own public/ folder.
  const released = deploy("--check", "--source", join(APP, "secrets/public"));
  assert.equal(released.status, 0, released.stderr);
  assert.deepEqual(Object.keys(JSON.parse(readFileSync(join(DIST, "pill-build.json"), "utf8"))).sort(), ["app_version", "commit", "dirty"]);
  const manifest = JSON.parse(deploy("--dry-run").stdout);
  assert.ok(manifest["/index.html"] && !manifest["/pill-build.json"] && !manifest["/_headers"]);
});

test("the form's modules take the sync package's modules one by one, never the whole of it or the app's", () => {
  const dir = join(APP, "src/secret-form");
  for (const f of readdirSync(dir).filter((f) => /\.tsx?$/.test(f))) {
    const text = readFileSync(join(dir, f), "utf8");
    assert.ok(!/from "@pill\/sync"/.test(text), `${f} imports the whole sync package`);
    for (const m of text.matchAll(/from "(\.\.\/[^"]+)"/g)) assert.ok(["../home/relayLink", "../asks/currency", "../design/sprite.svg?raw", "../design/unified.css", "../design/vault.css", "../design/vault-password.css", "../design/card-share.css", "../design/no-focus-outline.css", "../design/pill-dev-lockup-on-dark.svg?raw", "../design/pill-dev-lockup-on-light.svg?raw"].includes(m[1]), `${f} imports ${m[1]} from the app`);
  }
  // The amount's decimals are the hub's own table, taken from the app's one copy: it brings nothing else with it.
  assert.ok(!/^\s*(import|export .* from)\b|\bimport\(/m.test(readFileSync(join(APP, "src/asks/currency.ts"), "utf8")), "asks/currency.ts imports nothing");
});
