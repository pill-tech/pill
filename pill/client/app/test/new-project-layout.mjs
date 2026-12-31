// New project's layout, read from the page (itm_01MAC1VXYFHXX1ACW7J2S0RGXX, waves/active #43105): the owner's iPad
// showed the sheet split into two cramped role columns, each pal floating under an empty cliff, its feet through the
// floor's hairline, the model's chip a solid 44 over a stepper painting 36, and six start edges. Now: two start edges
// (the rail: the icon tile and the pals; the words: the name, what it covers, each role), the two roles one under the
// other with one hairline between them, each role's model and limit on one line on the desktop and the tablet, both
// painting the same height (32 with a mouse, 36 inside a 44 under a finger), and the body never scrolling.
// Folded or open (its team is, from a press), whatever stands over the name: the capsules to choose from give up their
// height first (new-project.css).
// Used by new-project-layout.test.mjs (the checks) and new-project-clean-shots.mjs (the pictures, with WebGL pals).

export const VIEWS = [
  { view: "desktop", width: 1440, height: 900, finger: false },
  { view: "ipad-landscape", width: 1194, height: 834, finger: true },
  { view: "ipad-portrait", width: 834, height: 1194, finger: true },
  { view: "phone", width: 390, height: 844, finger: true },
];

/** Read with the four in the tests alone: a short laptop, a phone's home bar under the sheet, and a small phone. */
export const TIGHT = [
  { view: "desktop", width: 1280, height: 640, finger: false },
  { view: "phone", width: 390, height: 844, finger: true, safe: 34 },
  { view: "phone", width: 360, height: 800, finger: true },
];

export const SHEET = `document.querySelector('.u-sheet.np-sh')`;

/** Where each part of the open sheet lies. */
export const MEASURE = `(() => {
  const s = ${SHEET};
  if (!s) return null;
  const r = (e) => e.getBoundingClientRect();
  const n1 = (v) => Math.round(v * 10) / 10;
  const role = (k) => s.querySelector('.np-role[data-role=' + k + ']');
  const painted = (e) => { const c = getComputedStyle(e); return n1(r(e).height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth)); };
  const ctl = (k) => {
    const chip = role(k).querySelector('.np-role-c > .u-mp-chip'), st = role(k).querySelector('.np-role-c .nst');
    return { chipTop: n1(r(chip).top), stTop: n1(r(st).top), chipH: n1(r(chip).height), stH: n1(r(st).height), chipPainted: painted(chip), stPainted: painted(st), chipClip: getComputedStyle(chip).backgroundClip, stClip: getComputedStyle(st).backgroundClip, chipRight: n1(r(chip).right), colRight: n1(r(role(k).querySelector('.np-role-c')).right) };
  };
  // The pal's drawing, whatever draws it (the live canvas, its picture or its capsule), as far as it reaches.
  const pal = (k) => {
    const p = role(k).querySelector('.np-pal');
    const parts = [p, ...p.querySelectorAll('canvas, img, svg')].map(r).filter((b) => b.height > 0 && b.width > 0);
    // Only what draws it counts: its place alone (held at the pal's height before it mounts) is never its drawing.
    const draw = parts.slice(1);
    const hasDraw = draw.length > 0;
    const of = hasDraw ? draw : [r(p)];
    return { hasDraw, left: n1(r(p).left), w: n1(r(p).width), top: n1(Math.min(...of.map((b) => b.top))), bottom: n1(Math.max(...of.map((b) => b.bottom))), drawW: n1(Math.max(...of.map((b) => b.width))), jump: !!p.querySelector('.pps-jump') };
  };
  const hive = role('hive'), wh = role('workhorse');
  const body = s.querySelector('.u-sheet-b');
  // What it covers is its Hive's to ask, in Project setup: never a field here.
  const desc = s.querySelector('.np-desc, #np-desc-h');
  const left = (e) => (e ? n1(r(e).left) : null);
  return {
    sheetW: n1(r(s).width),
    covers: !!desc || s.textContent.includes('What this project covers'),
    words: { name: left(s.querySelector('.np-name')), hive: left(hive.querySelector('.np-role-b')), workhorse: left(wh.querySelector('.np-role-b')) },
    rail: { tile: left(s.querySelector('.np-tile')), heading: left(s.querySelector('.np-h')), hive: left(hive.querySelector('.np-pal')), workhorse: left(wh.querySelector('.np-pal')) },
    tile: { w: n1(r(s.querySelector('.np-tile')).width), h: n1(r(s.querySelector('.np-tile')).height), name: n1(r(s.querySelector('.np-name')).height) },
    hive: { ...ctl('hive'), top: n1(r(hive).top), bottom: n1(r(hive).bottom), borderTop: getComputedStyle(hive).borderTopWidth, borderBottom: getComputedStyle(hive).borderBottomWidth, pal: pal('hive') },
    workhorse: { ...ctl('workhorse'), top: n1(r(wh).top), bottom: n1(r(wh).bottom), borderTop: getComputedStyle(wh).borderTopWidth, borderBottom: getComputedStyle(wh).borderBottomWidth, pal: pal('workhorse') },
    rolesBorder: getComputedStyle(s.querySelector('.np-roles')).borderBottomWidth,
    footTop: n1(r(s.querySelector('.u-sheet-f')).top),
    bodyBottom: n1(r(body).bottom),
    scroll: { h: body.scrollHeight, client: body.clientHeight },
  };
})()`;

