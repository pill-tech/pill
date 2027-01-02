// Pictures of the structured breadcrumbs in the running app (wiki ux/structured-breadcrumbs, "implementation and
// verification" 4), on the demo's hub with its realistic workspace and the deep case of test/breadcrumbs-seed.mjs: the 16
// scenes on Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), in Ink and Paper, then the cases
// taken once in Ink. Each header is read as it is taken: what its trail says, and anything out of place (`bad`).
// notes.json holds all of it.
//
//   CHROME=… node test/breadcrumbs-shots.mjs <folder>      SHOTS_DEVICES=phone SHOTS_MODES=ink SHOTS_SCENES=01,08 SHOTS_ONCE=0

import { mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { keysDown, keysUp } from "./cite-popover-lib.mjs";
import { LONG, chain, seedBreadcrumbs } from "./breadcrumbs-seed.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const out = resolve(process.argv[2] ?? "breadcrumbs-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "inbox_history,terminal,views_ux_v2" });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const list = (v) => (process.env[v] ?? "").split(",").filter(Boolean);
const [DEV, MODES, SCENES] = [list("SHOTS_DEVICES"), list("SHOTS_MODES"), list("SHOTS_SCENES")];
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((d) => !DEV.length || DEV.includes(d.name));
const notes = [];
const taken = [];

/** The trails on screen and what is wrong with one. */
const READ = `(() => {
  const box = (e) => e.getBoundingClientRect();
  const seen = (e) => { const r = box(e); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== "hidden" && !e.closest("[inert]"); };
  const words = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
  const coarse = matchMedia("(pointer: coarse)").matches || document.documentElement.dataset.uAt === "phone";
  const bad = [];
  if (document.documentElement.scrollWidth > innerWidth + 1) bad.push("the page is wider than the window");
  const trails = [...document.querySelectorAll("nav.u-cr")].filter(seen).map((nav) => {
    const head = nav.closest("header, [data-trail-host]") ?? nav.parentElement;
    const h = box(head), n = box(nav);
    const items = [...nav.querySelectorAll(".u-cr-a")];
    for (const a of items) {
      const r = box(a);
      if (coarse ? r.width < 43.5 || r.height < 43.5 : r.height < 23.5) bad.push("target " + a.textContent + " " + r.width.toFixed(1) + "x" + r.height.toFixed(1));
      const g = box(a.querySelector(".u-cr-g") ?? a);
      if (r.right > h.right + 0.5 || g.left < h.left - 0.5) bad.push(a.textContent + " runs out of its header");
    }
    if (n.height > (coarse ? 45 : 25)) bad.push("the trail is " + n.height.toFixed(1) + " high");
    for (const e of head.querySelectorAll("button, a, [role=button]")) {
      if (nav.contains(e) || !seen(e)) continue;
      const r = box(e);
      if (r.left < n.right - 0.5 && r.right > n.left + 0.5 && r.top < n.bottom - 0.5 && r.bottom > n.top + 0.5) bad.push("the trail lies over " + (e.getAttribute("aria-label") || e.className) + " " + [r.left, r.top, r.right, r.bottom].map(Math.round) + " / " + [n.left, n.top, n.right, n.bottom].map(Math.round));
    }
    const t = [...(head.parentElement ?? head).querySelectorAll("h1, h2.dlv-title")].find((e) => seen(e) && !e.classList.contains("sr"));
    if (t && nav.dataset.shape === "stacked" && getComputedStyle(nav).direction === "ltr") {
      const d = words(t).left - words(items[0].querySelector(".u-cr-l, .u-cr-g") ?? items[0]).left;
      const first = box(items[0].querySelector(".u-cr-g") ?? items[0]).left;
      if (Math.abs(words(t).left - first) > 0.6 && !items[0].querySelector(".u-cr-i")) bad.push("the title starts " + d.toFixed(1) + " from the trail");
      if (items[0].querySelector(".u-cr-i") && Math.abs(words(t).left - first) > 0.6) bad.push("the title starts " + (words(t).left - first).toFixed(1) + " from the trail's icon");
    }
    return { says: items.map((a) => a.querySelector(".u-cr-l")?.textContent ?? "…").concat([...nav.querySelectorAll(".u-cr-leaf")].map((e) => "[" + e.textContent + "]")).join(" › "), title: t?.textContent.trim().slice(0, 60) ?? "", shape: nav.dataset.shape, room: nav.dataset.room, head: Math.round(h.height) };
  });
  const back = [...document.querySelectorAll('header use[href="#i-back"], .akv-nav use[href="#i-back"], .mh use[href="#i-back"]')].filter((e) => seen(e.closest("svg")) && !e.closest(".dlv-sibs, .rq-bar")).map((e) => e.closest("button, a")?.getAttribute("aria-label"));
  if (back.length) bad.push("a back glyph in a header: " + back);
  return { trails, bad };
})()`;

