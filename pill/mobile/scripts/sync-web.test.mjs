// The checks `sync-web.mjs` makes before and after `cap sync`: a whole, self-contained web build, and a generated
// config that loads only what the app bundles.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { configProblems, foreignCode, framePolicyProblem, ownPolicies, webBuildProblems } from "./sync-web.mjs";

/** The web client's page as it is written, and the policy it gives itself. */
const SOURCE = readFileSync(resolve(import.meta.dirname, "../../client/app/index.html"), "utf8");
const POLICY = ownPolicies(SOURCE)[0];
const held = (content) => `<meta http-equiv="Content-Security-Policy" content="${content}" />`;
const page = (head, policy = held(POLICY)) => `<!doctype html><html><head>${policy}${head}<script type="module" crossorigin src="/assets/index-abc.js"></script></head><body></body></html>`;

function dist(html, assets = ["index-abc.js"]) {
  const dir = mkdtempSync(join(tmpdir(), "pill-mobile-dist-"));
  if (html !== null) writeFileSync(join(dir, "index.html"), html);
  mkdirSync(join(dir, "assets"));
  for (const a of assets) writeFileSync(join(dir, "assets", a), "");
  return dir;
}

test("a whole, self-contained web build may be bundled", () => {
  assert.deepEqual(webBuildProblems(dist(page('<link rel="icon" href="/favicon.ico" />'))), []);
});

test("a missing or remote-loading web build is refused", () => {
  assert.match(webBuildProblems(join(tmpdir(), "no-such-pill-dist"))[0], /npm run build/);
  assert.match(webBuildProblems(dist(null))[0], /no index.html/);
  assert.match(webBuildProblems(dist(page('<script src="https://cdn.example.com/x.js"></script>')))[0], /another origin/);
  assert.match(webBuildProblems(dist(page('<link rel="stylesheet" href="//cdn.example.com/x.css">')))[0], /another origin/);
  assert.ok(webBuildProblems(dist("<html></html>")).some((p) => /no bundled module script/.test(p)));
  assert.ok(webBuildProblems(dist(page(""), [])).some((p) => /assets is empty/.test(p)));
});

// pill/scripts/tests/pack-web-ui.sh asks this and pack-web-ui.py about the same pages, more of them than here.
test("a page that may run code that is not the app's own is refused, however it is written", () => {
  for (const html of [
    '<script src=" https://x.example/a.js"></script>',
    '<script src="\t//x.example/a.js"></script>',
    '<link rel="stylesheet" href=" https://x.example/a.css">',
    '<script src="&#x68;ttps://x.example/a.js"></script>',
    '<script data-x="a>b" src="https://x.example/a.js"></script>',
    '<script src="\\\\x.example/a.js"></script>',
    '<base href="https://x.example/">',
    '<script type="module">import("https://x.example/a.js")</script>',
  ]) {
    assert.notEqual(foreignCode(html), null, html);
    assert.match(webBuildProblems(dist(page(html)))[0], /^index\.html .*the app bundles everything$/s, html);
  }
  assert.equal(foreignCode(page('<link rel="icon" href="/favicon.svg" /><a href="https://pill.dev">')), null);
  assert.deepEqual(webBuildProblems(dist(Buffer.from("\ufeff<script src='https://x.example/a.js'></script>", "utf16le"))), ["index.html is not UTF-8"]);
});

