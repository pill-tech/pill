// The sidebar's rows as the owner chose them (Option B, waves/active #59477): a corner of half a one-line row, so one
// line is a true pill and two a soft shape; 16px at both ends of a row's words, in the list and in an open fold; a
// two-line title in even lines; and one start edge and one end edge for everything the column holds, in every state a
// row takes: at rest, hovered, swiped either way, renamed, a draft, snoozed, settled. The phone keeps its 16px edge
// (8 outside a row, 8 inside) and takes the corner and the even lines.
//
// Measured in the running app on a real hub: a desktop (1440x900, a mouse), an iPad on its side under a finger and with
// a Magic Keyboard's trackpad (1366x1024), an iPad upright (834x1194) and a phone (390x844), left to right and right to
// left. SHOTS=<folder> takes the same states' pictures too, dark and light.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { openAppWithRoom } from "./browser.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** An iPad with a Magic Keyboard: a finger first, a pointer that hovers besides. Blink takes these at launch alone. */
const TRACKPAD = "--blink-settings=primaryHoverType=1,availableHoverTypes=2,primaryPointerType=2,availablePointerTypes=6";
const VIEWS = [
  { view: "desktop", width: 1440, height: 900, hovers: true, r: 16 },
  { view: "ipad-landscape", width: 1366, height: 1024, finger: true, r: 22 },
  { view: "ipad-trackpad", width: 1366, height: 1024, hovers: true, trackpad: true, r: 22 },
  { view: "ipad-portrait", width: 834, height: 1194, finger: true, r: 22 },
  { view: "phone", width: 390, height: 844, finger: true, phone: true, r: 22 },
].filter((v) => !process.env.VIEWS || process.env.VIEWS.split(",").includes(v.view));

const LONG = "Keep the reading column steady when the side panel opens";
const SHORT = "Voice notes";
/** Past two lines on every screen, the phone's 390 too: cut at the second. */
const LONGEST = "Compare every onboarding draft with the support team's notes, then fold the answers back into the guide before the next review";
const PINNED = "Release checklist";
const SETTLED = "Fix Composer Left Padding Under Capsules (desk-in)";
const SNOOZED = "Compare the two onboarding drafts with the support team's notes";
const RUNNING = "Measure first paint on a cold start across slow networks";
const DRAFT = "Draft the changelog";
/** Minutes since each last took a turn, as the page is told them (every seeded turn ends as the app starts). */
const AGO = { [PINNED]: 2885, [LONG]: 65, [SHORT]: 4, [SETTLED]: 37, "Old icon set": 11520 };

const COL = ".app.r27 > .col";

function seed(app) {
  const call = (args) => JSON.parse(execFileSync(HUB, [...args, "--data", app.hub], { maxBuffer: 1 << 28 }).toString());
  const cmd = (name, args) => {
    const r = call(["cmd", name, J(args)]);
    assert.notEqual(r.ok, false, `${name}: ${J(r).slice(0, 300)}`);
    return r?.result?.output?.row?.id ?? r?.output?.row?.id ?? r?.result?.row?.id ?? r?.row?.id ?? null;
  };
  const rows = (kind) => call(["get", "rows", J({ kind })]).result.map((r) => r.row);
  const project = cmd("project.create", { name: "Meridian" });
  const place = rows("place").find((p) => p.name === "This Mac")?.id;
  const talk = (title, text) => {
    const id = cmd("thread.create", { project, title, harness: "claude-code", ...(place ? { place } : {}) });
    if (text) cmd("thread.send", { thread: id, text });
    return id;
  };
  const ids = {};
  // Newest first: the last made stands on top. Seven stay in the list unpinned, one past its six, so Show 1 more is drawn.
  for (const t of ["Trim the release notes", "Rework the invite mail", "Plan the docs sweep", "Search ranking notes", "Old icon set", SETTLED, SNOOZED, LONGEST, SHORT, LONG, PINNED]) ids[t] = talk(t, "Look into it.");
  const wait = async () => {
    const end = Date.now() + 120_000;
    for (;;) {
      const now = rows("thread").filter((t) => Object.values(ids).includes(t.id));
      if (now.every((t) => !t.turn && t.last_turn && !["running", "queued"].includes(t.state))) return;
      assert.ok(Date.now() < end, `the seeded turns ended: ${J(now.map((t) => [t.title, t.state]))}`);
      await sleep(500);
    }
  };
  return wait().then(() => {
    for (const t of rows("thread")) if (t.project === project && !Object.values(ids).includes(t.id) && !t.turn) cmd("thread.archive", { thread: t.id });
    cmd("thread.pin", { thread: ids[PINNED], on: true });
    for (const t of ["Old icon set", SETTLED]) cmd("thread.archive", { thread: ids[t] });
    cmd("thread.snooze", { thread: ids[SNOOZED], until: Date.now() + 7 * 86_400_000 });
    for (const title of ["Composer feels right on every screen size", "Faster first load"]) cmd("outcome.create", { project, title });
    cmd("outcome.park", { outcome: cmd("outcome.create", { project, title: "Offline reading" }), wake: Date.now() + 7 * 86_400_000 });
    for (const title of ["Attachments open where they were dropped, on every screen", "One clock"]) cmd("outcome.close", { outcome: cmd("outcome.create", { project, title }) });
    ids[RUNNING] = talk(RUNNING, "show me a long stream 900");
    return { project, ids, stop: () => cmd("thread.interrupt", { thread: ids[RUNNING] }) };
  });
}

