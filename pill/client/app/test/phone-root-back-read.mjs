// What a phone-wide window's bar is drawn at, read in the page: for phone-root-back-browser.test.mjs, which holds it, and
// phone-root-back-shots.mjs, which pictures it. Every edge is from the side the words start on, so right to left reads
// the same. An icon button is seen by its glyph's ink, not by its box or its svg's: a chevron's starts 0.3 of the glyph
// in, a plus's ends 0.2 of it before the svg does.
// A project's name is read without its icon, which is the name's first letter until its picture has loaded.
export const BAR = `(() => {
  const rtl = getComputedStyle(document.documentElement).direction === 'rtl';
  const seen = (e) => !!e && e.checkVisibility();
  const one = (sel) => [...document.querySelectorAll(sel)].find(seen);
  const at = (r) => ({ start: rtl ? innerWidth - r.right : r.left, end: rtl ? r.left : innerWidth - r.right, top: r.top, mid: (r.top + r.bottom) / 2, height: r.height });
  const box = (e) => e && at(e.getBoundingClientRect());
  const main = '.app.r27 > .main ';
  const h = one(main + 'h1'), words = document.createRange();
  if (h) words.selectNodeContents(h);
  const back = one(main + ':is(button, a)[aria-label^="Back"]'), glyph = back?.querySelector('svg');
  const plus = one(main + ':is(.apreb, .wk-new, [aria-label="New routine"])')?.querySelector('svg');
  const chip = one('.asx .amh > .amm .u-mp-chip'), cs = chip && getComputedStyle(chip);
  const tabs = [...document.querySelectorAll('.asx .amh > .atabs [data-slot=tabs-tab]')].filter(seen).map(box);
  const bar = h?.closest('.u-bar, .pgh, .amh, .wk-bar'), line = bar && getComputedStyle(bar);
  const pob = one('.pob'), toks = [...document.querySelectorAll('.pob .pob-tok')].filter(seen);
  return {
    title: h && { ...at(words.getBoundingClientRect()), font: getComputedStyle(h).fontSize + '/' + getComputedStyle(h).lineHeight },
    back: back && { ink: box(glyph).start + glyph.getBoundingClientRect().width * 0.3, size: glyph.getBoundingClientRect().width, color: getComputedStyle(glyph).color, box: [back.offsetWidth, back.offsetHeight] },
    plus: plus && { ink: box(plus).end + plus.getBoundingClientRect().width * 0.2, size: plus.getBoundingClientRect().width },
    chip: chip && { height: chip.offsetHeight, face: box(chip).top + parseFloat(cs.borderTopWidth), clip: cs.backgroundClip },
    tabs: tabs.length ? { start: tabs[0].start, end: tabs.at(-1).end } : null,
    search: box(one(main + '.wk-search')),
    line: !!line && parseFloat(line.borderBottomWidth) > 0 && !/^(transparent|rgba\\(.*, 0\\)|color\\(.* \\/ 0\\))$/.test(line.borderBottomColor),
    pob: pob && { height: pob.getBoundingClientRect().height, open: box(pob.querySelector('.pob-main')), projects: toks.filter((e) => e.matches('.pob-prj')).map((e) => e.querySelector('.one').textContent.trim()), toks: toks.map((e) => { const s = getComputedStyle(e), r = e.getBoundingClientRect(), i = e.querySelector('.pob-pi')?.getBoundingClientRect(); return { icon: i ? [i.width, i.height, i.top - r.top, r.bottom - i.bottom] : null, start: box(e).start, border: s.borderTopWidth, shadow: s.boxShadow, flat: s.backgroundColor === getComputedStyle(pob).backgroundColor }; }) },
  };
})()`;

const near = (x, y, by = 0.75) => Math.abs(x - y) <= by;
const J = JSON.stringify;

/** A pop-out 480px wide, a root gone on to: what its bar is not drawn as (#71974, 1 to 5, 7 and 8). `project`: the name its window's bar says. */
export function popoutFaults(m, { project = null } = {}) {
  const out = [];
  if (!m.title || !near(m.title.start, 48) || !near(m.title.mid, 62) || m.title.font !== "18px/26px") out.push(`its title ${J(m.title)}, not 18px/26px at 48, 62 down`);
  if (!m.back || !near(m.back.ink, 16) || m.back.size !== 20) out.push(`its Back ${J(m.back)}, not a 20px glyph with its ink at 16`);
  if (m.line) out.push("a line under its bar at rest");
  if (m.tabs && (!near(m.tabs.start, 16) || !near(m.tabs.end, 16))) out.push(`its tabs ${J(m.tabs)}, not 16 from either edge`);
  if (J(m.pob.projects) !== J(project ? [project] : [])) out.push(`the window's bar says ${J(m.pob.projects)}, not ${J(project)}`);
  return [...out, ...pobFaults(m)];
}
/** The window's own bar, on any screen; in a pop-out wider than a phone (`wide`) its ends are its own 12 and 8. */
export function pobFaults(m, { wide = false } = {}) {
  const out = [];
  const [start, end] = wide ? [12, 8] : [16, 16];
  if (m.pob.height !== 36) out.push(`the window's bar ${m.pob.height}px`);
  if (!near(m.pob.open.end, end) || m.pob.open.top < 0 || m.pob.open.top + m.pob.open.height > m.pob.height) out.push(`Open in main ${J(m.pob.open)}`);
  if (m.pob.toks.some((t, i) => t.border !== "0px" || t.shadow !== "none" || t.flat || (i === 0 && !near(t.start, start)))) out.push(`its tokens ${J(m.pob.toks)}, not flat pills from ${start}`);
  // A project's icon, 14px with 4 over and under it in its 22px pill.
  for (const { icon } of m.pob.toks) if (icon && (icon[0] !== 14 || icon[1] !== 14 || !near(icon[2], 4, 0.5) || !near(icon[3], 4, 0.5))) out.push(`its project's icon ${J(icon)}, not 14px with 4 either side`);
  return out;
}
/** The phone's Assistant: its model's painted face 8px from the top in a 44px target, its plus and its tabs on the 16px edge. */
export function assistantFaults(m) {
  const out = [];
  if (!m.title || !near(m.title.start, 16) || !near(m.title.mid, 26)) out.push(`its title ${J(m.title)}`);
  if (!m.chip || m.chip.height !== 44 || !near(m.chip.face, 8) || m.chip.clip !== "padding-box") out.push(`its model ${J(m.chip)}`);
  if (!m.plus || !near(m.plus.ink, 16, 1)) out.push(`its plus ${J(m.plus)}`);
  if (!m.tabs || !near(m.tabs.start, 16) || !near(m.tabs.end, 16)) out.push(`its tabs ${J(m.tabs)}`);
  return out;
}
/** The phone's project Wiki beside another pushed screen (`like`): its Back the same one, its plus over the search field's end. */
export function wikiFaults(m, like) {
  const out = [];
  if (!m.back || !near(m.back.ink, 16) || !near(m.back.ink, like.back.ink) || m.back.size !== like.back.size || m.back.color !== like.back.color || m.back.box.some((n) => n < 44)) out.push(`its Back ${J(m.back)}, not ${J(like.back)}`);
  if (!m.plus || !near(m.plus.ink, 16) || !m.search || !near(m.search.end, 16)) out.push(`its plus ${J(m.plus)} over its search ${J(m.search)}`);
  return out;
}
