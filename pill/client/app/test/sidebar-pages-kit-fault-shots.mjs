// Pictures and measures of the fault's ink under the keyboard's focus, in Views the real app draws on a real hub
// (itm_01MAKGN1R9XPQ70SSTASQ31EFF; sidebar-pages/kit.css `--_fault-lit`). At the desktop (1440x900, a mouse), a tablet
// (834x1194, a finger) and a phone (390x844, a finger), in Dark and Light:
//
// - "Renewals desk", a View of the kit's own rows (a list on the page and on a panel, a table, a data grid, a long
//   table): each row that holds a fault's word or chip is focused, and the word is sampled from the app's own picture,
//   its ink and the tone round it as painted. It must read at 4.5:1. The same row is sampled once more with the token
//   put back to the plain red, for what it was.
// - Creative Matrix's missing crop (its thumbnails at the desktop, its list's rows elsewhere) and Delivery Matrix's
//   missing file, chosen (and gone back from, where choosing one opens it over the list): sampled the same way at rest
//   and in focus, 4.5:1 both, and the two must be two tones. Again with the View 561 to 899px wide, where it stacks but
//   keeps its cells: a tablet on its side beside the sidebar, and a small window.
// - Every Built-In View: each red word inside anything that takes the focus is measured there, chosen too when it can
//   be, from the computed colours, in the mode each View opens in. Under 4.5:1 in focus is a MISS; at rest it is one for
//   the two Views above, and said as REST for the others. What could not be measured once chosen is said as SKIP.
//
// `facts.json` holds every measure; one that misses is said again at the end and the run exits 1. `--pictures` takes the
// desktop's pictures alone and holds nothing: for a checkout from before a change. Not a test of the suite.
//
//   CHROME=… node test/sidebar-pages-kit-fault-shots.mjs <folder> [--pictures]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp, evalInSession, throwDescribed } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { packages } from "./stock-views-shots.mjs";

const out = resolve(process.argv[2] ?? "sidebar-pages-kit-fault-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const AA = 4.5;
const PICTURES = process.argv.includes("--pictures");
const DEVICES = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
  // Measured alone, for the View's own width beside the sidebar.
  ["landscape", 1194, 834, true, "band"],
  ["window", 1030, 834, false, "band"],
].filter(([device]) => !PICTURES || device === "desktop");
/** The Views whose reds are held at rest too. */
const HELD = ["marketing.creative_matrix", "video_production.delivery_matrix"];