let loads = 0;
/** The project's list with every fold open, beside the thread `current` (a phone: the list alone). */
async function open(app, v, s, { mode = "ink", dir = "ltr", current = SETTLED } = {}) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: !!v.phone });
  if (!v.trackpad) {
    await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    const [hover, pointer] = v.finger ? ["none", "coarse"] : ["hover", "fine"];
    await app.send("Emulation.setEmulatedMedia", { features: [["hover", hover], ["any-hover", hover], ["pointer", pointer], ["any-pointer", pointer]].map(([name, value]) => ({ name, value })) });
  }
  await app.run(`(localStorage.setItem('pill:draft:new:${s.project}', ${J(DRAFT)}), localStorage.setItem('pill:draft:${s.ids["Search ranking notes"]}', 'and one more'), true)`);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&load=${++loads}#/` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && __pill.the().status.caughtUp`, 30_000);
  await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
  const ago = Object.fromEntries(Object.entries(AGO).map(([t, m]) => [s.ids[t], m]));
  await app.run(`(() => {
    const p = __pill.the(), ago = ${J(ago)}, t0 = Date.now();
    const told = (k, id, r) => (r && k === 'thread' && ago[id] !== undefined ? { ...r, last_turn: { ...(r.last_turn ?? {}), at: t0 - ago[id] * 60000 - 5000 } } : r);
    const row = p.row.bind(p), watch = p.watchRow.bind(p);
    p.row = (k, id) => told(k, id, row(k, id));
    p.watchRow = (k, id, fn) => watch(k, id, (r, ...rest) => fn(told(k, id, r), ...rest));
    return true;
  })()`);
  await app.run(`(__pill.go({ project: ${J(s.project)}, screen: { kind: "none" } }), true)`);
  await app.until(`!!document.querySelector('${COL} li.trw')`, 20_000);
  await app.run(`(__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.ids[current])} } }), true)`);
  await app.until(`!!document.querySelector('.th .thh')`, 30_000);
  await sleep(600);
  if (v.phone) {
    await app.run(`(document.querySelector('.th .thh .ib.bk')?.click(), true)`);
    await app.until(`!!document.querySelector('.app.r27.side > .col li.trw')`, 20_000);
  }
  await app.until(`(() => { for (const b of document.querySelectorAll('${COL} .tfl > .cl > .fh[aria-expanded=false]')) b.click(); return document.querySelectorAll('${COL} .tfl-body li.trw').length >= 4 && !!document.querySelector('${COL} .run.mv') && !!document.querySelector('${COL} .tfl-body li.cpw'); })()`, 20_000);
  if (v.hovers) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: dir === "rtl" ? 200 : v.width - 200, y: 60, button: "none" });
  await app.run(`(document.activeElement?.blur?.(), document.querySelector('${COL}').scrollTop = 0, document.fonts.ready.then(() => true))`);
  await sleep(400);
}

/** A thread's row by its title. */
const LI = (title) => `[...document.querySelectorAll('${COL} li.trw')].find((l) => (l.querySelector(':scope > .row > .one')?.textContent ?? l.querySelector('input.row-rn')?.value ?? '').trim() === ${J(title)})`;

/** What every measure below shares: boxes from the start and the end edge, by the words' direction. */
const TOOLS = `
  const col = document.querySelector('${COL}'), cb = col.getBoundingClientRect(), rtl = getComputedStyle(col).direction === 'rtl';
  const r1 = (n) => Math.round(n * 10) / 10, box = (e) => e.getBoundingClientRect(), css = (e, p) => parseFloat(getComputedStyle(e)[p]);
  const seen = (e) => !!e && e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && box(e).height > 0;
  const from = (b, o = cb) => r1(rtl ? o.right - b.right : b.left - o.left), to = (b, o = cb) => r1(rtl ? b.left - o.left : o.right - b.right);
  const text = (e) => {
    const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim() && !n.parentElement.closest('.sr') ? 1 : 2) }), n = w.nextNode();
    const g = document.createRange();
    if (!n) return null;
    g.selectNodeContents(n);
    // A title is measured as far as it shows: a line, or a word wider than its column, is cut at the title's own end (its
    // dir) and runs on past the "…" unseen. Its start is never cut, so one that drifts is still told.
    const c = getComputedStyle(e), o = box(e), l = o.left + parseFloat(c.paddingLeft), z = o.right - parseFloat(c.paddingRight), cut = c.overflowX === 'hidden' && c.textOverflow === 'ellipsis';
    const shown = (b) => { const x = cut && c.direction === 'rtl' ? Math.max(b.left, l) : b.left, y = cut && c.direction === 'ltr' ? Math.min(b.right, z) : b.right; return new DOMRect(x, b.top, Math.max(0, y - x), b.height); };
    const rs = [...g.getClientRects()].map(shown).filter((b) => b.width > 1);
    return rs.length ? { left: Math.min(...rs.map((b) => b.left)), right: Math.max(...rs.map((b) => b.right)), top: rs[0].top, bottom: rs[0].bottom, lines: new Set(rs.map((b) => Math.round(b.top / 4))).size, first: rs[0].width, last: rs.at(-1).width } : null;
  };`;

