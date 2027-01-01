// The UUX ratchet of layout-lint (UI Quality Gate L1): its baseline's shape, how it holds known debt, fails what is new,
// says what cleared and writes only one way; the CLI's refusals before any Chrome; each of the seven UUX rules on a page
// of its own, catching its fault and leaving its exempt controls alone; AUDIT_EXPR and FLOORS_EXPR as the eight
// suites that read them out of layout-lint.mjs by their text still find them, free of the UUX rules; and the landing
// every audited view names (auditView's `want`): a view not where it says is a missing view, never measured or shot.
//
//   CHROME=/path/to/chrome-headless-shell node --test test/layout-lint-uux.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import {
  AUDIT_EXPR,
  COPY_FLOOR,
  CRUMBS_EXPR,
  FLOORS_EXPR,
  GLOSSARY_FLOOR,
  SCROLLERS_EXPR,
  STILL_CAPSULES,
  UNSETTLED,
  UUX_EXPR,
  UUX_PROBE,
  UUX_PROBE_CLEAR,
  UUX_RULES,
  UUX_WIDTHS,
  applyUuxDebt,
  auditView,
  clearModeShots,
  dropShots,
  failedAt,
  landed,
  landingExpr,
  lintShotsTo,
  missingView,
  MOVES_EXPR,
  newProjectViews,
  offlinePlaced,
  offlineStillRead,
  parseUuxDebt,
  planUuxWrite,
  readUuxDebt,
  settleAnimations,
  uuxFinding,
  uuxProbeVerdict,
  uuxSummary,
} from "./layout-lint.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const LINT = join(here, "layout-lint.mjs");

// A finding as auditView makes one: its view label, and for a UUX rule its key and what the baseline keys it by.
const uux = (rule, width, view, key) => ({ view: `${view} [${width}x900 ink]`, rule, key, detail: `${rule} ${key}`, uux: { width, view } });
const other = (rule = "contrast") => ({ view: "Home [1440x900 ink]", rule, detail: "span text is 2.1:1 (needs 4.5:1)" });

// ------------------------------------------------------------------ the baseline's shape
test("parseUuxDebt takes a well-formed baseline and an empty one", () => {
  const good = { "uux-legacy-container": { 1440: { "Settings > Places": ["section.sec.s10g.plc", "table.ptb.nds"] } }, "uux-glossary": { 390: { Home: ["node:h3.ls-h"] } } };
  assert.deepEqual(parseUuxDebt(JSON.stringify(good)), good);
  assert.deepEqual(parseUuxDebt("{}"), {});
  assert.equal(UUX_RULES.length, 7);
  assert.deepEqual(UUX_WIDTHS, [390, 601, 640, 700, 760, 834, 1024, 1194, 1440]);
});

test("parseUuxDebt refuses every malformed baseline, saying why", () => {
  const bad = [
    ["{ not json", /is not JSON/],
    ["[]", /top level must be an object of rules/],
    [JSON.stringify({ "uux-made-up": {} }), /is not a UUX rule/],
    [JSON.stringify({ "copy-floor": {} }), /is not a UUX rule/],
    [JSON.stringify({ "uux-glossary": [] }), /must be an object of widths/],
    [JSON.stringify({ "uux-glossary": { 500: { Home: ["k"] } } }), /"500" is not a width the lint measures/],
    [JSON.stringify({ "uux-glossary": { wide: { Home: ["k"] } } }), /"wide" is not a width/],
    [JSON.stringify({ "uux-glossary": { 390: ["k"] } }), /must be an object of views/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: "node:h3" } } }), /must be a non-empty list of keys/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: [] } } }), /must be a non-empty list of keys/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: [""] } } }), /non-empty strings/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: [" node:h3"] } } }), /non-empty strings/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: [3] } } }), /non-empty strings/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: ["a", "a"] } } }), /names a key twice/],
    [JSON.stringify({ "uux-glossary": { 390: { Home: ["b", "a"] } } }), /sorted order/],
    [JSON.stringify({ "uux-glossary": { 390: { " Home": ["a"] } } }), /a view with no name or with spaces/],
  ];
  for (const [text, why] of bad) assert.throws(() => parseUuxDebt(text, "t.json"), why, text);
});

test("the committed baseline is well formed", () => {
  const debt = readUuxDebt(join(here, "layout-lint.uux-debt.json"));
  assert.ok(debt, "layout-lint.uux-debt.json is committed");
  // Written by the lint itself: what planUuxWrite would write for the same entries, byte for byte.
  const seen = new Map();
  for (const rule of Object.keys(debt)) for (const w of Object.keys(debt[rule])) for (const v of Object.keys(debt[rule][w])) for (const k of debt[rule][w][v]) seen.set(JSON.stringify([rule, w, v, k]), 1);
  const plan = planUuxWrite(debt, { seen, added: [], cleared: [] }, {});
  assert.equal(plan.body, readFileSync(join(here, "layout-lint.uux-debt.json"), "utf8"));
});

// ------------------------------------------------------------------ the ratchet
const BASE = {
  "uux-legacy-container": { 1440: { "Settings > Places": ["section.sec.s10g.plc", "table.ptb.nds"] } },
  "uux-glossary": { 390: { Home: ["node:h3.ls-h"] } },
};

test("known debt is held and counted, a new finding fails, a cleared entry is said, other rules pass through", () => {
  const findings = [
    uux("uux-legacy-container", 1440, "Settings > Places", "section.sec.s10g.plc"),
    uux("uux-legacy-container", 1440, "Settings > Places", "section.sec.s10g.plc"),
    uux("uux-legacy-container", 1024, "Settings > Places", "section.sec.s10g.plc"),
    uux("uux-edge-clearance", 1440, "Queue", "div.q-list@pane-left"),
    other(),
  ];
  const r = applyUuxDebt(findings, BASE);
  assert.deepEqual(
    r.held.map((f) => f.key ?? f.rule),
    ["section.sec.s10g.plc", "div.q-list@pane-left", "contrast"],
    "the same key at another width, a new key and another rule's finding all still fail",
  );
  assert.equal(r.held[0].uux.width, 1024);
  assert.deepEqual([...r.seen], [[JSON.stringify(["uux-legacy-container", "1440", "Settings > Places", "section.sec.s10g.plc"]), 2]]);
  assert.deepEqual(r.added, []);
  assert.deepEqual(
    r.cleared.map((e) => `${e.rule} ${e.width} ${e.view}: ${e.key}`),
    ["uux-legacy-container 1440 Settings > Places: table.ptb.nds", "uux-glossary 390 Home: node:h3.ls-h"],
  );
});

test("a UUX finding without its key or its width and view is never held as debt", () => {
  const noKey = { ...uux("uux-glossary", 390, "Home", "node:h3.ls-h"), key: undefined };
  const noPlace = { ...uux("uux-glossary", 390, "Home", "node:h3.ls-h"), uux: undefined };
  assert.equal(uuxFinding(noKey), null);
  assert.equal(uuxFinding(noPlace), null);
  assert.equal(applyUuxDebt([noKey, noPlace], BASE, { grow: true }).held.length, 2);
  assert.equal(applyUuxDebt([], null).held.length, 0);
});

test("a UUX finding at a width the lint does not measure, or with no view, is never held and never written", () => {
  for (const width of [500, Number.NaN, "wide", undefined]) assert.equal(uuxFinding({ ...uux("uux-glossary", 390, "Home", "node:h2"), uux: { width, view: "Home" } }), null, String(width));
  assert.equal(uuxFinding({ ...uux("uux-glossary", 390, "Home", "node:h2"), uux: { width: 390, view: " " } }), null);
  assert.deepEqual(uuxFinding(uux("uux-glossary", "390", "Home", "node:h2")), { rule: "uux-glossary", width: "390", view: "Home", key: "node:h2" });
  const r = applyUuxDebt([{ ...uux("uux-glossary", 390, "Home", "node:h2"), uux: { width: Number.NaN, view: "Home" } }], null, { grow: true });
  assert.equal(r.held.length, 1);
  assert.equal(r.seen.size, 0);
});

test("--write-uux-baseline refuses to write a baseline that would not read back", () => {
  const r = applyUuxDebt([uux("uux-glossary", 390, "Home", " node:h2 ")], null, { grow: true });
  assert.match(planUuxWrite(null, r, { grow: true }).refusal, /would write an invalid baseline: .*non-empty strings/);
});

test("--write-uux-baseline prunes only: what cleared goes, nothing new comes in, and a new finding still fails", () => {
  const findings = [uux("uux-legacy-container", 1440, "Settings > Places", "table.ptb.nds"), uux("uux-spacing-rhythm", 390, "Home", "pin-rule:nav.col")];
  const r = applyUuxDebt(findings, BASE);
  assert.equal(r.held.length, 1, "the new finding is still held");
  const plan = planUuxWrite(BASE, r, { otherHeld: 0 });
  assert.equal(plan.refusal, undefined);
  assert.deepEqual(JSON.parse(plan.body), { "uux-legacy-container": { 1440: { "Settings > Places": ["table.ptb.nds"] } } });
  assert.deepEqual(plan.pruned.map((e) => e.key), ["section.sec.s10g.plc", "node:h3.ls-h"]);
  assert.deepEqual(plan.added, []);
  assert.deepEqual(parseUuxDebt(plan.body), JSON.parse(plan.body), "what it writes is a well-formed baseline");
});

test("--allow-uux-baseline-growth adds what is new, each entry said, in a stable order", () => {
  const findings = [
    uux("uux-glossary", 390, "Home", "node:h3.ls-h"),
    uux("uux-cross-surface-dedup", 390, "Home", "dock-nav:inbox@nav.col"),
    uux("uux-legacy-container", 1440, "Settings > Places", "table.ptb.nds"),
    uux("uux-legacy-container", 640, "Settings > Places", "section.sec.s10g.plc"),
    uux("uux-legacy-container", 1440, "Settings > Places", "div.sec.ng"),
  ];
  const r = applyUuxDebt(findings, BASE, { grow: true });
  assert.deepEqual(r.held, []);
  const plan = planUuxWrite(BASE, r, { grow: true });
  assert.deepEqual(plan.added.map((e) => `${e.width} ${e.key}`), ["390 dock-nav:inbox@nav.col", "1440 div.sec.ng", "640 section.sec.s10g.plc"]);
  assert.deepEqual(plan.pruned.map((e) => e.key), ["section.sec.s10g.plc"]);
  const body = JSON.parse(plan.body);
  assert.deepEqual(Object.keys(body), ["uux-legacy-container", "uux-glossary", "uux-cross-surface-dedup"], "rules in UUX_RULES' order");
  assert.deepEqual(Object.keys(body["uux-legacy-container"]), ["640", "1440"], "widths rising");
  assert.deepEqual(body["uux-legacy-container"]["1440"]["Settings > Places"], ["div.sec.ng", "table.ptb.nds"], "keys sorted");
  // Seeding: no baseline at all, growth given.
  const seed = planUuxWrite(null, applyUuxDebt(findings, null, { grow: true }), { grow: true });
  assert.equal(seed.added.length, 5);
  assert.deepEqual(parseUuxDebt(seed.body), JSON.parse(seed.body));
});

test("a partial run never writes the baseline", () => {
  const r = applyUuxDebt([uux("uux-glossary", 390, "Home", "node:h3.ls-h")], BASE);
  assert.match(planUuxWrite(BASE, r, { missingModes: ["paper"] }).refusal, /no project was walked in paper/);
  assert.match(planUuxWrite(BASE, r, { otherHeld: 2 }).refusal, /2 other finding\(s\) held/);
  assert.match(planUuxWrite(BASE, r, { partial: ["--modes ink (needs ink and paper)"] }).refusal, /--modes ink/);
  assert.match(planUuxWrite(null, applyUuxDebt([], null), {}).refusal, /no baseline to prune/);
  assert.equal(planUuxWrite(BASE, r, {}).refusal, undefined);
});

test("the UUX debt is said for every rule on every run", () => {
  const r = applyUuxDebt([uux("uux-legacy-container", 1440, "Settings > Places", "table.ptb.nds")], BASE);
  const lines = uuxSummary(BASE, r.seen);
  assert.equal(lines.length, 7);
  assert.match(lines[0], /uux debt uux-legacy-container: 2 entries in 1 views, 1 findings this run; by width \(entries\): 1440 2/);
  assert.match(lines[1], /uux debt uux-edge-clearance: 0 entries in 0 views, 0 findings this run$/);
  assert.match(lines[4], /uux debt uux-glossary: 1 entries in 1 views, 0 findings this run/);
});

// ------------------------------------------------------------------ the CLI's refusals, before any Chrome
function lint(args, env = {}) {
  const r = spawnSync(process.execPath, [LINT, ...args], { encoding: "utf8", timeout: 30_000, env: { ...process.env, CHROME: "/nonexistent/chrome-for-uux-refusal-tests", ...env } });
  return { code: r.status, out: `${r.stdout}${r.stderr}` };
}

test("the CLI refuses a growth flag alone, a partial write and a baseline it cannot read, each with exit 2", () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-uux-debt-"));
  try {
    let r = lint(["--allow-uux-baseline-growth"]);
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /--allow-uux-baseline-growth only goes with --write-uux-baseline/);
    r = lint(["--write-uux-baseline", "--modes", "ink"]);
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /refusing --write-uux-baseline on a partial run: --modes ink \(needs ink and paper\)/);
    r = lint(["--write-uux-baseline", "--url", "http://127.0.0.1:9/"]);
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /refusing --write-uux-baseline on a partial run: --url/);
    r = lint(["--write-uux-baseline", "--allow-stale"]);
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /refusing --write-uux-baseline on a partial run: --allow-stale/);
    const broken = join(dir, "broken.json");
    writeFileSync(broken, "{ \"uux-glossary\": ");
    r = lint([], { LAYOUT_LINT_UUX_DEBT: broken });
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /broken\.json is not JSON/);
    const unknown = join(dir, "unknown.json");
    writeFileSync(unknown, JSON.stringify({ "uux-anything": {} }));
    r = lint([], { LAYOUT_LINT_UUX_DEBT: unknown });
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /"uux-anything" is not a UUX rule/);
    r = lint(["--write-uux-baseline"], { LAYOUT_LINT_UUX_DEBT: join(dir, "missing.json") });
    assert.equal(r.code, 2, r.out);
    assert.match(r.out, /using custom UUX baseline from LAYOUT_LINT_UUX_DEBT=.*missing\.json/, "a baseline other than the committed one is said");
    assert.match(r.out, /there is no missing\.json to prune: seeding one adds debt/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ------------------------------------------------------------------ the rules in a page
/** A headless Chrome on a blank page of its own, at a width, spoken to over its debugging protocol. */
async function page(width = 390, height = 844) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome or chrome-headless-shell");
  const profile = await mkdtemp(join(tmpdir(), "pill-uux-chrome-"));
  const browser = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", `--window-size=${width},${height}`, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    browser.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    browser.on("exit", (c) => rej(new Error(`chrome exited (${c}): ${text.slice(-500)}`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const size = (w, h) => send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false }, sessionId);
  await size(width, height);
  await send("Page.enable", {}, sessionId);
  // As layout-lint.mjs's run: the page's own exception keeps its details (landed says it threw, not that it was gone);
  // a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  /** A page holding `html` alone, at `hash`, measured by both UUX expressions. */
  const measure = async (html, hash = "#/") => {
    await run(`(() => { document.documentElement.removeAttribute('data-u-dock'); location.hash = ${JSON.stringify(hash)}; document.head.innerHTML = '<style>html,body{margin:0;padding:0;font:13px/16px sans-serif}</style>'; document.body.innerHTML = ${JSON.stringify(html)}; return true; })()`);
    await run("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))");
    return [...(await run(UUX_EXPR)), ...(await run(GLOSSARY_FLOOR))];
  };
  return {
    run,
    size,
    measure,
    async close() {
      ws.close();
      browser.kill("SIGKILL");
      await new Promise((r) => setTimeout(r, 200));
      await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    },
  };
}
// The tooltip's own words, as the app gives them to the lint (`__pill.tips`, main.tsx): kit/tipWords.ts itself, which
// imports nothing, on a page with no app.
const TIPS = `(() => { ${ts.transpileModule(readFileSync(join(here, "../src/kit/tipWords.ts"), "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText.replace(/^export /gm, "")}; window.__pill = { tips: { tipFor, isIconControl } }; return true; })()`;
const keysOf = (found, rule) => found.filter((f) => f.rule === rule).map((f) => f.key).sort();
// The tests in a page need a Chrome; without one they skip, and the ratchet's own tests above still run.
const BROWSER = { skip: !process.env.CHROME && "CHROME is not set: the path to a headless Chrome or chrome-headless-shell" };

test("the copy floor: a mid-dot parts two facts where one may, and is a finding anywhere else", BROWSER, async () => {
  const p = await page();
  const floor = async (html) => {
    await p.measure(html);
    return p.run(COPY_FLOOR);
  };
  try {
    const row = (line, value) => `<div class="sbxl"><ul class="us-rows"><li><span class="us-row-s">${line}</span><span class="us-row-v">${value}</span></li></ul></div>`;
    assert.deepEqual(await floor(`<span class="tm-start-q">Cobalt \u00b7 Mock Cloud</span><div class="u-menu-gp"><small class="u-menu-s">Cobalt \u00b7 Mock Cloud</small></div>${row("Thread \u00b7 Running \u00b7 Disconnected", "0% \u00b7 0.1 / 8 GB")}`), []);
    // The same classes somewhere else, a row's name, and words of no such place.
    for (const html of [`<small class="u-menu-s">a \u00b7 b</small>`, `<ul class="us-rows"><li><span class="us-row-s">a \u00b7 b</span></li></ul>`, `<div class="sbxl"><ul class="us-rows"><li><b>a \u00b7 b</b></li></ul></div>`, `<p>a \u00b7 b</p>`]) assert.deepEqual(await floor(html), ["a mid-dot: a \u00b7 b"], html);
    // Where one may: never at an end, twice over, or without its spaces.
    for (const words of ["\u00b7 b", "a \u00b7", "a \u00b7 \u00b7 b", "a\u00b7b"]) assert.equal((await floor(`<span class="tm-start-q">${words}</span>`)).length, 1, words);
    // And only the mid-dot is let by.
    assert.deepEqual(await floor(`<span class="tm-start-q">Held by x \u00b7 b</span>`), ["Held by: Held by x b"]);
  } finally {
    await p.close();
  }
});

test("the self-test probe: every UUX rule catches its fault and leaves its exempt controls alone", BROWSER, async () => {
  const p = await page();
  try {
    await p.run("(document.body.innerHTML = '', true)");
    // With no app there is nobody to ask for a tooltip's words, and the probe says that rule saw nothing.
    await p.run(UUX_PROBE);
    assert.deepEqual(uuxProbeVerdict([...(await p.run(UUX_EXPR)), ...(await p.run(GLOSSARY_FLOOR))]).missing, ["uux-icon-tip button.lint-uux-bad.lint-uux-bare", "uux-icon-tip button.lint-uux-bad.lint-uux-row"]);
    await p.run(TIPS);
    const found = [...(await p.run(UUX_EXPR)), ...(await p.run(GLOSSARY_FLOOR))];
    const v = uuxProbeVerdict(found);
    assert.deepEqual(v.missing, [], JSON.stringify(found, null, 1));
    assert.deepEqual(v.wrong, []);
    // Nothing found that the probe did not plant.
    assert.deepEqual(found.filter((f) => !/lint-uux-(bad|col|navcol)|duplicate-live-status/.test(`${f.key} ${f.detail}`)), []);
    // Every finding keys without a pixel count.
    for (const f of found) assert.doesNotMatch(f.key, /\d+(\.\d+)?px|\d{2,}/, f.key);
    await p.run(UUX_PROBE_CLEAR);
    assert.equal(await p.run("!!document.getElementById('lint-uux-probe')"), false);
    // The app fades Jump to latest in: held here at its first frame, as a machine too busy to draw leaves it, the probe says the same.
    await p.run(`(document.head.insertAdjacentHTML('beforeend', '<style id="lint-held">@keyframes held{from{opacity:0}}.desk-band>.desk-dn{animation:held 60s linear paused}</style>'), true)`);
    await p.run(UUX_PROBE);
    const held = uuxProbeVerdict([...(await p.run(UUX_EXPR)), ...(await p.run(GLOSSARY_FLOOR))]);
    assert.deepEqual([held.missing, held.wrong], [[], []]);
    await p.run(UUX_PROBE_CLEAR);
    await p.run("(document.getElementById('lint-held').remove(), true)");
    // And the verdict notices a rule gone deaf, or an exempt control said.
    assert.ok(uuxProbeVerdict(found.filter((f) => f.rule !== "uux-glossary")).missing.some((m) => m.startsWith("uux-glossary")));
    assert.equal(uuxProbeVerdict([...found, { rule: "uux-legacy-container", key: "span.lint-uux-ok.pls", detail: "" }]).wrong.length, 1);
  } finally {
    await p.close();
  }
});

test("uux-icon-tip: an icon with no words of its own said; one named, titled, tipped, worded, hidden or with a hover surface of its own not", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    await p.run(TIPS);
    const svg = `<svg width="12" height="12"></svg>`;
    const keys = async (html) => keysOf(await p.measure(html), "uux-icon-tip");
    assert.deepEqual(await keys(`<button class="a">${svg}</button><a class="b" href="#">${svg}</a><div title="Row"><button class="c">${svg}</button></div><button class="d">${svg}<span class="sr">Close</span></button>`), ["a.b", "button.a", "button.c", "button.d"]);
    for (const ok of [
      `<button aria-label="Close">${svg}</button>`,
      `<button title="Close">${svg}</button>`,
      `<button data-tip="Close">${svg}</button>`,
      `<button><span title="Close">${svg}</span></button>`,
      `<button>${svg} Close</button>`,
      `<button style="visibility:hidden">${svg}</button>`,
      `<button class="inf">${svg}</button>`,
      `<div data-tips="off"><button>${svg}</button></div>`,
    ])
      assert.deepEqual(await keys(ok), [], ok);
  } finally {
    await p.close();
  }
});