async function take(app, d, mode, scene) {
  await wait(700);
  const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${scene}.png`;
  await app.shot(join(out, file));
  const read = await app.run(READ);
  taken.push({ file, hash: await app.run("location.hash"), ...read });
  for (const b of read.bad) notes.push(`${file}: ${b}`);
}

const go = (app, project, screen, opts) => app.run(`(__pill.go(${J({ project, screen })}${opts ? `, ${J(opts)}` : ""}), true)`);
const shown = (app, sel, ms = 20_000) => app.until(`[...document.querySelectorAll(${J(sel)})].some((e) => e.getClientRects().length > 0)`, ms);
const press = (app, sel) => app.run(`(() => { const e = [...document.querySelectorAll(${J(sel)})].find((x) => x.getClientRects().length > 0); if (!e) throw new Error("nothing to press: " + ${J(sel)}); e.click(); return true; })()`);
const escape = (app) => app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }))`);
const FOLD = `window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", metaKey: true, bubbles: true }))`;

async function load(app, d, mode, hash = "#/", query = "") {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${query}${hash}` });
  await app.until(`typeof __pill !== "undefined" && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector(".app.r27")`, 60_000);
  if (d.finger) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });
}
async function device(app, d) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 || !!d.mobile });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: !!d.finger, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: d.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] : [] });
}

/** The scenes, each from a screen it is opened from. */
function scenes(app, s, d) {
  const P = s.project;
  const phone = d.width <= 600;
  const thread = (id, run) => ({ kind: "thread", id, ...(run ? { run } : {}) });
  const TH = ".th #th-title";
  const askFromInbox = async () => { await go(app, null, { kind: "needs" }); await wait(500); await go(app, null, { kind: "needs", ask: s.ask }); await shown(app, `.main.akv[data-ask="${s.ask}"] .akv-t`); };
  const expand = async () => { await askFromInbox(); await shown(app, ".akpin .dlv-expand, .akpin [aria-label^='Full screen'], .akpin [aria-label^='Expand']", 30_000); await press(app, ".akpin .dlv-expand, .akpin [aria-label^='Full screen'], .akpin [aria-label^='Expand']"); await shown(app, `.akp-file:not([data-placement="panel"]) .dlv-bar`); };
  return [
    ["01-discussion", async () => { await go(app, P, { kind: "none" }); await wait(300); await go(app, P, thread(s.threads[0])); await shown(app, TH); }],
    ["02-subagent-two", async () => { await go(app, P, thread(s.threads[1])); await shown(app, TH); }],
    ["03a-subagent-five", async () => { await go(app, P, thread(s.deep)); await shown(app, TH); }],
    ["03b-subagent-five-path", async () => { await go(app, P, thread(s.deep)); await shown(app, ".u-cr-more"); await press(app, ".u-cr-more"); await shown(app, ".u-cr-menu"); }, async () => { await escape(app); await wait(300); }],
    ["04-run-in-run", async () => { await go(app, null, thread(s.runs)); await shown(app, TH); await wait(800); await go(app, null, thread(s.runs, "run_rt2")); await shown(app, ".th #th-run-title"); }],
    ["05-ask-from-inbox", askFromInbox],
    ["06-ask-from-subagent", async () => { await go(app, P, thread(s.deep)); await shown(app, TH); await go(app, P, { kind: "needs", ask: s.ask }); await shown(app, ".main.akv .akv-t"); }],
    ["07-nested-ask", async () => {
      // The thread stands under the ask once this device holds its row, which says so: opened again from there until it does.
      const under = `[...document.querySelectorAll(".th nav.u-cr .u-cr-it[data-parent] .u-cr-l")].some((e) => e.textContent.trim() === "Visual sign-off: the new headers")`;
      for (let i = 0; i < 4; i++) { await askFromInbox(); await go(app, P, thread(s.discussion)); await shown(app, TH); if (await app.until(under, 3000).then(() => true, () => false)) break; }
      if (!(await app.run(under))) throw new Error("the discussion never stood under its ask");
      await go(app, P, { kind: "needs", ask: s.nested }); await shown(app, `.main.akv[data-ask="${s.nested}"] .akv-t`); }],
    ["08-file-in-ask", expand, async () => { await escape(app); await wait(400); }],
    ["09-file-in-ask-compare", async () => { await expand(); const cmp = `.akp-file .dlv-bar button[aria-label^="Compare"]`; if (await app.run(`!!document.querySelector(${J(cmp)})`)) await press(app, cmp); else { await press(app, `.akp-file .dlv-bar [aria-label="More"]`); await wait(400); await app.run(`[...document.querySelectorAll('[role^=menuitem]')].find((e) => /^Compare/.test(e.textContent.trim()))?.click()`); } await shown(app, `.dlv[data-placement="compare"]`); }, async () => { await escape(app); await wait(400); }],
    ["10-deliverable-page", async () => { await go(app, P, thread(s.deep)); await shown(app, TH); await go(app, P, { kind: "deliverable", id: s.deliverable }); await shown(app, ".dlv-page .dlv-bar"); }],
    ["11a-sub-outcome", async () => { await go(app, P, { kind: "outcome", id: s.part }); await shown(app, ".main.s10e h1"); }],
    ["11b-task", async () => { await go(app, P, { kind: "outcome", id: s.part, item: s.task }); await wait(800); }],
    ["12-wiki-doc", async () => { await go(app, P, { kind: "wiki", slug: s.wiki }); await shown(app, "#wk-dt"); }],
    ["13-files", async () => { await go(app, null, { kind: "files", node: s.node, path: s.folder }); await shown(app, "[data-path$='cut-01.txt']", 30_000); }],
    ["14-settings-page", async () => { await go(app, null, { kind: "settings-page", area: "models", path: ["claude-code"] }); await shown(app, ".us-page h1"); }],
    ["15-routine-run", async () => {
      await go(app, null, { kind: "runs" });
      await shown(app, ".rt-pane h1");
      await go(app, null, { kind: "runs", id: s.routine });
      await shown(app, ".rt-pg h1");
      if (phone) { await shown(app, "[id^=rt-run-]", 8000).then(() => press(app, "[id^=rt-run-]")); await shown(app, ".rt-runpg h1"); }
      else { await app.run(`[...document.querySelectorAll(".rt-acts button")].find((b) => b.textContent.trim() === "Edit")?.click()`); await shown(app, ".rt-formpg h1", 8000); }
    }, async () => { await go(app, null, { kind: "usage" }); await wait(300); }],
    ["16-sidebar-header", async () => { await go(app, P, { kind: "none" }); await wait(600); }],
  ].filter(([name]) => !SCENES.length || SCENES.some((x) => name.startsWith(x)));
}

async function attempt(app, d, mode, name, set, after) {
  try {
    await set();
    await take(app, d, mode, name);
  } catch (e) {
    notes.push(`${d.name}/${mode}/${name}: ${String(e?.message ?? e).slice(0, 300)}`);
    await app.shot(join(out, `error-${d.name}-${mode}-${name}.png`)).catch(() => {});
  }
  try {
    await after?.();
  } catch (e) {
    notes.push(`${d.name}/${mode}/${name}, after: ${String(e?.message ?? e).slice(0, 200)}`);
  }
}

async function start(d) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, realistic: true });
  const s = seedBreadcrumbs(app.hub);
  s.node ??= rows(app.hub, "node")[0]?.id;
  s.folder = realpathSync(s.folder);
  const runs = await app.run(`__pill.the().send("thread.create", { project: null, title: "Check the trace", harness: "claude-code" }).answer`);
  s.runs = runs.output.row.id;
  cmd(app.hub, "thread.send", { thread: s.runs, text: "show me run times" });
  const ran = rows(app.hub, "run").map((r) => r.routine);
  s.routine = (rows(app.hub, "routine").find((r) => ran.includes(r.id) && !r.scope?.project) ?? rows(app.hub, "routine").find((r) => ran.includes(r.id)) ?? rows(app.hub, "routine")[0])?.id;
  return { app, s };
}

for (const d of DEVICES) {
  const { app, s } = await start(d);
  try {
    await device(app, d);
    for (const mode of ["ink", "paper"].filter((m) => !MODES.length || MODES.includes(m))) {
      await load(app, d, mode);
      await wait(2500);
      for (const [name, set, after] of scenes(app, s, d)) await attempt(app, d, mode, name, set, after);
    }
    if (process.env.SHOTS_ONCE === "0") continue;
    const mode = "ink";
    const P = s.project;
    const T = (id) => ({ kind: "thread", id });
    await load(app, d, mode);
    if (d.name === "desktop") {
      await attempt(app, d, mode, "x1-folded", async () => { await go(app, P, T(s.threads[2])); await shown(app, "#th-title"); await app.run(`(${FOLD}, true)`); await wait(600); }, async () => { await app.run(`(${FOLD}, true)`); await wait(500); });
      await attempt(app, d, mode, "x2-split", async () => { await go(app, P, T(s.threads[2])); await shown(app, "#th-title"); await app.run(`(__pill.split.open(${J(s.deep)}, ${J(P)}), true)`); await shown(app, "#th-title-split", 8000); }, async () => { await app.run(`(__pill.split.close(), true)`); });
      await attempt(app, d, mode, "x3-popout-first", async () => { await load(app, d, mode, `#/p/${P}/t/${s.threads[3]}`, "&popout=1"); await shown(app, "#th-title"); });
      await attempt(app, d, mode, "x4-popout-on", async () => { await go(app, P, T(s.deep)); await wait(400); await go(app, P, { kind: "needs", ask: s.ask }); await shown(app, ".main.akv .akv-t"); });
      await attempt(app, d, mode, "x5-column-180", async () => { await load(app, d, mode, "#/"); await app.run(`localStorage.setItem("pill.sidebar.width.v1", "180")`); await load(app, d, mode, `#/p/${P}/t/${s.threads[1]}`); await shown(app, "#th-title"); }, async () => { await app.run(`localStorage.removeItem("pill.sidebar.width.v1")`); await load(app, d, mode, "#/"); });
      const pane = { ...d, name: "tablet-mouse", width: 834, height: 1194 };
      await device(app, pane);
      await attempt(app, pane, mode, "x6-tablet-mouse", async () => { await go(app, P, T(s.deep)); await shown(app, "#th-title"); });
      await device(app, d);
    }
    if (d.name === "phone") {
      const side = { ...d, name: "phone-side", width: 844, height: 390, mobile: true };
      await device(app, side);
      await attempt(app, side, mode, "x7-thread", async () => { await go(app, P, T(s.deep)); await shown(app, "#th-title"); });
      await attempt(app, side, mode, "x7-thread-keys", async () => { await go(app, P, T(s.threads[0])); await shown(app, "#msg"); await app.run(`(document.querySelector("#msg").focus(), true)`); await app.run(keysUp(190)); await wait(500); }, async () => { await app.run(keysDown); await app.run(`(document.activeElement?.blur(), true)`); });
      await device(app, d);
      await attempt(app, d, mode, "x8-quick-review", async () => { await go(app, null, { kind: "needs" }); await shown(app, ".main.mbi h1"); await app.run(`[...document.querySelectorAll(".mbi button")].find((b) => /review/i.test(b.getAttribute("aria-label") || b.textContent))?.click()`); await shown(app, "[data-review-queue]", 8000); });
      await attempt(app, d, mode, "x9-more-health", async () => { await go(app, null, { kind: "needs" }); await wait(500); await app.run(`[...document.querySelectorAll(".u-dock-b, .u-dock button")].find((b) => /^More/.test(b.getAttribute("aria-label") || b.textContent.trim()))?.click()`); await shown(app, ".u-more-health", 8000); await press(app, ".u-more-health"); await wait(400); }, async () => { await escape(app); await wait(400); });
    }
    if (d.name !== "tablet") {
      const at = scenes(app, s, d).filter(([n]) => /^(03a|08)/.test(n));
      await app.run(`(document.documentElement.dir = "rtl", true)`);
      for (const [name, set, after] of at) await attempt(app, d, mode, `rtl-${name}`, set, after);
      await app.run(`(document.documentElement.dir = "ltr", true)`);
    }
    const long = chain(app.hub, P, ["one", "two", "three", "four"].map((n) => `${LONG}, ${n}`));
    await attempt(app, d, mode, "xa-long-names", async () => { await go(app, P, T(long.at(-1))); await app.until(`/four$/.test(document.querySelector(".th #th-title")?.textContent.trim() ?? "")`, 20_000); });
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.json"), J({ notes, taken }, null, 1));
for (const t of taken) console.log(`${t.file}: ${t.trails.map((x) => `${x.says} | ${x.title} (${x.shape}, ${x.room}, ${x.head})`).join(" || ") || "no trail"}`);
console.log(`\n${taken.length} pictures, ${notes.length} notes`);
for (const n of notes) console.log(`- ${n}`);
