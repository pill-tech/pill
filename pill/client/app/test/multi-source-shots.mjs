// Pictures of OpenCode and Pi on several sources at once, for the Step 3 visual audit, each checked as it is taken:
// Settings > Models (each source a chip), OpenCode and Pi (Sources, then the models on under each), pill-router (API and
// Subscription, Add models), Claude Code, Codex and Claude's own account (one source, no model added by hand), the Add
// models sheet from OpenCode, Pi and pill-router, and the picker with one model on several sources: a new thread's, New
// project's and a role's. Desktop 1440x900 with a mouse, tablet 834x1194 and phone 390x844 with a finger, Ink and Paper.
//
// A real hub (demo/run.mjs): every command goes to it and its record is read back. Two things are stood in: a
// pill-router on this machine, and OpenCode's sign-in on the page (account-layer.mjs), as none reaches a provider here.
// Before the pictures, the flows once on the desktop: a source off and on, the sheet by keys alone, pill-router's page
// keeping OpenCode's other sources, a thread made on a chosen source, a hub from before sources, and one that does not offer
// them.
//
// CHROME=… node test/multi-source-shots.mjs <folder> [viewport]
// Writes <folder>/*.png, manifest.json and manifest.md; exits 1 when a check failed.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { LAYER, signedOpenCode } from "./account-layer.mjs";
import { FULL, SONNET, SONNET_WORDS, seedSources, startRouter } from "./multi-source-seed.mjs";
import { TEAM } from "./np-team.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const wait = (ms = 400) => new Promise((r) => setTimeout(r, ms));
const VIEWPORTS = [
  { name: "1440x900", width: 1440, height: 900, finger: false },
  { name: "834x1194-coarse", width: 834, height: 1194, finger: true },
  { name: "390x844-coarse", width: 390, height: 844, finger: true },
];
/** The viewports to take, by name (left out: all), so three runs can share a machine. */
const TAKEN = process.argv[3] ? VIEWPORTS.filter((v) => v.name === process.argv[3]) : VIEWPORTS;
if (!TAKEN.length) throw new Error(`no viewport ${process.argv[3]}`);
const MODES = ["ink", "paper"];
const router = await startRouter();
const failures = [];
const manifest = [];
const check = (where, list) => {
  const failed = list.filter(([, ok]) => !ok).map(([what]) => what);
  for (const what of failed) failures.push(`${where}: ${what}`);
  if (failed.length) console.log(`FAIL ${where}: ${failed.join("; ")}`);
  return failed;
};