/** The sheet as it opens, its team folded: whether it is, and how far its body scrolls. */
export const FOLDED = `(() => { const b = ${SHEET}?.querySelector('.u-sheet-b'), t = b?.querySelector('.np-fold > .u-fold-t'); return t ? { folded: t.getAttribute('aria-expanded') !== 'true', h: b.scrollHeight, client: b.clientHeight } : null; })()`;

/** The body scrolled to its end: where the last role's limit and the sheet's foot lie. */
export const END = `(() => { const s = ${SHEET}, b = s.querySelector('.u-sheet-b'); b.scrollTop = b.scrollHeight; const l = s.querySelector('.np-role[data-role=workhorse] .nst').getBoundingClientRect().bottom; const f = s.querySelector('.u-sheet-f').getBoundingClientRect().top; b.scrollTop = 0; return { last: l, foot: f }; })()`;

/** `reading` once the sheet's way in has played out, else null: asked and read in one evaluation. */
export const atRest = (reading) => `(${SHEET}?.getAnimations().every((a) => a.playState === 'finished') ? ${reading} : null)`;

/**
 * The reading once the sheet is at rest, else null: its way in played out, both pals in their places and neither mid-jump
 * (a spawn raises its canvas over the row above, and starts when the pal's first picture is ready, which no fixed wait
 * knows). Rest and reading are one evaluation, so nothing moves between them. `drawn`: both pals' pictures are in too;
 * without it a capsule still waiting for its picture counts, as it holds the same place. No picture ever comes to a
 * browser without WebGL (the pinned headless shell, not told to draw in software): `DRAWS` says whether to wait for them.
 */
export const rested = (drawn) => atRest(`(() => {
  const pals = [...${SHEET}.querySelectorAll('.np-pal [data-pal]')];
  if (pals.length !== 2 || pals.some((p) => p.classList.contains('pps-jump'))) return null;
  return ${drawn} && !pals.every((p) => ['live', '3d'].includes(p.dataset.pal)) ? null : ${MEASURE};
})()`);

/** Whether this browser can draw a pal at all (engine.js asks for the same context). */
export const DRAWS = `(() => { const g = document.createElement('canvas').getContext('webgl2'); g?.getExtension('WEBGL_lose_context')?.loseContext(); return !!g; })()`;

