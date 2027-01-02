// The built app under a frozen `Object.prototype`, as the desktop app's web view runs it (`"freezePrototype": true` in
// pill/desktop/tauri.conf.json: `Object.freeze(Object.prototype)` before any script). There an ordinary assignment to a
// name the prototype holds (`o["constructor"] = …` on a plain object) throws in a module, and a chunk that does so as it
// is evaluated never loads: code highlighting, diffs and the Terminal were lost to one such line.
//
// The built `dist/` in a real browser, served as a static host serves it (the app's page for a file it has not got), with
// no hub: the sign-in page. Every script chunk the app can import, found from what each names, is imported there.
//
// And there a chunk that throws reloads nothing and is said in the console, while one that is gone still reloads, each by
// the engine's own error.
//
// And Mermaid draws every kind of diagram in the app's sandboxed frame with that frame's prototype frozen too, as
// Windows' WebView2 has it (it runs the freeze in every frame, not the page's alone).
//
//   CHROME=$(sh pill/client/sync/bench/chrome.sh) node --test test/freeze-prototype-chunks.test.mjs
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> BROWSER=webkit node --test test/freeze-prototype-chunks.test.mjs
//
// (With a hub, its screens used: freeze-prototype-live.test.mjs.)

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { launchBrowser } from "./playwright-launch.mjs";
import { load } from "./ts.mjs";

const DIST = resolve(dirname(fileURLToPath(import.meta.url)), "../dist");
const ASSETS = join(DIST, "assets");
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".ttf": "font/ttf", ".png": "image/png" };