const late = (t) => `<span class="late" data-red>${t}</span>`;
const fault = (t) => `<span class="u-chip" data-tone="fault" data-red>${t}</span>`;
const chip = (t) => `<span class="u-chip" data-tone="outline">${t}</span>`;
const row = (name, end, more = "") => `<div role="button" tabindex="0" class="u-row"${more}><span class="u-main">${name}</span>${end}</div>`;
const DESK = `<main class="u-page">
<section class="u-sec" data-at="page"><h2 class="u-h2">This week</h2><div class="u-list">${row("Domain renewal", chip("Friday"))}${row("Office lease", late("Overdue"), ' data-k="word"')}${row("Payroll provider", fault("Payment failed"), ' data-k="chip"')}
<button type="button" class="u-row" data-k="two"><span class="u-two"><span>Liability cover</span><span class="u-sub">Expired <span class="late" data-red>12 days ago</span></span></span>${fault("Lapsed")}</button>${row("Design tool seats", late("Overdue"), ' data-on="true" data-k="chosen"')}</div></section>
<section class="u-panel" data-at="panel"><div class="u-sec"><h2 class="u-h2">Waiting on you</h2><div class="u-list">${row("Approve the lease terms", late("Overdue"), ' data-k="panel"')}${row("Confirm the card on file", fault("Declined"), ' data-on="true" data-k="panel-chosen"')}</div></div></section>
<section class="u-sec"><h2 class="u-h2">Vendors</h2><table class="u-table"><thead><tr><th>Vendor</th><th>State</th></tr></thead><tbody><tr tabindex="0" data-k="table"><td>Hosting</td><td>${late("Overdue")}</td></tr><tr tabindex="0"><td>Phones</td><td>Paid</td></tr></tbody></table></section>
<section class="u-sec" data-at="grid"><h2 class="u-h2">Invoices</h2><div id="grid"></div></section>
<section class="u-sec"><h2 class="u-h2">Reminders</h2><div id="long"></div></section>
</main><style>.late { color: var(--u-fault); font-weight: 600; }</style><script>
function red(t, chip) { var e = document.createElement("span"); e.className = chip ? "u-chip" : "late"; if (chip) e.setAttribute("data-tone", "fault"); e.setAttribute("data-red", ""); e.textContent = t; return e; }
pill.ui.dataGrid(document.getElementById("grid"), { label: "Invoices", selected: "b", render: function (r, c) { return c.key === "s" && r.late ? red(r.s, true) : r[c.key]; }, columns: [{ key: "t", label: "Invoice" }, { key: "s", label: "State" }], rows: [{ id: "a", t: "Northwind", s: "Overdue", late: true }, { id: "b", t: "Fabrikam", s: "Failed", late: true }, { id: "c", t: "Contoso", s: "Paid" }] });
pill.ui.virtualTable(document.getElementById("long"), { label: "Reminders", onRow: function () {}, render: function (r, c) { return c.key === "s" && r.late ? red(r.s) : r[c.key]; }, columns: [{ key: "w", label: "What" }, { key: "s", label: "State" }], rows: [{ w: "Lease notice", s: "Missed", late: true }, { w: "Seat count", s: "Sent" }] });
pill.ready();</script>`;
/** Each focused row of the desk: what it is, its selector, and the picture's name when one is kept. */
const ROWS = [
  ["a word on a list's row", '[data-k="word"]', "row"],
  ["a chip on a list's row", '[data-k="chip"]', "chip"],
  ["a second line and a chip", '[data-k="two"]'],
  ["a word on the row chosen", '[data-k="chosen"]', "chosen"],
  ["a word on a panel's row", '[data-k="panel"]'],
  ["a chip on a panel's row chosen", '[data-k="panel-chosen"]'],
  ["a word on a table's row", '[data-k="table"]'],
  ["a chip on a grid's row", '.u-dgrid tr[data-key="a"]'],
  ["a chip on a grid's row chosen", '.u-dgrid tr[data-key="b"]', "grid"],
  ["a word on a long table's row", ".u-vt-row"],
];

const facts = [], misses = [], rest = [], skips = [], shots = [];
function hold(at, what, ok, got) {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
}
async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(`${name}: did not draw (${String(e.message).slice(0, 300)})`);
    console.log(`MISS ${name}: did not draw: ${String(e.message).slice(0, 300)}`);
  }
}