const REST = `(() => { ${TOOLS}
  const start = [], end = [];
  // A place's icon and a section's stand first, their words after them: the icon's 18px slot is what starts on the edge
  // (a hallmark is drawn 16 in it, 1 in from each side). No icon, as on a finger's wide column's sections: the words do.
  const lead = (words, icon) => { if (!seen(icon)) return text(words); const b = box(icon), less = (18 - b.width) / 2; return { left: b.left - less, right: b.right + less }; };
  const S = (what, b) => b && start.push([what, from(b)]), E = (what, b, less = 0) => b && end.push([what, r1(to(b) + less)]);
  S('project', text(col.querySelector(':scope > .pj .pjn')));
  for (const h of col.querySelectorAll('.cl-h .hf > .one')) if (seen(h)) S('heading ' + h.textContent, lead(h, h.parentElement.querySelector(':scope > .nvi')));
  for (const row of col.querySelectorAll('li > .row')) {
    if (!seen(row) || row.closest('.tfl-body')) continue;
    const one = row.querySelector(':scope > .one'), name = one.textContent.trim().slice(0, 18), more = row.matches('.sb-more');
    S(name, more ? box(row.querySelector('.sb-more-ic')) : lead(one, row.querySelector(':scope > .nvi')));
    for (const x of row.querySelectorAll(':scope > :is(.sb-unread, .sb-meta, .vw-trail)')) if (seen(x)) E('end of ' + name, box(x));
    if (row.parentElement.matches('${COL} > ul:not(.ndl) > li')) for (const n of row.querySelectorAll(':scope > :is(.rc, .np)')) if (seen(n)) E('count of ' + name, box(n));
  }
  for (const li of col.querySelectorAll('li.trw')) {
    const name = li.querySelector('.one').textContent.trim().slice(0, 18), at = li.querySelector(':scope > :is(.tr-at, .wk)'), mk = li.querySelector(':scope > .row > .mk'), pin = li.querySelector(':scope > .pin-rule');
    if (at && seen(at)) E((at.matches('.wk') ? 'wake ' : 'time ') + name, text(at));
    else if (mk && seen(mk)) E('mark ' + name, box(mk));
    if (pin) { S('pin rule', box(pin)); E('pin rule', box(pin)); }
  }
  for (const n of col.querySelectorAll('ol.ord .og-n')) if (seen(n)) E('rank ' + n.textContent.trim(), box(n));
  for (const n of col.querySelectorAll('ol.ord .og-tag')) if (seen(n)) E('Later', text(n));
  const plus = col.querySelector('.hh-e > .add');
  const draft = col.querySelector('li.ndr > .row > .dft');
  if (draft && matchMedia('(any-hover: hover)').matches && !document.querySelector('.app.phn')) E('Draft', text(draft));
  const folds = [...col.querySelectorAll('.tfl')].filter((f) => f.querySelector('.tfl-body')).map((f) => {
    const h = f.querySelector('.fh'), body = f.querySelector('.tfl-body'), s = getComputedStyle(f, '::before'), name = f.querySelector('.fh-lbl').textContent;
    S('mark of ' + name, box(h.querySelector('.fh-ic')));
    E('head of ' + name, box(h), css(h, 'paddingInlineEnd'));
    if (s.content !== 'none' && s.content !== 'normal') { const w = parseFloat(s.width), l = box(f).left + parseFloat(s.left), b = { left: l, right: l + w }; S('hairline', b); E('hairline', b); }
    const rows = [...body.querySelectorAll('li > .row:not(.sb-more)')].filter(seen);
    return { name, label: from(text(h.querySelector('.fh-lbl'))), words: rows.map((r) => from(text(r.querySelector('.one')))), inside: rows.map((r) => from(text(r.querySelector('.one')), box(r))), rail: r1(from(box(body)) + css(body, 'borderInlineStartWidth') / 2), mark: r1(from(box(h.querySelector('.fh-ic'))) + 7), end: rows.map((r) => to(box(r))) };
  });
  const shapes = [...col.querySelectorAll('li > .row, .tfl > .cl > .fh')].filter(seen).map((r) => ({ what: r.textContent.trim().slice(0, 24), h: r1(box(r).height), r: css(r, 'borderTopLeftRadius'), all: new Set(['TopLeft', 'TopRight', 'BottomLeft', 'BottomRight'].map((k) => css(r, 'border' + k + 'Radius'))).size, lines: r.querySelector('.one') ? text(r.querySelector('.one')).lines : 1 }));
  const long = text((${LI(LONG)}).querySelector('.one'));
  const mores = [...col.querySelectorAll('li > .row.sb-more')].filter((r) => seen(r) && !r.closest('.tfl-body')).map((r) => ({ words: r.querySelector('.one').textContent.trim(), at: from(text(r.querySelector('.one'))) }));
  const cut = (${LI(LONGEST)}).querySelector('.one'), cs = getComputedStyle(cut);
  const longest = { h: r1(box(cut.parentElement).height), words: cut.clientHeight, all: cut.scrollHeight, clamp: cs.webkitLineClamp, wrap: cs.textWrapStyle };
  return { rtl, pad: [css(col, 'paddingInlineStart'), css(col, 'paddingInlineEnd')], start, end, folds, shapes, over: col.scrollWidth - col.clientWidth, plusEnd: plus ? to(box(plus.querySelector('svg'))) : null, wrap: getComputedStyle((${LI(LONG)}).querySelector('.one')).textWrapStyle, long, mores, longest };
})()`;

