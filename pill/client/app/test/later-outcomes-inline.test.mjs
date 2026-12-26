// Outcomes put off for later are shown like any other outcome (owner's `inline_tagged`), on the pages: in the sidebar's
// one Outcomes list after the ranked ones, and in the project page's one ledger after them, each with a quiet "Later"
// tag in the place a rank would take. A Later row opens its outcome on every screen (a phone's tap too, where the old
// "Later N" row did nothing) and copies its ID clear of the tag. The pickers' rule and the wiring, with no page, are in
// later-outcomes-inline-static.test.mjs.
//
// These need a hub and a headless Chrome (CHROME). With SHOTS set to a folder, they also write Dark (ink) and Light
// (paper) screenshots there for the visual audit.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const J = JSON.stringify;
const live = !!process.env.CHROME;
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : null;

// ------------------------------------------------------------------ the pages

const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const must = (hub, name, args) => {
  const r = cmd(hub, name, args);
  assert.ok(r.ok !== false && !r.error, `${name}: ${J(r).slice(0, 400)}`);
  return r;
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const PARKED = "Research the offline sync spike";
const ALONE = "Rethink the onboarding tour";
/** Far past four lines at every width: the clamp's case. */
const LONG = Array.from({ length: 12 }, (_, i) => `Move the ${["ledger", "invoice", "payout", "refund"][i % 4]} exports to the new storage layout, step ${i + 1}`).join(", then ");
const ROUTINE = "Offline spike notes";
/** Parked names whose last word is hard to hold the chip to: Arabic with its marks (WebKit), and the longest one held. */
const EDGES = ["تحسين الأداء العام؟", "تحسين الأداء (العام)", "Plan the internationalization"];

/** The lean seed's project with one outcome parked (and a task under it), and a project whose only outcome is parked. */
function seed(app) {
  const base = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
  assert.ok(base, "the lean seed's outcome");
  const project = base.project;
  const wake = Date.now() + 7 * 24 * 3600_000;
  const mk = (title, p) => (must(app.hub, "outcome.create", { project: p, title }), rows(app.hub, "outcome").find((o) => o.title === title).id);
  const parked = mk(PARKED, project);
  must(app.hub, "item.file", { project, outcome: parked, title: "Measure the cold start", closes_on: { kind: "manual" } });
  must(app.hub, "outcome.park", { outcome: parked, wake });
  const laterOnly = madeId(must(app.hub, "project.create", { name: "Later only" }));
  assert.ok(laterOnly, "a second project");
  const alone = mk(ALONE, laterOnly);
  must(app.hub, "outcome.park", { outcome: alone, wake });
  const longOnly = madeId(must(app.hub, "project.create", { name: "Long names" }));
  must(app.hub, "outcome.park", { outcome: mk(LONG, longOnly), wake });
  // A routine that files its tasks in the parked outcome, and one that files them in an open one.
  const wakes = (name, outcome, p = project) => must(app.hub, "routine.create", { scope: { kind: "project", project: p }, name, when: { kind: "manual" }, does: { kind: "turn", text: "Note what changed.", to: { kind: "new_task", outcome } }, settings: { ends: { kind: "never" } } });
  wakes(ROUTINE, parked);
  wakes("Companion notes", base.id);
  const edgeOnly = madeId(must(app.hub, "project.create", { name: "Edge names" }));
  EDGES.forEach((title, i) => {
    const outcome = mk(title, edgeOnly);
    must(app.hub, "outcome.park", { outcome, wake });
    wakes(`Edge ${i}`, outcome, edgeOnly);
  });
  const routine = (name) => rows(app.hub, "routine").find((r) => r.name === name).id;
  // Open and later both, the seed's own parked one with them.
  const listed = rows(app.hub, "outcome").filter((o) => o.project === project && !o.parent && (o.state === "open" || o.state === "later")).length;
  return { project, parked, laterOnly, alone, longOnly, listed, later: routine(ROUTINE), open: routine("Companion notes"), edgeOnly, edges: EDGES.map((_, i) => routine(`Edge ${i}`)) };
}

async function at(app, { width, height, finger, mode }) {
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}

async function shot(app, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  // Let the fonts and any settle animation land before the picture.
  await app.run(`document.fonts.ready.then(() => new Promise((r) => setTimeout(r, 400))).then(() => true)`);
  const { data } = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
}

/** Past the first page of outcomes, Show more until the row is in the list. */
const reveal = (app, li) => app.run(`(async () => { for (let i = 0; i < 8 && !(${li}); i++) { const m = document.querySelector('.col ol.ord > li.og-pg > .row[data-more-toggle=expand]'); if (!m) break; m.click(); await new Promise((r) => setTimeout(r, 60)); } return true; })()`);

const LATER_LI = (title) => `[...document.querySelectorAll('.col ol.ord > li.og-later')].find((li) => li.querySelector('.row .one')?.textContent === ${J(title)})`;

/** The sidebar's Outcomes list as drawn: each row's kind, tag, the edges of its words and end mark, and its copy. */
const sidebar = `(() => {
  const sec = document.querySelector('.col section[aria-label="Outcomes"]');
  if (!sec) return null;
  const hit = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 0.5 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0.5;
  const list = [...sec.querySelectorAll('ol.ord > li.og')].map((li) => {
    const row = li.querySelector(':scope > .row'), one = row.querySelector('.one');
    const words = document.createRange(); words.selectNodeContents(one);
    const w = words.getClientRects()[0] ?? one.getBoundingClientRect();
    const end = li.querySelector(':scope > .ogh .og-n, :scope > .og-tag');
    const e = end?.getBoundingClientRect();
    const cp = li.querySelector(':scope > .cpr'), c = cp?.getBoundingClientRect();
    const shownCopy = !!cp && getComputedStyle(cp).opacity !== '0' && c.width > 0;
    return {
      later: li.classList.contains('og-later'),
      title: one.textContent,
      tag: li.querySelector(':scope > .og-tag')?.textContent ?? null,
      start: Math.round(w.left),
      endRight: e ? Math.round(e.right - (end.classList.contains('og-tag') ? parseFloat(getComputedStyle(end).paddingRight) : 0)) : null,
      endMid: e ? Math.round(e.top + e.height / 2 - li.getBoundingClientRect().top) : null,
      endH: e ? Math.round(end.classList.contains('og-tag') ? e.height : li.querySelector(':scope > .ogh').getBoundingClientRect().height) : null,
      firstMid: Math.round(w.top + w.height / 2 - li.getBoundingClientRect().top),
      rowH: Math.round(row.getBoundingClientRect().height),
      current: row.getAttribute('aria-current'),
      // Clear of "Later" (or the rank) always; of the title's words where a finger keeps room for it (a mouse's hover
      // shows it over a row's trailing words, as every sidebar row's actions do).
      copyClear: !shownCopy || !hit(c, e),
      copyOffTitle: !shownCopy || !hit(c, w),
      copyShown: shownCopy,
    };
  });
  return {
    count: sec.querySelector('.cl-h .cl-count')?.textContent ?? null,
    stub: [...sec.querySelectorAll('ol.ord > li > .row .one')].some((o) => /^Later \\d+$/.test(o.textContent.trim())),
    list,
  };
})()`;

/** Every ranked row and every later row share one start edge for their words and one end edge for rank and tag. */
function aligned(sb, where) {
  const later = sb.list.filter((r) => r.later);
  const ranked = sb.list.filter((r) => !r.later);
  assert.ok(later.length >= 1, `a Later row in the list: ${J(sb)} ${where}`);
  for (const r of later) {
    assert.equal(r.tag, "Later", where);
    if (ranked.length) {
      assert.ok(Math.abs(r.start - ranked[0].start) <= 1, `one start edge for the words: ${J(r)} vs ${J(ranked[0])} ${where}`);
      assert.ok(Math.abs(r.endRight - ranked[0].endRight) <= 1, `"Later" ends on the ranks' edge: ${J(r)} vs ${J(ranked[0])} ${where}`);
      assert.ok(Math.abs(r.endMid - ranked[0].endMid) <= 1, `"Later" on the ranks' line: ${J(r)} vs ${J(ranked[0])} ${where}`);
    }
    assert.ok(Math.abs(r.endMid - r.firstMid) <= 3, `"Later" on its title's first line: ${J(r)} ${where}`);
    assert.equal(r.copyClear, true, `Copy ID clear of "Later": ${J(r)} ${where}`);
  }
  // The later ones come after every ranked one.
  const first = sb.list.findIndex((r) => r.later);
  assert.ok(sb.list.slice(first).every((r) => r.later), `the ranked first, then Later: ${J(sb.list.map((r) => r.later))} ${where}`);
}

/** The project page's outcomes: each row's tag, where its count stands, and its height. */
const ledger = `[...document.querySelectorAll('.main .gl-ro > .gl-oc')].map((b) => ({
  name: b.querySelector('.gl-t').textContent,
  tag: b.querySelector('.gl-tag')?.textContent ?? null,
  count: b.querySelector('.gl-of') ? Math.round(b.querySelector('.gl-of').getBoundingClientRect().left) : null,
  h: Math.round(b.getBoundingClientRect().height),
}))`;

function ledgerHolds(pl, title, where, coarse) {
  const r = pl.find((x) => x.name === title);
  assert.ok(r, `${title} on the project page: ${J(pl)} ${where}`);
  assert.equal(r.tag, "Later", where);
  // One with nothing open says no count.
  const counts = pl.map((x) => x.count).filter((c) => c !== null);
  assert.ok(counts.every((c) => Math.abs(c - counts[0]) <= 1), `the counts in one column: ${J(pl)} ${where}`);
  if (coarse) assert.ok(pl.every((x) => x.h >= 44), `44px rows: ${J(pl)} ${where}`);
  const first = pl.findIndex((x) => x.tag === "Later");
  assert.ok(pl.slice(0, first).every((x) => x.tag === null), `the ranked first: ${J(pl)} ${where}`);
}

/** The routine's "Goes to" as drawn: its words, its Later chip, and where the chip stands by them. */
const GOES = `(() => {
  const row = [...document.querySelectorAll('.main .rt-pg .u-facts > div')].find((d) => d.querySelector('dt')?.textContent === 'Goes to');
  if (!row) return null;
  const dd = row.querySelector('dd'), chip = dd.querySelector('.rt-tag');
  const words = document.createRange(); words.selectNodeContents(dd.querySelector('span'));
  const text = [...words.getClientRects()].filter((r) => r.width > 1)[0];
  const c = chip?.getBoundingClientRect(), cs = chip && getComputedStyle(chip), m = document.querySelector('.main .rt-pg').getBoundingClientRect();
  return {
    says: dd.textContent, tag: chip?.textContent ?? null, title: document.querySelector('.main .rt-pg .u-bar-t')?.textContent.trim(),
    round: chip ? parseFloat(cs.borderTopLeftRadius) >= c.height / 2 : null, border: chip ? cs.borderTopWidth : null,
    inside: chip ? c.left >= m.left && c.right <= m.right : null,
    // The label and the value's first line on one line: the chip pushes neither.
    level: Math.abs((row.querySelector('dt').getBoundingClientRect().top) - (text.top)) <= 4,
  };
})()`;
/**
 * The value narrowed 3px at a time, from its own width to 160: at each, the chip stands beside the value's last word (never
 * at the start of a line by itself) and the value is whole 20px lines (the chip adds no height). `bad`: the widths that fail.
 */
const HELD = `(() => {
  const dd = [...document.querySelectorAll('.main .rt-pg .u-facts > div')].find((d) => d.querySelector('dt')?.textContent === 'Goes to').querySelector('dd');
  const chip = dd.querySelector('.rt-tag'), word = [...chip.parentElement.childNodes].find((n) => n.nodeType === 3 && n.data.trim());
  const range = document.createRange(); range.selectNodeContents(word);
  const bad = []; let lines = 0;
  for (let w = Math.floor(dd.getBoundingClientRect().width); w >= 160; w -= 3) {
    dd.style.width = w + 'px';
    const r = range.getClientRects(), c = chip.getBoundingClientRect(), n = dd.getBoundingClientRect().height / 20;
    const beside = r.length === 1 && r[0].top < c.bottom && r[0].bottom > c.top && r[0].right <= c.left && c.left - r[0].right <= 12;
    if (!beside || Math.abs(n - Math.round(n)) > 0.01) bad.push({ w, n, beside });
    lines = Math.max(lines, Math.round(n));
  }
  dd.style.width = '';
  return { bad, wrapped: lines > 1 };
})()`;
/**
 * The page's pane narrowed 4px at a time, from its own width to 320 (the least a desktop's main pane goes). `over`: the
 * widths where the chip leaves the value or the value scrolls sideways. `loose`: those where the chip is not on its last
 * word's line, though the word is held (a phone, or a desktop pane of 400 and more).
 */
const PANE = `(() => {
  const pane = document.querySelector('.main .rt-pane');
  const dd = [...pane.querySelectorAll('.rt-pg .u-facts > div')].find((d) => d.querySelector('dt')?.textContent === 'Goes to').querySelector('dd');
  const chip = dd.querySelector('.rt-tag'), word = [...chip.parentElement.childNodes].find((n) => n.nodeType === 3 && n.data.trim());
  const range = document.createRange(); range.selectNodeContents(word);
  const phone = document.documentElement.dataset.uAt === 'phone', was = pane.style.cssText;
  const over = [], loose = []; let least = Infinity;
  for (let w = Math.floor(pane.getBoundingClientRect().width); w >= 320; w -= 4) {
    pane.style.cssText = was + ';box-sizing:border-box;flex:none;min-width:0;width:' + w + 'px;max-width:' + w + 'px';
    const v = dd.getBoundingClientRect(), c = chip.getBoundingClientRect();
    least = Math.min(least, Math.round(pane.getBoundingClientRect().width));
    if (c.right > v.right + 0.5 || c.left < v.left - 0.5 || dd.scrollWidth > dd.clientWidth + 1) over.push(w);
    if ((phone || w >= 400) && ![...range.getClientRects()].every((r) => r.top < c.bottom && r.bottom > c.top)) loose.push(w);
  }
  pane.style.cssText = was;
  return { word: word.data, over, loose, narrow: least < 324 };
})()`;
async function goesTo(app, s, where, name) {
  const open = async (id, title, project = s.project) => {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(id)} } })`);
    await app.until(`document.querySelector('.main .rt-pg .u-bar-t')?.textContent.trim() === ${J(title)} && !!document.querySelector('.main .rt-pg .rt-tabs')`, 15_000);
    // A pane with no room for both shows its runs first: where a run goes is under Setup.
    await app.run(`(() => { const b = [...document.querySelectorAll('.main .rt-pg .rt-tabs button')].find((x) => x.getClientRects().length && x.textContent.trim() === 'Setup'); b?.click(); return true; })()`);
    await app.until(`!!(${GOES})`, 15_000);
  };
  await open(s.open, "Companion notes");
  assert.equal((await app.run(GOES)).tag, null, `an open outcome says no Later ${where}`);
  for (const [i, word] of ["العام؟", "(العام)", "internationalization"].entries()) {
    await open(s.edges[i], `Edge ${i}`, s.edgeOnly);
    await app.until(`${GOES}?.tag === "Later"`, 10_000);
    assert.deepEqual(await app.run(PANE), { word, over: [], loose: [], narrow: true }, `Later inside the value, with its last word ${where}`);
  }
  await open(s.later, ROUTINE);
  await app.until(`${GOES}?.tag === "Later"`, 10_000);
  const g = await app.run(GOES);
  assert.deepEqual({ ...g, title: undefined }, { says: `A new task in ${PARKED},  Later`, tag: "Later", round: true, border: "0px", inside: true, level: true, title: undefined }, `${J(g)} ${where}`);
  assert.deepEqual(await app.run(HELD), { bad: [], wrapped: true }, `Later stays with the last word, on whole lines, however narrow ${where}`);
  await app.run(`document.querySelector('.main .rt-pg .rt-tag').scrollIntoView({ block: 'center' }), true`);
  await shot(app, name);
}

/** A Later name past four lines: cut at the fourth, its tag on the first line, clear of it (the clamp in a flex row). */
async function clamped(app, s, where, name) {
  await app.run(`__pill.go({ project: ${J(s.longOnly)}, screen: { kind: "none" } })`);
  await app.until(`(document.querySelector('.main .gl-ro .gl-t')?.textContent ?? '').startsWith('Move the ledger') && !!document.querySelector('.main .gl-ro .gl-tag')`, 20_000);
  const c = await app.run(`(() => {
    const on = document.querySelector('.main .gl-ro .gl-on'), t = on.querySelector('.gl-t'), g = on.querySelector('.gl-tag');
    const r = t.getBoundingClientRect(), k = g.getBoundingClientRect(), lh = parseFloat(getComputedStyle(t).lineHeight);
    return { lines: r.height / lh, cut: t.scrollHeight > t.clientHeight + 1, clear: k.left >= r.right - 0.5, first: Math.abs(k.top - r.top) <= 4, wide: on.scrollWidth <= on.clientWidth + 1 };
  })()`);
  assert.deepEqual(c, { lines: 4, cut: true, clear: true, first: true, wide: true }, where);
  await shot(app, name);
}

const NO_FOLD = `document.querySelectorAll('.main .gl .fold, #pj-later').length`;
const opened = (id, title) => `location.hash.includes(${J(id)}) && [...document.querySelectorAll('.main h1')].some((h) => h.textContent === ${J(title)})`;

for (const mode of ["ink", "paper"]) {
  test(`tablet (834x1194, coarse, ${mode}): 44px Later rows, no row Copy ID (the Outcome's page copies), a tap opens it`, { skip: !live && "CHROME is not set" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width: 834, height: 1194, signal: t.signal });
    try {
      const s = seed(app);
      await at(app, { width: 834, height: 1194, finger: true, mode });
      assert.equal(await app.run(`matchMedia('(any-hover: none)').matches`), true, "a finger");
      await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "none" } })`);
      await app.until(`!!document.querySelector('.col ol.ord > li.og') && !!document.querySelector('.main .gl-ro .gl-tag')`, 20_000);
      await reveal(app, LATER_LI(PARKED));
      await app.until(`!!(${LATER_LI(PARKED)})`, 5_000);
      const sb = await app.run(sidebar);
      assert.equal(sb.stub, false);
      assert.equal(sb.count, String(s.listed));
      aligned(sb, `tablet ${mode}`);
      const row = sb.list.find((r) => r.title === PARKED);
      assert.ok(row.rowH >= 44 && row.endH === 44, `a finger's 44px: ${J(row)}`);
      assert.ok(sb.list.every((r) => !r.copyShown), `no row Copy ID on a finger (the Outcome's header and More copy): ${J(sb.list.filter((r) => r.copyShown))}`);
      ledgerHolds(await app.run(ledger), PARKED, `tablet ${mode}`, true);
      await shot(app, `tablet-834-${mode}-project-mixed`);
      const p = await app.run(`(() => { const r = (${LATER_LI(PARKED)}).querySelector('.row').getBoundingClientRect(); return { x: r.left + 40, y: r.top + r.height / 2 }; })()`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y, id: 1 }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await app.until(opened(s.parked, PARKED), 15_000);
      await shot(app, `tablet-834-${mode}-later-outcome-open`);
      await goesTo(app, s, `tablet ${mode}`, `tablet-834-${mode}-routine-later`);
      await clamped(app, s, `tablet ${mode}`, `tablet-834-${mode}-long-later`);
    } finally {
      await app.close();
    }
  });

  test(`phone (390x844, coarse, ${mode}): the drawer lists Later inline and a tap opens its outcome`, { skip: !live && "CHROME is not set" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width: 390, height: 844, signal: t.signal });
    try {
      const s = seed(app);
      await at(app, { width: 390, height: 844, finger: true, mode });
      // The project's own screen, then its Back: the drawer, the project's sidebar, over it.
      await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "none" } })`);
      // A phone's project screen is its sidebar, the drawer: up already, or its screen's Back brings it.
      const BACK = `document.querySelector('.main .pgh button[aria-label^="Back"]')`;
      await app.until(`!!document.querySelector('.app.side .col ol.ord > li.og') || !!${BACK}`, 20_000);
      await app.run(`(document.querySelector('.app.side') || ${BACK}.click(), true)`);
      await app.until(`!!document.querySelector('.app.side') && !!document.querySelector('.col ol.ord > li.og')`, 15_000);
      await reveal(app, LATER_LI(PARKED));
      await app.until(`!!(${LATER_LI(PARKED)})`, 5_000);
      await app.run(`(${LATER_LI(PARKED)}).scrollIntoView({ block: 'center' }), true`);
      const sb = await app.run(sidebar);
      assert.equal(sb.stub, false);
      assert.equal(sb.count, String(s.listed));
      aligned(sb, `phone ${mode}`);
      const row = sb.list.find((r) => r.title === PARKED);
      assert.ok(row.rowH >= 44 && row.endH === 44, `a finger's 44px: ${J(row)}`);
      await shot(app, `phone-390-${mode}-drawer`);
      // A real tap on the row (the old "Later N" row did nothing here): the outcome opens and the drawer goes.
      // Only once the row is still (the drawer's slide and the scroll done) and is what lies under the finger: a tap
      // on a row still moving lands beside it or reads as a scroll.
      const POINT = `(() => { const li = ${LATER_LI(PARKED)}; const r = li.querySelector('.row').getBoundingClientRect(); const x = Math.round(r.left + 40), y = Math.round(r.top + r.height / 2); return { x, y, on: li.contains(document.elementFromPoint(x, y)) }; })()`;
      let p = await app.run(POINT);
      for (let still = 0, end = Date.now() + 5_000; still < 3 && Date.now() < end; ) {
        await new Promise((r) => setTimeout(r, 100));
        const q = await app.run(POINT);
        still = q.x === p.x && q.y === p.y && q.on ? still + 1 : 0;
        p = q;
      }
      assert.ok(p.on, `the Later row is under the finger before the tap: ${J(p)}`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y, id: 1 }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await app.until(`${opened(s.parked, PARKED)} && !document.querySelector('.app.side')`, 15_000).catch(async (e) => {
        const at = await app.run(`({ hash: location.hash, h1: [...document.querySelectorAll('.main h1')].map((h) => h.textContent), side: !!document.querySelector('.app.side') })`).catch(() => null);
        throw new Error(`${e.message}; after the tap at ${J(p)}: ${J(at)}`);
      });
      await shot(app, `phone-390-${mode}-later-outcome-open`);
      await goesTo(app, s, `phone ${mode}`, `phone-390-${mode}-routine-later`);
    } finally {
      await app.close();
    }
  });
}

