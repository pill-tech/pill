// One model picker everywhere, fast, and the page behind as it should be (B7), against a real hub: the composer,
// Settings' Default model, the Assistant's model, a project's role and a routine all open the same kit picker (harness,
// model and effort in one place, spec 5.4); a picker that is shut draws no list; opening, searching and closing take a
// frame or two, opening costs well under 50ms of script, and a search redraws no row it keeps. On a phone the picker
// is a sheet that holds the page behind (dark and light) and gives it back the moment it closes (a drag on its scrim
// moves neither the page nor the sheet, a tap on it shuts the sheet); on an iPad and the
// desktop it is a popover that leaves the page live (`modal="trap-focus"`: no inert, no lock), its own list keeping
// its scroll. The phone's place sheet holds the page and lets it go, and a picker whose panel goes while open (its
// thread moved into a project) never leaves the page frozen.
//
// Dropped from the legacy modal's tests: the scrim and title drags on an iPad, and the desktop wheel hold. The desktop
// and iPad picker is a popover now, with no scrim and no page hold, by design (spec 5.4, Review 1 M6); the phone's
// sheet keeps the hold, and is tested here.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { MP, chipEffort, chipName, closePicker, isOpen, openPicker, pickRow, rowOf } from "./model-picker-ui.mjs";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`): the demo's is
// told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2" });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const ROWS = `${MP} .u-mp-row`;
const COMPOSER = `document.querySelector('.comp .u-mp-chip')`;
const locks = `[document.documentElement.style.overflow, document.body.style.overflow]`;

// Settings is a place now (UNIFIED_SPEC 7.12): Default model is Models' "Defaults" (`#/settings/models`), the
// Assistant's model sits in the Assistant's bar (R2), and a project's roles are a page of their own.
const MODELS = `__pill.go({ project: null, screen: { kind: "settings-page", area: "models" } })`;
const DM = `document.querySelector('.us-page .u-set-models .u-mp-chip[aria-label^="Default model"]')`;
const NEW_ROUTINE = `[...document.querySelectorAll('.main button')].find((b) => b.getAttribute('aria-label') === 'New routine' || b.textContent.trim() === 'New routine')`;

