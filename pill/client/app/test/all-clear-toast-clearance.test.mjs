// All clear in the Inbox's list: where the asks were, under the notices (owner, 27 Dec 2026: "Make all clear under
// notices, weird to be on top when asks are below"), and its tick never behind the toast of the answer that cleared it
// (asks/NeedsYou.tsx, design/polish.css). The toast stands in the window's top right corner (the phone's top, below the
// bar).
//
//   - Under the notices, open or folded away, it is past a rule as any group is, with no more room over it than that asks.
//   - With no notices it is at the list's head, over what is snoozed or settled. In a narrow pane (`le899.98`: a small
//     window with its sidebar open, an iPad) that is where the toast hangs, so it stands below it there.
//   - Under more notices than the window holds, the list is scrolled down by as little as shows all of it, before it is
//     first painted; under few, the list is at its top.
//   - While a toast that stays has moved the whole list under it (design/toast-clear.css), it needs no room of its own.
//   - Either way it stays where it is when the answer's toast goes. In a wide pane it is clear of the toast sideways.
//   - On the phone, whose notices have a tab of their own, it stands below the toast while that is up, and goes back up as
//     it leaves.
//   - With nothing else in the Inbox it is in the middle of it, as ever: the room made for the toast never moves it from
//     there, and only keeps it from going higher in a short window.
//
// An ask just answered is never listed under "Settled", which holds open asks of settled threads: what is left at the
// list's foot here is an ask snoozed.
//
// The first half reads the stylesheet. The rest needs the built app, `target/release/pill-hub`, the stand-in node and
// `CHROME`, as every browser test here. ALL_CLEAR_SHOTS=<folder> keeps a picture of each view as it was measured, but for
// those that only repeat one with longer words.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const css = readFileSync(resolve(here, "../src/design/polish.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
/** The least room between the toast's foot and the tick's top. */
const ROOM = 12;

// ------------------------------------------------------------------------------------------------ the stylesheet

