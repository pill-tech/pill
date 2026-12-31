// Unified UX Wave F (waves/active #15847), drawn and measured in a headless Chrome against a real hub: a project's
// settings page (`#/settings/projects/<project>`) at the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and
// the phone (390x844, a finger), in Dark (ink) and Light (paper). No `.sec` box anywhere on the page; Integrations 36
// below Memory and the places 36 below Integrations on the desktop's lineless canvas (32 on the phone), as every
// section of the page; each place's row flush on the ledger (on the column's start edge as `.pjr` is, no fill, no
// corners; no hairline under it on any frame; on the phone inside its list's own panel, 16 in), its switch the
// kit's; under a finger each row at least 48 tall, Try sooner and Try later each a 44 press, and a switch's 44 tap
// inside its own row; nothing wider than the window. In every view and mode the last machine on is kept on (Layer 4):
// its switch cannot be pressed, its controls take under half of the row (0.495 at most) and each takes a press at its
// centre, and its reason opens inside the window (on the phone, clear of the dock). Then, once at the desktop, the
// places still work: a switch flipped and flipped back, an order changed. Each view leaves three @2x pictures (the phone
// four) and its numbers in `notes.json` (UUX_QA_SHOTS, else /tmp/uux-qa-shots/wave-f) for the Step 3 visual audit:
// `project-settings-<view>-<dark|light>.png` (Memory, Integrations, the places, Folders and Pause, Stop and Archive; on
// the phone, whose window is too short for them all, the places on, with Memory, Integrations and the places in
// `project-settings-integrations-phone-<dark|light>.png`),
// `project-settings-top-<view>-<dark|light>.png` (the page's top) and `project-settings-kept-<view>-<dark|light>.png`
// (the kept row, its reason open). The rules read with no page are
// `uux-wave-f-project-places-static.test.mjs`'s.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const OUT = process.env.UUX_QA_SHOTS || "/tmp/uux-qa-shots/wave-f";
const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];
const notes = { wave: "F", item: "itm_01M9V4ZVA61QQRTDJMK74DKJ65", shots: [] };

/** Whether the switch `sw` (an expression) cannot be pressed now, however the library says it. */
const DISABLED = (sw) => `(${sw}.disabled || ${sw}.getAttribute('aria-disabled') === 'true' || ${sw}.hasAttribute('data-disabled'))`;
const PJC = `document.querySelector('.main .pjp .pjc')`;
const ROWS = `[...document.querySelectorAll('.main .pjp .ppl .ppu > .ppr')]`;