/** The app at a width, in dark or light, at Home's new thread. */
async function at(app, width, height, mode = "ink") {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && document.documentElement.dataset.mode !== undefined`, 30_000);
  if (mode === "paper") await app.until(`document.documentElement.dataset.mode === 'paper'`, 10_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
}

/** Opens the picker its chip names and waits for its rows. */
async function open(app, chip) {
  await openPicker(app, `(${chip})`, 20_000);
  await app.until(`!!document.querySelector(${J(ROWS)}) || !!document.querySelector('${MP} .u-mp-none')?.textContent`, 15_000);
}
/** Shut: its Close on a phone's sheet, else Escape. */
async function shut(app) {
  if (await app.run(`!!document.querySelector('${MP} .u-mp-sheet-h [aria-label=Close]')`)) {
    await app.run(`document.querySelector('${MP} .u-mp-sheet-h [aria-label=Close]').click()`);
    await app.until(`!${isOpen}`, 5_000);
  } else await closePicker(app);
}

/** What every one of the pickers shows: the one box, named, a search, the strip, and rows naming model and harness. */
async function sameBox(app, where) {
  const face = await app.run(`(() => {
    const d = document.querySelector(${J(MP)});
    // A picker that can go back to what it inherits (a routine's Default model) offers that first, with no harness.
    const rows = [...d.querySelectorAll('.u-mp-row')].filter((o) => o.dataset.k !== '');
    return { named: !!d.getAttribute('aria-label'), search: !!d.querySelector('input.u-mp-q[type=search]'), strip: d.querySelectorAll('.u-mp-views .u-mp-view').length >= 2, add: d.querySelector('.u-mp-add')?.getAttribute('href'),
      rows: rows.length, harnessed: rows.every((o) => !!o.querySelector('.u-mp-n') && !!o.querySelector('.u-mp-pick > .u-mp-mk') && (o.querySelector('.u-mp-pick').getAttribute('aria-label') ?? '').split(', ').length >= 2), boxes: document.querySelectorAll(${J(MP)}).length };
  })()`);
  assert.deepEqual({ ...face, rows: face.rows > 0 }, { named: true, search: true, strip: true, add: "#/settings/models", rows: true, harnessed: true, boxes: 1 }, `${where}: ${J(face)}`);
}
/** A model with efforts picked: the picker stays open on its dock, with the model's efforts on its slider. */
async function effortStep(app, where) {
  await pickRow(app, "Sonnet 5.5", undefined, 10_000);
  await app.until(`!!document.querySelector('${MP} .u-mp-dock:not([hidden]) .u-mp-sl')`, 5_000).catch(() => assert.fail(`${where}: no dock with an effort slider`));
  assert.ok(await app.run(isOpen), `${where}: still open on its dock`);
  const efforts = await app.run(`[...document.querySelectorAll('${MP} .u-mp-stop')].map((e) => e.textContent.trim())`);
  assert.ok(efforts.length > 0, `${where}: efforts ${J(efforts)}`);
  return efforts;
}

test("one picker everywhere: the composer, Default model, Assistant model, a role and a routine pick harness, model and effort in the same box", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await at(app, 1440, 900);

    step("the composer");
    await open(app, COMPOSER);
    await sameBox(app, "composer");
    await effortStep(app, "composer");
    await shut(app);

    step("Settings, Models: Default model, its effort picked with one press on a bar");
    await app.run(MODELS);
    await open(app, DM);
    await sameBox(app, "Default model");
    const efforts = await effortStep(app, "Default model");
    const pick = efforts.includes("High") ? "High" : efforts[0];
    await app.run(`${rowOf("Sonnet 5.5")}.querySelector(${J(`.u-mp-bar[aria-label="Effort for Sonnet 5.5: ${pick}"]`)}).click()`);
    await app.until(`!${isOpen}`, 5_000);
    await app.until(`${chipName(DM)} === 'Sonnet 5.5' && ${chipEffort(DM)} === ${J(pick)}`, 10_000);

    step("the Assistant's bar: Assistant model");
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant" } })`);
    await open(app, `document.querySelector('.amh .amm .u-mp-chip')`);
    await sameBox(app, "Assistant model");
    await effortStep(app, "Assistant model");
    await shut(app);

    step("a project's role");
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "roles" } })`);
    await open(app, `document.querySelector('.main .rlc .rlm .u-mp-chip')`);
    await sameBox(app, "role");
    await effortStep(app, "role");
    await shut(app);

    step("a routine's form: the model, and where it runs as its own chip");
    await app.run(`__pill.go({ project: null, screen: { kind: "runs" } })`);
    await app.until(`!!${NEW_ROUTINE}`, 20_000);
    await app.run(`${NEW_ROUTINE}.click()`);
    await open(app, `document.querySelector('.main .rt-form .u-mp-chip')`);
    await sameBox(app, "routine");
    // Its first row goes back to the default model: it has no harness.
    assert.equal(await app.run(`document.querySelector('${MP} .u-mp-row[data-k=""] .u-mp-n')?.textContent`), "Default model", "routine: a first row that picks none");
    await effortStep(app, "routine");
    await shut(app);
  } finally {
    await app.close();
  }
});

/**
 * Opens the composer's picker, searches, clears and closes it, timing each; the open's own script (the click, as
 * dispatched, until it returns) is timed alone too. Long tasks and long frames are counted.
 */
const MEASURE = (phoneSheet) => `(async () => {
  const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
  const long = [];
  let po;
  try { po = new PerformanceObserver((l) => long.push(...l.getEntries().map((e) => Math.round(e.duration)))); po.observe({ entryTypes: ['longtask'] }); } catch {}
  const loaf = [];
  let po2;
  try {
    po2 = new PerformanceObserver((l) => loaf.push(...l.getEntries().map((e) => ({ d: Math.round(e.duration), styleLayout: Math.round(e.startTime + e.duration - (e.styleAndLayoutStart || e.startTime + e.duration)), scripts: (e.scripts ?? []).map((x) => ({ at: String(x.sourceURL || '').split('/').pop() + ':' + (x.sourceFunctionName || '?') + '@' + x.sourceCharPosition, by: x.invoker, d: Math.round(x.duration), forced: Math.round(x.forcedStyleAndLayoutDuration || 0) })).sort((a, b) => b.d - a.d).slice(0, 3) }))));
    po2.observe({ type: 'long-animation-frame' });
  } catch {}
  const rows = () => [...document.querySelectorAll(${J(ROWS)})];
  const until = async (ok) => { const t = performance.now(); for (let i = 0; i < 600; i++) { await frame(); if (ok()) return Math.round(performance.now() - t); } return null; };
  await frame();
  const chip = document.querySelector('.comp .u-mp-chip');
  const t0 = performance.now();
  chip.click();
  // The open's own script: the press and every update it queued (Solid may flush in a microtask), to a zero timer.
  // An upper bound: the timer's own wait is in it too.
  await new Promise((r) => setTimeout(r, 0));
  const clickMs = Math.round((performance.now() - t0) * 10) / 10;
  const drawnInClick = rows().length > 0;
  const openMs = await until(() => rows().length > 0);
  const first = rows();
  const firstKeys = new Set(first.map((o) => o.dataset.k));
  first.forEach((o) => (o.__kept = true));
  const input = document.querySelector(${J(`${MP} .u-mp-q`)});
  const type = (v) => { input.value = v; input.dispatchEvent(new Event('input', { bubbles: true })); };
  let t = performance.now();
  type('sonnet');
  const findMs = await until(() => rows().length > 0 && rows().every((o) => /sonnet/i.test(o.querySelector('.u-mp-n').textContent)));
  // A row the search keeps from the view before it is the very node drawn then: none drawn again.
  const foundKept = rows().filter((o) => firstKeys.has(o.dataset.k)).every((o) => o.__kept);
  type('');
  await until(() => rows().length === first.length);
  t = performance.now();
  // Shut as a person would: the sheet's Close on a phone, a press on the chip on the desktop.
  (${phoneSheet} ? document.querySelector(${J(`${MP} .u-mp-sheet-h [aria-label=Close]`)}) : chip).click();
  const closeMs = await until(() => !document.querySelector(${J(MP)}) && !document.querySelector('.col')?.closest('[inert]'));
  po?.disconnect();
  po2?.disconnect();
  return { clickMs, drawnInClick, openMs, findMs, closeMs, foundKept, rows: first.length, long, loaf, total: Math.round(performance.now() - t0) };
})()`;

/**
 * This host's speed, by a fixed workload in the page, in a shadow root of its own so the app's CSS (and a regression
 * in it) never moves it: a list's data built and sorted, its styled flex rows stamped from a template, laid out and
 * taken away, as a picker's open does. The median of 5 after a warmup. The open budgets (50ms, Roles' 200ms, as on a
 * fast boat.dev EPYC) grow with it on a slower host, never below them and at most SCALE_CAP times, so a slow open still
 * fails.
 */
const REF_BASELINE_MS = 12;
const SCALE_CAP = 4;
const CALIBRATE = `(() => {
  const host = document.createElement('div');
  host.style.cssText = 'position:fixed;left:-10000px;top:0;width:360px;height:600px;contain:strict;visibility:hidden';
  const root = host.attachShadow({ mode: 'open' });
  root.innerHTML = '<style>.w{display:flex;flex-direction:column;font:13px system-ui}.r{display:flex;align-items:center;gap:6px;padding:4px 8px;border-bottom:1px solid #8884}.m{inline-size:14px;block-size:14px;border-radius:4px;background:#888}.n{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.h,.e{font-size:11px;opacity:.7}</style>';
  const tpl = document.createElement('template');
  tpl.innerHTML = '<div class="r"><span class="m"></span><span class="n"> </span><span class="h"> </span><span class="e">effort</span></div>';
  document.body.append(host);
  const once = () => {
    const t0 = performance.now();
    const items = Array.from({ length: 600 }, (_, i) => ({ k: 'm' + ((i * 7919) % 600), name: 'Model ' + ((i * 7919) % 600) + ' of the reference list', h: 'harness ' + (i % 7), on: () => i }));
    items.sort((a, b) => (a.h < b.h ? -1 : a.h > b.h ? 1 : a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    const w = document.createElement('div');
    w.className = 'w';
    for (const it of items.filter((it) => !it.k.endsWith('99'))) {
      const r = tpl.content.firstChild.cloneNode(true);
      r.dataset.k = it.k;
      r.children[1].firstChild.data = it.name;
      r.children[2].firstChild.data = it.h;
      r.addEventListener('click', it.on);
      w.append(r);
    }
    root.append(w);
    w.getBoundingClientRect();
    w.lastChild.getBoundingClientRect();
    w.remove();
    return performance.now() - t0;
  };
  once();
  const runs = [0, 1, 2, 3, 4].map(once).sort((a, b) => a - b);
  host.remove();
  return Math.round(runs[2] * 10) / 10;
})()`;

test("fast: a shut picker draws no list; the composer's and Settings' opens take under 50ms (Roles under a 200ms ceiling), scaled to the host; open, search and close take a frame or two; a search redraws no row it keeps", async (t) => {
  const app = await openApp({ threads: 20, signal: t.signal });
  try {
    step("Settings with its pickers shut: not one list drawn");
    await at(app, 1440, 900);
    // Models' "Naming threads" page: its model and "Add fallback", two model chips on one screen, both shut.
    // (General draws no picker.)
    await app.run(`(location.hash = '#/settings/models/naming', true)`);
    await app.until(`document.querySelectorAll('.us-page .u-mp-chip').length >= 2`, 20_000);
    await sleep(500);
    const sys = await app.run(`({ chips: document.querySelectorAll('.us-page .u-mp-chip').length, boxes: document.querySelectorAll(${J(MP)}).length, rows: document.querySelectorAll('.u-mp-row').length, lists: document.querySelectorAll('.u-mp-list').length })`);
    assert.ok(sys.chips >= 2, `Naming threads: two model chips or more ${J(sys)}`);
    assert.deepEqual({ boxes: sys.boxes, rows: sys.rows, lists: sys.lists }, { boxes: 0, rows: 0, lists: 0 }, `Naming threads: shut pickers draw nothing ${J(sys)}`);
    console.log(`perf: Naming threads ${sys.chips} model chips shut, nothing drawn`);
    const refMs = await app.run(CALIBRATE);
    const scale = Math.min(SCALE_CAP, Math.max(1, refMs / REF_BASELINE_MS));
    const [openBudget, rolesBudget] = [Math.round(50 * scale), Math.round(200 * scale)];
    console.log(`perf: host calibration ref=${refMs}ms (baseline ${REF_BASELINE_MS}ms) -> scale=${scale.toFixed(2)}x, openBudget=${openBudget}ms, rolesBudget=${rolesBudget}ms`);
    // A screen of many pickers, all shut: a project's Roles, one model chip on every role's card.
    // The seeded project whose Roles has the most cards (and so the most model chips).
    let busiest = null;
    let most = 0;
    for (const p of app.world.projects.slice(0, 6)) {
      await app.run(`__pill.go({ project: ${J(p)}, screen: { kind: "roles" } })`);
      await app.until(`document.querySelectorAll('.rlp .u-mp-chip').length > 0`, 10_000).catch(() => null);
      await sleep(400);
      const n = await app.run(`document.querySelectorAll('.rlp .u-mp-chip').length`);
      if (n > most) [busiest, most] = [p, n];
    }
    assert.ok(busiest && most >= 2, `a project with several roles: ${most}`);
    await app.run(`__pill.go({ project: ${J(busiest)}, screen: { kind: "roles" } })`);
    await app.until(`document.querySelectorAll('.rlp .u-mp-chip').length >= 2`, 20_000);
    await sleep(500);
    const shutDom = await app.run(`({ chips: document.querySelectorAll('.u-mp-chip').length, boxes: document.querySelectorAll(${J(MP)}).length, rows: document.querySelectorAll('.u-mp-row').length, lists: document.querySelectorAll('.u-mp-list').length })`);
    assert.ok(shutDom.chips >= 2, J(shutDom));
    assert.deepEqual({ boxes: shutDom.boxes, rows: shutDom.rows, lists: shutDom.lists }, { boxes: 0, rows: 0, lists: 0 }, `shut pickers draw nothing: ${J(shutDom)}`);
    // Opening one of many on the same screen is as quick as opening the only one.
    // Two clocks on one open. `ms`: the press to a zero timer (an upper bound: any timer the page had queued runs in it).
    // `own`: the press, the updates it queued (microtasks) and the box's first layout, nothing else. With them, the long
    // animation frames the open took, and their heaviest scripts, so a slow open says what it was spent on.
    const timeOpen = (chipExpr) => `(async () => {
      const loaf = [];
      let po;
      try { po = new PerformanceObserver((l) => loaf.push(...l.getEntries().map((e) => ({ d: Math.round(e.duration), styleLayout: Math.round(e.startTime + e.duration - (e.styleAndLayoutStart || e.startTime + e.duration)), scripts: (e.scripts ?? []).map((x) => ({ at: String(x.sourceURL || '').split('/').pop() + ':' + (x.sourceFunctionName || '?'), d: Math.round(x.duration), forced: Math.round(x.forcedStyleAndLayoutDuration || 0) })).sort((a, b) => b.d - a.d).slice(0, 3) })))); po.observe({ type: 'long-animation-frame' }); } catch {}
      await new Promise((r) => requestAnimationFrame(() => r()));
      const c = ${chipExpr};
      const t0 = performance.now();
      c.click();
      for (let i = 0; i < 20 && !document.querySelector(${J(MP)}); i++) await Promise.resolve();
      document.querySelector(${J(MP)})?.getBoundingClientRect();
      const own = Math.round((performance.now() - t0) * 10) / 10;
      await new Promise((r) => setTimeout(r, 0));
      const ms = Math.round((performance.now() - t0) * 10) / 10;
      await new Promise((r) => requestAnimationFrame(() => r()));
      await new Promise((r) => requestAnimationFrame(() => r()));
      po?.disconnect();
      return { ms, own, rows: document.querySelectorAll(${J(ROWS)}).length, loaf };
    })()`;
    // The page's first open (cold: the panel's code runs for the first time) is said; the three after it are timed,
    // as the composer's are below.
    const ROLE = `document.querySelectorAll('.rlp .u-mp-chip')[1]`;
    const cold = await app.run(timeOpen(ROLE));
    await shut(app);
    const warm = [];
    for (let i = 0; i < 3; i++) {
      warm.push(await app.run(timeOpen(ROLE)));
      await shut(app);
    }
    // The style and layout forced inside the long frames around each open (long-animation-frame's
    // `forcedStyleAndLayoutDuration`), said beside it: it grows with the screen behind, not with the picker. Said only;
    // the frames are wider than the open, so it is no number to judge it by.
    const forced = (w) => w.loaf.flatMap((f) => f.scripts).reduce((n, x) => n + x.forced, 0);
    const mid = (k) => [...warm.map((w) => w[k])].sort((a, b) => a - b)[1];
    console.log(`perf: Roles open ${mid("own")}ms own (press, its updates and the box's layout; median of ${J(warm.map((w) => w.own))}), ${mid("ms")}ms to a zero timer (${J(warm.map((w) => w.ms))}); first, cold: ${cold.own}ms own / ${cold.ms}ms; ${cold.rows} rows, ${shutDom.chips} chips on the page`);
    console.log(`perf: Roles open long frames: ${J(warm.map((w) => w.loaf))}`);
    console.log(`perf: Roles open: style/layout forced in the frames around it ${J(warm.map(forced))}ms`);
    // Every number is said before any is judged, so one over budget hides none of the rest. Judged against the host's
    // budgets (50ms and 200ms on a fast host, scaled on a slower one).
    // Roles is held to a ceiling, not to 50ms: its screen's own style recalculation (the app's broad `:has()` rules)
    // dominates the open there, and is followed up on its own (itm_01M9VY2BJ5F3RGTATTVPR2FXY4).
    const over = [];
    if (mid("own") >= rolesBudget) over.push(`Roles: the open took ${mid("own")}ms raw, over its ${rolesBudget}ms ceiling (${J(warm)})`);
    // And Models' Default model.
    await app.run(MODELS);
    await app.until(`!!${DM}`, 20_000);
    const t = await app.run(timeOpen(DM));
    console.log(`perf: Settings Default model open ${t.own}ms own, ${t.ms}ms to a zero timer, ${forced(t)}ms style/layout forced in the frames around it, ${t.rows} rows`);
    if (t.own >= openBudget) over.push(`Settings: the open took ${t.own}ms raw, over its ${openBudget}ms budget (${J(t)})`);
    await shut(app);

    for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]]) {
      await at(app, width, height);
      await app.until(`!!${COMPOSER}`, 20_000);
      // A first open warms the page's caches; the three after it are timed.
      await open(app, COMPOSER);
      await shut(app);
      // The seeded threads still coming in after the page loads are its work, not the picker's.
      await sleep(800);
      const runs = [];
      for (let i = 0; i < 3; i++) runs.push(await app.run(MEASURE(width <= 600)));
      console.log(`picker timing at ${width}: ${J(runs)}`);
      const median = (k) => runs.map((r) => r[k]).sort((a, b) => a - b)[1];
      console.log(`perf: composer open at ${width}: script ${median("clickMs")}ms (median of 3), to rows drawn ${median("openMs")}ms, search ${median("findMs")}ms, close ${median("closeMs")}ms, ${runs[0].rows} rows`);
      for (const r of runs) {
        assert.ok(r.openMs !== null && r.findMs !== null && r.closeMs !== null, `${width}: ${J(r)}`);
        assert.ok(r.foundKept, `${width}: a search redrew rows it kept: ${J(r)}`);
      }
      if (median("clickMs") >= openBudget) over.push(`${width}: composer open script ${J(runs.map((r) => r.clickMs))}ms raw, over its ${openBudget}ms budget`);
      // Headless on a shared machine: generous bounds, a few frames each.
      assert.ok(median("openMs") <= 250, `${width}: open ${J(runs)}`);
      assert.ok(median("findMs") <= 100, `${width}: search ${J(runs)}`);
      // A phone's close is the sheet sliding out (ui-sdk's exit, not the picker's script), until the page behind is
      // given back: on boat.dev it lands near 350ms or near 470ms, run to run, so its bound sits above both.
      assert.ok(median("closeMs") <= (width <= 600 ? 600 : 150), `${width}: close ${J(runs)}`);
      assert.equal(await app.run(`document.querySelectorAll('.u-mp-row').length`), 0, `${width}: nothing left drawn once shut`);
    }
    assert.deepEqual(over, [], `the composer's and Settings' opens under ${openBudget}ms, Roles' under ${rolesBudget}ms (50ms and 200ms at ${scale.toFixed(2)}x, host ref ${refMs}ms)`);
  } finally {
    await app.close();
  }
});

