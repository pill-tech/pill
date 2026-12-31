// Pictures and measures of the keyboard's focus on what is chosen in the Built-In Views (itm_01MAM07W2AJ3TQMAB33PZ5MM52),
// drawn by the real app on a real hub at the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and a phone
// (390x844, a finger), in Dark and Light. Each of TARGETS is chosen as a click chooses it, then left and come back to with
// real Tab keys, and its tone is sampled from the app's own picture before and after: they must differ, and every word on
// it must read at 4.5:1. A target a device does not draw is said as such; one no device draws is a miss.
//
// `--stock <folder>` takes the packages from another folder (the ones before a change): what misses is then only said.
// `facts.json` holds every measure. `folded` is the tablet with its sidebar folded away, where the calendar has room for its month, and draws that View alone. `--device` and `--mode` run one alone, so all of them can run side by side, each to its own folder. Not a test of the suite.
//
//   CHROME=… node test/stock-views-focus-shots.mjs --out <folder> [--stock <folder>] [--view <template_id>] [--device desktop|tablet|folded|phone] [--mode dark|light]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { packages } from "./stock-views-shots.mjs";

const SELECTED = '[aria-selected="true"]';
const CURRENT = '[aria-current="true"]';
const PRESSED = '[aria-pressed="true"]';
/** What takes the focus and can be chosen: `sel` its class, `on` how it says so, `paint` the part that takes the tone when
 * it is not itself (`pseudo` when that is one of its own), `box` the part to sample it in when much else stands on it, `inverse` for one drawn in the text's own colour (it dims in focus rather than lights), `red` the
 * words in the fault's ink it may hold (one that starts with an attribute is said of the target itself), `kit3` for one of
 * the sheet every kit 3 stock View carries (fixtures/stock-kit3/sheet.css), whose words in focus are the kit's to say, `kit` for a row the
 * kit itself draws (`pill.ui.groupedList`). */
export const TARGETS = [
  { id: "customer_support.account_review", sel: ".sk-row", on: SELECTED, kit3: true },
  { id: "customer_support.answer_gaps", sel: ".sk-cell", on: CURRENT, kit3: true },
  { id: "customer_support.customer_issues", sel: ".sk-row", on: SELECTED, kit3: true },
  { id: "customer_support.escalations", sel: ".sk-row", on: SELECTED, kit3: true },
  { id: "cybersecurity.asset_inventory", sel: ".u-wrow", on: SELECTED, kit3: true, kit: true },
  { id: "cybersecurity.coverage", sel: ".sk-cell", on: CURRENT, kit3: true },
  { id: "design_creative.assembly_variants", sel: ".av-row", on: SELECTED, red: ['.dv-tok[data-tone="fault"]'] },
  { id: "design_creative.asset_licences", sel: ".dv-row", on: SELECTED, red: ['.dv-tok[data-tone="fault"]'] },
  { id: "design_creative.asset_shelf", sel: ".sh-tile", on: SELECTED, red: ['.dv-tok[data-tone="fault"]'] },
  { id: "design_creative.asset_shelf", sel: ".sh-tray", on: CURRENT, red: ['.sh-tray-s > [data-tone="fault"]'] },
  { id: "design_creative.component_states", sel: ".cs-row", on: SELECTED, paint: "td", red: ['.cs-c[data-k="absent"]', '.dv-tok[data-tone="fault"]'] },
  { id: "investing_markets.portfolio_review", sel: ".iv-cell", on: "[data-on]", red: ['[data-state="disputed"] > .iv-fn'] },
  { id: "marketing.publishing_calendar", sel: ".pc-chip", on: PRESSED, inverse: true },
  { id: "marketing.publishing_calendar", sel: ".pc-day", on: SELECTED, pseudo: "::before", box: ".pc-dh" },
  { id: "marketing.publishing_calendar", sel: ".pc-row", on: SELECTED, red: ['.pc-tok[data-tok="Clash"]', '.pc-tok[data-tok="Rights"]'] },
  { id: "product_management.feedback_themes", sel: ".ft-row", on: SELECTED },
  { id: "product_management.journey_map", sel: ".jm-ob", on: CURRENT },
  { id: "product_management.journey_map", sel: ".jm-gap", on: CURRENT },
  { id: "product_management.journey_map", sel: ".jm-orow", on: SELECTED },
  { id: "product_management.research_evidence", sel: ".re-cell", on: CURRENT },
  { id: "product_management.research_evidence", sel: ".re-row", on: SELECTED },
  { id: "product_management.research_evidence", sel: ".re-iv", on: PRESSED },
  { id: "sales.deal_room", sel: ".dr-who", on: PRESSED },
];