/** Everything measured on the page as it stands, in one go. */
const MEASURE = `(() => {
  const pjc = ${PJC};
  if (!pjc) return null;
  const r = (e) => { const b = e.getBoundingClientRect(); return { top: b.top, bottom: b.bottom, left: b.left, right: b.right, width: b.width, height: b.height }; };
  const sections = [...pjc.children].filter((e) => e.matches('section'));
  const pji = pjc.querySelector(':scope > .pji');
  const ppl = pjc.querySelector(':scope > .ppl');
  const above = pji?.previousElementSibling;
  const gap = (a, b) => (a && b ? Math.round((b.getBoundingClientRect().top - a.getBoundingClientRect().bottom) * 10) / 10 : null);
  const pjr = pjc.querySelector('.pjr');
  const coarse = matchMedia('(pointer: coarse)').matches;
  const rows = [...ppl.querySelectorAll('.ppu > .ppr')].map((li) => {
    const s = getComputedStyle(li);
    const sw = li.querySelector('[role=switch]');
    const box = r(li);
    let tap = null;
    if (sw) {
      // The switch's tap: its own box, or what its ::before lays round it.
      const b = sw.getBoundingClientRect();
      const be = getComputedStyle(sw, '::before');
      const on = be.content && be.content !== 'none' && be.position === 'absolute';
      const px = (v) => (on && v.endsWith('px') ? parseFloat(v) : 0);
      tap = { top: b.top + px(be.top), bottom: b.bottom - px(be.bottom), height: b.height - px(be.top) - px(be.bottom) };
    }
    return {
      name: li.querySelector('.ppn b')?.textContent ?? '',
      off: li.classList.contains('off'),
      left: box.left, right: box.right, height: box.height,
      paddingLeft: s.paddingLeft, paddingRight: s.paddingRight,
      background: s.backgroundColor, radius: s.borderTopLeftRadius,
      borderTop: s.borderTopWidth, borderBottom: s.borderBottomWidth, borderBottomStyle: s.borderBottomStyle,
      columns: s.gridTemplateColumns.split(' ').length,
      switchKit: !!sw && sw.classList.contains('u-switch') && !!sw.querySelector(':scope > i') && !sw.classList.contains('sw'),
      tapInRow: tap ? tap.top >= box.top - 0.5 && tap.bottom <= box.bottom + 0.5 : null,
      tapHeight: tap?.height ?? null,
      moves: [...li.querySelectorAll('.pmv .ib')].filter((b) => b.getClientRects().length).map((b) => ({ w: b.getBoundingClientRect().width, h: b.getBoundingClientRect().height })),
      nameCut: (() => { const b = li.querySelector('.ppn b'); const bs = b && getComputedStyle(b); return !!bs && (bs.textOverflow === 'ellipsis' || bs.whiteSpace === 'nowrap'); })(),
      nameWeight: getComputedStyle(li.querySelector('.ppn b')).fontWeight,
    };
  });
  // The page's own scroller, and how wide its content runs.
  let sc = pjc.parentElement;
  while (sc && sc !== document.body && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  const wide = [...document.querySelectorAll('.main .pjp *')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > innerWidth + 1 && getComputedStyle(e).position !== 'fixed' && !e.closest('[data-slot=popover-content], .tipp')).map((e) => e.className && String(e.className).slice(0, 40));
  return {
    uAt: document.documentElement.dataset.uAt, coarse, mode: document.documentElement.dataset.mode,
    secs: document.querySelectorAll('.main .pjp .sec').length,
    order: sections.map((e) => (e.classList.contains('pji') ? 'Integrations' : e.classList.contains('pjlife') ? 'life' : e.querySelector(':scope > h2, :scope > .us-sec-h > h2')?.textContent.trim() ?? '?')),
    above: above?.querySelector(':scope > h2')?.textContent.trim() ?? null,
    gapAboveIntegrations: gap(above, pji),
    gapIntegrationsPlaces: gap(pji, ppl),
    pplClass: ppl?.className ?? null,
    pplBackground: ppl ? getComputedStyle(ppl).backgroundColor : null,
    pplPadding: ppl ? getComputedStyle(ppl).padding : null,
    pplRadius: ppl ? getComputedStyle(ppl).borderTopLeftRadius : null,
    head: (() => { const h = ppl?.querySelector(':scope > h2'); if (!h) return null; const s = getComputedStyle(h); return { left: h.getBoundingClientRect().left, height: h.getBoundingClientRect().height, borderBottom: s.borderBottomWidth, font: s.fontSize + ' ' + s.fontWeight }; })(),
    pjc: r(pjc), pjr: pjr ? r(pjr) : null,
    rows,
    hScroll: document.documentElement.scrollWidth - innerWidth,
    scrollerH: sc && sc !== document.body ? sc.scrollWidth - sc.clientWidth : 0,
    wide: wide.slice(0, 5),
  };
})()`;

/** The page's scroller brought to `where`: its top, Integrations midway up the window, or the end of Pause, Stop and Archive in it. */
const scrollTo = (where) => `(() => {
  const pjc = ${PJC};
  document.activeElement?.blur?.();
  let sc = pjc.parentElement;
  while (sc && sc !== document.body && !/(auto|scroll)/.test(getComputedStyle(sc).overflowY)) sc = sc.parentElement;
  // The page's top: every scrolling box it sits in back at its start (the nearest overflow:auto box need not be the
  // one that scrolls), then its title read in the window.
  if (${J(where)} === 'top') {
    for (let e = pjc; e; e = e.parentElement) if (e.scrollTop) e.scrollTop = 0;
    document.scrollingElement && (document.scrollingElement.scrollTop = 0);
    const t = document.querySelector('.main .pjp .u-bar-t')?.getBoundingClientRect();
    const first = pjc.firstElementChild.getBoundingClientRect();
    return !!t && t.top >= 0 && t.bottom <= innerHeight && first.top >= 0 && first.top < innerHeight;
  }
  if (${J(where)} === 'integrations') {
    pjc.querySelector(':scope > .pji').scrollIntoView({ block: 'center' });
    return true;
  }
  const life = pjc.querySelector(':scope > .pjlife') ?? pjc.lastElementChild;
  life.scrollIntoView({ block: 'end' });
  // Clear of the phone's dock, when it lies over the end of the scroller.
  const dock = document.querySelector('.u-dock, .dock');
  const over = dock ? life.getBoundingClientRect().bottom - dock.getBoundingClientRect().top + 16 : 0;
  if (sc && over > 0) sc.scrollTop += over;
  return true;
})()`;