/**
 * The scroller `from` sits in (Settings' pane), set midway so it can go either way. Where its content is shorter than
 * an iPad's screen, a tall block is added to it, so there is a page behind to scroll at every width.
 */
const SCROLLER = (from, or = "null") => `(() => {
  const scrolls = (e) => e && /auto|scroll/.test(getComputedStyle(e).overflowY);
  // A pane that scrolls in its own right: its height is bounded, so a tall block makes it overflow. One styled to
  // scroll that grows with what it holds (a page's body on a page that scrolls as a whole) is passed by.
  const bounded = (s) => {
    if (s.scrollHeight >= s.clientHeight + 400) return true;
    const tall = document.createElement('div');
    tall.setAttribute('data-test-tall', '');
    tall.style.height = (s.clientHeight + 800) + 'px';
    s.append(tall);
    if (s.scrollHeight >= s.clientHeight + 400) return true;
    tall.remove();
    return false;
  };
  let s = (${from})?.parentElement;
  while (s && !(scrolls(s) && bounded(s))) s = s.parentElement;
  // The composer sits under the thread's messages, not in them: their pane is the page behind it.
  s = s ?? (${or}) ?? document.scrollingElement;
  if (!s || !bounded(s)) return null;
  s.setAttribute('data-test-scroller', '');
  s.scrollTop = Math.round((s.scrollHeight - s.clientHeight) / 2);
  return true;
})()`;
const TOP = `document.querySelector('[data-test-scroller]').scrollTop`;

