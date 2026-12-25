#!/usr/bin/env node
// NI-W2's pictures in the real app (UI Quality Gate, layers 2 and 3; live-app-only previews): the Native PR
// Deliverable Card on the app as a person meets it (demo/run.mjs: a real `pill-hub`, its stand-in node and the built
// app, through test/browser.mjs `openApp`), seeded by demo/pr-deliverables.mjs ("Release train PRs": a GitHub pull
// request open at rev 1 and rev 2, a GitLab draft merge request, a Forgejo one merged, an ask in Inbox that pins the
// GitHub one, a notice that delivers the Forgejo one). Six cells: desktop-1440 (1440x900, a mouse), tablet-834 (834x1194,
// a finger) and phone-390 (390x844, a finger), each in Dark and Light. In each:
//   thread         the thread's cards, the GitHub one at the top (live: Refresh and Open on GitHub on its first line);
//   thread-more    the same thread at the GitLab and Forgejo cards;
//   side-panel     the GitHub card's Beside pressed: the Side Panel from 900px of host (Expanded on a tablet upright,
//                  Full screen on a phone), the action bar under the card;
//   expanded       the GitHub pull request Expanded (Full screen on a phone): one centred 720px column on a desktop;
//   compare        rev 1 against rev 2: a tile for each field that moved, over the card;
//   inbox-compose  the ask's page in Inbox (`#/inbox/<ask>`) with Request changes opened and a comment typed, the whole
//                  composer in the picture (its Cancel and Request changes too): one that runs past its edge fails;
//   notice         the notice's page in Inbox, the merged Forgejo pull request drawn live.
// With --extras, also what those seven do not show, for a sign-off that sees every state:
//   merge-method   the Side Panel's card with the merge methods opened;
//   merge-confirm  the same card after Merge's first press: Confirm and Cancel;
//   inbox-ask      the merge ask's page with its actions at rest: Merge in the solid button, no Approve;
//   inbox-review   the review ask's page: Approve in the solid button, no Merge;
//   expanded-ready a pull request ready to merge, Expanded: Merge first, the capsule sealed;
//   thread-ask     the same ask's card in its thread;
//   thread-balanced a pull request that takes out about as much as it adds, with one check: its map and its ring;
//   thread-rtl     the thread's card right to left;
//   thread-contrast the thread's card in Windows' High Contrast (forced colours), Dark or Light as the cell says.
// Each picture is taken first, then measured (`AUDIT`): no sideways scroll, nothing within 8px of the viewport's sides,
// nothing cut off or running past its card, every control at least 44px under a finger, every control and chip a full
// pill, no box line, ring, outline or shadow at rest, no mid-dot, no orange, figures in tabular numerals, links never
// draggable, no raw id in the words. And what a drawing can get wrong: words under 4.5:1 on their own ground as painted (faded and drained as they are), a small
// filled round (a status dot), a file's name on the map broken over two lines, cut inside its extension or run past its
// place, the edge between what it adds and removes through its words. The findings go to `audit.json`; any finding (or a view that did not draw) fails.
//
//   CHROME=<headless chrome> node test/pr-deliverable-shots.mjs [--out test/out/pr-deliverable] [--only thread,compare] [--extras]
//     [--cells desktop-1440-dark,phone-390-light] [--soft]
//
// --soft: exit 0 with findings too (they are still in audit.json and said on stdout), for a sandbox job that brings
// the pictures back only when it exits 0.
//
// Needs `npm run build` (dist/) and the release `pill-hub` and stand-in node in pill/target/release, as test/browser.mjs
// does (`cargo build --release -p pill-hub` and `npm -C ../sync run stand-in`).

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The cells: three devices, each in Dark and Light. A mouse first: touch emulation, once on, stays on. */
export const DEVICES = [
  { name: "desktop-1440", width: 1440, height: 900, finger: false },
  { name: "tablet-834", width: 834, height: 1194, finger: true },
  { name: "phone-390", width: 390, height: 844, finger: true },
  // The widest phone: only where `--cells` names it.
  { name: "phone-430", width: 430, height: 932, finger: true, named: true },
];
export const MODES = [
  { name: "dark", theme: "dark" },
  { name: "light", theme: "light" },
];