/** Which of the page's last sections are in the window now, whole or in part. */
const IN_VIEW = `(() => { const pjc = ${PJC}; const v = (e) => { const b = e?.getBoundingClientRect(); return !!b && b.bottom > 0 && b.top < innerHeight; }; return { integrations: v(pjc.querySelector(':scope > .pji')), places: v(pjc.querySelector(':scope > .ppl')), life: v(pjc.querySelector(':scope > .pjlife')), above: v(pjc.querySelector(':scope > .pji')?.previousElementSibling) }; })()`;

async function open(app, mode, project) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
  await app.until(`!!document.querySelector('.main .pjp .pjc > .pji') && ${ROWS}.length > 0`, 30_000);
  // The list fills as the places and the machines are read: measured once it holds still.
  const names = `JSON.stringify(${ROWS}.map((li) => li.querySelector('.ppn b')?.textContent ?? ''))`;
  for (let i = 0, was = ""; i < 30; i++) {
    const now = await app.run(names);
    if (now === was) break;
    was = now;
    await new Promise((r) => setTimeout(r, 400));
  }
  await new Promise((r) => setTimeout(r, 300));
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const lineOf = (name) => `${ROWS}.find((li) => li.querySelector('.ppn b').textContent === ${J(name)})`;
const switchOf = (name) => `${lineOf(name)}.querySelector('.u-switch[role=switch]')`;

/**
 * The last machine on (Layer 4): every other ordered machine switched off, one at a time, until one is left on; its
 * switch then cannot be pressed and its reason stands under the info mark. Its controls take under half of the row
 * (0.495 at most: A21's 48 in 100, of a row the phone's panel makes 32px narrower), each control that can be pressed
 * takes a press at its centre, and the reason opens inside the window (on the phone, clear of the dock). Pictured open,
 * closed again, and the machines switched back on.
 */
