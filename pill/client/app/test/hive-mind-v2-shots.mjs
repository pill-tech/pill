// Pictures of Hive Mind v2 legibility for the UI quality gate's Layer 3 pack (engineering/ui-quality-gate): the
// project's More menu (six items, no checkbox: Decisions and Group discussions by outcome left it, 18 Dec 2026, Views 19 Dec), the
// flat Discussions list (New discussion alone in its head, and no overlap cue on a row: it left, 19 Dec 2026), the project's page with no Decisions strip, and a Discussion's
// provenance chips (the Inbox's and an ask's "Similar ask" cues left, 23 Dec 2026). Six cells each: desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a
// finger), in Ink (dark) and Paper (light). The strip's residuals (`itm_01MAF2R86PJ4FM09H0FE1HN61M`) add long names in
// either script with an unlinked chip, a half-seen chip reached by Tab clear of the fades, and a run's "Asked by" arrow,
// each left to right and right to left, with close-ups (`<shot>-closeup*.png`) of the strip or the line; a keyed chip is
// marked by a line under its words, as the app draws no focus ring (no-focus-outline.css). The sidebar's rows and Home's
// (`itm_01MAFN4FXAZJ7Z9B0W877RETEM`) take long names in either script and a draft with a picture, each way too (with a mouse, the draft hovered as well), as
// do a row swiped open under a finger and a View's row. The demo seed holds every state (demo/seed.mjs, `hiveLegibility`). Not a
// test (`hive-mind-v2-legibility.test.mjs` is): it says what it could not reach and goes on, records what each shot
// found (`notes.json`: elements present, horizontal overflow, edge clearance, tap boxes under a finger), and exits 1
// only when nothing at all was taken.
//
//   CHROME=… [SHOTS_ONLY=sidebar-names,home-names] node test/hive-mind-v2-shots.mjs <folder> [--dist <built app>]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openAppWithRoom as openApp, PHONE_MAX } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { viewHtml } from "./views-seed.mjs";

