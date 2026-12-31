// Right to left, in a headless Chrome (waves/active #28179, #32989): the sidebar's icons never over its words, and the
// phone's Where new runs start chevron never over its choice, whether a `dir` attribute or the page's CSS `direction`
// turns the page (`:dir()` sees only the first). Left to right is held too, as the probe's own control.
//
// The sidebar's probe: every icon (an `svg`, a row's mark, its time, a rank's grip) against every visible word in the
// sidebar's header, rail and column, each box cut to what its scrollers, clips and ellipses let show, so a long title
// cut short under its end zone is never read as drawn under a mark, nor a row's actions hidden in a 1px clip as shown.
//
// It needs a browser and a hub (CHROME, target/release/pill-hub), so CI's browser-free run leaves it to `npm test`.
// UUX_RTL_SHOTS=<folder> also keeps a picture of each frame, mode and direction (UI Quality Gate, layer 2).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const SHOTS = process.env.UUX_RTL_SHOTS || null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

const COARSE = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];
// A mouse, said rather than left to headless Chrome (which may say none hovers, so a row's actions would be hidden as
// on a touch screen, by a 1px clip).
const FINE = [
  { name: "hover", value: "hover" },
  { name: "pointer", value: "fine" },
  { name: "any-hover", value: "hover" },
  { name: "any-pointer", value: "fine" },
];
const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];
/** Left to right (the control), then right to left by a `dir` attribute and by the page's CSS `direction` alone. */
const WAYS = {
  ltr: [`true`, `true`],
  attr: [`document.documentElement.dir = 'rtl'; true`, `document.documentElement.removeAttribute('dir'); true`],
  css: [`document.documentElement.style.direction = 'rtl'; true`, `document.documentElement.style.removeProperty('direction'); true`],
};

async function at(app, v, mode) {
  await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: v.finger ? COARSE : FINE });
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: v.width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

async function shot(app, name) {
  if (!SHOTS) return;
  await wait(300);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
  console.log(`shot ${name}`);
}