async function keptRow(app, view, look) {
  const ordered = await app.run(`${ROWS}.filter((li) => li.querySelector('[aria-label^="Try "]')).map((li) => ({ name: li.querySelector('.ppn b').textContent, on: li.querySelector('[role=switch]').getAttribute('aria-checked') === 'true' }))`);
  assert.ok(ordered.length > 1, `[${view.name} ${look}] machines in an order to keep one of: ${J(ordered)}`);
  const on = ordered.filter((o) => o.on);
  assert.ok(on.length >= 1, `[${view.name} ${look}] never all off: ${J(ordered)}`);
  const keep = on[0].name;
  const flipped = [];
  try {
    for (const o of on.slice(1)) {
      await app.run(`${switchOf(o.name)}.click()`);
      await app.until(`${switchOf(o.name)}.getAttribute('aria-checked') === 'false' && ${lineOf(o.name)}.classList.contains('off')`, 15_000);
      flipped.push(o.name);
    }
    const row = lineOf(keep);
    const mark = `${row}.querySelector('.inf')`;
    await app.until(`${DISABLED(switchOf(keep))} && !!${mark}`, 15_000);
    await app.run(`(document.activeElement?.blur?.(), ${row}.scrollIntoView({ block: 'center' }), true)`);
    await sleep(300);
    const geo = await app.run(`(() => {
      const li = ${row};
      const pmv = li.querySelector('.pmv');
      const r = li.getBoundingClientRect();
      const p = pmv.getBoundingClientRect();
      const hit = [...pmv.querySelectorAll('button.ib:not(:disabled), .inf')].filter((b) => b.getClientRects().length).map((b) => {
        const c = b.getBoundingClientRect();
        const at = document.elementFromPoint(c.left + c.width / 2, c.top + c.height / 2);
        return { name: b.getAttribute('aria-label'), w: Math.round(c.width * 10) / 10, h: Math.round(c.height * 10) / 10, ok: !!at && (at === b || b.contains(at)), at: at ? at.tagName + '.' + String(at.className?.baseVal ?? at.className ?? '') : null };
      });
      return { name: li.querySelector('.ppn b').textContent, rowW: r.width, rowH: r.height, pmvW: p.width, ratio: Math.round((p.width / r.width) * 1000) / 1000, inside: p.left >= r.left - 0.5 && p.right <= r.right + 0.5, hit };
    })()`);
    // 160px of a 326px row: on the phone the list's panel keeps 16px at each side.
    assert.ok(geo.ratio <= 0.495, `[${view.name} ${look}] the kept row's controls take ${geo.ratio} of the row, want under half: ${J(geo)}`);
    assert.ok(geo.inside, `[${view.name} ${look}] the kept row's controls stay in the row: ${J(geo)}`);
    assert.ok(geo.hit.some((h) => /help/i.test(h.name ?? "")), `[${view.name} ${look}] the info mark is there to press: ${J(geo.hit)}`);
    assert.ok(geo.hit.some((h) => /^Try /.test(h.name ?? "")), `[${view.name} ${look}] Try sooner or later is there to press: ${J(geo.hit)}`);
    for (const h of geo.hit) assert.ok(h.ok, `[${view.name} ${look}] "${h.name}" takes a press at its centre (${h.at} is there): ${J(geo.hit)}`);
    if (view.finger) for (const h of geo.hit.filter((x) => /^Try /.test(x.name ?? ""))) assert.ok(h.w >= 43.5 && h.h >= 43.5, `[${view.name} ${look}] "${h.name}" ${h.w}x${h.h}, want 44x44`);
    // Its reason, opened.
    await app.run(`${mark}.click()`);
    const tip = await app.until(`(() => {
      const m = ${mark};
      const id = m.getAttribute('aria-describedby');
      const t = id && document.getElementById(id);
      if (!t || !t.getClientRects().length) return null;
      const b = t.getBoundingClientRect();
      const dock = document.querySelector('.u-dock');
      const d = dock && dock.getClientRects().length ? dock.getBoundingClientRect() : null;
      return { text: t.textContent.trim(), tipp: t.classList.contains('tipp'), left: b.left, right: b.right, top: b.top, bottom: b.bottom, vw: innerWidth, vh: innerHeight, dockTop: d ? d.top : null };
    })()`, 10_000);
    assert.equal(tip.text, "One place stays on.", `[${view.name} ${look}] the reason: ${J(tip)}`);
    assert.ok(tip.tipp, `[${view.name} ${look}] the reason in a .tipp: ${J(tip)}`);
    assert.ok(tip.left >= 0 && tip.right <= tip.vw && tip.top >= 0 && tip.bottom <= tip.vh, `[${view.name} ${look}] the reason inside the window: ${J(tip)}`);
    if (view.width <= 600) assert.ok(tip.dockTop != null && tip.bottom <= tip.dockTop, `[${view.name} ${look}] the reason clear of the dock: ${J(tip)}`);
    await sleep(200);
    const file = `project-settings-kept-${view.name}-${look}.png`;
    await app.shot(join(OUT, file));
    await app.run(`${mark}.click()`);
    await app.until(`(() => { const id = ${mark}.getAttribute('aria-describedby'); const t = id && document.getElementById(id); return !t || !t.getClientRects().length; })()`, 10_000);
    return { kept: keep, switchedOff: flipped, file, geometry: geo, tip };
  } finally {
    // The machines switched back on, as they were.
    for (const name of flipped) {
      await app.run(`${switchOf(name)}.click()`);
      await app.until(`${switchOf(name)}.getAttribute('aria-checked') === 'true' && !${lineOf(name)}.classList.contains('off')`, 15_000);
    }
    if (flipped.length) await app.until(`!(${DISABLED(switchOf(keep))})`, 15_000);
  }
}

