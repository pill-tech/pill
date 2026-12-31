// The message action rows as drawn (message-actions.css): a finished reply's Copy and Fork (`.ag-tl`) and a member's
// message's Copy, Edit and Fork (`.me-tl`), measured in the page. Shared by message-actions-geometry.test.mjs (which
// holds the numbers) and message-actions-shots.mjs (the 4-Layer gate's pictures, with the same numbers beside them).

import { choose, pictureFiles } from "./assistant-picture-lab.mjs";

/** The surfaces the spec names: desktop with a mouse, iPad both ways and the phone with a finger, the phone's layout in a
 * narrow window with a mouse (`narrow`: a desktop's PWA or browser drawn as the phone), and the iPad landscape with its
 * keyboard's trackpad (a coarse first pointer that hovers). */
export const VIEWS = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "phone-mouse", width: 390, height: 844, touch: false, narrow: true },
  { name: "ipad-landscape", width: 1376, height: 1032, touch: true },
  { name: "ipad-portrait", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
  { name: "ipad-trackpad", width: 1376, height: 1032, touch: true, trackpad: true },
];

/**
 * The iPad with its keyboard's trackpad, said at Chrome's launch: a coarse first pointer that does not hover, a fine one
 * that does beside it (`(pointer: coarse)` and `(any-hover: hover)` both match). Only at launch: CDP's
 * `setEmulatedMedia` takes no pointer or hover (Chrome 151, layout-lint's setViewport), and touch emulation says no
 * hover at all. A trackpad view runs in a Chrome opened with these (`openApp({ chrome: TRACKPAD_FLAGS })`).
 */
export const TRACKPAD_FLAGS = ["--blink-settings=primaryHoverType=1,availableHoverTypes=2,primaryPointerType=2,availablePointerTypes=6"];

/**
 * The screen as `view` says: its size, and a finger (touch emulation) or not. A mouse is the launch flags' (`hover`);
 * the trackpad's pointer is its own Chrome's (`TRACKPAD_FLAGS`), so its view only sizes the screen: touch is never
 * turned off on a tab that never turned it on (on Chrome 151 that drops the launch flags' pointer).
 */
export async function setView(app, view, { trackpad = false } = {}) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height: view.height, deviceScaleFactor: 2, mobile: view.width <= 600 && !view.narrow });
  if (trackpad) return;
  if (view.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 }), touched.add(app);
  else if (touched.has(app)) await app.send("Emulation.setTouchEmulationEnabled", { enabled: false }), touched.delete(app);
}
const touched = new WeakSet();

/**
 * The pointer moved to `x`, `y`, and what that shows or hides drawn: said back once every row's fade (`.ag-tl`, `.me-tl`:
 * `opacity .12s`) has run to its end. A fade runs on the page's frames, not the clock: Chrome drawing in software can
 * leave the page a second without one, and a row read after a fixed wait is then found at the opacity it left from. A
 * row the pointer should have shown and did not has no fade to wait for, and is read hidden, as it is.
 */
export async function pointAt(app, x, y) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.run(ROWS_DRAWN);
}
const ROWS_DRAWN = `Promise.race([
  (async () => {
    // What a turn says of the pointer can wait for the next frame (turnOver.ts), its fade for the one after.
    for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
    for (;;) {
      const fades = [...document.querySelectorAll('.th .msgs :is(.ag-tl, .me-tl)')].flatMap((e) => e.getAnimations());
      if (!fades.length) return true;
      await Promise.allSettled(fades.map((a) => a.finished));
    }
  })(),
  new Promise((_, no) => setTimeout(() => no(new Error('the rows were still fading, or no frame was drawn, 15 s after the pointer moved')), 15_000)),
])`;

/**
 * Scroll `el` (an expression) to the middle of the list till it stays inside the list's own box (16px clear at its
 * foot, for a row's boxes hanging past it) three reads running: a thread just opened keeps its list at its end for a
 * moment, undoing an early scroll, and the window is not the list (the thread's header covers its top). Where the Desk's
 * band is laid over the list's foot on its own ground (`.desk-band.over`, scrolled away from the end), the list ends at
 * the band's top: a row under the band is not on screen. A band with no ground (the button alone, in a wide pane's
 * gutter) covers nothing.
 */