const spread = (list) => Math.max(...list.map(([, x]) => x)) - Math.min(...list.map(([, x]) => x));

function holdsAtRest(v, m, tag) {
  const [padStart, padEnd] = v.phone ? [0, 0] : m.pad;
  for (const [what, x] of m.start) assert.ok(Math.abs(x - padStart - 16) <= 0.5, `${tag}: ${what} starts on the one start edge, 16 in: ${x - padStart} ${J(m.start)}`);
  for (const [what, x] of m.end) assert.ok(Math.abs(x - padEnd - 16) <= 1, `${tag}: ${what} ends on the one end edge, 16 in: ${x - padEnd} ${J(m.end)}`);
  assert.ok(spread(m.start) <= 0.5 && spread(m.end) <= 1, `${tag}: no drift: ${J([m.start, m.end])}`);
  for (const kind of [/^time /, /^wake /, /^mark /, /^rank /, /^Later$/, /^head of /, /^hairline$/, /^pin rule$/, ...(SHOTS ? [] : [/^end of /])]) assert.ok(m.end.some(([w]) => kind.test(w)), `${tag}: ${kind} was measured: ${J(m.end.map(([w]) => w))}`);
  assert.ok(m.folds.length >= 4, `${tag}: Working, Snoozed, Settled and Settled outcomes open: ${J(m.folds.map((f) => f.name))}`);
  const inside = v.phone ? 8 : 16;
  for (const f of m.folds) {
    assert.ok(f.words.length && f.words.every((x) => Math.abs(x - f.label) <= 0.5), `${tag}: ${f.name}'s rows on its name: ${J(f)}`);
    assert.ok(f.inside.every((x) => Math.abs(x - inside) <= 0.5), `${tag}: ${f.name}'s words ${inside}px inside their rows, as its times are: ${J(f)}`);
    assert.ok(Math.abs(f.rail - f.mark) <= 1, `${tag}: ${f.name}'s rail under its mark's middle: ${J(f)}`);
  }
  for (const s of m.shapes) {
    assert.ok(s.r === v.r && s.all === 1, `${tag}: a ${v.r}px corner: ${J(s)}`);
    // Half of a one-line row: a true pill. Two lines are 20 more, so their sides stay straight.
    assert.ok(Math.abs(s.h - (s.lines > 1 ? 2 * v.r + 20 : 2 * v.r)) <= 0.5, `${tag}: one line a pill, two a soft shape: ${J(s)}`);
  }
  assert.ok(m.shapes.some((s) => s.lines === 2) && m.shapes.some((s) => s.lines === 1), `${tag}: both kinds of row drawn`);
  assert.equal(m.wrap, "balance", `${tag}: a wrapped title breaks evenly`);
  if (m.long.lines === 2) assert.ok(m.long.last >= m.long.first * 0.5, `${tag}: no word alone on the second line: ${J(m.long)}`);
  // Past two lines: cut at the second, in even lines all the same, the row no taller than any two-line one.
  assert.deepEqual([m.longest.clamp, m.longest.wrap, m.longest.words, m.longest.h], ["2", "balance", 40, 2 * v.r + 20], `${tag}: a title past two lines keeps to two: ${J(m.longest)}`);
  assert.ok(m.longest.all > m.longest.words + 2, `${tag}: and is really longer: ${J(m.longest)}`);
  // Show N more is an icon and a name, as the folds under it are: one column for both.
  assert.ok(m.mores.some((x) => /^Show \d+ more$/.test(x.words)), `${tag}: Show N more is drawn: ${J(m.mores)}`);
  for (const x of m.mores) for (const f of m.folds) assert.ok(Math.abs(x.at - f.label) <= 0.5, `${tag}: "${x.words}" on ${f.name}'s name: ${J([x, f.label])}`);
  // The + is drawn 3px inside its 14px glyph's box, so that box ends 13 in for the + to end on 16.
  assert.ok(m.plusEnd !== null && Math.abs(m.plusEnd - padEnd - 13) <= 1, `${tag}: the + on the times' edge: ${m.plusEnd - padEnd}`);
  assert.ok(m.over <= 0, `${tag}: nothing past the column's end: ${m.over}`);
}