/**
 * The chunks the page can import, the entry's own first: those `index.html` names (`assets/x.js`), then those each names
 * in an import, static or dynamic (`from "./x.js"`, `import("./x.js")`; Vite's preload list is not read). The rest of the
 * scripts are workers' (a realm of their own, which nothing freezes) and the frames'.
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
    let path;
    try {
      path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    } catch {
      return res.writeHead(400).end(); // a malformed escape (`/%zz`)
    }
    if (own.has(path)) return res.writeHead(200, { "content-type": "text/javascript" }).end(own.get(path));
    const at = resolve(join(DIST, path));
    const file = at.startsWith(DIST + sep) && extname(at) && existsSync(at) ? at : join(DIST, "index.html");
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
  const logged = [];
  page.on("console", (m) => m.type() === "error" && logged.push(m.text()));
  await page.evaluate(() => (window.__same = true));
  for (const path of ["/assets/throws.js", "/assets/names.js"]) {
    logged.length = 0;
    const got = await preloadFails(page, path);
    t.diagnostic(got.said);
    assert.equal(logged.length, 1, `said once in the console: ${logged.join(" | ")}`);
    assert.ok(logged[0].includes(got.said.replace(/^\w+: /, "")), logged[0]);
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
    // The import fails as it is; the page loads again once its own address has answered.
    assert.equal(got.taken, false, got.said);
    await reloaded;
    assert.equal(await page.evaluate(() => window.__same), undefined, `${path}: the page loaded again`);
    assert.equal(await page.evaluate(() => sessionStorage.getItem("pill.chunk-reload") !== null), true, `${path}: noted, so it is not reloaded for again within the minute`);
    await page.close();
  }
});

/** A diagram of every kind Mermaid draws, and some whose own words are names the prototype holds. */
const DIAGRAMS = {
  flowchart: "flowchart TD\n  A[Start] --> B{Ready?}\n  B -- yes --> C((Ship))\n  B -. no .-> D[Wait]\n  classDef hot fill:#f96\n  class C hot",
  elk: "---\nconfig:\n  layout: elk\n---\nflowchart TD\n  A --> B\n  B --> C",
  sequence: "sequenceDiagram\n  Alice->>+Bob: Hello<br>there\n  Bob-->>-Alice: Hi\n  Note right of Bob: Thinks",
  state: "stateDiagram-v2\n  [*] --> Still\n  Still --> Moving : push\n  Moving --> [*]",
  class: "classDiagram\n  class Animal {\n    <<interface>>\n    +String name\n    +toString() String\n  }\n  Animal <|-- Duck",
  er: "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  ORDER ||--|{ LINE-ITEM : contains",
  gantt: "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  todayMarker off\n  section A\n  One :a1, 2026-01-01, 30d\n  Two :after a1, 20d",
  pie: 'pie title Pets\n  "Dogs" : 386\n  "Cats" : 85',
  journey: "journey\n  title Day\n  section Work\n    Make tea: 5: Me\n    Work: 1: Me, Cat",
  gitGraph: 'gitGraph\n  commit id: "a"\n  branch next\n  commit id: "b"\n  checkout main\n  merge next id: "c"',
  mindmap: "mindmap\n  root((Pill))\n    One\n      Two\n    Three",
  timeline: "timeline\n  title Years\n  2025 : One\n  2026 : Two : Three",
  quadrant: "quadrantChart\n  title Reach\n  x-axis Low --> High\n  y-axis Few --> Many\n  A: [0.3, 0.6]",
  xychart: "xychart-beta\n  x-axis [a, b, c]\n  y-axis 0 --> 10\n  bar [1, 5, 9]\n  line [2, 4, 8]",
  sankey: "sankey-beta\n\nA,B,10\nA,C,5\nB,D,4",
  block: "block-beta\n  columns 2\n  a b\n  c d",
  packet: 'packet-beta\n  0-15: "Source"\n  16-31: "Destination"',
  kanban: "kanban\n  Todo\n    [Write it]\n  Done\n    [Read it]",
  architecture: "architecture-beta\n  group api(cloud)[API]\n  service db(database)[DB] in api\n  service web(server)[Web] in api\n  db:L -- R:web",
  requirement: "requirementDiagram\n  requirement r {\n    id: 1\n    text: it draws\n    risk: high\n    verifymethod: test\n  }\n  element e {\n    type: page\n  }\n  e - satisfies -> r",
  c4: 'C4Context\n  title Pill\n  Person(a, "Member")\n  System(b, "Hub")\n  Rel(a, b, "Uses")',
  radar: 'radar-beta\n  axis a["A"], b["B"], c["C"]\n  curve x["X"]{1, 2, 3}',
  treemap: 'treemap-beta\n  "One"\n    "a": 3\n    "b": 5',
  venn: 'venn-beta\n  set A["Fast"]\n  set B["Small"]\n  union A,B["Both"]',
  ishikawa: "ishikawa-beta\n  Late\n    People\n      Away\n    Tools",
  treeView: 'treeView-beta\n  "src"\n    "wiki"\n    "md"',
  usecase: "usecase-beta\n  actor Member\n  Member --> Read",
  json: 'json\n{"a": 1, "b": [true, null]}',
  yaml: "yaml\na: 1\nb:\n  - x",
  cynefin: 'cynefin-beta\n  title Work\n  clear\n    "Known"\n  complex\n    "Probe"',
  wardley: "wardley-beta\ntitle Tea\ncomponent Cup [0.8, 0.6]\ncomponent Tea [0.5, 0.4]\nCup -> Tea",
  railroad: 'railroad-beta\n  a = sequence(terminal("x"), nonterminal("b")) ;',
  eventmodeling: "eventmodeling\n  tf 01 ui Cart\n  tf 02 cmd AddItem\n  tf 03 evt ItemAdded",
  swimlane: "swimlane LR\n  subgraph A\n    x --> y\n  end",
  agentflow: "agentflow\n  A --> B",
  zenuml: "zenuml\n  A.go() {\n    B.stop()\n  }",
  heldFlowchart: "flowchart TD\n  constructor --> toString\n  valueOf --> constructor",
  heldSequence: "sequenceDiagram\n  constructor->>toString: valueOf",
  heldClass: "classDiagram\n  class constructor\n  constructor <|-- toString",
  heldState: "stateDiagram-v2\n  constructor --> toString",
  heldEr: "erDiagram\n  constructor ||--o{ valueOf : toString",
  heldMindmap: "mindmap\n  root((constructor))\n    toString\n    valueOf",
};

