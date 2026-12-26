// Stage 3 UUX (itm_01M9VSCJPW5YV4DPK2BQY57Z47): the ask card reads in Light whichever of the two says Light, the root
// (theme.ts) or the app's frame (`.pd`, App.tsx); the thread's head says "Waiting on you", never the retired "Needs
// you"; and a finger (an iPad at 834, a phone at 390) gets 44px targets on the card shell's foot, the ask card's
// buttons and its origin's links, with the composer clear of the pane's edges. In a real headless Chrome against a real
// hub, in the lean seed's "Client address in the dashboard" (its blocking approval and a helper it started), a project's
// Discussion with a helper and a harness sub-agent, and the ask on its own screen from the Inbox: 1440 (fine), 834 and
// 390 (coarse), Ink and Paper. Every text in the card holds WCAG AA (4.5:1) against what it is composited on; no console
// errors, nothing wider than the screen, no solid status dot and one "Open thread" per card (its face, #31596). The six cells' pictures
// go to `.verify-shots/` (or PILL_SHOTS).
//
// Residuals (itm_01MA7BN2G89A997ADN37PYW8VT): the page has a voice of its own, so the open ask's head draws Read aloud and
// the head's hit test is never vacuous (R1); under a finger, a View's ask on its own screen keeps its links' reach past the
// line it clips (R2), a View's ask in a thread with no lead lets its first part take its own taps under the task's reach
// (R3), and a keyboard's focus on a grown origin link draws no ring over its reach (R5: no ring at all, the owner's
// no-focus-outline.css) and keeps its reach. R2 and R3 are drawn as
// fixtures in the live page (the seed raises no ask from a View), with the app's own classes under its own stylesheets.
//
// Residuals (itm_01MA9G2V80SG5Q9NR16AVGZ2ZC): what an ask brings (`ul.ask-att`) straight under its origin's line with no
// lead takes its own taps under the line's links' reach, 13px or 27px under the line as the first part does (N7); a
// View's origin on the ask's own screen takes a line of its own on a narrow column, its task's link never cut off
// whole, and keeps the row beside Open thread, Copy ID and More on a wider one (N2: the threshold is 560px now, below);
// a keyboard's focus on an origin link shows on its underline, full colour and 2px, since no ring is drawn (N6); and
// the diagnostics in the fixtures split class names on whitespace (M1). Each fixture is kept on screen for its
// picture, then taken away.
//
// Residuals (itm_01MA9NV5JEB4E2DH5FB921JJA3): a View's origin on the ask's own screen, drawn with the project's tag the
// app puts first in it (`.akp`), takes a line of its own on any column of 560px or less: the phone's, and the portrait
// tablet's beside the sidebar (477 at 834), where a long View title and its task both read whole (on the phone's 358 a
// long one is still cut short). On a wider column (the landscape tablet's at 1194, drawn in the 834 cell; the
// desktop's) it keeps the row beside Open thread, Copy ID and More, centred on them. The attachments' list takes a tap
// inside its top, where the line's last link's reach meets it, at that link's own x (as the View card's first part).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const HUB = resolve(APP, "../../target/release/pill-hub");
const SHOTS = resolve(process.env.PILL_SHOTS || resolve(APP, ".verify-shots"));
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub]).toString());
const rowId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const step = (what) => console.log(`step: ${what}`);
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

const CALLER = "Client address in the dashboard";
const ASK_TITLE = "Restart the dashboard proxy on dev";
const AA = 4.5;
// A long View title and task: on the tablet's 477px row, theirs alone under the title's, both read whole.
const LONG_VIEW = "Bugs untouched for 90 days";
const LONG_TASK = "Triage the stale bugs";

/**
 * Stand-ins in the page (as subagent-cards.test.mjs): a thread row's state laid over it (`__over`), and pieces a
 * stand-in node does not write (`__inject`, by thread).
 */
const STAND_INS = `(() => {
  const p = __pill.the();
  const over = (window.__over = {}), inject = (window.__inject = {});
  const wrap = (kind, k, r) => (kind === 'thread' && r && over[k] ? { ...r, ...over[k] } : r);
  const row = p.row.bind(p); p.row = (kind, k) => wrap(kind, k, row(kind, k));
  const watchRow = p.watchRow.bind(p); p.watchRow = (kind, k, fn) => watchRow(kind, k, (r) => fn(wrap(kind, k, r)));
  const add = (w) => (w && inject[w.thread] ? { ...w, pieces: [...w.pieces, ...inject[w.thread]] } : w);
  const thread = p.thread.bind(p); p.thread = (t) => add(thread(t));
  const watchThread = p.watchThread.bind(p); p.watchThread = (t, fn, l) => watchThread(t, (w) => fn(add(w)), l);
  // A voice of the device's own (a headless Chrome has none): the open ask's head draws Read aloud (voice/speak.ts).
  if (window.speechSynthesis) {
    const voice = { name: 'Stage 3 voice', lang: 'en-US', localService: true, default: true, voiceURI: 'stage3' };
    speechSynthesis.getVoices = () => [voice];
    speechSynthesis.dispatchEvent(new Event('voiceschanged'));
  }
  return true;
})()`;

/**
 * The two words for Dark and Light: the root's (theme.ts) and the frame's (App.tsx); `null` takes the frame's away. Then
 * every colour that eases into the new mode has landed (an openable card's face eases its surface, #31596): contrast is
 * read on what stays, never on a surface halfway between Dark and Light.
 */