/** What still moves, for a sheet that never came to rest. */
export const UNRESTED = `(() => { const s = ${SHEET}; return s && { sheet: s.getAnimations().map((a) => [a.animationName ?? a.transitionProperty, a.playState, a.currentTime]), pals: [...s.querySelectorAll('.np-pal [data-pal]')].map((p) => [p.className, p.dataset.pal]) }; })()`;

const near = (a, b, d) => a !== null && b !== null && Math.abs(a - b) <= d;

/** What is wrong in one MEASURE reading, each said with what was read. */
export function layoutFaults(m, { view, finger }) {
  const out = [];
  const bad = (what, got) => out.push(`${view}: ${what}: ${JSON.stringify(got)}`);
  if (!m) return [`${view}: no sheet`];
  // The sheet: 620 on the desktop and the tablet, the screen's width on the phone.
  if (view !== "phone" && !near(m.sheetW, 620, 1)) bad("the sheet is 620 wide", m.sheetW);
  if (m.covers) bad("no field for what the project covers (its Hive asks it in Project setup)", m.covers);
  // Two start edges.
  const w = Object.values(m.words).filter((x) => x !== null);
  if (Math.max(...w) - Math.min(...w) > 1) bad("the name and both roles share one start edge", m.words);
  const rl = Object.values(m.rail);
  if (Math.max(...rl) - Math.min(...rl) > 1) bad("the tile, Team & models and both pals share the rail's start edge", m.rail);
  if (!near(m.tile.w, 52, 0.5) || !near(m.tile.h, 52, 0.5) || !near(m.tile.name, 52, 0.5)) bad("the tile is 52 square and the name 52 tall", m.tile);
  for (const k of ["hive", "workhorse"]) {
    const p = m[k].pal;
    if (!p.hasDraw) bad(`${k}'s pal is drawn (a canvas, its picture or its capsule)`, p);
    if (!near(p.w, 52, 0.5) || p.drawW > 52.5) bad(`${k}'s pal's place is the rail's 52 and its drawing within it`, p);
  }
  // One under the other, one hairline between them.
  if (m.workhorse.top < m.hive.bottom - 1) bad("Workhorse stands under Hive", { hive: m.hive.bottom, workhorse: m.workhorse.top });
  if (m.workhorse.borderTop !== "1px" || m.hive.borderTop !== "0px" || m.hive.borderBottom !== "0px" || m.workhorse.borderBottom !== "0px" || m.rolesBorder !== "0px") bad("one hairline, between the two roles only", { hive: [m.hive.borderTop, m.hive.borderBottom], workhorse: [m.workhorse.borderTop, m.workhorse.borderBottom], roles: m.rolesBorder });
  // The pals' feet clear of the hairline under Hive and of the sheet's foot; heads clear of the row over them.
  if (m.hive.pal.bottom > m.workhorse.top - 0.5) bad("Hive's feet clear of the hairline", { feet: m.hive.pal.bottom, hairline: m.workhorse.top });
  if (m.workhorse.pal.top < m.workhorse.top + 1) bad("Workhorse's head clear of the hairline", { head: m.workhorse.pal.top, hairline: m.workhorse.top });
  if (m.workhorse.pal.bottom > m.bodyBottom + 0.5 || m.workhorse.pal.bottom > m.footTop) bad("Workhorse's feet inside the body, clear of the foot", { feet: m.workhorse.pal.bottom, body: m.bodyBottom, foot: m.footTop });
  // The model and the limit: one height, one line.
  for (const k of ["hive", "workhorse"]) {
    const c = m[k];
    if (c.chipRight > c.colRight + 0.5) bad(`${k}'s chip within its column`, c);
    if (finger) {
      if (!near(c.chipH, 44, 0.5) || !near(c.stH, 44, 0.5)) bad(`${k}'s chip and stepper take a 44 tap`, c);
      if (!near(c.chipPainted, 36, 0.5) || !near(c.stPainted, 36, 0.5)) bad(`${k}'s chip and stepper paint 36`, c);
      if (c.chipClip !== "padding-box" || c.stClip !== "padding-box") bad(`${k}'s fills kept off the clear border`, c);
    } else if (!near(c.chipH, 32, 0.5) || !near(c.stH, 32, 0.5) || !near(c.chipPainted, c.stPainted, 0.5)) bad(`${k}'s chip and stepper paint 32`, c);
    if (!near(c.chipTop, c.stTop, 2)) bad(`${k}'s chip and stepper on one line`, c);
  }
  if (m.scroll.h > m.scroll.client + 1) bad("the body never scrolls", m.scroll);
  return out;
}