test("a narrow pane's All clear is held below the toast by the pane's own width, never by whether the toast is up", () => {
  const ruled = (decl) => css.match(new RegExp(`([^{}]+)\\{${decl.replace(/[()]/g, "\\$&")}\\}`))?.[1].trim().split(/,\s*\n/);
  const sels = ruled("--_aclr-t:64px;padding-top:var(--_aclr-t)");
  assert.equal(sels?.length, 1, "under the notices");
  // At the list's head, but while a toast that stays has moved the whole list under it (toast-clear.css).
  const NONE = ':not([data-u-toast-persistent="1"])';
  assert.deepEqual(ruled("--_aclr-t:112px"), [`html${NONE} ${sels[0]}:first-child`], "at the list's head");
  assert.deepEqual(ruled("padding-bottom:calc(var(--_aclr-t) - 8px)"), sels.map((s) => `${s}[data-alone]`), "alone, as much more under it as over it");
  for (const s of sels) {
    assert.match(s, /\.main\.akn\[data-pw~="le899\.98"\]>\.akn-l>\.ng>\.rq-done\.aclr$/);
    assert.match(s, /:not\(\.phn/, "the phone has a rule of its own");
    assert.doesNotMatch(s, /data-u-toast/, "it holds still as the answer's toast goes");
  }
  assert.doesNotMatch(css.slice(0, css.indexOf('html[data-u-at="phone"]')), /u-toast-phone-act/);
  assert.match(sels[0], /:not\(\.phn,\.ib-on\)/, "beside an open ask the toast is at that ask's foot, whichever way the page reads");
});

test("the phone's makes room for a toast with an action alone, and moves only where motion is wanted", () => {
  const rule = css.match(/(html\[data-u-at="phone"\][^{}]*\.rq-done\.aclr)\{--_aclr-t:([^{};]+);padding-top:var\(--_aclr-t\)\}/);
  assert.ok(rule, "the phone's rule");
  assert.ok(css.includes(`${rule[1]}[data-alone]{padding-bottom:calc(var(--_aclr-t) - 8px)}`), "alone, as much more under it as over it");
  assert.match(rule[1], /\[data-u-toast-phone-act="1"\]:not\(\[data-u-toast-persistent="1"\]\)/);
  assert.match(rule[2], /^max\(40px,.*var\(--u-toast-persistent-h,104px\)/, "never less than at rest");
  assert.match(css, /\.bd \.phn \.rq-done\.aclr\{[^{}]*transition:padding var\(--u-move\) var\(--u-ease\)/);
  assert.match(css, /\.bd \.rq-done\.aclr\[data-in\]\{transition:padding var\(--u-move\) var\(--u-ease\)\}/, "a wide window's eases once it is in, as the list over it does");
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\.bd \.phn \.rq-done\.aclr,\.bd \.rq-done\.aclr\[data-in\]\{transition:none\}\}/);
  assert.doesNotMatch(css, /:has\(/);
});

// ------------------------------------------------------------------------------------------------ the app

const SHORT = "Send the early invitations?";
const LONG = "Send the early invitations to everyone on the spring list a day before the partners announce?";
/** A thread's name that takes the toast's second line onto a third. */
const WORDY = "Launch plan for the spring list, its partners, and the people who asked to hear of it first";
const PART = { id: "go", kind: "approve", action: "Send the early invitations", does: "Emails 1,240 people on the early list", where: "Northwind newsletter", undo: "The send can be stopped for ten minutes" };
const WHY = "Everyone on the early list hears of the spring launch a day before the partners do. Approving sends it now; it can be stopped for ten minutes.";
const LIST = ".main :is(.akrl, .mbi-l) > li[data-ask-id]";
const TOAST = `document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-card')`;
const CLEAR = `document.querySelector('.main.akn .rq-done.aclr')`;

/** What is drawn now: the tick, the words under it and the toast, where each stands and what a point on the tick meets. */
const LOOK = `(() => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; };
  const el = ${CLEAR}, d = el.querySelector('.aclr-d'), c = d.getBoundingClientRect();
  // The mark's own line lies over the tick's middle, not drawn at rest: either is the mark.
  const hit = document.elementFromPoint(c.left + c.width / 2, c.top + c.height / 2);
  const app = document.querySelector('.app.r27'), main = document.querySelector('.main.akn'), notes = document.querySelector('.main.akn .gp[data-group=notices]'), away = document.querySelector('.main.akn .ng.nya');
  return {
    box: box(el), mark: box(el.querySelector('.aclr-mk')), words: box(el.querySelector('.rq-done-h')), says: el.querySelector('.rq-done-h').textContent.trim(),
    toasts: [...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].map(box), toastText: ${TOAST}?.innerText.replace(/\\s+/g, ' ') ?? null,
    lines: (() => { const n = ${TOAST}?.querySelector('.u-toast-t'); return n ? Math.round(n.getBoundingClientRect().height / parseFloat(getComputedStyle(n).lineHeight)) : 0; })(),
    notices: box(notes), unfolded: notes?.querySelector('.akno-gh [aria-expanded]').getAttribute('aria-expanded') ?? null, away: box(away),
    first: el.matches('.ng > :first-child'), ruled: getComputedStyle(el).borderTopWidth !== '0px', list: document.querySelector('.main.akn .akn-l')?.getBoundingClientRect().top ?? null,
    top: main.scrollTop, view: box(main), head: box(main.querySelector('.mh')), acts: [...el.querySelectorAll('button')].map(box), counts: box(el.querySelector('.rq-done-t')),
    onTick: !!hit && el.querySelector('.aclr-mk').contains(hit), inToast: !!hit?.closest('.u-toast-stack'),
    pad: getComputedStyle(el).paddingTop, alone: el.hasAttribute('data-alone'), pw: document.querySelector('.main.akn').dataset.pw ?? null,
    folded: app.classList.contains('sb-off'), split: app.classList.contains('ib-on'), phone: app.classList.contains('phn'),
    coarse: matchMedia('(pointer: coarse)').matches, bar: document.querySelector('.main.akn .u-bar')?.getBoundingClientRect().bottom ?? null, tabs: box(document.querySelector('.mbi-tabs')),
  };
})()`;
const meet = (a, b) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;
/** Whether the tick and its words are whole and clear of every toast up. */
const clearOf = (s, tag) => {
  assert.equal(s.says, "All clear", tag);
  assert.ok(s.toasts.length > 0, `${tag}: the toast is up`);
  for (const b of s.toasts) assert.ok(!meet(s.mark, b) && !meet(s.words, b), `${tag}: behind the toast: ${J(s)}`);
  assert.ok(s.onTick && !s.inToast, `${tag}: a point on the tick meets the tick: ${J(s)}`);
};
const roomOf = (s) => Math.min(...s.toasts.map((b) => s.mark.t - b.b));

/** Whether All clear is in the middle of its own room: 8px more is over it than under it at rest, wherever it stands. */
const centred = (s, tag) => assert.ok(Math.abs(s.mark.t - s.box.t - (s.box.b - s.words.b) - 8) <= 1, `${tag}: in the middle: ${J(s)}`);

/** A window of a size, its pointer and its status bar, on the demo's own hub. */
async function opened(t, { width, height, touch = false, safe = 0, less = false }) {
  const app = await openApp({ width, height, hover: !touch, quiet: true, signal: t.signal });
  try {
    if (touch) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    }
    if (less) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    if (safe) await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: safe, topMax: safe, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

/** Every frame painted from here on: how much of All clear, or a cleared queue's panel, was out of the list's view. */
const WATCH = `(() => {
  const seen = (window.__cut = []), eased = (window.__eased = new Set());
  const read = () => {
    const el = document.querySelector('.main.akn .rq-done'), main = el?.closest('.main.akn');
    if (!main?.clientHeight) return;
    const r = el.getBoundingClientRect(), v = main.getBoundingClientRect();
    seen.push(Math.round(Math.max(0, r.bottom - v.bottom, v.top - r.top)));
  };
  // As the frame's sizes are told, after every watch the page had by then has put right what it does: what is painted. A
  // read any later may meet a change of the page's own that no frame has shown yet.
  const look = () => {
    new ResizeObserver((_, o) => (o.disconnect(), read())).observe(document.body);
    for (const a of document.getAnimations()) if (/^(padding|margin)-top$/.test(a.transitionProperty ?? '')) for (const c of ['aclr', 'akn-l']) if (a.effect.target.classList.contains(c)) eased.add(c + ' ' + a.transitionProperty + ' ' + a.effect.getTiming().duration);
    requestAnimationFrame(look);
  };
  look();
  return true;
})()`;
/** All of it is in view, clear of the toast, and was from the first frame it was painted in. */
const whole = async (app, s, tag) => {
  clearOf(s, tag);
  assert.ok(roomOf(s) >= ROOM, `${tag}: ${roomOf(s)}px under the toast`);
  for (const b of [s.box, s.mark, s.words, ...(s.counts ? [s.counts] : []), ...s.acts]) assert.ok(b.t >= Math.max(s.view.t, s.head.b) - 1 && b.b <= s.view.b + 1, `${tag}: in view: ${J(s)}`);
  const cut = await app.run(`window.__cut`);
  assert.ok(cut.length > 5 && cut.every((x) => x <= 1), `${tag}: in view in every frame painted: ${J(cut.slice(0, 40))}`);
};
/** A press of the mouse on it, as a hand's. */
const press = async (app, sel) => {
  const b = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...b, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
};
const WORDS = ["The early list is ready", "The hall is booked", "The badges are printed", "The menu is agreed", "The press list is checked", "The rehearsal is set"];
/** `count` notices, each its title and a line. */
const post = (app, project, thread, count) => {
  for (const [i, title] of WORDS.slice(0, count).entries()) cmd(app.hub, "notice.post", { project, thread, key: `ready-${i}`, text: `${title}\n\nEveryone on it signed up this month, and each address was checked.` }, thread);
};

let made = 0;
/**
 * The Inbox of a project of its own, whose only ask that waits is opened from the list and approved: All clear, its toast
 * up. `left`, what else is listed there, and stays: a notice (`open`), one folded away (`folded`), an ask snoozed
 * (`snoozed`), or nothing (`alone`). `notices`: how many of them. `onRow`: approved by its tick on its row instead, the
 * list scrolled down to it. `stays`: "Update ready" is up from before, and stays.
 */
async function approveLast(app, { mode = "ink", title = SHORT, folded = false, left = "open", named = "Launch plan", notices = 1, onRow = false, stays = false } = {}) {
  const name = `Northwind ${++made}`;
  cmd(app.hub, "project.create", { name });
  const project = rows(app.hub, "project").find((p) => p.name === name).id;
  const threadOf = (called) => {
    cmd(app.hub, "thread.create", { project, title: called, harness: "claude-code" });
    return rows(app.hub, "thread").find((x) => x.project === project && x.title === called).id;
  };
  const thread = threadOf(named);
  cmd(app.hub, "ask.raise", { thread, title, context: WHY, parts: [PART] }, thread);
  if (left === "open" || left === "folded") post(app, project, thread, notices);
  if (left === "snoozed") {
    const later = threadOf("Partner notes");
    cmd(app.hub, "ask.raise", { thread: later, title: "Share the partner notes?", context: WHY, parts: [PART] }, later);
    cmd(app.hub, "thread.snooze", { thread: later, until: Date.now() + 7 * 86_400_000 });
  }
  await app.run(`(localStorage.${folded ? `setItem("pill.sidebar.collapsed.v1", "1")` : `removeItem("pill.sidebar.collapsed.v1")`}, true)`);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&n=${made}#/p/${project}/needs` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && document.querySelectorAll(${J(LIST)}).length === 1`, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
  const ask = await app.run(`document.querySelector(${J(LIST)}).dataset.askId`);
  if (left === "snoozed") await app.until(`!!document.querySelector('.main :is(.gp[data-group=snoozed], .mbi)')`, 15_000);
  if (left === "folded") {
    const HEAD = `document.querySelector('.main.akn .gp[data-group=notices] .akno-gh [aria-expanded]')`;
    await app.until(`!!${HEAD}`, 15_000);
    await app.run(`(${HEAD}.click(), true)`);
    await app.until(`${HEAD}.getAttribute('aria-expanded') === 'false'`, 5000);
  }
  if (left === "open") await app.until(`document.querySelectorAll('.main.akn li.akno').length === ${notices} || !!document.querySelector('.app.phn')`, 15_000);
  if (stays) {
    await app.run(`(__pill.showUpdate("1.0.3"), true)`);
    await app.until(`document.documentElement.dataset.uToastPersistent === '1'`, 10_000);
    await sleep(500);
  }
  await app.run(WATCH);
  if (onRow) {
    const at = await app.run(`(() => { const r = document.querySelector('.main.akn').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", ...at, deltaX: 0, deltaY: 2000 });
    await sleep(900);
    const was = await app.run(`document.querySelector('.main.akn').scrollTop`);
    await press(app, `document.querySelector(${J(`${LIST} > .apr`)})`);
    await app.until(`!!${CLEAR} && !!${TOAST}`, 15_000);
    await sleep(1500);
    return { project, ask, thread, was };
  }
  await app.run(`(document.querySelector(${J(`${LIST} > .ar`)}).click(), true)`);
  const YES = `document.querySelector(${J(`.main.akv[data-ask="${ask}"] .akb .btn.pri`)})`;
  await app.until(`!!${YES} && !${YES}.disabled`, 20_000);
  await sleep(900);
  await app.run(`(${YES}.click(), true)`);
  await app.until(`!!${CLEAR} && !!${TOAST}`, 15_000);
  // Breathed out, and the toast at rest, well within its seven seconds.
  await sleep(1500);
  return { project, ask };
}
const shot = async (app, name) => {
  const to = process.env.ALL_CLEAR_SHOTS;
  if (!to) return;
  mkdirSync(to, { recursive: true });
  await app.shot(join(to, `${name}.png`));
};
const letGo = async (app) => {
  await app.run(`(document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-x').click(), true)`);
  await app.until(`!document.querySelector('.u-toast-item') && !document.documentElement.dataset.uToastPhoneAct`, 5000);
  await sleep(500);
};

const SIDE = [
  { name: "narrow-960x565", width: 960, height: 565, narrow: true, modes: ["ink", "paper"], long: true, tall: true, rest: true },
  { name: "narrow-960x420", width: 960, height: 420, narrow: true, modes: ["ink"], long: true, quiet: true },
  { name: "narrow-960x565-folded", width: 960, height: 565, folded: true, modes: ["ink"], long: true },
  { name: "desktop-1440x900", width: 1440, height: 900, modes: ["ink", "paper"], long: true },
  { name: "tablet-834x1194", width: 834, height: 1194, touch: true, safe: 24, narrow: true, modes: ["ink", "paper"], long: true },
  { name: "tablet-834x1194-no-bar", width: 834, height: 1194, touch: true, narrow: true, modes: ["ink"], long: true, quiet: true },
  { name: "tablet-1024x768", width: 1024, height: 768, touch: true, safe: 24, narrow: true, modes: ["ink"], long: true },
];
const modeName = { ink: "dark", paper: "light" };
/** The room over it: at the list's head in a narrow pane, under the notices there, and anywhere in a wide one. */
const padOf = (v, s) => (!v.narrow ? "48px" : s.first ? "112px" : "64px");

/** Where it stands: under the notices past a rule, or at the head of the list, over what is snoozed. */
const placed = (s, left, tag) => {
  assert.equal(s.alone, left === "alone", tag);
  if (left === "open" || left === "folded") {
    assert.equal(s.unfolded, left === "open" ? "true" : "false", tag);
    assert.ok(!s.first && s.ruled && Math.abs(s.box.t - s.notices.b - 4) <= 0.5, `${tag}: under the notices, past a rule: ${J(s)}`);
    return;
  }
  assert.ok(s.first && !s.ruled && !s.notices && Math.abs(s.box.t - s.list) <= 0.5, `${tag}: at the list's head: ${J(s)}`);
  if (left === "snoozed") assert.ok(s.away.t >= s.box.b, `${tag}: over what is snoozed: ${J(s)}`);
  else centred(s, tag);
};

for (const v of SIDE) {
  test(`${v.name}: under the notices, the tick clear of the toast, and still as that goes`, { timeout: 240_000 }, async (t) => {
    const app = await opened(t, v);
    try {
      const cases = [...v.modes.map((m) => [m, SHORT, "open"]), ...["folded", "snoozed", "alone"].map((l) => ["ink", SHORT, l])];
      if (v.long) cases.push(...["open", "folded", "snoozed", "alone"].map((l) => ["ink", LONG, l]));
      if (v.tall) cases.push(["ink", LONG, "folded", WORDY]);
      for (const [mode, title, left, named] of cases) {
        const tag = `${v.name}-${modeName[mode]}${left === "open" ? "" : `-${left === "folded" ? "notices-folded" : left}`}${title === LONG ? "-long" : ""}${named ? "-tall" : ""}`;
        await approveLast(app, { mode, title, left, named, folded: !!v.folded });
        const s = await app.run(LOOK);
        t.diagnostic(`${tag}: ${J(s)}`);
        const pictured = title === SHORT && !v.quiet;
        if (pictured) await shot(app, tag);
        assert.equal(s.coarse, !!v.touch, tag);
        assert.equal(s.phone, false, tag);
        assert.equal(s.folded, !!v.folded, tag);
        placed(s, left, tag);
        assert.equal(s.lines, title === LONG ? 2 : 1, `${tag}: the toast's title, in lines`);
        clearOf(s, tag);
        assert.equal(s.pad, padOf(v, s), tag);
        // Below it in a narrow pane; beside it, with as much room, in a wide one.
        if (v.narrow) assert.ok(roomOf(s) >= ROOM, `${tag}: ${roomOf(s)}px under the toast`);
        else assert.ok(s.toasts.every((b) => b.l - s.mark.r >= ROOM), `${tag}: beside the toast: ${J(s)}`);
        await letGo(app);
        const after = await app.run(LOOK);
        assert.deepEqual([after.mark, after.pad], [s.mark, s.pad], `${tag}: nothing moves as the toast goes`);
        if (v.height >= 565) assert.equal(s.top, 0, `${tag}: all of it fits, the list at its top`);
        if (v.rest && pictured && left === "open") await shot(app, `${tag}-rest`);
      }
    } finally {
      await app.close();
    }
  });
}

/** A Quick review of two asks, both approved, under `notices` of them (`folded` away): its own end, the toast up. */
async function reviewTwo(app, { mode = "ink", notices = 1, folded = false } = {}) {
  const name = `Northwind ${++made}`;
  cmd(app.hub, "project.create", { name });
  const project = rows(app.hub, "project").find((p) => p.name === name).id;
  cmd(app.hub, "thread.create", { project, title: "Launch plan", harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((x) => x.project === project).id;
  const ask = (title) => cmd(app.hub, "ask.raise", { thread, title, context: WHY, parts: [PART] }, thread);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&n=${made}#/p/${project}/needs` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.main.akn p.nil')`, 30_000);
  assert.deepEqual(await app.run(`[...document.querySelector('.main.akn .akn-l').children].map((e) => e.outerHTML)`), ['<p class="nil">Nothing here</p>'], "an Inbox opened empty says what it always did");
  ask(SHORT);
  ask("Book the hall?");
  post(app, project, thread, notices);
  const GO = `document.querySelector('.main.akn .rq-go')`;
  await app.until(`document.querySelectorAll(${J(LIST)}).length === 2 && document.querySelectorAll('.main.akn li.akno').length === ${notices} && !!${GO}`, 20_000);
  assert.equal(await app.run(`[...document.querySelectorAll('.main.akn .ng > *')].every((e) => e.matches('.gp'))`), true, "asks waiting: its groups alone");
  await app.run(WATCH);
  await app.run(`(${folded ? `${NOTICES}.click(), ` : ""}${GO}.click(), true)`);
  let was = "";
  for (let i = 0; i < 2; i++) {
    const OPEN = `document.querySelector('.main.akv[data-review-queue]:not([data-ask=${J(was)}]):not([data-u-leave])')`;
    await app.until(`!!${OPEN}?.querySelector('.akb .btn.pri:not(:disabled)')`, 20_000);
    was = await app.run(`${OPEN}.dataset.ask`);
    await sleep(900);
    await app.run(`(document.querySelector('.main.akv[data-ask=${J(was)}] .akb .btn.pri').click(), true)`);
  }
  await app.until(`!!${CLEAR} && !!${TOAST}`, 15_000);
  await sleep(1500);
  return { ask };
}
const NOTICES = `document.querySelector('.main.akn .gp[data-group=notices] .akno-gh [aria-expanded]')`;
const buttonsOf = (app) => app.run(`[...${CLEAR}.querySelectorAll('button')].map((b) => b.textContent.trim())`);

test("a Quick review's own end stands under the notices too, over an ask that came since", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { width: 960, height: 565 });
  try {
    for (const [mode, folded] of [["paper", false], ["ink", false], ["ink", true]]) {
      const tag = `quick-review-960x565-${modeName[mode]}${folded ? "-notices-folded" : ""}`;
      const { ask } = await reviewTwo(app, { mode, folded });
      const s = await app.run(LOOK);
      t.diagnostic(`${tag}: ${J(s)}`);
      if (!folded) await shot(app, tag);
      placed(s, folded ? "folded" : "open", tag);
      await whole(app, s, tag);
      assert.equal(s.top, 0, `${tag}: all of it fits, the list at its top`);
      assert.deepEqual(await buttonsOf(app), ["View 1 notice", "Done"]);
      if (mode === "paper") continue;

      // An ask that comes now is not clear: the check, its panel between the notices and that ask.
      ask("Print the badges?");
      await app.until(`document.querySelector('.main.akn .rq-done:not(.aclr) .rq-done-h')?.textContent.trim() === 'Quick review complete' && !!document.querySelector('.main.akn .ng > .rq-done + .gp')`, 15_000);
      await sleep(500);
      const p = await app.run(`(() => { const box = (e) => { const r = e.getBoundingClientRect(); return { t: r.top, b: r.bottom }; }; const el = document.querySelector('.main.akn .rq-done'); return { panel: box(el), over: box(el.previousElementSibling.lastElementChild), under: box(el.nextElementSibling.firstElementChild), kinds: [...el.parentElement.children].map((e) => e.dataset.group ?? e.className), toasts: [...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].map(box) }; })()`);
      t.diagnostic(`an ask since ${tag}: ${J(p)}`);
      if (!folded) await shot(app, `${tag}-ask-since`);
      assert.deepEqual(p.kinds, ["notices", "rq-done", "open"]);
      assert.ok(Math.abs(p.panel.t - p.over.b - 24) <= 0.5 && Math.abs(p.under.t - p.panel.b - 24) <= 0.5, `as much room over it as under it: ${J(p)}`);
      if (!folded) continue;

      // "View 1 notice" unfolds the notices over it, and the keyboard is on their heading.
      await app.run(`([...document.querySelectorAll('.main.akn .rq-done button')].find((b) => b.textContent.trim() === 'View 1 notice').click(), true)`);
      await app.until(`!document.querySelector('.main.akn .rq-done') && ${NOTICES}.getAttribute('aria-expanded') === 'true' && document.activeElement === ${NOTICES}`, 5000);
    }
  } finally {
    await app.close();
  }
});

test("many notices: All clear is in view as it comes, whole, the list scrolled no further than that takes", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { width: 960, height: 565 });
  const least = (s, tag) => assert.ok(s.top > 0 && Math.abs(s.view.b - s.box.b) <= 1.5, `${tag}: no further than shows it: ${J(s)}`);
  try {
    // From the open ask, back to the list.
    let tag = "many-960x565-dark";
    await approveLast(app, { notices: 5 });
    let s = await app.run(LOOK);
    t.diagnostic(`${tag}: ${J(s)}`);
    await shot(app, tag);
    placed(s, "open", tag);
    await whole(app, s, tag);
    least(s, tag);
    await letGo(app);
    let after = await app.run(LOOK);
    assert.deepEqual([after.mark, after.top], [s.mark, s.top], `${tag}: nothing moves as the toast goes`);

    // On its row, the list scrolled down to it.
    tag = "many-960x565-dark-row";
    const { was } = await approveLast(app, { notices: 5, onRow: true });
    s = await app.run(LOOK);
    t.diagnostic(`${tag} (scrolled to ${was} before): ${J(s)}`);
    assert.ok(was > 0, `${tag}: the list was scrolled down`);
    placed(s, "open", tag);
    await whole(app, s, tag);
    least(s, tag);
    // Left for a thread and come back to, by when All clear is said no more: where it was, as far as it still goes.
    tag = "many-960x565-dark-back";
    const { project, thread } = await approveLast(app, { notices: 6, onRow: true });
    s = await app.run(LOOK);
    await whole(app, s, tag);
    least(s, tag);
    await letGo(app);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
    await app.until(`!document.querySelector('.main.akn')`, 10_000);
    await sleep(4500);
    await app.run(`(history.back(), true)`);
    await app.until(`document.querySelectorAll('.main.akn li.akno').length === 6`, 10_000);
    await sleep(1500);
    const back = await app.run(`(() => { const m = document.querySelector('.main.akn'); return { top: m.scrollTop, most: m.scrollHeight - m.clientHeight, clear: !!document.querySelector('.main.akn .rq-done') }; })()`);
    t.diagnostic(`${tag}, left at ${s.top}: ${J(back)}`);
    assert.ok(back.most > 20 && Math.abs(back.top - Math.min(s.top, back.most)) <= 1, `${tag}: come back to where it was: ${s.top}, now ${J(back)}`);

    // A Quick review's end, its counts and its buttons with it.
    tag = "many-960x565-dark-quick-review";
    await reviewTwo(app, { notices: 5 });
    s = await app.run(LOOK);
    t.diagnostic(`${tag}: ${J(s)}`);
    placed(s, "open", tag);
    assert.ok(s.counts && s.acts.length === 2, tag);
    await whole(app, s, tag);
    least(s, tag);
    assert.deepEqual(await buttonsOf(app), ["View 5 notices", "Done"]);

    // One notice, answered either way: all of it fits, and the list is at its top.
    for (const onRow of [false, true]) {
      tag = `one-960x565-dark${onRow ? "-row" : ""}`;
      await approveLast(app, { onRow });
      s = await app.run(LOOK);
      t.diagnostic(`${tag}: ${J(s)}`);
      await whole(app, s, tag);
      assert.equal(s.top, 0, tag);
    }
  } finally {
    await app.close();
  }
});

test("with a toast that stays up too, the tick is clear of both, and comes back to its place as that goes", { timeout: 240_000 }, async (t) => {
  const views = [
    { name: "narrow-960x565", width: 960, height: 565, cases: ["snoozed", "alone", "folded", "open"] },
    { name: "tablet-834x1194", width: 834, height: 1194, touch: true, safe: 24, cases: ["snoozed"] },
    { name: "phone-390x844", width: 390, height: 844, touch: true, cases: ["open"] },
  ];
  for (const v of views) {
    const app = await opened(t, v);
    const phone = v.width < 600;
    try {
      for (const left of v.cases) {
        const tag = `stays-${v.name}-dark-${left}`;
        await approveLast(app, { left, stays: true });
        const s = await app.run(LOOK);
        t.diagnostic(`${tag}: ${J(s)}`);
        if (left === "snoozed" && !v.touch) await shot(app, tag);
        assert.equal(s.toasts.length, 2, `${tag}: both are up`);
        if (!phone) placed(s, left, tag);
        clearOf(s, tag);
        assert.ok(roomOf(s) >= ROOM, `${tag}: ${roomOf(s)}px under the toasts`);
        assert.equal(s.pad, phone ? "40px" : "64px", `${tag}: the list has moved, so no room of its own over that`);
        assert.ok(s.words.b <= v.height, `${tag}: in view`);
        const ease = () => app.run(`[...window.__eased]`);
        if (!phone) assert.deepEqual((await ease()).filter((x) => x.startsWith("aclr")), [], `${tag}: it came where it stands`);

        // The answer's goes, then the one that stays.
        await app.run(`(document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-x')?.click(), true)`);
        await app.until(`!document.querySelector('.u-toast-item[data-toast="asks-undo"]')`, 10_000);
        await app.run(`(document.querySelectorAll('.u-toasts .u-toast-x').forEach((b) => b.click()), true)`);
        await app.until(`!document.querySelector('.u-toast-item') && !document.documentElement.dataset.uToastPersistent`, 10_000);
        await sleep(700);
        const after = await app.run(LOOK);
        t.diagnostic(`${tag}, both gone: ${J(after)}`);
        if (phone) {
          assert.equal(after.pad, "40px", tag);
          continue;
        }
        placed(after, left, `${tag}, both gone`);
        assert.equal(after.pad, padOf({ narrow: true }, after), `${tag}: its own room again`);
        assert.ok(after.mark.t <= s.mark.t, `${tag}: up, never down: ${s.mark.t}, then ${after.mark.t}`);
        // The room it takes back eases with the list that gives it, in the same time: no jump between them.
        const eased = await ease(), list = eased.find((x) => x.startsWith("akn-l margin-top "));
        assert.ok(list, `${tag}: the list eases: ${J(eased)}`);
        if (after.first) assert.ok(eased.includes(list.replace("akn-l margin-top", "aclr padding-top")), `${tag}: together: ${J(eased)}`);
      }
    } finally {
      await app.close();
    }
  }
});

test("beside an open ask the list's All clear is clear of the toast, whichever way the page reads", { timeout: 240_000 }, async (t) => {
  const app = await opened(t, { width: 1440, height: 900 });
  try {
    for (const left of ["snoozed", "folded"]) {
      // The sidebar folded: read right to left, the list is then in the corner a toast has with no ask open.
      const { project, ask } = await approveLast(app, { folded: true, left });
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } }), true)`);
      await app.until(`document.querySelector('.app.r27').classList.contains('ib-on') && !!${CLEAR} && !!${TOAST}`, 3000);
      await sleep(400);
      const ltr = await app.run(LOOK);
      t.diagnostic(`left to right, ${left}: ${J(ltr)}`);
      placed(ltr, left, "left to right");
      clearOf(ltr, "left to right");
      assert.equal(ltr.pad, "48px");
      const beside = (s) => s.toasts.every((b) => b.r <= s.view.l || b.l >= s.view.r);
      assert.ok(beside(ltr), `left to right: at the open ask's foot: ${J(ltr)}`);
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await sleep(400);
      const rtl = await app.run(LOOK);
      t.diagnostic(`right to left, ${left}: ${J(rtl)}`);
      // It went with the ask as the page turned.
      assert.ok(beside(rtl), `right to left: at the open ask's foot: ${J(rtl)}`);
      assert.ok(rtl.toasts.length === ltr.toasts.length && rtl.toasts.every((b, i) => Math.abs(b.l - (1440 - ltr.toasts[i].r)) <= 1), `right to left: where it was, mirrored: ${J(rtl.toasts)}`);
      clearOf(rtl, "right to left");
      assert.equal(rtl.pad, "48px", "no room made for a toast that is not there");
    }
  } finally {
    await app.close();
  }
});