// An unfinished part of the app: this hub is told to offer it.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "multi_source_harnesses" });
const app = await openApp({ width: 1440, height: 900, hover: true });
const cmd = (name, args) => {
  try {
    const got = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 30_000 }).toString());
    if (got.ok === false) throw new Error(J(got).slice(0, 400));
    return got;
  } catch (e) {
    throw new Error(`${name}: ${e.message} ${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 800));
  }
};
const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
const routing = () => rows("workspace")[0]?.routing ?? {};
const settle = async (ok, what) => {
  for (let i = 0; i < 100; i++) {
    if (ok()) return true;
    await wait(100);
  }
  failures.push(`never settled: ${what}`);
  console.log(`FAIL never settled: ${what}: ${J(routing()).slice(0, 700)}`);
  return false;
};

/** OpenCode Go signed in, one of its models one that pill-router and OpenRouter serve too. */
const opencode = (() => {
  const go = signedOpenCode(true);
  const models = { ...go.catalog.models, [SONNET]: { id: SONNET, source: "discovered", enabled: true, caps: { supports_tools: true, supports_reasoning: true, supports_vision: true, context_window: 200_000 } } };
  return { ...go, catalog: { ...go.catalog, models }, models: Object.fromEntries(Object.entries(models).filter(([, m]) => m.enabled).map(([n, m]) => [n, m.id])) };
})();
const claude = { state: "ok", credential: "stored", cause: "", plan: "Max" };

const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const btn = (within, words) => `[...(${within})?.querySelectorAll('button') ?? []].find((b) => b.textContent.trim() === ${J(words)})`;
const sheet = `document.querySelector('.am-sh')`;
const src = (key) => `document.querySelector('.ms-src li[data-source=${J(key)}] [role=switch]')`;
const FACTS = `(() => {
  const root = document.querySelector('.am-sh') ?? document.querySelector('.u-mp') ?? document.querySelector('.us-page') ?? document.body;
  const vis = (e) => { const b = e.getBoundingClientRect(); return b.width > 0 && b.height > 0; };
  const text = (e) => e.textContent.trim().replace(/\\s+/g, ' ');
  const small = matchMedia('(pointer: coarse)').matches ? [...root.querySelectorAll('.am-sh button, .ms-src button, .ms-models button, .am-row')].filter(vis).filter((e) => {
    const b = e.getBoundingClientRect();
    if (e.matches('[role=switch]')) return e.closest('.u-row').getBoundingClientRect().height < 44;
    return b.height < 43.5;
  }).map(text) : [];
  const square = [...root.querySelectorAll('.am-sh button, .am-sh input, .ms-src button, .ms-models button, .u-chip, .u-mp-src')].filter(vis).filter((e) => { const s = getComputedStyle(e); const r = parseFloat(s.borderTopLeftRadius); const h = e.getBoundingClientRect().height - (s.backgroundClip === 'padding-box' ? 2 * parseFloat(s.borderTopWidth) : 0); return s.backgroundColor !== 'rgba(0, 0, 0, 0)' && r < h / 2 - 1; }).map((e) => e.className + ':' + text(e));
  const outlined = [...root.querySelectorAll('.am *, .ms-src .u-chip, .ms-models .u-chip')].filter(vis).filter((e) => e !== document.activeElement && parseFloat(getComputedStyle(e).borderTopWidth) > 0 && getComputedStyle(e).borderTopStyle !== 'none' && getComputedStyle(e).borderTopColor !== 'rgba(0, 0, 0, 0)').map((e) => e.className);
  const wide = [...root.querySelectorAll('*')].filter((e) => vis(e) && e.scrollWidth > e.clientWidth + 1 && /(auto|scroll)/.test(getComputedStyle(e).overflowX) && !e.matches('.am-filters')).map((e) => e.className);
  return {
    text: root.innerText, small, square, outlined, wide,
    // Each source's name on one start edge, its switch on one end edge; the section's button over its list; and no name
    // broken to a letter a line.
    edges: [...new Set([...document.querySelectorAll('.ms-src li[data-source]')].map((l) => { const n = l.querySelector('.u-row-n'), s = l.querySelector('[role=switch]'); return n && s ? Math.round(n.getBoundingClientRect().left) + '|' + Math.round(s.getBoundingClientRect().right) : null; }).filter(Boolean))],
    addAfter: [...document.querySelectorAll('.us-page :is(.ms-models, .pr-models)')].some((s) => { const b = s.querySelector('.u-set-head-act'), l = s.querySelector('.u-list'); return !!b && !!l && b.getBoundingClientRect().top > l.getBoundingClientRect().top; }),
    broken: [...root.querySelectorAll('.u-row-n')].filter(vis).filter((n) => { const b = n.getBoundingClientRect(); return b.width < 24 && b.height > 60; }).map(text),
    overflow: document.documentElement.scrollWidth > innerWidth + 1,
    byHand: !!document.querySelector('input[placeholder="Add a model"]'),
    sources: [...document.querySelectorAll('.ms-src li[data-source]')].map((l) => [l.dataset.source, l.querySelector('[role=switch]')?.getAttribute('aria-checked') ?? null]),
    groups: [...document.querySelectorAll('.ms-group')].map((g) => g.dataset.source),
    seg: [...document.querySelectorAll('.us-page .hx-seg [data-slot=segmented-control-item]')].map(text),
    chips: Object.fromEntries([...document.querySelectorAll('.us-page ul[aria-label=Harnesses] > li[data-harness]')].map((l) => [l.dataset.harness, [...l.querySelectorAll('.ms-tok, .u-row-e .u-set-v')].map(text)])),
    filters: [...document.querySelectorAll('.am-filters > button')].map(text),
    rows: [...document.querySelectorAll('.am-row')].map((r) => r.getAttribute('aria-label')),
    custom: !!document.querySelector('.am-custom'),
    // The filters' lines, how near a source's word stands to its model's name, and a chip cut on the shut picker.
    filterLines: new Set([...document.querySelectorAll('.am-filters > button')].map((b) => Math.round(b.getBoundingClientRect().top))).size,
    near: [...document.querySelectorAll('.am-row')].filter(vis).filter((r) => { const n = r.querySelector('.am-n'), f = r.querySelector('.am-from'); return n && f && (f.getBoundingClientRect().left - n.getBoundingClientRect().right < 8 || Math.abs(f.getBoundingClientRect().bottom - n.getBoundingClientRect().bottom) > 6); }).map(text),
    cut: [...document.querySelectorAll('.comp .u-mp-src-h, .comp .u-mp-src-t')].filter((e) => e.scrollWidth > e.clientWidth + 1).map(text),
    footLines: new Set([...document.querySelectorAll('.ms-src .acx-acct > .u-set-foot > .u-btn')].filter(vis).map((b) => Math.round(b.getBoundingClientRect().top))).size,
    // pill-router's connection: its facts on one line, and how far Sync now stands from the row's middle.
    conn: (() => { const c = document.querySelector('.us-page .pr-conn .acx-conn .u-row'); if (!c) return null; const mid = (e) => { const b = e.getBoundingClientRect(); return (b.top + b.bottom) / 2; }; return { lines: new Set([...c.querySelectorAll('.pr-facts > .ms-tok')].map((e) => Math.round(mid(e)))).size, off: Math.round(Math.abs(mid(c.querySelector('.u-btn')) - mid(c))) }; })(),
    // A ring drawn inside anything at rest; a chip that says anything but how a model is paid for; and, on a phone, how far
    // the filters stop short of the sheet's own edges.
    ringed: [...root.querySelectorAll('.am, .am *, .ms-src *, .ms-models *, .pr-conn *, .pr-models *')].filter((e) => vis(e) && e !== document.activeElement && getComputedStyle(e).boxShadow.includes('inset')).map((e) => e.getAttribute('class')),
    // A line of words broken short of its chips' end; the empty list's words and Refresh off the edges they stand on.
    orphans: [...root.querySelectorAll('.ms-words')].filter(vis).filter((e) => e.getBoundingClientRect().height > 24).map(text),
    noneOff: (() => { const n = document.querySelector('.am-none'), q = document.querySelector('.am-field'); if (!n || !q) return 0; const r = document.createRange(); r.selectNodeContents(n); return Math.round(Math.abs(r.getBoundingClientRect().left - q.getBoundingClientRect().left)); })(),
    lookOff: (() => { const s = document.querySelector('.am-sh'), l = s?.querySelector('.am-look'), x = s?.querySelector('.u-sheet-h button'); if (!l || !x) return 0; const mid = (e) => { const b = e.getBoundingClientRect(); return (b.left + b.right) / 2; }; return Math.round(Math.abs(mid(l) - mid(x))); })(),
    chipsOf: [...new Set([...root.querySelectorAll('.am .u-chip, .ms-src .u-chip, .ms-models .u-chip')].filter(vis).map(text))].filter((t) => t !== 'API' && t !== 'Subscription'),
    railShort: (() => { const r = document.querySelector('.am-filters'), s = document.querySelector('.am-sh'); if (!r || !s) return 0; const a = r.getBoundingClientRect(), b = s.getBoundingClientRect(); return Math.round(Math.max(a.left - b.left, b.right - a.right)); })(),
    origins: [...new Set([...document.querySelectorAll('.pr-origin')].map(text))],
    addModels: !![...document.querySelectorAll('.us-page button')].find((b) => text(b) === 'Add models'),
    picks: [...document.querySelectorAll('.u-mp-row')].map((r) => [text(r.querySelector('.u-mp-n') ?? r), r.querySelector('.u-mp-src')?.textContent.trim() ?? null]),
  };
})()`;
const sound = (f) => [
  ["no page overflow", !f.overflow],
  [`nothing scrolls sideways (${f.wide.join(", ")})`, !f.wide.length],
  [`every target 44 under a finger (${f.small.slice(0, 5).join(", ")})`, !f.small.length],
  [`every control a pill (${f.square.slice(0, 5).join(", ")})`, !f.square.length],
  [`every source on the same edges (${f.edges.join(", ")})`, f.edges.length < 2],
  ["Add models over the models", !f.addAfter],
  [`the filters on one line (${f.filterLines})`, innerPhone() ? f.filterLines < 2 : true],
  [`a source beside its model's name, clear of it (${f.near.slice(0, 3).join(", ")})`, !f.near.length],
  [`the account's actions on one line (${f.footLines})`, f.footLines < 2],
  [`how pill-router stands on one line, Sync now level with its row (${J(f.conn)})`, !f.conn || (f.conn.lines < 2 && f.conn.off < 3)],
  [`no ring inside anything (${f.ringed.slice(0, 5).join(", ")})`, !f.ringed.length],
  [`a chip says how a model is paid for and nothing else (${f.chipsOf.slice(0, 5).join(", ")})`, !f.chipsOf.length],
  [`no word left alone on a line (${f.orphans.slice(0, 3).join(", ")})`, !f.orphans.length],
  [`an empty list's words on the search's edge (${f.noneOff})`, f.noneOff < 2],
  [`Refresh under Close (${f.lookOff})`, f.lookOff < 2],
  [`the filters run to the sheet's edges (${f.railShort} short)`, innerPhone() ? f.railShort < 2 : true],
  [`no name a letter a line (${f.broken.join(", ")})`, !f.broken.length],
  [`no outlined box (${f.outlined.slice(0, 5).join(", ")})`, !f.outlined.length],
];

let phoneNow = false;
const innerPhone = () => phoneNow;
const emulate = async (vp) => {
  phoneNow = vp.width <= 600;
  await app.send("Emulation.setDeviceMetricsOverride", { width: vp.width, height: vp.height, deviceScaleFactor: 2, mobile: vp.width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", vp.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
};
/**
 * The stand-in accounts told to the lists and rows watched before `LAYER` was in (its own notes: they never hear of it):
 * the New project sheet, mounted with the shell, reads what every picker shares as the app starts.
 */
const EARLIER = `(() => {
  const p = __pill.the(), S = window.__shot;
  const through = (w, map) => {
    for (const fn of [...w.listeners]) {
      const told = (value, ...more) => fn(map(value), ...more);
      w.listeners.delete(fn);
      w.listeners.add(told);
      if (w.has) told(w.value, w.pending, w.cut);
    }
  };
  let lists = 0;
  for (const [key, w] of [...p.watched]) {
    const row = /^r:account:(.*)$/s.exec(key);
    if (row) through(w, (r) => (r && S.patch.has(row[1]) ? { ...r, ...S.patch.get(row[1]) } : r));
    else if (key.startsWith("l:") && key.includes("account") && !key.includes("git_account")) through(w, (keys) => [...new Set([...(keys ?? []), ...S.rows.account.keys()])]), lists++;
  }
  return lists;
})()`;
const fresh = async (vp, mode, before = "true") => {
  await emulate(vp);
  // From a blank page: the same address but for its hash would not load again.
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main')`, 30_000);
  await app.send("Emulation.setEmulatedMedia", { features: vp.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [{ name: "hover", value: "hover" }, { name: "pointer", value: "fine" }] });
  await app.run(before);
  await app.run(LAYER);
  await app.run(`(window.__shot.patch.set("Claude Max", ${J(claude)}), window.__shot.account("opencode", ${J(opencode)}), true)`);
  await app.run(EARLIER);
  await wait(500);
};
const go = async (hash, ready) => {
  await app.run(`location.hash = ${J(hash)}`);
  await app.until(ready, 15_000);
  await wait(500);
};
const press = (key, code = key, modifiers = 0) => ["keyDown", "keyUp"].reduce((p, type) => p.then(() => app.send("Input.dispatchKeyEvent", { type, key, code, modifiers, windowsVirtualKeyCode: { Enter: 13, Escape: 27, ArrowDown: 40, ArrowUp: 38, " ": 32 }[key] ?? 0, ...(type === "keyDown" && key === " " ? { text: " " } : {}), ...(type === "keyDown" && key === "Enter" ? { text: "\r" } : {}) })), Promise.resolve());
const type = (text) => app.send("Input.insertText", { text });

try {
  // ------------------------------------------------------------------ the workspace
  await seedSources({ cmd, rows, synced: (ok) => settle(ok, "pill-router's models"), url: router.url });

  // ------------------------------------------------------------------ the flows, once
  const desk = VIEWPORTS[0];
  await fresh(desk, "ink");
  const openPage = (h, label) => go(`#/settings/models/${h}`, `${title} === ${J(label)} && !!document.querySelector('.us-page .hx-page')`);
  await openPage("opencode", "OpenCode");
  const now = () => routing().harness_sources?.opencode ?? {};
  await app.run(`${src("api:OpenRouter")}.click()`);
  await settle(() => J(now().providers) === J(["Acme Router"]) && now().account && now().pill_router, "OpenRouter off, the rest kept");
  await app.until(`${src("api:OpenRouter")}.getAttribute('aria-checked') === 'false' && !${src("api:OpenRouter")}.disabled`, 8000);
  await app.run(`${src("api:OpenRouter")}.click()`);
  await settle(() => J(now().providers) === J(["Acme Router", "OpenRouter"]), "OpenRouter on again, tried last");
  cmd("harness.set_sources", FULL);

  // The sheet by keys alone: typed, down to the list, Space, Enter.
  await app.run(`${btn("document.querySelector('.ms-models')", "Add models")}.click()`);
  await app.until(`!!document.querySelector('.am-row')`, 8000);
  await wait(400);
  check("sheet", [["the search has the focus as it opens", await app.run(`document.activeElement?.classList.contains('am-q') === true`)]]);
  await type("mistral");
  await app.until(`document.querySelectorAll('.am-row').length === 1`, 5000);
  await press("ArrowDown");
  await wait(150);
  check("sheet", [["Down goes to the first row", await app.run(`document.activeElement?.getAttribute('role') === 'option'`)]]);
  await press(" ", "Space");
  await wait(150);
  check("sheet", [["Space ticks it", await app.run(`document.activeElement?.getAttribute('aria-selected') === 'true'`)], ["one change said", await app.run(`/1 change\\b/.test(document.querySelector('.am-counts').innerText)`)]]);
  await press("ArrowUp");
  await wait(150);
  check("sheet", [["Up from the first row is the search", await app.run(`document.activeElement?.classList.contains('am-q') === true`)]]);
  await press("Enter");
  await settle(() => routing().harness_models?.opencode?.["api:OpenRouter"]?.["mistral-large-4"] === true, "Enter applied it for OpenCode on OpenRouter");
  await app.until(`!document.querySelector('.am-row')`, 8000);
  check("sheet", [["another harness is left as it was", routing().harness_models?.pi === undefined], ["the provider's own switch is left as it was", rows("account").find((a) => a.name === "OpenRouter").catalog.models["mistral-large-4"].enabled === false]]);
  await app.run(`${btn("document.querySelector('.ms-models')", "Add models")}.click()`);
  await app.until(`!!document.querySelector('.am-row')`, 8000);
  await wait(300);
  await press("Escape");
  await app.until(`!document.querySelector('.am-row')`, 5000);
  // A model named by hand, on the custom provider alone.
  await app.run(`${btn("document.querySelector('.ms-models')", "Add models")}.click()`);
  await app.until(`!!document.querySelector('.am-custom')`, 8000);
  await app.run(`(document.querySelector('.am-custom').open = true, document.querySelector('.am-id').focus(), true)`);
  await type("acme-odd-9");
  await press("Enter");
  await settle(() => routing().harness_models?.opencode?.["api:Acme Router"]?.["acme-odd-9"] === true, "a Custom ID on for OpenCode");
  await press("Escape");
  await wait(400);

  // pill-router's page: OpenCode off it and on, its account and providers kept.
  await go("#/settings/models/provider/router", `${title} === 'pill-router' && !!document.querySelector('.pr-harnesses')`);
  const prSwitch = `document.querySelector('.pr-harnesses li[data-harness=opencode] [role=switch]')`;
  await app.run(`${prSwitch}.click()`);
  await settle(() => now().account === true && !now().pill_router && now().providers.length === 2, "off pill-router, the rest kept");
  await app.until(`${prSwitch}.getAttribute('aria-checked') === 'false' && !${prSwitch}.disabled`, 8000);
  await app.run(`${prSwitch}.click()`);
  await settle(() => now().account === true && now().pill_router && now().providers.length === 2, "on it again");

  // A new thread on the source picked, and what the hub kept of it.
  await go("#/", `!!document.querySelector('.comp .u-mp-chip')`);
  await app.run(`document.querySelector('.comp .u-mp-chip').click()`);
  await app.until(`!!document.querySelector('.u-mp-q')`, 8000);
  await app.run(`document.querySelector('.u-mp-q').focus()`);
  await type(SONNET);
  const pick = (from, h = "OpenCode") => `[...document.querySelectorAll('.u-mp-row .u-mp-pick')].find((b) => (b.getAttribute('aria-label') ?? '').startsWith(${J(`${SONNET_WORDS}, ${h}, ${from}`)}))`;
  await app.until(`!!${pick("OpenRouter")} && !!${pick("pill-router")}`, 8000);
  await app.run(`${pick("OpenRouter")}.click()`);
  await wait(300);
  await press("Escape");
  await wait(300);
  check("composer", [["the chip names the source", await app.run(`document.querySelector('.comp .u-mp-chip-src')?.textContent.trim() === 'OpenRouter'`)]]);
  // In a short window, a model listed twice and its second row chosen: the picker opens again on that row, not its twin.
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 480, deviceScaleFactor: 2, mobile: false });
  await wait(400);
  const reopen = async () => {
    await app.run(`document.querySelector('.comp .u-mp-chip').click()`);
    await app.until(`!!document.querySelector('.u-mp-row')`, 8000);
    await wait(500);
  };
  await reopen();
  const second = await app.run(`(() => {
    const all = [...document.querySelectorAll('.u-mp-row')], name = (r) => r.querySelector('.u-mp-n').textContent;
    const r = all.findLast((x, i) => all.findIndex((y) => name(y) === name(x)) < i);
    if (!r) return null;
    r.querySelector('.u-mp-pick').click();
    return r.dataset.k;
  })()`);
  await wait(300);
  await press("Escape");
  await app.until(`!document.querySelector('.u-mp-row')`, 5000);
  await wait(300);
  await reopen();
  const seen = await app.run(`(() => {
    const list = document.querySelector('.u-mp-list'), l = list.getBoundingClientRect();
    const on = [...document.querySelectorAll('.u-mp-row')].filter((r) => r.querySelector('.u-mp-pick').getAttribute('aria-current') === 'true');
    const b = on[0]?.getBoundingClientRect();
    return { on: on.map((r) => r.dataset.k), scroll: list.scrollTop, whole: !!b && b.top >= l.top - 0.5 && b.bottom <= l.bottom + 0.5 };
  })()`);
  check("reveal", [[`the second row of a model on two sources is the one chosen (${J({ second, seen })})`, !!second && J(seen.on) === J([second])], [`in sight, past the list's top (${J(seen)})`, seen.whole && seen.scroll > 0]]);
  await press("Escape");
  await emulate(desk);
  await wait(400);
  const made = await app.run(`__pill.the().send("thread.create", { title: "On a source", model: ${J(SONNET)}, harness: "opencode", source: "api:OpenRouter" }).answer.then((a) => a.ok)`);
  check("thread", [["the hub takes a thread on that source", made === true && rows("thread").some((t) => t.title === "On a source" && t.source === "api:OpenRouter")]]);

  // A hub from before sources, then one that takes them and does not offer the part, OpenCode on several there already:
  // one source at a time on each, the segmented control, and nothing of the rest.
  await app.send("Page.enable", {});
  for (const [who, ...hidden] of [
    // That hub never kept several for any harness either: Pi's, set above, are not in what it says.
    ["older hub", "harness.set_sources", "harness_sources"],
    ["part not offered", "feat:multi_source_harnesses"],
  ]) {
    if (who === "older hub") cmd("harness.set_auth", { harness: "opencode", mode: "pill_router" });
    else cmd("harness.set_sources", FULL);
    // What the hub says read as that hub's from the page's first message on: the app asks for it as it starts.
    const masked = await app.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `(() => {
        const d = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data");
        const hidden = ${J(hidden)}.map((w) => '"' + w + '"');
        const holds = (s) => hidden.some((w) => s.includes(w));
        const without = (s) => hidden.reduce((t, w) => t.replaceAll(w, '"not_here"'), s);
        const parse = JSON.parse;
        JSON.parse = (text, ...more) => parse(typeof text === "string" && holds(text) ? without(text) : text, ...more);
        Object.defineProperty(MessageEvent.prototype, "data", { ...d, get() {
          const v = d.get.call(this);
          if (typeof v === "string") return holds(v) ? without(v) : v;
          if (!v || typeof v !== "object" || v instanceof ArrayBuffer || v instanceof Blob) return v;
          let s = "";
          try { s = JSON.stringify(v); } catch { return v; }
          return s && holds(s) ? parse(without(s)) : v;
        } });
      })()`,
    });
    await fresh(desk, "ink");
    await openPage("opencode", "OpenCode");
    let f = await app.run(FACTS);
    check(who, [["one source at a time", f.seg.join("|") === "Account|API Provider|pill-router"], ["no Sources ledger", !f.sources.length], ["no Add models", !f.addModels]]);
    await go("#/settings/models", `!!document.querySelector('.us-page ul[aria-label=Harnesses]')`);
    check(who, [["one word on its row", ((await app.run(FACTS)).chips.opencode ?? []).length === 1]]);
    await go("#/settings/models/provider/router", `${title} === 'pill-router' && !!document.querySelector('.pr-models .acx-m')`);
    f = await app.run(FACTS);
    check(who, [["pill-router's models say no origin", !f.origins.length], ["and none is added there", !f.addModels]]);
    await go("#/", `!!document.querySelector('.comp .u-mp-chip')`);
    await app.run(`document.querySelector('.comp .u-mp-chip').click()`);
    await app.until(`!!document.querySelector('.u-mp-q')`, 8000);
    await app.run(`document.querySelector('.u-mp-q').focus()`);
    await type(SONNET);
    await wait(500);
    f = await app.run(FACTS);
    check(who, [[`no source on a model's row (${J(f.picks)})`, f.picks.length > 0 && f.picks.every(([, from]) => !from)]]);
    await press("Escape");
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: masked.identifier ?? masked.result?.identifier });
  }
  cmd("harness.set_sources", FULL);

  // The guide: OpenCode is on pill-router already, so its one tap leaves OpenCode's other sources alone.
  await fresh(desk, "ink");
  const advanced = `document.querySelector('.onb .onb-adv > .onb-lk')`;
  await go("#/onboarding/harnesses", `!!${advanced}`);
  await app.run(`${advanced}.click()`);
  const useAll = `[...document.querySelectorAll('.onb button')].find((b) => /^Use for/.test(b.getAttribute('aria-label') ?? b.textContent.trim()))`;
  await app.until(`!!${useAll}`, 8000).catch(() => failures.push("the guide never offered pill-router"));
  await app.run(`${useAll}?.click()`);
  await settle(() => routing().harnesses?.["claude-code"]?.mode === "pill_router", "the guide put Claude on pill-router");
  // It moves them one after another: all of them moved before each is put back, or the last would land over that.
  for (let was = "", is = J(routing().harnesses); is !== was; is = J(routing().harnesses)) (was = is), await wait(1500);
  check("guide", [["OpenCode keeps every source", J({ harness: "opencode", ...now() }) === J(FULL)]]);
  for (const h of ["claude-code", "antigravity"]) cmd("harness.set_auth", { harness: h, mode: "account" });
  cmd("harness.set_auth", { harness: "codex", mode: "api", provider: "OpenRouter" });

  // ------------------------------------------------------------------ the pictures
  for (const vp of TAKEN) {
    for (const mode of MODES) {
      const tag = `${vp.name}-${mode}`;
      await fresh(vp, mode);
      const shoot = async (name, pages) => {
        const files = [];
        await app.run(`window.__sc = (() => { let s = document.querySelector('.us-page .u-set-col')?.parentElement; while (s && !(/(auto|scroll)/.test(getComputedStyle(s).overflowY) && s.scrollHeight > s.clientHeight + 1)) s = s.parentElement; return s ?? document.scrollingElement; })(); window.__sc.scrollTop = 0; true`);
        for (let i = 1; i <= pages; i++) {
          await wait(300);
          const file = `${name}-${tag}-${i}.png`;
          await app.shot(join(out, file));
          files.push(file);
          if (i === pages || !(await app.run(`(() => { const s = window.__sc; const at = s.scrollTop; s.scrollTop = at + s.clientHeight - 96; return s.scrollTop > at + 4; })()`))) break;
        }
        return files;
      };
      const state = async (route, name, checks, pages = 1) => {
        const files = await shoot(name, pages);
        const facts = await app.run(FACTS);
        const failed = check(`${name} ${tag}`, [...sound(facts), ...checks(facts)]);
        manifest.push({ route, state: name, viewport: vp.name, theme: mode, files, failed });
      };
      const shut = async () => {
        await press("Escape");
        await app.until(`!document.querySelector('.am-row') && !document.querySelector('.u-mp-row')`, 5000).catch(() => null);
        await wait(350);
      };

      await go("#/settings/models", `!!document.querySelector('.us-page ul[aria-label=Harnesses] li[data-harness=opencode] .ms-tok')`);
      await state("Settings > Models", "harnesses", (f) => [
        [`OpenCode's sources and counts (${f.chips.opencode})`, /^Account,pill-router,2 APIs,\d+ models$/.test(String(f.chips.opencode))],
        [`Pi's, no account (${f.chips.pi})`, /^pill-router,1 API,\d+ models$/.test(String(f.chips.pi))],
        ["an AI lab's harness keeps its one word", f.chips["claude-code"]?.length === 1],
      ]);

      await openPage("opencode", "OpenCode");
      await state("Settings > Models > OpenCode", "opencode", (f) => [
        ["account, pill-router and both providers on", ["account", "pill_router", "api:OpenRouter", "api:Acme Router"].every((k) => f.sources.some(([s, on]) => s === k && on === "true"))],
        ["models under each source", f.groups.length === 4],
        ["Add models", f.addModels && !f.byHand],
      ], 3);
      await app.run(`${btn("document.querySelector('.ms-models')", "Add models")}.click()`);
      await app.until(`!!document.querySelector('.am-row')`, 8000);
      await wait(500);
      await state("Settings > Models > OpenCode > Add models", "add-models-opencode", (f) => [
        [`a filter a source, counted (${f.filters})`, f.filters.length === 5 && f.filters.every((x) => /\d+$/.test(x))],
        ["one model on three sources is three rows", f.rows.filter((r) => r.startsWith(SONNET)).length === 3],
        ["Custom ID, for the custom provider", f.custom],
      ]);
      await app.run(`(() => { const q = document.querySelector('.am-q'); q.value = 'sonnet'; q.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.until(`document.querySelectorAll('.am-row').length === 3`, 5000).catch(() => null);
      await app.run(`document.querySelectorAll('.am-row')[1].click()`);
      await wait(300);
      await state("Settings > Models > OpenCode > Add models", "add-models-opencode-search", (f) => [["found on each source", f.rows.length === 3], ["one change", /1 change\b/.test(f.text)]]);
      await app.run(`(() => { const q = document.querySelector('.am-q'); q.value = 'zzzz'; q.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await wait(300);
      await state("Settings > Models > OpenCode > Add models", "add-models-none", (f) => [["says none is found", /No model called zzzz/.test(f.text)]]);
      await shut();

      await openPage("pi", "Pi");
      await state("Settings > Models > Pi", "pi", (f) => [["no account row", !f.sources.some(([s]) => s === "account")], ["pill-router and OpenRouter on", f.groups.length === 2], ["Add models", f.addModels]], 2);
      await app.run(`${btn("document.querySelector('.ms-models')", "Add models")}.click()`);
      await app.until(`!!document.querySelector('.am-row')`, 8000);
      await wait(400);
      await state("Settings > Models > Pi > Add models", "add-models-pi", (f) => [["no Custom ID: nothing it is on lacks a list", !f.custom], ["no account", !f.filters.some((x) => x.startsWith("Account"))]]);
      await shut();

      // A provider that lists no models: one is named by hand.
      await openPage("opencode", "OpenCode");
      await app.run(`${btn("document.querySelector('.ms-models')", "Add models")}.click()`);
      await app.until(`!!document.querySelector('.am-custom')`, 8000);
      await app.run(`(document.querySelector('.am-custom').open = true, document.querySelector('.am-custom').scrollIntoView({ block: 'end' }), true)`);
      await wait(400);
      await state("Settings > Models > OpenCode > Add models > Custom ID", "add-models-custom-id", (f) => [["the field shows", f.custom]]);
      await shut();

      await go("#/settings/models/provider/router", `${title} === 'pill-router' && !!document.querySelector('.pr-models .acx-m')`);
      await state("Settings > Models > pill-router", "pill-router", (f) => [["API and Subscription", f.origins.sort().join() === "API,Subscription"], ["Add models", f.addModels]], 3);
      await app.run(`${btn("document.querySelector('.pr-models')", "Add models")}.click()`);
      await app.until(`!!document.querySelector('.am-row')`, 8000);
      await wait(400);
      await state("Settings > Models > pill-router > Add models", "add-models-pill-router", (f) => [
        [`what a model can do, counted (${f.filters})`, f.filters[0] === "All API6" || /^All API\s?6$/.test(f.filters[0])],
        ["only what it serves by API key", f.rows.length === 6 && !f.rows.some((r) => r.startsWith("claude-opus-5-5"))],
        ["no Custom ID", !f.custom],
      ]);
      await shut();

      for (const [h, label] of [["claude-code", "Claude"], ["codex", "ChatGPT"]]) {
        await openPage(h, label);
        await state(`Settings > Models > ${label}`, h, (f) => [["one source of three", f.seg.join("|") === "Account|API Provider|pill-router"], ["no Sources ledger", !f.sources.length], ["no model by hand, no Add models", !f.byHand && !f.addModels]]);
      }
      await go("#/settings/models/provider/Claude%20Max", `!!document.querySelector('.us-page .acx-models-sec .acx-models')`);
      await state("Settings > Models > Claude account", "claude-account", (f) => [["no model by hand", !f.byHand]]);
      await go("#/settings/models/provider/OpenRouter", `!!document.querySelector('.us-page .acx-models-sec .acx-models')`);
      await state("Settings > Models > OpenRouter", "openrouter", (f) => [["a key's provider still takes one by hand", f.byHand]], 2);

      const search = `(() => { const q = document.querySelector('.u-mp-q'); q.value = 'sonnet-4'; q.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
      const twice = (f) => [[`one model, a chip a source (${J(f.picks)})`, ["Account", "pill-router", "OpenRouter"].every((s) => f.picks.some(([n, p]) => n === SONNET_WORDS && p === s))]];
      await go("#/new", `!!document.querySelector('.comp .u-mp-chip')`);
      await app.run(`document.querySelector('.comp .u-mp-chip').click()`);
      await app.until(`!!document.querySelector('.u-mp-q')`, 8000);
      await app.run(search);
      await wait(500);
      await state("Home > the model picker", "picker", twice);
      await app.run(`${pick("pill-router")}?.click()`);
      await wait(400);
      await shut();
      await state("Home > the model picked", "picker-chip", (f) => [[`the source whole on the chip (${f.cut})`, !f.cut.length]]);
      check(`picker-chip ${tag}`, [["the chip names the source", await app.run(`document.querySelector('.comp .u-mp-chip-src')?.textContent.trim() === 'pill-router'`)]]);

      await app.run(`location.hash = '#/settings/projects/add'`);
      await app.until(`${TEAM} && !!document.querySelector('.np-role .u-mp-chip')`, 10_000);
      await wait(500);
      await app.run(`document.querySelector('.np-role .u-mp-chip').click()`);
      await app.until(`!!document.querySelector('.u-mp-q')`, 8000);
      await app.run(search);
      await wait(400);
      await state("New project > a role's model", "picker-new-project", twice);
      await shut();
      await press("Escape");
      await wait(400);

      const project = rows("project").find((p) => !p.archived)?.id;
      await go(`#/p/${project}/roles`, `!!document.querySelector('.rl-ctl .u-mp-chip')`).catch(() => failures.push(`roles page never drew ${tag}`));
      await app.run(`document.querySelector('.rl-ctl .u-mp-chip')?.click()`);
      await app.until(`!!document.querySelector('.u-mp-q')`, 8000).catch(() => null);
      await app.run(search).catch(() => null);
      await wait(400);
      await state("Project > Roles > a role's model", "picker-role", twice);
      await shut();
    }
  }
} finally {
  await app.close();
  router.close();
  writeFileSync(join(out, "manifest.json"), J({ taken: new Date().toISOString(), viewports: TAKEN, modes: MODES, states: manifest, failures }, null, 2));
  writeFileSync(
    join(out, "manifest.md"),
    ["# Several sources: screenshots", "", `${manifest.length} states, ${manifest.reduce((n, s) => n + s.files.length, 0)} pictures, ${failures.length} failed checks.`, "", "| Route | State | Viewport | Theme | Pictures | Checks |", "|---|---|---|---|---|---|", ...manifest.map((s) => `| ${s.route} | ${s.state} | ${s.viewport} | ${s.theme} | ${s.files.join(", ")} | ${s.failed.length ? `FAIL: ${s.failed.join("; ")}` : "ok"} |`), ""].join("\n"),
  );
}
console.log(`${manifest.length} states, ${failures.length} failed checks; shots in ${out}`);
for (const f of failures) console.log(`- ${f}`);
process.exit(failures.length ? 1 : 0);