export async function bringIn(app, el) {
  let held = 0;
  for (let i = 0; i < 20 && held < 3; i++) {
    const inside = await app.run(`(() => { const e = ${el}; const s = e.closest('.msgs'); const a = s ? s.getBoundingClientRect() : { top: 0, bottom: innerHeight }; const over = s?.closest('.th')?.querySelector(':scope > .desk > .desk-band.over'); const foot = over && getComputedStyle(over).backgroundColor !== 'rgba(0, 0, 0, 0)' ? Math.min(a.bottom, over.getBoundingClientRect().top) : a.bottom; const r = e.getBoundingClientRect(); if (r.top >= a.top && r.bottom + 16 <= foot) return true; e.scrollIntoView({ block: 'center' }); return false; })()`);
    held = inside ? held + 1 : 0;
    await new Promise((r) => setTimeout(r, 300));
  }
  return held >= 3;
}

/**
 * Every finished reply's row and every member's row in the open thread, as numbers (CSS px, rounded to a tenth):
 * - reply: `flush` (first icon's left edge less the reply's words' left edge), `pitch` (icon centre to centre), `gaps`
 *   (icon edge to edge), `above` (the words' last glyphs' bottom to the icons' top), `below` (the icons' bottom to the
 *   composer's top for the last reply, else to what comes next), `overlap` (box overlap between neighbours), `whole`
 *   (each box wholly inside every clipping ancestor, as layout-lint's wholeIn), `min` (the smallest box side), `txs`
 *   (whether the words' hover time meets an icon's box), `pills` (hover pill centre less icon centre, when drawn).
 * - message: `flushRight` (the bubble's right edge less the last icon's right edge: `.me-b`'s outer edge, or a bubble
 *   without one its words' edge), the same pitch, gaps, overlap, whole and min, `padTop`/`padBottom` (the bubble's room
 *   over its first line's glyphs and under its last's), `bubbleToIcons` (the bubble's bottom to the icons' top),
 *   `timeToIcon`, `bubbleToNext` (to the next turn's top), `rowIntoNext` (how far the row's boxes reach into the next
 *   turn's header), `time` (its glyphs' `pastEdge` past the bubble's edge and `underBubble` below its bottom), `clash`
 *   (the time or the switcher meeting an icon), `dictClash` (the dictated mark meeting the row), and on a dictated
 *   message `dictInBubble` (its mark wholly inside the bubble, in .me-b-dict), `dictUnder` (the bubble's bottom less the
 *   mark's), `dictBar` (its waveform's first bar less the words' start edge), `dictTapToRow` (the top of the row's boxes
 *   less the foot of the mark's tap, its ::before included) and `foot` (a .me-foot left anywhere in it).
 */