/** In the page: each icon of the sidebar drawn over a visible word of it, said as `icon × "words"`; none is []. */
const SIDEBAR_OVERLAPS = `(() => {
  const roots = [...document.querySelectorAll('.app > :is(.sh, .col, .rail, .sft), .rail')].filter((r, i, a) => a.indexOf(r) === i && r.getClientRects().length);
  const seen = (el) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true });
  const cut = (r, el, root) => {
    let x0 = r.left, x1 = r.right, y0 = r.top, y1 = r.bottom;
    for (let a = el; a && a !== document.documentElement; a = a.parentElement) {
      const cs = getComputedStyle(a);
      if (cs.overflowX !== 'visible' || cs.overflowY !== 'visible' || cs.clipPath !== 'none' || cs.textOverflow === 'ellipsis') {
        const b = a.getBoundingClientRect();
        const bl = b.left + parseFloat(cs.borderLeftWidth) + (cs.textOverflow === 'ellipsis' ? parseFloat(cs.paddingLeft) : 0);
        const br = b.right - parseFloat(cs.borderRightWidth) - (cs.textOverflow === 'ellipsis' ? parseFloat(cs.paddingRight) : 0);
        x0 = Math.max(x0, bl); x1 = Math.min(x1, br); y0 = Math.max(y0, b.top); y1 = Math.min(y1, b.bottom);
      }
      if (a === root) break;
    }
    return x1 - x0 > 1 && y1 - y0 > 1 ? { l: x0, r: x1, t: y0, b: y1 } : null;
  };
  const name = (el) => {
    const row = el.closest('li, button, a, header, h3, h4');
    const what = el.tagName.toLowerCase() === 'svg' ? 'svg' + (el.querySelector('use')?.getAttribute('href') ?? '') : el.tagName.toLowerCase() + '.' + [...el.classList].join('.');
    const where = row ? (row.getAttribute('aria-label') || row.textContent.trim()).replace(/\\s+/g, ' ').slice(0, 40) : '';
    return what + ' in "' + where + '"';
  };
  const bad = [];
  for (const root of roots) {
    const icons = [...root.querySelectorAll('svg, .mk, .tr-at, .wk, .ogh, .nda')].filter((el) => seen(el) && !el.closest('.sr') && !(el.tagName.toLowerCase() === 'svg' && el.parentElement.closest('svg')));
    const words = [];
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let t = walk.nextNode(); t; t = walk.nextNode()) {
      const s = t.textContent, from = s.search(/\\S/);
      const p = t.parentElement;
      if (from < 0 || !p || !seen(p) || p.closest('.sr, svg, [hidden]')) continue;
      const pr = p.getBoundingClientRect();
      if (pr.width <= 1 || pr.height <= 1) continue;
      const to = s.length - (s.length - s.trimEnd().length);
      const rg = document.createRange();
      rg.setStart(t, from); rg.setEnd(t, to);
      for (const r of rg.getClientRects()) {
        const c = cut(r, p, root);
        if (c) words.push({ node: t, el: p, c, text: s.trim().slice(0, 30) });
      }
    }
    for (const ic of icons) {
      // An icon too is only what its scrollers and clips let show (a row's actions a screen reader keeps in a 1px clip).
      const r = cut(ic.getBoundingClientRect(), ic, root);
      if (!r) continue;
      for (const w of words) {
        if (ic.contains(w.node)) continue;
        const x = Math.min(r.r, w.c.r) - Math.max(r.l, w.c.l), y = Math.min(r.b, w.c.b) - Math.max(r.t, w.c.t);
        if (x > 1 && y > 1) bad.push(name(ic) + ' × "' + w.text + '" (' + Math.round(r.l) + '..' + Math.round(r.r) + ' over ' + Math.round(w.c.l) + '..' + Math.round(w.c.r) + ')');
      }
    }
  }
  // A nav row's count (Inbox, Routines, Wiki) stands at its row's end, apart from its name, whichever way it reads.
  for (const row of document.querySelectorAll('.app > .col > ul > li > .row')) {
    const one = row.querySelector(':scope > .one'), n = row.querySelector(':scope > :is(.rc, .np)');
    if (!one || !n || !seen(n) || !one.textContent.trim()) continue;
    const rg = document.createRange();
    rg.selectNodeContents(one);
    const w = rg.getBoundingClientRect(), c = n.getBoundingClientRect(), r = row.getBoundingClientRect();
    const rtl = getComputedStyle(row).direction === 'rtl';
    const gap = rtl ? w.left - c.right : c.left - w.right;
    const fromEnd = rtl ? c.left - r.left : r.right - c.right;
    if (gap < 8 || fromEnd > 24) bad.push('count of "' + one.textContent.trim() + '": ' + Math.round(gap) + 'px from its name, ' + Math.round(fromEnd) + 'px from the end of its row');
  }
  return [...new Set(bad)];
})()`;

/** In the page: the phone's Where new runs start: its chevron in its row and clear of its words, whichever way it reads.
 *  A row ends where its chevron's ink does (settings2.css, "where a row ends"): the 14px box is let 3.1px past the row
 *  (places2.css), as `i-down` draws short of it. So the row's end is held to the ink, its shape's box and half its
 *  stroke; the words, to the whole box. */
