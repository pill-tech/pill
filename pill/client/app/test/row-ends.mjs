// Where the rows of a Settings page end, read off what the page draws (settings2.css, "where a row ends"): the measure
// settings-row-ends.test.mjs holds every page to, and places-inline-shots.mjs its pictures.

const J = JSON.stringify;

/** How far in from the edge a value ends beside a chevron, and in a list whose rows end in a ⋯. */
const WORDS = 16;
const WORDS_MORE = 28;
/** What an arrow at a row's end is drawn at. */
const MARK = 14;

/** Each row on the page: its group, its name, what it ends with and how far that ink is from the column's end edge, its
 *  value's end from the same edge, where the press of a ⋯ beside it starts, its chevron's colour and its arrow's size. A glyph's ink is its path's box and half its
 *  stroke. */
export const ENDS = `(() => {
  const ROW = '.us-row, .u-row, .pjr, li.ndr, .pfn-g > summary, .us-table tbody tr';
  const CTL = '.sel, .u-btn, .btn, .nst, .us-step, .u-switch, .u-seg, .chip, .oo-pill, .us-long > .us-row-e';
  const root = document.querySelector('.main .us-page') ?? document.querySelector('.pjp');
  if (!root) return null;
  const rtl = getComputedStyle(root).direction === 'rtl', phone = document.documentElement.dataset.uAt === 'phone';
  const seen = (e) => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.opacity !== '0' && !e.closest('.sr, .u-sr'); };
  // On the phone a choice is its row, and a long one a row that opens: their arrows are the row's own, in no pill.
  const boxed = (n) => { const c = n.closest(CTL); return !!c && !(phone && (c.matches('.us-long > .us-row-e, .oo-pill') || c.closest('.pdefs'))); };
  // What a control paints: its box less the clear border a finger's 44 is kept with.
  const painted = (c) => { const r = c.getBoundingClientRect(), s = getComputedStyle(c), n = s.backgroundClip === 'padding-box' ? 1 : 0; return { left: r.left + n * parseFloat(s.borderLeftWidth), right: r.right - n * parseFloat(s.borderRightWidth) }; };
  const out = [];
  for (const el of root.querySelectorAll(ROW)) {
    if (!seen(el) || el.parentElement.closest(ROW)) continue;
    // Where new runs start is a panel of its own on the phone; every other row stands in a list or a section.
    const list = el.closest('.us-rows, .u-list, .nds, .us-table, .pfnb') ?? el, l = list.getBoundingClientRect(), s = getComputedStyle(list), own = getComputedStyle(el), row = el.getBoundingClientRect();
    const pad = (cs, side) => parseFloat(cs['padding' + side]) + parseFloat(cs['border' + side + 'Width']);
    const inRow = list === el || el.matches('.pjr, .pfn-g > summary');
    const [box, cs] = inRow ? [row, own] : [l, s];
    const edge = rtl ? box.left + pad(cs, 'Left') : box.right - pad(cs, 'Right');
    const from = (r, more = 0) => Math.round(((rtl ? r.left - edge : edge - r.right) - more) * 10) / 10;
    let end = null, value = null, press = null, tone = null, size = null;
    const put = (what, d) => { if (!end || d <= end[1]) end = [what, d]; };
    // What stands beside a row in its own item: its More, or a button (Sign in).
    const beside = [...(el.closest('li.us-more-r')?.children ?? [])].filter((c) => c !== el && seen(c));
    for (const c of beside) c.matches('.us-more') ? c.querySelectorAll('use').forEach(mark) : put('control', from(c.getBoundingClientRect()));
    const button = beside.some((c) => !c.matches('.us-more'));
    for (const c of el.querySelectorAll(CTL)) if (seen(c) && !boxed(c.parentElement) && !(phone && c.matches('.us-long > .us-row-e, .oo-pill, .pdefs .sel'))) put('control', from(painted(c)));
    // A unit after a count ("20 words") is the end, not the count.
    if (end?.[0] === 'control') for (const box of el.querySelectorAll('.us-row-e, .u-row-e, .pjr-e')) {
      const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
      for (let t; (t = walk.nextNode()); ) if (t.data.trim() && seen(t.parentElement) && !t.parentElement.closest(CTL)) { const g = document.createRange(); g.selectNodeContents(t); put('unit', from(g.getBoundingClientRect())); }
    }
    // A ⋯'s press, all of its box, from its start edge.
    for (const m of [...beside, ...el.querySelectorAll('.us-more')]) if (m.matches('.us-more') && seen(m)) { const r = m.getBoundingClientRect(); press = Math.round((rtl ? r.right - edge : edge - r.left) * 10) / 10; }
    for (const u of el.querySelectorAll('svg use')) if (!boxed(u.parentElement)) mark(u);
    function mark(u) {
      const svg = u.closest('svg');
      if (!seen(svg)) return;
      const id = u.getAttribute('href');
      if (!/^#i-(chev|down|open|more)$/.test(id)) return;
      const b = u.getBoundingClientRect(), k = svg.getBoundingClientRect().width / 24;
      const d = from(b, ((id === '#i-more' ? 3 : parseFloat(getComputedStyle(svg).strokeWidth)) / 2) * k);
      put(id, d);
      if (id === '#i-chev' && end[0] === id) tone = getComputedStyle(svg).stroke;
      if (id !== '#i-more' && end[0] === id) size = Math.round(k * 240) / 10;
    }
    for (const v of el.querySelectorAll('.us-row-v, .us-row-e > code, .us-row-e > .um-int-tool, .us-pick-v, .u-set-v, .pjv, .pst-w, .pfn-n')) {
      // A long choice's words off the phone stand in its pill.
      if (!seen(v) || !v.textContent.trim() || boxed(v)) continue;
      const last = v.closest('.us-row-e, .u-row-e, .pjr-e, .an, .ndf, summary');
      // A value a button follows ends before the button, not on the line.
      if (button || [...last.querySelectorAll('button, .u-switch')].some((b) => seen(b) && !b.matches('.us-more'))) continue;
      value = from(v.getBoundingClientRect());
      put('value', value);
    }
    if (!end) continue;
    const group = el.closest('section')?.querySelector('h2, h3')?.textContent.trim() || list.getAttribute('aria-label') || '';
    // A wide list of machines is a table, its State a column of its own.
    out.push({ group, name: (el.querySelector('.us-row-n, .u-row-n, .pjr-n, .one, .pfn-gt, th')?.textContent ?? '').trim().slice(0, 32), what: end[0], end: end[1], value: list.matches('.nds') && l.width >= 580 ? null : value, press, tone, size });
  }
  return out;
})()`;