export const GEOMETRY_EXPR = `(() => {
  const n = (v) => Math.round(v * 10) / 10;
  const box = (e) => { const b = e.getBoundingClientRect(); return { l: n(b.left), t: n(b.top), r: n(b.right), b: n(b.bottom) }; };
  const clipOf = (el) => {
    let c = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    for (let e = el.parentElement; e && e !== document.body && e !== document.documentElement; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.overflowX === 'visible' && s.overflowY === 'visible' && s.contain.indexOf('paint') < 0) continue;
      const b = e.getBoundingClientRect();
      c = { left: Math.max(c.left, b.left), top: Math.max(c.top, b.top), right: Math.min(c.right, b.right), bottom: Math.min(c.bottom, b.bottom) };
    }
    return c;
  };
  const whole = (el) => { const c = clipOf(el), r = el.getBoundingClientRect(); return r.left >= c.left - 1 && r.top >= c.top - 1 && r.right <= c.right + 1 && r.bottom <= c.bottom + 1; };
  const meets = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  const text = (root) => {
    const out = [];
    if (!root) return out;
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let t; (t = w.nextNode()); ) {
      if (!t.textContent.trim() || t.parentElement.closest('.txs, .sr, .me-tl, .me-b-dict, button')) continue;
      const g = document.createRange();
      g.selectNodeContents(t);
      for (const x of g.getClientRects()) if (x.width > 0 && x.height > 0) out.push(x);
    }
    return out;
  };
  const row = (tl) => {
    const bs = [...tl.children].filter((e) => e.matches('.ib') && e.querySelector('svg'));
    const gl = bs.map((b) => b.querySelector('svg').getBoundingClientRect());
    const rs = bs.map((b) => b.getBoundingClientRect());
    const pills = bs.map((b, i) => {
      const s = getComputedStyle(b, '::before');
      if (s.content === 'none' || s.content === 'normal' || s.position !== 'absolute') return null;
      const r = rs[i], l = r.left + parseFloat(s.left), t = r.top + parseFloat(s.top), w = parseFloat(s.width), h = parseFloat(s.height);
      const left = Number.isFinite(l) ? l : r.right - parseFloat(s.right) - w;
      return [n(left + w / 2 - (gl[i].left + gl[i].width / 2)), n(t + h / 2 - (gl[i].top + gl[i].height / 2))];
    });
    return {
      labels: bs.map((b) => b.getAttribute('aria-label')),
      boxes: bs.map(box),
      glyphs: gl.map((g) => ({ l: n(g.left), t: n(g.top), r: n(g.right), b: n(g.bottom) })),
      pitch: gl.slice(1).map((g, i) => n(g.left + g.width / 2 - (gl[i].left + gl[i].width / 2))),
      gaps: gl.slice(1).map((g, i) => n(g.left - gl[i].right)),
      overlap: rs.slice(1).map((c, i) => n(Math.max(0, Math.min(rs[i].right, c.right) - Math.max(rs[i].left, c.left)))),
      whole: bs.map(whole),
      min: n(Math.min(...rs.map((r) => Math.min(r.width, r.height)))),
      pills,
      opacity: getComputedStyle(tl).opacity,
    };
  };
  const comp = document.querySelector('.th form.comp, .th .comp');
  const compTop = comp ? comp.getBoundingClientRect().top : null;
  const msgs = document.querySelector('.th .msgs');
  const replies = [...document.querySelectorAll('.th .msgs .ag')].filter((a) => a.querySelector(':scope>.ag-tl')).map((a) => {
    const tl = a.querySelector(':scope>.ag-tl');
    const words = [...a.querySelectorAll(':scope>.txb')];
    const last = words.at(-1), first = words[0];
    const g = row(tl);
    const firstP = first?.querySelector('p') ?? first;
    const lines = text(last);
    const bottom = lines.length ? Math.max(...lines.map((x) => x.bottom)) : last?.getBoundingClientRect().bottom;
    const after = [...msgs.children].slice([...msgs.children].indexOf(a) + 1).filter((e) => !e.matches('.sr') && e.getBoundingClientRect().height > 0);
    const isLast = after.length === 0;
    const next = isLast ? null : after[0];
    const gb = Math.max(...g.glyphs.map((x) => x.b)), gt = Math.min(...g.glyphs.map((x) => x.t));
    const txs = last?.querySelector(':scope>.txs');
    return {
      ...g,
      isLast,
      flush: g.glyphs.length && firstP ? n(g.glyphs[0].l - firstP.getBoundingClientRect().left) : null,
      above: n(gt - bottom),
      boxTopLessWords: n(tl.getBoundingClientRect().top - bottom),
      below: isLast ? (compTop === null ? null : n(compTop - gb)) : n(next.getBoundingClientRect().top - gb),
      boxBottomToList: n(msgs.getBoundingClientRect().bottom - tl.getBoundingClientRect().bottom),
      flow: getComputedStyle(tl).position,
      toNext: next ? n(next.getBoundingClientRect().top - a.getBoundingClientRect().bottom) : null,
      nextIs: next ? String(next.className).split(' ')[0] : null,
      txs: !!txs && getComputedStyle(txs).display !== 'none' && [...tl.querySelectorAll('.ib')].some((b) => meets(txs.getBoundingClientRect(), b.getBoundingClientRect())),
    };
  });
  const messages = [...document.querySelectorAll('.th .msgs .me')].filter((m) => m.querySelector('.me-tl .ib')).map((m) => {
    const tl = m.querySelector('.me-tl');
    const g = row(tl);
    // The painted bubble: .me-b where the message has one (its row under it), else the article itself (its row inside).
    const bubble = m.querySelector(':scope>.me-b') ?? m;
    const b = bubble.getBoundingClientRect(), s = getComputedStyle(bubble);
    const edge = bubble === m ? b.right - parseFloat(s.paddingRight) - parseFloat(s.borderRightWidth) : b.right;
    const lines = text(bubble);
    const top = lines.length ? Math.min(...lines.map((x) => x.top)) : null, bottom = lines.length ? Math.max(...lines.map((x) => x.bottom)) : null;
    const others = [...tl.querySelectorAll('.me-ts, .vsw')];
    const ts = tl.querySelector(':scope>.me-ts');
    const gt = g.glyphs.length ? Math.min(...g.glyphs.map((x) => x.t)) : null;
    const after = [...m.parentElement.children].slice([...m.parentElement.children].indexOf(m) + 1).find((e) => !e.matches('.sr') && e.getBoundingClientRect().height > 0);
    const hd = after?.querySelector(':scope>.hd') ?? after;
    return {
      ...g,
      split: bubble !== m,
      versioned: !!tl.querySelector('.vsw'),
      dictated: !!m.querySelector('.me-dict'),
      foot: !!m.querySelector('.me-foot'),
      ...(() => {
        const d = bubble !== m && m.querySelector(':scope>.me-b>.me-b-dict .me-dict');
        if (!d) return { dictInBubble: false, dictUnder: null, dictBar: null, dictTapToRow: null };
        const r = d.getBoundingClientRect(), p = getComputedStyle(d, '::before');
        const tapB = r.bottom + (p.content !== 'none' && p.position === 'absolute' ? -parseFloat(p.bottom) || 0 : 0);
        const w = d.querySelector('.wvm').getBoundingClientRect();
        const wl = lines.length ? Math.min(...lines.map((x) => x.left)) : null;
        const ibs = [...tl.querySelectorAll(':scope>.ib')].map((x) => x.getBoundingClientRect().top);
        return {
          dictInBubble: r.top >= b.top && r.bottom <= b.bottom && r.left >= b.left && r.right <= b.right,
          dictUnder: n(b.bottom - r.bottom),
          dictBar: wl === null ? null : n(w.left + (2.5 / 14) * w.width - wl),
          dictTapToRow: ibs.length ? n(Math.min(...ibs) - tapB) : null,
        };
      })(),
      flushRight: g.glyphs.length ? n(edge - g.glyphs.at(-1).r) : null,
      // The bubble's room over its first line and under its last (the words' own glyph boxes): even when no row is inside.
      padTop: top === null ? null : n(top - b.top),
      padBottom: bottom === null ? null : n(b.bottom - bottom),
      wordsToIcons: bottom !== null && gt !== null ? n(gt - bottom) : null,
      bubbleToIcons: gt !== null ? n(gt - b.bottom) : null,
      timeToIcon: ts && g.glyphs.length && !tl.querySelector('.vsw') ? n(g.glyphs[0].l - ts.getBoundingClientRect().right) : null,
      // The time's own glyphs: how far past the bubble's edge they end, and how far under its bottom they start.
      time: ts ? (() => { const r = document.createRange(); r.selectNodeContents(ts); const q = r.getBoundingClientRect(); return { pastEdge: n(q.right - edge), underBubble: n(q.top - b.bottom) }; })() : null,
      bubbleToNext: after ? n(after.getBoundingClientRect().top - b.bottom) : null,
      rowIntoNext: after && hd ? n(Math.max(0, Math.max(...[...tl.querySelectorAll('.ib')].map((x) => x.getBoundingClientRect().bottom)) - hd.getBoundingClientRect().top)) : null,
      rowHeight: n(tl.getBoundingClientRect().height),
      flow: getComputedStyle(tl).position,
      toNext: after ? n(after.getBoundingClientRect().top - m.getBoundingClientRect().bottom) : null,
      clash: others.some((o) => [...tl.querySelectorAll(':scope>.ib svg')].some((v) => meets(o.getBoundingClientRect(), v.getBoundingClientRect()))),
      dictClash: !!m.querySelector('.me-dict') && [...tl.querySelectorAll(':scope>.ib, .me-ts')].some((x) => meets(m.querySelector('.me-dict').getBoundingClientRect(), x.getBoundingClientRect())),
      overflowX: tl.scrollWidth > tl.clientWidth + 1 || msgs.scrollWidth > msgs.clientWidth + 1,
    };
  });
  return { width: innerWidth, phone: !!document.querySelector('.app.phn'), coarse: matchMedia('(pointer: coarse)').matches, listEnd: n(msgs.scrollHeight - msgs.scrollTop - msgs.clientHeight), replies, messages };
})()`;

