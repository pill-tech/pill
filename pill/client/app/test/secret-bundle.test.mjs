// The secret intake form's own bundle (VC-3, Spec Addendum: `secrets.pill.link`): built by `vite.secrets.config.ts`,
// it is one page and its assets, under a strict policy of its own, holding the form and the end-to-end client alone:
// no app code, no storage, no worker, no service worker. Built here, then read.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./appearance-lib.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DIST = join(APP, "dist-secrets");
const DEPLOY = resolve(APP, "../../scripts/deploy-app-pages.py");

/** The custom properties `css` reads with no fallback and neither it nor `js` ever says. */
function unsaid(css, js) {
  const said = new Set([...css.matchAll(/(?<![\w-])(--[\w-]+)\s*:/g), ...js.matchAll(/(--[a-z][\w-]*)["'`]?\s*[:,]/g)].map((m) => m[1]));
  return [...new Set([...css.matchAll(/var\(\s*(--[\w-]+)\s*\)/g)].map((m) => m[1]))].filter((name) => !said.has(name)).sort();
}

/** Builds the form as it ships, or into `out` with the app's languages offered. */
function build(out) {
  const env = { ...process.env };
  delete env.VITE_PILL_SECRETS_I18N;
  if (out) env.VITE_PILL_SECRETS_I18N = "1";
  execFileSync(process.execPath, [join(APP, "node_modules/vite/bin/vite.js"), "build", "-c", "vite.secrets.config.ts", "--logLevel", "error", ...(out ? ["--outDir", out, "--emptyOutDir"] : [])], { cwd: APP, stdio: "inherit", env });
}
/**
 * The most the page's script may weigh, in bytes: its own, and with one language's words. Measured 2026-12-30, by source
 * map: 195 KB in English alone; 199 KB offering the languages, and 9 KB for one's words. Of the 199: the form and its
 * English 59, the end-to-end client 50 (tunnel and relay 26, frames and intake 15, inflate 9), Solid 46, the tooltip and
 * its placing 27, the vault's checks 7, the lockups 7, the rest 3. The room left (about a tenth) is less than the app or the
 * whole of `@pill/sync` would take: past it, look for what came in before raising these.
 * Both are the deploy's (`SECRETS_SCRIPT_MOST`, `SECRETS_I18N_SCRIPT_MOST`), read from it: a form this lets by is one it
 * publishes.
 */
const deployMost = (name) => {
  const most = Number(new RegExp(`^${name} = ([\\d_]+)$`, "m").exec(readFileSync(DEPLOY, "utf8"))?.[1].replaceAll("_", ""));
  assert.ok(most > 0, `deploy-app-pages.py says ${name}`);
  return most;
};
const OWN_MOST = deployMost("SECRETS_SCRIPT_MOST");
const WITH_WORDS_MOST = deployMost("SECRETS_I18N_SCRIPT_MOST");
/** The deploy's own script, asked about the build in `dist`. */
const deploy = (dist, ...args) => spawnSync("python3", ["-I", DEPLOY, "--project", "pill-secrets", "--dist", dist, ...args], { encoding: "utf8" });
/** The deploy takes the build in `dist`: as this checkout's own, and as a release's is checked, against its own public/ folder. */
const deployTakes = (dist) => {
  for (const source of [[], ["--source", join(APP, "secrets/public")]]) {
    const checked = deploy(dist, "--check", ...source);
    assert.equal(checked.status, 0, checked.stderr);
  }
};
const CHINESE = Object.fromEntries(await Promise.all(["zh-CN", "zh-TW"].map(async (l) => [l, (await load(`i18n/catalogs/${l}/secretForm.ts`)).secretForm])));
const scripts = (dist) => readdirSync(join(dist, "assets")).filter((f) => f.endsWith(".js")).map((f) => ({ name: f, text: readFileSync(join(dist, "assets", f), "utf8") }));
/** The Chinese characters a script holds. */
const han = (text) => [...new Set(text.match(/\p{Script=Han}/gu) ?? [])].sort().join("");
/** Those the page's own code looks for and never shows: the date marks `i18n/spacing.ts` finds beside a value. */
const LOOKED_FOR = "年月日号號";
/** The one pattern `kit/tipWords.ts` finds "Back to" by before a place's name, and what is left of a script without it: 返回
 * anywhere else is a word the page shows. */
const TO_A_PLACE = "^(?:Back to |返回)";
const besidesIt = (js) => {
  assert.equal(js.split(TO_A_PLACE).length, 2, "the pattern is there, once");
  return js.replace(TO_A_PLACE, "");
};

test("the secret form builds into a bundle of its own, holding nothing of the app", () => {
  build();
  assert.ok(existsSync(join(DIST, "index.html")), "index.html, which Pages serves for /<hub_id>");
  assert.ok(!existsSync(join(DIST, "404.html")));
  const html = readFileSync(join(DIST, "index.html"), "utf8");
  assert.ok(!/<script(?![^>]*\bsrc=)[^>]*>/.test(html), "no inline script");
  assert.match(html, /<meta name="referrer" content="no-referrer"/);
  const assets = readdirSync(join(DIST, "assets"));
  const js = assets.filter((f) => f.endsWith(".js")).map((f) => readFileSync(join(DIST, "assets", f), "utf8")).join("\n");
  const bytes = assets.filter((f) => f.endsWith(".js")).reduce((n, f) => n + statSync(join(DIST, "assets", f)).size, 0);
  assert.ok(bytes < OWN_MOST, `the form's script is small: ${bytes} bytes`);
  for (const bad of ["localStorage", "sessionStorage", "indexedDB", "serviceWorker", "new Worker(", "IdbDisk"]) assert.ok(!js.includes(bad), `the bundle names ${bad}`);
  // Nothing of the app: its shell, its sync engine, its settings.
  for (const app of ["Pill-E", "pill.hub", "Search settings", "class Engine", "MultiLine"]) assert.ok(!js.includes(app), `the bundle holds ${app}`);
  // English alone, whatever the device speaks, until a build offers more: not a word of another language in it.
  assert.deepEqual(scripts(DIST).map((f) => f.name).filter((f) => f.startsWith("secretForm")), []);
  assert.equal([...han(besidesIt(js))].filter((c) => !LOOKED_FOR.includes(c)).join(""), "", "no Chinese");
  assert.ok(js.includes("Not kept by this page"), "its own words, in English");
  assert.match(html, /<html lang="en">/);
  // What it is for: the end-to-end client and the form.
  for (const own of ["secret_intake", "cc-number", "otpauth"]) assert.ok(js.includes(own), `the bundle holds ${own}`);
  // Every icon it draws, and no other of the app's.
  const named = readdirSync(join(APP, "src/secret-form")).filter((f) => /\.tsx?$/.test(f)).flatMap((f) => [...readFileSync(join(APP, "src/secret-form", f), "utf8").matchAll(/["'`]([ih]-[a-z][a-z0-9-]*)["'`]/g)].map((m) => m[1]));
  const drawn = [...js.matchAll(/<symbol id=\\?"([^"\\]+)/g)].map((m) => m[1]);
  assert.ok(drawn.length > 5 && new Set(drawn).size === drawn.length, `${drawn.length} icons, each once`);
  assert.deepEqual(drawn.toSorted(), [...new Set(named)].toSorted(), "the icons the form names are the ones it brings");
  // Its type and its colors are whole: every custom property its sheets read with nothing to fall back to is said in them
  // or by its script. One that is not makes the whole declaration void, and the page falls to the browser's own face.
  const css = assets.filter((f) => f.endsWith(".css")).map((f) => readFileSync(join(DIST, "assets", f), "utf8")).join("\n");
  // (`--u-toast-cap` is the app's toasts' own, set on each by kit/Toast.tsx: the form has none.)
  assert.ok(!js.includes("u-toast"), "the form draws no toast");
  assert.deepEqual(unsaid(css, js), ["--u-toast-cap"]);
  assert.deepEqual(unsaid(":root{--a:var(--b),x;--c:var(--d,1px)}p{color:var(--a)}", ""), ["--b"], "the check sees one");
  // Its own strict policy beside it.
  const headers = readFileSync(join(DIST, "_headers"), "utf8");
  for (const rule of ["default-src 'none'", "script-src 'self'", "worker-src 'none'", "form-action 'none'", "frame-ancestors 'none'", "Referrer-Policy: no-referrer", "Cache-Control: no-store"]) assert.ok(headers.includes(rule), rule);
  // Pages' default `Access-Control-Allow-Origin: *` taken off every path.
  assert.match(headers, /^\/\*\n(?:  .*\n)*?  ! Access-Control-Allow-Origin\n/m);
  // What a stable release publishes to secrets.pill.link (.github/workflows/deploy-app-pages.yml): the deploy's own check
  // takes this build, and it says what it was built from, which is read and never published.
  deployTakes(DIST);
  assert.deepEqual(Object.keys(JSON.parse(readFileSync(join(DIST, "pill-build.json"), "utf8"))).sort(), ["app_version", "commit", "dirty"]);
  const manifest = JSON.parse(deploy(DIST, "--dry-run").stdout);
  assert.ok(manifest["/index.html"] && !manifest["/pill-build.json"] && !manifest["/_headers"]);
});

test("built to offer the app's languages: each Chinese is a chunk of its own, asked for where it is spoken, and still no storage", () => {
  const out = mkdtempSync(join(tmpdir(), "pill-secrets-i18n-"));
  try {
    build(out);
    const js = scripts(out);
    const holds = (locale) => js.filter((f) => f.text.includes(CHINESE[locale]["foot.notKept"]) && f.text.includes(CHINESE[locale]["setup.what"])).map((f) => f.name);
    const [cn, tw] = [holds("zh-CN"), holds("zh-TW")];
    assert.deepEqual([cn.length, tw.length], [1, 1], js.map((f) => f.name).join());
    assert.notEqual(cn[0], tw[0], "one language's words come without the other's");
    const html = readFileSync(join(out, "index.html"), "utf8");
    for (const f of [...cn, ...tw]) assert.ok(!html.includes(f), `${f} is not on the page's own path`);
    const own = js.filter((f) => !cn.includes(f.name) && !tw.includes(f.name));
    assert.equal([...han(besidesIt(own.map((f) => f.text).join("")))].filter((c) => !LOOKED_FOR.includes(c)).join(""), "", "none in the page's own script");
    for (const f of js) for (const bad of ["localStorage", "sessionStorage", "indexedDB", "serviceWorker", "new Worker("]) assert.ok(!f.text.includes(bad), `${f.name} names ${bad}`);
    // What a page fetches is its own script and one language's words.
    const size = (files) => files.reduce((n, f) => n + Buffer.byteLength(f.text), 0);
    assert.ok(size(own) < OWN_MOST, `the page's own script is small: ${size(own)} bytes`);
    for (const l of [cn, tw]) assert.ok(size(own) + size(js.filter((f) => l.includes(f.name))) < WITH_WORDS_MOST, `still small in ${l}: ${size(own)} bytes, and ${size(js) - size(own)} for the languages`);
    // And the deploy's own check weighs it so: every language's words together are no page's.
    deployTakes(out);
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
});

test("the form's modules take the sync package's modules one by one, never the whole of it or the app's", () => {
  const dir = join(APP, "src/secret-form");
  for (const f of readdirSync(dir).filter((f) => /\.tsx?$/.test(f))) {
    const text = readFileSync(join(dir, f), "utf8");
    assert.ok(!/from "@pill\/sync"/.test(text), `${f} imports the whole sync package`);
    for (const m of text.matchAll(/from "(\.\.\/[^"]+)"/g)) assert.ok(["../home/relayLink", "../asks/currency", "../kit/ime", "../kit/tooltip", "../i18n/standalone", "../i18n/detect", "../i18n/types", "../i18n/catalogs/en/secretForm", "../i18n/catalogs/en/vault", "../design/sprite.svg?raw", "../design/unified.css", "../design/vault.css", "../design/vault-password.css", "../design/card-share.css", "../design/no-focus-outline.css", "../design/pill-dev-lockup-on-dark.svg?raw", "../design/pill-dev-lockup-on-light.svg?raw"].includes(m[1]), `${f} imports ${m[1]} from the app`);
  }
  // Another language's words are asked for where the page speaks it, and by nothing else.
  for (const f of readdirSync(dir).filter((f) => /\.tsx?$/.test(f))) {
    const asked = [...readFileSync(join(dir, f), "utf8").matchAll(/\bimport\("([^"]+)"\)/g)].map((m) => m[1]);
    assert.deepEqual(asked, f === "standalone.tsx" ? ["../i18n/catalogs/zh-CN/secretForm", "../i18n/catalogs/zh-CN/vault", "../i18n/catalogs/zh-TW/secretForm", "../i18n/catalogs/zh-TW/vault"] : [], f);
  }
  // The amount's decimals are the hub's own table, taken from the app's one copy: it brings nothing else with it.
  // Any way a module takes another: an import, static or not; a re-export, on one line or several; a require.
  const takes = /\bimport\b|\bexport\b[^;]*?\bfrom\s*["'`]|\brequire\s*\(/;
  for (const way of ['import "./x";', 'import { a } from "./x";', 'const x = await import("./x");', 'export * from "./x";', 'export { a } from "./x";', 'export {\n  a,\n  b,\n} from "./x";', 'export type {\n  A,\n}\nfrom\n"./x"', 'const x = require("./x");', "const x = require ('./x');"]) assert.match(way, takes);
  assert.doesNotMatch('export const from = "x";\nexport function f(a: string): string {\n  return a;\n}\n', takes);
  // The input method's keys are told as the app tells them, by one function that needs nothing.
  for (const f of ["asks/currency.ts", "kit/ime.ts"]) assert.doesNotMatch(readFileSync(join(APP, "src", f), "utf8"), takes, `${f} imports nothing`);
  // The tooltip, and all it is made of: ui-sdk's placing and layers, and nothing of the app's.
  for (const f of ["tooltip", "tipTiming", "tipTitles", "tipWords"]) for (const m of readFileSync(join(APP, `src/kit/${f}.ts`), "utf8").matchAll(/\bfrom "([^"]+)"/g)) assert.ok(m[1] === "@ui-sdk/core" || /^\.\/tip\w+$/.test(m[1]), `kit/${f}.ts imports ${m[1]}`);
});