const reveal = (el) => `(() => { const e = ${el}; e.scrollIntoView({ block: 'center' }); const b = e.getBoundingClientRect(); return { x: b.left, y: b.top, w: b.width, h: b.height }; })()`;

/** The row under a hovering pointer: its actions in the time's place, on its first line, inside its own shape. */
async function holdsHovered(app, v, title, tag) {
  const b = await app.run(reveal(LI(title)));
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x + b.w / 2, y: b.y + v.r, button: "none" });
  await sleep(300);
  const m = await app.run(`(() => { ${TOOLS}
    const li = ${LI(title)}, row = li.querySelector(':scope > .row'), ra = li.querySelector(':scope > .ra'), rb = box(row), tb = box(ra);
    const buttons = [...ra.querySelectorAll('.ib')].filter(seen), last = buttons.at(rtl ? 0 : -1) && buttons.sort((a, b) => to(box(a)) - to(box(b)))[0];
    return { shown: seen(ra), n: buttons.length, end: to(box(last), rb), glyph: to(box(last.querySelector('svg')), rb), mid: r1(box(last).top + box(last).height / 2 - rb.top), inside: tb.left >= rb.left - 0.5 && tb.right <= rb.right + 0.5 && tb.bottom <= rb.bottom + 0.5, time: [...li.querySelectorAll(':scope > :is(.tr-at, .wk)')].some(seen), fade: getComputedStyle(ra).backgroundImage.includes(rtl ? '270deg' : '90deg'), r: css(row, 'borderTopLeftRadius') };
  })()`);
  assert.ok(m.shown && m.n >= 1 && !m.time, `${tag}: the actions take the time's place: ${J(m)}`);
  assert.ok(Math.abs(m.end - 8) <= 0.5 && Math.abs(m.glyph - 16) <= 2.5, `${tag}: the last action's glyph on the times' edge: ${J(m)}`);
  assert.ok(Math.abs(m.mid - v.r) <= 0.5, `${tag}: the actions on the row's first line: ${J(m)}`);
  assert.ok(m.inside && m.fade && m.r === v.r, `${tag}: inside the row, fading from the words' side: ${J(m)}`);
}

/** The row held part of the way through a swipe: its lit ground and its face share one corner, its pills inside it. */
async function holdsSwiped(app, v, title, toward, tag, shoot) {
  const b = await app.run(reveal(LI(title)));
  await sleep(150);
  const rtl = await app.run(`getComputedStyle(document.querySelector('${COL}')).direction === 'rtl'`);
  // Toward the row's start opens the actions at its end; toward its end, Pin and Unread at its start.
  const sign = (toward === "start" ? -1 : 1) * (rtl ? -1 : 1);
  // Clear of the screen's own 44px edges, where a swipe goes back.
  const x = sign < 0 ? b.x + b.w - 60 : b.x + 60, y = b.y + b.h / 2;
  const touch = (type, dx) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: x + dx, y, id: 1 }] });
  await touch("touchStart", 0);
  for (let i = 1; i <= 8; i++) (await touch("touchMove", (sign * 110 * i) / 8), await sleep(16));
  await touch("touchEnd");
  await app.until(`(${LI(title)})?.dataset.sw === 'open'`, 4_000);
  await sleep(350);
  const m = await app.run(`(() => { ${TOOLS}
    const li = ${LI(title)}, row = li.querySelector(':scope > .row'), lb = box(li), tray = li.querySelector(':scope > ${toward === "start" ? ".ra" : ".sw-lead"}');
    const pills = [...tray.querySelectorAll('.ib')].filter(seen).map((p) => ({ start: from(box(p), lb), end: to(box(p), lb), h: r1(box(p).height), r: parseFloat(getComputedStyle(p, '::before').borderTopLeftRadius) }));
    return { ground: css(li, 'borderTopLeftRadius'), face: css(row, 'borderTopLeftRadius'), clip: getComputedStyle(li).overflow, h: r1(lb.height), pills, words: from(text(row.querySelector('.one')), box(row)) };
  })()`);
  assert.ok(m.ground === v.r && m.face === v.r, `${tag}: the lit ground as round as the row on it: ${J(m)}`);
  assert.equal(m.pills.length, 2, `${tag}: two actions: ${J(m)}`);
  for (const p of m.pills) assert.ok(p.start >= 0 && p.end >= 0 && p.h >= 44 && p.r >= 18, `${tag}: each a whole pill inside the row: ${J(m)}`);
  assert.ok(Math.abs(m.words - (v.phone ? 8 : 16)) <= 0.5, `${tag}: the title where it stood in its row: ${J(m)}`);
  if (shoot) await shoot();
  // Shut by a tap on its face, on the side away from the pills.
  await touch("touchStart", sign < 0 ? 120 - b.w : b.w - 120);
  await touch("touchEnd");
  await app.until(`!document.querySelector('li[data-sw]')`, 5_000);
}