// The desktop's runs, a mouse that hovers. `at` loads the page afresh (`?mode=` for Dark too): a hash-only move to the
// same page kept the pointer touch emulation had just been turned off from, with no hover.
for (const mode of ["ink", "paper"]) {
  test(`desktop (1440x900, mouse, ${mode}): Later inline in the sidebar and on the project page; a click opens it`, { skip: !live && "CHROME is not set" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
    try {
      const s = seed(app);
      await at(app, { width: 1440, height: 900, finger: false, mode });
      assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), true, "a mouse");
      await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "none" } })`);
      await app.until(`!!document.querySelector('.col ol.ord > li.og') && !!document.querySelector('.main .gl-ro .gl-tag')`, 20_000);
      await reveal(app, LATER_LI(PARKED));
      await app.until(`!!(${LATER_LI(PARKED)})`, 5_000);
      const sb = await app.run(sidebar);
      assert.equal(sb.stub, false, "no Later N row");
      assert.equal(sb.count, String(s.listed), `the head counts open and later: ${J(sb)}`);
      aligned(sb, `desktop ${mode}`);
      assert.equal(await app.run(NO_FOLD), 0, "no Later fold");
      ledgerHolds(await app.run(ledger), PARKED, `desktop ${mode}`, false);
      await shot(app, `desktop-1440-${mode}-project-mixed`);
      // Hovered, its Copy ID shows beside "Later", never on it.
      const box = await app.run(`(() => { const r = (${LATER_LI(PARKED)}).getBoundingClientRect(); return { x: r.left + 40, y: r.top + 12 }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: box.x, y: box.y });
      await app.until(`getComputedStyle((${LATER_LI(PARKED)}).querySelector('.cpr')).opacity === '1'`, 5_000);
      const hovered = (await app.run(sidebar)).list.find((r) => r.title === PARKED);
      assert.ok(hovered.copyShown && hovered.copyClear, `Copy ID beside Later on hover: ${J(hovered)}`);
      // A click opens the outcome, and its row is the current one.
      await app.run(`(${LATER_LI(PARKED)}).querySelector('.row').click()`);
      await app.until(opened(s.parked, PARKED), 15_000);
      await app.until(`(${LATER_LI(PARKED)})?.querySelector('.row')?.getAttribute('aria-current') === 'true'`, 5_000);
      await shot(app, `desktop-1440-${mode}-later-outcome-open`);
      // A project with only Later: its outcome in the list and on the page, the head counting it.
      await app.run(`__pill.go({ project: ${J(s.laterOnly)}, screen: { kind: "none" } })`);
      await app.until(`!!(${LATER_LI(ALONE)}) && !!document.querySelector('.main .gl-ro .gl-tag')`, 20_000);
      const only = await app.run(sidebar);
      assert.equal(only.count, "1");
      assert.deepEqual(only.list.map((r) => [r.later, r.tag]), [[true, "Later"]], J(only));
      aligned(only, `desktop ${mode} Later only`);
      ledgerHolds(await app.run(ledger), ALONE, `desktop ${mode} Later only`, false);
      await shot(app, `desktop-1440-${mode}-project-later-only`);
      await goesTo(app, s, `desktop ${mode}`, `desktop-1440-${mode}-routine-later`);
      await clamped(app, s, `desktop ${mode}`, `desktop-1440-${mode}-long-later`);
    } finally {
      await app.close();
    }
  });

}