/** The controls the rows hold, as layout-lint labels them: what a lint finding about these rows names. */
export const ROW_CONTROL = /Copy reply|Copy message|Edit message|Fork thread from here|Copied/;

/** Scrolls the thread's list to its very end and waits for it to stay there. */
export const TO_END = `(() => { const m = document.querySelector('.th .msgs'); m.scrollTop = m.scrollHeight; return m.scrollHeight - m.scrollTop - m.clientHeight; })()`;

/**
 * An earlier turn's hover row as drawn over the gap (`turn`: an expression for the turn): `inStrip` (every button's box
 * inside the row's strip of ground, its ::before: nothing live past what is drawn), `bottom` (the lowest of the strip
 * and the boxes), `nextIs`, and `clear` (from that bottom to the cap top of the next visible row's first words: its text
 * box's top plus 0.24em, Pill's UI face's room over its capitals).
 */
export const OVERLAY_EXPR = (turn) => `(() => {
  const t = ${turn};
  const row = t.querySelector(':scope > .ag-tl, :scope > .me-tl');
  const r = row.getBoundingClientRect(), s = getComputedStyle(row, '::before'), px = (v) => parseFloat(v) || 0;
  const strip = s.content === 'none' || s.display === 'none' ? null : { l: r.left + px(s.left), t: r.top + px(s.top), r: r.right - px(s.right), b: r.bottom - px(s.bottom) };
  const boxes = [...row.querySelectorAll(':scope > .ib')].map((b) => b.getBoundingClientRect());
  const inStrip = !!strip && boxes.every((b) => b.left >= strip.l - 0.5 && b.right <= strip.r + 0.5 && b.top >= strip.t - 0.5 && b.bottom <= strip.b + 0.5);
  const bottom = Math.max(strip ? strip.b : -Infinity, ...boxes.map((b) => b.bottom));
  let next = t.nextElementSibling;
  while (next && (next.matches('.sr') || !next.getBoundingClientRect().height)) next = next.nextElementSibling;
  let capTop = null;
  if (next) {
    const w = document.createTreeWalker(next, NodeFilter.SHOW_TEXT);
    for (let x = w.nextNode(); x; x = w.nextNode()) {
      if (!x.textContent.trim() || x.parentElement.closest('.sr')) continue;
      const g = document.createRange(); g.selectNodeContents(x); const q = g.getBoundingClientRect();
      if (!q.height) continue;
      capTop = q.top + 0.24 * parseFloat(getComputedStyle(x.parentElement).fontSize);
      break;
    }
  }
  const n = (v) => Math.round(v * 10) / 10;
  return { inStrip, strip: strip && { t: n(strip.t - r.top), b: n(strip.b - r.top), l: n(strip.l - r.left), r: n(strip.r - r.left) }, boxes: boxes.map((b) => [n(b.left - r.left), n(b.top - r.top), n(b.width), n(b.height)]), nextIs: next ? next.className : null, clear: capTop === null ? null : n(capTop - bottom) };
})()`;