/** The row renamed in place: the field's shape is a one-line row's, its words where the title's were. */
async function holdsRenamed(app, v, title, tag, shoot) {
  await app.run(reveal(LI(title)));
  const was = await app.run(`(() => { ${TOOLS} const row = (${LI(title)}).querySelector(':scope > .row'); return { words: from(text(row.querySelector('.one'))), start: from(box(row)), end: to(box(row)) }; })()`);
  await app.run(`((${LI(title)}).querySelector(':scope > .row').focus({ preventScroll: true }), true)`);
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "F2", code: "F2", windowsVirtualKeyCode: 113 });
  await app.until(`!!document.querySelector('${COL} li.trw > input.row-rn')`, 5_000);
  await sleep(200);
  const m = await app.run(`(() => { ${TOOLS} const f = document.querySelector('${COL} li.trw > input.row-rn'), b = box(f); return { words: r1(from(b) + css(f, 'paddingInlineStart')), start: from(b), end: to(b), h: r1(b.height), r: css(f, 'borderTopLeftRadius') }; })()`);
  assert.ok(m.r === v.r && m.h === 2 * v.r, `${tag}: a one-line row's pill: ${J(m)}`);
  assert.ok(["words", "start", "end"].every((k) => Math.abs(m[k] - was[k]) <= 0.5), `${tag}: the field on the row's box, its words on the title's: ${J({ was, m })}`);
  if (shoot) await shoot();
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.until(`!document.querySelector('${COL} input.row-rn')`, 5_000);
  await app.run(`(document.activeElement?.blur?.(), true)`);
}

/** The new discussion's draft row: Draft clear of Discard (or giving way to it on hover), Discard's glyph on the times' edge. */
async function holdsDraft(app, v, tag) {
  const b = await app.run(reveal(`document.querySelector('${COL} li.ndr')`));
  if (v.hovers) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x + b.w / 2, y: b.y + b.h / 2, button: "none" });
  await sleep(250);
  const m = await app.run(`(() => { ${TOOLS}
    const li = document.querySelector('${COL} li.ndr'), row = li.querySelector('.row'), x = li.querySelector('.ndx .ib'), d = row.querySelector('.dft'), rb = box(row);
    return { shown: seen(x), glyph: to(box(x.querySelector('svg')), rb), mid: r1(box(x).top + box(x).height / 2 - rb.top), h: r1(rb.height), clear: r1(to(text(d), rb) - to(box(x), rb) - box(x).width), draft: getComputedStyle(d).opacity, plate: getComputedStyle(li.querySelector('.ndx')).backgroundColor };
  })()`);
  // The phone's is a 44px button at its row's end, 8 inside the screen's: its glyph stands 15 in, clear of the edge.
  assert.ok(m.shown && Math.abs(m.glyph - (v.phone ? 15 : 16)) <= 2, `${tag}: Discard on the end edge: ${J(m)}`);
  assert.ok(Math.abs(m.mid - m.h / 2) <= 0.5, `${tag}: Discard on the row's line: ${J(m)}`);
  if (v.hovers) assert.ok(m.draft === "0" && m.plate === "rgba(0, 0, 0, 0)", `${tag}: Draft gives way whole, no plate cutting it: ${J(m)}`);
  else assert.ok(m.clear >= 0 && m.draft === "1", `${tag}: Draft clear of Discard: ${J(m)}`);
}

/** The selection bar, its two rows picked: a row's shape, its count on the titles, Clear's glyph on the times' edge. */
const BAR = `document.querySelector('${COL} .bulk-bar')`;
const BAR_NOW = `(() => { ${TOOLS}
  const bar = ${BAR}, b = box(bar), clear = bar.querySelector('[aria-label="Clear selection"]'), before = parseFloat(getComputedStyle(bar, '::before').borderTopLeftRadius) || 0;
  const probe = document.createElement('i');
  probe.style.background = 'var(--ground)';
  col.append(probe);
  const ground = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return { pad: [css(col, 'paddingInlineStart'), css(col, 'paddingInlineEnd')], h: r1(b.height), top: r1(b.top - cb.top), start: from(b), end: to(b), count: from(text(bar.querySelector('.bulk-n')) ?? b), clear: to(box(clear.querySelector('svg'))), past: r1(to(b) - to(box(clear))), radius: Math.max(css(bar, 'borderTopLeftRadius'), before), solid: getComputedStyle(bar).backgroundColor === ground, stuck: getComputedStyle(bar).position === 'sticky' };
})()`;