const PC = "marketing.publishing_calendar";
/** States TARGETS does not reach, most of them the calendar's: `name` for its picture, `press` a button pressed first,
 * `over` what must stand out from the tone it is on, `mark` a word of its own hidden from a screen reader, which must read. */
const STATES = [
  { id: PC, name: "pc-day-19-jan", sel: '.pc-day[data-day="2027-01-19"]', on: SELECTED, box: ".pc-dh", over: ".pc-chip[data-group]" },
  { id: PC, name: "pc-day-24-jan", sel: '.pc-day[data-day="2027-01-24"]', on: SELECTED, box: ".pc-dh", over: ".pc-chip[data-group]" },
  { id: PC, name: "pc-chip-moved", sel: '.pc-chip[data-moved]:not([aria-pressed="true"])', on: "", press: "+1 day" },
  { id: PC, name: "pc-chip-ghost", sel: ".pc-chip[data-ghost]", on: "", press: "+1 day" },
  { id: "investing_markets.portfolio_review", name: "iv-cell-reviewed", sel: '.iv-cell[data-state="reviewed"]', on: "[data-on]", press: "Mark reviewed", mark: ".iv-fn" },
];

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();

async function main() {
  const J = JSON.stringify;
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const arg = (name) => {
    const i = process.argv.indexOf(`--${name}`);
    return i > 0 ? process.argv[i + 1] : undefined;
  };
  const AA = 4.5;
  const out = resolve(arg("out") ?? "stock-views-focus-shots");
  mkdirSync(out, { recursive: true });
  const before = !!arg("stock");
  const stock = arg("stock") ? packages(resolve(arg("stock"))) : packages();
  const views = [...new Set(TARGETS.map((t) => t.id))].filter((id) => !arg("view") || id === arg("view")).map((id) => stock.find((p) => p.manifest.template_id === id));
  const slugOf = (p) => p.manifest.template_id.replace(/[._]/g, "-");
  const facts = [], misses = [], drawn = new Map();

  // In a View's own frame: finding and choosing a target, and what its words stand on, from the computed colours.
  const TOOLS = `(() => {
    const cv = document.createElement('canvas'); cv.width = cv.height = 1; const cx = cv.getContext('2d', { willReadFrequently: true });
    const lay = (list) => { cx.clearRect(0, 0, 1, 1); for (const c of list) { cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); } return [...cx.getImageData(0, 0, 1, 1).data].slice(0, 3); };
    const grounds = (e) => { const l = []; for (let p = e; p; p = p.parentElement) { const own = [getComputedStyle(p).backgroundColor]; const b = getComputedStyle(p, "::before"); if (b.content !== "none" && b.zIndex === "-1") own.push(b.backgroundColor); l.unshift(...own); } return l; };
    const lum = (c) => { const f = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2]; };
    const ratio = (x, y) => { const a = lum(x), b = lum(y); return Math.round(((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)) * 100) / 100; };
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    const T = {};
    const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden'; };
    T.of = (sel) => [...document.querySelectorAll(sel)].filter(seen);
    // Off a detail that covers the list, as a finger leaves it: the "‹ All rows" button at its head, or kit 3's Back.
    T.back = () => { const b = T.of('.u-bar-back')[0] ?? T.of('button').find((x) => /^\\u2039\\s*\\S/.test(x.textContent.trim())); if (b) b.click(); return !!b; };
    /** The target chosen and on screen; how it came to be, or null. */
    T.pick = async (sel, on) => {
      if (T.of(sel + on)[0]) return 'as drawn';
      const can = T.of(sel).filter((x) => x.getAttribute('aria-disabled') !== 'true' && !x.hasAttribute('data-ghost') && !x.hasAttribute('data-dim'));
      if (!can.length) return null;
      can[0].click(); await wait(500);
      if (!T.of(sel + on)[0]) { T.back(); await wait(500); }
      return T.of(sel + on)[0] ? 'by a click' : null;
    };
    T.words = (root) => { const got = []; for (const e of [root, ...root.querySelectorAll('*')]) { const t = [...e.childNodes].filter((n) => n.nodeType === 3).map((n) => n.textContent.trim()).join(' ').trim(); if (!t || !seen(e) || e.closest('[aria-hidden="true"]')) continue; const g = lay(grounds(e)); const i = lay(['rgb(' + g + ')', getComputedStyle(e).color]); got.push({ t: t.slice(0, 24), c: ratio(i, g), red: i[0] - Math.max(i[1], i[2]) > 40 }); } return got.sort((a, b) => a.c - b.c); };
    /** Each target that holds a red word, chosen or not, in focus: the words under it there, least first. */
    T.reds = async (sel) => {
      const got = [];
      for (const n of T.of(sel).map((_, i) => i)) {
        const e = T.of(sel)[n];
        if (!e || e.getAttribute('aria-disabled') === 'true' || !T.words(e).some((w) => w.red)) continue;
        e.focus({ focusVisible: true }); await wait(260);
        if (e.isConnected && e.matches(':focus-visible')) got.push(...T.words(e).filter((w) => w.red));
      }
      return got.sort((a, b) => a.c - b.c);
    };
    /** How far the least of what stands on a target is from its tone. */
    T.over = (e, sel) => { const g = lay(grounds(e)); const all = [...e.querySelectorAll(sel)].filter(seen).map((x) => ratio(lay(grounds(x)), g)); return all.length ? Math.min(...all) : null; };
    /** A part's own words on what it stands on. */
    T.reads = (e, sel) => { const x = e.querySelector(sel); if (!x || !seen(x)) return null; const g = lay(grounds(x)); return ratio(lay(['rgb(' + g + ')', getComputedStyle(x).color]), g); };
    globalThis.__f = T;
    return true;
  })()`;

  /** Run in the app's page: a PNG's commonest colour, which is a row's tone. */
  const TONE = `async (b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const img = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    const cv = new OffscreenCanvas(img.width, img.height), cx = cv.getContext('2d'); cx.drawImage(img, 0, 0);
    const d = cx.getImageData(0, 0, img.width, img.height).data;
    const n = new Map(); for (let i = 0; i < d.length; i += 4) { const k = d[i] + ',' + d[i + 1] + ',' + d[i + 2]; n.set(k, (n.get(k) ?? 0) + 1); }
    return [...n].sort((a, b) => b[1] - a[1])[0][0].split(',').map(Number);
  }`;
  const hex = (c) => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

  async function frameOf(app) {
    for (let tries = 0; tries < 150; tries++) {
      const { targetInfos } = await app.cdp("Target.getTargets", {});
      for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
        const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
        const run = async (expression) => {
          const r = await app.cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true }, sessionId);
          if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
          return r.result?.value;
        };
        if (await run(`!!document.querySelector('main') && !!document.documentElement.dataset.pointer`).catch(() => false)) {
          await run(TOOLS);
          return { run, close: () => app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {}) };
        }
        await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
      }
      await wait(100);
    }
    throw new Error("no View frame");
  }

  for (const [device, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["folded", 834, 1194, true], ["phone", 390, 844, true]].filter(([name]) => !arg("device") || name === arg("device"))) {
    const app = await openApp({ width, height, hover: !finger, realistic: true });
    try {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      if (finger) {
        await app.send("Emulation.setScrollbarsHidden", { hidden: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      const project = rows(app.hub, "project").find((x) => x.name === "Cobalt")?.id ?? rows(app.hub, "project")[0]?.id;
      for (const p of views) cmd(app.hub, "sidebar_page.upsert", { project, slug: slugOf(p), title: p.manifest.title, icon: p.manifest.icon, layout: p.manifest.layout, html: p.html, contracts: p.manifest.contracts });

      const key = async (shift) => {
        const k = { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: shift ? 8 : 0 };
        await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...k });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
        await wait(120);
      };
      if (device === "folded") await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
      for (const mode of ["ink", "paper"].filter((m) => !arg("mode") || (m === "ink" ? "dark" : "light") === arg("mode"))) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
        for (const t of [...TARGETS, ...STATES].filter((x) => device !== "folded" || x.id === PC)) {
          const p = views.find((v) => v?.manifest.template_id === t.id);
          if (!p) continue;
          const at = `${slugOf(p)}-${t.name ?? t.sel.slice(1)}-${device}-${mode === "ink" ? "dark" : "light"}`;
          try {
            await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
            await app.until(`!document.querySelector('.vw-stage iframe')`, 10_000);
            await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: ${J(slugOf(p))} } }), true)`);
            await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000);
            await wait(700);
            const f = await frameOf(app);
            // Found anew each time: a View may draw its list again under us.
            const now = (js) => f.run(`(() => { const e = __f.of(${J(t.sel + t.on)})[0]; return ${js}; })()`);
            const tone = async () => {
              const o = await app.run(`(() => { const r = document.querySelector('.vw-stage iframe').getBoundingClientRect(); return { x: r.left, y: r.top }; })()`);
              const b = await now(`(() => { const r = (${t.box ?? t.paint ? `e.querySelector(${J(t.box ?? t.paint)})` : "e"}).getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })()`);
              const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x: Math.ceil(o.x + b.x), y: Math.ceil(o.y + b.y), width: Math.floor(b.width) - 1, height: Math.floor(b.height) - 1, scale: 1 } });
              return app.run(`(${TONE})(${J(g.data)})`);
            };
            if (t.press) await f.run(`(async () => { const b = __f.of("button").find((x) => x.textContent.trim() === ${J(t.press)}); if (b) b.click(); await new Promise((r) => setTimeout(r, 500)); return !!b; })()`);
            const how = await f.run(`__f.pick(${J(t.sel)}, ${J(t.on)})`);
            if (!how) {
              facts.push({ at, drawn: false });
              console.log(`none ${at}: not drawn here`);
              await f.close();
              continue;
            }
            drawn.set(`${t.id} ${t.sel}`, true);
            // A View that draws its list again (its data came, or did not and it tries once more) drops the focus with the
            // old row. That is a fault of its own, said here as `redrawn`; the tone is measured again on the new row.
            let rest, restWords, keyed, on, focus, words, redrawn = 0;
            for (;;) {
              await now(`(document.activeElement?.blur(), e.scrollIntoView({ block: 'center' }), true)`);
              await wait(350);
              rest = await tone();
              restWords = await now("__f.words(e)");
              // The keyboard's own way in: onto it, away with Tab and back with Shift+Tab.
              await app.run(`(document.querySelector('.vw-stage iframe').focus(), true)`);
              await now(`(e.focus(), true)`);
              await key(false);
              const left = await now(`document.activeElement !== e`);
              await key(true);
              keyed = left && (await now(`document.activeElement === e && e.matches(':focus-visible')`));
              if (!keyed) await now(`(e.focus({ focusVisible: true }), true)`);
              await now(`(e.scrollIntoView({ block: 'center' }), true)`);
              await wait(350);
              on = await now(`e.matches(':focus-visible') && e.matches(${J(t.sel + t.on)})`);
              focus = await tone();
              words = await now("__f.words(e)");
              await app.shot(join(out, `${at}.png`));
              if (await f.run("document.activeElement !== document.body")) break;
              if (++redrawn > 6) throw new Error("drawn again each time it was in focus");
            }
            const reds = await f.run(`__f.reds(${J(t.sel)})`);
            const over = t.over ? await now(`(e.focus({ focusVisible: true }), new Promise((r) => setTimeout(r, 350)).then(() => __f.over(e, ${J(t.over)})))`) : null;
            const mark = t.mark ? await now(`(e.focus({ focusVisible: true }), new Promise((r) => setTimeout(r, 350)).then(() => __f.reads(e, ${J(t.mark)})))`) : null;
            const step = Math.max(...focus.map((v, i) => Math.abs(v - rest[i])));
            const low = words.filter((w) => w.c < AA);
            const lowRest = restWords.filter((w) => w.c < AA);
            const got = { how, keyed, on, ...(redrawn ? { redrawn } : {}), rest: hex(rest), focus: hex(focus), step, least: words[0]?.c ?? null, red: words.filter((w) => w.red)[0]?.c ?? null, leastAtRest: restWords[0]?.c ?? null, reds: reds.length, leastRed: reds[0] ?? null, ...(t.over ? { over } : {}), ...(t.mark ? { mark } : {}), ...(low.length ? { low } : {}), ...(lowRest.length ? { lowRest } : {}) };
            const ok = on && step >= 6 && !low.length && !(reds[0]?.c < AA) && (!t.over || over >= 1.15) && (!t.mark || mark >= AA);
            facts.push({ at, drawn: true, ok, ...got });
            if (!ok) misses.push(`${at} ${J(got)}`);
            console.log(`${ok ? "ok  " : "MISS"} ${at} ${J(got)}`);
            await f.close();
          } catch (e) {
            misses.push(`${at}: ${String(e.message).slice(0, 300)}`);
            console.log(`MISS ${at}: ${String(e.message).slice(0, 300)}`);
          }
        }
      }
    } finally {
      await app.close();
    }
  }
  if (!arg("device")) for (const t of [...TARGETS, ...STATES]) if (views.some((v) => v?.manifest.template_id === t.id) && !drawn.has(`${t.id} ${t.sel}`)) misses.push(`${t.id} ${t.sel}: no device drew it`);
  writeFileSync(join(out, "facts.json"), J({ before, facts, misses }, null, 1));
  console.log(`\nfocus shots: ${facts.filter((f) => f.drawn).length} in ${out}; hidden focus: ${facts.filter((f) => f.drawn && f.step < 6).length}; misses: ${misses.length}; focus dropped by a redraw: ${facts.filter((f) => f.redrawn).length}`);
  for (const m of misses) console.log(`MISS ${m}`);
  process.exit(misses.length && !before ? 1 : 0);
}