/** What is wrong with the page as measured, in words. */
function faults(m, view) {
  const bad = [];
  const near = (v, want, tol = 1.5) => v != null && Math.abs(v - want) <= tol;
  if (m.secs !== 0) bad.push(`${m.secs} .sec box(es) on the page`);
  if (!/\bpjs2\b/.test(m.pplClass ?? "") || /\bsec\b/.test(m.pplClass ?? "")) bad.push(`places section class "${m.pplClass}"`);
  if (m.pplBackground !== "rgba(0, 0, 0, 0)" || m.pplRadius !== "0px") bad.push(`places section boxed: ${m.pplBackground} ${m.pplRadius}`);
  // Settings draw no line on any frame: 36 between sections on the desktop's canvas, 32 on the phone, whose lists are
  // each a soft panel with its rows 16 in.
  const desk = view.width > 600;
  const gapWant = desk ? 36 : 32;
  const inset = desk ? 0 : 16;
  if (!near(m.gapAboveIntegrations, gapWant)) bad.push(`${m.above} -> Integrations ${m.gapAboveIntegrations}px, want ${gapWant}`);
  if (!near(m.gapIntegrationsPlaces, gapWant)) bad.push(`Integrations -> Places ${m.gapIntegrationsPlaces}px, want ${gapWant}`);
  if (m.head && Math.abs(m.head.left - m.pjc.left) > 0.5) bad.push(`places heading starts ${m.head.left - m.pjc.left}px in`);
  for (const r of m.rows) {
    const at = `row "${r.name}"`;
    if (Math.abs(r.left - m.pjc.left - inset) > 0.5) bad.push(`${at}: starts ${r.left - m.pjc.left}px in from the column's start edge, want ${inset}`);
    if (m.pjr && Math.abs(r.left - m.pjr.left - inset) > 0.5) bad.push(`${at}: start edge ${r.left} vs .pjr ${m.pjr.left}`);
    if (Math.abs(m.pjc.right - r.right - inset) > 0.5) bad.push(`${at}: ends ${m.pjc.right - r.right}px short of the column's end edge, want ${inset}`);
    if (r.paddingLeft !== "0px" || r.paddingRight !== "0px") bad.push(`${at}: inline padding ${r.paddingLeft} ${r.paddingRight}`);
    if (r.background !== "rgba(0, 0, 0, 0)") bad.push(`${at}: fill ${r.background}`);
    if (r.radius !== "0px") bad.push(`${at}: corners ${r.radius}`);
    if (r.borderTop !== "0px") bad.push(`${at}: a hairline over it (${r.borderTop})`);
    if (r.borderBottom !== "0px") bad.push(`${at}: a hairline under it (${r.borderBottom})`);
    if (r.columns !== 2) bad.push(`${at}: ${r.columns} grid columns, want 2 (A21)`);
    if (!r.switchKit) bad.push(`${at}: not the kit's switch`);
    if (r.nameCut) bad.push(`${at}: its name is cut`);
    if (r.nameWeight !== "500") bad.push(`${at}: name weight ${r.nameWeight}`);
    if (view.finger) {
      if (r.height < 48 - 0.5) bad.push(`${at}: ${r.height}px tall under a finger, want >= 48`);
      if (r.tapInRow === false) bad.push(`${at}: its switch's tap runs past its row`);
      if (r.tapHeight != null && r.tapHeight < 44 - 0.5) bad.push(`${at}: its switch's tap is ${r.tapHeight}px, want 44`);
      for (const b of r.moves) if (b.w < 44 - 0.5 || b.h < 44 - 0.5) bad.push(`${at}: Try sooner/later ${b.w}x${b.h}, want 44x44`);
    }
  }
  if (m.hScroll > 1 || m.scrollerH > 1) bad.push(`scrolls sideways: page ${m.hScroll}px, scroller ${m.scrollerH}px`);
  if (m.wide.length) bad.push(`past the window's end: ${J(m.wide)}`);
  return bad;
}