async function holdsPicked(app, v, tag, shoot) {
  for (const t of [LONG, SHORT]) await app.run(`((${LI(t)}).querySelector(':scope > .row').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, metaKey: true })), true)`);
  await app.until(`${BAR}?.querySelector('.bulk-n')?.textContent === '2 selected'`, 5_000);
  await away(app, v, await app.run(`document.documentElement.dir`));
  await app.run(reveal(BAR));
  await sleep(250);
  const holds = (m, what) => {
    assert.ok(m.h === 2 * v.r && m.radius >= v.r, `${tag}${what}: a one-line row's pill: ${J(m)}`);
    assert.ok(Math.abs(m.start - m.pad[0]) <= 0.5 && Math.abs(m.end - m.pad[1]) <= 0.5, `${tag}${what}: the rows' width: ${J(m)}`);
    assert.ok(Math.abs(m.count - m.pad[0] - 16) <= 0.5 && Math.abs(m.clear - m.pad[1] - 16) <= 0.5, `${tag}${what}: its count and Clear on the two edges: ${J(m)}`);
  };
  if (!v.phone) holds(await app.run(BAR_NOW), "");
  await shoot("picked", BAR);
  if (!v.phone) {
    // At its narrowest the count gives way, never Clear.
    await app.run(`(document.querySelector('.app.r27').style.setProperty('--col-w', '180px'), true)`);
    await sleep(300);
    const m = await app.run(BAR_NOW);
    assert.ok(m.past <= 0.5 && m.h === 2 * v.r, `${tag}, at its narrowest: Clear inside the bar: ${J(m)}`);
    await app.run(`(document.querySelector('.app.r27').style.removeProperty('--col-w'), true)`);
    await sleep(300);
  }
  if (!v.phone && v.r === 22) {
    // Where a finger picks it sticks: Discussions first, so the list is tall enough to scroll under it, a picked row half past.
    const order = (o) => app.run(`__pill.the().setMemberUiPrefs({ sidebar_order: ${J(o)} }).answer.then((a) => a.ok)`);
    assert.equal(await order(["discussions", "outcomes"]), true);
    await app.until(`(() => { const [d, o] = ['discussions', 'outcomes'].map((h) => document.querySelector('${COL} .cl-h[data-half=' + h + ']')?.getBoundingClientRect().top); return d < o; })()`, 5_000);
    await app.run(`(() => { const c = document.querySelector('${COL}'); c.scrollTop += (${LI(LONG)}).getBoundingClientRect().top - c.getBoundingClientRect().top - 2; return true; })()`);
    await sleep(300);
    const stuck = await app.run(BAR_NOW);
    assert.ok(stuck.stuck && Math.abs(stuck.top - 8) <= 0.5, `${tag}, scrolled: stuck 8px under the column's top: ${J(stuck)}`);
    holds(stuck, ", scrolled");
    assert.ok(stuck.solid, `${tag}, scrolled: solid ground to its corners, no row showing past its round ends: ${J(stuck)}`);
    await shoot("picked-stuck", BAR);
    assert.equal(await order(["outcomes", "discussions"]), true);
    await app.until(`(() => { const [d, o] = ['discussions', 'outcomes'].map((h) => document.querySelector('${COL} .cl-h[data-half=' + h + ']')?.getBoundingClientRect().top); return o < d; })()`, 5_000);
  }
  await app.run(`(${BAR}.querySelector('[aria-label="Clear selection"]').click(), true)`);
  await app.until(`!${BAR}`, 5_000);
}

const still = (app) => app.run(`document.fonts.ready.then(() => new Promise((r) => setTimeout(() => r(true), 250)))`);

/** The window, and the column around `el` up close. */
const camera = (app, v, mode, dir) => async (name, el = null) => {
  if (!SHOTS) return;
  await still(app);
  const clip = el ? await app.run(`(() => { const c = document.querySelector('${COL}').getBoundingClientRect(), b = (${el}).getBoundingClientRect(); const top = Math.max(c.top, b.top - 96), x = Math.max(0, c.left - 12); return { x, y: top, width: Math.min(innerWidth, c.right + 24) - x, height: Math.min(innerHeight, b.bottom + 96) - top, scale: 1 }; })()`) : undefined;
  const { data } = await app.send("Page.captureScreenshot", { format: "png", ...(clip ? { clip } : {}) });
  writeFileSync(join(SHOTS, `${v.view}-${mode === "ink" ? "dark" : "light"}-${dir}-${name}.png`), Buffer.from(data, "base64"));
};
const away = (app, v, dir) => (v.hovers ? app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: dir === "rtl" ? 200 : v.width - 200, y: 60, button: "none" }) : null);