/** Mermaid as the built app hands it to its frame: the text its own chunk holds. */
async function builtMermaid() {
  const name = readdirSync(ASSETS).find((f) => /^mermaidScript-.+\.js$/.test(f));
  assert.ok(name, "Mermaid's chunk in dist/");
  return (await import(pathToFileURL(join(ASSETS, name)))).default;
}

/**
 * Each diagram drawn by `script` as the app draws it: its page (`diagramFrame.ts`) handed to the built host page
 * (`sandbox/frame.html`) in a frame with `sandbox="allow-scripts"`, over the port it hands back. Every document's
 * `Object.prototype` is `frozen` before its first script, or none's; `Math.random` counts from the same place each time.
 */
async function drawAll(script, frozen) {
  const { framePage, frameToken } = await load("wiki/diagramFrame");
  const token = frameToken();
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e.stack || e)));
  await page.addInitScript((freeze) => {
    let n = 1;
    Math.random = () => (n = (n * 16807) % 2147483647) / 2147483647;
    if (freeze) Object.freeze(Object.prototype);
  }, frozen);
  await page.goto(`${origin}/`);
  await page.waitForFunction(() => !!document.querySelector(".gate"), null, { timeout: 30_000 });
  const ready = await page.evaluate(
    ({ html, token }) =>
      new Promise((done) => {
        const frame = document.createElement("iframe");
        frame.setAttribute("sandbox", "allow-scripts");
        frame.style.cssText = "position:fixed;left:-9999px;top:-9999px;width:1200px;height:800px;border:0;visibility:hidden";
        window.addEventListener("message", (e) => {
          if (e.source !== frame.contentWindow) return;
          if (e.data.type === "pill-frame-ready") frame.contentWindow.postMessage({ type: "pill-frame-doc", channel: token, html }, "*");
          if (e.data.t !== "ready") return;
          window.__port = e.ports[0];
          done(e.data.ok);
        });
        frame.src = `/sandbox/frame.html#${token}`;
        document.body.append(frame);
      }),
    { html: framePage(script, token, frameToken()), token },
  );
  const frame = page.frames().find((f) => f !== page.mainFrame());
  assert.equal(await frame.evaluate(() => Object.isFrozen(Object.prototype)), frozen, "the frame's own prototype");
  const drawn = {};
  for (const [id, source] of ready ? Object.entries(DIAGRAMS) : []) {
    drawn[id] = await page.evaluate(
      ({ token, id, source }) =>
        new Promise((done) => {
          const late = setTimeout(() => done({ ok: false, why: "no answer in 30 s" }), 30_000);
          window.__port.onmessage = (e) => (clearTimeout(late), done({ ok: e.data.ok, why: e.data.why, svg: e.data.svg }));
          window.__port.postMessage({ token, t: "draw", id, source, config: { startOnLoad: false, securityLevel: "stricter", imageLabels: false, theme: "base", output: { cssVariables: false }, suppressErrorRendering: true } });
        }),
      { token, id: `d-${id}`, source },
    );
  }
  await page.close();
  return { ready, drawn, errors };
}

test("Mermaid draws every kind of diagram in a frame whose Object.prototype is frozen, the same as it does without", { timeout: 300_000 }, async () => {
  const own = readFileSync(join(DIST, "../node_modules/mermaid/dist/mermaid.min.js"), "utf8");
  const built = await builtMermaid();
  assert.equal(built === own, true, "the build carries the bundle as published");
  const plain = await drawAll(own, false);
  const frozen = await drawAll(built, true);
  assert.deepEqual([plain.ready, plain.errors, frozen.ready, frozen.errors], [true, [], true, []]);
  // Every one that is not, at once.
  const wrong = Object.keys(DIAGRAMS).flatMap((id) => {
    const [was, is] = [plain.drawn[id], frozen.drawn[id]];
    if (!was.ok) return `${id}: not drawn even where nothing is frozen: ${was.why}`;
    if (!is.ok) return `${id}: not drawn: ${is.why}`;
    return is.svg === was.svg ? [] : `${id}: another picture (${was.svg.length} and ${is.svg.length} characters)`;
  });
  assert.deepEqual(wrong, []);
});