/** In a View's own frame: computed inks and tones, and the sweep of every red word inside what takes the focus. */
const TOOLS = `(() => {
  const cv = document.createElement('canvas'); cv.width = cv.height = 1; const cx = cv.getContext('2d', { willReadFrequently: true });
  const lay = (list) => { cx.clearRect(0, 0, 1, 1); for (const c of list) { cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); } return [...cx.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const grounds = (e) => { const l = []; for (let p = e; p; p = p.parentElement) { const own = [getComputedStyle(p).backgroundColor]; const by = p.matches('.u-table tbody tr') ? p.querySelector('td') : p.matches('.u-vt-row') ? p : null; const b = by && getComputedStyle(by, '::before'); if (b && b.content !== 'none') own.push(b.backgroundColor); l.unshift(...own); } return l; };
  const lum = (c) => { const f = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2]; };
  const ratio = (x, y) => { const a = lum(x), b = lum(y); return Math.round(((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)) * 100) / 100; };
  const T = {};
  T.tone = (e) => lay(grounds(e));
  T.ink = (e) => lay(['rgb(' + T.tone(e) + ')', getComputedStyle(e).color]);
  T.contrast = (e) => ratio(T.ink(e), T.tone(e));
  T.box = (e) => { const g = document.createRange(); g.selectNodeContents(e); const r = g.getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; };
  const seen = (e) => { const r = e.getBoundingClientRect(), c = getComputedStyle(e); return r.width > 0 && r.height > 0 && c.visibility !== 'hidden'; };
  // Everything a View draws is grey but the fault's ink, however it is mixed.
  const red = (e) => { const [r, g, b] = T.ink(e); return r - Math.max(g, b) > 40; };
  const reds = (root) => [root, ...root.querySelectorAll('*')].filter((e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()) && seen(e) && red(e));
  T.takes = 'a[href], button, [tabindex], [role="option"], summary';
  const name = (e) => { const st = [...e.attributes].filter((a) => /^(?:data-(?!id$|key$)|aria-(?:selected|pressed|current|expanded|checked)$)/.test(a.name)).map((a) => '[' + a.name + (a.value ? '=' + a.value.slice(0, 16) : '') + ']').join(''); return e.tagName.toLowerCase() + '.' + [...e.classList].join('.') + st; };
  const calm = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  /** Presses the detail's own Back: said with its mark, or a button of that name whose mark is drawn (three Views). */
  T.back = () => { const b = [...document.querySelectorAll('button')].find((x) => seen(x) && (/^\\s*(?:\\u2039|Back\\b)/.test(x.textContent) || x.matches('.u-bar-back') || (x.textContent.trim() && [...x.classList].some((c) => /-back$/.test(c))))); if (b) b.click(); return !!b; };
  T.sweep = async () => {
    const still = new CSSStyleSheet(); still.replaceSync('*, *::before, *::after { transition: none !important; animation: none !important; }');
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, still];
    const got = new Map();
    const one = async (host, how) => {
      host.blur(); await calm();
      const before = new Map(reds(host).map((e) => [e, T.contrast(e)]));
      if (!before.size && how === 'as drawn') return;
      host.focus({ focusVisible: true }); await calm();
      if (!host.isConnected || !host.matches(':focus-visible')) return;
      for (const e of reds(host)) { const k = how + ' | ' + name(host) + ' > ' + name(e); const v = { how, host: name(host), word: name(e), text: e.textContent.trim().slice(0, 30), focus: T.contrast(e), rest: before.get(e) ?? null, tone: T.tone(e), ink: T.ink(e) }; const was = got.get(k); if (was && was.rest !== null && (v.rest === null || was.rest < v.rest)) v.rest = was.rest; if (!was || v.focus < was.focus) got.set(k, v); else was.rest = v.rest; }
      host.blur();
    };
    const hosts = () => [...document.querySelectorAll(T.takes)].filter((h) => seen(h) && reds(h).length);
    for (const h of hosts()) if (h.isConnected) await one(h, 'as drawn');
    // Chosen as well: what a click chooses, one of each kind (a click may draw the list again, so each is found anew).
    const did = new Set(), skipped = [];
    for (let n = 0; n < 12; n++) {
      const h = hosts().find((x) => (x.hasAttribute('aria-selected') || x.hasAttribute('aria-pressed')) && !did.has(name(x).replace(/\\[aria-[^\\]]*\\]/g, '')));
      if (!h) break;
      did.add(name(h).replace(/\\[aria-[^\\]]*\\]/g, ''));
      const id = ['data-key', 'data-id', 'id'].map((a) => [a, h.getAttribute(a)]).find((x) => x[1]);
      h.click(); await new Promise((r) => setTimeout(r, 120));
      const find = () => (h.isConnected ? h : id && [...document.querySelectorAll('[' + id[0] + ']')].find((x) => x.getAttribute(id[0]) === id[1] && x.matches(T.takes)));
      let again = find();
      // Where the list stacks, choosing one opens it over the list: back to it, where the one chosen now stands.
      if (!(again && seen(again)) && T.back()) { await new Promise((r) => setTimeout(r, 200)); again = find(); }
      if (again && seen(again)) await one(again, 'chosen'); else skipped.push(name(h));
    }
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((s) => s !== still);
    return { got: [...got.values()], skipped };
  };
  globalThis.__t = T;
  return true;
})()`;

/** Run in the app's page: a PNG's commonest colour (the tone) and the ink on it, the commonest of its strokes' cores. */
const SAMPLE = `async (b64) => {
  const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  const img = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
  const cv = new OffscreenCanvas(img.width, img.height), cx = cv.getContext('2d'); cx.drawImage(img, 0, 0);
  const d = cx.getImageData(0, 0, img.width, img.height).data;
  const lum = (c) => { const f = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2]; };
  const ratio = (x, y) => { const a = lum(x), b = lum(y); return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05); };
  const n = new Map(); for (let i = 0; i < d.length; i += 4) { const k = d[i] + ',' + d[i + 1] + ',' + d[i + 2]; n.set(k, (n.get(k) ?? 0) + 1); }
  const by = [...n].sort((a, b) => b[1] - a[1]).map(([k, c]) => ({ c: k.split(',').map(Number), n: c }));
  const tone = by[0].c; const most = Math.max(...by.map((x) => ratio(x.c, tone)));
  const ink = by.find((x) => ratio(x.c, tone) >= 0.97 * most);
  const hex = (c) => '#' + c.map((v) => v.toString(16).padStart(2, '0')).join('');
  return { tone: hex(tone), ink: hex(ink.c), pixels: ink.n, contrast: Math.round(ratio(ink.c, tone) * 100) / 100 };
}`;