const args = process.argv.slice(2);
const di = args.indexOf("--dist");
const dist = di >= 0 ? resolve(args.splice(di, 2)[1]) : "";
// `--webp`: a small lossy copy of each shot as well (desktop at half size, tablet at 0.7, the phone at its own), for a
// sandbox whose files only come back as printed words.
const wi = args.indexOf("--webp");
const WEBP = wi >= 0 && !!args.splice(wi, 1).length;
const root = resolve(args[0] ?? "hive-mind-v2-shots");
const out = join(root, "png");
const outWebp = join(root, "webp");
mkdirSync(out, { recursive: true });
if (WEBP) mkdirSync(outWebp, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
const notes = [];

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

/** The view's pointer and size, then the address in the theme asked for, ready once `ready` holds. */
async function at(app, { width, height, finger, mode, hash, ready, before }) {
  if ((app.touch ?? false) !== !!finger) {
    await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    app.touch = !!finger;
  }
  const media = (hover, pointer) => [
    { name: "hover", value: hover },
    { name: "pointer", value: pointer },
    { name: "any-hover", value: hover },
    { name: "any-pointer", value: pointer },
  ];
  await app.send("Emulation.setEmulatedMedia", { features: finger ? media("none", "coarse") : media("hover", "fine") });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= PHONE_MAX });
  if (before) await app.run(before);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined'`, 30_000);
  if (ready) await app.until(ready, 15_000);
  await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => r(true))))`);
}

/** What a shot found: the surface's elements, sideways overflow, edge clearance and (under a finger) tap boxes. */
const MEASURE = (sel, finger) => `(() => {
  const els = [...document.querySelectorAll(${J(sel)})];
  const vw = document.documentElement.clientWidth;
  // What is on screen: a sideways strip's chips scrolled out of its view are its scroll's, not the window's edge.
  // A box a sideways strip has scrolled partly out of its view is mid-scroll (as layout-lint's edge-clearance rule has
  // it): measured are the boxes wholly on screen in their strip, and every box outside one.
  const seen = (e) => {
    const r = e.getBoundingClientRect();
    const strip = e.closest('[data-scroll-x]')?.getBoundingClientRect();
    return strip && (r.left < strip.left - 0.5 || r.right > strip.right + 0.5) ? { width: 0, height: 0 } : r;
  };
  // Edge clearance is measured on what a box paints, as layout-lint's painted-bounds rule has it (#37003): an icon-only
  // button that paints nothing of its own (no fill, border or shadow, no words), its 44px hit box held by a transparent
  // border (the sidebar's New discussion +, #32216), is measured by its icon's ink; its tap box stays the whole button.
  const alpha = (c) => {
    if (!c || c === 'transparent') return 0;
    const m = /\\/\\s*([\\d.]+%?)\\s*\\)$/.exec(c) || /^rgba\\([^)]*,\\s*([\\d.]+%?)\\s*\\)$/.exec(c);
    if (!m) return 1;
    return m[1].endsWith('%') ? parseFloat(m[1]) / 100 : parseFloat(m[1]);
  };
  const unpainted = (e) => {
    const s = getComputedStyle(e);
    if (alpha(s.backgroundColor) > 0.05 || (s.boxShadow && s.boxShadow !== 'none')) return false;
    if (['Top', 'Right', 'Bottom', 'Left'].some((d) => parseFloat(s['border' + d + 'Width']) >= 1 && s['border' + d + 'Style'] !== 'none' && alpha(s['border' + d + 'Color']) > 0.1)) return false;
    return !e.textContent.trim() && !!e.querySelector('svg');
  };
  const inked = (e) => {
    const r = seen(e);
    if (!r.width || !e.matches('button, a, [role=button]') || !unpainted(e)) return r;
    const ink = [...e.querySelectorAll('svg')].map((x) => x.getBoundingClientRect()).filter((x) => x.width && x.height);
    if (!ink.length) return r;
    const left = Math.min(...ink.map((x) => x.left));
    const right = Math.max(...ink.map((x) => x.right));
    return { left, right, width: right - left, height: r.height };
  };
  const boxes = els.map(inked).filter((r) => r.width > 0 && r.height && r.right > 0 && r.left < vw);
  const edge = boxes.length ? Math.min(...boxes.map((r) => Math.min(r.left, vw - r.right))) : null;
  const taps = ${finger} ? [...document.querySelectorAll(${J(`${sel} a, ${sel} button, a${sel}, button${sel}`)})].map((e) => e.getBoundingClientRect()).filter((r) => r.width && r.height && r.height < 44).length : 0;
  const wide = [...document.querySelectorAll('.main, .main *')].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX === 'visible' && !e.closest('[data-scroll-x]')).length;
  // What left with the Decisions screen, the grouping and the sidebar's overlap cue: none of it is drawn anywhere.
  const gone = document.querySelectorAll('.hv-strip, .main.dcs, .col .add.grp, .col .sb-ogs, [role=menu] [role=menuitemcheckbox], .col li > .row > .ovl').length;
  const menu = [...document.querySelectorAll('[role=menu] .mi')].map((m) => m.textContent.trim());
  const tools = document.querySelectorAll('.col .cl-h.hh[data-half=discussions] > .hh-e .add').length;
  return { found: els.length, edge: edge === null ? null : Math.round(edge), smallTaps: taps, docOverflowX: document.scrollingElement.scrollWidth > vw + 1, wide, gone, menu, tools };
})()`;

const LONG_LATIN = "Rework the release signing pipeline so every artifact ships with a checksum";
const LONG_ARABIC = "إعادة بناء خط توقيع الإصدارات بحيث يشحن كل ملف مع مجموع اختباري وسجل تدقيق كامل";
const MIXED_HEBREW = "בדיקת עומס CI 2";
// Past two lines of the sidebar's rows on every view, the phone's full-width column included.
const ROW_LATIN = `${LONG_LATIN} before it reaches any machine, then review the old logs, retire the expired keys and tell the whole team how it went`;
const ROW_ARABIC = `${LONG_ARABIC} قبل أن يصل إلى أي جهاز، ثم مراجعة السجلات القديمة وحذف المفاتيح المنتهية وإبلاغ الفريق بالنتيجة النهائية`;
// As long as a View's name may be (60 characters).
const VIEW_LATIN = "Release signing pipeline checksums for every shipped build";
const VIEW_ARABIC = "خط توقيع الإصدارات ومجموع الاختبار لكل ملف يصل إلى الأجهزة";
const DRAFT_ARABIC = "مراجعة لقطة الشاشة قبل الإصدار ثم مقارنة الألوان في الوضعين الداكن والفاتح";
const STRIP = `document.querySelector('.th .hv-chips')`;
const frames = (app, n = 2) => app.run(`new Promise((r) => { let k = ${n}; const f = () => (--k ? requestAnimationFrame(f) : r(true)); requestAnimationFrame(f); })`);
/** Waits for the strip to stop scrolling (a smooth scroll lands over a few hundred ms). */
async function still(app) {
  let last = null;
  for (let i = 0; i < 40; i++) {
    await frames(app, 3);
    const at = await app.run(`${STRIP}?.scrollLeft ?? 0`);
    if (at === last) return;
    last = at;
  }
}
/** A close-up of what `sel` draws, padded, at the page's own scale (2x). */
async function closeup(app, sel, file, pad = 12) {
  const r = await app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const b = e.getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width, h: b.height, vw: innerWidth, vh: innerHeight }; })()`);
  if (!r || !r.w || !r.h) return false;
  const x = Math.max(0, r.x - pad);
  const y = Math.max(0, r.y - pad);
  const clip = { x, y, width: Math.min(r.vw - x, r.w + pad * 2), height: Math.min(r.vh - y, r.h + pad * 2), scale: 1 };
  const g = await app.send("Page.captureScreenshot", { format: "png", clip });
  writeFileSync(file, Buffer.from(g.data, "base64"));
  return true;
}
/** One close-up of every box `sels` name, top to bottom, padded, at the page's own scale. */
async function closeupOf(app, sels, file, pad = 8) {
  const r = await app.run(`(() => { const b = ${J(sels)}.map((s) => document.querySelector(s)?.getBoundingClientRect()).filter((x) => x?.width && x.height); if (!b.length) return null; const x = Math.min(...b.map((q) => q.left)); const y = Math.min(...b.map((q) => q.top)); return { x, y, r: Math.max(...b.map((q) => q.right)), b: Math.max(...b.map((q) => q.bottom)), vw: innerWidth, vh: innerHeight }; })()`);
  if (!r) return false;
  const x = Math.max(0, r.x - pad);
  const y = Math.max(0, r.y - pad);
  const g = await app.send("Page.captureScreenshot", { format: "png", clip: { x, y, width: Math.min(r.vw, r.r + pad) - x, height: Math.min(r.vh, r.b + pad) - y, scale: 1 } });
  writeFileSync(file, Buffer.from(g.data, "base64"));
  return true;
}
/** The chips as drawn: each name's direction, whether it is cut, and whether its first letter shows. */
const NAMES = `[...document.querySelectorAll('.th .hv-chips .hv-src')].map((a) => {
  const n = a.querySelector('.hv-src-n'); const t = n.firstChild; const nb = n.getBoundingClientRect();
  const r = document.createRange(); r.setStart(t, 0); r.setEnd(t, 1); const f = r.getBoundingClientRect();
  return { words: n.textContent, dir: getComputedStyle(n).direction, cut: n.scrollWidth > n.clientWidth + 1, first: f.left >= nb.left - 1 && f.right <= nb.right + 1, off: a.classList.contains('hv-src-off'), w: Math.round(a.closest('.hv-chip').getBoundingClientRect().width) };
})`;
/** The focused chip's cue: one 2px line under all its words (the app draws no focus ring). */
const CUED = `(() => { const t = document.activeElement?.querySelector?.('.hv-src-t'); if (!t) return false; const s = getComputedStyle(t); return s.borderBottomStyle === 'solid' && s.borderBottomWidth === '2px'; })()`;
/** Where the focused chip stands against the fades drawn now: clear of each, or (too wide for both) clear at its start. */
const CLEAR = `(() => {
  const s = ${STRIP}; const a = document.activeElement; const sr = s.getBoundingClientRect(); const r = a.getBoundingClientRect();
  const rtl = s.matches(':is([dir=rtl],[dir=rtl] *)'); const fadeL = rtl ? s.hasAttribute('data-more-end') : s.hasAttribute('data-more-start'); const fadeR = rtl ? s.hasAttribute('data-more-start') : s.hasAttribute('data-more-end');
  const left = r.left - sr.left; const right = sr.right - r.right; const fits = r.width <= sr.width - 80;
  const okL = !fadeL || left >= 39; const okR = !fadeR || right >= 39;
  return { chip: [...s.querySelectorAll('.hv-chip a.hv-src')].indexOf(a), left: Math.round(left), right: Math.round(right), fadeL, fadeR, at: s.scrollLeft, clear: fits ? okL && okR : rtl ? okR : okL };
})()`;

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, dist });
  try {
    const projects = rows(app.hub, "project");
    const cobalt = projects.find((p) => p.name === "Cobalt")?.id;
    const harbor = projects.find((p) => p.name === "Harbor launch")?.id;
    const threads = rows(app.hub, "thread");
    const tid = (project, title) => threads.find((t) => t.project === project && t.title === title)?.id;
    const p = (id) => `#/p/${encodeURIComponent(id)}`;
    const back = `(() => { const b = document.querySelector('.main .pgh button[aria-label="Back"], .main .u-bar-back'); b?.click(); return true; })()`;
    // On a phone a project's address is its list: the sidebar's column, its head and its More menu, once back to it.
    const toList = width <= PHONE_MAX ? `${back};` : "";
    const head = `!!document.querySelector('.col .pj .ib')`;
    const queue = `${p(cobalt)}/t/${encodeURIComponent(tid(cobalt, "Queue permissions") ?? "")}`;
    // The strip's sources by their seed titles, renamed for the long-name cells and named back after each.
    let renamed = null;
    const rename = async () => {
      const ids = await app.run(`[...${STRIP}.querySelectorAll('.hv-chip a.hv-src')].map((a) => decodeURIComponent((a.getAttribute('href') || '').split('/t/')[1] || ''))`);
      const names = [MIXED_HEBREW, LONG_ARABIC, LONG_LATIN];
      renamed = ids.map((id) => ({ id, title: rows(app.hub, "thread").find((t) => t.id === id)?.title ?? "" }));
      ids.forEach((id, i) => cmd(app.hub, "thread.rename", { thread: id, title: names[i] }));
      await app.until(`${J(names)}.every((n) => ${STRIP}.textContent.includes(n))`, 15_000);
      // The unlinked chip (HM-6's source no Discussion goes by; the strip is given no context lines today): the Hebrew
      // chip's body set in the unlinked chip's shell, at the strip's end, in the live strip and styles.
      await app.run(`(() => {
        const li = ${STRIP}.querySelector('.hv-chip').cloneNode(true);
        const a = li.querySelector('a.hv-src'); const off = document.createElement('span');
        off.className = 'hv-src hv-src-off'; off.setAttribute('title', a.getAttribute('title')); off.append(...a.childNodes);
        a.replaceWith(off); li.dataset.probe = ''; ${STRIP}.append(li); return true;
      })()`);
      await app.run(`document.fonts.ready.then(() => true)`);
    };
    const nameBack = async () => {
      await app.run(`(() => { ${STRIP}?.querySelector('[data-probe]')?.remove(); return true; })()`).catch(() => {});
      for (const r of renamed ?? []) if (r.title) cmd(app.hub, "thread.rename", { thread: r.id, title: r.title });
      renamed = null;
    };
    const pressTab = async () => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9 });
    };
    // Tab to the first chip half seen under the far fade at rest, from the one before it.
    const tabTo = async () => {
      await app.run(`(() => { document.activeElement?.blur?.(); ${STRIP}.scrollLeft = 0; return true; })()`);
      await frames(app);
      const k = await app.run(`(() => { const s = ${STRIP}; const sr = s.getBoundingClientRect(); const rtl = s.matches(':is([dir=rtl],[dir=rtl] *)'); return [...s.querySelectorAll('.hv-chip a.hv-src')].findIndex((a, i) => { const r = a.getBoundingClientRect(); return i > 0 && (rtl ? r.left < sr.left + 40 && r.right > sr.left : r.right > sr.right - 40 && r.left < sr.right); }); })()`);
      if (k < 1) throw new Error(`no chip half seen under the far fade at rest (${k})`);
      await app.run(`(() => { ${STRIP}.querySelectorAll('.hv-chip a.hv-src')[${k - 1}].focus(); return true; })()`);
      await still(app);
      await pressTab();
      await app.until(`document.activeElement === ${STRIP}.querySelectorAll('.hv-chip a.hv-src')[${k}]`, 5_000);
      await still(app);
    };
    // A Home thread whose turn started a sub-agent (the demo's action language turn), made once for the run cells.
    let asked = null;
    const askedRun = async () => {
      if (asked) return;
      const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Asked by arrow", harness: "claude-code" }).answer`);
      if (!made.ok) throw new Error(J(made));
      const id = made.output.row.id;
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
      await app.until(`document.querySelector('#th-title')?.textContent.includes('Asked by arrow')`, 20_000);
      const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: "Show me the action language" }).answer`);
      if (!sent.ok) throw new Error(J(sent));
      await app.until(`(__pill.the().thread(${J(id)})?.pieces ?? []).some((p) => p.entry?.text === 'All set.')`, 60_000);
      asked = id;
    };
    // The sidebar's and Home's rows, named in either script (and back after): the ids drawn first, and their names' boxes.
    const LIST = `.col section[aria-label=Discussions]`;
    const HOME_LIST = `.htl`;
    let shown = [];
    const nameRows = async (list, name) => {
      const ids = await app.run(`[...document.querySelectorAll(${J(`${list} li[data-row-id]`)})].slice(0, 3).map((li) => li.dataset.rowId)`);
      if (ids.length < 3) throw new Error(`${ids.length} rows in ${list}`);
      const titles = [ROW_ARABIC, ROW_LATIN, MIXED_HEBREW];
      const kept = rows(app.hub, "thread");
      renamed = ids.map((id) => ({ id, title: kept.find((t) => t.id === id)?.title ?? "" }));
      ids.forEach((id, i) => cmd(app.hub, "thread.rename", { thread: id, title: titles[i] }));
      shown = ids.map((id) => `${list} li[data-row-id="${id}"]`);
      await app.until(shown.map((s, i) => `document.querySelector(${J(`${s} ${name}`)})?.textContent === ${J(titles[i])}`).join(" && "), 15_000);
    };
    /** A row swiped open toward its start by a finger, and any open one shut again. */
    const swipeOpen = async (sel, dir) => {
      await app.run(`(() => { document.querySelector(${J(sel)}).scrollIntoView({ block: 'center' }); return true; })()`);
      await frames(app, 4);
      const b = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { l: r.left, r: r.right, y: r.top + r.height / 2 }; })()`);
      const [x, way] = dir === "rtl" ? [b.l + 24, 1] : [b.r - 24, -1];
      const touch = (type, px) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: px, y: b.y, id: 1 }] });
      await touch("touchStart", x);
      for (let i = 1; i <= 12; i++) {
        await touch("touchMove", x + (way * 110 * i) / 12);
        await wait(16);
      }
      await touch("touchEnd");
      await app.until(`document.querySelector(${J(sel)})?.dataset.sw === 'open'`, 3_000);
      await wait(400);
    };
    const swipeShut = async () => {
      await app.run(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }))`);
      await app.until(`!document.querySelector('li[data-sw]')`, 3_000);
    };
    const views = [];
    let viewsMade = 0;
    /** Three Home threads of its own, pinned first: the seed's list may hold fewer. */
    let homeMade = false;
    const homeThreads = () => {
      if (homeMade) return;
      for (const title of ["Home name one", "Home name two", "Home name three"]) {
        cmd(app.hub, "thread.create", { title, harness: "claude-code" });
        cmd(app.hub, "thread.pin", { thread: rows(app.hub, "thread").find((t) => t.title === title && !t.project).id, on: true });
      }
      homeMade = true;
    };
    /** A new discussion's draft, Arabic words after a picture, left unsent. */
    const leaveDraft = async () => {
      await app.run(`__pill.go({ project: ${J(cobalt)}, screen: { kind: "new" } })`);
      await app.until(`document.querySelector('#nt-t') && document.querySelector('#msg')`, 20_000);
      await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(`[[pill:att:att_01ARZ3NDEKTSV4RRFFQ69G5FAY:Screenshot.png]]\n${DRAFT_ARABIC}`)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); t.blur(); return true; })()`);
      await frames(app);
      await app.run(`__pill.go({ project: ${J(cobalt)}, screen: ${width <= PHONE_MAX ? `{ kind: "none" }` : `{ kind: "thread", id: ${J(tid(cobalt, "Queue permissions"))} }`} })`);
      await app.until(`!!document.querySelector('.col li.ndr > .row > .nda')`, 20_000);
    };
    const SURFACES = [
      {
        name: "project-menu",
        hash: p(cobalt),
        ready: width <= PHONE_MAX ? `!!document.querySelector('.main')` : head,
        then: `(async () => { ${toList} for (let i = 0; i < 40 && !(${head}); i++) await new Promise((r) => setTimeout(r, 100)); const b = document.querySelector('.col .pj .ib'); b?.click(); return !!b; })()`,
        settle: `document.querySelectorAll('[role=menu] .mi').length > 0`,
        measure: "[role=menu] .mi",
      },
      {
        name: "sidebar-flat",
        hash: p(harbor),
        ready: width <= PHONE_MAX ? `!!document.querySelector('.main')` : `!!document.querySelector('.col .cl-h.hh[data-half=discussions]')`,
        then: `(async () => { ${toList} for (let i = 0; i < 40 && !document.querySelector('.col .cl-h.hh[data-half=discussions]'); i++) await new Promise((r) => setTimeout(r, 100)); return true; })()`,
        settle: `!!document.querySelector('.col .cl-h.hh[data-half=discussions] .add')`,
        // The head's one tool; the rows are drawn full-bleed on a phone and their resting actions are layout-lint's own.
        measure: ".col .cl-h.hh[data-half=discussions] .add",
      },
      // Long names in either script and a draft's, left to right and right to left: each cut at its own end on its second
      // line, at the column's start, the draft's picture before its words.
      ...["ltr", "rtl"].map((dir) => ({
        name: `sidebar-names${dir === "rtl" ? "-rtl" : ""}`,
        rtl: dir === "rtl",
        rowNames: `:scope > .row > .one`,
        hash: width <= PHONE_MAX ? p(cobalt) : queue,
        ready: `typeof __pill !== 'undefined' && !!document.querySelector('.main, .col')`,
        act: async () => {
          await leaveDraft();
          await app.until(`document.querySelectorAll(${J(`${LIST} li.trw[data-row-id]`)}).length >= 3`, 20_000);
          await nameRows(LIST, "> .row > .one");
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          // The draft and the names in sight: on a phone, and clear of its dock. Once the column has let go of the place
          // it kept for the project (a second: `RESTORE_FOR_MS`, sidebarScroll.ts), or it would put them back out of it.
          await wait(1_300);
          await app.run(`(() => { document.querySelector(${J(shown[1])}).scrollIntoView({ block: 'center' }); return true; })()`);
          await frames(app);
        },
        undo: async () => {
          await nameBack();
          await app.run(`(() => { document.querySelector('.col li.ndr button[aria-label="Discard draft"]')?.click(); return true; })()`);
        },
        closeups: async (tag) => {
          const file = join(out, `${tag}-closeup.png`);
          const files = (await closeupOf(app, [".col li.ndr", ...shown], file)) ? [file] : [];
          if (finger) return files;
          // The draft under the pointer: Discard where Draft was, nothing of the word left beside it.
          await app.run(`(() => { document.querySelector('.col li.ndr').scrollIntoView({ block: 'center' }); return true; })()`);
          await frames(app);
          const c = await app.run(`(() => { const r = document.querySelector('.col li.ndr > .row > .one').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 10 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...c });
          await wait(400);
          const on = await app.run(`(() => { const li = document.querySelector('.col li.ndr'); return { discard: getComputedStyle(li.querySelector(':scope > .ndx')).display, draft: getComputedStyle(li.querySelector('.dft')).opacity }; })()`);
          notes.push({ shot: tag, draftHovered: on });
          if (on.discard === "none" || on.draft !== "0") missed.push(`${tag}: the hovered draft reads ${J(on)}`);
          const hovered = join(out, `${tag}-closeup-draft-hover.png`);
          if (await closeupOf(app, [".col li.ndr"], hovered)) files.push(hovered);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: width / 2, y: height - 4 });
          return files;
        },
        // The rows, not their names: a name against the page has room for its "…" in its row's own start padding.
        measure: `.col :is(li.trw, li.ndr) > .row`,
      })),
      // A row swiped open under a finger, its name far longer than the room left: cut before More and Settle.
      ...["ltr", "rtl"].map((dir) => ({
        name: `sidebar-swiped${dir === "rtl" ? "-rtl" : ""}`,
        rtl: dir === "rtl",
        touchOnly: true,
        hash: width <= PHONE_MAX ? p(cobalt) : queue,
        ready: `typeof __pill !== 'undefined' && !!document.querySelector('.main, .col')`,
        act: async () => {
          if (width <= PHONE_MAX) await app.run(`__pill.go({ project: ${J(cobalt)}, screen: { kind: "none" } })`);
          await app.until(`document.querySelectorAll(${J(`${LIST} li.trw[data-row-id]`)}).length >= 3`, 20_000);
          await nameRows(LIST, "> .row > .one");
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await wait(1_300);
          await swipeOpen(shown[1], dir);
        },
        undo: async () => {
          await swipeShut();
          await nameBack();
        },
        closeups: async (tag) => {
          const files = [];
          for (const [i, name] of [[1, "latin"], [0, "arabic"]]) {
            await swipeShut();
            await swipeOpen(shown[i], dir);
            const got = await app.run(`(() => { const l = document.querySelector(${J(shown[i])}); const n = l.querySelector('.one'); const b = n.getBoundingClientRect(); const pills = [...l.querySelectorAll(':scope > .ra button')].filter((x) => x.checkVisibility()).map((x) => x.getBoundingClientRect()); return { cut: n.scrollWidth > n.clientWidth + 1, pills: pills.length, clear: Math.round(${dir === "rtl"} ? b.left - Math.max(...pills.map((x) => x.right)) : Math.min(...pills.map((x) => x.left)) - b.right) }; })()`);
            notes.push({ shot: tag, swiped: name, ...got });
            if (!got.cut || got.pills !== 2 || got.clear < 0) missed.push(`${tag}: the swiped ${name} name reads ${J(got)}`);
            const file = join(out, `${tag}-closeup-${name}.png`);
            if (await closeupOf(app, [shown[i]], file)) files.push(file);
          }
          return files;
        },
        measure: `.col li.trw > .row`,
      })),
      // Two Views named as long as they may be, either script: cut before their icons.
      ...["ltr", "rtl"].map((dir) => ({
        name: `sidebar-view-names${dir === "rtl" ? "-rtl" : ""}`,
        rtl: dir === "rtl",
        hash: p(harbor),
        ready: `typeof __pill !== 'undefined' && !!document.querySelector('.main, .col')`,
        act: async () => {
          await app.run(`__pill.go({ project: ${J(harbor)}, screen: { kind: "none" } })`);
          for (const [title, icon] of [[VIEW_LATIN, "bar-chart"], [VIEW_ARABIC, "bug"]]) {
            const slug = `long-${(viewsMade += 1)}`;
            cmd(app.hub, "sidebar_page.upsert", { project: harbor, slug, title: "Long name", icon, html: viewHtml("Long name", [["Ready", "4"]]) });
            const page = rows(app.hub, "sidebar_page").find((v) => v.slug === slug && v.project === harbor)?.id;
            cmd(app.hub, "sidebar_page.update_meta", { page, title });
            views.push(page);
          }
          await app.until(`${J([VIEW_LATIN, VIEW_ARABIC])}.every((t) => [...document.querySelectorAll('.col li.vw-li .one')].some((n) => n.textContent === t))`, 20_000);
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await frames(app);
        },
        undo: async () => {
          for (const page of views.splice(0)) cmd(app.hub, "sidebar_page.archive", { page });
        },
        closeups: async (tag) => {
          const got = await app.run(`[...document.querySelectorAll('.col li.vw-li > .vw-row[data-view]')].map((b) => { const n = b.querySelector('.one'); const o = n.getBoundingClientRect(); const i = b.querySelector('.vw-trail').getBoundingClientRect(); return { words: n.textContent.slice(0, 24), cut: n.scrollWidth > n.clientWidth + 1, clear: Math.round(${dir === "rtl"} ? o.left - i.right : i.left - o.right) }; })`);
          notes.push({ shot: tag, viewNames: got });
          // A phone's full-width column may hold a whole name: cut or not, it stands clear of its icon.
          if (got.length < 2 || got.some((g) => g.clear < 7 || (width > PHONE_MAX && !g.cut))) missed.push(`${tag}: the Views' names read ${J(got)}`);
          const file = join(out, `${tag}-closeup.png`);
          return (await closeupOf(app, views.map((id) => `.col li.vw-li > .vw-row[data-view="${id}"]`), file)) ? [file] : [];
        },
        measure: `.col li.vw-li > .vw-row`,
      })),
      // Home's rows, one line each, the same way.
      ...["ltr", "rtl"].map((dir) => ({
        name: `home-names${dir === "rtl" ? "-rtl" : ""}`,
        rtl: dir === "rtl",
        rowNames: `.ht-name`,
        wide: true,
        prep: homeThreads,
        hash: "#/",
        ready: `typeof __pill !== 'undefined' && (__pill.go({ project: null, screen: { kind: "none" } }), document.querySelectorAll('.htl li[data-row-id]').length >= 3)`,
        act: async () => {
          await nameRows(HOME_LIST, ".ht-name");
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await app.run(`(() => { document.querySelector('.htl').scrollIntoView({ block: 'center' }); return true; })()`);
          await frames(app);
        },
        undo: nameBack,
        closeups: async (tag) => {
          const file = join(out, `${tag}-closeup.png`);
          return (await closeupOf(app, shown, file)) ? [file] : [];
        },
        measure: ".htl .ht-name",
      })),
      // The project's page is the desktop's and the tablet's: a phone's project address is its list (App.tsx).
      { name: "project-overview", wide: true, hash: p(cobalt), ready: `!!document.querySelector('.main.s10e #pj-t')`, measure: ".main.s10e #pj-t" },
      { name: "thread-provenance", hash: `${p(cobalt)}/t/${encodeURIComponent(tid(cobalt, "Dev rebuild runbook") ?? "")}`, ready: `!!document.querySelector('.th .hv-chips .hv-src')`, measure: ".th .hv-chips .hv-src" },
      { name: "thread-provenance-siblings", hash: `${p(cobalt)}/t/${encodeURIComponent(tid(cobalt, "Queue permissions") ?? "")}`, ready: `!!document.querySelector('.th .hv-chips .hv-src')`, measure: ".th .hv-chips, .th .hv-chips .hv-src" },
      // The strip scrolled to its 3rd chip by keyboard focus (a phone's evidence that it is reached, clear of the fades).
      {
        name: "thread-provenance-siblings-end",
        phoneOnly: true,
        hash: `${p(cobalt)}/t/${encodeURIComponent(tid(cobalt, "Queue permissions") ?? "")}`,
        ready: `document.querySelectorAll('.th .hv-chips .hv-src').length === 3`,
        then: `(() => { const a = document.querySelectorAll('.th .hv-chips .hv-src')[2]; a?.focus(); return !!a; })()`,
        settle: `document.querySelector('.th .hv-chips').scrollLeft > 0`,
        measure: ".th .hv-chips",
      },
      // Right to left (`itm_01MADQ4AVB4013JYNZD083XEPW`): the strip starts at its right edge, its fade at its far (left)
      // end at rest and at its start (right) once scrolled on, the marks its ends', mirrored by legibility.css.
      {
        name: "thread-provenance-siblings-rtl",
        rtl: true,
        hash: `${p(cobalt)}/t/${encodeURIComponent(tid(cobalt, "Queue permissions") ?? "")}`,
        ready: `document.querySelectorAll('.th .hv-chips .hv-src').length === 3`,
        then: `(() => { document.documentElement.dir = 'rtl'; return true; })()`,
        settle: `document.querySelector('.th .hv-chips').matches(':is([dir=rtl],[dir=rtl] *)')`,
        measure: ".th .hv-chips, .th .hv-chips .hv-src",
      },
      {
        name: "thread-provenance-siblings-rtl-end",
        rtl: true,
        phoneOnly: true,
        hash: `${p(cobalt)}/t/${encodeURIComponent(tid(cobalt, "Queue permissions") ?? "")}`,
        ready: `document.querySelectorAll('.th .hv-chips .hv-src').length === 3`,
        // The 3rd chip may still hold focus from the left-to-right cell (the same page): a focus that is already there
        // scrolls nothing, so it is let go first and given again once the strip is drawn right to left.
        then: `(async () => { document.activeElement?.blur?.(); document.documentElement.dir = 'rtl'; await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); const a = document.querySelectorAll('.th .hv-chips .hv-src')[2]; a?.focus(); return !!a; })()`,
        settle: `document.querySelector('.th .hv-chips').scrollLeft < 0`,
        measure: ".th .hv-chips",
      },
      // Long names in either script, and an unlinked chip, left to right and right to left: each name cut at its own
      // end, its first words kept; a close-up of the strip with each chip brought into view.
      ...["ltr", "rtl"].map((dir) => ({
        name: `thread-provenance-names${dir === "rtl" ? "-rtl" : ""}`,
        rtl: dir === "rtl",
        names: true,
        hash: queue,
        ready: `document.querySelectorAll('.th .hv-chips .hv-src').length === 3`,
        act: async () => {
          await rename();
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await frames(app);
        },
        undo: async () => {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: height - 4 }).catch(() => {});
          await nameBack();
        },
        closeups: async (tag) => {
          const n = await app.run(`${STRIP}.querySelectorAll('.hv-chip').length`);
          const files = [];
          for (let i = 0; i < n; i++) {
            await app.run(`(() => { const s = ${STRIP}; const c = s.querySelectorAll('.hv-chip')[${i}]; const sr = s.getBoundingClientRect(); const r = c.getBoundingClientRect(); s.scrollLeft += (r.left + r.width / 2) - (sr.left + sr.width / 2); return true; })()`);
            await still(app);
            const file = join(out, `${tag}-closeup-chip${i + 1}.png`);
            if (await closeup(app, ".th .hv-chips", file)) files.push(file);
          }
          // The keys on each long name in turn (the Arabic, then the Latin): its cue on words cut short.
          await app.run(`(() => { ${STRIP}.scrollLeft = 0; ${STRIP}.querySelector('.hv-chip a.hv-src').focus(); return true; })()`);
          await still(app);
          for (const name of ["arabic", "latin"]) {
            await pressTab();
            await still(app);
            if (!(await app.run(CUED))) missed.push(`${tag}: the keyed ${name} chip shows no cue`);
            const file = join(out, `${tag}-closeup-keyed-${name}.png`);
            if (await closeup(app, ".th .hv-chips", file)) files.push(file);
          }
          await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`);
          // The pointer on the Arabic name, where there is one.
          if (!finger) {
            await app.run(`(() => { ${STRIP}.scrollLeft = 0; return true; })()`);
            await still(app);
            const c = await app.run(`(() => { const r = ${STRIP}.querySelectorAll('.hv-chip a.hv-src')[1].querySelector('.hv-src-n').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...c });
            await wait(150);
            const file = join(out, `${tag}-closeup-hover-arabic.png`);
            if (await closeup(app, ".th .hv-chips", file)) files.push(file);
          }
          return files;
        },
        measure: ".th .hv-chips, .th .hv-chips .hv-src",
      })),
      // A half-seen chip reached by Tab, scrolled clear of the 40px fades (the phone's and the tablet's strips run past
      // their panes; the desktop's three fit).
      ...["ltr", "rtl"].map((dir) => ({
        name: `thread-provenance-focus${dir === "rtl" ? "-rtl" : ""}`,
        rtl: dir === "rtl",
        focus: true,
        touchOnly: true,
        hash: queue,
        ready: `document.querySelectorAll('.th .hv-chips .hv-src').length === 3`,
        act: async () => {
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await frames(app);
          await tabTo();
        },
        undo: async () => {
          await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`).catch(() => {});
        },
        closeups: async (tag) => {
          const file = join(out, `${tag}-closeup.png`);
          return (await closeup(app, ".th .hv-chips", file)) ? [file] : [];
        },
        measure: ".th .hv-chips",
      })),
      // A run opened as its own screen: "Asked by …" with its from arrow, pointing at its words either way.
      ...["ltr", "rtl"].map((dir) => ({
        name: `run-asked${dir === "rtl" ? "-rtl" : ""}`,
        asked: dir,
        prep: askedRun,
        hash: () => `#/t/${encodeURIComponent(asked)}/in/run_al1`,
        ready: `!!document.querySelector('.th-run-flow .run-asked .act-i')`,
        act: async () => {
          if (dir === "rtl") await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await frames(app);
        },
        closeups: async (tag) => {
          const file = join(out, `${tag}-closeup.png`);
          return (await closeup(app, ".th-run-flow .run-asked", file, 16)) ? [file] : [];
        },
        measure: ".th-run-flow .run-asked .sys-btn",
      })),
    ];
    for (const mode of ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m))) {
      for (const s of SURFACES.filter((x) => (!x.wide || width > PHONE_MAX) && (!x.phoneOnly || width <= PHONE_MAX) && (!x.touchOnly || finger) && (!process.env.SHOTS_ONLY || process.env.SHOTS_ONLY.split(",").includes(x.name.replace(/-rtl$/, ""))))) {
        const tag = `${s.name}-${view}-${width}x${height}${finger ? "-coarse" : ""}-${mode === "ink" ? "dark" : "light"}`;
        try {
          if (s.prep) await s.prep();
          await at(app, { width, height, finger, mode, hash: typeof s.hash === "function" ? s.hash() : s.hash, ready: s.ready, before: s.before });
          if (s.then) {
            await app.run(s.then);
            if (s.settle) await app.until(s.settle, 10_000);
          }
          if (s.act) await s.act();
          await wait(350);
          const file = join(out, `${tag}.png`);
          await app.shot(file);
          taken.push(file);
          if (s.names) {
            const names = await app.run(NAMES);
            notes.push({ shot: tag, names });
            const ar = names.find((c) => c.words === LONG_ARABIC);
            const la = names.find((c) => c.words === LONG_LATIN);
            const he = names.filter((c) => c.words === MIXED_HEBREW);
            if (!ar || ar.dir !== "rtl" || !ar.cut) missed.push(`${tag}: the long Arabic name is not cut by its own direction: ${J(ar)}`);
            if (!la || la.dir !== "ltr" || !la.cut) missed.push(`${tag}: the long Latin name is not cut: ${J(la)}`);
            if (he.length !== 2 || he.some((c) => c.cut || c.dir !== "rtl") || !he.some((c) => c.off)) missed.push(`${tag}: the mixed-script chips (linked and not) read ${J(he)}`);
            if (names.some((c) => !c.first || c.w > 361)) missed.push(`${tag}: a name lost its first letter or a chip ran past 360px: ${J(names)}`);
          }
          if (s.rowNames) {
            const hidden = await app.run(`${J(shown)}.filter((q) => { const n = document.querySelector(q).querySelector(${J(s.rowNames)}); const b = n.getBoundingClientRect(); const e = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2); return !e || !(n.closest("button").contains(e)); })`);
            if (hidden.length) missed.push(`${tag}: ${hidden.length} of the names are not in sight`);
            const got = await app.run(`${J(shown)}.map((q) => { const n = document.querySelector(q).querySelector(${J(s.rowNames)}); const t = n.firstChild; const b = n.getBoundingClientRect(); const c = getComputedStyle(n); const r = document.createRange(); r.setStart(t, 0); r.setEnd(t, 1); const f = r.getBoundingClientRect(); r.selectNodeContents(t); const top = [...r.getClientRects()].filter((q) => q.width > 0 && q.top < b.top + 18); return { words: n.textContent.slice(0, 24), dir: c.direction, edge: Math.round(${s.rtl ? "Math.max(...top.map((q) => q.right))" : "Math.min(...top.map((q) => q.left))"}), cut: n.scrollHeight > n.clientHeight + 1 || n.scrollWidth > n.clientWidth + 1, first: f.left >= b.left - 1 && f.right <= b.right + 1 && f.top >= b.top - 2 && f.bottom <= b.bottom + 2 }; })`);
            // One line cut short (Home's) has its hidden words past the cut: its start edge is its box's, measured by the tests.
            notes.push({ shot: tag, rowNames: got });
            const want = [["rtl", true], ["ltr", true], ["rtl", false]];
            got.forEach((g, i) => {
              if (g.dir !== want[i][0] || g.cut !== want[i][1] || !g.first || (s.rowNames !== ".ht-name" && Math.abs(g.edge - got[0].edge) > 1)) missed.push(`${tag}: a row's name reads ${J(g)}`);
            });
          }
          if (s.focus) {
            const clear = await app.run(CLEAR);
            const cued = await app.run(CUED);
            notes.push({ shot: tag, clear, cued });
            if (!cued) missed.push(`${tag}: the Tabbed chip shows no cue`);
            if (!clear.clear || clear.chip < 1) missed.push(`${tag}: the Tabbed chip is not clear of the fades: ${J(clear)}`);
          }
          if (s.asked) {
            const tf = await app.run(`getComputedStyle(document.querySelector('.th-run-flow .run-asked .act-i')).transform`);
            notes.push({ shot: tag, arrow: tf });
            if (tf !== (s.asked === "rtl" ? "matrix(-1, 0, 0, 1, 0, 0)" : "none")) missed.push(`${tag}: the from arrow reads ${tf}`);
          }
          if (s.closeups) {
            const files = await s.closeups(tag);
            if (!files.length) missed.push(`${tag}: no close-up taken`);
            taken.push(...files);
          }
          if (WEBP) {
            // Of the CSS size: the page is drawn at a device scale of 2, which the clip's scale multiplies.
            const scale = (width <= PHONE_MAX ? 1 : width < 1000 ? 0.7 : 0.5) / 2;
            const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 40, clip: { x: 0, y: 0, width, height, scale } });
            writeFileSync(join(outWebp, `${tag}.webp`), Buffer.from(g.data, "base64"));
          }
          const m = await app.run(MEASURE(s.measure, finger));
          notes.push({ shot: tag, ...m });
          if (!m.found) missed.push(`${tag}: nothing matched ${s.measure}`);
          if (m.docOverflowX) missed.push(`${tag}: the page scrolls sideways`);
          if (m.edge !== null && m.edge < 8) missed.push(`${tag}: ${m.edge}px from the window's edge (8 at least)`);
          if (m.smallTaps) missed.push(`${tag}: ${m.smallTaps} tap boxes under 44px`);
          if (m.gone) missed.push(`${tag}: ${m.gone} parts of the Decisions screen, the grouping or the overlap cue still drawn`);
          if (s.name === "project-menu" && J(m.menu) !== J([...(width <= PHONE_MAX ? [] : ["Overview"]), "Agent Activity", "Deliverables", "Queue", "Settings", "Message board", "Pause", "Stop"])) missed.push(`${tag}: the menu reads ${J(m.menu)}`);
          if (s.name === "project-menu" && finger && m.found) {
            const low = await app.run(`[...document.querySelectorAll('[role=menu] .mi')].filter((x) => x.getBoundingClientRect().height < 44).length`);
            if (low) missed.push(`${tag}: ${low} menu rows under 44px`);
          }
          if (s.name === "sidebar-flat" && !(await app.run(`document.querySelectorAll('.col li.trw').length > 0`))) missed.push(`${tag}: no Discussion rows drawn`);
          if (s.name === "sidebar-flat" && m.tools !== 1) missed.push(`${tag}: ${m.tools} tools in the Discussions head (New discussion alone wanted)`);
          if (s.rtl && s.name.startsWith("thread-provenance-siblings")) {
            const ends = await app.run(`(() => { const e = document.querySelector('.th .hv-chips'); return { start: e.hasAttribute('data-more-start'), end: e.hasAttribute('data-more-end'), at: e.scrollLeft, over: e.scrollWidth > e.clientWidth + 1, mask: getComputedStyle(e).webkitMaskImage || getComputedStyle(e).maskImage }; })()`);
            notes.push({ shot: tag, ends });
            // At rest: a fade at the far end exactly while the chips run past it (the desktop's three fit: neither).
            const wrong = s.name.endsWith("-end") ? !ends.start : ends.start || ends.end !== ends.over;
            if (wrong) missed.push(`${tag}: the strip's ends read ${J(ends)}`);
          }
          if (s.name === "thread-provenance-siblings" && m.found < 4) missed.push(`${tag}: ${m.found - 1} sibling chips (3 wanted)`);
        } catch (e) {
          missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
        } finally {
          // A hash-only navigation keeps the page: the next surface is drawn left to right again.
          // Nor does a chip one cell focused keep its line in the next cell's shots.
          await app.run(`(() => { const a = document.activeElement; if (a?.closest?.('.hv-chips')) a.blur(); return true; })()`).catch(() => {});
          if (s.rtl || s.asked) await app.run(`(() => { document.documentElement.removeAttribute('dir'); return true; })()`).catch(() => {});
          if (s.undo) {
            try {
              await s.undo();
            } catch (e) {
              missed.push(`${tag}: names not put back: ${String(e.message ?? e).slice(0, 200)}`);
            }
          }
          // Closed however its shot went: a hash-only navigation keeps the page, so an open menu would sit over every
          // later surface in this cell.
          if (s.name === "project-menu") {
            for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 }).catch(() => {});
            await app.until(`!document.querySelector('[role=menu]')`, 5_000).catch(() => missed.push(`${tag}: the menu did not close`));
          }
        }
      }
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.stack ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(root, "notes.json"), JSON.stringify({ taken: taken.length, missed, notes }, null, 2));
console.log(`shots: ${taken.length} taken, ${missed.length} missed`);
for (const m of missed) console.log(`missed: ${m}`);
process.exit(taken.length ? 0 : 1);