test("uux-legacy-container: legacy boxes and tables said, their other uses, hidden ones and the UUX's own tables not", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const found = await p.measure(
      '<section class="sec sys dk" style="height:20px"></section><section class="sdp dpg" style="height:20px"></section><div class="pls card" style="height:20px"></div>' +
        '<div class="sec" style="height:20px"><table class="kv"><tbody><tr><td>in a legacy card</td></tr></tbody></table></div>' +
        '<table class="owtb"><tbody><tr><td>o</td></tr></tbody></table><table class="loose"><tbody><tr><td>l</td></tr></tbody></table>' +
        // Not: a button, a pulse's words, the Desk's main, the dark lockup, a hidden card, one for a screen reader, the UUX's tables.
        '<button class="wk-btn sec">b</button><span class="pls">p</span><p class="le-t pls">w</p><div class="fsb"><b class="pls">f</b></div>' +
        '<div class="main dk" style="height:20px"></div><span class="wmk"><svg class="dk" width="20" height="20"></svg></span>' +
        '<section class="sec" style="display:none;height:20px"></section><div class="sr"><section class="sec" style="height:20px"></section></div>' +
        '<div class="us-table"><table><tbody><tr><td>u</td></tr></tbody></table></div><table class="fx-t"><tbody><tr><td>f</td></tr></tbody></table>' +
        '<div class="md"><table><tbody><tr><td>m</td></tr></tbody></table></div><table aria-label="Activity rhythm"><tbody><tr><td>r</td></tr></tbody></table>',
    );
    assert.deepEqual(keysOf(found, "uux-legacy-container"), ["div.pls.card", "div.sec", "section.sdp.dpg", "section.sec.sys.dk", "table.kv", "table.loose", "table.owtb"]);
    assert.match(found.find((f) => f.key === "table.kv").detail, /inside div\.sec/);
  } finally {
    await p.close();
  }
});

test("uux-edge-clearance: flush edges said by edge and pane, 8px and full-bleed boxes and mid-scroll cards not", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const found = await p.measure(
      '<nav class="col" style="position:fixed;left:0;top:0;width:260px;height:900px"></nav>' +
        '<div class="main" style="position:fixed;left:260px;top:0;right:0;bottom:0;overflow:auto">' +
        // Flush to the sidebar, and flush to the right edge.
        '<div class="card q-list" style="margin:100px 0 0;width:300px;height:60px;border:1px solid #888"></div>' +
        '<div class="card side" style="margin:20px 0 0 auto;width:300px;height:60px;border:1px solid #888"></div>' +
        // 8px off each: fine. Full-bleed by design: not said.
        '<div class="card calm" style="margin:20px 8px;width:300px;height:60px;border:1px solid #888"></div>' +
        '<div class="card bleed" data-full-bleed style="margin:20px 0;width:300px;height:60px;border:1px solid #888"></div>' +
        '<div class="u-bar" style="height:40px;background:#333;border:1px solid #888"></div>' +
        '</div>' +
        '<div class="main" style="position:fixed;left:1100px;top:0;right:0;bottom:0"><section class="adp" style="position:absolute;top:0;right:0;bottom:0;width:200px;border-left:1px solid #888;background:#222"></section></div>' +
        // A composer 4px off the bottom, a dialog's action 2px off the right, a sheet's frame at the edge (its frame is not).
        '<div class="comp" style="position:fixed;left:300px;width:400px;bottom:4px;height:40px;border:1px solid #888"></div>' +
        // A composer form that paints nothing, its pill held 12px off the bottom by its padding: not flush. A layout
        // column as tall as its pane: a frame, not a card.
        '<form class="comp outer" style="position:fixed;left:800px;width:400px;bottom:0;height:60px;margin:0;padding:0 0 12px;box-sizing:border-box"><div class="pill" style="height:48px;box-sizing:border-box;border:1px solid #888"></div></form>' +
        '<div role="dialog" style="position:fixed;inset:0"><button class="btn pri" style="position:absolute;right:2px;top:300px;width:90px;height:32px">Go</button>' +
        '<button class="btn sec2" style="position:absolute;right:8px;top:400px;width:90px;height:32px">Fine</button></div>' +
        '<div class="u-sheet" style="position:fixed;left:0;right:0;bottom:0;height:120px;border:1px solid #888"></div>',
    );
    assert.deepEqual(keysOf(found, "uux-edge-clearance"), ["button.btn.pri@viewport-right", "div.card.q-list@pane-left", "div.card.side@viewport-right", "div.comp@viewport-bottom"]);
    // A bar's tool with a face (Routines' New routine, 140 wide): 6px down in a 44px bar at the window's top, it is the
    // bar's to place up and down, so not said there; flush to the side it still is. A card 6px down is still said.
    const bar = await p.measure(
      '<div class="main" style="position:fixed;left:260px;top:0;right:0;bottom:0"><section class="u-page">' +
        '<header class="u-bar" style="display:flex;align-items:center;height:44px;padding:0 0 0 20px;border-bottom:1px solid #888">' +
        '<div class="u-bar-tools" style="margin-left:auto"><button class="u-btn pri" style="width:140px;height:32px;border:0;background:#36c">New routine</button></div></header>' +
        '<div class="card top6" style="position:absolute;left:400px;top:6px;width:300px;height:60px;border:1px solid #888"></div></section></div>' +
        '<div class="main" style="position:fixed;left:0;top:0;width:250px;bottom:0"><footer class="u-bar" style="position:absolute;left:0;right:0;bottom:0;height:44px">' +
        '<button class="u-btn foot" style="position:absolute;left:20px;bottom:6px;width:140px;height:32px;border:0;background:#36c">Save</button></footer></div>',
    );
    assert.deepEqual(keysOf(bar, "uux-edge-clearance"), ["button.u-btn.pri@viewport-right", "div.card.top6@viewport-top"]);
    // Kept laid out and not drawn (`content-visibility: hidden` on what holds it): not said. The same one drawn is.
    const kept = (how) => p.measure(`<div style="position:fixed;inset:0;content-visibility:${how}"><div role="dialog" style="position:absolute;inset:0"><button class="btn stowed" style="position:absolute;right:2px;top:300px;width:90px;height:32px">Go</button></div></div>`);
    assert.deepEqual(keysOf(await kept("hidden"), "uux-edge-clearance"), []);
    assert.deepEqual(keysOf(await kept("visible"), "uux-edge-clearance"), ["button.btn.stowed@viewport-right"]);
    // Only what sits within the bar's own box is the bar's, and never through a popup: ui-sdk renders every popup in
    // place (a descendant of the bar), as [popover] when the browser has showPopover, yet it paints in the top layer.
    // A sheet declared in a foot bar, its action 2px off the bottom and inside the bar's box: said. A menu from a top
    // bar, 2px down and inside the bar's box: said. A tool taller than its 20px bar, 2px down: said. A tool 6px down
    // in its bar's height but out past the bar's side: said. A sheet's own header bar (the bar inside the popup, not
    // the popup inside the bar), its Done 6px down: the bar's, not said. A role-less [popover] (a Select's, a
    // Tooltip's) declared in the top bar, 2px down: unopened it is display:none and not measured; open, said.
    const popped = await p.measure(
      '<div class="main" style="position:fixed;left:0;top:0;right:0;bottom:0">' +
        '<header class="u-bar" style="position:absolute;left:0;right:0;top:0;height:44px"><div class="u-bar-tools">' +
        '<div class="u-menu" role="menu" style="position:fixed;left:400px;top:2px;width:200px;height:36px;border:1px solid #888"></div>' +
        '<div class="u-pop" popover="manual" style="inset:auto;left:100px;top:2px;width:200px;height:36px;margin:0;padding:0;border:1px solid #888"></div></div></header>' +
        '<header class="u-bar" style="position:absolute;left:700px;width:300px;top:0;height:20px"><div class="u-bar-tools">' +
        '<button class="u-btn tall" style="position:absolute;left:20px;top:2px;width:140px;height:32px;border:0;background:#36c">Add</button></div></header>' +
        '<header class="u-bar" style="position:absolute;left:1010px;width:80px;top:0;height:44px"><div class="u-bar-tools">' +
        '<button class="u-btn spill" style="position:absolute;left:-300px;top:6px;width:140px;height:32px;border:0;background:#36c">Spill</button></div></header>' +
        '<footer class="u-bar" style="position:absolute;left:0;right:0;bottom:0;height:44px"><div class="u-bar-tools">' +
        '<div role="dialog" class="u-sheet" style="position:fixed;left:200px;width:400px;bottom:0;height:40px">' +
        '<button class="u-btn go" style="position:absolute;right:20px;bottom:2px;width:90px;height:32px">Go</button></div></div></footer>' +
        '<div role="dialog" class="u-sheet" style="position:fixed;left:1100px;top:0;width:300px;height:200px"><header class="u-bar" style="position:absolute;left:0;right:0;top:0;height:44px">' +
        '<button class="btn done" style="position:absolute;right:20px;top:6px;width:90px;height:32px">Done</button></header></div></div>',
    );
    const poppedKeys = ["button.u-btn.go@viewport-bottom", "button.u-btn.spill@viewport-top", "button.u-btn.tall@viewport-top", "div.u-menu@viewport-top"];
    assert.deepEqual(keysOf(popped, "uux-edge-clearance"), poppedKeys);
    // The sheet header's Done keys as button.btn ("done" is a state class): never said, though the sheet is a popup.
    assert.ok(!keysOf(popped, "uux-edge-clearance").some((k) => k.startsWith("button.btn@")));
    await p.run("(document.querySelector('.u-pop').showPopover(), new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))");
    assert.ok(await p.run("document.querySelector('.u-pop').matches(':popover-open')"));
    assert.deepEqual(keysOf(await p.run(UUX_EXPR), "uux-edge-clearance"), ["div.u-pop@viewport-top", ...poppedKeys].sort());
    // A card a scroll step leaves at the top edge is not flush: only the scroller's own top end counts.
    const mid = await p.measure(
      '<div class="main" id="m" style="position:fixed;left:40px;top:0;width:500px;bottom:0;overflow:auto">' +
        '<div style="height:400px"></div><div class="card mid" style="margin:0 20px;height:60px;border:1px solid #888"></div><div style="height:2000px"></div></div>',
    );
    assert.deepEqual(keysOf(mid, "uux-edge-clearance"), []);
    await p.run("(document.getElementById('m').scrollTop = 398, true)");
    assert.deepEqual(keysOf(await p.run(UUX_EXPR), "uux-edge-clearance"), []);
  } finally {
    await p.close();
  }
});

// The phone Terminal's key deck, made ahead of its opening (terminal/Foot.tsx): its keys are laid out at their full size,
// 6px off each side, in a slot of no height that clips, two frames before content-visibility hides them. None of it is
// painted, so none of it is said. Open, or where the clip does not reach what is in it, it still is.
test("uux-edge-clearance: what an ancestor clips to nothing not said; the same with a height, unclipped, or out of the clip's reach still said", BROWSER, async () => {
  const p = await page(390, 844);
  try {
    const KEYS = '<span class="keys" style="position:absolute;left:6px;top:0;width:160px;height:48px;background:#444"></span><button class="get" style="position:absolute;right:6px;top:0;width:130px;height:48px;border:0;background:#444">Get clipboard</button>';
    const both = ["button.get@viewport-right", "span.keys@viewport-left"];
    const deck = async (slot) => keysOf(await p.measure(`<div class="main" style="position:fixed;inset:0"><div class="slot" style="position:absolute;left:0;right:0;top:300px;${slot}"><div class="deck" style="position:relative;height:260px">${KEYS}</div></div></div>`), "uux-edge-clearance");
    for (const slot of ["height:0;overflow:clip", "height:0;overflow:hidden", "height:0;contain:paint", "height:0;overflow-x:visible;overflow-y:clip"]) assert.deepEqual(await deck(slot), [], slot);
    for (const slot of ["height:260px;overflow:clip", "height:20px;overflow:clip", "height:0", "height:0;overflow-x:clip;overflow-y:visible"]) assert.deepEqual(await deck(slot), both, slot);
    // No width does as no height does.
    const narrow = (clip) => p.measure(`<div class="main" style="position:fixed;inset:0"><div style="position:absolute;left:6px;top:300px;width:0;height:60px;${clip}"><div class="card thin" style="width:200px;height:48px;background:#444"></div></div></div>`);
    assert.deepEqual(keysOf(await narrow("overflow:clip"), "uux-edge-clearance"), []);
    assert.deepEqual(keysOf(await narrow(""), "uux-edge-clearance"), ["div.card.thin@viewport-left"]);
    // Out of the clip's reach: a fixed box, one placed absolutely past a static slot, and an open popover.
    const slot = (inner) => `<div class="main" style="position:fixed;inset:0"><div style="height:0;overflow:clip">${inner}</div></div>`;
    const at = "left:6px;top:300px;width:160px;height:48px;background:#444";
    assert.deepEqual(keysOf(await p.measure(slot(`<div class="card fix" style="position:fixed;${at}"></div>`)), "uux-edge-clearance"), ["div.card.fix@viewport-left"]);
    assert.deepEqual(keysOf(await p.measure(slot(`<div class="card abs" style="position:absolute;${at}"></div>`)), "uux-edge-clearance"), ["div.card.abs@viewport-left"]);
    await p.measure(slot(`<div class="card pop" popover="manual" style="position:absolute;inset:auto;margin:0;border:0;padding:0;${at}"></div>`));
    await p.run("(document.querySelector('.pop').showPopover(), new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))");
    assert.deepEqual(keysOf(await p.run(UUX_EXPR), "uux-edge-clearance"), ["div.card.pop@viewport-left"]);
  } finally {
    await p.close();
  }
});

// Needs you > Multi ask at 1440x900 (#32639): a tall ask scrolled to its end leaves its answer bar on the window's foot,
// docked there by design (asks-focus.css, #24147: sticky at bottom:-24px through the pane's 24px padding, square foot
// corners). Its bottom edge is the pane's, not a card's; everything else about it, and everything else in the pane, is
// still measured.
test("uux-edge-clearance: an ask's answer bar docked on its pane's foot not said at the end of the scroll; a bar off the foot, a round-footed one, one at the side, a composer and a script ask's still said", BROWSER, async () => {
  const p = await page(1440, 900);
  const ask = (bar, left = 260, bottom = 0) =>
    (left ? `<nav class="col" style="position:fixed;left:0;top:0;width:${left}px;height:900px"></nav>` : "") +
    `<div class="main akv" style="position:fixed;left:${left}px;top:0;right:0;bottom:${bottom}px;overflow:auto;box-sizing:border-box;padding:0 24px 24px">` +
    '<div class="akv-a" style="height:1600px"></div>' + bar + "</div>";
  const docked = (cls, style = "") => `<div class="akb ${cls}" style="position:sticky;bottom:-24px;margin:36px 0 -24px;box-sizing:border-box;height:124px;border-radius:12px 12px 0 0;background:#333;${style}"></div>`;
  const atEnd = async (html) => {
    await p.measure(html);
    await p.run("(document.querySelector('.main.akv').scrollTop = 1e6, new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))");
    const geo = await p.run("(() => { const m = document.querySelector('.main.akv'); const b = m.querySelector('.akb, .comp'); return { end: m.scrollTop >= m.scrollHeight - m.clientHeight - 0.5, foot: Math.round(innerHeight - b.getBoundingClientRect().bottom) + 0 }; })()");
    return { geo, keys: keysOf(await p.run(UUX_EXPR), "uux-edge-clearance") };
  };
  try {
    // Docked, at the end of the scroll: 0px from the foot and not said. Scrolled to its top it is not at the end: not said either.
    const ok = await atEnd(ask(docked("flat")));
    assert.deepEqual(ok.geo, { end: true, foot: 0 });
    assert.deepEqual(ok.keys, []);
    // Round foot corners: a card standing on the edge, said.
    const round = await atEnd(ask(docked("round", "border-radius:12px")));
    assert.deepEqual(round.keys, ["div.akb.round@viewport-bottom"]);
    // 4px up off the pane's foot (rows would peek under it): said.
    const high = await atEnd(ask(docked("high", "bottom:-20px;margin-bottom:-20px")));
    assert.equal(high.geo.foot, 4);
    assert.deepEqual(high.keys, ["div.akb.high@viewport-bottom"]);
    // Docked flush on its pane's own foot, but the pane ends 4px short of the window's foot (#34348): the bar is then a
    // card 4px off the edge, said.
    const short = await atEnd(ask(docked("short"), 260, 4));
    const paneFoot = await p.run("(() => { const m = document.querySelector('.main.akv'); return Math.round(m.getBoundingClientRect().bottom - m.querySelector('.akb').getBoundingClientRect().bottom) + 0; })()");
    assert.equal(short.geo.foot, 4);
    assert.equal(paneFoot, 0, "flush on its pane's own foot");
    assert.deepEqual(short.keys, ["div.akb.short@viewport-bottom"]);
    // Not sticky, off the phone (whose own bar ends the ask in its flow, below): said.
    const still = await atEnd(ask(docked("still", "position:static")));
    assert.deepEqual(still.keys, ["div.akb.still@viewport-bottom"]);
    // Its sides are still measured: a docked bar flush on the window's left edge (its pane at the edge, the bar through
    // the pane's padding; the left, as the pane's scrollbar holds the right off the edge) is said there, never at its foot.
    const side = await atEnd(ask(docked("side", "margin-left:-24px"), 0));
    assert.deepEqual(side.geo, { end: true, foot: 0 });
    assert.deepEqual(side.keys, ["div.akb.side@viewport-left"]);
    // End to end across its pane, square all round: the pane's own edges, not said, against the window's edge or a sidebar's.
    const full = 'margin-inline:-24px;border-radius:0;';
    const btn = (style) => `<button type="button" class="lint-ctl" style="position:absolute;width:120px;height:32px;margin:0;${style}">Approve</button>`;
    const wide = (cls, style, inner = "") => docked(cls, full + style).replace("</div>", `${inner}</div>`);
    for (const left of [0, 260]) {
      const end = await atEnd(ask(wide("wide", "", btn("left:16px;top:10px")), left));
      assert.deepEqual(end.geo, { end: true, foot: 0 });
      assert.deepEqual(end.keys, [], `end to end from ${left}`);
      // Its controls keep 8px from each of its edges: one 4px in at the start, one 2px off its foot, said.
      assert.deepEqual((await atEnd(ask(wide("wide", "", btn("left:4px;top:10px")), left))).keys, ["button.lint-ctl@bar-left"]);
      assert.deepEqual((await atEnd(ask(wide("wide", "", btn("left:16px;bottom:2px")), left))).keys, ["button.lint-ctl@bar-bottom"]);
    }
    // A notice's foot and a secret's own bar are the same foot: let off end to end, their controls held to the same 8px,
    // and said when round at the top or 4px up.
    for (const foot of ["akn-foot", "um-secret-bar"]) {
      const as = (html) => ask(html.replace('class="akb ', `class="${foot} `), 0);
      const on = async (html) => { await p.measure(as(html)); await p.run("(document.querySelector('.main.akv').scrollTop = 1e6, new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))"); return keysOf(await p.run(UUX_EXPR), "uux-edge-clearance"); };
      assert.deepEqual(await on(wide("wide", "", btn("left:16px;top:10px"))), [], foot);
      assert.deepEqual(await on(wide("wide", "", btn("left:4px;top:10px"))), ["button.lint-ctl@bar-left"], foot);
      assert.deepEqual(await on(wide("cap", "border-radius:12px 12px 0 0;")), [`div.${foot}.cap@viewport-left`], foot);
      assert.ok((await on(wide("high", "bottom:-20px;margin-bottom:-20px;"))).includes(`div.${foot}.high@viewport-bottom`), foot);
    }
    // Round at the top against the pane's sides, or not sticky: said, as any card there.
    assert.deepEqual((await atEnd(ask(wide("cap", "border-radius:12px 12px 0 0;"), 0))).keys, ["div.akb.cap@viewport-left"]);
    assert.deepEqual((await atEnd(ask(wide("loose", "position:static;"), 0))).keys.sort(), ["div.akb.loose@viewport-bottom", "div.akb.loose@viewport-left"]);
    // The phone's own bar ends the ask in its flow, edge to edge on the screen's foot, round at the top: not said. One
    // short of a side, one off the foot and one round at the foot are cards, said; and so is that same bar off the phone.
    const onPhone = (style, app = "app phn", inner = "") => atEnd(`<div class="${app}"><div class="main akv" style="position:fixed;inset:0;overflow:auto;box-sizing:border-box;padding:0 16px"><div class="akv-a"><div style="height:1600px"></div><div class="akb foot" style="position:static;margin:0 -16px;box-sizing:border-box;height:66px;border-radius:12px 12px 0 0;background:#333;${style}">${inner}</div></div></div></div>`);
    assert.deepEqual((await onPhone("")).geo, { end: true, foot: 0 });
    assert.deepEqual((await onPhone("")).keys, []);
    assert.deepEqual((await onPhone("margin-left:-12px")).keys.sort(), ["div.akb.foot@viewport-bottom", "div.akb.foot@viewport-left"]);
    assert.ok((await onPhone("margin-bottom:4px")).keys.includes("div.akb.foot@viewport-bottom"));
    assert.ok((await onPhone("border-radius:12px")).keys.includes("div.akb.foot@viewport-bottom"));
    assert.ok((await onPhone("", "app")).keys.includes("div.akb.foot@viewport-bottom"));
    // Its controls are held to the same 8px of its edges: one 16px in is clear, one 4px in is said.
    const tap = (left) => `<button type="button" class="lint-ctl" style="display:inline-block;vertical-align:top;box-sizing:border-box;width:120px;height:44px;margin:10px 0 0 ${left}px">Approve</button>`;
    assert.deepEqual((await onPhone("", "app phn", tap(16))).keys, []);
    assert.deepEqual((await onPhone("", "app phn", tap(4))).keys, ["button.lint-ctl@bar-left"]);
    // A composer in the ask's pane, square-footed and on the foot: never let off.
    const comp = await atEnd(ask('<div class="comp" style="position:sticky;bottom:-24px;margin:36px 0 -24px;height:60px;border:1px solid #888;border-radius:12px 12px 0 0;background:#333"></div>'));
    assert.deepEqual(comp.keys, ["div.comp@viewport-bottom"]);
    // A script ask's bar in a thread (.ask-scp .akb, not an ask's own pane): said.
    await p.measure('<div class="main th" style="position:fixed;left:260px;top:0;right:0;bottom:0;overflow:auto;box-sizing:border-box;padding:0 24px 24px"><div style="height:1600px"></div><div class="ask-scp"><div class="akb scp" style="position:sticky;bottom:-24px;margin:36px 0 -24px;height:124px;border-radius:12px 12px 0 0;background:#333"></div></div></div>');
    await p.run("(document.querySelector('.main').scrollTop = 1e6, new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))");
    assert.deepEqual(keysOf(await p.run(UUX_EXPR), "uux-edge-clearance"), ["div.akb.scp@viewport-bottom"]);
  } finally {
    await p.close();
  }
});