const PHONES = [
  { name: "phone-390x844", width: 390, height: 844, safe: 0, modes: ["ink", "paper"], shots: true, alone: true },
  { name: "phone-390x844-notch", width: 390, height: 844, safe: 59, modes: ["ink", "paper"], alone: true },
  { name: "phone-390x600", width: 390, height: 600, safe: 0, modes: ["ink"] },
  { name: "phone-390x844-less-motion", width: 390, height: 844, safe: 0, modes: ["ink"], less: true },
];
for (const v of PHONES) {
  test(`${v.name}: the tick is under the toast while that is up, and back up once it goes`, { timeout: 240_000 }, async (t) => {
    const app = await opened(t, { ...v, touch: true });
    try {
      for (const [mode, title, left] of [...v.modes.map((m) => [m, SHORT, "open"]), ["ink", LONG, "open"], ...(v.alone ? [["ink", SHORT, "alone"]] : [])]) {
        const tag = `${v.name}-${modeName[mode]}${left === "alone" ? "-alone" : ""}${title === LONG ? "-long" : ""}`;
        await approveLast(app, { mode, title, left });
        const s = await app.run(LOOK);
        t.diagnostic(`${tag}: ${J(s)}`);
        if (v.shots && title === SHORT) await shot(app, tag);
        assert.equal(s.phone && s.coarse, true, tag);
        assert.equal(s.alone, left === "alone", tag);
        clearOf(s, tag);
        assert.ok(roomOf(s) >= ROOM, `${tag}: ${roomOf(s)}px under the toast`);
        const moves = await app.run(`getComputedStyle(${CLEAR}).transitionProperty`);
        assert.equal(moves, v.less ? "none" : "padding", tag);
        await letGo(app);
        const after = await app.run(LOOK);
        assert.equal(after.pad, "40px", `${tag}: back where it rests`);
        assert.ok(after.onTick, tag);
        if (left === "open") assert.ok(after.mark.t < s.mark.t, `${tag}: up again`);
        else {
          centred(s, tag);
          assert.ok(Math.abs(after.mark.t - s.mark.t) <= 1, `${tag}: in the middle all along: ${s.mark.t}, then ${after.mark.t}`);
        }
      }
    } finally {
      await app.close();
    }
  });
}