/**
 * A reply (`at`: its index among the replies, the last by default) made to end in work, as a turn stopped mid-run or
 * ending on a tool call is drawn: everything after its first work block (.btw) but its row taken out. Then
 * WORK_ROW_EXPR: `overlap` (how far, in px, its row's boxes reach into the work block's fold; 0 when they meet none),
 * `gap` (the row's top less the fold's bottom) and `min`. The page is reloaded after.
 */
export const END_IN_WORK = (at = -1) => `(() => {
  const ag = [...document.querySelectorAll('.th .msgs > article.ag')].at(${at});
  const w = ag && ag.querySelector(':scope > .btw');
  if (!w) return null;
  for (let x = w.nextElementSibling; x && !x.matches('.ag-tl'); ) { const y = x.nextElementSibling; x.remove(); x = y; }
  return true;
})()`;
export const WORK_ROW_EXPR = (at = -1) => `(() => {
  const ag = [...document.querySelectorAll('.th .msgs > article.ag')].at(${at});
  const w = ag.querySelector(':scope > .btw'), row = ag.querySelector(':scope > .ag-tl');
  if (!w || !row || w.nextElementSibling !== row) return null;
  const folds = [...w.querySelectorAll('.wkh > *')].map((e) => e.getBoundingClientRect());
  let overlap = 0;
  for (const b of [...row.querySelectorAll(':scope > .ib')].map((e) => e.getBoundingClientRect()))
    for (const f of folds) {
      const dx = Math.min(b.right, f.right) - Math.max(b.left, f.left), dy = Math.min(b.bottom, f.bottom) - Math.max(b.top, f.top);
      if (dx > 0 && dy > 0) overlap = Math.max(overlap, Math.round(dy * 10) / 10);
    }
  const k = w.querySelector('.wkh');
  const gap = k ? Math.round((row.getBoundingClientRect().top - k.getBoundingClientRect().bottom) * 10) / 10 : null;
  return { overlap, gap, min: Math.min(...[...row.querySelectorAll(':scope > .ib')].map((e) => { const q = e.getBoundingClientRect(); return Math.min(q.width, q.height); })) };
})()`;

/** A system row ("Ask was answered") laid in right after the thread's first reply, as SystemMessage draws one
 * (timestamps.test.mjs `addSysRow`): the owner's `.me → .ag → .sys → …` layout. */