test("uux-strip-vertical-overflow: a strip taller inside than out said; one that fits, a vertical rail and two-way scrollers not", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const found = await p.measure(
      // A row of chips that scrolls sideways (overflow-y computes to auto) and grows downwards: said. A named strip: said.
      '<div class="chips" style="display:flex;flex-wrap:nowrap;overflow-x:auto;width:300px;height:40px"><span style="flex:none;width:200px;height:60px">a</span><span style="flex:none;width:200px;height:60px">b</span></div>' +
        '<div class="nfr" style="width:300px;height:30px;overflow:hidden"><div style="height:50px">n</div></div>' +
        // Fits: not said. A vertical rail (taller than wide): not a strip. A two-way scroller: not a strip.
        '<div class="fits" style="display:flex;flex-wrap:nowrap;overflow-x:auto;width:300px;height:60px"><span style="flex:none;width:400px;height:30px">c</span></div>' +
        '<div class="rail" style="width:60px;height:300px;overflow-y:auto"><div style="height:900px"></div></div>' +
        '<div class="scroll" style="overflow:auto;width:300px;height:40px"><div style="width:600px;height:200px"></div></div>' +
        '<pre style="overflow-x:auto;width:300px;height:20px;white-space:pre">x\ny\nz</pre>',
    );
    assert.deepEqual(keysOf(found, "uux-strip-vertical-overflow"), ["div.chips", "div.nfr"]);
  } finally {
    await p.close();
  }
});

test("the scroll walk passes over a kit sheet's host (its scroll is the swipe that dismisses it) and walks what it holds", BROWSER, async () => {
  const p = await page(390, 844);
  try {
    await p.measure(
      // ui-sdk's scroll-snap sheet driver: a fixed host scrolling on y, snapping mandatory, holding the sheet marked
      // data-driver="scroll-snap"; walking it to its top dismisses the sheet. Inside the sheet, a list that scrolls on
      // its own. Beside it, a carousel snapping mandatory on y that holds no sheet, and a plain scroller.
      '<div class="host" style="position:fixed;inset:0;overflow-y:scroll;scroll-snap-type:y mandatory"><div style="height:2000px"><div style="height:600px"></div><div data-driver="scroll-snap" data-presentation="sheet"><div class="inner" style="height:300px;overflow-y:auto"><div style="height:900px"></div></div></div></div></div>' +
        '<div class="carousel" style="width:300px;height:200px;overflow-y:auto;scroll-snap-type:y mandatory"><div style="height:200px;scroll-snap-align:start"></div><div style="height:200px;scroll-snap-align:start"></div><div style="height:200px;scroll-snap-align:start"></div></div>' +
        '<div class="plain" style="width:300px;height:200px;overflow-y:auto"><div style="height:900px"></div></div>',
    );
    const walked = await p.run(`(() => { ${"const marked = " + SCROLLERS_EXPR + ";"} return [...document.querySelectorAll('[data-lint-scroll]')].map((e) => e.className).sort(); })()`);
    assert.deepEqual(walked, ["carousel", "inner", "plain"], "the sheet's host is never walked; the scroller in it, a carousel that snaps on y and the plain one are");
  } finally {
    await p.close();
  }
});

// Settings > General [390x844]: "Show settled outcomes", its 24px switch taking 44px by its ::before, rested with that
// area 1px past the scroller's foot, inside wholeIn's rounding, so its lower probe fell on the foot itself and hit the
// page beyond: said as 40x24. Which switch was said moved with the scroll; every one of them takes its 44.
test("a tap area resting 1px past a scroller's edge is cut at that step, never said by what lies beyond; a short one is still said", BROWSER, async () => {
  const p = await page(390, 844);
  const TAP = "position:relative;display:block;padding:0;border:0;background:#fff;color:#000";
  const style = "<style>.t::before{content:'';position:absolute;inset:-10px -2px}</style>";
  const button = (name, css) => `<button type="button" class="${/^short/.test(name) ? "s" : "t"}" aria-label="${name}" style="${TAP};${css}"></button>`;
  /** One target in a 200px square scroller, its box at `x`, `y` in a 400px square: what a finger's read says of it there. */
  const read = async (name, x, y, css) => {
    await p.measure(`${style}<div style="position:absolute;left:0;top:0;width:200px;height:200px;overflow:auto;scrollbar-width:none"><div style="position:relative;width:400px;height:400px"><div style="position:absolute;left:${x}px;top:${y}px">${button(name, css)}</div></div></div>`);
    const { issues, taps } = await p.run(FLOORS_EXPR(true));
    return { said: issues.filter((i) => i.rule === "touch-target").map((i) => i.detail), measured: taps.measured.length, cut: taps.cut.length };
  };
  const SWITCH = "width:40px;height:24px";
  const whole = { said: [], measured: 1, cut: 0 };
  const cut = { said: [], measured: 0, cut: 1 };
  try {
    // Its area ends at the box's bottom + 10: at the foot, then 1px past it (the lower probe on the foot), then 2px.
    assert.deepEqual(await read("foot whole", 60, 166, SWITCH), whole);
    assert.deepEqual(await read("foot 1px past", 60, 167, SWITCH), cut);
    assert.deepEqual(await read("foot 2px past", 60, 168, SWITCH), cut);
    // Its area ends at the box's right + 2, the same at the scroller's end edge.
    assert.deepEqual(await read("end whole", 158, 60, SWITCH), whole);
    assert.deepEqual(await read("end 1px past", 159, 60, SWITCH), cut);
    // A box of the floor's own size is not probed: 1px over the foot by rounding, it is measured and passes as before.
    assert.deepEqual(await read("full size", 60, 157, "width:44px;height:44px"), whole);
    // And one that is too small, all of it in sight, is said, at the foot as in the middle.
    const small = ['button.s ("short") is 40x24px (needs 44x44)'];
    assert.deepEqual(await read("short", 60, 60, SWITCH), { said: small, measured: 1, cut: 0 });
    assert.deepEqual(await read("short", 60, 166, SWITCH), { said: small, measured: 1, cut: 0 });
  } finally {
    await p.close();
  }
});

// A scroller with a border (the wiki editor's preview, .wk .wk-pv) clips inside it: read to the border box, a good target
// at rest against the border had its probe land on the border and was said as 40x24. Each side's border its own width,
// so each is held to its own side, at every quarter px from 1px inside the edge to 2px past it.
test("a tap area at the edge of a scroller with a border is held to the inside of the border, each side; a short one is still said", BROWSER, async () => {
  const p = await page(390, 844);
  const [T, R, B, L] = [4, 3, 2, 1];
  const inner = { w: 200 - L - R, h: 200 - T - B };
  const style = "<style>.t::before{content:'';position:absolute;inset:-10px -2px}</style>";
  /** One 40x24 target in a bordered 200px square scroller, its box at `x`, `y` inside the border: what a finger's read says, a cut one by what it stands in. */
  const read = async (name, x, y, size = "width:40px;height:24px") => {
    await p.measure(`${style}<div class="edge" style="position:absolute;left:20px;top:20px;box-sizing:border-box;width:200px;height:200px;overflow:auto;scrollbar-width:none;border:solid #888;border-width:${T}px ${R}px ${B}px ${L}px"><div style="position:relative;width:400px;height:400px"><button type="button" class="${name === "short" ? "s" : "t"}" aria-label="${name}" style="position:absolute;left:${x}px;top:${y}px;${size};display:block;padding:0;border:0;background:#fff;color:#000"></button></div></div>`);
    const { issues, taps } = await p.run(FLOORS_EXPR(true));
    return { said: issues.filter((i) => i.rule === "touch-target").map((i) => i.detail), measured: taps.measured.length, cut: taps.cut.filter((c) => /\bedge\b/.test(c.within)).length };
  };
  const whole = { said: [], measured: 1, cut: 0 };
  const cut = { said: [], measured: 0, cut: 1 };
  try {
    for (let past = -1; past <= 2; past += 0.25) {
      // 1px of rounding is let by at the top and start, where the probe is then the first px inside the border; at the
      // foot and end a probe 1px past is on the border, so the area is cut there.
      assert.deepEqual(await read("top", 60, 10 - past), past <= 1 ? whole : cut, `top, ${past}px past`);
      assert.deepEqual(await read("start", 2 - past, 60), past <= 1 ? whole : cut, `start, ${past}px past`);
      assert.deepEqual(await read("foot", 60, inner.h - 34 + past), past < 1 ? whole : cut, `foot, ${past}px past`);
      assert.deepEqual(await read("end", inner.w - 42 + past, 60), past < 1 ? whole : cut, `end, ${past}px past`);
    }
    assert.deepEqual(await read("full size", 60, inner.h - 43, "width:44px;height:44px"), whole);
    const small = { said: ['button.s ("short") is 40x24px (needs 44x44)'], measured: 1, cut: 0 };
    assert.deepEqual(await read("short", 60, 60), small);
    assert.deepEqual(await read("short", 60, inner.h - 34), small);
  } finally {
    await p.close();
  }
});

// Inbox + update + offline [834x1112 finger paper]: scrolling the Inbox until its header left the screen made
// SyncChromeHost's scroll handler mount the offline bar fixed to the foot on its next frame, fading in over .2s, and the
// walk read it 60ms after the scroll, mid-fade: its words at 2.37:1 and its Try again at 3.22:1 on Paper. Every step
// is read at rest now (settleAnimations), and neither a spinner, which never ends, nor a rail's scroll-driven fade (the
// phone rail's rail-fade), which ends only at its scroller's end, holds the read.
test("the scroll walk reads a step at rest: a bar a scroll mounts fading in is measured once in, and a spinner never holds it", BROWSER, async () => {
  const p = await page(834, 1112);
  try {
    const css =
      "html,body{margin:0;padding:0;font:13px/16px sans-serif;background:#F4F4F1;color:#121311}" +
      "@keyframes isg-in{from{opacity:0}}@keyframes spin{to{transform:rotate(360deg)}}@keyframes rail-fade{from{opacity:.99}to{opacity:1}}" +
      // As sidebar-ux.css's phone rail: a fade bound to the rail's own sideways scroll.
      ".tl{display:flex;width:300px;height:40px;overflow-x:auto;animation:rail-fade linear both;animation-timeline:scroll(self inline)}.tl>i{flex:none;height:40px}" +
      ".main.akn{position:fixed;inset:0;overflow-y:auto;background:#F4F4F1}" +
      ".mh{display:flex;align-items:center;gap:12px;height:56px;padding:0 16px}.mh h1{margin:0;font-size:20px;line-height:24px}" +
      ".spin{width:16px;height:16px;box-sizing:border-box;border:2px solid #121311;border-right-color:transparent;border-radius:50%;animation:spin 1s linear infinite}" +
      ".rows{height:3200px;padding:16px}" +
      ".sy-off.sy-fix{position:fixed;left:16px;right:16px;bottom:16px;display:flex;align-items:center;justify-content:space-between;padding:8px 12px;background:#F4F4F1;color:#121311;border:1px solid #121311;border-radius:12px;animation:isg-in .25s ease-out}" +
      ".btn.sy-offb{min-width:44px;min-height:44px;padding:0 14px;font:inherit;background:#F4F4F1;color:#121311;border:1px solid #121311;border-radius:10px}";
    const html = '<div class="main akn"><header class="mh"><h1>Inbox</h1><span class="spin"></span></header><div class="tl fits"><i style="width:100px"></i></div><div class="tl over"><i style="width:900px"></i></div><div class="rows">Nothing waiting</div></div>';
    // As SyncChromeHost: the scroll queues a frame that measures, and once the header is off screen mounts the bar fixed
    // to the foot (fading in), which queues one more frame of its own (markOffFoot).
    const host = `(() => {
      const host = document.querySelector('.main.akn'), mh = host.querySelector('.mh');
      window.__bar = { mounted: 0, foot: 0 };
      host.addEventListener('scroll', () => requestAnimationFrame(() => {
        if (mh.getBoundingClientRect().bottom > 0 || document.querySelector('.sy-off.sy-fix')) return;
        const bar = document.createElement('div');
        bar.className = 'sy-off sy-fix';
        bar.innerHTML = '<span class="sy-offw">Offline</span><button class="btn sy-offb">Try again</button>';
        document.body.append(bar);
        window.__bar.mounted++;
        requestAnimationFrame(() => { bar.dataset.foot = '1'; window.__bar.foot++; });
      }));
      return true;
    })()`;
    await p.run(`(() => { location.hash = "#/inbox"; document.head.innerHTML = ${JSON.stringify(`<style>${css}</style>`)}; document.body.innerHTML = ${JSON.stringify(html)}; return true; })()`);
    await p.run(host);
    const spinning = "document.querySelector('.spin').getAnimations().map((a) => a.playState).join()";
    assert.equal(await p.run(spinning), "running");
    // Both rails' fades are live, bound to their scroll (a rail that fits running but never started), not unsupported.
    assert.deepEqual(await p.run("[...document.querySelectorAll('.tl')].map((e) => e.getAnimations().map((a) => a.playState + (a.timeline === document.timeline ? ' doc' : ' scroll')).join())"), ["running scroll", "running scroll"]);
    // A spinner and the rails' fades are at rest at once; a finite animation that will not end is let go at the 3s bound.
    let t = Date.now();
    assert.equal(await settleAnimations({ run: p.run }), true);
    assert.ok(Date.now() - t < 1000, `a spinner or a rail's scroll-driven fade held settleAnimations ${Date.now() - t}ms`);
    await p.run("(document.querySelector('.rows').animate([{ opacity: 1 }, { opacity: 1 }], 10000), true)");
    t = Date.now();
    assert.equal(await settleAnimations({ run: p.run }), false, "an animation outlasting the bound is let go");
    const bound = Date.now() - t;
    assert.ok(bound >= 2900 && bound < 4500, `let go after ${bound}ms, not at the 3s bound`);
    await p.run("(document.querySelector('.rows').getAnimations().forEach((a) => a.cancel()), true)");
    // A page that cannot answer is null, never a throw.
    assert.equal(await settleAnimations({ run: async () => { throw new Error("Target closed"); } }), null);
    // The scroll and the wait in one go, no sleep between: the wait's first frames let the scroll's queued frame mount
    // the bar (and its own frame run), and the bar is waited out to fully in. Then put back as it was for the walk.
    assert.equal(await settleAnimations({ run: (e) => p.run(`(document.querySelector('.main.akn').scrollTop = 900, ${e})`) }), true);
    assert.deepEqual(await p.run("(() => { const b = document.querySelector('.sy-off.sy-fix'); return b && { ...window.__bar, opacity: getComputedStyle(b).opacity }; })()"), { mounted: 1, foot: 1, opacity: "1" });
    await p.run("(document.querySelector('.sy-off.sy-fix').remove(), document.querySelector('.main.akn').scrollTop = 0, true)");
    await p.run("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))");
    await p.run("(window.__bar = { mounted: 0, foot: 0 }, true)");

    assert.equal(await p.run("!!document.querySelector('.sy-off')"), false, "no bar before the walk scrolls");
    const findings = [];
    t = Date.now();
    await auditView({ run: p.run, shot: async () => {} }, "Inbox + update + offline", "834x1112", findings, null, { hash: /^#\/inbox$/, el: ".main.akn .mh h1", text: /^Inbox$/ });
    const took = Date.now() - t;
    assert.deepEqual(findings.filter((f) => f.rule === "missing-view"), []);
    assert.deepEqual(findings.filter((f) => f.rule === "contrast"), [], "the bar's words and Try again are read once faded in, not mid-fade");
    // The walk's scroll mounted the bar, it and its follow-up frame ran, and it is all the way in.
    assert.deepEqual(await p.run("(() => { const b = document.querySelector('.sy-off.sy-fix'); return b && { ...window.__bar, opacity: getComputedStyle(b).opacity, running: b.getAnimations().filter((a) => a.playState === 'running').length }; })()"), { mounted: 1, foot: 1, opacity: "1", running: 0 });
    // The spinner and the rails' fades ran through the whole walk and never held a step to the 3s bound.
    assert.equal(await p.run(spinning), "running");
    assert.ok(took < 3500, `auditView took ${took}ms: a step waited on the spinner or a rail's fade`);
  } finally {
    await p.close();
  }
});

// Inbox + update + offline [834x1112 finger paper] again, 4.40:1 on main after the scroll walk read at rest: the bar
// SyncChromeHost fixes to the foot can also be mounted by a measure that is not the scroll's own frame (its 250 and 800ms
// timers, a resize), after settleAnimations has returned, and the step's read then caught it fading in. A read that
// something started under (MOVES_EXPR) is taken again at rest; the bar is measured all the way in, at its own colours.
// The fade is 2s, linear, and starts 0.4s in (a negative delay): the bar is drawn at 0.2 the moment it mounts, so the
// read it mounts under measures it mid-fade (never at 0, which the floors skip as not drawn), and only taking that read
// again at rest keeps its words from being said.
test("the scroll walk takes a read again at rest when a bar mounts fading in while it is read", BROWSER, async () => {
  const p = await page(834, 1112);
  try {
    const css =
      "html,body{margin:0;padding:0;font:13px/16px sans-serif;background:#F4F4F1;color:#121311}@keyframes isg-in{from{opacity:0}}" +
      ".main.akn{position:fixed;inset:0;overflow-y:auto;background:#F4F4F1}.mh{height:56px;padding:0 16px}.mh h1{margin:0;font-size:20px;line-height:24px}.rows{height:3200px;padding:16px}" +
      ".sy-off.sy-fix{position:fixed;left:16px;right:16px;bottom:16px;display:flex;align-items:center;justify-content:space-between;padding:8px 12px;background:#E7E7E2;color:#121311;animation:isg-in 2s linear -.4s}" +
      ".btn.sy-offb{min-width:44px;min-height:44px;padding:0 14px;font:inherit;background:#E7E7E2;color:#121311;border:1px solid #121311;border-radius:10px}";
    const html = '<div class="main akn"><header class="mh"><h1>Inbox</h1></header><div class="rows">Nothing waiting</div></div>';
    await p.run(`(() => { location.hash = "#/inbox"; document.head.innerHTML = ${JSON.stringify(`<style>${css}</style>`)}; document.body.innerHTML = ${JSON.stringify(html)}; return true; })()`);
    // As a late measure: once the header is off screen, the bar mounts the next time the page is asked anything about
    // what moves, so it is fading in while the step is read, never before the walk's settle.
    await p.run(`(() => {
      window.__bar = { mounted: 0 };
      window.__lateMount = () => {
        if (window.__bar.mounted || document.querySelector('.mh').getBoundingClientRect().bottom > 0) return;
        const bar = document.createElement('div');
        bar.className = 'sy-off sy-fix';
        bar.innerHTML = '<span class="sy-offw">Offline</span><button class="btn sy-offb">Try again</button>';
        document.body.append(bar);
        window.__bar.mounted++;
      };
      return true;
    })()`);
    // What MOVES_EXPR says: a count of what started, and whether a finite animation runs.
    const still = await p.run(MOVES_EXPR);
    assert.deepEqual(still, { n: still.n, running: false });
    // Each read of the floors (where contrast is measured) notes the bar's opacity as that read sees it.
    const floors = new Set([FLOORS_EXPR(false), FLOORS_EXPR(true)]);
    const seen = "(window.__reads ??= []).push(document.querySelector('.sy-off.sy-fix') ? Number(getComputedStyle(document.querySelector('.sy-off.sy-fix')).opacity) : null)";
    const run = (e) => p.run(e === MOVES_EXPR ? `(window.__lateMount(), ${e})` : floors.has(e) ? `(${seen}, ${e})` : e);
    const findings = [];
    await auditView({ run, shot: async () => {} }, "Inbox + update + offline", "834x1112", findings, null, { hash: /^#\/inbox$/, el: ".main.akn .mh h1", text: /^Inbox$/ });
    assert.equal(await p.run("window.__bar.mounted"), 1, "the bar mounted while a step was read");
    assert.deepEqual(findings.filter((f) => f.rule === "missing-view"), []);
    assert.deepEqual(findings.filter((f) => f.rule === "contrast"), [], "Offline and Try again measured all the way in, not mid-fade");
    // A read did meet the bar mid-fade, and the read that stood was taken with it all the way in.
    const reads = (await p.run("window.__reads")).filter((o) => o !== null);
    assert.ok(reads.some((o) => o > 0 && o < 1), `a read met the bar mid-fade: ${JSON.stringify(reads)}`);
    assert.equal(reads.at(-1), 1, `the last read met it all the way in: ${JSON.stringify(reads)}`);
    const moved = await p.run(MOVES_EXPR);
    assert.ok(moved.n > still.n, `the bar's fade was counted as a start (${still.n} -> ${moved.n})`);
    assert.equal(moved.running, false);
    assert.equal(await p.run("getComputedStyle(document.querySelector('.sy-off.sy-fix')).opacity"), "1");
  } finally {
    await p.close();
  }
});

// The capsules' WebGL paints nothing under the lint (a software Chrome naming a GPU held the page seconds a frame, and
// New project's Create was read mid-fade): only a context asked for with failIfMajorPerformanceCaveat, however often it
// is said, and nothing else's draw. Stand-in contexts, so it holds in a Chrome with no WebGL at all.
test("STILL_CAPSULES: a capsule's context draws nothing, any other draws as it did, said twice or once", BROWSER, async () => {
  const p = await page();
  try {
    assert.deepEqual(
      await p.run(`(() => {
        const P = WebGL2RenderingContext.prototype, drew = [];
        P.drawArrays = function (...a) { drew.push([this.who, ...a]); return 'drawn'; };
        const made = (who, attrs) => Object.assign(Object.create(P), { who, getContextAttributes: () => attrs });
        const said = [${STILL_CAPSULES}, ${STILL_CAPSULES}];
        const gave = [made('capsule', { failIfMajorPerformanceCaveat: true }), made('pal', { failIfMajorPerformanceCaveat: false }), made('lost', null)].map((gl) => gl.drawArrays(4, 0, 3) ?? null);
        return { said, gave, drew };
      })()`),
      { said: [true, false], gave: [null, "drawn", "drawn"], drew: [["pal", 4, 0, 3], ["lost", 4, 0, 3]] },
    );
  } finally {
    await p.close();
  }
});

// The app's side of it: of all of src/, only the capsules' engine asks for such a context. three.js names the flag too
// (false unless its caller asks, and no caller does: it would be named here). Another file here would be stilled unseen.
test("STILL_CAPSULES: the capsules' engine is the only place in src/ that asks for failIfMajorPerformanceCaveat", () => {
  const src = join(here, "..", "src");
  const text = (f) => readFileSync(join(src, f), "utf8");
  const code = readdirSync(src, { recursive: true }).map((f) => f.replaceAll("\\", "/")).filter((f) => /\.[cm]?[jt]sx?$/.test(f));
  assert.deepEqual(code.filter((f) => text(f).includes("failIfMajorPerformanceCaveat")).sort(), ["board/pillPal/vendor/three.module.js", "craft/engine.ts"]);
  assert.match(text("board/pillPal/vendor/three.module.js"), /\bfailIfMajorPerformanceCaveat = false,/);
  assert.match(text("craft/engine.ts"), /getContext\("webgl2", \{[^}]*failIfMajorPerformanceCaveat: !SOFT/);
  assert.match(text("craft/engine.ts"), /gl\.drawArrays\(/);
});

// newProjectViews itself, on a stand-in for the sheet with the parts it opens: its ring check fires on every view when
// the ring is gone or 0px tall, and says nothing with the ring whole or with capsules off.
test("New project's ring check fires when capsules are on and the ring is missing or 0px tall", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const walk = async (ring, capsules = true) => {
      const sheet = `${ring}<input class="np-name"><button class="np-tile">Icon</button><div class="np-fold"><button class="u-fold-t" aria-expanded="false">Team</button></div><button class="u-sheet-x">Close</button>`;
      await p.run(`(() => {
        location.hash = '#/';
        document.documentElement.dataset.mode = 'ink';
        document.documentElement.toggleAttribute('data-capsule', ${capsules});
        document.body.innerHTML = '<div class="col"></div><div class="rail"><button class="npr">New project</button></div>';
        window.__pill = { go() {} };
        const add = (cls, html) => { const d = document.createElement('div'); d.className = cls; d.innerHTML = html; document.body.append(d); return d; };
        document.querySelector('.npr').onclick = () => {
          const s = add('u-sheet np-sh', ${JSON.stringify(sheet)});
          s.querySelector('.np-tile').onclick = () => add('np-ik top', '<button class="ikc">a</button><button class="ikc">b</button><button class="ikc">c</button>');
          // Its roles are there only once its team is opened, as the sheet's own are.
          s.querySelector('.u-fold-t').onclick = (e) => {
            e.currentTarget.setAttribute('aria-expanded', 'true');
            e.currentTarget.insertAdjacentHTML('afterend', '<div class="np-role" data-role="hive"><button class="u-mp-chip">Model</button></div><div class="np-role"></div>');
            s.querySelector('.u-mp-chip').onclick = () => add('u-mp top', '<input class="u-mp-in">');
          };
          s.querySelector('.u-sheet-x').onclick = () => s.remove();
        };
        return true;
      })()`);
      const app = {
        // Whether this Chrome gives a capsule its WebGL is the machine's: answered yes, so the check is on.
        run: (e) => (e.includes("WEBGL_lose_context") ? Promise.resolve(true) : p.run(e)),
        until: async (e, ms = 10_000) => {
          for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 50))) if (await p.run(e).catch(() => null)) return true;
          throw new Error(`not in time: ${e}`);
        },
        send: async (method, { type, key } = {}) => {
          if (method === "Page.reload") await p.run("delete window.__lintBefore");
          else if (type === "keyDown" && key === "Escape") await p.run("document.querySelector('.top')?.remove()");
        },
        shot: async () => {},
      };
      const findings = [];
      assert.equal(await newProjectViews(app, "1440x900", findings, null), 5, "all five views audited");
      return findings.filter((f) => f.rule === "missing-view");
    };
    const said = ["just opened", "its team open", "named", "its icon picker", "Hive's model picker"].map((what) => ({ view: `New project, ${what} [1440x900 ink]`, rule: "missing-view", detail: "capsules are on, and the sheet has no ring" }));
    assert.deepEqual(await walk('<div class="cft-ring" style="height:272px"></div>'), [], "a whole ring");
    assert.deepEqual(await walk(""), said, "no ring");
    assert.deepEqual(await walk('<div class="cft-ring" style="height:0"></div>'), said, "a ring 0px tall");
    assert.deepEqual(await walk("", false), [], "capsules off: none asked for");
  } finally {
    await p.close();
  }
});

test("uux-spacing-rhythm: even gaps, an even pinned divider and aligned fold rows are not said, each precondition counted", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const row = (name, style = "") => `<li style="display:block;margin:0;padding:0;${style}"><button class="row" style="display:flex;align-items:center;margin:0;padding:0;border:0;height:30px;line-height:16px;box-sizing:border-box"><span class="one">${name}</span></button></li>`;
    const list = (rows) => `<ul style="display:block;margin:0;padding:0;list-style:none">${rows}</ul>`;
    const fold = (gap, open = false) => `<div class="tfl" style="margin:${gap}px 0 0"><h4 style="margin:0"><button class="fh" aria-expanded="${open}" style="display:block;margin:0;padding:0;border:0"><span>Settled</span><span class="rc">2</span></button></h4>${open ? list(row("s")) : ""}</div>`;
    const found = await p.measure(
      `<nav class="col" style="width:240px">` +
        `<section aria-label="Outcomes">${list(row("a"))}${fold(10, true)}</section>` +
        `<section aria-label="Discussions">${list(row("p", "position:relative").replace("</button>", '</button><span class="pin-rule" style="position:absolute;left:0;right:0;bottom:-1px;height:1px;background:#888"></span>') + row("q"))}</section>` +
        `${fold(12)}</nav>`,
    );
    assert.deepEqual(keysOf(found, "uux-spacing-rhythm"), []);
    // Each precondition met, and so counted: two Settled folds, a divider between two rows, an open fold.
    assert.deepEqual(await p.run("window.__lintUuxCover"), { "settled-gap": true, "pin-rule": true, "open-fold": true });
    // The same with the gaps 10px and 30px: said once for the column.
    const uneven = await p.measure(`<nav class="col side" style="width:240px"><section aria-label="Outcomes">${list(row("a"))}${fold(10)}</section><section aria-label="Discussions">${list(row("p"))}</section>${fold(30)}</nav>`);
    assert.deepEqual(keysOf(uneven, "uux-spacing-rhythm"), ["settled-gap:nav.col.side"]);
    assert.match(uneven.find((f) => f.rule === "uux-spacing-rhythm").detail, /Outcomes 10px, Discussions 30px/);
    assert.deepEqual(await p.run("window.__lintUuxCover"), { "settled-gap": true, "pin-rule": false, "open-fold": false }, "nothing pinned, no fold open: not counted");
    // A Snoozed fold (20px tall) between Discussions' list and its Settled fold: the gap is the list's to the first fold
    // under it, never the Snoozed head's height. 10px and 10px: even, not said; Snoozed 30px down: said, as Discussions.
    const snoozed = (gap) => `<div class="tfl" style="margin:${gap}px 0 0"><h4 style="margin:0"><button class="fh" aria-expanded="false" style="display:block;margin:0;padding:0;border:0;height:20px">Snoozed<span class="rc">1</span></button></h4></div>`;
    const halves = (gap) => `<nav class="col side" style="width:240px"><section aria-label="Outcomes">${list(row("a"))}${fold(10)}</section><section aria-label="Discussions">${list(row("p"))}</section>${snoozed(gap)}${fold(10)}</nav>`;
    const past = await p.measure(halves(10));
    assert.deepEqual(keysOf(past, "uux-spacing-rhythm"), [], "a fold between is not gap");
    assert.equal((await p.run("window.__lintUuxCover"))["settled-gap"], true, "and the two Settled folds were measured");
    const far = await p.measure(halves(30));
    assert.deepEqual(keysOf(far, "uux-spacing-rhythm"), ["settled-gap:nav.col.side"]);
    assert.match(far.find((f) => f.rule === "uux-spacing-rhythm").detail, /Outcomes 10px, Discussions 30px/);
    // None of the preconditions on a page: nothing counted.
    await p.measure('<nav class="col"><ul><li><button class="row"><span class="one">a</span></button></li></ul></nav>');
    assert.deepEqual(await p.run("window.__lintUuxCover"), { "settled-gap": false, "pin-rule": false, "open-fold": false });
  } finally {
    await p.close();
  }
});