/** A finger dragged from a point by dy, in steps, then lifted, and its fling run out. */
async function drag(app, x, y, dy) {
  const touch = (type, px, py) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: px, y: py, id: 1 }] });
  await touch("touchStart", x, y);
  for (let i = 1; i <= 10; i++) {
    await touch("touchMove", x, y + (dy * i) / 10);
    await sleep(16);
  }
  await touch("touchEnd");
  await sleep(700);
}
/** A finger's tap at a point: down and lifted where it landed, or wandering a pixel or two on the way (a real finger). */
async function tap(app, x, y, wander = []) {
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
  for (const [dx, dy] of wander) {
    await sleep(16);
    await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: x + dx, y: y + dy, id: 1 }] });
  }
  await sleep(60);
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await sleep(300);
}
/**
 * Every click the window hears from here on: on a popover (the scrim, the sheet), split by whether the browser made it
 * (`isTrusted`) or the page did, or through to the page beneath.
 */
const CLICKS = `(() => {
  const c = (window.__testClicks = { scrim: 0, trusted: 0, untrusted: 0, beneath: [] });
  window.__testClicksOff?.();
  const on = (e) => {
    const t = e.target instanceof Element ? e.target : null;
    if (t?.closest('[popover]')) {
      c.scrim++;
      if (e.isTrusted) c.trusted++;
      else c.untrusted++;
    }
    else c.beneath.push(t ? t.tagName + (t.className ? '.' + String(t.className).split(' ')[0] : '') : String(e.target));
  };
  window.addEventListener('click', on, true);
  window.__testClicksOff = () => window.removeEventListener('click', on, true);
  return true;
})()`;