/** Where each part of the open sheet lies beside capsules, where no role has a pal. */
export const CAPSULED = `(() => {
  const s = ${SHEET};
  if (!s) return null;
  const n1 = (v) => Math.round(v * 10) / 10;
  const box = (e) => { const b = e.getBoundingClientRect(); return { left: n1(b.left), right: n1(b.right), top: n1(b.top), bottom: n1(b.bottom), w: n1(b.width), h: n1(b.height), mid: n1((b.top + b.bottom) / 2) }; };
  const role = (k) => {
    const e = s.querySelector('.np-role[data-role=' + k + ']');
    return { row: box(e), pal: box(e.querySelector('.np-pal')).w, name: box(e.querySelector('.np-role-n')), help: box(e.querySelector('.np-role-h')), chip: box(e.querySelector('.np-role-c > .u-mp-chip')), stepper: box(e.querySelector('.np-role-c .nst')) };
  };
  const body = s.querySelector('.u-sheet-b'), ring = s.querySelector('.np-form > .cft-ring');
  return { capsules: document.documentElement.hasAttribute('data-capsule'), tile: box(s.querySelector('.np-tile')).left, heading: box(s.querySelector('.np-h')).left, hive: role('hive'), workhorse: role('workhorse'), ring: ring ? box(ring).h : null, scroll: { h: body.scrollHeight, client: body.clientHeight }, across: body.scrollWidth - body.clientWidth };
})()`;

/** What is wrong in one CAPSULED reading, each said with what was read. */
export function capsuledFaults(m, { view }) {
  const out = [];
  const bad = (what, got) => out.push(`${view}: ${what}: ${JSON.stringify(got)}`);
  if (!m) return [`${view}: no sheet`];
  if (!m.capsules) bad("capsules are on", m.capsules);
  for (const k of ["hive", "workhorse"]) {
    const r = m[k];
    if (r.pal !== 0) bad(`no pal beside ${k}, nor its place`, r.pal);
    if (![m.tile, m.heading, r.name.left, view === "phone" ? r.chip.left : r.help.left].every((x) => near(x, r.row.left, 1))) bad(`the tile, Team & models and ${k}'s words share one start edge`, { tile: m.tile, heading: m.heading, ...r });
    if (r.chip.left < r.row.left - 0.5 || Math.max(r.chip.right, r.stepper.right) > r.row.right + 0.5) bad(`${k}'s chip and stepper within its row`, r);
    if (!near(r.chip.mid, r.stepper.mid, 2)) bad(`${k}'s chip and stepper on one line`, r);
    if (view === "phone") {
      if (r.help.left < r.name.right || r.help.h > 24) bad(`${k}'s name and what it is for on one line`, r);
    } else {
      if (r.chip.left < Math.max(r.name.right, r.help.right) - 0.5) bad(`${k}'s controls clear of its words`, r);
    }
  }
  if (m.workhorse.row.top < m.hive.row.bottom - 1) bad("Workhorse stands under Hive", { hive: m.hive.row, workhorse: m.workhorse.row });
  if (m.ring === null || m.ring < 95.5) bad("the capsules to choose from are there, 96 tall at least", m.ring);
  if (m.scroll.h > m.scroll.client + 1) bad("the body never scrolls", m.scroll);
  if (m.across > 1) bad("the body never scrolls across", m.across);
  return out;
}