test("uux-glossary: every retired name in any case said once by its longest phrase; code, messages, hidden, undrawn and Node.js words not", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const found = await p.measure(
      '<h3 class="ls-h">Node on this machine</h3><button class="btn">Add node</button><span class="ags-st">Needs you</span>' +
        '<p class="hint">Open a Sidebar page or two</p><h1 class="pgh-t">Agent discussions</h1><span class="n">Nodes</span><span class="n2">One Node left</span>' +
        // Lower case and as a label too: the Move hub page's words, Add node's, a machine's label.
        '<span class="ex">Existing node</span><span class="paired">3 nodes paired</span><p class="stays">The node stays on it.</p><button class="add">Add nodes</button>' +
        '<span class="label">Node: Studio server</span><p class="our">our nodes</p>' +
        // Not: code, a message, a document, hidden or for no eye, a closed <details>' body, an <option>, and Node.js,
        // node_modules, node:fs, pill-node, a .node addon, Node-RED, Node/x.
        '<code>Nodes</code><div class="msgs"><p>Add node</p></div><div class="md"><p>Needs you</p></div><p style="display:none">Nodes</p>' +
        '<p aria-hidden="true">Nodes</p><span class="sr">Nodes</span><details><summary>More</summary><p class="shut">Nodes</p></details>' +
        '<select><option>Nodes</option><option>Add node</option></select><p class="box"><span class="flat" style="display:contents">Needs you</span></p>' +
        '<p class="ok">Node.js 24, node_modules, node:fs, pill-node, a .node addon, Node-RED, Node/x</p>',
    );
    assert.deepEqual(keysOf(found, "uux-glossary"), [
      "add-node:button.add",
      "add-node:button.btn",
      "agent-discussions:h1.pgh-t",
      "needs-you:span.ags-st",
      "needs-you:span.flat",
      "node-on-this-machine:h3.ls-h",
      "node:p.our",
      "node:p.stays",
      "node:span.ex",
      "node:span.label",
      "node:span.n",
      "node:span.n2",
      "node:span.paired",
      "sidebar-page:p.hint",
    ]);
  } finally {
    await p.close();
  }
});

test("uux-cross-surface-dedup: Dock rows only on a phone and only the global ones in a project; the live status said once", BROWSER, async () => {
  const p = await page(390, 844);
  try {
    const dock = '<nav class="u-dock" style="position:fixed;left:0;right:0;bottom:0;height:56px"><button>Home</button></nav>';
    // Beside the nav rows: a thread named Inbox, and outcomes named Usage and Files (open and settled), never nav.
    const rows = (names) => `<nav class="col">${names.map((n) => `<button class="row" style="display:block"><span class="one">${n}</span></button>`).join("")}<ul><li class="trw"><button class="row"><span class="one">Inbox</span></button></li></ul><ol><li class="og cpw"><button class="row"><span class="one">Usage</span></button></li><li class="cpw"><button class="row"><span class="one">Settings</span></button></li></ol></nav>`;
    const names = ["Inbox", "Routines", "Files", "Terminal", "Wiki", "Roles"];
    assert.deepEqual(keysOf(await p.measure(dock + rows(names)), "uux-cross-surface-dedup"), ["dock-nav:files@nav.col", "dock-nav:inbox@nav.col", "dock-nav:routines@nav.col", "dock-nav:terminal@nav.col"]);
    assert.deepEqual(keysOf(await p.measure(dock + rows(names), "#/p/prj_1"), "uux-cross-surface-dedup"), ["dock-nav:files@nav.col", "dock-nav:inbox@nav.col", "dock-nav:terminal@nav.col"], "a project's own Routines, Wiki and Roles stay");
    // No Dock: the page's root says so, or none is drawn.
    await p.run("(document.documentElement.dataset.uDock = 'off', true)");
    assert.deepEqual(keysOf(await p.run(UUX_EXPR), "uux-cross-surface-dedup"), []);
    assert.deepEqual(keysOf(await p.measure(rows(names)), "uux-cross-surface-dedup"), []);
    // The live status: in the stream and on the band (said); a quiet band, or the band let go of (not).
    const th = (live, desk, extra = "") => `<div class="th"><div class="msgs">${live}</div><div class="desk" data-desk="${desk}"><div class="desk-band"><p class="desk-st">Reading files</p>${extra}</div></div></div>`;
    assert.deepEqual(keysOf(await p.measure(th('<div class="live in"><p class="tk">Thinking</p></div>', "tool")), "uux-cross-surface-dedup"), ["duplicate-live-status"]);
    assert.deepEqual(keysOf(await p.measure(th('<div class="live in"><p class="tk">Thinking</p></div>', "done")), "uux-cross-surface-dedup"), []);
    assert.deepEqual(keysOf(await p.measure(th('<div class="live in"><p class="tk">Thinking</p></div>', "thinking", '<button class="ib desk-dn">v</button>')), "uux-cross-surface-dedup"), []);
    // Wider than a phone, the column's rows are the only nav: none said.
    await p.size(1024, 800);
    assert.deepEqual(keysOf(await p.measure(dock + rows(names)), "uux-cross-surface-dedup"), []);
  } finally {
    await p.close();
  }
});

// ------------------------------------------------------------------ the scraping suites' reading
// As the eight suites that scrape them out of the file's text read them: ask-comment-attachments-browser,
// ask-phone-bar-foot, ask-rich-attachments, asks-unseen-rewrite, asks-v2-file-upload, asks-v2-focus, copy-and-fork-live
// and peer-consult-cards. (message-actions-geometry imports AUDIT_EXPR and FLOORS_EXPR from the module instead.)
function scraped() {
  const src = readFileSync(LINT, "utf8");
  const body = (start) => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf("})()`;", from) + 4;
    assert.ok(to > from, `layout-lint.mjs ends ${start}`);
    return src.slice(from, to);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  assert.equal(src.split("const AUDIT_EXPR = `").length, 2, "one AUDIT_EXPR");
  assert.equal(src.split("const FLOORS_EXPR = (phone) => `").length, 2, "one FLOORS_EXPR");
  assert.equal(audit, AUDIT_EXPR);
  assert.equal(floors(true), FLOORS_EXPR(true));
  assert.equal(floors(false), FLOORS_EXPR(false));
  for (const e of [audit, floors(true)]) assert.doesNotMatch(e, /uux-/, "the scraped expressions are held at [] with no baseline: no UUX rule in them");
  return { audit, floors };
}

test("AUDIT_EXPR and FLOORS_EXPR read out of layout-lint.mjs as the eight scraping suites read them, and hold no UUX rule", () => {
  scraped();
});

test("the scraped AUDIT_EXPR and FLOORS_EXPR still run in a page and hold a plain one at []", BROWSER, async () => {
  const { audit, floors } = scraped();
  const p = await page(1440, 900);
  try {
    await p.run("(document.body.innerHTML = '<main class=\"main\"><p style=\"color:#000;background:#fff\">Words</p></main>', true)");
    assert.deepEqual(await p.run(audit), []);
    const f = await p.run(floors(true));
    assert.deepEqual(f.issues, []);
    assert.ok(Array.isArray(f.taps.measured) && Array.isArray(f.taps.cut));
  } finally {
    await p.close();
  }
});

test("card-head-alignment: a card's icon and chevron beside its title's first line, however many it has, on a phone and wider; each fault said", BROWSER, async () => {
  const p = await page(390, 844);
  /** A card's head whose title is two lines of 20px, its icon and chevron `icon` and `chev` px down from the title's top. */
  const card = (icon, chev, more = "") => {
    const at = (x, y, w, h) => `position:absolute;left:${x}px;top:${y}px;width:${w}px;height:${h}px;${more}`;
    return `<main class="main"><details open class="um-int-card"><summary class="ue-card-h" style="display:block;position:relative;height:60px"><svg class="ue-card-i" style="${at(0, icon, 16, 16)}"></svg><span class="ue-card-t" style="position:absolute;left:24px;top:6px;width:200px;height:40px;line-height:20px">Let Atlas use a name on two lines</span><svg class="ue-chev" style="${at(240, chev, 14, 14)}"></svg></summary></details></main>`;
  };
  const faults = async (html, frame = "phone") => {
    await p.run(`(document.documentElement.dataset.uAt = ${JSON.stringify(frame)}, document.body.innerHTML = ${JSON.stringify(html)}, true)`);
    return (await p.run(AUDIT_EXPR)).filter((f) => f.rule === "card-head-alignment").map((f) => f.detail.replace(/^.*: its /, ""));
  };
  try {
    assert.deepEqual(await faults(card(8, 9)), [], "both on the first line");
    assert.deepEqual(await faults(card(18, 19)), ["icon stands 10px off its title's first line", "chevron stands 10px off its title's first line"], "level with the middle of two lines");
    assert.deepEqual(await faults(card(-14, 9)), ["icon stands -22px off its title's first line"], "on a line of its own over it");
    assert.deepEqual(await faults(card(8, 9).replace("left:240px", "left:100px")), ["chevron is not beside its title"], "drawn over it");
    assert.deepEqual(await faults(card(8, 9), "desk"), [], "wider, the same");
    assert.deepEqual(await faults(card(18, 19), "desk"), ["icon stands 10px off its title's first line", "chevron stands 10px off its title's first line"]);
  } finally {
    await p.close();
  }
});

// ------------------------------------------------------------------ the trails (CRUMBS_EXPR)
test("crumb-target, crumb-line, crumb-edge, crumb-title, crumb-current, header-back: a good trail has none; each fault is caught, alone", BROWSER, async () => {
  const p = await page(1440, 900);
  // The trail as kit/crumbs.css lays it out, by hand: one crumb a box, its chevron in it, then the title's row and a tool.
  const crumb = (word, { h = 24, w = "", x = "" } = {}) => `<li style="display:flex${x}"><a class="u-cr-a" href="#/" style="display:inline-flex;align-items:center;height:${h}px;min-width:${w || 0}px"><span class="u-cr-g"><span class="u-cr-l">${word}</span></span><svg width="16" height="16"></svg></a></li>`;
  const head = ({ items = crumb("Pill") + crumb("Step 1"), list = "display:flex", nav = "", title = "0", tool = "", tag = "header" } = {}) =>
    `<div class="app"><main class="main" style="position:absolute;inset:0;background:#fff;color:#000"><${tag} ${tag === "header" ? "" : "data-trail-host"} style="position:relative;padding:8px 16px;width:600px;box-sizing:border-box"><nav class="u-cr" data-shape="stacked" style="${nav}"><ol style="${list};margin:0;padding:0;list-style:none">${items}</ol></nav><h1 aria-current="page" style="margin:0;margin-left:${title}px;font:600 18px/26px sans-serif">The title</h1>${tool}</${tag}></main></div>`;
  const found = async (html, finger = false) => {
    await p.run(`(document.body.innerHTML = ${JSON.stringify(html)}, true)`);
    return [...new Set((await p.run(CRUMBS_EXPR(finger))).map((f) => f.rule))];
  };
  const finger = { items: crumb("Pill", { h: 44, w: 44 }) + crumb("Step 1", { h: 44, w: 44 }) };
  try {
    assert.deepEqual(await found(head()), []);
    assert.deepEqual(await found(head(finger), true), []);
    assert.deepEqual(await found(head({ tag: "div" })), [], "a host that is no header");
    assert.deepEqual(await found(`<div class="app"><main class="main"><header><h1>Home</h1></header></main></div>`), [], "no trail at all");
    // Targets.
    assert.deepEqual(await found(head({ items: crumb("Pill", { h: 20 }) })), ["crumb-target"]);
    assert.deepEqual(await found(head(), true), ["crumb-target"], "a mouse's crumb under a finger");
    assert.deepEqual(await found(head({ items: crumb("QA", { h: 44 }) }), true), ["crumb-target"], "a short name, not widened");
    // Its line.
    assert.deepEqual(await found(head({ items: crumb("Pill") + crumb("Step 1"), list: "display:block" })), ["crumb-line"], "two lines");
    assert.deepEqual(await found(head({ items: crumb("Pill", { w: 700 }) })), ["crumb-line"], "past its header");
    assert.deepEqual(await found(head({ tool: `<button style="position:absolute;left:30px;top:10px;width:32px;height:16px">More</button>` })), ["crumb-line"], "over a tool");
    // A title's words for a screen reader alone are drawn nowhere: over the trail or not, only those drawn count.
    const said = (words, cls) => `<div class="app"><main class="main" style="position:absolute;inset:0"><header style="position:relative;display:flex;gap:8px;padding:8px 16px;width:600px"><nav class="u-cr"><ol style="display:flex;margin:0;padding:0;list-style:none">${crumb("Pill")}</ol></nav><h1 aria-current="page" style="margin:0;font:600 18px/26px sans-serif">${words}<span class="${cls}" style="position:absolute;left:20px;top:12px">, Your wiki</span></h1></header></main></div>`;
    assert.deepEqual(await found(said("Wiki", "sr")), []);
    assert.deepEqual(await found(said("Wiki", "")), ["crumb-line"], "the same words, drawn");
    // Its edge.
    assert.deepEqual(await found(head({ title: "4" })), ["crumb-edge"], "the title off its line");
    assert.deepEqual(await found(head({ nav: "margin-left:-8px", title: "-8" })), ["crumb-edge"], "the ground too near the pane's edge");
    // Over an outcome's own head (`.mh`, no `<header>`): that head's edges and controls, never the whole pane's.
    const over = (w, extra = "") => `<div class="app"><main class="main" style="position:absolute;inset:0;padding:8px 16px"><nav class="u-cr" data-shape="stacked"><ol style="display:flex;margin:0;padding:0;list-style:none">${crumb("Pill", { w })}</ol></nav><div class="mh" style="width:500px"><h1 aria-current="page" style="margin:0;font:600 18px/26px sans-serif">The title</h1></div>${extra}</main></div>`;
    assert.deepEqual(await found(over(0, `<button style="position:absolute;left:16px;top:8px;width:20px;height:20px">In the list</button>`)), [], "a control of the pane, in no header");
    assert.deepEqual(await found(over(700)), ["crumb-line"], "past the head it stands over");
    // The title's room: whole where it is short, else 72px of it.
    const beside = (words, w, inner = words) => `<div class="app"><main class="main" style="position:absolute;inset:0"><header style="display:flex;gap:8px;padding:8px 16px;width:600px"><nav class="u-cr" data-shape="inline"><ol style="display:flex;margin:0;padding:0;list-style:none">${crumb("Pill")}</ol></nav><h1 aria-current="page" style="margin:0;width:${w}px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;font:600 18px/26px sans-serif">${inner}</h1></header></main></div>`;
    assert.deepEqual(await found(beside("Wiki", 24)), ["crumb-title"], "a short name cut");
    assert.deepEqual(await found(beside("Wiki", 60)), [], "the same, whole");
    assert.deepEqual(await found(beside("Terminal", 1)), [], "a title for a screen reader alone");
    assert.deepEqual(await found(beside("Pill Default copy", 0)), ["crumb-title"], "one squeezed to nothing");
    assert.deepEqual(await found(beside("How a trail is worked out", 120)), [], "a long one cut past 72px");
    const stem = `<span class="dlv-title-stem" style="display:inline-block;width:20px;overflow:hidden">Q4 budget</span><span>.xlsx</span>`;
    assert.deepEqual(await found(beside("", 200, stem)), ["crumb-title"], "a file's name, by its stem");
    // The title says it is the page its trail leads to; with no trail, none does.
    const mute = (html) => html.replace(' aria-current="page"', "");
    assert.deepEqual(await found(mute(head())), ["crumb-current"], "a title that does not say it");
    assert.deepEqual(await found(mute(over(0))), ["crumb-current"], "one in the head under its trail");
    const leaf = (say) => `<div class="app"><main class="main" style="position:absolute;inset:0;padding:8px 16px"><h1>Files</h1><div data-trail-host><nav class="u-cr"><ol style="display:flex;margin:0;padding:0;list-style:none">${crumb("Exports")}<li class="u-cr-leaf"><span${say}>Reviews</span></li></ol></nav></div></main></div>`;
    assert.deepEqual(await found(leaf(` aria-current="page"`)), [], "a path's last item");
    assert.deepEqual(await found(leaf("")), ["crumb-current"], "a path whose last item does not say it");
    assert.deepEqual(await found(`<div class="app"><main class="main"><header><h1 aria-current="page">Home</h1></header></main></div>`), ["crumb-current"], "said with no trail");
    // A back glyph.
    const back = (at, glyph = "i-back", label = "Back") => `<button aria-label="${label}" style="width:32px;height:32px"><svg width="16" height="16"><use href="#${glyph}"></use></svg></button>${at}`;
    assert.deepEqual(await found(`<div class="app"><main class="main"><header>${back("")}<h1>Home</h1></header></main></div>`), ["header-back"]);
    assert.deepEqual(await found(`<div class="app"><main class="main"><div class="akv-nav">${back("")}</div></main></div>`), ["header-back"], "an ask's row");
    const bar = (glyph, label) => `<div class="app"><main class="main"><header>${back("", glyph, label)}<h1>Home</h1></header></main></div>`;
    assert.deepEqual(await found(bar("bi-back")), ["header-back"], "the boards' own");
    assert.deepEqual(await found(bar("i-arrow-l")), ["header-back"], "a plain arrow");
    assert.deepEqual(await found(bar("i-arrow-l", "Previous")), [], "a gallery's step");
    assert.deepEqual(await found(`<div class="app"><main class="main"><header><span class="dlv-sibs">${back("")}</span></header><p>${back("")}</p></main></div>`), [], "a file bar's steps, and one in no header");
    assert.deepEqual(await found(`<div class="app"><header class="ofl-bar">${back("")}</header></div>`), [], "the setup guide's previous step");
  } finally {
    await p.close();
  }
});