/** The arrows of Access's fields where they are the older form's (a Git account): how far each one's middle is from its
 *  own pill's end edge, its colour, and whether the field's ends are round. "Except", a search to pick from, has the arrow
 *  the choices around it have, and on one line their round ends. */
export const FIELD_ARROWS = `(() => {
  const rtl = getComputedStyle(document.documentElement).direction === 'rtl';
  return [...document.querySelectorAll('.us-page .stfv > :is(.sel, .spk)')].filter((f) => f.getClientRects().length).map((f) => {
    const ic = f.querySelector(':scope > .ic, :scope > .spk-t > .ic'), i = ic.getBoundingClientRect(), b = (f.querySelector('select') ?? f).getBoundingClientRect(), mid = i.left + i.width / 2;
    return { search: f.matches('.spk'), in: Math.round((rtl ? mid - b.left : b.right - mid) * 10) / 10, tone: getComputedStyle(ic).color, round: 2 * parseFloat(getComputedStyle(f.querySelector('select') ?? f).borderStartStartRadius) >= b.height - 0.5 };
  });
})()`;

/** What scrolls sideways round or on the page on show, each by how much: nothing should but a strip made to
 *  (`data-scroll-x`, Integrations' categories). */
export const SIDEWAYS = `(() => {
  const page = document.querySelector('.main .us-page') ?? document.querySelector('.pjp'), out = [];
  const say = (e) => { const s = getComputedStyle(e), d = e.scrollWidth - e.clientWidth; if (d > 0 && /auto|scroll/.test(s.overflowX)) out.push(e.tagName.toLowerCase() + '.' + String(e.className).trim().split(/\\s+/).slice(0, 3).join('.') + ': ' + d + 'px'); };
  for (let p = page; p; p = p.parentElement) say(p);
  for (const e of page.querySelectorAll('*:not([data-scroll-x])')) if (e.clientWidth > 200) say(e);
  return out;
})()`;

/** What of a page's rows ends off the edge, off its group's line, or in another tone or size. */
export function strays(got) {
  const bad = [];
  const isMark = (r) => r.what.startsWith("#");
  for (const r of got) if (r.what !== "value" && Math.abs(r.end) > 1) bad.push(`${r.group} / ${r.name}: its ${r.what} ends ${r.end}px from the edge`);
  for (const group of new Set(got.map((r) => r.group))) {
    const mine = got.filter((r) => r.group === group && r.value !== null);
    if (!got.some((r) => r.group === group && isMark(r))) {
      for (const r of mine) if (r.what === "value" && Math.abs(r.value) > 1) bad.push(`${group} / ${r.name}: a group with no mark, its value ${r.value}px from the edge`);
      continue;
    }
    // Beside a ⋯ whose press starts further in (a tablet's narrow list of machines), the words end where it starts.
    const line = got.some((r) => r.group === group && r.what === "#i-more") ? Math.max(WORDS_MORE, ...mine.map((r) => r.press ?? 0)) : WORDS;
    for (const r of mine) if (r.press && r.press - r.value > 1) bad.push(`${group} / ${r.name}: its ⋯'s press covers the last ${Math.round((r.press - r.value) * 10) / 10}px of its value`);
    for (const r of mine) if (Math.abs(r.value - line) > 1) bad.push(`${group} / ${r.name}: its value ends ${r.value}px from the edge, not ${line}`);
  }
  const tones = new Set(got.map((r) => r.tone).filter(Boolean));
  if (tones.size > 1) bad.push(`chevrons in ${tones.size} tones: ${J(got.filter((r) => r.tone).map((r) => [r.name, r.tone]))}`);
  for (const r of got) if (r.size && Math.abs(r.size - MARK) > 0.5) bad.push(`${r.group} / ${r.name}: its ${r.what} is ${r.size}px, not ${MARK}`);
  return bad;
}