for (const view of VIEWS) {
  test(`Wave F ${view.name} ${view.width}x${view.height}${view.finger ? " (finger)" : ""}: a project's places flat on the ledger, Integrations 32 below Memory, Dark and Light`, async (t) => {
    mkdirSync(OUT, { recursive: true });
    const app = await openApp({ width: view.width, height: view.height, hover: !view.finger, signal: t.signal });
    try {
      if (view.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const project = app.world.projects[0];
      const bad = [];
      for (const [mode, look] of MODES) {
        await open(app, mode, project);
        const m = await app.run(MEASURE);
        assert.ok(m, "the project's page is drawn");
        assert.equal(m.coarse, view.finger, "the pointer took");
        assert.equal(m.uAt, view.width <= 600 ? "phone" : "desk");
        assert.ok(m.rows.length > 0, "places to measure");
        const from = m.order.indexOf("Integrations");
        assert.ok(from > 0, `the page's order: ${J(m.order)}`);
        assert.deepEqual(m.order.slice(from).map((h) => h.replace(/^Places for .+/, "Places for <project>")), ["Integrations", "Places for <project>", "Folders", "life"], `the page's order: ${J(m.order)}`);
        const said = faults(m, view).map((f) => `[${view.name} ${look}] ${f}`);
        bad.push(...said);
        await app.run(scrollTo("end"));
        await new Promise((r) => setTimeout(r, 250));
        const file = `project-settings-${view.name}-${look}.png`;
        await app.shot(join(OUT, file));
        const inView = await app.run(IN_VIEW);
        assert.ok(inView.places && inView.life, `[${view.name} ${look}] the places and Pause, Stop and Archive in the picture: ${J(inView)}`);
        // Folders stands between the places and Pause, Stop and Archive: the phone's window no longer reaches from
        // Integrations to the page's end, so Integrations and the places under it are a picture of their own there.
        const files = [file];
        // What each picture has in view, by its file.
        const inViews = { [file]: inView };
        if (view.width > 600) assert.ok(inView.integrations, `[${view.name} ${look}] Integrations in the same picture: ${J(inView)}`);
        else {
          await app.run(scrollTo("integrations"));
          await new Promise((r) => setTimeout(r, 250));
          const own = `project-settings-integrations-${view.name}-${look}.png`;
          await app.shot(join(OUT, own));
          files.push(own);
          const there = await app.run(IN_VIEW);
          inViews[own] = there;
          assert.ok(there.integrations && there.places, `[${view.name} ${look}] Integrations and the places under it in a picture: ${J(there)}`);
        }
        assert.ok(await app.run(scrollTo("top")), `[${view.name} ${look}] the page's top: its title and first section in the window`);
        await new Promise((r) => setTimeout(r, 250));
        const top = `project-settings-top-${view.name}-${look}.png`;
        await app.shot(join(OUT, top));
        const kept = await keptRow(app, view, look);
        notes.shots.push({ view: view.name, viewport: `${view.width}x${view.height}`, pointer: view.finger ? "coarse" : "fine", mode, look, files: [...files, top, kept.file], inViews, faults: said, metrics: m, kept });
      }
      assert.deepEqual(bad, [], bad.join("\n"));

      // Once, at the desktop: the places still work as they did.
      if (!view.finger) {
        const live = {};
        const lines = await app.run(`${ROWS}.map((li) => ({ name: li.querySelector('.ppn b').textContent, on: li.querySelector('[role=switch]').getAttribute('aria-checked') === 'true', kept: ${DISABLED("li.querySelector('[role=switch]')")}, moves: !!li.querySelector('[aria-label^="Try "]') }))`);
        // A switch flipped and flipped back (one that is not the last one on).
        const free = lines.find((l) => !l.kept);
        assert.ok(free, `a switch that can be pressed: ${J(lines)}`);
        {
          const sw = `${lineOf(free.name)}.querySelector('.u-switch[role=switch]')`;
          await app.run(`${sw}.click()`);
          await app.until(`${sw}.getAttribute('aria-checked') === ${J(String(!free.on))}`, 15_000);
          await app.until(`${lineOf(free.name)}.classList.contains('off') === ${free.on}`, 15_000);
          await app.until(`!(${DISABLED(sw)})`, 15_000);
          await app.run(`${sw}.click()`);
          await app.until(`${sw}.getAttribute('aria-checked') === ${J(String(free.on))}`, 15_000);
          live.toggled = free.name;
        }
        // Tried later: the order changes.
        const ordered = lines.filter((l) => l.moves);
        assert.ok(ordered.length > 1, `machines in an order: ${J(lines)}`);
        {
          const names = `${ROWS}.filter((li) => li.querySelector('[aria-label^="Try "]')).map((li) => li.querySelector('.ppn b').textContent)`;
          const was = await app.run(names);
          await app.run(`document.querySelector(${J(`.main .pjp .ppu [aria-label="Try ${was[0]} later"]`)}).click()`);
          await app.until(`(${J(was)})[0] === (${names})[1]`, 15_000);
          live.reordered = was.slice(0, 2);
        }
        assert.ok(live.toggled, `a switch flipped and back: ${J(lines)}`);
        assert.ok(live.reordered, `an order changed: ${J(lines)}`);
        notes.live = live;
      }
    } finally {
      writeFileSync(join(OUT, "notes.json"), J(notes, null, 2));
      await app.close();
    }
  });
}