/**
 * What a picture is measured for, in the page: its findings, none when it is clean. `scope` names what is the card's
 * (the card, Compare's ledger, an ask's actions); `page: true` holds the whole page to no mid-dot too (the lab), the real
 * app's other screens being another suite's. It scrolls nothing of its own except to measure a control under a finger,
 * then puts every scroller back.
 */
export const AUDIT = (scope = ".fpr, .fpr-delta, .fpp-acts", { page = false } = {}) => `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  const cards = [...document.querySelectorAll(${J(scope)})].filter((el) => el.getClientRects().length);
  if (!cards.length) out.push("nothing drawn");
  const name = (c) => (c.className?.baseVal ?? c.className ?? c.tagName) + "";
  const kept = new Map();
  for (const e of document.querySelectorAll("*")) if (e.scrollLeft || e.scrollTop) kept.set(e, [e.scrollLeft, e.scrollTop]);
  const pageY = scrollY;
  for (const el of cards) {
    const r = el.getBoundingClientRect();
    // Never cut off by a box round it that hides what runs past it, up to the first box that scrolls.
    for (let a = el.parentElement; a; a = a.parentElement) {
      const o = getComputedStyle(a).overflowY;
      if (o === "auto" || o === "scroll") break;
      if ((o === "hidden" || o === "clip") && a.getBoundingClientRect().bottom + 1 < r.bottom) { out.push("clipped by " + name(a)); break; }
    }
    if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + name(el) + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
    for (const c of el.querySelectorAll("*")) {
      const cr = c.getBoundingClientRect();
      if (cr.width && cr.right > r.right + 1 && getComputedStyle(c).position !== "absolute") { out.push("overflow: " + name(c) + " " + Math.round(cr.right - r.right) + "px"); break; }
    }
  }
  const coarse = matchMedia("(pointer: coarse)").matches;
  // Windows' High Contrast: there a hairline is what tells two parts apart, and the colours are the system's.
  const contrast = matchMedia("(forced-colors: active)").matches;
  const shells = cards.map((el) => el.closest(".dlc[data-pr]")?.querySelector(".dlc-act")).filter(Boolean);
  const controls = [...cards.flatMap((el) => [...el.querySelectorAll("button, a[href], [role=radio], summary")]), ...shells];
  if (coarse) for (const c of controls) {
    if (!c.getClientRects().length) continue;
    c.scrollIntoView({ block: "center", inline: "nearest" });
    const b = c.getBoundingClientRect();
    if (b.height + 0.5 < 44 || b.width + 0.5 < 44) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim()) + " " + Math.round(b.width) + "x" + Math.round(b.height));
  }
  // A full pill: every control, chip, badge and segment, its radius at least half its height.
  const pills = cards.flatMap((el) => [...el.querySelectorAll("button, a.u-btn, a.fpr-ic, .fpr-badge, .fpr-chip, .fpr-commit, .fpr-seg, .fpr-split")]);
  for (const p of pills) {
    const b = p.getBoundingClientRect();
    if (!b.height) continue;
    const rad = parseFloat(getComputedStyle(p).borderTopLeftRadius) || 0;
    if (rad + 1 < b.height / 2) out.push("not a pill: " + name(p) + " " + Math.round(rad) + "px on " + Math.round(b.height) + "px");
  }
  // The map: every place's words on one line, inside it. A name said to be whole is; one cut short gives way in its stem,
  // some of it left, its extension never.
  for (const el of cards) for (const at of el.querySelectorAll(".fpr-place")) {
    const box = at.getBoundingClientRect(), says = at.getAttribute("aria-label") || "";
    if (!box.width) continue;
    if (!says || at.title !== says) out.push("a place with no name of its own: " + says);
    const n = at.querySelector(".fpr-place-n");
    for (const w of at.querySelectorAll(":scope > *")) {
      const r = w.getBoundingClientRect();
      if (r.height > 17) out.push("a place's words on two lines: " + says);
      if (r.left < box.left - 0.5 || r.right > box.right + 0.5 || r.top < box.top - 0.5 || r.bottom > box.bottom + 0.5 || (w !== n && w.scrollWidth > w.clientWidth + 1)) out.push("words past their place: " + says);
    }
    if (!n) continue;
    // Where what it adds ends, drawn over what it removes: never through a line of its words.
    const share = parseFloat(at.style.getPropertyValue("--add")) / 100, edge = box.top + box.height * share;
    if (!at.dataset.beside && share > 0 && share < 1) for (const w of at.querySelectorAll(":scope > *")) { const r = w.getBoundingClientRect(); if (edge > r.top + 0.5 && edge < r.bottom - 0.5) out.push("an edge through a place's words: " + says); }
    const stem = n.querySelector(".fpr-stem"), ext = n.querySelector(".fpr-ext"), cut = stem.scrollWidth > stem.clientWidth;
    if (stem.textContent + ext.textContent !== says.split(", ")[0].split("/").pop()) out.push("a place's name is not its file's: " + says);
    if (ext.scrollWidth > ext.clientWidth + 1 || ext.getBoundingClientRect().right > n.getBoundingClientRect().right + 0.5) out.push("an extension cut: " + says);
    if (cut && at.dataset.name === "whole") out.push("a name cut that was said to be whole: " + says);
    if (cut && stem.clientWidth < 30) out.push("too little of a name: " + says);
  }
  // A tile's words: each on one line, inside its tile.
  for (const el of cards) for (const w of el.querySelectorAll(".fpr-tile :is(.fpr-said, .fpr-tally, .fpr-noun, .fpr-k, .fpr-gate, .fpr-ring-n, .fpr-diff)")) {
    const r = w.getBoundingClientRect(), t = w.closest(".fpr-tile").getBoundingClientRect();
    if (!r.width) continue;
    const lines = document.createRange();
    lines.selectNodeContents(w);
    const tops = [...lines.getClientRects()].filter((x) => x.width > 1).map((x) => x.top + x.height / 2);
    if (Math.max(...tops) - Math.min(...tops) > 8) out.push("a word broken: " + name(w) + " '" + w.textContent.trim().slice(0, 24) + "'");
    if (r.right > t.right - 7 || r.left < t.left + 7) out.push("a word at its tile's edge: " + name(w) + " '" + w.textContent.trim().slice(0, 24) + "'");
  }
  // Any colour the page computes (\`color(srgb …)\` of a color-mix too), as its own red, green, blue and alpha.
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const seenColours = new Map();
  const rgba = (v) => {
    if (!seenColours.has(v)) {
      pen.clearRect(0, 0, 1, 1);
      pen.fillStyle = "rgba(0,0,0,0)";
      pen.fillStyle = v;
      pen.fillRect(0, 0, 1, 1);
      const d = pen.getImageData(0, 0, 1, 1).data;
      seenColours.set(v, [d[0], d[1], d[2], d[3] / 255]);
    }
    return seenColours.get(v);
  };
  for (const el of document.querySelectorAll(".fpr, .fpr-delta")) {
    if (!el.getClientRects().length || !cards.some((c) => c === el || c.contains(el))) continue;
    const lum = ([r, g, b]) => { const f = (n) => ((n /= 255) <= 0.03928 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4); return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    for (const c of el.querySelectorAll("*")) {
      const r = c.getBoundingClientRect(), cs = getComputedStyle(c);
      if (!r.width) continue;
      const own = [...c.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
      const live = c.getAnimations().some((a) => a.playState === "running");
      if (!own && !live && !(c instanceof SVGElement && c.tagName !== "circle" && c.tagName !== "rect") && r.width >= 3 && r.width <= 16 && Math.abs(r.width - r.height) <= 2 && !c.textContent.trim()) {
        const round = c instanceof SVGElement ? c.tagName === "circle" && cs.fill !== "none" && rgba(cs.fill)[3] > 0.2 : (parseFloat(cs.borderTopLeftRadius) || 0) >= r.width / 2 - 1.5 && rgba(cs.backgroundColor)[3] > 0.2;
        if (round) out.push("a status dot: " + name(c) + " " + Math.round(r.width) + "px");
      }
      if (!own || c.closest(".u-sr, :disabled") || c instanceof SVGElement) continue;
      // Its words and the ground beside them as they are painted: each box's ground laid under them from the inside out,
      // then faded and drained of colour as that box is. A ground of several colours (a place on the map, a draft's
      // hatching) is read over each.
      const over = (t, u) => { const k = t[3] + u[3] * (1 - t[3]); return k ? [...[0, 1, 2].map((i) => (t[i] * t[3] + u[i] * u[3] * (1 - t[3])) / k), k] : [0, 0, 0, 0]; };
      const boxes = [];
      for (let a = c; a; a = a.parentElement) {
        const as = getComputedStyle(a), many = as.backgroundImage === "none" ? [] : as.backgroundImage.match(/(?:color|rgba?)\\([^)]*\\)/g) ?? [];
        const flat = a.matches(".fpr-face") ? over(rgba(getComputedStyle(a, "::before").backgroundColor), rgba(as.backgroundColor)) : rgba(as.backgroundColor);
        const s = /saturate\\(([\\d.]+)\\)/.exec(as.filter);
        boxes.push({ grounds: many.length ? many.map((v) => over(rgba(v), flat)) : [flat], fade: Number(as.opacity), drain: s ? Number(s[1]) : 1 });
      }
      const drained = ([r, g, b, k], s) => [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s].reduce((o, m, i) => ((o[Math.floor(i / 3)] += m * [r, g, b][i % 3]), o), [0, 0, 0]).map((n) => Math.min(255, Math.max(0, n))).concat(k);
      let least = 99;
      for (let n = 0; n < Math.max(...boxes.map((x) => x.grounds.length)); n++) {
        let ink = rgba(cs.color), ground = [0, 0, 0, 0];
        for (const { grounds, fade, drain } of boxes) {
          const under = grounds[Math.min(n, grounds.length - 1)];
          ink = over(ink, under);
          ground = over(ground, under);
          if (drain !== 1) (ink = drained(ink, drain)), (ground = drained(ground, drain));
          ink = [...ink.slice(0, 3), ink[3] * fade];
          ground = [...ground.slice(0, 3), ground[3] * fade];
        }
        const [hi, lo] = [lum(ink), lum(ground)].sort((x, y) => y - x);
        least = Math.min(least, (hi + 0.05) / (lo + 0.05));
      }
      if (least < 4.5) out.push("contrast " + least.toFixed(2) + ": " + name(c) + " '" + c.textContent.trim().slice(0, 24) + "'");
    }
  }
  const orange = (v) => {
    if (/^color\\(/.test(v || "")) v = "rgba(" + rgba(v).join(", ") + ")";
    const m = /rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/.exec(v || "");
    if (!m || (m[4] !== undefined && Number(m[4]) < 0.05)) return false;
    const [r, g, b] = [m[1], m[2], m[3]].map((n) => Number(n) / 255);
    const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
    if (d < 0.2 || mx !== r) return false;
    const h = (60 * ((g - b) / d) + 360) % 360;
    return h >= 18 && h <= 48;
  };
  const words = ${page ? "true" : "false"} ? (document.body.innerText || "") : cards.map((el) => el.innerText || "").join("\\n");
  if (words.includes("\\u00b7")) out.push("a mid-dot");
  const id = /\\b(?:del|dlv|drv|ipf|oac|ask|att|thr|prj)_[0-9A-HJKMNP-TV-Z]{10,}\\b/.exec(words);
  if (id) out.push("a raw id in the words: " + id[0]);
  for (const el of cards) {
    for (const c of [el, ...el.querySelectorAll("*")]) {
      const cs = getComputedStyle(c);
      if (!contrast && (orange(cs.backgroundColor) || orange(cs.color) || orange(cs.fill) || orange(cs.stroke))) out.push("orange: " + name(c));
      if (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0 && c !== document.activeElement) out.push("an outline: " + name(c));
      for (const side of ["Top", "Right", "Bottom", "Left"]) if (cs["border" + side + "Style"] !== "none" && parseFloat(cs["border" + side + "Width"]) > 0) { out.push("a box line: " + name(c)); break; }
      if (!contrast && cs.boxShadow && cs.boxShadow !== "none" && c !== document.activeElement) out.push("a shadow: " + name(c) + " " + cs.boxShadow);
    }
    for (const n of el.querySelectorAll(".num")) if (!/tabular-nums/.test(getComputedStyle(n).fontVariantNumeric)) out.push("figures not tabular: " + n.textContent.trim());
    for (const i of el.querySelectorAll("img, a[href]")) if (i.getAttribute("draggable") !== "false") out.push("draggable: " + i.tagName);
  }
  // The measures scrolled each control into view: every scroller back where it was before the picture.
  for (const e of document.querySelectorAll("*")) {
    const k = kept.get(e);
    if (k) (e.scrollLeft = k[0]), (e.scrollTop = k[1]);
    else if (e.scrollLeft || e.scrollTop) (e.scrollLeft = 0), (e.scrollTop = 0);
  }
  scrollTo(0, pageY);
  return [...new Set(out)];
})()`;