test("overlapping-controls: the sidebar's header is no modal, so .main and the sidebar's column are read; a sheet laid over is the one surface", BROWSER, async () => {
  const p = await page(1440, 900);
  const at = (x, y, w) => `position:absolute;left:${x}px;top:${y}px;width:${w}px;height:32px`;
  // Two controls laid one over the other in .main and in the column, each pair its own surface's; the sidebar's
  // header (`.app > .sh`) shown beside them, as it is whenever the sidebar is open.
  const app = (over = "") =>
    `<div class="app"><header class="sh"><button style="${at(8, 8, 80)}">Back</button></header>` +
    `<nav class="col"><button style="${at(8, 100, 120)}">Inbox</button><button style="${at(20, 104, 120)}">Outcomes</button></nav>` +
    `<main class="main"><button style="${at(400, 100, 120)}">Send</button><button style="${at(412, 104, 120)}">Stop</button></main>${over}</div>`;
  const overlaps = async (html, then = "true") => {
    await p.run(`(document.body.innerHTML = ${JSON.stringify(html)}, ${then}, true)`);
    return (await p.run(AUDIT_EXPR)).filter((f) => f.rule === "overlapping-controls").map((f) => f.detail);
  };
  try {
    const open = await overlaps(app());
    assert.equal(open.length, 2, `one overlap in .main and one in the column, the header taken for no modal: ${JSON.stringify(open)}`);
    assert.ok(open.some((d) => /Send/.test(d) && /Stop/.test(d)), "the overlap in .main is said");
    assert.ok(open.some((d) => /Inbox/.test(d) && /Outcomes/.test(d)), "the overlap in the column is said");
    // A sheet laid over the page: what is under it is not its surface.
    const sheet = await overlaps(app(`<div class="sheet" style="${at(600, 300, 300)}"><button>Close</button></div>`));
    assert.deepEqual(sheet, [], "a sheet is the one surface read");
    // A control laid into the end padding another keeps clear for it (an Outcome's rank on its row) is no overlap;
    // one that reaches the other's words still is, and so is one its row is painted over.
    const row = (pad, rowStyle = "") =>
      `<div class="app"><nav class="col"><ol class="ord"><li class="og" style="position:relative;width:240px">` +
      `<button class="row" style="display:block;width:240px;height:32px;padding:0 ${pad}px 0 12px;${rowStyle}">Companion app v1</button>` +
      `<button class="ogh" style="position:absolute;right:8px;top:4px;width:40px;height:24px;padding:0">#1</button></li></ol></nav>` +
      `<main class="main"><p>Words</p></main></div>`;
    assert.deepEqual(await overlaps(row(52)), [], "a rank in its row's kept room is not said");
    const reached = await overlaps(row(12));
    assert.equal(reached.length, 1, `a rank over its row's words is said: ${JSON.stringify(reached)}`);
    const buried = await overlaps(row(52, "position:relative;z-index:1;background:#fff"));
    assert.equal(buried.length, 1, `a rank its row is painted over is said: ${JSON.stringify(buried)}`);
    // A named floating layer (Inspect's drawer, `.ab-insp`) laid over the page: what is under it is under it. Two
    // controls in the one layer still meet.
    const drawer = (inner) =>
      `<div class="app"><main class="main" style="position:relative;height:300px"><button style="${at(400, 100, 120)}">Reply</button>` +
      `<aside class="ab-insp" style="position:absolute;left:380px;top:80px;width:300px;height:200px;z-index:5;background:#fff">${inner}</aside></main></div>`;
    assert.deepEqual(await overlaps(drawer(`<button style="${at(10, 10, 120)}">Release</button>`)), [], "a control under a drawer is not said");
    const inDrawer = await overlaps(drawer(`<button style="${at(10, 10, 120)}">Release</button><button style="${at(20, 14, 120)}">Cancel</button>`));
    assert.equal(inDrawer.length, 1, `two controls in the drawer meeting are said: ${JSON.stringify(inDrawer)}`);
    // A popover shown in the top layer over the page: what is under it is under it.
    const pop =
      `<div class="app"><main class="main"><button style="${at(400, 100, 120)}">Reply</button>` +
      `<div id="lint-pop" popover="manual" style="position:fixed;inset:auto;left:380px;top:80px;width:300px;height:200px;margin:0;padding:0;border:0">` +
      `<button style="${at(20, 20, 120)}">Pick</button></div></main></div>`;
    assert.deepEqual(await overlaps(pop, "document.getElementById('lint-pop').showPopover()"), [], "a control under an open popover is not said");
    // Not a layer: a see-through positioned wrapper laid over a control, and two positioned groups whose controls meet.
    const wrapped = await overlaps(
      `<div class="app"><main class="main" style="position:relative;height:300px"><a href="#x" style="${at(400, 100, 120)}">Open</a>` +
        `<span style="position:absolute;left:0;top:0;z-index:1"><button style="${at(410, 104, 120)}">Stop</button></span></main></div>`,
    );
    assert.equal(wrapped.length, 1, `a control in a see-through positioned wrapper over another is said: ${JSON.stringify(wrapped)}`);
    const groups = await overlaps(
      `<div class="app"><main class="main" style="position:relative;height:300px">` +
        `<div style="position:absolute;left:400px;top:100px;width:200px;height:60px;z-index:1"><button style="${at(0, 0, 120)}">Send</button></div>` +
        `<div style="position:absolute;left:412px;top:104px;width:200px;height:60px;z-index:2"><button style="${at(0, 0, 120)}">Stop</button></div></main></div>`,
    );
    assert.equal(groups.length, 1, `two positioned groups whose controls meet are said: ${JSON.stringify(groups)}`);
    // A link wrapped in running text is its lines, not the box round them: another link beside its last line meets
    // none of it. One drawn over a line of it is said.
    const prose = (over = "") =>
      `<div class="app"><main class="main" style="position:relative;height:300px"><p style="position:absolute;left:400px;top:100px;width:240px;margin:0;font:16px/24px monospace">` +
      `Some words <a href="#a">a link long enough to wrap</a> and <a href="#b">next</a>${over}</p></main></div>`;
    assert.deepEqual(await overlaps(prose()), [], "a link beside the last line of a wrapped one is not said");
    assert.equal(await p.run(`document.querySelector('a[href="#a"]').getClientRects().length > 1`), true, "the link wraps");
    const boxes = await p.run(`(() => { const [a, b] = ['#a', '#b'].map((h) => document.querySelector('a[href="' + h + '"]').getBoundingClientRect()); return Math.min(a.right, b.right) - Math.max(a.left, b.left) > 4 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 4; })()`);
    assert.equal(boxes, true, "and the box round it takes in the other");
    const laidOver = await overlaps(prose(`<button style="position:absolute;left:0;top:26px;width:60px;height:20px;padding:0">Stop</button>`));
    assert.equal(laidOver.length, 1, `a control over a line of a wrapped link is said: ${JSON.stringify(laidOver)}`);
    // A dialog that says it is not modal (the enlarged computer-use view) leaves the page read under it.
    const nonModal = await overlaps(app(`<div class="cua-big" role="dialog" aria-modal="false" style="${at(900, 500, 200)}"><button>Close</button></div>`));
    assert.equal(nonModal.length, 2, `a non-modal dialog hides nothing of .main or the column: ${JSON.stringify(nonModal)}`);
    // A dialog likewise.
    const dialog = await overlaps(app(`<div role="dialog" style="${at(600, 300, 300)}"><button>Close</button></div>`));
    assert.deepEqual(dialog, [], "a dialog is the one surface read");
  } finally {
    await p.close();
  }
});

test("overlapping-controls: a cover laid over an inlay blames neither, layers that collide are said, the .th pane is read once, Inspect docked is no layer", BROWSER, async () => {
  const p = await page(1440, 900);
  const at = (x, y, w) => `position:absolute;left:${x}px;top:${y}px;width:${w}px;height:32px`;
  const overlaps = async (html) => {
    await p.run(`(document.body.innerHTML = ${JSON.stringify(html)}, true)`);
    return (await p.run(AUDIT_EXPR)).filter((f) => f.rule === "overlapping-controls").map((f) => f.detail);
  };
  try {
    // An Outcome's rank in its row's kept room, with a third layer (the toasts' host, Inspect's drawer) laid over both:
    // what a press there meets is neither, so the inlay holds. A row painted over its rank still buries it.
    const row = (over = "", rowStyle = "") =>
      `<div class="app"><nav class="col"><ol class="ord" style="margin:0;padding:0"><li class="og" style="position:relative;width:240px">` +
      `<button class="row" style="display:block;width:240px;height:32px;padding:0 52px 0 12px;${rowStyle}">Companion app v1</button>` +
      `<button class="ogh" style="position:absolute;right:8px;top:4px;width:40px;height:24px;padding:0">#1</button></li></ol></nav>` +
      `<main class="main"><p>Words</p></main>${over}</div>`;
    const toast = `<div class="u-toasts" style="position:fixed;left:0;top:0;width:320px;height:80px;z-index:10;background:#fff"><p>Saved</p></div>`;
    const drawerOver = `<aside class="ab-insp" style="position:absolute;left:0;top:0;width:320px;height:80px;z-index:5;background:#fff"><p>Inspect</p></aside>`;
    assert.deepEqual(await overlaps(row(toast)), [], "a toast laid over a rank and its row blames neither");
    assert.deepEqual(await overlaps(row(drawerOver)), [], "a drawer laid over a rank and its row blames neither");
    const buried = await overlaps(row("", "position:relative;z-index:1;background:#fff"));
    assert.equal(buried.length, 1, `a rank its row is painted over is still said: ${JSON.stringify(buried)}`);

    // Two named floating layers that collide (a toast over Inspect's drawer): the controls in each meet, and are said.
    const collide = await overlaps(
      `<div class="app"><main class="main" style="position:relative;height:300px">` +
        `<aside class="ab-insp" style="position:absolute;left:380px;top:80px;width:300px;height:200px;z-index:5;background:#fff"><button style="${at(20, 20, 120)}">Release</button></aside>` +
        `<div class="u-toasts" style="position:absolute;left:390px;top:90px;width:300px;height:80px;z-index:10;background:#fff"><button style="${at(20, 20, 120)}">Undo</button></div></main></div>`,
    );
    assert.equal(collide.length, 1, `a toast's control over the drawer's is said: ${JSON.stringify(collide)}`);
    assert.ok(/Release/.test(collide[0]) && /Undo/.test(collide[0]), collide[0]);

    // A thread's or Home's pane (.app > .th) is read as .main is, and a .main inside it is read with it, once.
    const pair = (a, b) => `<button style="${at(400, 100, 120)}">${a}</button><button style="${at(412, 104, 120)}">${b}</button>`;
    const th = await overlaps(`<div class="app"><section class="th" style="position:relative;height:300px">${pair("Send", "Stop")}</section></div>`);
    assert.equal(th.length, 1, `an overlap in .th is said: ${JSON.stringify(th)}`);
    const nested = await overlaps(`<div class="app"><section class="th"><main class="main" style="position:relative;height:300px">${pair("Send", "Stop")}</main></section></div>`);
    assert.equal(nested.length, 1, `a .main inside .th is read once with it: ${JSON.stringify(nested)}`);
    // Inspect is a layer only as the drawer (absolute); docked as a pane (relative) its controls over the page's are said.
    const insp = (position) =>
      `<div class="app"><main class="main" style="position:relative;height:300px"><button style="${at(400, 100, 120)}">Reply</button>` +
      `<aside class="ab-insp" style="position:${position};left:380px;top:80px;width:300px;height:200px;z-index:5;background:#fff">` +
      `<button style="${at(10, 10, 120)}">Release</button></aside></main></div>`;
    assert.deepEqual(await overlaps(insp("absolute")), [], "a control under Inspect's drawer is not said");
    const docked = await overlaps(insp("relative"));
    assert.equal(docked.length, 1, `Inspect docked as a pane is no layer: ${JSON.stringify(docked)}`);
  } finally {
    await p.close();
  }
});

test("overlapping-controls: an answer bar docked sticky over the questions scrolling under it is a layer; two controls in it, a static bar and a bar a toast lands on are said", BROWSER, async () => {
  const p = await page(1440, 900);
  const overlaps = async (html) => {
    await p.run(`(document.body.innerHTML = ${JSON.stringify(html)}, true)`);
    return (await p.run(AUDIT_EXPR)).filter((f) => f.rule === "overlapping-controls").map((f) => f.detail);
  };
  // A pane scrolling a question (its field and a clip at the foot of the scroll) under its answer bar, docked on the
  // pane's foot as the 1440 and 834 asks dock it: the bar's Send lies over the field.
  const ask = (bar = "akb", position = "sticky", inBar = "", over = "") =>
    `<div class="app"><main class="main" style="position:relative;height:300px;overflow:auto">` +
    `<div class="akq" style="position:relative;height:600px"><textarea aria-label="Answer" style="position:absolute;left:20px;top:240px;width:300px;height:40px"></textarea>` +
    `<button class="akna-clip" style="position:absolute;left:340px;top:250px;width:80px;height:24px">Attach</button></div>` +
    `<div class="${bar}" style="position:${position};bottom:0;z-index:3;background:#fff;height:60px">` +
    `<button class="akb-i" style="position:absolute;left:30px;top:10px;width:120px;height:32px">Send 3 answers</button>${inBar}</div>${over}</main></div>`;
  try {
    for (const bar of ["akb", "akn-foot", "um-secret-bar"]) {
      assert.deepEqual(await overlaps(ask(bar)), [], `a field scrolling under a sticky .${bar} is not said`);
    }
    // A Settings page's bar, held at the top of a phone's pane: a row scrolled under it is cut at its foot; in the flow, met.
    const under = (position) =>
      `<div class="app"><main class="main" style="position:relative;height:300px;overflow:auto"><section class="us-page" style="position:relative">` +
      `<header class="u-bar" style="position:${position};top:0;z-index:3;background:#fff;height:52px"><a class="u-cr-a" href="#/settings" style="position:absolute;left:16px;top:4px;width:80px;height:44px">Settings</a></header>` +
      `<button style="position:absolute;left:20px;top:20px;width:120px;height:44px">Account</button></section></main></div>`;
    assert.deepEqual(await overlaps(under("sticky")), [], "a row under Settings' bar is not said");
    assert.equal((await overlaps(under("relative"))).length, 1, "one over a bar that does not stay is");
    // Two controls in the one bar still meet.
    const inBar = await overlaps(ask("akb", "sticky", `<button style="position:absolute;left:40px;top:14px;width:120px;height:32px">Skip</button>`));
    assert.equal(inBar.length, 1, `two controls in a sticky bar meeting are said: ${JSON.stringify(inBar)}`);
    assert.ok(/Send 3 answers/.test(inBar[0]) && /Skip/.test(inBar[0]), inBar[0]);
    // A phone's bar laid in the flow (static) is no layer: a control from outside meeting one in it is said, for each
    // of the three bars the sticky reading names. The bar's Send is raised (relative, z-index 1, the bar itself still
    // static) so it, inside the bar, is what is drawn where the two meet: only the bar's `position === 'sticky'` reading
    // keeps it from being taken for a layer, as the docked Inspect case above leans on its `absolute` reading.
    for (const bar of ["akb", "akn-foot", "um-secret-bar"]) {
      const staticBar =
        `<div class="app"><main class="main" style="position:relative;height:300px"><div class="${bar}" style="position:static;background:#fff;height:60px">` +
        `<button class="akb-i" style="position:relative;z-index:1;margin:10px 0 0 30px;width:120px;height:32px">Send 3 answers</button></div>` +
        `<button style="position:absolute;left:40px;top:14px;width:120px;height:32px">Attach</button></main></div>`;
      const still = await overlaps(staticBar);
      assert.equal(still.length, 1, `a control from outside meeting a static .${bar}'s is said: ${JSON.stringify(still)}`);
      assert.ok(/Send 3 answers/.test(still[0]) && /Attach/.test(still[0]), still[0]);
      const drawn = await p.run(
        `(() => { const a = document.querySelector('.akb-i').getBoundingClientRect(); const b = [...document.querySelectorAll('button')].find((e) => e.textContent === 'Attach').getBoundingClientRect(); ` +
          `const h = document.elementFromPoint((Math.max(a.left, b.left) + Math.min(a.right, b.right)) / 2, (Math.max(a.top, b.top) + Math.min(a.bottom, b.bottom)) / 2); ` +
          `return { inBar: !!h && !!h.closest('.${bar}'), position: getComputedStyle(document.querySelector('.${bar}')).position }; })()`,
      );
      assert.deepEqual(drawn, { inBar: true, position: "static" }, `where the two meet the static .${bar}'s Send is drawn, so only the sticky reading says it`);
    }
    // A toast landing on the sticky bar's Send (clear of where Send meets the field): two layers collide, and their
    // controls are said.
    const toast = await overlaps(
      ask("akb", "sticky", "", `<div class="u-toasts" style="position:fixed;left:130px;top:250px;width:200px;height:48px;z-index:10;background:#fff"><button style="position:absolute;left:10px;top:4px;width:120px;height:32px">Undo</button></div>`),
    );
    assert.equal(toast.length, 1, `a toast's control over the sticky bar's is said: ${JSON.stringify(toast)}`);
    assert.ok(/Undo/.test(toast[0]) && /Send 3 answers/.test(toast[0]), toast[0]);
  } finally {
    await p.close();
  }
});

test("overlapping-controls: the Desk's band laid over the thread's foot (.desk-band.over, absolute) is a layer; in the flow, not .over, or two controls in it are said", BROWSER, async () => {
  const p = await page(1440, 900);
  const overlaps = async (html) => {
    await p.run(`(document.body.innerHTML = ${JSON.stringify(html)}, true)`);
    return (await p.run(AUDIT_EXPR)).filter((f) => f.rule === "overlapping-controls").map((f) => f.detail);
  };
  // A thread's pane: its turns scrolling under the foot (a turn's Copy at the foot of the screen), and the Desk under
  // them with its band laid over that foot (Desk.tsx `over`, thread-unified.css: absolute, bottom 100%), Jump to latest
  // at its end over the turn's Copy.
  const laid = (cls = "desk-band over", position = "absolute", inBand = "") =>
    `<div class="app"><section class="th" style="position:relative;height:400px">` +
    `<div class="msgs" style="position:relative;height:300px;overflow:auto"><div style="position:relative;height:600px">` +
    `<button style="position:absolute;left:30px;top:262px;width:160px;height:32px">Copy code</button></div></div>` +
    `<div class="desk" style="position:relative;height:0">` +
    `<div class="${cls}" style="position:${position};left:0;right:0;bottom:100%;height:44px;z-index:3;background:#fff">` +
    `<button class="ib desk-dn" aria-label="Jump to latest" style="position:absolute;left:20px;top:6px;width:160px;height:32px">Jump to latest</button>${inBand}</div></div>` +
    `</section></div>`;
  try {
    // ok: what scrolls under the band laid over is under it.
    assert.deepEqual(await overlaps(laid()), [], "a turn's control scrolling under the band laid over is not said");
    // bad: two controls in the one band still meet.
    const inBand = await overlaps(laid("desk-band over", "absolute", `<button style="position:absolute;left:40px;top:8px;width:120px;height:28px">Stop</button>`));
    assert.equal(inBand.length, 1, `two controls in the band laid over meeting are said: ${JSON.stringify(inBand)}`);
    assert.ok(/Jump to latest/.test(inBand[0]) && /Stop/.test(inBand[0]), inBand[0]);
    // bad: a band kept in its row (in the flow: relative) is no layer: a control from outside meeting its Jump to latest
    // is said, as is one under a band that is placed absolutely but is not the band laid over (no `.over`).
    const row = `<div class="app"><section class="th" style="position:relative;height:400px">` +
      `<div class="msgs" style="height:300px"><p>Words</p></div>` +
      `<div class="desk" style="position:relative"><div class="desk-band over" style="position:relative;height:44px;background:#fff">` +
      `<button class="ib desk-dn" aria-label="Jump to latest" style="position:relative;z-index:1;margin:6px 0 0 20px;width:160px;height:32px">Jump to latest</button></div></div>` +
      `<button style="position:absolute;left:30px;top:308px;width:160px;height:32px">Copy code</button></section></div>`;
    const inFlow = await overlaps(row);
    assert.equal(inFlow.length, 1, `a control meeting the Jump to latest of a band in its row is said: ${JSON.stringify(inFlow)}`);
    assert.ok(/Jump to latest/.test(inFlow[0]) && /Copy code/.test(inFlow[0]), inFlow[0]);
    const notOver = await overlaps(laid("desk-band", "absolute"));
    assert.equal(notOver.length, 1, `a band placed absolutely but not laid over (no .over) is no layer: ${JSON.stringify(notOver)}`);
  } finally {
    await p.close();
  }
});