export const ADD_SYS_ROW = `(() => {
  const a = document.querySelector('.th .msgs > article.ag');
  if (a.nextElementSibling?.matches('.sys')) return true;
  const row = document.createElement('div');
  row.className = 'sys act';
  row.innerHTML = '<h3 class="sr">System message: Ask was answered</h3><div class="sys-h"><button type="button" class="fold sys-btn" aria-expanded="false"><svg class="ic s act-i" aria-hidden="true"></svg><span class="sys-sum">Ask was answered</span></button><span class="act-c sys-chv" aria-hidden="true"><svg class="ic s chv" aria-hidden="true"></svg></span></div>';
  a.after(row);
  return true;
})()`;

/**
 * A reply's work block opened (`at`: the reply's index among the replies): its fold pressed if it is folded, so its
 * lines (`.wl`) are drawn. A lone action (`.btw-one`) has no fold and is left as it is. True once the lines are drawn.
 */
export const OPEN_WORK = (at = -1) => `(() => {
  const ag = [...document.querySelectorAll('.th .msgs > article.ag')].at(${at});
  const w = ag && ag.querySelector(':scope > .btw');
  if (!w) return null;
  const f = w.querySelector(':scope > .wkh > .fold.wk');
  if (f && f.getAttribute('aria-expanded') !== 'true') f.click();
  return true;
})()`;

/**
 * A reply that ends in work (`at`: its index among the replies; its row right after its work block): where the row's
 * first glyph stands against the work's own first mark, in CSS px rounded to a tenth. `kind` (`open`: a run's lines
 * drawn; `one`: a lone action's line; `folded`: the run's fold alone), `on` (the mark measured against: `line`, a line's
 * mark in its cell, or `chevron`, the fold's, when folded or when the opened lines draw none, as a run of thoughts
 * alone), `labels`, `dLeft` and `dCenter` (the row's first glyph's left edge and centre less the mark's), `edge` (the glyph's
 * left less the work block's), `x` (the row's `--ag-tl-x`), `overlap` (how far, in px, its row's boxes reach into any
 * of the work's own controls: the fold, its time, a line), `gap` (the row's top less the work block's last control's
 * bottom), `min`, and `flow`.
 */
export const WORK_ALIGN_EXPR = (at = -1) => `(() => {
  const n = (v) => Math.round(v * 10) / 10;
  const ag = [...document.querySelectorAll('.th .msgs > article.ag')].at(${at});
  const w = ag && ag.querySelector(':scope > .btw'), row = ag && ag.querySelector(':scope > .ag-tl');
  if (!w || !row || w.nextElementSibling !== row) return null;
  const wl = w.querySelector(':scope > .wl');
  const kind = w.matches('.btw-one') ? 'one' : wl ? 'open' : 'folded';
  const line = kind === 'folded' ? null : wl.querySelector(':scope > .al > .alh .alc > *');
  const on = line ? 'line' : 'chevron';
  const mark = line || w.querySelector(':scope > .wkh > .fold.wk > svg');
  if (!mark) return null;
  const bs = [...row.querySelectorAll(':scope > .ib')];
  const g = bs[0].querySelector('svg').getBoundingClientRect(), m = mark.getBoundingClientRect();
  const controls = [...w.querySelectorAll('.wkh > *, .alh')].map((e) => e.getBoundingClientRect());
  let overlap = 0;
  for (const b of bs.map((e) => e.getBoundingClientRect()))
    for (const f of controls) {
      const dx = Math.min(b.right, f.right) - Math.max(b.left, f.left), dy = Math.min(b.bottom, f.bottom) - Math.max(b.top, f.top);
      if (dx > 0 && dy > 0) overlap = Math.max(overlap, n(dy));
    }
  const lastBottom = Math.max(...controls.map((r) => r.bottom));
  return {
    kind,
    on,
    labels: bs.map((b) => b.getAttribute('aria-label')),
    dLeft: n(g.left - m.left),
    dCenter: n(g.left + g.width / 2 - (m.left + m.width / 2)),
    edge: n(g.left - w.getBoundingClientRect().left),
    x: getComputedStyle(row).getPropertyValue('--ag-tl-x').trim() || '0px',
    overlap,
    gap: n(row.getBoundingClientRect().top - lastBottom),
    min: n(Math.min(...bs.map((e) => { const q = e.getBoundingClientRect(); return Math.min(q.width, q.height); }))),
    flow: getComputedStyle(row).position,
  };
})()`;

/** A device with a voice of its own, said before the page loads (headless Chrome has none): a finished turn with words
 * then draws Read aloud in its header, as a person's device does (voice/PlayAloud.tsx). */