/** `run(expression)` in the open View's own frame (a process of its own), and `close`. */
async function frameOf(app, ready, finger) {
  for (let tries = 0; tries < 150; tries++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
      const run = (expression) => evalInSession(app.cdp, sessionId, expression).catch(throwDescribed);
      if (await run(`!!document.querySelector(${J(ready)}) && !!document.documentElement.dataset.pointer`).catch(() => false)) {
        await run(TOOLS);
        if (finger) await run(`(() => { const s = new CSSStyleSheet(); s.replaceSync('* { scrollbar-width: none !important; }'); document.adoptedStyleSheets = [...document.adoptedStyleSheets, s]; return true; })()`);
        return { run, close: () => app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {}) };
      }
      await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
    }
    await wait(100);
  }
  throw new Error(`no View frame showing ${ready}`);
}

const STOCK = packages();
const slugOf = (p) => p.manifest.template_id.replace(/[._]/g, "-");

for (const [device, width, height, finger, band] of DEVICES) {
  const app = await openApp({ width, height, hover: !finger, realistic: true });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    if (finger) {
      await app.send("Emulation.setScrollbarsHidden", { hidden: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    }
    const project = rows(app.hub, "project").find((x) => x.name === "Cobalt")?.id ?? rows(app.hub, "project")[0]?.id;
    cmd(app.hub, "sidebar_page.upsert", { project, slug: "renewals-desk", title: "Renewals desk", icon: "check-square", html: DESK });
    for (const p of STOCK) cmd(app.hub, "sidebar_page.upsert", { ...(p.manifest.scope === "home" ? { home: true } : { project }), slug: slugOf(p), title: p.manifest.title, icon: p.manifest.icon, layout: p.manifest.layout, html: p.html, contracts: p.manifest.contracts });

    for (const mode of ["ink", "paper"]) {
      const tag = (s) => `${s}-${device}-${mode === "ink" ? "dark" : "light"}`;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      const open = async (slug, at, ready) => {
        await app.run(`(__pill.go({ project: ${J(at)}, screen: { kind: "none" } }), true)`);
        await app.until(`!document.querySelector('.vw-stage iframe')`, 10_000);
        await app.run(`(__pill.go({ project: ${J(at)}, screen: { kind: "view", slug: ${J(slug)} } }), true)`);
        await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000);
        await wait(700);
        const f = await frameOf(app, ready, finger);
        // The keyboard is in the View.
        await app.run(`(document.querySelector('.vw-stage iframe').focus(), true)`);
        return f;
      };
      /** A word's own box, cut from the app's picture as it is painted, and what is read there. */
      const sample = async (f, sel) => {
        const o = await app.run(`(() => { const r = document.querySelector('.vw-stage iframe').getBoundingClientRect(); return { x: r.left, y: r.top }; })()`);
        const b = await f.run(`__t.box(document.querySelector(${J(sel)}))`);
        const clip = { x: Math.floor(o.x + b.x) - 2, y: Math.floor(o.y + b.y), width: Math.ceil(b.width) + 4, height: Math.ceil(b.height), scale: 1 };
        const g = await app.send("Page.captureScreenshot", { format: "png", clip });
        return app.run(`(${SAMPLE})(${J(g.data)})`);
      };
      const focus = async (f, sel) => {
        const ok = await f.run(`(() => { document.activeElement?.blur(); const e = document.querySelector(${J(sel)}); if (!e) return false; e.scrollIntoView({ block: 'center' }); e.focus({ focusVisible: true }); return e.matches(':focus-visible'); })()`);
        await wait(350);
        return ok;
      };
      const shoot = async (name) => {
        await app.shot(join(out, `${name}.png`));
        shots.push(`${name}.png`);
      };

      if (!band) await attempt(tag("desk"), async () => {
        const at = tag("desk");
        const f = await open("renewals-desk", project, ".u-vt-row [data-red]");
        for (const [what, sel, picture] of ROWS) {
          const seen = await focus(f, sel);
          const n = await f.run(`document.querySelectorAll(${J(`${sel} [data-red]`)}).length`);
          hold(at, `${what}: it is there, and in focus`, seen && n > 0, { seen, n });
          for (let i = 0; i < n; i++) {
            const word = `[data-now="${i}"]`;
            await f.run(`(document.querySelectorAll('[data-now]').forEach((e) => e.removeAttribute('data-now')), document.querySelectorAll(${J(`${sel} [data-red]`)})[${i}].setAttribute('data-now', ${J(String(i))}), true)`);
            const painted = await sample(f, word);
            const said = await f.run(`__t.contrast(document.querySelector(${J(word)}))`);
            await f.run(`(document.documentElement.style.setProperty('--_fault-lit', 'var(--u-fault)'), true)`);
            await wait(120);
            const was = await sample(f, word);
            await f.run(`(document.documentElement.style.removeProperty('--_fault-lit'), true)`);
            await wait(120);
            hold(at, `${what}: painted, it reads at ${AA}`, painted.contrast >= AA && said >= AA, { painted, computed: said, was: { ink: was.ink, contrast: was.contrast } });
          }
          if (picture) await shoot(tag(`kit-${picture}`));
        }
        await f.close();
      });

      const at = (p) => (p.manifest.scope === "home" ? null : project);
      /**
       * A View's own missing word: its row or tile chosen (back to the list where that opens it), then sampled at rest and
       * in focus. `first`: run in the frame before, to bring one on screen.
       */
      const own = async (id, host, word, name, first = "") =>
        attempt(tag(name), async () => {
          const here = tag(name);
          const p = STOCK.find((x) => x.manifest.template_id === id);
          const f = await open(slugOf(p), at(p), "main");
          if (first) await f.run(first);
          const key = await f.run(`(() => { const w = [...document.querySelectorAll(${J(`${host} ${word}`)})].find((e) => e.getClientRects().length); if (!w) return null; const h = w.closest(${J(host)}); const a = ['data-key', 'data-id'].find((x) => h.hasAttribute(x)); const k = [a, h.getAttribute(a)]; h.click(); return k; })()`);
          if (!key) throw new Error(`${id}: no missing one on screen`);
          await wait(500);
          // Its own row or tile, found anew: choosing one may draw the list again.
          const mark = `(() => { const h = [...document.querySelectorAll(${J(host)})].find((e) => e.getAttribute(${J(key[0])}) === ${J(key[1])} && e.getClientRects().length); if (!h) return null; h.setAttribute('data-now', 'h'); h.querySelector(${J(word)}).setAttribute('data-now', 'w'); return (h.getAttribute('aria-selected') ?? h.getAttribute('aria-pressed') ?? h.getAttribute('aria-current')) === 'true'; })()`;
          let chosen = await f.run(mark);
          const back = chosen === null && (await f.run("__t.back()"));
          if (back) {
            await wait(500);
            chosen = await f.run(mark);
          }
          const wide = await f.run(`(() => { const e = document.querySelector('.u-page'), c = getComputedStyle(e); return Math.round(e.clientWidth - parseFloat(c.paddingLeft) - parseFloat(c.paddingRight)); })()`);
          hold(here, `${id}: a missing one is there, and chosen`, chosen === true, { key, chosen, back, wide });
          if (band && id === "video_production.delivery_matrix") hold(here, `${id}: the View is 561 to 899px wide, and stacks`, wide >= 561 && wide <= 899 && back, { wide, back });
          await f.run(`(document.querySelector('[data-now="h"]').scrollIntoView({ block: 'center' }), document.activeElement?.blur(), true)`);
          await wait(350);
          const still = await sample(f, '[data-now="w"]');
          hold(here, `${id}: chosen, at rest, its word is painted at ${AA}`, still.contrast >= AA, still);
          if (device === "desktop") await shoot(tag(`${name}-chosen`));
          const seen = await focus(f, '[data-now="h"]');
          const lit = await sample(f, '[data-now="w"]');
          hold(here, `${id}: chosen and in focus, its word is painted at ${AA}`, seen && lit.contrast >= AA, lit);
          const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
          hold(here, `${id}: chosen, its focus shows: another tone than at rest`, rgb(still.tone).some((v, i) => Math.abs(v - rgb(lit.tone)[i]) >= 4), [still.tone, lit.tone]);
          if (!band) await shoot(tag(name));
          // Creative Matrix's thumbnails: "Not required" is grey, and on the focus's tone it must read as well.
          if (first && !PICTURES) {
            // In the first language with one that holds no file: a kept file's thumbnail shows its picture's words instead.
            const off = await f.run(`(() => { const all = () => [...document.querySelectorAll('button[aria-pressed]')]; for (const w of all().map((b) => b.textContent.trim()).filter((x) => /^[A-Z]{2}$/.test(x))) { all().find((b) => b.textContent.trim() === w).click(); const e = [...document.querySelectorAll('.cm-thumb .cm-frame[data-state="off"]')].find((x) => x.getClientRects().length); if (!e) continue; e.setAttribute('data-now', 'ow'); e.closest('.cm-thumb').setAttribute('data-now', 'oh'); return w; } return null; })()`);
            const on = off && (await focus(f, '[data-now="oh"]'));
            const word = on ? await sample(f, '[data-now="ow"]') : null;
            hold(here, `${id}: one not required, in focus, is painted at ${AA}`, !!word && word.contrast >= AA, { language: off, inFocus: on, ...word });
          }
          await f.close();
        });
      await own("video_production.delivery_matrix", ':is(.dm-cell[data-st="missing"], #dm-rows .u-wrow)', ':is(b, .u-wrow-m [data-tone="fault"])', "delivery-matrix");
      // Its thumbnails show one language at a time: the first with a missing crop.
      const THUMBS = `(() => { const press = (w) => { const b = [...document.querySelectorAll('button[aria-pressed]')].find((x) => x.textContent.trim() === w); if (b) b.click(); return !!b; }; const said = [...document.querySelectorAll('button[aria-pressed]')].map((b) => b.textContent.trim()); if (!press('Thumbnails')) throw new Error('no Thumbnails among ' + said.join(', ')); for (const w of said.filter((x) => /^[A-Z]{2}$/.test(x))) { press(w); if (document.querySelector('.cm-thumb .cm-frame[data-state="missing"]')) return w; } throw new Error('no language with a missing crop'); })()`;
      if (device === "desktop") await own("marketing.creative_matrix", ".cm-thumb", '.cm-frame[data-state="missing"]', "creative-matrix", THUMBS);
      else await own("marketing.creative_matrix", ".cm-row", '.cm-slot[data-state="missing"]', "creative-matrix");
      if (band || PICTURES) continue;

      for (const p of STOCK)
        await attempt(tag(slugOf(p)), async () => {
          const f = await open(slugOf(p), at(p), "main");
          const { got, skipped } = await f.run("__t.sweep()");
          const held = HELD.includes(p.manifest.template_id);
          const low = got.filter((g) => g.focus < AA || (held && g.rest !== null && g.rest < AA));
          hold(tag(slugOf(p)), `every red word on what is in focus reads at ${AA}${held ? ", and at rest" : ""}`, !low.length, low.length ? low : { words: got.length, least: got.length ? Math.min(...got.map((g) => g.focus)) : null });
          for (const g of got.filter((x) => !held && x.focus >= AA && x.rest !== null && x.rest < AA)) rest.push(`${tag(slugOf(p))}: ${J(g)}`);
          for (const h of skipped) skips.push(`${tag(slugOf(p))}: ${h}`);
          facts.push({ at: tag(slugOf(p)), sweep: got, skipped });
          await f.close();
        });
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "facts.json"), J({ facts, misses, rest, skips, shots }, null, 1));
for (const r of rest) console.log(`REST ${r}`);
for (const x of skips) console.log(`SKIP ${x}: chosen, it was not on screen to measure`);
console.log(`\nkit-fault shots: ${shots.length} in ${out}; measures: ${facts.length}; misses: ${misses.length}; under ${AA} at rest only: ${rest.length}; skipped: ${skips.length}`);
for (const m of misses) console.log(`MISS ${m}`);
process.exit(misses.length && !PICTURES ? 1 : 0);