const PDEF_CHEVRON = `(() => {
  const s = document.querySelector('#pl-def .pdefs .sel.pd-sel');
  if (!s) return ['no picker'];
  const ic = s.querySelector(':scope > .ic'), v = s.querySelector(':scope > .sel-v');
  if (!ic || !v || !v.getClientRects().length) return ['no chevron or words: ' + !!ic + ' ' + !!v];
  const r = s.getBoundingClientRect(), ir = ic.getBoundingClientRect(), vr = v.getBoundingClientRect(), vs = getComputedStyle(v);
  const from = vr.left + parseFloat(vs.paddingLeft), to = vr.right - parseFloat(vs.paddingRight);
  const u = ic.querySelector('use'), b = u.getBBox(), m = u.getScreenCTM(), half = (m.a * (parseFloat(getComputedStyle(ic).strokeWidth) || 0)) / 2;
  const ink = { left: m.a * b.x + m.e - half, right: m.a * (b.x + b.width) + m.e + half };
  const bad = [];
  if (!(b.width > 0)) return ['the chevron draws nothing'];
  if (ink.left < r.left - 0.5 || ink.right > r.right + 0.5) bad.push('chevron ' + ink.left.toFixed(1) + '..' + ink.right.toFixed(1) + ' outside its row ' + Math.round(r.left) + '..' + Math.round(r.right));
  if (ir.left < to - 0.5 && ir.right > from + 0.5) bad.push('chevron ' + Math.round(ir.left) + '..' + Math.round(ir.right) + ' over the words ' + Math.round(from) + '..' + Math.round(to));
  const rtl = getComputedStyle(s).direction === 'rtl';
  // At the row's end, by the way it reads: the right end left to right, the left end right to left.
  if (rtl ? ink.left > r.left + 0.5 : ink.right < r.right - 0.5) bad.push((rtl ? 'rtl' : 'ltr') + ': chevron ' + ink.left.toFixed(1) + '..' + ink.right.toFixed(1) + ' not at the row\\'s end ' + Math.round(r.left) + '..' + Math.round(r.right));
  return bad;
})()`;

test("right to left, by `dir` and by CSS `direction`: the sidebar's icons never over its words, at Home and in a project, every frame, Dark and Light (#28179)", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const failures = [];
    for (const v of VIEWS) {
      for (const m of MODES) {
        await at(app, v, m.mode);
        for (const [where, go] of [
          ["home", `__pill.go({ project: null, screen: { kind: "none" } }); true`],
          ["roles", `location.hash = ${J(`#/p/${encodeURIComponent(project)}/roles`)}; true`],
        ]) {
          step(`${v.name} ${m.name} ${where}`);
          await app.run(go);
          await app.until(`!!document.querySelector('.app > .col')?.getClientRects().length || !!document.querySelector('.rail')`, 20_000).catch(() => {});
          await wait(500);
          for (const [way, [on, off]] of Object.entries(WAYS)) {
            await app.run(on);
            await wait(250);
            const dir = await app.run(`getComputedStyle(document.querySelector('.app') ?? document.body).direction`);
            assert.equal(dir, way === "ltr" ? "ltr" : "rtl", `${v.name}: ${way} took`);
            const bad = await app.run(SIDEBAR_OVERLAPS);
            if (bad.length) failures.push(`${v.name} ${m.name} ${where} ${way}:\n    ${bad.join("\n    ")}`);
            await shot(app, `sidebar-${where}-${v.name}-${m.name}-${way}`);
            await app.run(off);
          }
        }
      }
    }
    assert.deepEqual(failures, [], `icons over words:\n${failures.join("\n")}`);
  } finally {
    await app.close();
  }
});

/** In the page: a select's drawn words (`.sel-v`, under a finger) start at its start edge, by the way it reads, never
 *  flush against the far side's chevron: a native select resets its own words to `start`, the span inherits the
 *  board's `.scr` alignment unless it says `start` itself (#36738, itm_01MAA59Z). */