test("a page that has lost its own frame-src policy, or has another, or has it too low, is refused", () => {
  assert.match(POLICY, /^frame-src 'self' blob: https:\/\/docs\.google\.com\/document\/ /);
  assert.deepEqual(ownPolicies(SOURCE), [POLICY]);
  assert.equal(framePolicyProblem(SOURCE, SOURCE), null);
  const refused = (html, why) => assert.deepEqual(webBuildProblems(dist(html)).filter((p) => /policy|frame-src/.test(p)).map((p) => why.test(p)), [true], html);
  refused(page("", ""), /has lost its frame-src policy/);
  for (const other of [`${POLICY} https:`, "frame-src *", "default-src 'self'", POLICY.replace(" https://*.run.cloud", ""), ""]) refused(page("", held(other)), /^index\.html says ".*" where client\/app\/index\.html says "frame-src /);
  // There, but after something that loads, or where a browser takes none.
  for (const first of ['<link rel="icon" href="/favicon.ico" />', "<style>a{}</style>", "<script src=/boot-guard.js></script>", "<title>Pill</title>", "words", "</head>", "<body>"]) refused(page("", `${first}${held(POLICY)}`), /below something else/);
  for (const none of [`<!-- ${held(POLICY)} -->`, `<!--> ${held(POLICY)} -->`, `<!-- a --!> <script> // --> ${held(POLICY)}`, held(POLICY).replace("http-equiv", "name")]) assert.notEqual(framePolicyProblem(page("", none), SOURCE), null, none);
  // Written as a build may write it: no slash, other quotes or case, more before it that only says something of the page.
  for (const fine of [held(POLICY).replace(" />", ">"), held(POLICY).replace("http-equiv", "HTTP-EQUIV").replace("<meta", "<META"), `<meta charset="utf-8"><!-- a <link> in words -->\n${held(POLICY)}`, `${held("object-src 'none'")}${held(POLICY)}`]) assert.deepEqual(webBuildProblems(dist(page("", fine))), [], fine);
  // Nothing to compare it with is no pass.
  assert.match(framePolicyProblem(page(""), "<!doctype html><html><head></head></html>"), /cannot be checked/);
});

const GOOD = {
  appId: "dev.pill.app",
  appName: "Pill",
  webDir: "public",
  server: { hostname: "localhost" },
  loggingBehavior: "none",
  displayFeatures: { polyfill: false },
  ios: { webContentsDebuggingEnabled: false },
  android: { webContentsDebuggingEnabled: false, allowMixedContent: false },
};
const bad = (over) => configProblems(JSON.stringify({ ...GOOD, ...over }));

test("the generated config is bundled-only, quiet and closed to debuggers", () => {
  assert.deepEqual(configProblems(JSON.stringify(GOOD)), []);
  assert.match(bad({ server: { url: "https://hub.example.com" } })[0], /server.url/);
  assert.match(bad({ appId: "com.example" })[0], /appId/);
  assert.match(bad({ plugins: { LiveUpdates: {} } })[0], /in-app update/);
  assert.match(configProblems("{")[0], /not JSON/);
  assert.match(bad({ loggingBehavior: "debug" })[0], /loggingBehavior/);
  assert.match(bad({ loggingBehavior: undefined })[0], /loggingBehavior/);
  assert.match(bad({ ios: { webContentsDebuggingEnabled: true } })[0], /ios.webContentsDebuggingEnabled/);
  assert.match(bad({ android: {} })[0], /android.webContentsDebuggingEnabled/);
  for (const displayFeatures of [undefined, {}, { polyfill: true }, { polyfill: "false" }]) {
    assert.deepEqual(bad({ displayFeatures }), ["displayFeatures.polyfill is not false"]);
  }
});

test("the app's own config says no remote server, no OTA, and keeps plugin calls out of the logs", () => {
  const text = readFileSync(resolve(import.meta.dirname, "../capacitor.config.ts"), "utf8");
  assert.match(text, /appId: "dev\.pill\.app"/);
  assert.match(text, /webDir: "\.\.\/client\/app\/dist"/);
  assert.match(text, /loggingBehavior: "none"/);
  assert.doesNotMatch(text, /\burl\s*:/);
  const pkg = JSON.parse(readFileSync(resolve(import.meta.dirname, "../package.json"), "utf8"));
  const deps = Object.keys({ ...pkg.dependencies, ...pkg.devDependencies });
  assert.deepEqual(deps.filter((d) => /live-?update|capgo|appflow|code-?push|ota/i.test(d)), []);
  for (const v of Object.values({ ...pkg.dependencies, ...pkg.devDependencies })) assert.match(v, /^\d+\.\d+\.\d+$/, "exact versions only");
});