for (const v of VIEWS) {
  test(`${v.view} ${v.width}x${v.height}: rows keep their corner, their 16px and one edge at each end, in every state, both directions`, { timeout: 600_000 }, async (t) => {
    const app = await openAppWithRoom({ width: v.width, height: v.height, hover: !!v.hovers && !v.trackpad, quiet: true, signal: t.signal, ...(v.trackpad ? { chrome: [TRACKPAD] } : {}) });
    let s = null;
    try {
      if (v.trackpad) assert.ok(await app.run(`matchMedia('(pointer: coarse) and (any-hover: hover)').matches`), "an iPad with a trackpad");
      s = await seed(app);
      for (const mode of SHOTS ? ["ink", "paper"] : ["ink"]) {
        for (const dir of ["ltr", "rtl"]) {
          const tag = (what) => `${v.view} ${mode} ${dir}, ${what}`;
          await open(app, v, s, { mode, dir });
          const shot = camera(app, v, mode, dir);
          // A View's row, as Sidebar.tsx draws it: the seed has none, its icon ends on the same edge as the counts.
          if (!SHOTS) await app.run(`(document.querySelector('${COL} > ul:not(.ndl)').insertAdjacentHTML('beforeend', '<li class="vw-li"><button type="button" class="row vw-row"><span class="one">Launch board</span><span class="vw-trail"><svg class="vw-ic" viewBox="0 0 24 24"></svg></span></button></li>'), true)`);
          holdsAtRest(v, await app.run(REST), tag("at rest"));
          await shot("list");
          await app.run(reveal(LI(SETTLED)));
          await shot("folds");
          await shot("fold-row", LI(SETTLED));
          if (v.hovers) {
            for (const [name, title] of [["two-lines", LONG], ["one-line", SHORT], ["fold", SETTLED], ["snoozed", SNOOZED]]) {
              await holdsHovered(app, v, title, tag(`hovered, ${name}`));
              await shot(`hover-${name}`, LI(title));
            }
          }
          if (v.finger) {
            await holdsSwiped(app, v, LONG, "start", tag("swiped, in the list"), () => shot("swipe-list", LI(LONG)));
            await holdsSwiped(app, v, SETTLED, "start", tag("swiped, in a fold"), () => shot("swipe-fold", LI(SETTLED)));
            await holdsSwiped(app, v, LONG, "end", tag("swiped to Pin, in the list"), () => shot("swipe-pin-list", LI(LONG)));
            await holdsSwiped(app, v, SNOOZED, "end", tag("swiped to Pin, in a fold"), () => shot("swipe-pin-fold", LI(SNOOZED)));
          }
          await holdsRenamed(app, v, LONG, tag("renamed, in the list"), () => shot("rename-list", `document.querySelector('${COL} input.row-rn')`));
          await holdsRenamed(app, v, SETTLED, tag("renamed, in a fold"), () => shot("rename-fold", `document.querySelector('${COL} input.row-rn')`));
          await holdsDraft(app, v, tag("a draft"));
          await shot("draft", `document.querySelector('${COL} li.ndr')`);
          await away(app, v, dir);
          await holdsPicked(app, v, tag("two rows picked"), shot);
          await app.run(reveal(`document.querySelector('${COL} li > .row.sb-more')`));
          await shot("show-more", `document.querySelector('${COL} li > .row.sb-more')`);
          if (!v.phone) {
            // Dragged to its narrowest: nothing past the column's end.
            await app.run(`(document.querySelector('.app.r27').style.setProperty('--col-w', '180px'), true)`);
            await sleep(300);
            const narrow = await app.run(REST);
            assert.ok(narrow.over <= 0 && spread(narrow.start) <= 0.5, `${tag("at its narrowest")}: ${J([narrow.over, narrow.start])}`);
            await app.run(`(document.querySelector('.app.r27').style.removeProperty('--col-w'), true)`);
          }
          if (SHOTS) {
            if (!v.phone) {
              await open(app, v, s, { mode, dir, current: LONG });
              await shot("list-selected");
              await shot("list-row", LI(LONG));
            }
            await app.run(`(__pill.inApp.standIn({ feed: { rev: 1, thread: "thr_stand_in", typing: false, in_app_read_at: 1, messages: [{ message_id: "m1", side: "in", text: "Moved to Thursday 15:00.", at: Date.now() - 60000 }], reactions: {} } }), true)`);
            await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
            await app.until(`!!document.querySelector('${COL} .ia-card')`, 10_000).catch(() => {});
            await shot("home");
          }
        }
      }
    } catch (e) {
      await camera(app, v, "ink", "failed")("frame").catch(() => {});
      throw e;
    } finally {
      try {
        s?.stop();
      } catch {}
      await app.close();
    }
  });
}