test("on a phone the sheet holds the page behind, dark and light, and gives it back; on an iPad the popover leaves the page live", async (t) => {
  const app = await openApp({ threads: 40, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
    for (const [width, height] of [[390, 844], [834, 1194]]) {
      for (const mode of ["ink", "paper"]) {
        const at_ = `${width} ${mode === "ink" ? "dark" : "light"}`;
        const sheet = width <= 600;
        step(at_);
        await at(app, width, height, mode);
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.run(MODELS);
        const chip = DM;
        await app.until(`!!${chip}`, 20_000);
        assert.ok(await app.run(SCROLLER(chip)), `${at_}: a page behind that scrolls`);
        const before = { top: await app.run(TOP), locks: await app.run(locks) };

        // The page scrolls under a finger while no picker is open: the drags below are real.
        const page = await middle(app, `document.querySelector('[data-test-scroller]')`);
        await drag(app, page.x, page.y, -160);
        assert.notEqual(await app.run(TOP), before.top, `${at_}: a drag scrolls the page while the picker is shut ${await under(app, page)}`);
        await app.run(`${TOP.replace(/\.scrollTop$/, "")}.scrollTop = ${before.top}`);
        await sleep(100);

        await open(app, chip);
        assert.equal(await app.run(`document.querySelector(${J(MP)}).dataset.presentation ?? 'popover'`), sheet ? "sheet" : "popover", at_);
        const box = await app.run(`(() => { const d = document.querySelector(${J(MP)}).getBoundingClientRect(); return { top: Math.round(d.top), bottom: Math.round(d.bottom), left: Math.round(d.left), right: Math.round(d.right) }; })()`);
        const top = await app.run(TOP);

        if (sheet) {
          step(`${at_}: a drag above the sheet, both ways, moves nothing behind`);
          await app.until(`${locks}.includes("hidden")`, 5_000).catch(() => assert.fail(`${at_}: the page is not locked`));
          const sy = Math.max(12, Math.round(box.top / 2));
          await drag(app, Math.round(width / 2), sy, -200);
          await drag(app, Math.round(width / 2), sy, 200);
          assert.equal(await app.run(TOP), top, `${at_}: the page behind the sheet scrolled`);
          assert.ok(await app.run(isOpen), `${at_}: still open`);
        } else {
          step(`${at_}: the popover leaves the page live`);
          await sleep(200);
          assert.equal(await app.run(`!!document.querySelector('[data-test-scroller]').closest('[inert]')`), false, `${at_}: the page behind is inert`);
          assert.ok(!(await app.run(locks)).includes("hidden"), `${at_}: the page is locked`);
        }

        step(`${at_}: a drag in the list, past its ends, keeps to the list`);
        const list = await app.run(`(() => { const b = document.querySelector(${J(`${MP} .u-mp-list`)}); const r = b.getBoundingClientRect(); return { x: Math.round(r.left + 40), y: Math.round(r.top + Math.min(r.height / 2, 120)), room: b.scrollHeight - b.clientHeight }; })()`);
        assert.equal(await app.run(`getComputedStyle(document.querySelector(${J(`${MP} .u-mp-list`)})).overscrollBehaviorY`), "contain", `${at_}: the list keeps its scroll`);
        await drag(app, list.x, list.y, 300);
        await drag(app, list.x, list.y, -300);
        assert.ok(await app.run(isOpen), `${at_}: a drag in the list does not close the picker`);
        assert.equal(await app.run(TOP), top, `${at_}: the list handed its scroll to the page`);
        if (list.room > 40) assert.ok(await app.run(`document.querySelector(${J(`${MP} .u-mp-list`)}).scrollTop > 0`), `${at_}: the list itself scrolls`);

        step(`${at_}: closed, the page is given back and scrolls again`);
        await shut(app);
        await app.until(`!document.querySelector('[data-test-scroller]').closest('[inert]')`, 5_000).catch(() => assert.fail(`${at_}: still inert`));
        await app.until(`JSON.stringify(${locks}) === ${J(J(before.locks))}`, 5_000).catch(async () => assert.fail(`${at_}: left held: ${J(await app.run(locks))}`));
        const after = await app.run(TOP);
        await drag(app, page.x, page.y, -160);
        assert.notEqual(await app.run(TOP), after, `${at_}: the page scrolls again after the picker closed`);

        if (sheet) {
          // The scrim holds still under a drag (above), yet a tap on it still shuts the sheet and gives the page back.
          // A real finger wanders a pixel or two: its moves cancelled (above), its tap is finished by the page.
          for (const [how, wander] of [["still", []], ["wandering", [[2, 1], [3, 2], [2, 3]]]]) {
            step(`${at_}: a ${how} tap on the scrim shuts the sheet, once, and clicks nothing beneath`);
            await open(app, chip);
            await app.until(`${locks}.includes("hidden")`, 5_000).catch(() => assert.fail(`${at_}: the page is not locked again`));
            await sleep(600);
            await app.run(CLICKS);
            await tap(app, Math.round(width / 2), 24, wander);
            await app.until(`!${isOpen}`, 5_000).catch(() => assert.fail(`${at_}: a ${how} tap on the scrim left the sheet open`));
            await app.until(`JSON.stringify(${locks}) === ${J(J(before.locks))}`, 5_000).catch(async () => assert.fail(`${at_}: left held after a ${how} tap: ${J(await app.run(locks))}`));
            await sleep(400);
            const clicks = await app.run(`(() => { window.__testClicksOff(); return window.__testClicks; })()`);
            assert.equal(clicks.scrim, 1, `${at_}: a ${how} tap is one click on the scrim: ${J(clicks)}`);
            // The browser's own tap was cancelled at its end; the one click is the page's, sent to finish the tap.
            assert.equal(clicks.untrusted, 1, `${at_}: a ${how} tap's one click is the page's own (its end cancelled): ${J(clicks)}`);
            assert.equal(clicks.trusted, 0, `${at_}: a ${how} tap let the browser's own click through: ${J(clicks)}`);
            assert.deepEqual(clicks.beneath, [], `${at_}: a ${how} tap clicked through to the page beneath`);
            assert.equal(await app.run(isOpen), false, `${at_}: shut once, and stays shut`);
          }
        }
      }
    }
  } finally {
    await app.close();
  }
});

/** A wheel turned at a point, and the page given a moment to scroll. */
async function wheel(app, x, y, dy) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: dy });
  await sleep(500);
}
/**
 * The middle of what shows of the first element the selector expression finds: a pane taller than the window (the
 * phone's page, under its bar and over the dock) is pressed where it is seen, never past the window's edge.
 */