const SELV_START = (sel) => `(() => {
  const s = document.querySelector(${J(sel)});
  if (!s) return ['no select'];
  const v = s.querySelector(':scope > .sel-v'), ic = s.querySelector(':scope > .ic');
  if (!v || !v.getClientRects().length || !v.firstChild) return ['no drawn words'];
  const vs = getComputedStyle(v), vr = v.getBoundingClientRect(), ir = ic.getBoundingClientRect();
  const range = document.createRange();
  range.selectNodeContents(v);
  const t = range.getBoundingClientRect();
  const rtl = vs.direction === 'rtl', bad = [];
  if (vs.textAlign !== 'start') bad.push('text-align ' + vs.textAlign);
  // Wide enough that a wrong side shows: the words with room to spare on the pill.
  if (vr.width - t.width < 40) bad.push('pill ' + Math.round(vr.width) + ' not wider than its words ' + Math.round(t.width));
  const start = rtl ? vr.right - parseFloat(vs.paddingRight) : vr.left + parseFloat(vs.paddingLeft);
  const edge = rtl ? t.right : t.left;
  if (Math.abs(edge - start) > 2) bad.push((rtl ? 'rtl' : 'ltr') + ': words ' + Math.round(t.left) + '..' + Math.round(t.right) + ' do not start at ' + Math.round(start));
  if (ir.left < t.right && ir.right > t.left) bad.push('chevron over the words');
  return bad;
})()`;

test("right to left, by `dir` and by CSS `direction`: a phone's full-width select draws its words from its start edge, Dark and Light (#36738)", async (t) => {
  const app = await openApp({ signal: t.signal });
  const SEL = ".acx-add form.stf .sel.pd-sel";
  try {
    const phone = VIEWS.find((v) => v.name === "phone");
    for (const m of MODES) {
      await at(app, phone, m.mode);
      await app.run(`(location.hash = '#/settings/models/provider/add', true)`);
      const custom = `[...document.querySelectorAll('.acx-add li.acx-preset')].find((li) => /Any base URL/.test(li.textContent))`;
      await app.until(`!!(${custom})`, 20_000);
      await app.run(`(() => { const li = ${custom}; (li.querySelector('button, [role=button]') ?? li).click(); return true; })()`);
      await app.until(`!!document.querySelector(${J(`${SEL} > .sel-v`)})?.textContent`, 15_000);
      await app.run(`document.querySelector(${J(SEL)}).scrollIntoView({ block: 'center' }); true`);
      await wait(400);
      for (const [way, [on, off]] of Object.entries(WAYS)) {
        step(`phone ${m.name} models format ${way}`);
        await app.run(on);
        await wait(250);
        assert.equal(await app.run(`getComputedStyle(document.querySelector(${J(SEL)})).direction`), way === "ltr" ? "ltr" : "rtl", `${way} took`);
        assert.deepEqual(await app.run(SELV_START(SEL)), [], `phone ${m.name} ${way}: Models' Format`);
        await shot(app, `models-format-phone-${m.name}-${way}`);
        await app.run(off);
      }
    }
  } finally {
    await app.close();
  }
});

test("right to left, by `dir` and by CSS `direction`: the phone's Where new runs start chevron at its row's end, never over its choice, Dark and Light (places2.css)", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const phone = VIEWS.find((v) => v.name === "phone");
    for (const m of MODES) {
      await at(app, phone, m.mode);
      await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places" } })`);
      await app.until(`!!document.querySelector('#pl-def .pdefs .sel.pd-sel > .sel-v')?.textContent`, 20_000);
      await app.run(`document.querySelector('#pl-def').scrollIntoView({ block: 'center' }); true`);
      await wait(400);
      for (const [way, [on, off]] of Object.entries(WAYS)) {
        step(`phone ${m.name} places ${way}`);
        await app.run(on);
        await wait(250);
        assert.equal(await app.run(`getComputedStyle(document.querySelector('#pl-def .pdefs .sel.pd-sel')).direction`), way === "ltr" ? "ltr" : "rtl", `${way} took`);
        assert.deepEqual(await app.run(PDEF_CHEVRON), [], `phone ${m.name} ${way}: Where new runs start`);
        await shot(app, `places-pdef-phone-${m.name}-${way}`);
        await app.run(off);
      }
    }
  } finally {
    await app.close();
  }
});