export const WITH_VOICE = `(() => {
  window.SpeechSynthesisUtterance = class { constructor(text) { this.text = text; } };
  speechSynthesis.getVoices = () => [{ name: 'Local voice', lang: 'en-US', localService: true, voiceURI: 'local', default: true }];
  speechSynthesis.speak = () => {};
  speechSynthesis.cancel = () => {};
})()`;

/** A turn of the open thread, by its key (`homeTurns`). */
export const byKey = (key) => `document.querySelector('.th .msgs > [data-k=${JSON.stringify(key)}]')`;

/**
 * A thread on a device with a voice, left at work: a reply that ends in words, one that ends in work (WORK_ONLY_ASK), one
 * that ends in words, and a turn still running (INTEGRATION_ICONS_LIVE_ASK, held open ten minutes: its header has no Read
 * aloud). `cmd(name, args)` says a command to the hub. Said back: the thread, its project, and each turn's key (`text`,
 * `work`, `done`, `live`).
 */
async function turnsIn(app, cmd, project) {
  const { INTEGRATION_ICONS_LIVE_ASK, WORK_ONLY_ASK } = await import("../demo/seed.mjs");
  const thread = cmd("thread.create", { project, title: "Gateway checks", harness: "claude-code" }).result.output.row.id;
  const keys = { thread, project };
  const LAST = `[...document.querySelectorAll('.th .msgs > article.ag')].at(-1)`;
  let before = "";
  for (const [name, text] of [["text", "Fix the logged client address"], ["work", `${WORK_ONLY_ASK}: the gateway`], ["done", "Now check the request log on dev"], ["live", INTEGRATION_ICONS_LIVE_ASK]]) {
    cmd("thread.send", { thread, text });
    if (name === "text") await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    const drawn = name === "live" ? `!t.querySelector(':scope > .ag-tl') && !!t.querySelector(':scope > .btw')` : `!!t.querySelector(':scope > .ag-tl')`;
    await app.until(`(() => { const t = ${LAST}; return !!t && t.dataset.k !== ${JSON.stringify(before)} && ${drawn}; })()`, 120_000);
    before = keys[name] = await app.run(`${LAST}.dataset.k`);
  }
  return keys;
}

/** `turnsIn` a Home thread of an assistant with a picture: every header wears it. */
export async function homeTurns(app, cmd) {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WITH_VOICE });
  await app.run(`(location.hash = '#/settings/general', true)`);
  await app.until(`!!document.querySelector('.us-rows>li.aavr')`, 30_000);
  await choose(app, ".aavr", pictureFiles().photo);
  await app.until(`!!document.querySelector('.us-rows>li.aavr .aav>img')`, 30_000);
  return turnsIn(app, cmd, null);
}

/** `turnsIn` a project's thread: every header wears the mark of the harness it ran on (`.hd > .pg`). */
export async function projectTurns(app, cmd) {
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WITH_VOICE });
  await app.run(`(location.reload(), true)`);
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  return turnsIn(app, cmd, cmd("project.create", { name: "Harbor gateway" }).result.output.row.id);
}

/** Scrolls up the open thread till the turn `key` is drawn (a long thread draws only what is near the screen). */
export async function drawTurn(app, key) {
  for (let i = 0; i < 40; i++) {
    if (await app.run(`!!${byKey(key)}`)) return true;
    await app.run(`(document.querySelector('.th .msgs').scrollTop -= 500, true)`);
    await new Promise((r) => setTimeout(r, 200));
  }
  return false;
}

/** Everything between two turns taken off the page (a reload puts it back): one reply straight after another, as when a
 * turn wakes with no message of the member's before it. */
export const HIDE_BETWEEN = (from, to) => `(() => {
  const a = ${byKey(from)}, b = ${byKey(to)};
  if (!a || !b) return false;
  for (let x = a.nextElementSibling; x && x !== b; x = x.nextElementSibling) x.style.display = 'none';
  return true;
})()`;

/** The two looks of a model tagged into the thread (board/RoleBotAvatar.tsx `StaticAvatar`): `guest mark`, the harness's
 * own mark with no box round it (capsules on, the app's default: `Mark`), and `guest pal`, its 28px pal (`StillPal`, its
 * drawing here a plain square shorter than its box, to see where in it one stands). */
const GUESTS = {
  "guest mark": '<span class="ab-av cft-mark" aria-hidden="true"><svg class="pg" viewBox="0 0 16 16" aria-hidden="true"></svg></span>',
  "guest pal": '<span class="ab-av" style="width:28px;height:28px"><span class="ab-cap" style="width:19px;height:19px"></span></span>',
};