const setMode = async (app, root, frame) => {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(root)}; const f = document.querySelector('.scr.pd.app'); if (${J(frame)} === null) f?.removeAttribute('data-mode'); else f?.setAttribute('data-mode', ${J(frame)}); return true; })()`);
  // Only what CONTRAST reads: an icon's own transition (an SVG's, which CONTRAST leaves out) is no text's colour, and
  // one that runs on and on (an icon's opacity at 1440, seen running past 5s) would hold this wait for nothing.
  const easing = `document.getAnimations().filter((a) => a instanceof CSSTransition && a.playState === 'running' && !(a.effect?.target instanceof SVGElement))`;
  await app.until(`new Promise((r) => requestAnimationFrame(() => r(${easing}.length === 0)))`, 5_000).catch(async (e) => {
    const name = `(el) => el ? el.tagName.toLowerCase() + '.' + String(el.className?.baseVal ?? el.className).trim().split(/\\s+/).join('.') : null`;
    const running = await app.run(`${easing}.map((a) => { const t = a.effect?.target; const n = ${name}; return a.transitionProperty + ' on ' + n(t) + ' in ' + n(t?.parentElement) + ' < ' + n(t?.parentElement?.parentElement); }).slice(0, 6)`).catch(() => null);
    throw new Error(`setMode ${root}/${frame}: colours still easing after 5000 ms: ${J(running)}`, { cause: e });
  });
  return true;
};

/**
 * Every text in `root` against what it is drawn on: its colour (with the opacity it stands under) composited over the
 * stack of backgrounds under it down to the first opaque one, read through a 1px canvas so any colour syntax the page
 * computes (rgb, color(srgb), color-mix) reads the same. Disabled controls are left out (WCAG 1.4.3 exempts them).
 * `named`: the parts the spec names, each by the first text inside it.
 */
const CONTRAST = (rootExpr) => `(() => {
  const root = ${rootExpr};
  if (!root) return null;
  const cv = document.createElement('canvas'); cv.width = cv.height = 1;
  const cx = cv.getContext('2d', { willReadFrequently: true });
  const px = (c) => { cx.clearRect(0, 0, 1, 1); cx.fillStyle = 'rgba(0,0,0,0)'; cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); const d = cx.getImageData(0, 0, 1, 1).data; return [d[0], d[1], d[2], d[3] / 255]; };
  const over = (top, under) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3])).concat(1);
  const lin = (v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
  const lum = (c) => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
  const ratio = (a, b) => { const x = lum(a), y = lum(b); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
  const hex = (c) => '#' + c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
  const ground = () => { const h = px(getComputedStyle(document.body).backgroundColor); const r = px(getComputedStyle(document.documentElement).backgroundColor); return h[3] >= 1 ? h : r[3] >= 1 ? r : [255, 255, 255, 1]; };
  const bgOf = (el) => {
    const layers = [];
    for (let e = el; e; e = e.parentElement) { const c = px(getComputedStyle(e).backgroundColor); if (c[3] > 0) layers.push(c); if (c[3] >= 1) break; }
    let bg = layers.length && layers[layers.length - 1][3] >= 1 ? layers.pop() : ground();
    while (layers.length) bg = over(layers.pop(), bg);
    return bg;
  };
  const fgOf = (el) => { const c = px(getComputedStyle(el).color); let o = 1; for (let e = el; e; e = e.parentElement) o *= parseFloat(getComputedStyle(e).opacity); c[3] *= o; return c; };
  const name = (el) => el.tagName.toLowerCase() + (typeof el.className === 'string' && el.className ? '.' + el.className.trim().split(/\\s+/).join('.') : '');
  const pair = (el) => { const bg = bgOf(el); const fg = over(fgOf(el), bg); return { el: name(el), text: el.textContent.trim().slice(0, 40), fg: hex(fg), bg: hex(bg), ratio: Math.round(ratio(fg, bg) * 100) / 100 }; };
  const shown = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && (el.checkVisibility?.({ opacityProperty: true, visibilityProperty: true }) ?? true); };
  const all = [];
  const seen = new Set();
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const el = n.parentElement;
    if (!el || seen.has(el) || !n.textContent.trim() || !shown(el) || el.closest('svg, :disabled, [aria-disabled=true], textarea, input')) continue;
    seen.add(el);
    all.push(pair(el));
  }
  const firstText = (el) => { if (!el) return null; const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT); for (let n = w.nextNode(); n; n = w.nextNode()) if (n.textContent.trim() && n.parentElement && shown(n.parentElement)) return n.parentElement; return null; };
  const btn = (re) => [...root.querySelectorAll('button')].find((b) => re.test(b.textContent.trim()) && shown(b));
  const parts = {
    title: root.querySelector('h3, h2, .akv-t'),
    origin: root.querySelector('.ask-from'),
    body: root.querySelector('.kv dd, .dsc, .bdy, .ask-b p, p:not(.ask-from)'),
    approve: root.querySelector('button.pri') ?? btn(/^(Approve|Restart the gateway)$/),
    decline: btn(/^Decline$/),
    dismiss: root.querySelector('.ask-dms') ?? btn(/^Dismiss$/),
  };
  const named = {};
  for (const [k, el] of Object.entries(parts)) { const t = firstText(el); named[k] = t ? pair(t) : null; }
  return { all, low: all.filter((p) => p.ratio < ${AA}), named };
})()`;

/**
 * Puts a fixture on screen and waits till it stays there before anything is probed. A thread held at its end goes back
 * to it a frame after anything in it changes (thread/follow.ts: its watch on what changes, and a scroll read as a
 * resize), and a fixture just drawn in it is such a change: one scroll into view may be undone before the probe,
 * the fixture then under the composer (`div.rte`) or off the screen (`elementFromPoint` null). So: scrolled to, and
 * again until the middle of every element in `els` takes a tap on it, at the same place two looks running (two frames
 * apart), and the look it settled on given back (-1: it never settled, said in the probe's record).
 */
const PLACE = `async (target, block, els) => {
  const frames = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const shows = (el) => { const r = el.getClientRects()[0] ?? el.getBoundingClientRect(); const at = document.elementFromPoint(r.left + Math.min(r.width / 2, 24), (r.top + r.bottom) / 2); return !!at && (at === el || el.contains(at)); };
  let last = null;
  for (let i = 0; i < 40; i++) {
    const top = target.getBoundingClientRect().top;
    if (i > 0 && els.every(shows)) {
      if (last !== null && Math.abs(top - last) < 0.5) return i;
      last = top;
    } else {
      last = null;
      target.scrollIntoView({ block });
    }
    await frames();
  }
  return -1;
}`;

/** The ask card in the thread that holds the seeded approval. */
const ASK_IN_THREAD = `[...document.querySelectorAll('.th article.ask')].find((a) => a.textContent.includes(${J(ASK_TITLE)}))`;
/** The ask on its own screen (the Inbox's Focus). */
const ASK_VIEW = `document.querySelector('.main.akv')`;

/**
 * A finger's targets in `root`: every button drawn there 44px tall, and each origin link 44px over its words' first
 * line, a tap 21px above and below the middle of that line landing on it.
 */
const TARGETS = (rootExpr) => `(() => {
  const root = ${rootExpr};
  if (!root) return null;
  const small = [], links = [];
  const shown = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && (el.checkVisibility?.({ visibilityProperty: true }) ?? true); };
  for (const b of root.querySelectorAll('button, .lk, .ib')) {
    if (!shown(b)) continue;
    const r = b.getBoundingClientRect();
    if (r.height < 43.5) small.push((b.className || b.tagName) + ' "' + b.textContent.trim().slice(0, 24) + '" ' + Math.round(r.height * 10) / 10 + 'x' + Math.round(r.width * 10) / 10);
  }
  for (const a of root.querySelectorAll('.ask-from-l')) {
    if (!shown(a)) continue;
    a.scrollIntoView({ block: 'center' });
    const r = a.getClientRects()[0];
    const x = r.left + Math.min(r.width / 2, 24), y = (r.top + r.bottom) / 2;
    const lands = (yy) => { const at = document.elementFromPoint(x, yy); return !!at && (at === a || a.contains(at)); };
    const who = (yy) => { const at = document.elementFromPoint(x, yy); return at ? at.tagName.toLowerCase() + '.' + String(at.className?.baseVal ?? at.className).trim().split(/\\s+/).join('.') : null; };
    links.push({ text: a.textContent.trim().slice(0, 30), h: Math.round(r.height * 10) / 10, above: lands(y - 21), below: lands(y + 21), middle: lands(y), lines: a.getClientRects().length, at: [Math.round(x), Math.round(y)], vh: innerHeight, hit: [who(y - 21), who(y), who(y + 21)] });
  }
  return { small, links };
})()`;

/**
 * Taps on the controls next to the origin's line: each control's middle, and a point near the edge it shares with the
 * origin's grown link (`edge`: "top" 6px under its top, "bottom" 4px over its bottom), lands on the control itself, never
 * on the link's reach; the origin's links still take a tap on their own words' middle.
 */
const HITS = (rootExpr, sel, edge) => `(() => {
  const root = ${rootExpr};
  if (!root) return null;
  const shown = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const name = (el) => el ? el.tagName.toLowerCase() + '.' + String(el.className?.baseVal ?? el.className).trim().split(/\\s+/).join('.') : null;
  const controls = [...root.querySelectorAll(${J(sel)})].filter(shown);
  controls[0]?.scrollIntoView({ block: 'center' });
  const on = (el, x, y) => { const at = document.elementFromPoint(x, y); return { ok: !!at && (at === el || el.contains(at)), at: name(at) }; };
  const out = controls.map((el) => {
    const r = el.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const middle = on(el, x, r.top + r.height / 2);
    const near = on(el, x, ${J(edge)} === 'top' ? r.top + 6 : r.bottom - 4);
    return { el: name(el), text: (el.textContent.trim() || el.getAttribute('aria-label') || '').slice(0, 24), h: Math.round(r.height * 10) / 10, middle: middle.ok, edge: near.ok, at: [middle.at, near.at] };
  });
  const links = [...root.querySelectorAll('.ask-from-l')].filter(shown).map((a) => {
    const r = a.getClientRects()[0];
    const at = document.elementFromPoint(r.left + Math.min(r.width / 2, 24), (r.top + r.bottom) / 2);
    return { text: a.textContent.trim().slice(0, 24), h: Math.round(r.height * 10) / 10, own: !!at && (at === a || a.contains(at)), pad: getComputedStyle(a).paddingTop + ' ' + getComputedStyle(a).paddingBottom };
  });
  return { controls: out, links };
})()`;

/**
 * R3: a View's ask in a thread with no lead, drawn after the seeded card with the card's own classes: its View then its
 * task in the origin's line, the first part straight under it. The task's link reaches 21px under its words' middle and
 * the View's 21px over it, and the task's whole box (29px under its words) takes a tap 21px under its middle, as
 * TARGETS probes it; a tap 2px into the first part is the part's, never the task link's 29px reach. Then R5: the
 * task's link focused from a keyboard draws no ring (no-focus-outline.css) and keeps its reach.
 */
const VIEW_CARD = (afterExpr, keep = false) => `(async () => {
  const after = ${afterExpr};
  if (!after) return null;
  const fx = document.createElement('article');
  fx.className = 'ask stage3-fx';
  fx.setAttribute('aria-label', 'Close the stale bugs?');
  fx.innerHTML = '<h3><span>Close the stale bugs?</span><span class="ask-end"><button type="button" class="ib" aria-label="Fixture control">x</button></span></h3>' +
    '<p class="q wh ask-from ask-from-view"><span class="ask-from-v">via view \u201c<a class="ask-from-l" href="#fx-view">Open bugs</a>\u201d</span><span>, about </span><a class="ask-from-l" href="#fx-task">Triage the stale bugs</a></p>' +
    '<div class="pt"><div class="akm"><p>Close the three bugs untouched for 90 days?</p></div></div>';
  after.after(fx);
  try {
    const name = (el) => el ? el.tagName.toLowerCase() + '.' + String(el.className?.baseVal ?? el.className).trim().split(/\\s+/).join('.') : null;
    const [view, task] = fx.querySelectorAll('.ask-from-l');
    const part = fx.querySelector('.pt');
    const placed = await (${PLACE})(fx, 'center', [view, task, part]);
    const vr = view.getClientRects()[0], tr = [...task.getClientRects()].at(-1), pr = part.getBoundingClientRect();
    // A rect of an inline box holds its padding: its words' middle is the middle of what is left.
    const mid = (el, r) => { const s = getComputedStyle(el); const t = parseFloat(s.paddingTop), b = parseFloat(s.paddingBottom); return r.top + t + (r.height - t - b) / 2; };
    const words = (el, r) => r.bottom - parseFloat(getComputedStyle(el).paddingBottom);
    const tx = tr.left + Math.min(tr.width / 2, 24), ty = mid(task, tr), boxMid = (tr.top + tr.bottom) / 2;
    const vx = vr.left + Math.min(vr.width / 2, 24), vy = mid(view, vr);
    const at = (x, y) => document.elementFromPoint(x, y);
    const on = (el, x, y) => { const a = at(x, y); return !!a && (a === el || el.contains(a)); };
    const out = {
      placed,
      pads: [getComputedStyle(view).paddingTop + ' ' + getComputedStyle(view).paddingBottom, getComputedStyle(task).paddingTop + ' ' + getComputedStyle(task).paddingBottom],
      taskBelow: on(task, tx, ty + 21), viewAbove: on(view, vx, vy - 21), taskMiddle: on(task, tx, ty),
      // The box's full reach: 21px under the middle of its 44px+ box (words and their 29px), how far under the words.
      taskBoxBelow: on(task, tx, boxMid + 21), taskBoxBelowAt: name(at(tx, boxMid + 21)),
      boxBelowWords: Math.round((boxMid + 21 - words(task, tr)) * 10) / 10,
      gap: Math.round((pr.top - words(task, tr)) * 10) / 10,
      partTop: on(part, tx, pr.top + 2), partTopAt: name(at(tx, pr.top + 2)),
      partPosition: getComputedStyle(part).position,
    };
    // R5: a key pressed first, so focusing it shows the ring as a keyboard's would. N6: no ring, so its underline
    // takes the cue: its colour at rest (35% of the text's), then the text's own and 2px while focused.
    const rest = getComputedStyle(task).textDecorationColor;
    task.focus();
    const ring = task.getClientRects()[0];
    const fs = getComputedStyle(task);
    out.focus = { visible: task.matches(':focus-visible'), pad: fs.paddingTop + ' ' + fs.paddingBottom, h: Math.round(ring.height * 10) / 10, outline: fs.outlineStyle, shadow: fs.boxShadow, below: on(task, tx, ty + 21), rest, deco: fs.textDecorationColor, color: fs.color, thick: fs.textDecorationThickness };
    if (!${J(keep)}) task.blur();
    return out;
  } finally {
    if (!${J(keep)}) fx.remove();
  }
})()`;

/** Takes away every fixture kept on screen for its picture, and gives back what one stood in for. */
const DROP_FX = `(() => {
  document.activeElement?.closest?.('.stage3-fx') && document.activeElement.blur();
  for (const e of document.querySelectorAll('.stage3-fx')) e.remove();
  for (const e of document.querySelectorAll('[data-stage3-hid]')) { e.style.display = ''; delete e.dataset.stage3Hid; }
  return true;
})()`;

/**
 * N7: what an ask brings (`ul.ask-att`: a picture and a file, as AttachedStrip draws them) straight under its origin's
 * line, with no lead, updates or blocks between: one card whose line has one link (its thread), one with two (its
 * thread then its task). The line's last link reaches 21px under its words' middle and its first 21px over; a tap 2px
 * into each attachment, 8px in from its left, at its middle and 8px in from its right (clear of its rounded corners),
 * is the attachment's, never the link's reach, and so is a tap inside the list's top at the last link's own x, in
 * the band where that link's reach meets the list if they meet (`overlap`), else 2px in (as VIEW_CARD's `partTop`); the
 * list starts 13px (one link) or 27px (two) under the words, positioned so it stands over that reach.
 */
const ATT_CARD = (afterExpr, keep = false) => `(async () => {
  const after = ${afterExpr};
  if (!after) return null;
  const card = (title, line) => {
    const fx = document.createElement('article');
    fx.className = 'ask stage3-fx';
    fx.setAttribute('aria-label', title);
    fx.innerHTML = '<h3><span>' + title + '</span><span class="ask-end"><button type="button" class="ib" aria-label="Fixture control">x</button></span></h3>' +
      '<p class="q wh ask-from">' + line + '</p>' +
      '<ul class="ask-att" aria-label="Attached"><li><button type="button" class="ask-att-pic" aria-label="Open dashboard.png" title="dashboard.png"></button></li>' +
      '<li><button type="button" class="ask-att-c" title="proxy-restart-plan.md"><span class="one">proxy-restart-plan.md</span></button></li></ul>' +
      '<div class="pt"><div class="akm"><p>Restart it now?</p></div></div>';
    return fx;
  };
  const one = card('Restart the staging proxy?', '<span>Hive</span><span> in </span><a class="ask-from-l" href="#fx-thread">Ship the proxy fix</a>');
  const two = card('Rotate the proxy keys?', '<span>Hive</span><span> in </span><a class="ask-from-l" href="#fx-thread">Ship the proxy fix</a><span>, about </span><a class="ask-from-l" href="#fx-task">Rotate the keys before Friday</a>');
  after.after(one, two);
  try {
    const placed = await (${PLACE})(one, 'start', [one, two].flatMap((fx) => [...fx.querySelectorAll('.ask-from-l'), fx.querySelector('.ask-att')]));
    const name = (el) => el ? el.tagName.toLowerCase() + '.' + String(el.className?.baseVal ?? el.className).trim().split(/\\s+/).join('.') : null;
    const on = (el, x, y) => { const a = document.elementFromPoint(x, y); return !!a && (a === el || el.contains(a)); };
    const mid = (el, r) => { const s = getComputedStyle(el); const t = parseFloat(s.paddingTop), b = parseFloat(s.paddingBottom); return r.top + t + (r.height - t - b) / 2; };
    const words = (el, r) => r.bottom - parseFloat(getComputedStyle(el).paddingBottom);
    return [one, two].map((fx) => {
      const ls = [...fx.querySelectorAll('.ask-from-l')];
      const first = ls[0], last = ls.at(-1);
      const fr = first.getClientRects()[0], lr = [...last.getClientRects()].at(-1);
      const fx0 = fr.left + Math.min(fr.width / 2, 24), lx = lr.left + Math.min(lr.width / 2, 24);
      const ly = mid(last, lr);
      const ul = fx.querySelector('.ask-att');
      const ur = ul.getBoundingClientRect();
      const chips = [...ul.querySelectorAll(':scope > li > :is(a, button)')].map((c) => {
        const r = c.getBoundingClientRect();
        const xs = [r.left + 8, r.left + r.width / 2, r.right - 8];
        const miss = xs.filter((x) => !on(c, x, r.top + 2)).map((x) => [Math.round(x), name(document.elementFromPoint(x, r.top + 2))]);
        return { el: name(c), h: Math.round(r.height * 10) / 10, top: Math.round(r.top * 10) / 10, own: miss.length === 0, miss };
      });
      return {
        placed,
        links: ls.length,
        pads: ls.map((l) => getComputedStyle(l).paddingTop + ' ' + getComputedStyle(l).paddingBottom),
        lastBelow: on(last, lx, ly + 21), lastMiddle: on(last, lx, ly), firstAbove: on(first, fx0, mid(first, fr) - 21),
        lastBelowAt: name(document.elementFromPoint(lx, ly + 21)),
        // A tap inside the list's top, straight under the last link (its own x): the list's, not the link's reach.
        // Where the link's box (its reach) runs into the list, the tap lands in that band, else 2px in.
        overlap: Math.round((lr.bottom - ur.top) * 10) / 10,
        listTop: on(ul, lx, ur.top + (lr.bottom > ur.top ? Math.min(2, (lr.bottom - ur.top) / 2) : 2)),
        listTopAt: name(document.elementFromPoint(lx, ur.top + (lr.bottom > ur.top ? Math.min(2, (lr.bottom - ur.top) / 2) : 2))),
        gap: Math.round((ur.top - words(last, lr)) * 10) / 10,
        position: getComputedStyle(ul).position,
        chips,
      };
    });
  } finally {
    if (!${J(keep)}) { one.remove(); two.remove(); }
  }
})()`;

/**
 * R2 and N2: a View's ask on its own screen, its origin's line (one line, cut short with an ellipsis: views.css) drawn
 * in place of the seeded origin in the head's row, `view` its View's title and `task` its task's, led by the project's
 * tag (`.akp`) cloned from the seeded origin, as AskView draws it (`tag`). Open thread, Copy ID
 * and More stand over it, in the title's own row, at every width (ask-view.css). Each link's part
 * the clip leaves is probed: it reaches 21px over and under its words' middle, though the line clips; a link the
 * ellipsis hides whole is said, not probed, and `whole` says one the clip leaves uncut. The row's controls take their
 * own taps.
 */
const VIEW_ORIGIN = (keep = false, view = "Open bugs", task = "Triage the stale bugs") => `(async () => {
  const row = document.querySelector('.main.akv .akv-m');
  const real = row?.querySelector(':scope > .akv-from');
  if (!row || !real) return null;
  const fx = document.createElement('p');
  fx.className = 'q akv-from ask-from ask-from-view stage3-fx';
  fx.innerHTML = '<span class="ask-from-v">via view \u201c<a class="ask-from-l" href="#fx-view"></a>\u201d</span><span>, about </span><a class="ask-from-l" href="#fx-task"></a>';
  const tag = real.querySelector(':scope > .akp');
  if (tag) fx.prepend(tag.cloneNode(true));
  const [lv, lt] = fx.querySelectorAll('.ask-from-l');
  lv.textContent = ${J(view)};
  lt.textContent = ${J(task)};
  real.style.display = 'none';
  real.dataset.stage3Hid = '1';
  real.before(fx);
  try {
    fx.scrollIntoView({ block: 'center' });
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const name = (el) => el ? el.tagName.toLowerCase() + '.' + String(el.className?.baseVal ?? el.className).trim().split(/\\s+/).join('.') : null;
    const cs = getComputedStyle(fx);
    const fr0 = fx.getBoundingClientRect();
    const clipL = fr0.left + parseFloat(cs.paddingLeft), clipR = fr0.right - parseFloat(cs.paddingRight);
    const links = [...fx.querySelectorAll('.ask-from-l')].map((a) => {
      const r = a.getClientRects()[0];
      const s = getComputedStyle(a), pt = parseFloat(s.paddingTop), pb = parseFloat(s.paddingBottom);
      const l = Math.max(r.left, clipL), rr = Math.min(r.right, clipR);
      if (rr - l < 8) return { text: a.textContent, clipped: true, whole: false };
      const whole = r.left >= clipL - 0.5 && r.right <= clipR + 0.5;
      const x = l + Math.min((rr - l) / 2, 24), y = r.top + pt + (r.height - pt - pb) / 2;
      const on = (yy) => { const at = document.elementFromPoint(x, yy); return !!at && (at === a || a.contains(at)); };
      return { pad: s.paddingTop + ' ' + s.paddingBottom, text: a.textContent, whole, h: Math.round(r.height * 10) / 10, above: on(y - 21), middle: on(y), below: on(y + 21), hit: [name(document.elementFromPoint(x, y - 21)), name(document.elementFromPoint(x, y + 21))], stack: document.elementsFromPoint(x, y).slice(0, 4).map(name), at: [Math.round(x), Math.round(y)], y };
    });
    const fr = fx.getBoundingClientRect();
    const words = fx.querySelector('.ask-from-v').getClientRects()[0];
    const controls = [...row.querySelectorAll(':scope :is(.ask-src, .cpi, .akd-more)')].filter((e) => e.getBoundingClientRect().width > 0).map((el) => {
      const r = el.getBoundingClientRect();
      const x = r.left + r.width / 2;
      const on = (y) => { const at = document.elementFromPoint(x, y); return !!at && (at === el || el.contains(at)); };
      return { el: name(el), middle: on(r.top + r.height / 2), edge: on(r.top + 6), mid: r.top + r.height / 2, top: r.top };
    });
    const lineMid = (words.top + words.bottom) / 2;
    // The column the row is in (the container its width is asked of, ask-view.css), and whether the title's actions stand
    // over the line, in the title's own row.
    const head = row.closest('.akv-h');
    const hs = head ? getComputedStyle(head) : null;
    const column = head ? Math.round(head.clientWidth - parseFloat(hs.paddingLeft) - parseFloat(hs.paddingRight)) : null;
    const acts = [...document.querySelectorAll('.main.akv .akv-acts :is(.ask-src, .cpi, .akd-more)')].filter((e) => e.getBoundingClientRect().width > 0);
    // A phone's bar has no Copy ID beside a More: it is in More.
    const outside = acts.length >= (document.querySelector('.main.akv > .pgh .akv-acts') ? 2 : 3) && acts.every((e) => e.getBoundingClientRect().bottom <= words.top + 6);
    const rr = row.getBoundingClientRect();
    return {
      column, outside, tag: !!tag,
      // The line's own width against its box's: how much room is left (or short) before the ellipsis cuts.
      need: fx.scrollWidth, room: fx.clientWidth,
      under: controls.length ? Math.round((Math.min(...controls.map((c) => c.top)) - words.bottom) * 10) / 10 : null,
      box: [Math.round(fr.left), Math.round(fr.top), Math.round(fr.width), Math.round(fr.height)],
      clip: cs.overflow + ' ' + cs.whiteSpace, pad: cs.paddingTop + ' ' + cs.paddingBottom, margin: cs.marginTop + ' ' + cs.marginBottom,
      outer: Math.round((fr.height - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom)) * 10) / 10,
      links, controls,
      // How far the line's middle sits off its row's controls' middles (each control in the row with it).
      offCentre: controls.length ? Math.round(Math.max(...controls.map((c) => Math.abs(c.mid - lineMid))) * 10) / 10 : null,
    };
  } finally {
    if (!${J(keep)}) { fx.remove(); real.style.display = ''; delete real.dataset.stage3Hid; }
  }
})()`;

/**
 * The answer bar on the pane's foot (owner's visual sign-off, 20 Dec 2026): the open ask on its own screen, its bar
 * (`.akb`) measured against the pane (`.main.akv`). With `tall` > 0 a block that tall is added to the ask's body (taken
 * away after, unless `keep`), and the bar is read at the top of the scroll, half way and at its end: docked on the
 * pane's foot each time (sticky on a desktop's and an iPad's frame), and at the end 56px or more under the last of the
 * ask's words (24px of the ask's gap and 36px of the bar's margin). `flush` is the pane's bottom less the bar's, `over`
 * how far the pane scrolls past its height, `edges` the bar's left and right less the pane's (its client box),
 * `center` the bar's middle less the pane's.
 */
const FOOT = (tall = 0, keep = false) => `(async () => {
  const main = document.querySelector('.main.akv[data-ask]');
  const a = main?.querySelector(':scope > .akv-a');
  const akb = a?.querySelector(':scope > .akb');
  if (!main || !akb) return null;
  const frames = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const r1 = (v) => Math.round(v * 10) / 10;
  let pad = null;
  if (${J(tall)} > 0) {
    pad = document.createElement('div');
    pad.className = 'stage3-fx stage3-tall';
    pad.style.height = ${J(tall)} + 'px';
    a.querySelector(':scope > .akv-b')?.append(pad);
  }
  try {
    const read = async (top) => {
      main.scrollTop = top;
      await frames();
      const m = main.getBoundingClientRect(), b = akb.getBoundingClientRect();
      const words = [...a.children].filter((e) => e !== akb && e.getBoundingClientRect().height > 0).map((e) => e.getBoundingClientRect().bottom);
      return { top: Math.round(main.scrollTop), flush: r1(m.bottom - b.bottom), clear: words.length ? r1(b.top - Math.max(...words)) : null };
    };
    const s = getComputedStyle(akb), ms = getComputedStyle(main);
    const end = main.scrollHeight - main.clientHeight;
    const b = akb.getBoundingClientRect(), m0 = main.getBoundingClientRect();
    const out = {
      main: ms.display, position: s.position, over: main.scrollHeight - main.clientHeight,
      radius: [s.borderBottomLeftRadius, s.borderBottomRightRadius],
      edges: [r1(b.left - (m0.left + main.clientLeft)), r1(b.right - (m0.left + main.clientLeft + main.clientWidth))],
      // The bar's middle against the pane's (its client box: no scrollbar on a short ask).
      center: r1(b.left + b.width / 2 - (m0.left + main.clientLeft + main.clientWidth / 2)),
      at: [await read(0)],
    };
    if (${J(tall)} > 0) { out.at.push(await read(Math.round(end / 2))); out.at.push(await read(end)); }
    if (!${J(keep)}) main.scrollTop = 0;
    return out;
  } finally {
    if (pad && !${J(keep)}) pad.remove();
  }
})()`;

/**
 * The other two feet on the pane's foot (Review 2 of the owner's fix, P2-1 and P2-2): a secret-only ask's own bar
 * (`.um-secret-bar`, the end of its body's last-child path) and Notice Focus's foot (`.akn-foot`). `pane` and `bar`
 * name them; `box` is where the foot stands: on the pane's edge (`edge`, the secret's bar, as the page's bar) or on
 * its padding (`content`, the notice's sticky foot). With `tall` > 0 a block that tall goes in (taken away after,
 * unless `keep`) just before the foot (`at` 'foot': in the foot's own box, where a secret's sticky bar docks) or just
 * before the ask's parts (`at` 'parts': a long context, as a real tall ask grows, outside the box a secret's bar docks
 * in), and the foot is read at the top of the scroll, half way and at its end. `clear` is the foot's top less the
 * bottom of the box before it; `center` the foot's middle less the pane's, `askCenter` the ask's; `grid` the
 * question's head and body lefts (a wide ask's two-column part).
 */
const EDGE = (pane, bar, box, tall = 0, keep = false, at = 'foot') => `(async () => {
  const main = document.querySelector(${J(pane)});
  const foot = main?.querySelector(${J(bar)});
  if (!main || !foot) return null;
  const frames = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const r1 = (v) => Math.round(v * 10) / 10;
  let pad = null;
  if (${J(tall)} > 0) {
    pad = document.createElement('div');
    pad.className = 'stage3-fx stage3-tall';
    pad.style.height = ${J(tall)} + 'px';
    const parts = main.querySelector(':scope > .akv-a > .akv-b:last-child > .akv-parts:last-child');
    if (${J(at)} === 'parts' && !parts) return null;
    (${J(at)} === 'parts' ? parts : foot).before(pad);
  }
  try {
    const ms = getComputedStyle(main), fs = getComputedStyle(foot);
    const floor = () => { const m = main.getBoundingClientRect(); const edge = m.top + main.clientTop + main.clientHeight; return ${J(box)} === 'content' ? edge - parseFloat(ms.paddingBottom) : edge; };
    const prev = () => { let e = foot.previousElementSibling; while (e && !e.getBoundingClientRect().height) e = e.previousElementSibling; return e; };
    const read = async (top) => {
      main.scrollTop = top;
      await frames();
      const b = foot.getBoundingClientRect(), p = prev();
      return { top: Math.round(main.scrollTop), flush: r1(floor() - b.bottom), clear: p ? r1(b.top - p.getBoundingClientRect().bottom) : null };
    };
    const end = main.scrollHeight - main.clientHeight;
    const m = main.getBoundingClientRect(), b = foot.getBoundingClientRect();
    const mid = m.left + main.clientLeft + main.clientWidth / 2;
    const a = main.querySelector(':scope > .akv-a > .akv-h')?.getBoundingClientRect();
    const h = main.querySelector('.akv-pt:last-child > .akq-h')?.getBoundingClientRect();
    const qb = main.querySelector('.akv-pt:last-child > .akq-b')?.getBoundingClientRect();
    const col = main.querySelector(':scope > .akv-a');
    const out = {
      main: ms.display, position: fs.position, over: end, gap: col ? parseFloat(getComputedStyle(col).rowGap) : null, radius: [fs.borderBottomLeftRadius, fs.borderBottomRightRadius],
      center: r1(b.left + b.width / 2 - mid), askCenter: a ? r1(a.left + a.width / 2 - mid) : null,
      grid: h && qb ? [r1(h.left), r1(qb.left)] : null,
      at: [await read(0)],
    };
    if (${J(tall)} > 0) { out.at.push(await read(Math.round(end / 2))); out.at.push(await read(end)); }
    if (!${J(keep)}) main.scrollTop = 0;
    return out;
  } finally {
    if (pad && !${J(keep)}) pad.remove();
  }
})()`;

/**
 * The cards' shell in the thread: the face that opens a card (`.mc-hit`, said "Open thread: …"), its foot's Stop, a
 * solid status dot, and "Open thread" said once a card.
 */
const CARDS = `(() => {
  const out = { cards: 0, open: [], stop: [], links: [], dots: [], twice: [] };
  const rgb = (c) => (c.match(/rgba?\\(([^)]+)\\)/)?.[1] ?? '').split(',').map((x) => parseFloat(x));
  // A helper is a row of its crew's card (CrewCard.tsx): the whole row opens it, on the phone its one link.
  for (const card of document.querySelectorAll('.th .mc, .th .crw-r')) {
    out.cards++;
    const said = [...card.querySelectorAll('button, a')].filter((b) => b.getBoundingClientRect().width && /^Open thread\\b/.test((b.textContent.trim() || b.getAttribute('aria-label') || '')));
    const self = /\\bOpen thread$/.test(card.getAttribute('aria-label') || '') ? 1 : 0;
    if (said.length + self > 1) out.twice.push((card.dataset.kind || card.className) + ' ' + (said.length + self));
    for (const b of card.querySelectorAll('.mc-hit, .crw-hit')) if (b.getBoundingClientRect().width) (document.querySelector('.phn') ? out.links : out.open).push(Math.round(b.getBoundingClientRect().height * 10) / 10);
    for (const b of card.querySelectorAll('.mc-stop, .crw-stop')) if (b.getBoundingClientRect().width) out.stop.push(Math.round(b.getBoundingClientRect().height * 10) / 10);
    if (card.classList.contains('mc-link')) out.links.push(Math.round(card.getBoundingClientRect().height * 10) / 10);
    for (const el of [card, ...card.querySelectorAll('*')]) {
      const r = el.getBoundingClientRect();
      if (!r.width || r.width > 12 || r.height > 12) continue;
      const s = getComputedStyle(el);
      const c = rgb(s.backgroundColor);
      if (parseFloat(s.borderTopLeftRadius) >= r.width / 2 - 0.5 && c.length >= 3 && (c[3] ?? 1) > 0 && !el.closest('.run')) out.dots.push(el.tagName + '.' + el.className + ' ' + s.backgroundColor);
    }
  }
  return out;
})()`;

/** The composer's clearance from its pane's edges, and anything wider than the screen. */
const CLEARANCE = `(() => {
  const f = document.querySelector('.th form.comp');
  const p = f?.closest('.th');
  const fr = f?.getBoundingClientRect(), pr = p?.getBoundingClientRect();
  const vw = document.documentElement.clientWidth;
  const c = f?.parentElement?.getBoundingClientRect();
  const r1 = (v) => Math.round(v * 10) / 10;
  return { form: !!f, L: f ? r1(fr.left - pr.left) : null, R: f ? r1(pr.right - fr.right) : null, box: c ? [r1(c.left - pr.left), r1(pr.right - c.right)] : null, ml: f ? getComputedStyle(f).marginLeft + ' ' + getComputedStyle(f).marginRight : null, overflow: document.documentElement.scrollWidth > vw + 1 ? document.documentElement.scrollWidth + '>' + vw : '' };
})()`;

/** Text in the thread that says the retired "Needs you". */
const GLOSSARY = `(() => { const th = document.querySelector('.th'); if (!th) return null; const out = []; const w = document.createTreeWalker(th, NodeFilter.SHOW_TEXT); for (let n = w.nextNode(); n; n = w.nextNode()) if (/\\bNeeds\\s+you\\b/i.test(n.textContent)) out.push(n.parentElement.className + ': ' + n.textContent.trim().slice(0, 40)); return out; })()`;

/** Where the page is, said when a wait runs out: its address and screen, and what of the thread and the Inbox it draws. */
const SNAP = `(() => {
  const texts = (sel, n = 6) => [...document.querySelectorAll(sel)].map((e) => e.textContent.trim().slice(0, 48)).slice(0, n);
  return {
    hash: location.hash, size: [innerWidth, innerHeight],
    mains: [...document.querySelectorAll('.main')].map((m) => m.className.trim().split(/\\s+/).join('.') + (m.dataset.ask ? ' ask=' + m.dataset.ask : '') + (m.dataset.notice ? ' notice=' + m.dataset.notice : '')).slice(0, 4),
    thread: document.querySelector('#th-title')?.textContent ?? null, word: document.querySelector('.th span.th-word')?.textContent ?? null,
    cards: [...document.querySelectorAll('.th .mc')].map((c) => c.dataset.kind ?? '').slice(0, 6), asks: texts('.th article.ask h3', 4),
    rows: texts('.ar .l1 .pal-t'), focus: texts('.akv-t', 4), bars: document.querySelectorAll('.um-secret-bar, .akn-foot').length,
  };
})()`;

const CELLS = [
  { width: 1440, height: 900, coarse: false, tag: "1440" },
  { width: 834, height: 1194, coarse: true, tag: "834-coarse" },
  { width: 390, height: 844, coarse: true, tag: "390-coarse" },
];

const results = {};

for (const cell of CELLS) {
  const { width, height, coarse, tag } = cell;
  test(`Stage 3 at ${tag}: the ask card in Light and Dark from the root or the frame, Waiting on you, a finger's floors`, async (t) => {
    const { openApp, synced } = await import("./browser.mjs");
    mkdirSync(SHOTS, { recursive: true });
    const app = await openApp({ width, height, hover: !coarse, signal: t.signal });
    const shot = (name) => app.shot(resolve(SHOTS, `${name}.png`));
    const record = (results[tag] = {});
    // A wait that runs out says which it was and where the page stood (SNAP): a flake names its step, never only "not
    // in time" and the expression.
    const wait = async (what, expr, ms) => {
      try {
        return await app.until(expr, ms);
      } catch (e) {
        const at = await app.run(SNAP).catch((x) => String(x?.message ?? x));
        throw new Error(`${tag}: not in time (${ms} ms): ${what}; the page ${J(at)}`, { cause: e });
      }
    };
    // Does `act` (a row's click, a `__pill.go`) and waits for `expr`, doing it again each `each` ms till it comes: a
    // click on a row drawn again under it, or an address opened before its row reached the page (the screen falls back
    // to the list), is taken again.
    const reach = async (what, act, expr, tries = 4, each = 5_000) => {
      for (let i = 1; ; i++) {
        await app.run(act);
        if (i === tries) return wait(`${what} (done ${tries} times)`, expr, each);
        const v = await app.until(expr, each).catch(() => null);
        if (v) return v;
      }
    };
    try {
      await app.listen();
      await app.run(STAND_INS);
      if (coarse) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "hover", value: "none" }] });
        await app.until(`matchMedia('(pointer: coarse)').matches`);
      }

      step("the seeded worker thread, a helper it started, and a project's Discussion with a helper and a sub-agent");
      const caller = rows(app.hub, "thread").find((t) => t.title === CALLER);
      assert.ok(caller, "the lean seed's worker thread");
      const project = caller.project;
      assert.ok(rows(app.hub, "ask").some((a) => a.title === ASK_TITLE && a.state === "open" && a.blocking), "its blocking approval, open");
      const W = rowId(cmd(app.hub, "thread.create", { project, title: "Trace the header for the caller", harness: "claude-code", parent: { thread: caller.id, as: "helper" } }));
      assert.ok(W, "a helper thread");
      const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Stage 3 discussion", harness: "claude-code" }).answer`);
      assert.equal(made.ok, true, J(made));
      const D = made.output.row.id;
      const DH = rowId(cmd(app.hub, "thread.create", { project, title: "Map the release", harness: "claude-code", parent: { thread: D, as: "helper" } }));
      assert.ok(DH, "the Discussion's helper");
      const now = Date.now();
      const at = now - 5 * 60_000;
      const over = {
        [W]: { state: "running", running_since: now - 3 * 60_000, turn: "trn_w", last_line: "Reading the gateway's header config" },
        [DH]: { state: "running", running_since: now - 2 * 60_000, turn: "trn_dh", last_line: "Reading the changelog" },
        // The Discussion's turn runs and waits on its helper: the helper holds it, so its card offers Stop thread.
        [D]: { state: "running", running_since: now - 4 * 60_000, turn: "trn_d", waits_on_helpers: [DH] },
      };
      const callerPieces = [
        { seq: 900001, at, block: 900001, turn: { mark: "started", harness: "claude-code", model: "claude-opus-5-5" } },
        { seq: 900002, at: at + 1000, block: 900002, entry: { kind: "text", text: "Tracing the header in a helper while the restart waits on you." } },
        { seq: 900003, at: at + 2000, block: 900003, entry: { kind: "helper", thread: W, state: "running" } },
        { seq: 900004, at: at + 3000, block: 900004, turn: { mark: "ended", outcome: "completed" } },
      ];
      const discPieces = [
        { seq: 900101, at, block: 900101, turn: { mark: "started", harness: "claude-code", model: "claude-opus-5-5" } },
        { seq: 900102, at: at + 1000, block: 900102, entry: { kind: "helper", thread: DH, state: "running" } },
        { seq: 900103, at: at + 2000, block: 900103, open: true, entry: { kind: "action", label: "Agent: Audit the sync layer", state: "running", subagent: { id: "s0", task: "Audit the sync layer", steps: 3, state: "running", last: "Reading the list specs", children: [{ id: "s1", task: "Read the list specs", state: "done", steps: 2 }] } } },
      ];
      await app.run(`(Object.assign(window.__over, ${J(over)}), window.__inject[${J(caller.id)}] = ${J(callerPieces)}, window.__inject[${J(D)}] = ${J(discPieces)}, true)`);
      await synced(app, W);
      await synced(app, DH);

      step("the worker thread: its head says Waiting on you, and no Needs you anywhere in it");
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(caller.id)} } })`);
      await wait("the worker thread, its ask card and its helper's card", `!!document.querySelector('#th-title') && !!(${ASK_IN_THREAD}) && !!document.querySelector('.th .crw-r')`, 30_000);
      await app.until(`document.querySelector('.th span.th-word')?.textContent === 'Waiting on you'`, 15_000).catch(() => null);
      const word = await app.run(`document.querySelector('.th span.th-word')?.textContent ?? null`);
      record.word = word;
      assert.equal(word, "Waiting on you", "the head's word while the approval holds the thread");
      assert.deepEqual(await app.run(GLOSSARY), [], "no retired Needs you in the thread");

      for (const mode of ["ink", "paper"]) {
        step(`${tag} ${mode}: the ask card's contrast, its targets, the cards' shell, the composer`);
        await setMode(app, mode, mode);
        await pause(200);
        await app.run(`(${ASK_IN_THREAD}).scrollIntoView({ block: 'center' })`);
        await pause(100);
        const c = await app.run(CONTRAST(ASK_IN_THREAD));
        record[`thread-${mode}`] = { named: c.named, low: c.low, texts: c.all.length };
        assert.ok(c.all.length >= 4, `${tag} ${mode}: the card's words were read: ${J(c.all)}`);
        assert.deepEqual(c.low, [], `${tag} ${mode}: every text in the ask card at least ${AA}:1`);
        for (const k of ["title", "approve", "decline"]) assert.ok(c.named[k], `${tag} ${mode}: the card's ${k}: ${J(c.named)}`);
        for (const [k, p] of Object.entries(c.named)) if (p) assert.ok(p.ratio >= AA, `${tag} ${mode}: ${k} ${J(p)}`);
        const cards = await app.run(CARDS);
        record[`cards-${mode}`] = cards;
        assert.deepEqual(cards.dots, [], `${tag} ${mode}: no solid status dot on a card`);
        assert.deepEqual(cards.twice, [], `${tag} ${mode}: one Open thread a card`);
        const room = await app.run(CLEARANCE);
        record[`composer-${mode}`] = room;
        assert.equal(room.overflow, "", `${tag} ${mode}: nothing wider than the screen`);
        if (coarse) {
          const t = await app.run(TARGETS(ASK_IN_THREAD));
          record[`targets-${mode}`] = t;
          assert.deepEqual(t.small, [], `${tag} ${mode}: every button in the ask card 44px`);
          for (const l of t.links) assert.ok(l.h >= 43.5 && l.above && l.below && l.middle, `${tag} ${mode}: the origin's link ${J(l)}`);
          for (const h of [...cards.open, ...cards.stop, ...cards.links]) assert.ok(h >= 43.5, `${tag} ${mode}: a card's control ${h}px: ${J(cards)}`);
          if (width > 600) assert.ok(cards.open.length >= 1, `${tag}: the helper's Open thread: ${J(cards)}`);
          else assert.ok(cards.links.length >= 1, `${tag}: the helper is one link on the phone: ${J(cards)}`);
          // The card's head (.ask-end: Read aloud, its kind, More, Minimise, whichever it draws) over the origin's line:
          // a tap on its middle and 4px over its bottom is the control's, never the origin link's reach.
          const hits = await app.run(HITS(ASK_IN_THREAD, ".ask-end :is(button, a), .ask-tg", "bottom"));
          record[`thread-hits-${mode}`] = hits;
          // R1: never vacuous: the open ask's head draws Read aloud (the page has a voice of its own).
          assert.ok(hits.controls.length >= 1, `${tag} ${mode}: the card's head draws a control to tap ${J(hits)}`);
          assert.ok(hits.controls.some((h) => /^Read the ask aloud$/.test(h.text)), `${tag} ${mode}: Read aloud in the card's head ${J(hits.controls)}`);
          for (const h of hits.controls) assert.ok(h.middle && h.edge, `${tag} ${mode}: the card's head control ${J(h)}`);
          for (const l of hits.links) assert.ok(l.own && l.h >= 43.5, `${tag} ${mode}: the origin's link on its own words ${J(l)}`);
        }
        // R3, R5 and N6: a View's ask in a thread with no lead; a keyboard's focus on its grown link. Kept on screen,
        // focused, for its picture.
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
        const vc = await app.run(VIEW_CARD(ASK_IN_THREAD, true));
        record[`thread-view-card-${mode}`] = vc;
        assert.ok(vc, `${tag} ${mode}: the View card fixture drawn`);
        assert.ok(vc.placed >= 0, `${tag} ${mode}: the View card fixture settled on screen before it was probed ${J(vc)}`);
        assert.ok(vc.focus.visible, `${tag} ${mode}: the task's link focused as a keyboard focuses it ${J(vc.focus)}`);
        assert.ok(vc.focus.outline === "none" && vc.focus.shadow === "none", `${tag} ${mode}: no ring drawn (no-focus-outline.css) ${J(vc.focus)}`);
        // N6: the cue a keyboard's focus draws instead: its underline in the text's own colour, 2px, never as at rest.
        assert.equal(vc.focus.deco, vc.focus.color, `${tag} ${mode}: the focused link's underline in its text's colour ${J(vc.focus)}`);
        assert.notEqual(vc.focus.deco, vc.focus.rest, `${tag} ${mode}: the focused link's underline unlike its rest ${J(vc.focus)}`);
        assert.equal(vc.focus.thick, "2px", `${tag} ${mode}: the focused link's underline 2px ${J(vc.focus)}`);
        await pause(100);
        await shot(`${tag}-${mode}-focus`);
        await app.run(DROP_FX);
        // N7: what an ask brings, straight under its origin's line. Kept on screen for its picture.
        const att = await app.run(ATT_CARD(ASK_IN_THREAD, true));
        record[`thread-att-card-${mode}`] = att;
        assert.ok(Array.isArray(att) && att.length === 2, `${tag} ${mode}: the attachment card fixtures drawn ${J(att)}`);
        assert.ok(att[0].placed >= 0, `${tag} ${mode}: the attachment card fixtures settled on screen before they were probed ${J(att)}`);
        for (const a of att) {
          assert.equal(a.chips.length, 2, `${tag} ${mode}: a picture and a file attached ${J(a)}`);
          for (const c of a.chips) assert.ok(c.own, `${tag} ${mode}: a tap 2px into an attachment is its own (${a.links} link(s)) ${J(c)} in ${J(a)}`);
          if (coarse) {
            assert.ok(a.lastBelow && a.lastMiddle && a.firstAbove, `${tag} ${mode}: the line's links keep their reach over the attachments (${a.links} link(s)) ${J(a)}`);
            assert.equal(a.position, "relative", `${tag} ${mode}: the attachments stand over the links' reach ${J(a)}`);
            assert.ok(a.listTop, `${tag} ${mode}: a tap 2px into the list under the last link is the list's (${a.links} link(s)) ${J(a)}`);
            for (const c of a.chips) assert.ok(c.h >= 43.5, `${tag} ${mode}: an attachment 44px ${J(c)}`);
            if (a.links === 1) assert.ok(a.gap >= 12.5 && a.gap <= 16, `${tag} ${mode}: the attachments 13px under a one-link line ${J(a)}`);
            else assert.ok(a.gap >= 26.5 && a.gap <= 32, `${tag} ${mode}: the attachments 27px under a two-link line ${J(a)}`);
          }
        }
        await pause(100);
        await shot(`${tag}-${mode}-att-card`);
        await app.run(DROP_FX);
        if (coarse) {
          assert.ok(vc.taskBelow && vc.taskMiddle && vc.viewAbove, `${tag} ${mode}: the View's and the task's links keep their reach ${J(vc)}`);
          assert.ok(vc.taskBoxBelow, `${tag} ${mode}: the task's link takes a tap 21px under its box's middle (its full 29px reach) ${J(vc)}`);
          assert.ok(vc.partTop, `${tag} ${mode}: a tap 2px into the first part is the part's, not the task link's reach ${J(vc)}`);
          assert.ok(vc.focus.pad === "0px 29px" && vc.focus.below, `${tag} ${mode}: the focused link keeps its reach ${J(vc.focus)}`);
          assert.ok(vc.gap >= 26.5 && vc.gap <= 32, `${tag} ${mode}: the first part 27px under a two-link line ${J(vc)}`);
        }
        if (width === 834) {
          assert.ok(room.form && room.L >= 16 && room.R >= 16, `834 ${mode}: the composer 16px clear of the pane on both sides: ${J(room)}`);
          assert.ok(Math.abs(room.L - room.R) <= 1, `834 ${mode}: the same on both sides: ${J(room)}`);
        }
        await app.run(`(${ASK_IN_THREAD}).scrollIntoView({ block: 'center' })`);
        await pause(100);
        await shot(`${tag}-${mode}`);
      }

      step(`${tag}: Light said by the frame alone (the root Dark), and by the root with a Dark frame: each reads in its own mode`);
      for (const [root, frame, name] of [["ink", "paper", "frame-paper"], ["paper", "ink", "root-paper-frame-ink"]]) {
        await setMode(app, root, frame);
        await pause(200);
        await app.run(`(${ASK_IN_THREAD}).scrollIntoView({ block: 'center' })`);
        const c = await app.run(CONTRAST(ASK_IN_THREAD));
        record[`thread-${name}`] = { named: c.named, low: c.low };
        assert.deepEqual(c.low, [], `${tag} ${name}: every text in the ask card at least ${AA}:1`);
        for (const [k, p] of Object.entries(c.named)) if (p) assert.ok(p.ratio >= AA, `${tag} ${name}: ${k} ${J(p)}`);
        // The card's own text colour is the frame's mode's: Light's ink in a Light frame, Dark's paper in a Dark one.
        const text = await app.run(`getComputedStyle(${ASK_IN_THREAD}).getPropertyValue('--u-text').trim().toLowerCase()`);
        record[`text-${name}`] = text;
        assert.equal(text, name === "frame-paper" ? "#121311" : "#f4f4f1", `${tag} ${name}: --u-text in the card`);
        if (name === "frame-paper") await shot(`${tag}-frame-paper`);
      }

      step(`${tag}: the Discussion's helper and sub-agent cards`);
      await setMode(app, "ink", "ink");
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(D)} } })`);
      await wait("the Discussion, its helper's and its sub-agent's cards", `document.querySelector('#th-title')?.textContent?.includes('Stage 3 discussion') && !!document.querySelector('.th .crw-r') && !!document.querySelector('.th .mc[data-kind=subagent]')`, 30_000);
      for (const mode of ["ink", "paper"]) {
        await setMode(app, mode, mode);
        await pause(200);
        const cards = await app.run(CARDS);
        record[`discussion-${mode}`] = cards;
        assert.deepEqual(cards.dots, [], `${tag} ${mode} discussion: no solid status dot`);
        assert.deepEqual(cards.twice, [], `${tag} ${mode} discussion: one Open thread a card`);
        if (coarse) for (const h of [...cards.open, ...cards.stop, ...cards.links]) assert.ok(h >= 43.5, `${tag} ${mode} discussion: ${J(cards)}`);
        // Held by its turn, the helper's face opens it and its foot offers Stop thread (on the desktop frame; on the phone
        // each card is one link into its thread, its Stop there).
        if (width > 600) assert.ok(cards.open.length >= 2 && cards.stop.length >= 1, `${tag} ${mode} discussion: Open thread on both cards, the helper's Stop: ${J(cards)}`);
        else assert.ok(cards.links.length >= 2, `${tag} ${mode} discussion: one link a card on the phone: ${J(cards)}`);
        const c = await app.run(CONTRAST(`document.querySelector('.th .msgs') ?? document.querySelector('.th')`));
        record[`discussion-contrast-${mode}`] = c.low;
        assert.deepEqual(c.low, [], `${tag} ${mode} discussion: every text at least ${AA}:1`);
        assert.equal((await app.run(CLEARANCE)).overflow, "", `${tag} ${mode} discussion: nothing wider than the screen`);
        await shot(`${tag}-${mode}-discussion`);
      }

      // The answer bar on the pane's foot whatever the ask's length (owner's visual sign-off, 20 Dec 2026): a short
      // ask's bar meets the pane's foot with nothing to scroll; on a desktop's and an iPad's frame it stays docked
      // (sticky, square at its foot, end to end across the pane), and a tall ask keeps it on the foot from the top of the
      // scroll to its end, 56px or more under the ask's words there (the phone's ends the ask, on the foot at the end).
      // The tall ask's end is pictured, then put back.
      const foot = async (w, cell, mode) => {
        const what = `${cell} ${mode} Inbox`;
        const f = await app.run(FOOT());
        record[`inbox-foot-${w}-${mode}`] = f;
        assert.ok(f, `${what}: the open ask's answer bar drawn`);
        assert.equal(f.main, "flex", `${what}: the pane a column, the ask filling it ${J(f)}`);
        assert.ok(Math.abs(f.at[0].flush) <= 1, `${what}: a short ask's bar on the pane's foot ${J(f)}`);
        assert.ok(f.over <= 1, `${what}: a short ask leaves nothing to scroll ${J(f)}`);
        if (w > 600) {
          assert.equal(f.position, "sticky", `${what}: the bar docked ${J(f)}`);
          assert.deepEqual(f.radius.map(parseFloat), [0, 0], `${what}: the bar square at its foot ${J(f)}`);
          assert.ok(Math.abs(f.edges[0]) <= 1 && Math.abs(f.edges[1]) <= 1, `${what}: the bar end to end across the pane ${J(f)}`);
          assert.ok(Math.abs(f.center) <= 2, `${what}: the bar centred in the pane ${J(f)}`);
        }
        const t = await app.run(FOOT(1600, true));
        record[`inbox-foot-tall-${w}-${mode}`] = t;
        assert.ok(t && t.at.length === 3 && t.over > 200, `${what} (a tall ask): it scrolls ${J(t)}`);
        // Docked on a desktop's and an iPad's frame from the top of the scroll; the phone's bar ends the ask, on the
        // pane's foot at the end of the scroll.
        for (const p of w > 600 ? t.at : t.at.slice(-1)) assert.ok(Math.abs(p.flush) <= 1, `${what} (a tall ask): the bar on the pane's foot at ${p.top} ${J(t)}`);
        assert.ok(t.at[2].clear >= 56, `${what} (a tall ask): 56px or more under its words at the end ${J(t)}`);
        if (w > 600) assert.equal(t.position, "sticky", `${what} (a tall ask): the bar docked ${J(t)}`);
        await pause(100);
        await shot(`${cell}-${mode}-inbox-tall-end`);
        await app.run(`(${DROP_FX}, document.querySelector('.main.akv[data-ask]').scrollTop = 0, true)`);
        await pause(100);
      };

      step(`${tag}: the ask on its own screen from the Inbox, unchanged`);
      await setMode(app, "ink", "ink");
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await wait("the ask's row in the Inbox", `[...document.querySelectorAll('.ar .l1 .pal-t')].some((e) => e.textContent === ${J(ASK_TITLE)})`, 20_000);
      await reach(
        "the ask on its own screen, opened from its Inbox row",
        `([...document.querySelectorAll('.ar')].find((e) => e.querySelector('.l1 .pal-t')?.textContent === ${J(ASK_TITLE)})?.click(), true)`,
        `(() => { const v = ${ASK_VIEW}; return !!v && [...v.querySelectorAll('.akv-t')].some((h) => h.textContent === ${J(ASK_TITLE)}); })()`,
      );
      for (const mode of ["ink", "paper"]) {
        await setMode(app, mode, mode);
        await pause(200);
        const c = await app.run(CONTRAST(ASK_VIEW));
        record[`inbox-${mode}`] = { named: c.named, low: c.low };
        assert.deepEqual(c.low, [], `${tag} ${mode} Inbox: every text at least ${AA}:1`);
        if (coarse) {
          const t = await app.run(TARGETS(ASK_VIEW));
          record[`inbox-targets-${mode}`] = t;
          for (const l of t.links) assert.ok(l.h >= 43.5 && l.above && l.below && l.middle, `${tag} ${mode} Inbox: the origin's link ${J(l)}`);
          // Its thread (its task is the ask's own title, never named twice), reaching over and under its line; the
          // title's row over it (Open thread, Copy ID, More) takes a tap on its middle and 6px under its top all the same.
          assert.ok(t.links.length >= 1, `${tag} ${mode} Inbox: the origin's link ${J(t.links)}`);
          const hits = await app.run(HITS(ASK_VIEW, ".akv-acts :is(.ask-src, .cpi, .akd-more)", "top"));
          record[`inbox-hits-${mode}`] = hits;
          // On a phone Copy ID is in More, never beside it.
          assert.ok(hits.controls.length >= (width < 600 ? 2 : 3), `${tag} ${mode} Inbox: Open thread, Copy ID and More drawn ${J(hits)}`);
          for (const h of hits.controls) assert.ok(h.middle && h.edge, `${tag} ${mode} Inbox: ${h.text} ${J(h)}`);
          for (const l of hits.links) assert.ok(l.own && l.h >= 43.5, `${tag} ${mode} Inbox: the origin's link on its own words ${J(l)}`);
        }
        assert.equal((await app.run(CLEARANCE)).overflow, "", `${tag} ${mode} Inbox: nothing wider than the screen`);
        await foot(width, tag, mode);
        await shot(`${tag}-${mode}-inbox`);
        // R2 and N2: a View's origin line, led by its project's tag and cut short to one line: on a column of 560px or
        // less (a phone's; a portrait tablet's beside the sidebar, 477 at 834) a row of its own, its task's link never
        // cut off whole and the controls under it; on a wider one (a landscape tablet's at 1194, a desktop's), in the
        // row beside them, centred on it. Under a finger its links keep their reach and lay no dead band over the
        // controls. Then the same with a long View title: on the portrait tablet's row both its links read whole.
        const viewOrigin = async (w, cell, suffix, args) => {
          const vo = await app.run(VIEW_ORIGIN(true, ...args));
          const what = `${cell} ${mode} Inbox${suffix ? " (a long View title)" : ""}`;
          record[`inbox-view-origin${cell === tag ? "" : `-${w}`}${suffix}-${mode}`] = vo;
          assert.ok(vo, `${what}: the View origin fixture drawn`);
          assert.ok(vo.tag, `${what}: the project's tag leads the View line, as AskView draws it ${J(vo)}`);
          // The title's row holds the actions at every width: the View line has the row under it to itself.
          assert.ok(Number.isFinite(vo.column), `${what}: the head's column measured ${J(vo)}`);
          assert.ok(vo.outside, `${what}: Open thread, Copy ID and More over the View line, in the title's row ${J(vo)}`);
          if (!suffix || w >= 834) assert.ok(vo.links.length === 2 && vo.links.every((l) => !l.clipped), `${what}: neither of the View line's links cut off whole ${J(vo.links)}`);
          if (coarse) {
            assert.ok(vo.outer <= 24, `${what}: the line's own room unchanged by its reach ${J(vo)}`);
            assert.ok(vo.links.some((l) => !l.clipped), `${what}: a View line's link left to probe ${J(vo)}`);
            for (const l of vo.links) if (!l.clipped) assert.ok(l.h >= 43.5 && l.above && l.middle && l.below, `${what}: the View line's link ${J(l)} in ${J({ box: vo.box, pad: vo.pad, margin: vo.margin })}`);
          }
          await pause(100);
          await shot(`${cell}-${mode}-inbox-view-origin${suffix}`);
          await app.run(DROP_FX);
        };
        for (const [suffix, args] of [["", []], ["-long", [LONG_VIEW, LONG_TASK]]]) await viewOrigin(width, tag, suffix, args);
        // The same iPad turned landscape (1194 by 834, the same finger), the ask still open: its column is wider than
        // 560px, so the View line keeps the row beside its controls there. Then back to portrait.
        if (width === 834) {
          const at = (w, h) => app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
          await at(1194, 834);
          try {
            await wait("the iPad turned landscape", `innerWidth === 1194 && innerHeight === 834`, 10_000);
            await pause(300);
            await foot(1194, "1194-coarse", mode);
            await shot(`1194-coarse-${mode}-inbox`);
            await viewOrigin(1194, "1194-coarse", "", []);
          } finally {
            await at(width, height);
            await wait("the iPad back in portrait", `innerWidth === ${width} && innerHeight === ${height}`, 10_000);
            await pause(300);
          }
        }
      }

      // The other two feet (Review 2 of the owner's fix): a secret-only ask's own bar and Notice Focus's foot, short
      // and tall, on the pane's foot at every width, in Ink and Paper; the 834 cell turns the iPad landscape (1194) for
      // each.
      step(`${tag}: a secret-only ask's bar and Notice Focus's foot on the pane's foot`);
      const secret = (() => {
        const title = `Add the bank's token ${tag}`;
        const out = cmd(app.hub, "ask.raise", { title, context: "The statement import needs it.", parts: [{ id: "s", kind: "secret", name: `bank-token-${tag}`, what: "A token to read the statements with", service: "The bank" }] }, caller.id);
        return out?.result?.output?.ask?.id ?? out?.output?.ask?.id ?? rowId(out) ?? rows(app.hub, "ask").find((x) => x.title === title)?.id;
      })();
      assert.ok(secret, `${tag}: the secret-only ask raised`);
      const posted = cmd(app.hub, "notice.post", { project, thread: caller.id, text: `The receipts are filed ${tag}`, key: `stage3-foot-${tag}` }, caller.id);
      const notice = rowId(posted) ?? J(posted).match(/"(ntc_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1] ?? rows(app.hub, "notice").find((n) => n.key === `stage3-foot-${tag}`)?.id;
      assert.ok(notice, `${tag}: the notice posted ${J(posted).slice(0, 300)}`);
      // Both raised by the hub's own CLI: in the page's copy before either screen is opened at their addresses.
      await synced(app, secret, { kind: "ask", ms: 15_000 }).catch(() => null);
      await synced(app, notice, { kind: "notice", ms: 15_000 }).catch(() => null);
      const SPANE = `.main.akv[data-ask="${secret}"]`;
      const SBAR = ":scope > .akv-a > .akv-b:last-child > .akv-parts:last-child > .akv-pt:last-child > .akq-b > .um-secret-stick:last-child > .um-secret-bar";
      const NPANE = `.main.akv.akn-focus[data-notice="${notice}"]`;
      const NFOOT = ":scope > .akv-a > .akn-foot";
      const feet = async (w, cell, mode) => {
        // A secret-only ask: its bar on the pane's edge, docked (sticky, square at its foot) beyond the phone; the
        // ask centred; 19px or more of the secret's 20px gap over
        // the bar at a tall ask's end.
        await reach("the secret-only ask on its own screen", `__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(secret)} } })`, `!!document.querySelector(${J(`${SPANE} .um-secret-stick > .um-secret-bar`)})`);
        await pause(300);
        let what = `${cell} ${mode} a secret-only ask`;
        const s0 = await app.run(EDGE(SPANE, SBAR, "edge"));
        record[`secret-foot-${w}-${mode}`] = s0;
        assert.ok(s0, `${what}: its bar ends the ask's body`);
        assert.equal(s0.main, "flex", `${what}: the pane a column ${J(s0)}`);
        assert.ok(Math.abs(s0.at[0].flush) <= 1 && s0.over <= 1, `${what}: a short ask's bar on the pane's edge, nothing to scroll ${J(s0)}`);
        if (w > 600) {
          assert.equal(s0.position, "sticky", `${what}: the bar docked ${J(s0)}`);
          assert.deepEqual(s0.radius.map(parseFloat), [0, 0], `${what}: the bar square at its foot ${J(s0)}`);
          assert.ok(Math.abs(s0.askCenter) <= 2, `${what}: the ask centred in the pane ${J(s0)}`);
        }
        // Tall in its own box (a long field): the bar docked within its part, on the pane's edge all the way down.
        const s1 = await app.run(EDGE(SPANE, SBAR, "edge", 1600, true));
        record[`secret-foot-tall-${w}-${mode}`] = s1;
        assert.ok(s1 && s1.at.length === 3 && s1.over > 200, `${what} (tall): it scrolls ${J(s1)}`);
        for (const p of w > 600 ? s1.at : s1.at.slice(-1)) assert.ok(Math.abs(p.flush) <= 1, `${what} (tall): the bar on the pane's edge at ${p.top} ${J(s1)}`);
        assert.ok(s1.at[2].clear >= 19, `${what} (tall): 19px or more over the bar at the end ${J(s1)}`);
        await app.run(`(${DROP_FX}, document.querySelector(${J(SPANE)}).scrollTop = 0, true)`);
        await pause(150);
        // Tall as a real ask grows (a long context over its parts, outside the box the bar docks in): the bar comes
        // into view at the ask's end and ends it on the pane's edge, its 20px over it kept. Its place at the top of the
        // scroll (under the fold: it docks within its part only, ask-view.css) is recorded, not asserted.
        const s2 = await app.run(EDGE(SPANE, SBAR, "edge", 1600, true, "parts"));
        record[`secret-foot-context-${w}-${mode}`] = s2;
        assert.ok(s2 && s2.at.length === 3 && s2.over > 200, `${what} (long context): it scrolls ${J(s2)}`);
        if (w > 600) assert.ok(Math.abs(s2.at[2].flush) <= 1, `${what} (long context): the bar on the pane's edge at the end ${J(s2)}`);
        assert.ok(s2.at[2].clear >= 19, `${what} (long context): 19px or more over the bar at the end ${J(s2)}`);
        await app.run(`(${DROP_FX}, document.querySelector(${J(SPANE)}).scrollTop = 0, true)`);
        await pause(150);
        await shot(`${cell}-${mode}-inbox-secret`);
        // Notice Focus: its foot on the pane's edge, as the ask's bar (docked over a tall notice), centred, the
        // notice's own gap over it at a tall notice's end: 24px, a phone's 16 (its column is short, ask-view.css).
        await reach("the notice on its own screen (Notice Focus)", `__pill.go({ project: ${J(project)}, screen: { kind: "needs", notice: ${J(notice)} } })`, `!!document.querySelector(${J(`${NPANE} .akn-foot .akn-actions .btn`)})`);
        await pause(300);
        what = `${cell} ${mode} Notice Focus`;
        const n0 = await app.run(EDGE(NPANE, NFOOT, "edge"));
        record[`notice-foot-${w}-${mode}`] = n0;
        assert.ok(n0, `${what}: its foot drawn`);
        assert.equal(n0.main, "flex", `${what}: the pane a column ${J(n0)}`);
        assert.ok(Math.abs(n0.at[0].flush) <= 1 && n0.over <= 1, `${what}: a short notice's foot on the pane's edge, nothing to scroll ${J(n0)}`);
        assert.equal(n0.position, "sticky", `${what}: the foot docked ${J(n0)}`);
        if (w > 600) assert.ok(Math.abs(n0.center) <= 2, `${what}: the foot centred in the pane ${J(n0)}`);
        const n1 = await app.run(EDGE(NPANE, NFOOT, "edge", 1600, true));
        record[`notice-foot-tall-${w}-${mode}`] = n1;
        assert.ok(n1 && n1.at.length === 3 && n1.over > 200, `${what} (tall): it scrolls ${J(n1)}`);
        for (const p of n1.at) assert.ok(Math.abs(p.flush) <= 1, `${what} (tall): the foot on the pane's padding at ${p.top} ${J(n1)}`);
        assert.equal(n1.gap, w > 600 ? 24 : 16, `${what} (tall): the notice's own gap ${J(n1)}`);
        assert.ok(n1.at[2].clear >= n1.gap - 1, `${what} (tall): the notice's ${n1.gap}px over the foot at the end ${J(n1)}`);
        await app.run(`(${DROP_FX}, document.querySelector(${J(NPANE)}).scrollTop = 0, true)`);
        await pause(150);
        await shot(`${cell}-${mode}-inbox-notice`);
      };
      for (const mode of ["ink", "paper"]) {
        await setMode(app, mode, mode);
        await pause(200);
        await feet(width, tag, mode);
        if (width === 834) {
          const at = (w, h) => app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
          await at(1194, 834);
          try {
            await wait("the iPad turned landscape", `innerWidth === 1194 && innerHeight === 834`, 10_000);
            await pause(300);
            await feet(1194, "1194-coarse", mode);
          } finally {
            await at(width, height);
            await wait("the iPad back in portrait", `innerWidth === ${width} && innerHeight === ${height}`, 10_000);
            await pause(300);
          }
        }
      }

      const errors = app.said.filter((s) => s.level === "error");
      record.errors = errors.length;
      assert.deepEqual(errors, [], `${tag}: no console errors: ${J(errors)}`);
    } finally {
      console.log(`stage3 ${tag}: ${J(record)}`);
      await app.close();
    }
  });
}