/** What is at a point and the scroller's box, for a failed scroll check. */
const under = (app, p) => app.run(`(() => { const e = document.elementFromPoint(${p.x}, ${p.y}); const s = document.querySelector('[data-test-scroller]'); const r = s.getBoundingClientRect(); return JSON.stringify({ at: ${JSON.stringify(p)}, el: e ? e.tagName + '.' + e.className : null, inside: !!e && s.contains(e), box: [r.top, r.bottom, r.left, r.right].map(Math.round), scroller: s.tagName + '.' + s.className, vh: innerHeight, chain: (() => { const out = []; for (let n = e; n; n = n.parentElement) { const c = getComputedStyle(n); if (/auto|scroll|hidden|clip/.test(c.overflowY) || c.overscrollBehaviorY !== 'auto' || c.touchAction !== 'auto') out.push(n.tagName + '.' + String(n.className).slice(0, 40) + ' ' + c.overflowY + ' ob:' + c.overscrollBehaviorY + ' ta:' + c.touchAction + ' ' + n.scrollHeight + '/' + n.clientHeight); } return out; })() }); })()`);
const middle = (app, el) =>
  app.run(`(() => {
    const r = (${el}).getBoundingClientRect();
    const top = Math.max(r.top, 0), bottom = Math.min(r.bottom, innerHeight), left = Math.max(r.left, 0), right = Math.min(r.right, innerWidth);
    return { x: Math.round((left + right) / 2), y: Math.round((top + bottom) / 2) };
  })()`);