/** A turn's header drawn as one on a model tagged into the thread is (Thread.tsx `guest()`: `.hd.hd-g`, its mark or pal in
 * `.hd-pal`; `look`: one of GUESTS), which the stand-in node cannot say: its turns name no model. */
export const AS_GUEST = (turn, look) => `(() => {
  const h = (${turn}).querySelector(':scope > .hd');
  h.classList.add('hd-g');
  const pal = document.createElement('span');
  pal.className = 'hd-pal';
  pal.setAttribute('aria-hidden', 'true');
  pal.innerHTML = ${JSON.stringify(GUESTS[look])};
  h.querySelector(':scope > :is(.aav, .hd-pal, .pg)').replaceWith(pal);
  return true;
})()`;

/** Read aloud in a finished turn's header as it is while it listens for an answer (voice/PlayAloud.tsx `.pll`), which takes
 * dictation set up and a microphone. */
export const AS_LISTENING = (turn) => `(() => {
  const l = document.createElement('span');
  l.className = 'pll';
  l.innerHTML = '<span class="plt" role="status">Listening</span><span class="q num">0:03</span><button type="button" class="btn pri">Send</button><button type="button" class="ib" aria-label="Cancel"><svg class="ic s" aria-hidden="true"></svg></button>';
  (${turn}).querySelector(':scope > .hd > .plb').replaceWith(l);
  return true;
})()`;

/**
 * A turn's header (`turn`: an expression), in CSS px from the turn's top: its height, its mark's box (`mark`: the
 * assistant's `picture`, a harness's `plain` mark, a `guest mark` or a `guest pal`), its name's top, its words' or work's
 * top, whether Read aloud is in it, and `off`: how far the middles of the mark's drawing, the name, the time and Read aloud
 * (null without it) stand from the line's own.
 */
export const HEAD_EXPR = (turn) => `(() => {
  const n = (v) => Math.round(v * 10) / 10;
  const t = ${turn}, h = t.querySelector(':scope > .hd'), m = h.querySelector(':scope > :is(.aav, .hd-pal, .pg)');
  const top = t.getBoundingClientRect().top, mb = m.getBoundingClientRect(), hb = h.getBoundingClientRect();
  const g = document.createRange();
  g.selectNodeContents([...h.childNodes].find((x) => x.nodeType === 3 && x.textContent.trim()));
  const mid = (b) => n(b.top + b.height / 2 - (hb.top + hb.height / 2));
  const voice = h.querySelector(':scope > .plb');
  const mark = m.matches('.aav') ? 'picture' : m.matches('.pg') ? 'plain' : m.querySelector('.cft-mark') ? 'guest mark' : 'guest pal';
  return { mark, markTop: n(mb.top - top), markBottom: n(mb.bottom - top), name: n(g.getBoundingClientRect().top - top), height: n(hb.height), body: n(h.nextElementSibling.getBoundingClientRect().top - top), voice: !!voice, off: { mark: mid((m.querySelector('.ab-cap') ?? m).getBoundingClientRect()), name: mid(g.getBoundingClientRect()), time: mid(h.querySelector(':scope > .hdt').getBoundingClientRect()), voice: voice && mid(voice.getBoundingClientRect()) } };
})()`;

/**
 * An earlier turn's hover row against the next turn's mark (as HEAD_EXPR has it): `clear` (the mark's top less the bottom
 * of the row, its strip of ground and its buttons), `across` (how far the two share a column), `next` (the next turn's
 * top) and `voice` (Read aloud in its header).
 */
export const MARK_UNDER_EXPR = (turn) => `(() => {
  const n = (v) => Math.round(v * 10) / 10;
  const t = ${turn}, row = t.querySelector(':scope > .ag-tl, :scope > .me-tl');
  const boxes = [row, ...row.querySelectorAll(':scope > .ib')].map((e) => e.getBoundingClientRect());
  let next = t.nextElementSibling;
  while (next && (next.matches('.sr') || !next.getBoundingClientRect().height)) next = next.nextElementSibling;
  const mark = next?.querySelector(':scope > .hd > :is(.aav, .hd-pal, .pg)')?.getBoundingClientRect();
  if (!mark) return null;
  const l = Math.min(...boxes.map((b) => b.left)), r = Math.max(...boxes.map((b) => b.right));
  return { clear: n(mark.top - Math.max(...boxes.map((b) => b.bottom))), across: n(Math.min(r, mark.right) - Math.max(l, mark.left)), next: n(next.getBoundingClientRect().top), voice: !!next.querySelector(':scope > .hd > .plb'), opacity: getComputedStyle(row).opacity };
})()`;