async function main() {
  const { openApp } = await import("./browser.mjs");
  const { seedPrDeliverables } = await import("../demo/pr-deliverables.mjs");
  const argv = process.argv.slice(2);
  const flag = (n, fallback) => (argv.includes(`--${n}`) ? argv[argv.indexOf(`--${n}`) + 1] : fallback);
  const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const OUT = resolve(flag("out", resolve(APP, "test/out/pr-deliverable")));
  const ONLY = flag("only", "").split(",").filter(Boolean);
  const EXTRAS = argv.includes("--extras");
  const CELLS = flag("cells", "").split(",").filter(Boolean);
  mkdirSync(OUT, { recursive: true });

  // The demo hub is of the Stable track, which does not offer the card yet: told to by name.
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "git_forges_pr_card", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });
  const app = await openApp({ width: 1440, height: 900, scale: 1, hover: true });
  await app.listen();
  const audit = [];
  try {
    const w = seedPrDeliverables(app.hub, { log: (line) => console.log(`seed: ${line}`) });
    console.log(`seeded ${J({ project: w.project, thread: w.thread, ask: w.ask, notice: w.notice, source: w.github.source })}`);
    await sleep(800);
    const go = (screen, project = w.project) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
    const wait = (sel, ms = 20_000) => app.until(`!!document.querySelector(${J(sel)})`, ms).then(() => true, () => false);
    const fonts = () => app.run(`Promise.race([document.fonts.ready, new Promise((r) => setTimeout(r, 5000))]).then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`).catch(() => false);
    const reload = async () => {
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await sleep(300);
      await fonts();
    };
    /** Away from any file, so the next view opens afresh (longer than the shared surface waits for its next host). */
    const calm = async () => {
      await go({ kind: "needs" }).catch(() => {});
      await sleep(650);
    };
    // The thread's own card (its list of files), never the one drawn inside an ask that pins the same pull request.
    const cardOf = (id) => `.dlc-list > .dlc[data-pr="true"][data-deliverable="${id}"]`;
    const toCard = async (id) => {
      await go({ kind: "thread", id: w.thread });
      // A thread's card opens its file only once it comes near the screen: brought there first, then waited on. A thread
      // just opened goes to its own end as it settles, so the card is brought back until it has drawn.
      if (!(await wait(cardOf(id), 25_000))) return `the card of ${id} is not in the thread`;
      const t0 = Date.now();
      while (!(await app.run(`(() => { const c = document.querySelector(${J(cardOf(id))}); c?.scrollIntoView({ block: "start" }); return !!c?.querySelector(".fpr"); })()`))) {
        if (Date.now() - t0 > 25_000) return `the card of ${id} did not draw`;
        await sleep(250);
      }
      await app.run(`(document.querySelector(${J(cardOf(id))}).scrollIntoView({ block: "start" }), true)`);
      await sleep(900);
      return null;
    };
    /**
     * Brings `sel` whole into the picture: scrolled up until `last` (its lowest control) stands clear of the viewport's
     * foot and of whatever is drawn over it there (the phone's dock, a page's own bar), then checked where it stands.
     */
    const frameWhole = async (sel, last) => {
      const measure = `(() => {
        const box = document.querySelector(${J(sel)})?.getBoundingClientRect(), b = document.querySelector(${J(last)});
        if (!box || !b) return null;
        const r = b.getBoundingClientRect();
        const seen = (y) => { const at = document.elementFromPoint(r.left + r.width / 2, y); return !!at && (at === b || b.contains(at) || at.contains(b)); };
        return { top: Math.round(box.top), bottom: Math.round(box.bottom), vh: innerHeight, clear: seen(r.top + 2) && seen(r.bottom - 2) };
      })()`;
      await app.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: "end" }), true)`);
      // A thread that is still working follows its own end and may move once framed: framed again, until it has stood
      // still in the picture for a while.
      let m = null;
      let stood = 0;
      for (let i = 0; i < 80 && stood < 6; i++) {
        await sleep(150);
        m = await app.run(measure);
        if (!m) return `${sel} is not on the page`;
        if (m.top >= 0 && m.bottom <= m.vh - 16 && m.clear) {
          stood++;
          continue;
        }
        stood = 0;
        // Above the picture: brought back into it. Else its nearest scroller moved on, past a dock or a composer that
        // stands over the page's foot.
        if (m.top < 0) {
          await app.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: "center" }), true)`);
          continue;
        }
        await app.run(`(() => { for (let a = document.querySelector(${J(sel)}).parentElement; a; a = a.parentElement) { const o = getComputedStyle(a).overflowY; if ((o === "auto" || o === "scroll") && a.scrollHeight > a.clientHeight + 1) { const was = a.scrollTop; a.scrollTop += 40; if (a.scrollTop !== was) return true; } } scrollBy(0, 40); return false; })()`);
      }
      return stood >= 6 ? null : `${sel} is not whole in the picture: ${J(m)}`;
    };
    const MAIN = "section.dlv:not([data-placement=inline])";
    /** The GitHub card opened whole from its thread, `press` pressed in its action bar, `step` framed. */
    const beside = async (press, step, last) => {
      const missing = await toCard(w.github.deliverable);
      if (missing) return missing;
      await app.run(`(document.querySelector(${J(`${cardOf(w.github.deliverable)} .dlc-act`)}).click(), true)`);
      if (!(await wait(`${MAIN} .fpr .fpr-bar`, 25_000))) return "the card did not open whole with its actions";
      await sleep(1200);
      await app.run(`(document.querySelector(${J(`${MAIN} ${press}`)}).click(), true)`);
      if (!(await wait(`${MAIN} ${step}`, 6_000))) return `${press} did not open ${step}`;
      return frameWhole(`${MAIN} ${step}`, `${MAIN} ${last}`);
    };
    const SHOTS = [
      { name: "thread", scope: `${cardOf(w.github.deliverable)} .fpr`, open: () => toCard(w.github.deliverable) },
      { name: "thread-more", scope: `${cardOf(w.gitlab.deliverable)} .fpr, ${cardOf(w.forgejo.deliverable)} .fpr`, open: () => toCard(w.gitlab.deliverable) },
      {
        name: "side-panel",
        scope: `${MAIN} .fpr`,
        async open() {
          const missing = await toCard(w.github.deliverable);
          if (missing) return missing;
          await app.run(`(document.querySelector(${J(`${cardOf(w.github.deliverable)} .dlc-act`)}).click(), true)`);
          if (!(await wait(`${MAIN} .fpr .fpr-bar`, 25_000))) return "the card did not open whole with its actions";
          await sleep(1200);
          return null;
        },
      },
      {
        name: "expanded",
        scope: `${MAIN} .fpr`,
        async open() {
          await calm();
          await go({ kind: "deliverable", id: w.github.deliverable });
          if (!(await wait(`${MAIN} .fpr-host .fpr`, 25_000))) return "Expanded did not draw the card";
          await sleep(900);
          return null;
        },
      },
      {
        name: "compare",
        scope: `${MAIN} .fpr-delta, ${MAIN} .fpr`,
        async open() {
          await calm();
          await go({ kind: "deliverable", id: w.github.deliverable, view: "compare", compare: w.github.revs[0] });
          if (!(await wait(`${MAIN} .fpr-delta`, 25_000))) return "Compare drew nothing that moved";
          await sleep(900);
          return null;
        },
      },
      {
        name: "inbox-compose",
        scope: ".main.akv .fpp-live .fpr, .main.akv .fpp-acts",
        async open() {
          if (!w.ask) return "no ask was raised";
          await calm();
          await go({ kind: "needs", ask: w.ask });
          if (!(await wait(".main.akv .fpp-acts .fpr-changes", 25_000))) return "the ask drew no pull request actions";
          await app.run(`(document.querySelector(".main.akv .fpp-acts .fpr-changes").click(), true)`);
          if (!(await wait(".main.akv .fpr-compose textarea", 6_000))) return "Request changes did not open its composer";
          await app.run(`(() => { const t = document.querySelector(".main.akv .fpr-compose textarea"); const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set; set.call(t, "Split the reconciler change into its own pull request, and add a test for the gap resume."); t.dispatchEvent(new Event("input", { bubbles: true })); t.blur(); return true; })()`);
          return frameWhole(".main.akv .fpr-compose", ".main.akv .fpr-compose-acts .fpr-send");
        },
      },
      {
        name: "notice",
        scope: ".fpr",
        async open() {
          if (!w.notice) return "no notice was posted";
          await calm();
          await go({ kind: "needs", notice: w.notice });
          if (!(await wait(".fpr", 25_000))) return "the notice drew no pull request";
          await sleep(900);
          return null;
        },
      },
      {
        name: "merge-method",
        extra: true,
        scope: `${MAIN} .fpr`,
        open: () => beside(".fpr-merge-m", ".fpr-seg", '.fpr-seg-b[data-method="rebase"]'),
      },
      {
        name: "merge-confirm",
        extra: true,
        scope: `${MAIN} .fpr`,
        open: () => beside(".fpr-merge-b", ".fpr-confirm", ".fpr-confirm-b"),
      },
      {
        name: "inbox-ask",
        extra: true,
        scope: ".main.akv .fpp-live .fpr, .main.akv .fpp-acts",
        async open() {
          if (!w.ask) return "no ask was raised";
          await calm();
          await go({ kind: "needs", ask: w.ask });
          if (!(await wait(".main.akv .fpp-acts .fpr-decline", 25_000)) || !(await wait(".main.akv .fpr-merge-b", 25_000))) return "the ask drew no pull request actions";
          return frameWhole(".main.akv .fpp-acts .fpr-bar", ".main.akv .fpr-decline");
        },
      },
      {
        name: "inbox-review",
        extra: true,
        scope: ".main.akv .fpp-live .fpr, .main.akv .fpp-acts",
        async open() {
          if (!w.review) return "no review ask was raised";
          await calm();
          await go({ kind: "needs", ask: w.review });
          if (!(await wait(".main.akv .fpp-acts .fpr-decline", 25_000)) || !(await wait(".main.akv .fpr-approve", 25_000))) return "the ask drew no pull request actions";
          return frameWhole(".main.akv .fpp-acts .fpr-bar", ".main.akv .fpr-decline");
        },
      },
      {
        name: "expanded-ready",
        extra: true,
        scope: `${MAIN} .fpr`,
        async open() {
          await calm();
          await go({ kind: "deliverable", id: w.ready.deliverable });
          if (!(await wait(`${MAIN} .fpr-split.pri`, 25_000))) return "Expanded did not lead with Merge";
          await sleep(900);
          return null;
        },
      },
      {
        name: "thread-ask",
        extra: true,
        // The card and its action bar: Discuss and Dismiss under them are every ask's own links, not this card's.
        scope: ".nip-inl .fpp-live .fpr, .nip-inl .fpp-acts .fpr-bar",
        async open() {
          await calm();
          await go({ kind: "thread", id: w.thread });
          if (!(await wait(".nip-inl .fpp-card", 25_000))) return "the thread drew no ask";
          // Its card opens its file once it is near the screen, and its actions once that is read.
          const t0 = Date.now();
          while (!(await app.run(`(() => { document.querySelector(".nip-inl .fpp-card")?.scrollIntoView({ block: "center" }); return !!document.querySelector(".nip-inl .fpr-merge-b"); })()`))) {
            if (Date.now() - t0 > 25_000) return "the ask's card drew no pull request actions";
            await sleep(250);
          }
          await sleep(900);
          return frameWhole(".nip-inl .fpp-acts .fpr-bar", ".nip-inl .fpr-decline");
        },
      },
      { name: "thread-balanced", extra: true, scope: `${cardOf(w.balanced.deliverable)} .fpr`, open: () => toCard(w.balanced.deliverable) },
      {
        name: "thread-rtl",
        extra: true,
        scope: `${cardOf(w.github.deliverable)} .fpr`,
        async open() {
          const missing = await toCard(w.github.deliverable);
          if (missing) return missing;
          // The card alone turns: the app itself is not right to left yet.
          await app.run(`(document.querySelector(${J(cardOf(w.github.deliverable))}).setAttribute("dir", "rtl"), true)`);
          await sleep(400);
          return null;
        },
        close: () => app.run(`(document.querySelector(${J(cardOf(w.github.deliverable))})?.removeAttribute("dir"), true)`),
      },
      {
        name: "thread-contrast",
        extra: true,
        scope: `${cardOf(w.github.deliverable)} .fpr`,
        async open(mode) {
          const missing = await toCard(w.github.deliverable);
          if (missing) return missing;
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: mode.theme }] });
          await sleep(400);
          return null;
        },
        close: () => app.send("Emulation.setEmulatedMedia", { features: [] }),
      },
    ].filter((s) => (ONLY.length ? ONLY.includes(s.name) : EXTRAS || !s.extra));

    for (const device of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.finger });
      if (device.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      for (const mode of MODES) {
        const cell = `${device.name}-${mode.name}`;
        if (CELLS.length ? !CELLS.includes(cell) : device.named) continue;
        mkdirSync(join(OUT, cell), { recursive: true });
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode.theme)}), true)`);
        await reload();
        for (const s of SHOTS) {
          let missing = null;
          try {
            missing = await s.open(mode);
          } catch (e) {
            missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
          }
          await fonts();
          const file = join(OUT, cell, `${s.name}.png`);
          const g = await app.send("Page.captureScreenshot", { format: "png" });
          writeFileSync(file, Buffer.from(g.data, "base64"));
          const findings = missing ? [`not drawn: ${missing}`] : ((await app.run(AUDIT(s.scope)).catch((e) => [`not measured: ${String(e?.message ?? e).slice(0, 200)}`])) ?? ["not measured"]);
          const facts = await app.run(`(() => { const s = document.querySelector(${J(MAIN)}); return { placement: s?.dataset.placement ?? null, coarse: matchMedia("(pointer: coarse)").matches, mode: document.documentElement.dataset.mode ?? null }; })()`).catch(() => null);
          const said = app.said.splice(0).filter((x) => x.level === "error").slice(-6).map((x) => String(x.text).slice(0, 240));
          audit.push({ file, cell, device: device.name, mode: mode.name, shot: s.name, facts, findings, said });
          console.log(`shot: ${file}${findings.length ? `  FINDINGS: ${findings.join("; ")}` : ""}`);
          await s.close?.();
          await app.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`).catch(() => {});
          await sleep(150);
        }
      }
    }
  } finally {
    writeFileSync(join(OUT, "audit.json"), J(audit, null, 2));
    await app.close();
  }
  const bad = audit.filter((a) => a.findings.length);
  console.log(`pr-deliverable-shots: ${audit.length} shots in ${OUT}; ${bad.length} with findings`);
  process.exit((bad.length || !audit.length) && !argv.includes("--soft") ? 1 : 0);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