test("on a phone, a project's place sheet holds the page while open and lets it go when shut", async (t) => {
  const app = await openApp({ threads: 40, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await at(app, 390, 844);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    const chip = `document.querySelector('.comp .pkc.plc')`;
    await app.until(`!!${chip}`, 20_000).catch(async () => assert.fail(`no place chip: ${J(await app.run(`[...document.querySelectorAll('.comp .pkc')].map((c) => c.className)`))}`));
    assert.ok(await app.run(SCROLLER(chip, "document.querySelector('.msgs')")), "a page behind that scrolls");
    const page = await middle(app, `document.querySelector('[data-test-scroller]')`);
    const sheet = `document.querySelector('.pkp.upop.pksh')`;
    await app.run(`${chip}.click()`);
    await app.until(`!!${sheet} && ${sheet}.getBoundingClientRect().height > 0`, 10_000);
    const box = await app.run(`(() => { const r = ${sheet}.getBoundingClientRect(); return { top: Math.round(r.top) }; })()`);
    const top = await app.run(TOP);
    // Above the sheet is the page: a drag and a wheel there move nothing while it is open.
    const y = Math.max(12, Math.round(box.top / 2));
    await drag(app, 195, y, 200);
    await drag(app, 195, y, -200);
    await wheel(app, 195, y, 400);
    assert.equal(await app.run(TOP), top, "the page behind the place sheet scrolled");
    // Shut (Escape), the page scrolls under a finger again.
    await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!${sheet} || ${sheet}.getBoundingClientRect().height === 0`, 5_000).catch(async () => {
      await app.run(`${chip}.click()`);
      await app.until(`!${sheet} || ${sheet}.getBoundingClientRect().height === 0`, 5_000);
    });
    await drag(app, page.x, page.y, -160);
    assert.notEqual(await app.run(TOP), top, "the page scrolls again once the place sheet is shut");
  } finally {
    await app.close();
  }
});

test("a picker whose panel goes while open (its thread moved into a project) never leaves the page frozen, nor opens again by itself", async (t) => {
  const app = await openApp({ threads: 40, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = rows(app.hub, "thread").find((t) => !t.project && t.title === "Weekend plans") ?? rows(app.hub, "thread").find((t) => !t.project && t.kind !== "assistant");
    assert.ok(thread, "a Home thread");
    // The desktop's popover holds nothing; the phone's sheet holds the page, and must let it go when it goes.
    for (const [width, height] of [[1440, 900], [390, 844]]) {
      const at_ = `${width}`;
      await at(app, width, height);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread.id)} } })`);
      const full = COMPOSER;
      await app.until(`!!${full}`, 20_000);
      assert.ok(await app.run(SCROLLER(full, "document.querySelector('.msgs')")), `${at_}: a page behind that scrolls`);
      const page = await middle(app, `document.querySelector('[data-test-scroller]')`);
      const before = await app.run(locks);
      await app.run(`(window.__stopped = [], window.addEventListener('wheel', (e) => window.__stopped.push(e.defaultPrevented), { passive: true }), true)`);
      const stopped = () => app.run(`window.__stopped.at(-1)`);

      step(`${at_}: open`);
      await open(app, full);
      if (width <= 600) await app.until(`${locks}.includes("hidden")`, 5_000);

      step(`${at_}: the thread moves into a project: the model picker gives way to the place chip, and nothing is left held`);
      await app.run(`__pill.the().send('thread.move', { thread: ${J(thread.id)}, project: ${J(project)} }).answer.then(() => true)`);
      await app.until(`!${isOpen} && !document.querySelector('.comp .u-mp-chip')`, 15_000);
      await app.until(`!document.querySelector('[data-test-scroller]').closest('[inert]') && !document.querySelector('.col')?.closest('[inert]')`, 5_000).catch(() => assert.fail(`${at_}: left inert`));
      await app.until(`JSON.stringify(${locks}) === ${J(J(before))}`, 5_000).catch(async () => assert.fail(`${at_}: left locked: ${J(await app.run(locks))}`));
      let top = await app.run(TOP);
      await wheel(app, page.x, page.y, -300);
      assert.equal(await stopped(), false, `${at_}: no hold left behind by the panel that went`);
      assert.notEqual(await app.run(TOP), top, `${at_}: the page scrolls`);

      step(`${at_}: moved back out: the model chip returns shut, and the page still scrolls`);
      await app.run(`__pill.the().send('thread.move', { thread: ${J(thread.id)} }).answer.then(() => true)`);
      await app.until(`!!${full}`, 15_000);
      await sleep(300);
      assert.equal(await app.run(isOpen), false, `${at_}: it does not open again by itself`);
      top = await app.run(TOP);
      await wheel(app, page.x, page.y, -300);
      assert.equal(await stopped(), false, at_);
      assert.notEqual(await app.run(TOP), top, `${at_}: the page scrolls`);
    }
  } finally {
    await app.close();
  }
});