test("the copy floor passes a time zone as it is said, and no mid-dot, a zone's own among them", BROWSER, async () => {
  const p = await page();
  try {
    const found = async (words) => {
      await p.run(`(document.body.innerHTML = '<p></p>', document.querySelector('p').textContent = ${JSON.stringify(words)}, true)`);
      return p.run(COPY_FLOOR);
    };
    for (const words of ["Dubai (GMT+4)", "This hub (UTC)", "Follows this device", "GMT-3:30"]) assert.deepEqual(await found(words), [], words);
    for (const words of ["Dubai · GMT+4", "This hub · UTC", "This device · United States", "Dubai · Online"]) assert.deepEqual(await found(words), [`a mid-dot: ${words}`]);
  } finally {
    await p.close();
  }
});

// ------------------------------------------------------------------ where a step landed
// The Queue as the walk names it, and a page that answers the landing's expression with `got`, every audit expression
// with nothing found, and records what it was asked and what it shot.
const QUEUE = { hash: /^#\/queue$/, el: ".main.s10h h1", text: /^Queue$/, ms: 300 };
function fakeApp(got) {
  const asked = [];
  const shots = [];
  const answers = new Map([
    [AUDIT_EXPR, []],
    [FLOORS_EXPR(false), { issues: [], taps: { measured: [], cut: [] } }],
    [FLOORS_EXPR(true), { issues: [], taps: { measured: [], cut: [] } }],
    [UUX_EXPR, []],
    [CRUMBS_EXPR(false), []],
    [CRUMBS_EXPR(true), []],
    [COPY_FLOOR, []],
    [GLOSSARY_FLOOR, []],
  ]);
  return {
    asked,
    shots,
    async run(expr) {
      asked.push(expr);
      if (expr.includes("const route = new RegExp(")) return typeof got === "function" ? got(asked.length) : got;
      if (answers.has(expr)) return answers.get(expr);
      if (expr.includes("data-lint-scroll")) return [];
      if (expr.startsWith("window.__lintUuxCover")) return null;
      return true;
    },
    async shot(path) {
      shots.push(path);
      writeFileSync(path, "png");
    },
  };
}

test("a landing names its address and a landmark, and its expression reads both back", () => {
  for (const bad of [null, {}, { hash: /^#\/queue$/ }, { el: ".main" }, { hash: /x/, el: " " }]) assert.throws(() => landingExpr(bad), /names its address \(hash\) and a landmark \(el\)/, JSON.stringify(bad));
  const e = landingExpr(QUEUE);
  for (const part of ['"^#\\\\/queue$"', '".main.s10h h1"', '"^Queue$"', "getComputedStyle"]) assert.ok(e.includes(part), `${part} in ${e}`);
  // A pattern's flags are kept; a string is a pattern's source.
  assert.ok(landingExpr({ hash: /^#\/INBOX$/i, el: ".main.akn" }).includes('"i"'));
  assert.ok(landingExpr({ hash: "^#/inbox$", el: ".main.akn" }).includes('"^#/inbox$"'));
});

test("landed: true once the page is where it says; else one missing view saying what was wanted and found", async () => {
  // There on the third ask (a page still drawing): no finding.
  const findings = [];
  const late = fakeApp((n) => ({ hash: "#/queue", route: n >= 3, landmark: n >= 3, drawn: 1 }));
  assert.equal(await landed(late, QUEUE, "Queue [1440x900 ink]", findings, { ms: 2_000, every: 10 }), true);
  assert.deepEqual(findings, []);
  // The Inbox left on screen under the Queue's name (the old Desktop Queue step): the address wrong, no landmark.
  const wrong = fakeApp({ hash: "#/inbox", route: false, landmark: false, drawn: 0 });
  assert.equal(await landed(wrong, QUEUE, "Queue [1440x900 ink]", findings, { ms: 50, every: 10 }), false);
  assert.equal(findings.length, 1);
  assert.equal(findings[0].rule, "missing-view");
  assert.equal(findings[0].view, "Queue [1440x900 ink]");
  assert.match(findings[0].detail, /wanted \^#\\\/queue\$ with \.main\.s10h h1 saying \^Queue\$/);
  assert.match(findings[0].detail, /at "#\/inbox", the address wrong, no landmark/);
  // The right address with the landmark drawn but hidden, or saying other words: still not there.
  const hidden = [];
  assert.equal(await landed(fakeApp({ hash: "#/queue", route: true, landmark: false, drawn: 2 }), QUEUE, "Queue [390x844 ink]", hidden, { ms: 30, every: 10 }), false);
  assert.match(hidden[0].detail, /the address right, the landmark drawn 2x but not shown or not saying it/);
  // A page that cannot answer at all is not there either.
  const dead = [];
  const broken = { run: async () => { throw new Error("Target closed"); } };
  assert.equal(await landed(broken, QUEUE, "Queue [1440x900 ink]", dead, { ms: 30, every: 10 }), false);
  assert.match(dead[0].detail, /the page did not answer \(Target closed\)/);
  // A landing that threw in the page (a selector or a script of its own) is said as that, by the exception's first line.
  const threw = [];
  const thrower = { run: async () => { throw Object.assign(new Error("{...}"), { exceptionDetails: { text: "Uncaught", exception: { description: "SyntaxError: '.a[[' is not a valid selector.\n    at <anonymous>:4:28" } } }); } };
  assert.equal(await landed(thrower, QUEUE, "Queue [1440x900 ink]", threw, { ms: 30, every: 10 }), false);
  assert.match(threw[0].detail, /the landing threw \(SyntaxError: '\.a\[\[' is not a valid selector\.\)\): not audited/);
  assert.doesNotMatch(threw[0].detail, /did not answer|at <anonymous>/);
  // One with no exception object still says it threw, by its text.
  const bare = [];
  assert.equal(await landed({ run: async () => { throw Object.assign(new Error("x"), { exceptionDetails: { text: "Uncaught" } }); } }, QUEUE, "Queue", bare, { ms: 10, every: 5 }), false);
  assert.match(bare[0].detail, /the landing threw \(Uncaught\)/);
});

test("missingView: one missing view, and this mode's shots under each name it skips removed, others kept", () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-lint-shots-"));
  try {
    lintShotsTo(dir);
    for (const f of ["ink-04w-wiki-page.png", "ink-04w-wiki-history.png", "ink-04w-wiki-list.png", "paper-04w-wiki-page.png"]) writeFileSync(join(dir, f), "an earlier run's shot");
    const findings = [];
    // A null name (no shots asked for at this size) is passed over.
    assert.equal(missingView(findings, "Wiki [1440x900 ink]", "the stale page did not open", "04w-wiki-page", null, "04w-wiki-history", undefined), 0);
    assert.deepEqual(findings, [{ view: "Wiki [1440x900 ink]", rule: "missing-view", detail: "the stale page did not open" }]);
    assert.equal(existsSync(join(dir, "ink-04w-wiki-page.png")), false);
    assert.equal(existsSync(join(dir, "ink-04w-wiki-history.png")), false);
    assert.equal(existsSync(join(dir, "ink-04w-wiki-list.png")), true, "a view it reached keeps its shot");
    assert.equal(existsSync(join(dir, "paper-04w-wiki-page.png")), true, "another mode's shot is that mode's walk's");
    // No shot there to remove, and dropShots alone: no error.
    dropShots("04w-wiki-page", "never-shot");
  } finally {
    lintShotsTo(null);
    rmSync(dir, { recursive: true, force: true });
  }
  // No shots folder: the finding alone.
  const findings = [];
  missingView(findings, "Usage [1440x900 ink]", "x", "06u-usage-1440");
  assert.equal(findings.length, 1);
});

test("auditView's after: a view's own checks run once it has landed, never on the wrong screen", async () => {
  const seen = [];
  const after = async (view) => (seen.push(view), [{ view, rule: "copy-floor", detail: "a mid-dot" }]);
  const wrong = [];
  assert.equal(await auditView(fakeApp({ hash: "#/inbox", route: false, landmark: false, drawn: 0 }), "Queue", "1440x900", wrong, null, QUEUE, { after }), 0);
  assert.deepEqual(seen, [], "not run on the Inbox under the Queue's name");
  assert.deepEqual(wrong.map((f) => f.rule), ["missing-view"]);
  const right = [];
  await auditView(fakeApp({ hash: "#/queue", route: true, landmark: true, drawn: 1 }), "Queue", "1440x900", right, null, QUEUE, { after });
  assert.deepEqual(seen, ["Queue [1440x900 ink]"]);
  assert.deepEqual(right, [{ view: "Queue [1440x900 ink]", rule: "copy-floor", detail: "a mid-dot" }]);
});

test("auditView: a view that names no landing stops the lint before it reads or shoots anything", async () => {
  const app = fakeApp({ hash: "#/queue", route: true, landmark: true, drawn: 1 });
  await assert.rejects(auditView(app, "Queue", "1440x900", [], "03-queue"), /auditView\("Queue"\) names no landing/);
  assert.deepEqual(app.asked, []);
  assert.deepEqual(app.shots, []);
});

test("auditView on the wrong screen: a missing view, nothing measured, no shot, and an old shot under its name removed", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-lint-shots-"));
  try {
    lintShotsTo(dir);
    // An earlier run's shot of the same name: left there, it would pass for this run's.
    writeFileSync(join(dir, "ink-03-queue.png"), "an earlier run's shot");
    const app = fakeApp({ hash: "#/inbox", route: false, landmark: false, drawn: 0 });
    const findings = [];
    assert.equal(await auditView(app, "Queue", "1440x900", findings, "03-queue", QUEUE), 0);
    assert.deepEqual(findings.map((f) => [f.view, f.rule]), [["Queue [1440x900 ink]", "missing-view"]]);
    // Only the landing was asked: no audit expression ran on the Inbox, and nothing was shot.
    assert.ok(app.asked.length >= 1 && app.asked.every((e) => e.includes("const route = new RegExp(")), "only the landing was asked");
    assert.deepEqual(app.shots, []);
    assert.equal(existsSync(join(dir, "ink-03-queue.png")), false, "the old shot under the view's name is gone");
  } finally {
    lintShotsTo(null);
    rmSync(dir, { recursive: true, force: true });
  }
});

test("auditView on the right screen: measured and shot under its name", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-lint-shots-"));
  try {
    lintShotsTo(dir);
    const app = fakeApp({ hash: "#/queue", route: true, landmark: true, drawn: 1 });
    const findings = [];
    assert.equal(await auditView(app, "Queue", "1440x900", findings, "03-queue", QUEUE), 0);
    assert.deepEqual(findings, []);
    assert.ok(app.asked.includes(AUDIT_EXPR) && app.asked.includes(UUX_EXPR) && app.asked.includes(GLOSSARY_FLOOR), "the view was measured");
    assert.deepEqual(app.shots, [join(dir, "ink-03-queue.png")]);
  } finally {
    lintShotsTo(null);
    rmSync(dir, { recursive: true, force: true });
  }
});

/** The arguments of every `await auditView(` call in a source text, each its text at the call's top level. */
const auditCalls = (text) => callsOf(text, "await auditView(");
/**
 * Where the template literal opening at `text[at]` closes: its `${...}` parts are code, whose strings, braces and
 * templates (a template inside a template's part) are skipped as code's are.
 */
function templateEnd(text, at) {
  let i = at + 1;
  for (; i < text.length && text[i] !== "`"; i++) {
    if (text[i] === "\\") i++;
    else if (text[i] === "$" && text[i + 1] === "{") {
      let depth = 0;
      for (i += 2; i < text.length && !(text[i] === "}" && depth === 0); i++) {
        const c = text[i];
        if (c === '"' || c === "'") {
          for (i++; i < text.length && text[i] !== c; i++) if (text[i] === "\\") i++;
        } else if (c === "`") i = templateEnd(text, i);
        else if (c === "{") depth++;
        else if (c === "}") depth--;
      }
    }
  }
  return i;
}
/** The arguments of every call opened by `open` (its name and `(`) in a source text, each at the call's top level. */
function callsOf(text, open) {
  const calls = [];
  for (let at = text.indexOf(open); at >= 0; at = text.indexOf(open, at + 1)) {
    const args = [];
    let depth = 0, from = at + open.length, i = from;
    const close = { ")": "(", "]": "[", "}": "{" };
    for (; i < text.length; i++) {
      const c = text[i];
      if (c === '"' || c === "'") {
        for (i++; text[i] !== c; i++) if (text[i] === "\\") i++;
      } else if (c === "`") i = templateEnd(text, i);
      else if ("([{".includes(c)) depth++;
      else if (c in close) {
        if (depth === 0) break;
        depth--;
      } else if (c === "," && depth === 0) (args.push(text.slice(from, i).trim()), (from = i + 1));
    }
    args.push(text.slice(from, i).trim());
    calls.push({ line: text.slice(0, at).split("\n").length, at, args });
  }
  return calls;
}

test("every view layout-lint.mjs audits names where it must have landed", () => {
  const text = readFileSync(LINT, "utf8");
  const calls = auditCalls(text);
  assert.ok(calls.length >= 60, `${calls.length} audited views found`);
  const bare = calls.filter((c) => c.args.length < 6 || !c.args[5] || /^(null|undefined)$/.test(c.args[5]));
  assert.deepEqual(bare.map((c) => `line ${c.line}: ${c.args.join(", ").slice(0, 120)}`), [], "an audited view with no landing");
  // The scanner itself: a call without its sixth argument is caught, one with it is not.
  assert.equal(auditCalls('await auditView(app, "Queue", "1440x900", findings, `${s}-${f(a, b)}`);')[0].args.length, 5);
  assert.equal(auditCalls('await auditView(app, "Q", vp, findings, shot && `${shot}-x`, { hash: /^#\\/q$/, el: "a, b" });')[0].args.length, 6);
  // A template inside a template's part (and its own braces and quotes) is one argument.
  assert.deepEqual(callsOf("missingView(findings, v, `never drew: ${J(await app.run(`({ a: '}', b: ${'{'} })`))}`, shot && `${shot}-${i}`);", "missingView(findings, ").map((c) => c.args.length), [3]);
});

/** The body of `async function <name>(` in a source text, to its closing brace at the start of a line. */
const fnBody = (text, name) => {
  const at = text.indexOf(`async function ${name}(`);
  assert.ok(at >= 0, `async function ${name} in layout-lint.mjs`);
  return text.slice(at, text.indexOf("\n}\n", at) + 2);
};

test("browser.mjs's run and a page()'s run keep the page's exceptionDetails on what they throw, as landed reads it", () => {
  const text = readFileSync(join(here, "browser.mjs"), "utf8");
  // evalInSession's own file, which browser.mjs passes on.
  const evaluator = readFileSync(join(here, "eval-in-session.mjs"), "utf8");
  // Both evaluators (openApp's run, page()'s runOn) are evalInSession's, whose every throw of the page's exception is
  // pageThrew's, which keeps the details: else the walk's landings say "did not answer" for a throw.
  // (browser-eval.test.mjs holds the behaviour itself, a sync throw and a rejection, against a stand-in page.)
  const PAGE_THREW = "const pageThrew = (exceptionDetails) => Object.assign(new Error(JSON.stringify(exceptionDetails).slice(0, 1500)), { exceptionDetails });";
  assert.ok(evaluator.includes(PAGE_THREW), "pageThrew keeps exceptionDetails on its error");
  // Each evaluates the caller's expression through seenOnly, which puts one call before it and leaves it whole, in no
  // try of its own: what it throws is still the reply's exceptionDetails.
  assert.ok(text.includes("const seenOnly = (expression) => `globalThis.__seenOnly?.();${expression}`;"), "seenOnly leaves the expression whole");
  for (const [name, session] of [["run", "sessionId"], ["runOn", "s"]]) {
    assert.ok(text.includes(`const ${name} = (expression, opts) => evalInSession(send, ${session}, seenOnly(expression), deadlined(opts, stallMs));`), `const ${name} in browser.mjs is evalInSession's, with nothing after it`);
  }
  // No evaluator there throws the details away: every guard on a reply's exceptionDetails, whatever its name and
  // however its throw is laid out (on its line, the next, or in a block), throws an error that keeps them, or pageThrew's.
  const guards = (src) =>
    [...src.matchAll(/if\s*\(\s*([\w$.?]+?)\??\.exceptionDetails\s*\)\s*(\{\s*)?([^;]*;)/g)].map((m) => {
      const thrown = m[3].replace(/\s+/g, " ");
      return { said: m[0], keeps: /^throw\b/.test(m[3]) && (thrown.includes(`{ exceptionDetails: ${m[1]}.exceptionDetails }`) || thrown === `throw pageThrew(${m[1]}.exceptionDetails);`) };
    });
  const found = guards(`${text}\n${evaluator}`);
  assert.ok(found.length >= 2, `${found.length} exceptionDetails guards found`);
  assert.deepEqual(found.filter((g) => !g.keeps).map((g) => g.said), [], "a guard whose throw drops exceptionDetails");
  // The scanner itself: a throw on its own line, in a block, or of another reply is read whole, and one that drops them is caught.
  const sample = [
    "if (r.exceptionDetails)\n      throw Object.assign(new Error('x'), {\n        exceptionDetails: r.exceptionDetails,\n      });",
    "if (res?.exceptionDetails) {\n  throw Object.assign(new Error(JSON.stringify(res.exceptionDetails)), { exceptionDetails: res.exceptionDetails });\n}",
    "if (r.exceptionDetails)\n  throw new Error(\n    JSON.stringify(r.exceptionDetails).slice(0, 1500),\n  );",
    "if (r.exceptionDetails) return null;",
  ].join("\n");
  assert.deepEqual(guards(sample).map((g) => g.keeps), [false, true, false, false]);
  assert.deepEqual(guards("if (r.exceptionDetails)\n  throw Object.assign(new Error('x'), { exceptionDetails: r.exceptionDetails });").map((g) => g.keeps), [true]);
  assert.deepEqual(guards("if (p.exceptionDetails) throw pageThrew(p.exceptionDetails);\nif (p.exceptionDetails) throw pageThrew(q.exceptionDetails);").map((g) => g.keeps), [true, false]);
});

test("layout-lint.mjs's connectExternal run is evalInSession's too: the page's exception kept, a promise held by the page", () => {
  const body = fnBody(readFileSync(LINT, "utf8"), "connectExternal");
  assert.ok(body.includes("const run = (expression, opts) => evalInSession(send, sessionId, expression, "), "connectExternal's run is evalInSession's");
  assert.equal((body.match(/\bconst run = /g) ?? []).length, 1, "one run, and no other evaluator beside it");
  assert.doesNotMatch(body, /["']Runtime\.evaluate["']/, "no Runtime.evaluate of its own");
});

/**
 * A JavaScript source text with its comments blanked (each character a space, its newlines kept, so lines and columns
 * stay where they were) and everything else as it is. Strings, templates (their `${}` parts read as code, to any
 * depth) and regular expressions are read whole first, so a `/*` or `//` inside one (`"image/*"`, `h["/*"]`,
 * `` `${x}/*` ``, `/["'/*]/`) is not a comment and blanks nothing after it. Whether a `/` opens a regular expression
 * or divides is told by what came before it, as a reader of the language tells it.
 */
const codeOf = (text) => {
  const n = text.length;
  const WORDS = new Set(["return", "typeof", "case", "do", "else", "in", "of", "void", "yield", "await", "delete", "instanceof", "new", "throw"]);
  let out = "";
  // The last character of code that is not a space ("/x" after a regular expression): whether a `/` next divides.
  let prev = "";
  // The word that code ends in, kept as it is read ("" when what ends it is not one, a regular expression's flags
  // included), and whether the next character would go on with it.
  let word = "";
  let inWord = false;
  const blank = (s) => s.replace(/[^\n]/g, " ");
  const regexMayStart = () => prev === "" || "([{,;:=!&|?+-*%<>~^".includes(prev) || (/[A-Za-z_$]/.test(prev) && WORDS.has(word));
  // A string, a template or a regular expression read: `last` what it leaves as `prev`.
  const literal = (last) => {
    prev = last;
    word = "";
    inWord = false;
  };
  // Code, up to its end or (in a template's `${}`) the `}` closing it; where it stopped.
  const code = (i, inTemplate) => {
    let depth = 0;
    while (i < n) {
      const c = text[i];
      const d = text[i + 1];
      if (c === "/" && d === "/") {
        const e = text.indexOf("\n", i);
        const end = e < 0 ? n : e;
        out += blank(text.slice(i, end));
        i = end;
        inWord = false;
      } else if (c === "/" && d === "*") {
        const e = text.indexOf("*/", i + 2);
        const end = e < 0 ? n : e + 2;
        out += blank(text.slice(i, end));
        i = end;
        inWord = false;
      } else if (c === '"' || c === "'") {
        let j = i + 1;
        while (j < n && text[j] !== c && text[j] !== "\n") j += text[j] === "\\" ? 2 : 1;
        j = Math.min(j + 1, n);
        out += text.slice(i, j);
        i = j;
        literal(c);
      } else if (c === "`") {
        i = template(i);
        literal("`");
      } else if (c === "/" && regexMayStart()) {
        let j = i + 1;
        let inClass = false;
        for (; j < n && text[j] !== "\n"; j++) {
          if (text[j] === "\\") j++;
          else if (text[j] === "[") inClass = true;
          else if (text[j] === "]") inClass = false;
          else if (text[j] === "/" && !inClass) break;
        }
        for (j++; j < n && /[a-z]/i.test(text[j]); j++);
        out += text.slice(i, j);
        i = j;
        literal("/x");
      } else {
        if (c === "{") depth++;
        else if (c === "}") {
          if (inTemplate && depth === 0) {
            out += c;
            return i + 1;
          }
          depth--;
        }
        if (/\s/.test(c)) inWord = false;
        else {
          prev = c;
          if (!/[\w$]/.test(c)) word = "";
          else if (inWord && word) word += c;
          else word = /\d/.test(c) ? "" : c;
          inWord = true;
        }
        out += c;
        i++;
      }
    }
    return i;
  };
  // A template from its opening backquote, its `${}` parts read as code; where it ended.
  const template = (i) => {
    out += "`";
    for (i++; i < n; ) {
      const c = text[i];
      if (c === "\\") {
        out += text.slice(i, i + 2);
        i += 2;
      } else if (c === "`") {
        out += c;
        return i + 1;
      } else if (c === "$" && text[i + 1] === "{") {
        out += "${";
        literal("{");
        i = code(i + 2, true);
      } else {
        out += c;
        i++;
      }
    }
    return i;
  };
  code(0, false);
  return out;
};

/** A key asking CDP itself to await a promise, quoted or not, set to `true` or `!0`. */
const CDP_AWAIT = /(?:["']awaitPromise["']|\bawaitPromise)\s*:\s*(true|!0)\b/;
/**
 * The executable calls asking CDP itself to await a promise (`awaitPromise` set to true) in a source text: its comments
 * left out (`code`, codeOf's reading of it), so a doc saying what evalInSession replaces is not one, while every line of
 * code is read. Each as `line N: <the line>`.
 */
const cdpAwaits = (text, code = codeOf(text)) => code.split("\n").flatMap((l, i) => (CDP_AWAIT.test(l) ? [`line ${i + 1}: ${l.trim().slice(0, 160)}`] : []));
/**
 * The lines of code `code` (codeOf's reading of `text`) has blanked whole though they are no comment: a string or pattern
 * taken for one. TypeScript's own parser says which are, asked about those lines alone: a reader of its own, so codeOf
 * going blind is never its own witness. `file` tells it the language.
 */
const blindLines = (text, code = codeOf(text), file = "a.mjs") => {
  const read = code.split("\n");
  let tree = null;
  // Whether what stands at `pos` is a comment: outside every token, or within a doc comment.
  const inComment = (pos) => {
    tree ??= ts.createSourceFile(file, text, ts.ScriptTarget.Latest, false);
    let node = tree;
    for (;;) {
      if (node.kind >= ts.SyntaxKind.FirstJSDocNode && node.kind <= ts.SyntaxKind.LastJSDocNode) return true;
      const within = node.getChildren(tree).find((c) => c.pos <= pos && pos < c.end);
      if (!within) return pos < node.getStart(tree);
      node = within;
    }
  };
  let at = 0;
  return text.split("\n").flatMap((l, i) => {
    const pos = at + l.search(/\S/);
    at += l.length + 1;
    return l.trim() && !read[i].trim() && !inComment(pos) ? [i + 1] : [];
  });
};

test("no test or shot harness asks CDP to await a promise: each goes through evalInSession, the page holding it", () => {
  // CDP's `awaitPromise` holds the promise only weakly: a pending one the GC takes fails as "Promise was collected".
  const files = readdirSync(here).filter((f) => f.endsWith(".mjs"));
  assert.ok(files.length > 100, `${files.length} .mjs files read`);
  // And the drivers beside them that speak to a Chrome of their own: the two benches, and the e2e lanes' client.
  files.push("../bench/switch.mjs", "../../sync/bench/drive.ts", "../../../e2e/lib/chrome.mjs");
  const texts = new Map(files.map((f) => [f, readFileSync(join(here, f), "utf8")]));
  const codes = new Map(files.map((f) => [f, codeOf(texts.get(f))]));
  const found = files.flatMap((f) => cdpAwaits(texts.get(f), codes.get(f)).map((at) => `${f} ${at}`));
  assert.deepEqual(found, [], "a direct Runtime.evaluate awaiting a promise over CDP");
  // Every line of every file is read: none is blanked as a comment that does not read as one, and the text keeps its
  // length and its lines.
  for (const [f, text] of texts) {
    assert.equal(codes.get(f).length, text.length, `${f}: codeOf keeps the length`);
    assert.deepEqual(blindLines(text, codes.get(f), f), [], `${f}: lines of code read as a comment`);
  }
  // Its samples made of parts, so this file holds no such call of its own.
  const key = "await" + "Promise";
  const yes = `${key}: true`;
  const call = `const r = await send("Runtime.evaluate", { expression, ${yes}, returnByValue: true });`;
  // A call where a string-blind scanner once saw none (static-host.test.mjs read from line 91 to 346 as one comment):
  // one put into that file's code is found there.
  const host = texts.get("static-host.test.mjs").split("\n");
  for (const at of [150, 300].filter((n) => n < host.length)) {
    const put = [...host.slice(0, at - 1), call, ...host.slice(at - 1)].join("\n");
    assert.deepEqual(cdpAwaits(put).map((x) => x.split(":")[0]), [`line ${at}`], `static-host.test.mjs with a call at line ${at}`);
  }
  // The scanner itself: code is caught however it is laid out, after anything a string, a template or a pattern
  // holds; a comment or a doc saying it is not.
  const caught = (src) => cdpAwaits(src).length;
  assert.equal(caught(call), 1);
  assert.equal(caught(`send("Runtime.evaluate", {\n  expression,\n  ${key} :  true,\n});`), 1);
  assert.equal(caught(`send("Runtime.evaluate", { expression, ${key}: !0 });`), 1);
  assert.equal(caught(`send("Runtime.evaluate", { expression, "${key}": true });`), 1, "a quoted key");
  assert.equal(caught(`send("Runtime.evaluate", { expression, '${key}': !0 });`), 1, "a single-quoted key");
  assert.equal(caught(`const accept = "image/*";\nconst h = {};\nh["/*"] = 1;\n${call}\nconst end = "*/";`), 1, "after a string holding /*");
  assert.equal(caught(`const a = "say \\"/*\\" here", b = 'it\\'s /*';\n${call}\n// */`), 1, "after escaped quotes around /*");
  assert.equal(caught(`const glob = \`\${dir}/*\`;\n${call}\nconst t = \`*/\`;`), 1, "after a template holding /*");
  assert.equal(caught(`const t = \`a \${\`b /* \${"c"}\`} d\`;\n${call}\n/* */`), 1, "after templates within templates");
  assert.equal(caught(`const re = /["'/*]/g, half = 4 / 2, url = "http://x";\n${call}\nconst q = '*/';`), 1, "after a pattern, a division and a // in a string");
  assert.equal(caught(`if (ok) return /\\/*$/.test(p);\n${call}`), 1, "after a pattern starting \\/*");
  assert.equal(caught(`const f = (s) => { return /a/ / 2; /* ${yes} */ };`), 0, "a comment after a pattern divided: what came before the pattern is not read again");
  assert.equal(caught(`const f = (s) => { return /a\\/*/g; };\nconst g = n1 / 2, h = typeof /["/*]/;\n${call}`), 1, "after words a pattern may follow");
  assert.equal(caught(`/**\n * what \`Runtime.evaluate({ ${yes} })\` gives\n */\nconst x = 1;`), 0, "a doc comment");
  assert.equal(caught(`  // once: { ${yes} }\nconst x = 1;`), 0, "a line comment");
  assert.equal(caught(`const x = 1; // once: { ${yes} }`), 0, "a comment after code");
  assert.equal(caught(`const x = 1; /* { ${yes} } */ const y = 2;`), 0, "a block comment within a line");
  assert.equal(caught(`send("Runtime.evaluate", { expression, ${key}: false });`), 0);
  assert.equal(caught(`const ok = c.params?.${key} !== true;`), 0);
  assert.equal(caught(texts.get("eval-in-session.mjs")), 0, "eval-in-session.mjs's doc saying what evalInSession gives in its stead");
  // A string or pattern taken for a comment is said: the check above would catch the scanner going blind again.
  assert.deepEqual(blindLines(`const a = "image/*";\nconst b = 1;\n/* */`), []);
  assert.deepEqual(blindLines(`/** a doc\n    going on unstarred */\nconst b = 1;`), [], "a doc's unstarred lines");
  assert.deepEqual(blindLines(`const a = 1; /* once\nconst b = 2;\n*/`), [], "a comment begun after code, its lines unstarred");
  assert.deepEqual(blindLines(`const a = 1; // once\n/* c\n d */ // e\n// f`), [], "comments at the end of a file");
  const wrong = (src, ...lines) => blindLines(src, src.split("\n").map((l, i) => (lines.includes(i + 1) ? " ".repeat(l.length) : l)).join("\n"));
  assert.deepEqual(wrong(`const a = "image/*";\nconst b = 1;\n/* */`, 2, 3), [2], "a line of code blanked after a /* in a string");
  assert.deepEqual(wrong("const t = `\n * once\n // ${\n  a /* c */\n}`;", 2, 3, 4), [2, 3, 4], "a template's lines, though they read as a comment's");
  // Read once through, whatever the text: a file of divisions after words once took a pass over all before each.
  const long = "const q = total / count;\n".repeat(20_000);
  const began = performance.now();
  assert.equal(codeOf(long), long);
  assert.ok(performance.now() - began < 5_000, `codeOf took ${Math.round(performance.now() - began)} ms over ${long.length} characters`);
  assert.deepEqual(codeOf("a /* b */ c // d\ne").replace(/ +/g, " "), "a c \ne");
});

test("the fleet's, What's New's and update-over-offline floors read each view after it landed, through auditView's after", () => {
  const text = readFileSync(LINT, "utf8");
  for (const [fn, floor] of [["fleetViews", "UPDATE_LEAKS"], ["whatsNewViews", "WN_FLOOR"], ["updateOfflineViews", "UPDATE_OFFLINE"]]) {
    const body = fnBody(text, fn);
    // Read by the page, or at rest through offlineStillRead (the update over offline: its bar placed by timed measures).
    const reads = [...body.matchAll(new RegExp(`(?:app\\.run\\(|offlineStillRead\\(app, )${floor}\\)`, "g"))];
    assert.equal(reads.length, 1, `${fn} reads ${floor} once`);
    // Its one read is in the hook that auditView runs once landed, and every audit passes that hook.
    const hook = body.slice(0, reads[0].index).match(/const (\w+) = async \(view\) => \(await $/);
    assert.ok(hook, `${fn}'s ${floor} read is an after hook`);
    const audits = auditCalls(body);
    assert.ok(audits.length >= 1, `${fn} audits a view`);
    assert.deepEqual(audits.filter((c) => c.args[6] !== `{ after: ${hook[1]} }`).map((c) => c.args.join(", ").slice(0, 120)), [], `every audit in ${fn} passes ${hook[1]} as after`);
  }
  // The update banner's header check, likewise: read in a hook passed as after, never beside a landing that failed.
  const banner = text.slice(text.indexOf("const updateBanner = async (shot) => {"), text.indexOf("\n    };\n", text.indexOf("const updateBanner = async (shot) => {")));
  const covers = banner.match(/const (\w+) = async \(view\) => \{\n\s+const covered = await app\.run\(/);
  assert.ok(covers, "updateBanner reads the header's controls in an after hook");
  const bannerAudits = auditCalls(banner);
  assert.equal(bannerAudits.length, 1);
  assert.equal(bannerAudits[0].args[6], `{ after: ${covers[1]} }`);
  assert.ok(banner.indexOf("const covered") < bannerAudits[0].at, "the header's controls are not read before the audit");
  assert.doesNotMatch(banner.slice(bannerAudits[0].at), /const covered|update-covers-header/);
});

// Review 1 on #42506 (M1-M3): a read that settleAnimations gave up on is not taken three times more at 3s each; the
// update over offline is read where SyncChromeHost's last measure (800ms) left the bar, at rest, on its own page.
const SETTLE_BOUND = "setTimeout(() => { stop = true; done(false); }, 3000)";
const READ_ONCE = { route: true, landmark: true };
/**
 * A stand-in page for auditView: landed at once, `audit` what AUDIT_EXPR finds (nothing), `settle` what settleAnimations
 * answers, `moves` MOVES_EXPR's. `settle`, `audit`, `uux` and `cut` (FLOORS_EXPR's clipped targets) may each be a
 * function of how many times it was asked before (0 first). `scrollers`: SCROLLERS_EXPR's; `copy`, `glossary`: the
 * text floors'.
 */
const standIn = ({ settle, moves = () => ({ n: 0, running: false }), audit = [], uux = [], cut = [], scrollers = [], copy = [], glossary = [] }) => {
  const seen = { audits: 0, settles: 0 };
  let floors = 0;
  let uuxes = 0;
  const nth = (v, n) => (typeof v === "function" ? v(n) : v);
  const run = async (e) => {
    if (e === MOVES_EXPR) return moves();
    if (e.includes(SETTLE_BOUND)) return nth(settle, seen.settles++);
    if (e === AUDIT_EXPR) return nth(audit, seen.audits++);
    if (e === FLOORS_EXPR(false) || e === FLOORS_EXPR(true)) return { issues: [], taps: { measured: [], cut: nth(cut, floors++) } };
    if (e === SCROLLERS_EXPR) return scrollers;
    if (e === UUX_EXPR) return nth(uux, uuxes++);
    if (e === CRUMBS_EXPR(false) || e === CRUMBS_EXPR(true)) return [];
    if (e === COPY_FLOOR) return copy;
    if (e === GLOSSARY_FLOOR) return glossary;
    // The walk reading where a scroller was left, and scrolling it.
    const left = scrollers.find((sc) => e === `document.querySelector('[data-lint-scroll="${sc.i}"]')?.scrollTop ?? 0`);
    if (left) return left.top;
    if (e.includes("el.scrollTo({ top: ")) return true;
    if (e === "window.__lintUuxCover || null") return null;
    if (e === landingExpr({ hash: /^#\/inbox$/, el: ".main.akn" })) return READ_ONCE;
    throw new Error(`the stand-in was asked ${e.slice(0, 80)}`);
  };
  return { seen, app: { run, shot: async () => {} } };
};

test("M1: a step read while something moves is read once more past settleAnimations' bound, and no more", async () => {
  let n = 0;
  const moving = standIn({ settle: false, moves: () => ({ n: n++, running: true }) });
  const findings = [];
  await auditView(moving.app, "Inbox", "834x1112", findings, null, { hash: /^#\/inbox$/, el: ".main.akn" });
  assert.deepEqual(findings, []);
  // auditView's own settle, and the one after the moved read: false, so one read more, past the bound, stands (never
  // the read from before it; 4 reads and 3 settles before #42506 M1), and no settle after it.
  assert.deepEqual(moving.seen, { audits: 2, settles: 2 });
  // Settled (true): read again, up to MOVED_REREADS (3) more times while it still moves.
  n = 0;
  const settling = standIn({ settle: true, moves: () => ({ n: n++, running: true }) });
  await auditView(settling.app, "Inbox", "834x1112", [], null, { hash: /^#\/inbox$/, el: ".main.akn" });
  assert.deepEqual(settling.seen, { audits: 4, settles: 4 });
});

test("auditView says a view not at rest at settleAnimations' bound, and on each finding read from it", async (t) => {
  const contrast = { rule: "contrast", detail: 'span "Create" text is 2.95:1 (needs 4.5:1)' };
  const read = async (settle) => {
    const log = t.mock.method(console, "log", () => {});
    const findings = [];
    await auditView(standIn({ settle, moves: () => ({ n: 0, running: false }), audit: [contrast] }).app, "Inbox", "834x1112", findings, null, { hash: /^#\/inbox$/, el: ".main.akn" });
    const lines = log.mock.calls.map((c) => c.arguments[0]);
    log.mock.restore();
    return { findings, lines };
  };
  const view = "Inbox [834x1112 ink]";
  assert.deepEqual(await read(false), { findings: [{ view, ...contrast, detail: contrast.detail + UNSETTLED }], lines: [`layout-lint: ${view} was not at rest after 3s: read as it was`] });
  // At rest (true), or a page that did not answer the wait (null): the finding as it is, nothing said.
  for (const settle of [true, null]) assert.deepEqual(await read(settle), { findings: [{ view, ...contrast }], lines: [] });
});

// Review 1 on #63385 (Minors 1-2): what a finding says, and the view's line, are the state of the read it stands on, not
// of auditView's first settle alone; `after`'s findings say it where the view the walk left was still moving.
const INBOX = "Inbox [834x1112 ink]";
const NOT_AT_REST = [`layout-lint: ${INBOX} was not at rest after 3s: read as it was`];
const fault = (name) => ({ rule: "contrast", detail: `span "${name}" text is 2.95:1 (needs 4.5:1)` });
const at = (f) => ({ view: INBOX, ...f });
const atMoving = (f) => at({ ...f, detail: f.detail + UNSETTLED });
/** Answers in order, one each time it is asked. */
const inTurn = (...xs) => (n) => xs[n];
/** auditView over a stand-in page: its findings, what it logged, and how often it read and settled. */
async function audited(t, page, opts) {
  const log = t.mock.method(console, "log", () => {});
  try {
    const { app, seen } = standIn(page);
    const findings = [];
    await auditView(app, "Inbox", "834x1112", findings, null, { hash: /^#\/inbox$/, el: ".main.akn" }, opts);
    return { findings, lines: log.mock.calls.map((c) => c.arguments[0]), seen };
  } finally {
    log.mock.restore();
  }
}
/** MOVES_EXPR's answers where something starts under the first read alone (each read asks before and after it). */
const movesOnce = () => {
  let asked = 0;
  return () => ({ n: asked++ ? 1 : 0, running: false });
};
/** One scroller of two reads, its top and its end, left at `top`: settled by auditView, before the end, and once put back. */
const oneStep = (top = 0) => [{ i: 0, max: 100, step: 120, top }];

test("a read taken again: its own settle says whether it was at rest, never the one before it", async (t) => {
  const A = fault("A");
  // Not at rest at first, then something moved under the read and the one taken again was at rest: nothing said.
  assert.deepEqual(await audited(t, { settle: inTurn(false, true), moves: movesOnce(), audit: [A] }), { findings: [at(A)], lines: [], seen: { audits: 2, settles: 2 } });
  // The other way: at rest at first, the read taken again past the bound.
  assert.deepEqual(await audited(t, { settle: inTurn(true, false), moves: movesOnce(), audit: [A] }), { findings: [atMoving(A)], lines: NOT_AT_REST, seen: { audits: 2, settles: 2 } });
});

test("a scrolled view: each step's findings say that step's state, and the view is said once", async (t) => {
  const [A, B] = [fault("A"), fault("B")];
  const steps = (settle, ...audits) => audited(t, { settle, audit: inTurn(...audits), scrollers: oneStep() });
  const seen = { audits: 2, settles: 3 };
  assert.deepEqual(await steps(inTurn(true, false, true), [A], [B]), { findings: [at(A), atMoving(B)], lines: NOT_AT_REST, seen });
  // Two reads past the bound, still one line.
  assert.deepEqual(await steps(inTurn(false, false, false), [A], [B]), { findings: [atMoving(A), atMoving(B)], lines: NOT_AT_REST, seen });
  // The first settle's state is the first read's alone.
  assert.deepEqual(await steps(inTurn(false, true, true), [A], [B]), { findings: [atMoving(A), at(B)], lines: NOT_AT_REST, seen });
});

test("a fault read both moving and at rest is one finding, as it was measured at rest", async (t) => {
  // One dot, its place moved by the scroll; one UUX fault, its measure another at each step.
  const dot = (x) => ({ rule: "status-dot", detail: `i.dot at ${x},40` });
  const edge = (px) => ({ rule: "uux-edge-clearance", key: "bottom:div.card", detail: `div.card is ${px}px off` });
  const uux = { width: 834, view: "Inbox" };
  const both = (settle) => audited(t, { settle, audit: inTurn([dot(1)], [dot(2)]), uux: inTurn([edge(1)], [edge(2)]), scrollers: oneStep() });
  const rest = await both(inTurn(true, false, true));
  assert.deepEqual(rest.findings, [at(dot(1)), at({ ...edge(1), uux })], "at rest first");
  assert.deepEqual(rest.lines, NOT_AT_REST, "a read past the bound stood, so the view is said");
  assert.deepEqual((await both(inTurn(false, true, true))).findings, [at(dot(2)), at({ ...edge(2), uux })], "moving first");
  assert.deepEqual((await both(inTurn(false, false, true))).findings, [atMoving(dot(1)), atMoving({ ...edge(1), uux })], "never at rest");
});

test("a target cut at every step says it only where no step cut it at rest", async (t) => {
  const tap = (px) => ({ key: "button.x", detail: `button.x tap area is ${px}px` });
  const said = (px) => ({ rule: "touch-target", detail: tap(px).detail });
  const cuts = async (settle) => (await audited(t, { settle, cut: inTurn([tap(20)], [tap(30)]), scrollers: oneStep() })).findings;
  assert.deepEqual(await cuts(inTurn(true, false, true)), [at(said(20))]);
  assert.deepEqual(await cuts(inTurn(false, true, true)), [at(said(30))]);
  assert.deepEqual(await cuts(inTurn(false, false, true)), [atMoving(said(20))]);
});

test("a view left scrolled: the settle at its top is the first read's, not auditView's", async (t) => {
  const [A, B] = [fault("A"), fault("B")];
  // Settled by auditView, at the top, before the end and once put back.
  const left = (settle) => audited(t, { settle, audit: inTurn([A], [B]), scrollers: oneStep(40) });
  const seen = { audits: 2, settles: 4 };
  assert.deepEqual(await left(inTurn(true, false, true, true)), { findings: [atMoving(A), at(B)], lines: NOT_AT_REST, seen });
  assert.deepEqual(await left(inTurn(false, true, true, true)), { findings: [at(A), at(B)], lines: [], seen });
});

test("after's findings say it where the view the walk left was not at rest; the copy and glossary floors never do", async (t) => {
  const A = fault("A");
  const mine = { view: INBOX, rule: "update-covers-header", detail: "Search is under the banner", key: "kept" };
  const already = { ...mine, detail: `Queue is under the banner${UNSETTLED}` };
  const bare = { view: INBOX, rule: "update-covers-header" };
  const after = async () => [mine, already, bare];
  const retired = { rule: "uux-glossary", key: "needs you", detail: 'says "Needs You"' };
  const floors = [at({ rule: "copy-floor", detail: "a mid-dot: a" }), at({ ...retired, uux: { width: 834, view: "Inbox" } })];
  const page = { audit: [A], copy: ["a mid-dot: a"], glossary: [retired] };
  const moving = [{ ...mine, detail: mine.detail + UNSETTLED }, already, bare];
  const clean = [mine, already, bare];
  // Nothing scrolls: the state of the read that stood, taken again or not.
  assert.deepEqual(await audited(t, { ...page, settle: false }, { after }), { findings: [atMoving(A), ...floors, ...moving], lines: NOT_AT_REST, seen: { audits: 1, settles: 1 } });
  assert.deepEqual(await audited(t, { ...page, settle: true }, { after }), { findings: [at(A), ...floors, ...clean], lines: [], seen: { audits: 1, settles: 1 } });
  assert.deepEqual((await audited(t, { ...page, settle: inTurn(false, true), moves: movesOnce() }, { after })).findings, [at(A), ...floors, ...clean]);
  assert.deepEqual((await audited(t, { ...page, settle: inTurn(true, false), moves: movesOnce() }, { after })).findings, [atMoving(A), ...floors, ...moving]);
  // Scrolled: the settle once every scroller is put back, whatever the steps were.
  const scrolled = { ...page, scrollers: oneStep() };
  const seen = { audits: 2, settles: 3 };
  assert.deepEqual(await audited(t, { ...scrolled, settle: inTurn(true, true, false) }, { after }), { findings: [at(A), ...floors, ...moving], lines: NOT_AT_REST, seen });
  assert.deepEqual(await audited(t, { ...scrolled, settle: inTurn(false, false, true) }, { after }), { findings: [atMoving(A), ...floors, ...clean], lines: NOT_AT_REST, seen });
  // With no hook the text floors and the shot still read the view as the walk left it: said.
  assert.deepEqual((await audited(t, { ...scrolled, settle: inTurn(true, true, false) })).lines, NOT_AT_REST);
});

// Review 1 on #64594 (Minors 1-2).
test("after's finding whose detail is no string is left as it is, never thrown on, where the view was not at rest", async (t) => {
  const odd = [{ px: 3 }, 7, ["a"], true].map((detail) => ({ view: INBOX, rule: "update-covers-header", detail }));
  const said = { view: INBOX, rule: "update-covers-header", detail: "Search is under the banner" };
  const { findings } = await audited(t, { settle: false }, { after: async () => [...odd, said] });
  assert.deepEqual(findings, [...odd, { ...said, detail: said.detail + UNSETTLED }]);
});

test("a walk that fails while a view is read says that view was not at rest, and never of the next one", async (t) => {
  const gone = () => {
    throw new Error("the page stopped answering");
  };
  const NOTE = /the view audited last: Inbox \[834x1112 ink\] \(\d+s before it failed\), not at rest after 3s before its first read$/;
  const CLEAN = /the view audited last: \S+ \[834x1112 ink\] \(\d+s before it failed\)$/;
  await assert.rejects(audited(t, { settle: false, audit: gone }), /the page stopped answering/);
  assert.match(failedAt(), NOTE);
  // At rest, then failing at the same read: nothing said of it.
  await assert.rejects(audited(t, { settle: true, audit: gone }), /the page stopped answering/);
  assert.match(failedAt(), CLEAN);
  // Set again, then a view that never lands, so never settles: the one before's is not carried over.
  await assert.rejects(audited(t, { settle: false, audit: gone }), /the page stopped answering/);
  assert.match(failedAt(), NOTE);
  await auditView(fakeApp({ hash: "#/inbox", route: false, landmark: false, drawn: 0 }), "Queue", "834x1112", [], null, { ...QUEUE, ms: 0 });
  assert.match(failedAt(), CLEAN);
});

test("M3: the update over offline is placed only past SyncChromeHost's 800ms measure, and read where it stays", async (t0) => {
  const text = readFileSync(LINT, "utf8");
  assert.match(readFileSync(join(here, "../src/shell/InitialSync.tsx"), "utf8"), /const late = \[setTimeout\(measure, 250\), setTimeout\(measure, 800\)\];/, "SyncChromeHost's last measure is still 800ms in");
  assert.match(text, /const LATE_MEASURE_MS = 1000;/);
  // Two equal reads at once are not enough: none is taken before `since` + 1s, when the 800ms measure has run.
  let reads = [];
  const since = Date.now();
  const still = { run: async (e) => (e.includes(SETTLE_BOUND) ? true : (reads.push(Date.now() - since), '["0px"]')) };
  assert.equal(await offlinePlaced(still, since), true);
  assert.equal(reads.length, 2);
  // Past the 800ms measure with LATE_MEASURE_MS' margin: a little slack for setTimeout/Date.now() rounding (a 1000ms
  // sleep can read 999ms), never so much that a read before the 800ms measure passes.
  assert.ok(reads[0] >= 1000 - 5 && reads[0] > 800, `the first read ${reads[0]}ms after offline was put up, before its last measure`);
  // A bar that never stops moving: false at its bound, for the walk to say.
  let k = 0;
  const t = Date.now();
  assert.equal(await offlinePlaced({ run: async (e) => (e.includes(SETTLE_BOUND) ? true : `["${k++}px"]`) }, Date.now() - 1000), false);
  assert.ok(Date.now() - t >= 2900, "given its 3s");
  // A loaded box whose frames stall: each settle spends the whole 3s bound (false), so the 3s are gone by the first read.
  // That read is still compared with another before anything is said to move.
  const stalled = async (place) => {
    const reads = [];
    const clock = t0.mock.method(Date, "now", () => now);
    let now = 0;
    try {
      const placed = await offlinePlaced({ run: async (e) => (e.includes(SETTLE_BOUND) ? ((now += 3000), false) : place(reads.length)) }, -1000, reads);
      return { placed, reads, now };
    } finally {
      clock.mock.restore();
    }
  };
  assert.deepEqual(await stalled(() => '["52px"]'), { placed: true, reads: ['["52px"]'], now: 6000 }, "standing still: placed on its second read");
  // Moving at every read: said, after four reads and no more, each handed back for the finding.
  assert.deepEqual(await stalled((n) => `["${n}px"]`), { placed: false, reads: ['["0px"]', '["1px"]', '["2px"]', '["3px"]'], now: 12000 });
  // The after hook's read: taken again when the bar moved under it with no animation (a measure), or something started.
  const state = (n, at) => [{ n, running: false }, `["${at}px"]`];
  const answers = [state(0, 10), ["overlap"], state(0, 12), state(0, 12), [], state(0, 12)];
  const asked = [];
  const app = {
    run: async (e) => {
      if (e.includes(SETTLE_BOUND)) return (asked.push("settle"), true);
      asked.push(e === "UPDATE_OFFLINE" ? "read" : "state");
      return answers.shift();
    },
  };
  assert.deepEqual(await offlineStillRead(app, "UPDATE_OFFLINE"), [], "the read the bar moved under is taken again at rest");
  assert.deepEqual(asked, ["state", "read", "state", "settle", "state", "read", "state"]);
  // Still from the first read: it stands. Moving at settleAnimations' bound: one read more, past the bound, stands
  // (never the read from before it), no 3s more.
  assert.deepEqual(await offlineStillRead({ run: async (e) => (e === "X" ? ["a"] : state(0, 0)) }, "X"), ["a"]);
  let m = 0;
  let settles = 0;
  const xs = [["b"], ["c"]];
  const bound = { run: async (e) => (e.includes(SETTLE_BOUND) ? (settles++, false) : e === "X" ? xs.shift() : state(m++, 0)) };
  assert.deepEqual(await offlineStillRead(bound, "X"), ["c"], "the read past the bound, not the one before it");
  assert.equal(settles, 1);
  assert.equal(xs.length, 0, "read twice: before the bound and once past it");
});

test("M2-M3: updateOfflineViews says a landing that failed and skips it, and says a bar that never placed", () => {
  const body = fnBody(readFileSync(LINT, "utf8"), "updateOfflineViews");
  // The landing's own finding (missing-view), its shot dropped, the view skipped: never `landed(…, [])`.
  assert.doesNotMatch(body, /landed\([^;]*,\s*\[\]\)/);
  assert.match(body, /if \(!\(await landed\(app, AT\[slug\], view, findings\)\)\) \{\s*dropShots\(shotName\);\s*continue;\s*\}/);
  // offlinePlaced's false is said, never dropped; its clock starts once offline is up.
  assert.match(body, /await sync\(\{ phase: "offline", initial: false \}\);\s*const since = Date\.now\(\);/);
  assert.match(body, /const reads = \[\];\s*if \(!\(await offlinePlaced\(app, since, reads\)\)\) findings\.push\(\{ view, rule: "update-covers-offline"[^\n]*reads\.slice\(-2\)/);
});

test("every walk clears its mode's earlier shots as the mode starts, so no skip leaves one behind", () => {
  const text = readFileSync(LINT, "utf8");
  // Wherever a walk starts a mode, it clears that mode's shots first: the main walk all of them, the mobile app's update, a project's Overview, Wave B, the setup guide's three, low-bandwidth mode and the Terminal's their own.
  const starts = [...text.matchAll(/\n(\s*)MODE = mode;\n\s*([^\n]*)/g)].map((m) => m[2]);
  assert.deepEqual(starts, ["clearModeShots(mode, \"09o-mobile-ota-\");", "clearModeShots(mode, \"10g-overview-\");", "clearModeShots(mode, \"10b-int-\");", "clearModeShots(mode, \"10d-perm-\");", "clearModeShots(mode, \"10h-guide-\");", "clearModeShots(mode, \"10f-low-\");", "clearModeShots(mode, \"10e-past-\");", "clearModeShots(mode, \"10c-term-\");", "clearModeShots(mode);"]);
  // The mobile app's update's are all `09o-mobile-ota-`, at the two widths it is drawn at, as the main walk takes them:
  // never `09o-` alone, which the setup guide's are too.
  const slugs = (body) => [...body.matchAll(/"(09o-mobile-ota-[^"]*)"\]/g)].map((m) => m[1]);
  assert.deepEqual(slugs(fnBody(text, "mobileOtaWalk")), ["09o-mobile-ota-834", "09o-mobile-ota-390"]);
  assert.deepEqual(slugs(fnBody(text, "main")), slugs(fnBody(text, "mobileOtaWalk")));
  // Wave B's shots are all `10b-int-`, so clearing its own leaves the main walk's and takes every one it would retake.
  const waveB = fnBody(text, "waveBWalk");
  assert.match(waveB, /const shot = \(s\) => shotsDir && `10b-int-\$\{tag\}-\$\{s\}`;/);
  assert.deepEqual(auditCalls(waveB).map((c) => c.args[4]), ["shot"]);
  // Permissions' are all `10d-perm-`: the view it audits, and the one that never drew.
  const perms = fnBody(text, "permissionsWalk");
  const permShot = "shotsDir && `10d-perm-${tag}-${shot}`";
  assert.deepEqual(auditCalls(perms).map((c) => c.args[4]), [permShot]);
  assert.equal(perms.split(permShot).length - 1, 2, "the missing view's shot named as the audited one's");
  // And on disk: a mode's shots (or a prefix of them) go; the other mode's, other files, and look-alike names stay.
  const dir = mkdtempSync(join(tmpdir(), "pill-lint-shots-"));
  try {
    const files = ["ink-01-home.png", "ink-06-sys-3a-harness-account.png", "ink-10b-int-1440-root.png", "paper-01-home.png", "paper-10b-int-390-root.png", "inkwell-01.png", "ink-notes.txt"];
    for (const f of files) writeFileSync(join(dir, f), "png");
    const left = () => files.filter((f) => existsSync(join(dir, f)));
    clearModeShots("ink");
    assert.deepEqual(left(), files, "no --shots folder (lintShotsTo unset): nothing removed");
    lintShotsTo(dir);
    clearModeShots("ink", "10b-int-");
    assert.deepEqual(left(), files.filter((f) => f !== "ink-10b-int-1440-root.png"));
    clearModeShots("ink");
    assert.deepEqual(left(), ["paper-01-home.png", "paper-10b-int-390-root.png", "inkwell-01.png", "ink-notes.txt"]);
    clearModeShots("paper");
    assert.deepEqual(left(), ["inkwell-01.png", "ink-notes.txt"]);
    lintShotsTo(join(dir, "not-made"));
    clearModeShots("ink");
  } finally {
    lintShotsTo(null);
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a walk that skips a view says so through missingView, so its stale shot goes with it", () => {
  const text = readFileSync(LINT, "utf8");
  // Every missingView site names the shot(s) it skips (mode-start clearing aside, a skip mid-mode still drops its own).
  const sites = callsOf(text, "missingView(findings, ").filter((c) => !/function $/.test(text.slice(c.at - 9, c.at)));
  assert.ok(sites.length >= 20, `${sites.length} missingView sites found`);
  assert.deepEqual(sites.filter((c) => c.args.length < 3 || c.args.slice(2).some((a) => !a)).map((c) => `line ${c.line}: ${c.args.join(", ").slice(0, 120)}`), [], "a missingView naming no shot");
  // The skips the walk makes before it can audit: each one a missingView naming the shot(s) it skips.
  for (const [detail, shot] of [
    ["no row in the Inbox opens", "shot"],
    ["no contact to open", "shot && `${shot}-chat`"],
    ["the file did not open", "shot && `${shot}-file`"],
    ["no Desk at the composer", "shot && `${shot}-${i}`"],
    ["no thread waits in the queue", "shot"],
    ["never drew: ", "shot"],
    ["the contact wiki shows fewer than its three docs", "shot && `${shot}-list`, shot && `${shot}-doc`"],
    ["the doc did not open", "shot && `${shot}-doc`"],
    ["no Member wikis", "wikiShot"],
    ["Remove said nothing of what it deletes", "wikiShot"],
  ]) {
    const at = text.indexOf(detail);
    assert.ok(at >= 0, detail);
    const line = text.slice(text.lastIndexOf("\n", at), text.indexOf("\n", at));
    assert.match(line, /missingView\(findings, /, `${detail}: through missingView`);
    assert.ok(line.includes(shot), `${detail}: skips ${shot}`);
  }
  // The landings checked before a view (the Inbox before an ask, Usage's figure, Noor's chat) drop its shot when they fail.
  assert.match(text, /`Needs you, before \$\{name\} \[1440x900 \$\{MODE\}\]`, findings\)\)\) \{\n\s+dropShots\(shot\);\n\s+continue;/);
  assert.match(text, /`Usage \[\$\{size\} \$\{MODE\}\]`, findings\)\)\) return dropShots\(shot\);/);
  assert.match(text, /`Channel chat \[\$\{size\} \$\{MODE\}\]`, findings\)\)\) return dropShots\(shot && `\$\{shot\}-chat`\);/);
  // A Member wikis group's shot is numbered before its checks, so a skipped group never hands its number to the next.
  const wikis = text.slice(text.indexOf('["Approved, Trusted group"'), text.indexOf("window.__pill.assistant.clear()", text.indexOf('["Approved, Trusted group"')));
  assert.ok(wikis.indexOf("const wikiShot") < wikis.indexOf("no Member wikis"));
  assert.equal((wikis.match(/\+\+i/g) ?? []).length, 1);
});

/**
 * The landing of the one audit shot as `shot` (its expression) among `calls`: two audits under one shot would write
 * one file for both (the second over the first), so a shared shot fails here rather than one being read as both.
 */
const landingOf = (calls, shot) => {
  const all = calls.filter((c) => c.args[4] === shot);
  assert.equal(all.length, 1, `${shot}: ${all.length} audits shot under it (${all.map((c) => `line ${c.line}`).join(", ")})`);
  return all[0].args[5];
};

test("landingOf: one audit's landing by its shot, a shot two audits share refused", () => {
  const calls = auditCalls('await auditView(app, "A", vp, findings, "01-a", AT.a);\nawait auditView(app, "B", vp, findings, "02-b", AT.b);\nawait auditView(app, "C", vp, findings, "02-b", AT.c);');
  assert.equal(landingOf(calls, '"01-a"'), "AT.a");
  assert.throws(() => landingOf(calls, '"02-b"'), /"02-b": 2 audits shot under it \(line 2, line 3\)/);
  assert.throws(() => landingOf(calls, '"03-c"'), /0 audits/);
});

test("the tighter landmarks: Claude Code's page by its title, the asks thread by its perch, Member wikis by Remove's warning", () => {
  const text = readFileSync(LINT, "utf8");
  const calls = auditCalls(text);
  // Claude Code's page is audited through Models' page(): its landing is that call's last argument.
  assert.ok(text.includes('"06-sys-3a-harness-account", { hash: UNDER_MODELS, el: ".us-page:has(.hx-page) #us-t", text: /^Claude$/ });'));
  assert.equal(landingOf(calls, "shot && `${shot}-${i}`"), '{ ...AT.thread(id), el: i === 1 ? ".th .msgs > .desk-perched" : ".th #th-title" }');
  assert.match(landingOf(calls, "wikiShot"), /el: "\.asx \.adp:has\(\[data-sec=member-wikis\]\) \.arm \.arw" \}$/);
});

test("the Desktop Inbox asks and Queue open their own screens: no retired button, each landing on its own address", () => {
  const text = readFileSync(LINT, "utf8");
  // The retired steps: "Yours to do" (a group that is no more) and the top-level Queue button (gone since the U1 nav).
  assert.doesNotMatch(text, /Yours to do/);
  assert.doesNotMatch(text, /find\(\(b\) => \/Queue\/i\.test\(b\.getAttribute\('aria-label'\)/);
  const desk = auditCalls(text).filter((c) => c.args[2] === '"1440x900"');
  assert.equal(landingOf(desk, '"02-needs-you"'), "AT.inbox");
  assert.equal(landingOf(desk, '"03-queue"'), "AT.queue");
  // The two asks: opened from their rows (folded groups unfolded first), each at its own `#/inbox/<ask>`.
  assert.deepEqual(desk.filter((c) => c.args[5] === "AT.ask(opened.id)").map((c) => c.args.slice(1, 5)), [["name", '"1440x900"', "findings", "shot"]]);
  assert.match(text, /\["Needs you > Text ask", "Is a nightly rebuild enough\?", "02b-needs-text-ask"\]/);
  assert.match(text, /\["Needs you > Multi ask", "Tighten how changes are reviewed", "02c-needs-multi-ask"\]/);
  assert.match(text, /button\.lk\.sa\.num/);
});

test("a landing in a page: the address and a shown landmark saying its words, or not there", BROWSER, async () => {
  const p = await page(1440, 900);
  try {
    const at = async (html, hash, want = QUEUE) => {
      await p.run(`(() => { location.hash = ${JSON.stringify(hash)}; document.body.innerHTML = ${JSON.stringify(html)}; return true; })()`);
      return p.run(landingExpr(want));
    };
    const queue = '<div class="main s10h"><header class="mh"><h1>Queue</h1></header></div>';
    assert.deepEqual(await at(queue, "#/queue"), { hash: "#/queue", route: true, landmark: true, drawn: 1 });
    // The Inbox left on screen: neither its address nor its landmark is the Queue's.
    assert.deepEqual(await at('<div class="main akn"><h1>Inbox</h1></div>', "#/inbox"), { hash: "#/inbox", route: false, landmark: false, drawn: 0 });
    // The Queue's landmark hidden, or saying other words, is not the Queue.
    assert.equal((await at(queue.replace('class="main s10h"', 'class="main s10h" style="display:none"'), "#/queue")).landmark, false);
    assert.equal((await at(queue.replace(">Queue<", ">Queued work<"), "#/queue")).landmark, false);
    // An ask open on its own, by its id.
    const ask = { hash: /^#\/(inbox|needs)\/ask_1$/, el: '.main.akv[data-ask="ask_1"]' };
    assert.equal((await at('<div class="main nar akv" data-ask="ask_1"><h1>Is a nightly rebuild enough?</h1></div>', "#/inbox/ask_1", ask)).landmark, true);
    assert.deepEqual(await at('<div class="main nar akv" data-ask="ask_2"><h1>Tighten</h1></div>', "#/inbox/ask_2", ask), { hash: "#/inbox/ask_2", route: false, landmark: false, drawn: 0 });
    // A landmark no page can match (a selector that is not one): landed says the landing threw, with the page's words.
    const threw = [];
    assert.equal(await landed({ run: p.run }, { hash: /^#\/queue$/, el: ".main[[", ms: 50 }, "Queue [1440x900 ink]", threw, { every: 10 }), false);
    assert.match(threw[0].detail, /the landing threw \(SyntaxError: .*not a valid selector/);
    assert.doesNotMatch(threw[0].detail, /did not answer/);
    // :has() in a landmark (Claude Code's page) is read by the page.
    assert.equal((await at('<div class="us-page"><h1 id="us-t">Claude</h1><div class="hx-page">x</div></div>', "#/settings/models/claude", { hash: /^#\/settings\/models\/./, el: ".us-page:has(.hx-page) #us-t", text: /^Claude$/ })).landmark, true);
    assert.equal((await at('<div class="us-page"><h1 id="us-t">Claude</h1></div>', "#/settings/models/claude", { hash: /^#\/settings\/models\/./, el: ".us-page:has(.hx-page) #us-t", text: /^Claude$/ })).landmark, false);
    // And auditView on that page: the Queue measured and shot where it is the Queue, a missing view where it is not.
    const dir = mkdtempSync(join(tmpdir(), "pill-lint-shots-"));
    try {
      lintShotsTo(dir);
      const shots = [];
      const app = { run: p.run, shot: async (path) => (shots.push(path), writeFileSync(path, "png")) };
      const findings = [];
      await at(queue, "#/queue");
      await auditView(app, "Queue", "1440x900", findings, "03-queue", QUEUE);
      assert.deepEqual(findings.filter((f) => f.rule === "missing-view"), []);
      assert.deepEqual(shots, [join(dir, "ink-03-queue.png")]);
      await at('<div class="main akn"><h1>Inbox</h1></div>', "#/inbox");
      await auditView(app, "Queue", "1440x900", findings, "03-queue", QUEUE);
      assert.deepEqual(findings.filter((f) => f.rule === "missing-view").map((f) => f.view), ["Queue [1440x900 ink]"]);
      assert.equal(shots.length, 1, "no shot of the Inbox as the Queue");
      assert.equal(existsSync(join(dir, "ink-03-queue.png")), false);
    } finally {
      lintShotsTo(null);
      rmSync(dir, { recursive: true, force: true });
    }
  } finally {
    await p.close();
  }
});

// A discussion's docked question lets a finger through to the messages and takes the tap that lands there: it is measured
// as what takes it, over a button of theirs too, and as covered by whatever is drawn over both.
test("a docked question that lets a finger through is no overlap and no small target; one drawn over by a layer is", BROWSER, async () => {
  const { audit, floors } = scraped();
  const p = await page(390, 844);
  try {
    const draw = (docked, over = "") =>
      p.run(`(document.body.innerHTML = '<main class="th" style="position:relative;color:#000;background:#fff"><div class="rdk" style="position:relative;z-index:30;height:0"><div class="rdk-in" style="position:absolute;top:0;left:0;right:0;padding-top:8px;pointer-events:none"><button class="rdk-q" style="display:block;margin:0 0 0 auto;width:163px;height:36px;border:0;color:#000;background:#fff;pointer-events:${docked}">The question</button></div></div><div class="msgs" style="height:600px;overflow:auto"><button style="display:block;width:100%;height:60px;border:0;color:#000;background:#fff">Under it</button></div>${over}</main>', true)`);
    const found = async () => [...(await p.run(audit)), ...(await p.run(floors(true))).issues].filter((x) => /rdk-q/.test(x.detail)).map((x) => x.rule);
    await draw("none");
    assert.deepEqual(await found(), []);
    await draw("none", '<div style="position:absolute;z-index:40;top:0;left:0;right:0;height:60px;background:#fff"></div>');
    assert.ok((await found()).includes("touch-target"), "covered by a layer of its own, it is said");
    // With a mouse it takes its own press: over the messages it is a layer; over anything else of the pane (a preview
    // moved there, its stop) it is two controls that meet; under a dialog it is what lies under.
    const over = (role, z) => `<div ${role} style="position:absolute;z-index:${z};top:0;right:0;width:216px;height:60px;background:#fff"><button class="cua-stop" style="display:block;margin:4px 8px;width:200px;height:44px;border:0;color:#000;background:#fff">Stop computer use</button></div>`;
    const meets = async (what) => (await p.run(audit)).filter((x) => x.rule === "overlapping-controls" && /rdk-q/.test(x.detail) && x.detail.includes(what)).length;
    await draw("auto");
    assert.equal(await meets("Under it"), 0, "over a message's own control");
    for (const z of [6, 40]) {
      await draw("auto", over("", z));
      assert.equal(await meets("Stop computer use"), 1, `a preview's stop met by the docked question, the preview at ${z}`);
    }
    await draw("auto", over('role="dialog"', 40));
    assert.equal(await meets("Stop computer use"), 0, "a dialog laid over it");
  } finally {
    await p.close();
  }
});
