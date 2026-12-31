// The Inbox with a reading pane (`shell/inboxSplit.ts`): in a window of 1240 and over the list stays and what is opened
// from it stands beside it; narrower, it takes the list's place. One opened from anywhere else (a thread's card) takes
// the page at any width, its Back naming where it was opened: beside the list it would have no way back there. Inbox
// History is a page of its own at any width, and what is opened from it goes Back to it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { hubPid } from "./hub-pid.mjs";
import { createLatencyProxy } from "./latency-proxy.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const live = !!process.env.CHROME && existsSync(HUB);
const J = JSON.stringify;
// The demo's hub is told to offer Inbox History by name (`features.ts`), so it is there at whatever stage it is.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "inbox_history" });
const hubRun = (hub, args) => JSON.parse(execFileSync(HUB, [...args, "--data", hub]).toString());
const cmd = (hub, name, args, as) => hubRun(hub, ["cmd", name, J(args), ...(as ? ["--as-thread-id", as] : [])]);
const madeId = (out, kind) => J(out).match(new RegExp(`${kind}_[0-9A-HJKMNP-TV-Z]{26}`))?.[0];

const VIEW = (id) => `document.querySelector(${J(`.main.akv:is([data-ask="${id}"], [data-notice="${id}"])`)})`;
const ROW = (id) => `document.querySelector(${J(`.main.akn li:is([data-ask-id="${id}"], [data-notice-id="${id}"])`)})`;
const FACE = (id) => `${ROW(id)}?.querySelector(':scope > .ar')`;
/** The way out of what is open: Close beside the list, else the trail's nearest screen. */
const WAY = (id) => `(${VIEW(id)} && ${VIEW(id)}.querySelector('.akv-nav :is(.akv-x, .u-cr-it[data-parent]>.u-cr-a)'))`;
const place = (id) => `(() => {
  const v = ${VIEW(id)}?.getBoundingClientRect(), l = document.querySelector('.main.akn')?.getBoundingClientRect();
  return { view: v ? [Math.round(v.left), Math.round(v.right)] : null, list: l ? [Math.round(l.left), Math.round(l.right)] : null, end: innerWidth, open: ${ROW(id)}?.classList.contains('akr-op') ?? null, way: ${WAY(id)}?.getAttribute('aria-label') ?? ${WAY(id)}?.textContent.trim() ?? null };
})()`;
const escape = async (app) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
};
const press = async (app, key) => {
  const code = `Key${key.toUpperCase()}`, windowsVirtualKeyCode = key.toUpperCase().charCodeAt(0);
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode, text: key });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode });
};
/** Nothing of the Inbox is shown, and the address is no Inbox's: Back left it. */
const LEFT = `!/\\/inbox(\\/|$)/.test(location.hash) && !document.querySelector('.main.akv') && !document.querySelector('.main.akn')`;

test("what is opened from the Inbox stands beside its list, from 1240; from a thread it takes the page, its way up named", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Split pane" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Plan the move" }), "thr");
    const approve = (title) => madeId(cmd(app.hub, "ask.raise", { title, context: "The move is on Friday and this has to be settled before the van is booked.", parts: [{ kind: "approve", action: title, does: "Books it.", where: "The booking page", undo: "Cancel within a day." }] }, thread), "ask");
    const van = approve("Book the van");
    const boxes = approve("Order the boxes");
    const notice = madeId(cmd(app.hub, "notice.post", { project, thread, text: "The keys are ready\n\nPick them up at the desk.", key: "split-1" }, thread), "ntc");
    assert.ok(van && boxes && notice, J({ van, boxes, notice }));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${ROW(van)} && !!${ROW(boxes)} && !!${ROW(notice)}`, 20_000);

    // An ask, then a notice: each beside the list, its row marked, closed by Escape, the keyboard back on its row.
    for (const id of [van, notice]) {
      await app.run(`${FACE(id)}.click()`);
      await app.until(`!!${WAY(id)}`, 15_000);
      const at = await app.run(place(id));
      assert.ok(at.list && Math.abs(at.view[0] - at.list[1]) <= 1 && at.view[1] === at.end, `side by side, to the window's end: ${J(at)}`);
      assert.deepEqual([at.open, at.way], [true, "Close"], J(at));
      await escape(app);
      await app.until(`!document.querySelector('.main.akv') && document.activeElement === ${FACE(id)}`, 5_000);
    }

    // Another row while one is open: it takes the pane, and one Close leaves the list alone.
    await app.run(`${FACE(van)}.click()`);
    await app.until(`!!${VIEW(van)}`, 10_000);
    await app.run(`${FACE(boxes)}.click()`);
    await app.until(`!!${VIEW(boxes)}?.querySelector('.akv-x') && !${VIEW(van)}`, 10_000);
    await app.run(`${VIEW(boxes)}.querySelector('.akv-x').click()`);
    await app.until(`!document.querySelector('.main.akv') && document.activeElement === ${FACE(boxes)}`, 5_000);
    // The second one took the first's entry: Back from the list leaves the Inbox, never reopening the first.
    await app.run(`history.back()`);
    await app.until(LEFT, 10_000);

    // A notice beside the list, then an ask from the list: the ask is the list's (J or K steps to the other ask, as
    // the list orders them), it takes the notice's entry, and Close then Back leaves the Inbox.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${ROW(notice)} && !!${ROW(van)}`, 10_000);
    await app.run(`${FACE(notice)}.click()`);
    await app.until(`!!${VIEW(notice)}?.querySelector('.akv-x')`, 10_000);
    await app.run(`${FACE(van)}.click()`);
    await app.until(`!!${VIEW(van)}?.querySelector('.akv-x') && !${VIEW(notice)}`, 10_000);
    assert.equal(await app.run(`window.__pillFocus?.openedFromList?.() ?? "no __pillFocus"`), van, "opened beside a notice, the ask is the list's");
    await app.run(`document.activeElement?.blur?.()`);
    const vanFirst = await app.run(`(() => { const ids = [...document.querySelectorAll('.main.akn li[data-ask-id]')].map((l) => l.dataset.askId); return ids.indexOf(${J(van)}) < ids.indexOf(${J(boxes)}); })()`);
    await press(app, vanFirst ? "j" : "k");
    await app.until(`!!${VIEW(boxes)}?.querySelector('.akv-x') && !${VIEW(van)} && ${ROW(boxes)}?.classList.contains('akr-op')`, 10_000);
    await app.run(`${VIEW(boxes)}.querySelector('.akv-x').click()`);
    await app.until(`!document.querySelector('.main.akv') && !!${ROW(boxes)}`, 5_000);
    await app.run(`history.back()`);
    await app.until(LEFT, 10_000);

    // The list's head keeps its two presses in the list's own width; History takes the page, the list and what was open
    // with it gone, and an ask opened from it fills the page, its trail leading to History.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${ROW(van)}`, 10_000);
    await app.run(`${FACE(van)}.click()`);
    await app.until(`!!${VIEW(van)}?.querySelector('.akv-x')`, 10_000);
    const head = await app.run(`(() => {
      const mh = document.querySelector('.main.akn > .mh'), l = document.querySelector('.main.akn').getBoundingClientRect();
      const b = [...mh.children].filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return { is: e.className, left: r.left, right: r.right, mid: Math.round(r.top + r.height / 2), cut: e.scrollWidth > e.clientWidth + 1 }; });
      return { list: [l.left, l.right], b };
    })()`);
    assert.ok(head.b.some((e) => /mh-hist/.test(e.is)) && head.b.some((e) => /rq-go/.test(e.is)), J(head));
    for (const [i, e] of head.b.entries()) {
      assert.ok(!e.cut && e.left >= head.list[0] && e.right <= head.list[1] && Math.abs(e.mid - head.b[0].mid) <= 2 && (!i || e.left >= head.b[i - 1].right), `on one line, whole, none over another: ${J(head)}`);
    }
    if (process.env.SPLIT_SHOTS) writeFileSync(`${process.env.SPLIT_SHOTS}/split-history-head.png`, Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    await app.run(`document.querySelector('.main.akn .mh-hist').click()`);
    await app.until(`!!document.querySelector('.main.ih') && /\\/inbox\\/history$/.test(location.hash) && !document.querySelector('.main.akn') && !document.querySelector('.main.akv')`, 10_000);
    await app.until(`!!document.querySelector('.ih-row[data-entry="${boxes}"]')`, 10_000);
    if (process.env.SPLIT_SHOTS) writeFileSync(`${process.env.SPLIT_SHOTS}/split-history-page.png`, Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    await app.run(`document.querySelector('.ih-row[data-entry="${boxes}"]').click()`);
    await app.until(`!!${WAY(boxes)}`, 15_000);
    const past = await app.run(place(boxes));
    assert.deepEqual([past.list, past.way], [null, "Inbox history"], J(past));
    await app.run(`${WAY(boxes)}.click()`);
    await app.until(`!!document.querySelector('.main.ih') && !document.querySelector('.main.akv')`, 10_000);

    // From the thread that asked: the page is the ask's, under the thread.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`location.hash.includes(${J(thread)}) && !document.querySelector('.main.akn')`, 15_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(van)} } })`);
    await app.until(`!!${WAY(van)}`, 15_000);
    const alone = await app.run(place(van));
    assert.equal(alone.list, null, `no list beside it: ${J(alone)}`);
    assert.equal(alone.way, "Plan the move");

    // A narrower window: the open one takes the list's place, as before.
    // Past the frames the app hears of its new width in: a row pressed before then opens beside the list.
    await size(app, 1200, 900);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${ROW(boxes)}`, 10_000);
    await app.run(`${FACE(boxes)}.click()`);
    await app.until(`!!${WAY(boxes)} && !document.querySelector('.main.akn')`, 15_000);
    const narrow = await app.run(place(boxes));
    assert.deepEqual([narrow.list, narrow.way], [null, "Inbox"], J(narrow));
  } finally {
    await app.close();
  }
});

/** The window made `width` wide (and `height` high), its own size said back before anything is read. */
const size = async (app, width, height) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
  await app.until(`innerWidth === ${width} && innerHeight === ${height}`, 5_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
};
/** Past `n` frames, however long the machine takes to draw them. */
const drawn = (app, n) => app.run(`new Promise((r) => { let n = ${n}; const f = () => (n-- ? requestAnimationFrame(f) : r(true)); f(); })`);
const LIST = `document.querySelector('.main.akn')`;
/** Made narrower: what was open beside the list has the page, no Close, its trail's Inbox the way up. */
const ALONE = (id) => `(!!${VIEW(id)} && !${VIEW(id)}.querySelector('.akv-x') && !!${LIST}?.hidden && ${WAY(id)}?.textContent.trim() === 'Inbox')`;
/** What scrolls the list: the nearest scroller at or over its rows. */
const SCROLLER = `(() => { let e = ${LIST}?.querySelector('.akn-l'); while (e && !(e.scrollHeight > e.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(e).overflowY))) e = e.parentElement; return e; })()`;
const shot = async (app, name) => {
  if (process.env.SPLIT_SHOTS) writeFileSync(`${process.env.SPLIT_SHOTS}/${name}.png`, Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
};

test("a window resized across 1240 draws neither the list nor what is open afresh: its scroll, its cursor and the ask stay", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 520, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Resized" }), "prj");
    const asks = [];
    for (let i = 1; i <= 14; i++) {
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: `Errand ${i}` }), "thr");
      asks.push(madeId(cmd(app.hub, "ask.raise", { title: `Run errand ${i}`, context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: `Run errand ${i}`, does: "Runs it.", where: "Town", undo: "Turn back." }] }, thread), "ask"));
    }
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`document.querySelectorAll('.main.akn li[data-ask-id]').length >= 5`, 20_000);
    await app.run(`[...document.querySelectorAll('.main.akn .lk.sa')].find((b) => /more/.test(b.textContent))?.click()`);
    await app.until(`document.querySelectorAll('.main.akn li[data-ask-id]').length === 14`, 10_000);

    // The list alone: the same element at either width, where it was scrolled, its cursor on the same row.
    // K with nothing picked picks the last row, which scrolls into sight.
    await press(app, "k");
    await app.until(`!!document.querySelector('.main.akn li.cur') && !!${SCROLLER} && ${SCROLLER}.scrollTop > 0`, 5_000);
    const cur = await app.run(`document.querySelector('.main.akn li.cur').dataset.askId`);
    await app.run(`(${LIST}.__was = true)`);
    await size(app, 1200, 520);
    const bare = `({ same: ${LIST}?.__was === true, cur: document.querySelector('.main.akn li.cur')?.dataset.askId ?? null, top: ${SCROLLER}?.scrollTop ?? 0 })`;
    for (const width of [1200, 1440]) {
      await size(app, width, 520);
      const now = await app.run(bare);
      assert.ok(now.same && now.cur === cur && now.top > 0, `at ${width}, as it was: ${J(now)}`);
    }

    // An ask beside it: narrower, the ask has the page and the list is out of sight; wider, both are as they were.
    await app.run(`${FACE(cur)}.click()`);
    await app.until(`!!${VIEW(cur)}?.querySelector('.akv-x')`, 15_000);
    await app.until(`!!${SCROLLER}`, 5_000);
    await app.run(`new Promise((r) => setTimeout(r, 300))`);
    const top = await app.run(`(() => { const s = ${SCROLLER}; s.scrollTop = Math.round((s.scrollHeight - s.clientHeight) / 2); ${VIEW(cur)}.__was = true; return s.scrollTop; })()`);
    assert.ok(top > 0, "the list beside the ask scrolls");
    await shot(app, "split-resize-1440-before");
    await size(app, 1200, 520);
    await app.until(ALONE(cur), 5_000);
    const narrow = await app.run(`({ view: ${VIEW(cur)}?.__was === true, drawn: ${LIST}?.getClientRects().length ?? 0, kept: ${LIST}?.__was === true, pane: getComputedStyle(document.querySelector('.scr.app')).getPropertyValue('--pane-w'), wide: Math.round(${VIEW(cur)}.getBoundingClientRect().width) })`);
    assert.deepEqual([narrow.view, narrow.drawn, narrow.kept], [true, 0, true], J(narrow));
    assert.ok(parseInt(narrow.pane, 10) > 600, `the pane's width is the ask's, never the hidden list's: ${J(narrow)}`);
    await shot(app, "split-resize-1200");
    await size(app, 1440, 520);
    await app.until(`!!${VIEW(cur)}?.querySelector('.akv-x')`, 5_000);
    const back = await app.run(`({ view: ${VIEW(cur)}?.__was === true, list: ${LIST}?.__was === true, top: ${SCROLLER}?.scrollTop ?? 0 })`);
    assert.ok(back.view && back.list && Math.abs(back.top - top) <= 2, `as it was left (${top}): ${J(back)}`);
    await shot(app, "split-resize-1440-after");

    // Closed while narrow: the list it stood beside comes back in its place, the keyboard on the row.
    await size(app, 1200, 520);
    await app.until(ALONE(cur), 5_000);
    await app.run(`${WAY(cur)}.click()`);
    await app.until(`!document.querySelector('.main.akv') && ${LIST}?.__was === true && ${LIST}.getClientRects().length > 0 && document.activeElement === ${FACE(cur)}`, 5_000);
  } finally {
    await app.close();
  }
});

test("stepped on while the window is narrow, the ask open has its row in sight once the list is back beside it, its fold opened", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Stepped" }), "prj");
    for (let i = 1; i <= 14; i++) {
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: `Errand ${i}` }), "thr");
      cmd(app.hub, "ask.raise", { title: `Run errand ${i}`, context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: `Run errand ${i}`, does: "Runs it.", where: "Town", undo: "Turn back." }] }, thread);
    }
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    // Folded to its first five.
    await app.until(`document.querySelectorAll('.main.akn li[data-ask-id]').length === 5 && /9 more/.test(document.querySelector('.main.akn .lk.sa')?.textContent ?? '')`, 20_000);
    const first = await app.run(`document.querySelector('.main.akn li[data-ask-id]').dataset.askId`);
    await app.run(`${FACE(first)}.click()`);
    await app.until(`!!${VIEW(first)}?.querySelector('.akv-x')`, 15_000);
    await size(app, 1200, 900);
    await app.until(ALONE(first), 5_000);
    let at = first;
    for (let i = 0; i < 9; i++) {
      await press(app, "j");
      await app.until(`(document.querySelector('.main.akv .akv-a') && document.querySelector('.main.akv').dataset.ask) !== ${J(at)} && !!document.querySelector('.main.akv .akv-a')`, 10_000);
      at = await app.run(`document.querySelector('.main.akv').dataset.ask`);
    }
    assert.equal(await app.run(`${ROW(at)} === null`), true, "the tenth: still folded away in the list kept out of sight");
    await size(app, 1440, 900);
    await app.until(`!!${VIEW(at)}?.querySelector('.akv-x') && !!${ROW(at)}?.classList.contains('akr-op')`, 5_000);
    await app.until(`(() => { const r = ${ROW(at)}.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`, 5_000);
    await shot(app, "split-stepped-narrow");
  } finally {
    await app.close();
  }
});

test("an ask opened by its address before the list has its row: its group unfolds once the row comes, then stays as the member folds it", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  let proxy = null;
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Late rows" }), "prj");
    const raise = (title, blocking) => {
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: `${title}, planned` }), "thr");
      return madeId(cmd(app.hub, "ask.raise", { title, blocking, context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: title, does: "Runs it.", where: "Town", undo: "Turn back." }] }, thread), "ask");
    };
    const held = raise("Hold the van", true);
    raise("Order the boxes", false);
    proxy = await createLatencyProxy(app.port);
    const caughtUp = `location.port === ${J(String(proxy.port))} && typeof __pill !== 'undefined' && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`;
    await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/#/p/${project}/inbox` });
    await app.until(`${caughtUp} && !!${ROW(held)}`, 60_000);
    const OPEN = `document.querySelector('.main.akn .gp[data-group="open"] h2 .fw')`;
    assert.equal(await app.run(`${OPEN}?.getAttribute('aria-expanded')`), "false", "Non-blocking starts folded beside Blocking");

    // Raised while the hub's rows are kept from the page: opened, it stands beside a list that does not hold it yet.
    proxy.holdRows();
    const late = raise("Book the hall", false);
    await app.run(`(location.hash = ${J(`#/p/${project}/inbox/${late}`)}, true)`);
    await app.until(`document.querySelector('.app.r27')?.classList.contains('ib-on') && location.hash.includes(${J(late)})`, 15_000);
    // Well past the frame its row was looked for in.
    await drawn(app, 10);
    assert.deepEqual(await app.run(`({ row: !!${ROW(late)}, open: ${OPEN}?.getAttribute('aria-expanded') })`), { row: false, open: "false" }, "not listed yet, nothing unfolded for it");

    proxy.releaseRows();
    await app.until(`!!${ROW(late)}?.classList.contains('akr-op') && ${OPEN}?.getAttribute('aria-expanded') === 'true'`, 10_000);
    await app.until(`(() => { const r = ${ROW(late)}.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`, 5_000);
    await shot(app, "split-late-row");

    // Folded by the member with it still open: another ask listed never unfolds it again.
    await app.run(`${OPEN}.click()`);
    await app.until(`${OPEN}?.getAttribute('aria-expanded') === 'false'`, 5_000);
    const count = `Number(${OPEN}?.querySelector('.num')?.textContent)`;
    const before = await app.run(count);
    raise("Return the keys", false);
    await app.until(`${count} === ${before + 1}`, 10_000);
    await drawn(app, 10);
    assert.equal(await app.run(`${OPEN}.getAttribute('aria-expanded')`), "false", "stays folded");
  } finally {
    await proxy?.close().catch(() => {});
    await app.close();
  }
});

test("the last ask answered while the list is kept out of sight: the list comes back with All clear in view, no further down than that takes; scrolled since, it stays where it is", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 520, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Cleared narrow" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Book the hall" }), "thr");
    // The notices are what the list still scrolls by once no ask is left in it.
    const notes = [];
    for (let i = 1; i <= 14; i++) notes.push(madeId(cmd(app.hub, "notice.post", { project, thread, text: `Hall note ${i}\n\nKept for later.`, key: `hall-${i}` }, thread), "ntc"));
    // A draft's yes waits for the hub before its screen closes, so the ask leaves the list while that is still hidden.
    const ask = madeId(cmd(app.hub, "ask.raise", { thread, title: "Reply to the hall", context: "They hold the date until Friday and want a word from us.", parts: [{ kind: "draft", recipient: "the events team", text: "Thank you, we confirm the old hall." }] }), "ask");
    assert.ok(ask && notes.every(Boolean), J({ ask, notes }));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${ROW(ask)} && document.querySelectorAll('.main.akn li.akno').length >= 5`, 20_000);
    await app.run(`[...document.querySelectorAll('.main.akn .lk.sa')].find((b) => /more/.test(b.textContent))?.click()`);
    await app.until(`document.querySelectorAll('.main.akn li.akno').length === 14`, 10_000);
    await app.run(`${FACE(ask)}.click()`);
    await app.until(`!!${VIEW(ask)}?.querySelector('.akv-x') && !!${SCROLLER}`, 15_000);
    await drawn(app, 6);
    const middle = `(() => { const s = ${SCROLLER}; s.scrollTop = Math.round((s.scrollHeight - s.clientHeight) / 2); return s.scrollTop; })()`;
    const before = await app.run(middle);
    assert.ok(before > 100, `the list beside the ask scrolls: ${before}`);
    await size(app, 1200, 520);
    await app.until(ALONE(ask), 5_000);

    const send = `[...${VIEW(ask)}.querySelectorAll('button.pri')].find((b) => b.textContent.trim() === 'Send')`;
    await app.until(`!!${send} && !${send}.disabled`, 10_000);
    const CLEAR = `document.querySelector('.main.akn .aclr')`;
    // Where All clear stood in each frame drawn with it, as the browser measured it after that frame's last layout: read by a
    // script it may stand elsewhere until the first, as the list finds its width only then. Watched anew in each frame: one
    // watch says nothing of what comes on out of view and stays there.
    await app.run(`(() => {
      const seen = window.__clear = [];
      const each = () => {
        const c = ${CLEAR};
        if (c) new IntersectionObserver((es, io) => { io.disconnect(); for (const { boundingClientRect: r } of es) if (r.height > 0) seen.push([Math.round(r.top), Math.round(r.bottom)]); }).observe(c);
        requestAnimationFrame(each);
      };
      each();
      return true;
    })()`);
    await app.run(`${send}.click()`);
    await app.until(`!document.querySelector('.main.akv') && ${LIST}?.getClientRects().length > 0 && !!${CLEAR} && !${ROW(ask)}`, 15_000);
    // Past the frames a list is still put back in, counted as they are drawn: on a busy machine none may be for a while.
    await drawn(app, 10);
    const at = await app.run(`(() => { const s = ${SCROLLER}, c = ${CLEAR}.getBoundingClientRect(); return { top: s?.scrollTop ?? null, more: s ? s.scrollHeight - s.clientHeight : 0, clear: [Math.round(c.top), Math.round(c.bottom)], high: innerHeight }; })()`);
    assert.ok(at.more > 100, `still long enough to be scrolled past it: ${J(at)}`);
    assert.ok(at.top > 0 && at.clear[0] >= 0 && Math.abs(at.clear[1] - at.high) <= 2, `under its notices, All clear in view and no further: ${J(at)}`);
    const seen = await app.run(`window.__clear`);
    assert.ok(seen.length >= 6, `seen in the frames drawn: ${J(seen)}`);
    assert.ok(seen.every(([top, bottom]) => top >= 0 && bottom <= at.high + 2), `never drawn out of view first: ${J(seen)}`);
    await shot(app, "split-cleared-narrow");

    // Seen once, it moves the list no more: hidden and back, the list is where it was scrolled since.
    await size(app, 1440, 520);
    await app.run(`${FACE(notes[7])}.click()`);
    await app.until(`!!${VIEW(notes[7])}?.querySelector('.akv-x') && !!${SCROLLER}`, 15_000);
    await drawn(app, 6);
    const since = await app.run(middle);
    assert.ok(since > 100 && (await app.run(`!!${CLEAR}`)), `scrolled, All clear still said: ${since}`);
    await size(app, 1200, 520);
    await app.until(ALONE(notes[7]), 5_000);
    await size(app, 1440, 520);
    await app.until(`!!${VIEW(notes[7])}?.querySelector('.akv-x')`, 5_000);
    await drawn(app, 6);
    const back = await app.run(`${SCROLLER}?.scrollTop ?? 0`);
    assert.ok(Math.abs(back - since) <= 2, `as it was left (${since}): ${back}`);
  } finally {
    await app.close();
  }
});

test("another project's ask opened while the list is kept out of sight: the list is let go, and that project's Inbox is never drawn nor counted as looked at", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const make = (name) => {
      const project = madeId(cmd(app.hub, "project.create", { name }), "prj");
      const thread = madeId(cmd(app.hub, "thread.create", { project, title: `${name} errands` }), "thr");
      const ask = madeId(cmd(app.hub, "ask.raise", { title: `Settle ${name}`, context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: `Settle ${name}`, does: "Settles it.", where: "Town", undo: "Turn back." }] }, thread), "ask");
      return { project, ask };
    };
    const a = make("Alder"), b = make("Birch");
    const looked = (p) => `((JSON.parse(localStorage.getItem('pill.seen.rev') ?? '{}').needs_you ?? {})[${J(p)}] ?? null)`;
    await app.run(`__pill.go({ project: ${J(a.project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${ROW(a.ask)} && ${looked(a.project)} !== null`, 20_000);
    await app.run(`${FACE(a.ask)}.click()`);
    await app.until(`!!${VIEW(a.ask)}?.querySelector('.akv-x')`, 15_000);
    await size(app, 1200, 900);
    await app.until(ALONE(a.ask), 5_000);
    // Any list drawn from here on, for however short a while.
    await app.run(`(() => { window.__lists = 0; new MutationObserver((rs) => { for (const r of rs) for (const n of r.addedNodes) if (n.nodeType === 1 && (n.matches('.main.akn') || n.querySelector('.main.akn'))) window.__lists++; }).observe(document.body, { childList: true, subtree: true }); return true; })()`);
    await app.run(`__pill.go({ project: ${J(b.project)}, screen: { kind: "needs", ask: ${J(b.ask)} } })`);
    await app.until(`!!${VIEW(b.ask)}?.querySelector('.akv-a')`, 15_000);
    await app.run(`new Promise((r) => setTimeout(r, 500))`);
    assert.deepEqual(await app.run(`[${LIST} === null, window.__lists, ${looked(b.project)}]`), [true, 0, null], "no list kept or drawn, Birch's Inbox not looked at");
    // Wide: Birch's own list stands beside its ask, seen now that it is.
    await size(app, 1440, 900);
    await app.until(`!!${VIEW(b.ask)}?.querySelector('.akv-x') && !!${ROW(b.ask)} && ${LIST}.getClientRects().length > 0 && ${looked(b.project)} !== null`, 10_000);
  } finally {
    await app.close();
  }
});

test("a notice beside the list: J and K step to the next and the one before, one folded away too, never from a field", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Told" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Tell the news" }), "thr");
    for (let i = 1; i <= 7; i++) cmd(app.hub, "notice.post", { project, thread, text: `News ${i}\n\nMore of news ${i}.`, key: `news-${i}` }, thread);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`document.querySelectorAll('.main.akn li.akno').length === 5 && !![...document.querySelectorAll('.main.akn .lk.sa')].find((b) => /Show 2 more/.test(b.textContent))`, 20_000);
    const first = await app.run(`document.querySelector('.main.akn li.akno').dataset.noticeId`);
    const drawn = (id) => `!!${VIEW(id)}?.querySelector('.akv-x') && ${ROW(id)}?.classList.contains('akr-op')`;
    await app.run(`${FACE(first)}.click()`);
    await app.until(drawn(first), 15_000);
    const seen = [first];
    const stepTo = async (key, was) => {
      await press(app, key);
      await app.until(`!${VIEW(was)} && !!document.querySelector('.main.akv[data-notice] .akv-x')`, 10_000);
      const id = await app.run(`document.querySelector('.main.akv[data-notice]').dataset.notice`);
      await app.until(`${drawn(id)} && document.activeElement === ${VIEW(id)}.querySelector('h1')`, 5_000);
      return id;
    };
    for (let i = 1; i < 7; i++) seen.push(await stepTo("j", seen.at(-1)));
    const rows = await app.run(`[...document.querySelectorAll('.main.akn li.akno')].map((l) => l.dataset.noticeId)`);
    assert.deepEqual(seen, rows, "all seven in the list's order, the two folded away shown as they are reached");
    await shot(app, "notice-jk-last");
    // Past the last: nothing moves. K: the one before.
    await press(app, "j");
    await app.run(`new Promise((r) => setTimeout(r, 300))`);
    assert.equal(await app.run(drawn(seen[6])), true, "J on the last stays on it");
    assert.equal(await stepTo("k", seen[6]), seen[5]);
    // Typed in the reply: a letter, never a step.
    await app.run(`${VIEW(seen[5])}.querySelector('.akn-foot .nc-line textarea').focus()`);
    await app.until(`document.activeElement?.matches?.('textarea, [contenteditable="true"]')`, 5_000);
    await press(app, "j");
    await press(app, "k");
    await app.run(`new Promise((r) => setTimeout(r, 300))`);
    assert.deepEqual(await app.run(`[${drawn(seen[5])}, document.activeElement.value ?? document.activeElement.textContent]`), [true, "jk"]);
    // One entry over the list however many were stepped through: Close, then Back, leaves the Inbox.
    await app.run(`${VIEW(seen[5])}.querySelector('.akv-x').click()`);
    await app.until(`!document.querySelector('.main.akv') && !!${ROW(seen[5])}`, 5_000);
    await app.run(`history.back()`);
    await app.until(LEFT, 10_000);
  } finally {
    await app.close();
  }
});

test("a notice stepped to on a slow line has the keyboard at once, and its files coming after never take it from a comment being written", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  let held = 0;
  const letGo = () => {
    if (held) process.kill(held, "SIGCONT");
    held = 0;
  };
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Slow line" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Tell the news" }), "thr");
    for (let i = 1; i <= 3; i++) cmd(app.hub, "notice.post", { project, thread, text: `News ${i}\n\nMore of news ${i}.`, key: `slow-${i}` }, thread);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`document.querySelectorAll('.main.akn li.akno').length === 3`, 20_000);
    const [first, second] = await app.run(`[...document.querySelectorAll('.main.akn li.akno')].map((l) => l.dataset.noticeId)`);
    // Each read of the second's files, begun and answered.
    await app.run(`(() => { const p = __pill.the(), o = p.read; window.__files = { begun: 0, answered: 0 }; p.read = (n, a) => { const r = o.call(p, n, a); if (n === 'deliverables.pins' && a?.notice === ${J(second)}) { window.__files.begun++; const end = () => { window.__files.answered++; }; r.then(end, end); } return r; }; return true; })()`);
    await app.run(`${FACE(first)}.click()`);
    await app.until(`!!${VIEW(first)}?.querySelector('.akv-x') && !!${VIEW(first)}.querySelector('.akn-actions')`, 15_000);
    held = hubPid(app.hub);
    process.kill(held, "SIGSTOP");
    await press(app, "j");
    await app.until(`!${VIEW(first)} && !!${VIEW(second)}?.querySelector('.akn-actions') && window.__files.begun > 0`, 10_000);
    await app.run(`new Promise((r) => setTimeout(r, 200))`);
    assert.deepEqual(await app.run(`[window.__files.answered, document.activeElement === ${VIEW(second)}.querySelector('h1'), document.activeElement.tagName]`), [0, true, "H1"], "its files not read yet, its title has the keyboard");
    await app.run(`${VIEW(second)}.querySelector('.akn-foot .nc-line textarea').focus()`);
    await app.until(`document.activeElement?.matches?.('textarea, [contenteditable="true"]')`, 5_000);
    for (const key of ["a", "b"]) await press(app, key);
    assert.equal(await app.run(`window.__files.answered`), 0, "written while its files are still read");
    letGo();
    await app.until(`window.__files.answered === window.__files.begun`, 15_000);
    await app.run(`new Promise((r) => setTimeout(r, 300))`);
    await press(app, "j");
    await app.run(`new Promise((r) => setTimeout(r, 300))`);
    assert.deepEqual(
      await app.run(`[!!${VIEW(second)}, document.activeElement?.matches?.('textarea, [contenteditable="true"]') ?? false, document.activeElement?.value ?? document.activeElement?.textContent]`),
      [true, true, "abj"],
      "the comment keeps the keyboard and its words, and J is a letter in it",
    );
  } finally {
    letGo();
    await app.close();
  }
});

for (const kind of ["ask", "notice"]) test(`${kind === "ask" ? "an ask" : "a notice"} opened again before the list has drawn its next frame keeps the keyboard: the list never takes it back`, { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Quick hands" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Tell the news" }), "thr");
    const notice = madeId(cmd(app.hub, "notice.post", { project, thread, text: "The news\n\nMore of the news.", key: "late-frame" }, thread), "ntc");
    const ask = madeId(cmd(app.hub, "ask.raise", { title: "Run the errand", context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: "Run the errand", does: "Runs it.", where: "Town", undo: "Turn back." }] }, thread), "ask");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`[${[ask, notice].map(ROW).join(", ")}].every(Boolean)`, 20_000);
    // A busy machine's late frame, made here: what asks for one while `__late.on` waits for `__late.run()`.
    await app.run(`(() => {
      const raf = window.requestAnimationFrame.bind(window), cancel = window.cancelAnimationFrame.bind(window);
      const late = (window.__late = { on: false, held: new Map(), run() { const all = [...late.held.values()]; late.held.clear(); for (const f of all) f(performance.now()); return all.length; } });
      let n = -1;
      window.requestAnimationFrame = (f) => (late.on ? (late.held.set(n, f), n--) : raf(f));
      window.cancelAnimationFrame = (id) => (late.held.delete(id) ? undefined : cancel(id));
      return true;
    })()`);
    const frames = () => app.run(`new Promise((r) => { let n = 4; const f = () => (n-- ? requestAnimationFrame(f) : r(true)); f(); })`);
    const id = kind === "ask" ? ask : notice;
    const open = async () => {
      await app.run(`${FACE(id)}.click()`);
      await app.until(`!!${VIEW(id)}?.querySelector('.akv-x')`, 15_000);
    };
    // An ask opened has the keyboard on its title. A notice clicked takes it nowhere, so the member's own press does: the
    // reply line at its foot.
    const has = kind === "ask" ? `document.activeElement === ${VIEW(id)}?.querySelector('h1')` : `!!${VIEW(id)}?.contains(document.activeElement) && document.activeElement.matches('textarea, [contenteditable="true"]')`;
    const take = async () => {
      if (kind === "notice") {
        const line = `${VIEW(id)}?.querySelector('.akn-foot .nc-line textarea')`;
        await app.until(`!!${line}`, 10_000);
        await app.run(`${line}.focus()`);
      }
      await app.until(has, 15_000);
    };
    await open();
    await take();
    await frames();
    // Closed, its frame late, and opened again before it comes.
    await app.run(`(__late.on = true)`);
    await app.run(`${VIEW(id)}.querySelector('.akv-x').click()`);
    await app.until(`!document.querySelector('.main.akv')`, 5_000);
    await app.run(`!(__late.on = false)`);
    await open();
    await take();
    assert.ok((await app.run(`__late.run()`)) > 0, "the list had asked for its frame");
    await frames();
    assert.equal(await app.run(has), true, `what was opened again keeps the keyboard: ${await app.run(`document.activeElement?.outerHTML.slice(0, 120)`)}`);
    // Closed and left so, the keyboard goes back to its row, as ever.
    await app.run(`${VIEW(id)}.querySelector('.akv-x').click()`);
    await app.until(`!document.querySelector('.main.akv') && document.activeElement === ${FACE(id)}`, 5_000);
  } finally {
    await app.close();
  }
});

test("the keys' hint on a notice beside the list is an ask's own, and comes and goes as notices do; the open row stands clear", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  // The hint is a mouse's alone (ask-view.css).
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Hinted" }), "prj");
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Tell the news" }), "thr");
    const post = (n) => madeId(cmd(app.hub, "notice.post", { project, thread, text: `News ${n}\n\nMore of news ${n}.`, key: `hint-${n}` }, thread), "ntc");
    const asks = [1, 2].map((n) => madeId(cmd(app.hub, "ask.raise", { title: `Run errand ${n}`, context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: `Run errand ${n}`, does: "Runs it.", where: "Town", undo: "Turn back." }] }, thread), "ask"));
    const [one, two, three] = [post(1), post(2), post(3)];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`[${[...asks, one, two, three].map(ROW).join(", ")}].every(Boolean)`, 20_000);

    // The hint as drawn: its words, its type, and where it stands in the head. An ask's says A Answer too, and has its
    // stepper after it; a notice has nothing to answer.
    const hint = (id) => `(() => {
      const nav = ${VIEW(id)}?.querySelector('.akv-nav'), k = nav?.querySelector('.akv-kh');
      if (!k || !k.getClientRects().length) return null;
      const s = getComputedStyle(k), c = getComputedStyle(k.querySelector('kbd')), n = nav.getBoundingClientRect(), r = k.getBoundingClientRect(), x = nav.querySelector('.akv-x').getBoundingClientRect();
      return { words: k.textContent.replace(/\\s+/g, ' ').trim(), type: [s.fontSize, s.fontWeight, s.color, c.fontSize, c.fontWeight, c.color, c.borderRadius, c.height], end: Math.round(n.right - r.right), off: Math.round(Math.abs((r.top + r.bottom - x.top - x.bottom) / 2)) };
    })()`;
    await app.run(`${FACE(asks[0])}.click()`);
    await app.until(`!!${hint(asks[0])}`, 15_000);
    const asked = await app.run(hint(asks[0]));
    const title = (id) => `(() => { const h = ${VIEW(id)}.querySelector('h1.akv-t'), s = getComputedStyle(h); return [s.fontSize, s.fontWeight, s.lineHeight, s.letterSpacing, Math.round(h.getBoundingClientRect().top)]; })()`;
    const askTitle = await app.run(title(asks[0]));
    await shot(app, "hint-ask");
    await app.run(`${FACE(two)}.click()`);
    await app.until(`!!${hint(two)}`, 15_000);
    const told = await app.run(hint(two));
    assert.deepEqual([told.words, told.type, told.end], ["J K Move", asked.type, 0], `an ask's hint, at the head's end: ${J({ asked, told })}`);
    assert.ok(asked.words.startsWith("J K Move") && told.off <= 1, `on Close's line: ${J({ asked, told })}`);
    // The title reads as an ask's does, on the same line of the pane, and its time as its row's.
    assert.deepEqual(await app.run(title(two)), askTitle, "whatever the pointer: Close is a finger's size where the stepper is");
    assert.equal(await app.run(`${VIEW(two)}.querySelector('.akv-m > .akv-fact:last-of-type > bdi').textContent`), await app.run(`${ROW(two)}.querySelector('.akr-at').textContent`));
    await shot(app, "hint-notice");

    // The open row: no hairline along its rounded ground, above it or below; the others keep theirs.
    const line = (id) => `getComputedStyle(${ROW(id)}, '::before').display`;
    assert.deepEqual(await app.run(`[${line(two)}, ${line(one)}]`), ["none", "none"], "none along the open row (the newest first: one stands under two)");
    await app.run(`${FACE(three)}.click()`);
    await app.until(`!!${VIEW(three)}?.querySelector('.akv-x') && ${ROW(three)}.classList.contains('akr-op')`, 10_000);
    assert.deepEqual(await app.run(`[${line(two)}, ${line(one)}]`), ["none", "block"], "it follows the open row");
    // Notices stand on the asks' columns: the time and the row's own press at the same end.
    const ends = (id) => `[${ROW(id)}.querySelector('.akr-at').getBoundingClientRect().right, ${ROW(id)}.lastElementChild.getBoundingClientRect().right].map(Math.round)`;
    assert.deepEqual(await app.run(ends(one)), await app.run(ends(asks[0])), "the time and the press where an ask's are");

    // Gone while the open one is alone, back as another comes: the same page all along, never opened again.
    await app.run(`(${VIEW(three)}.__was = true)`);
    for (const id of [one, two]) await app.run(`${ROW(id)}.querySelector('.akno-x').click()`);
    await app.until(`${VIEW(three)}?.__was === true && !${VIEW(three)}.querySelector('.akv-kh')`, 10_000);
    await shot(app, "hint-alone");
    const four = post(4);
    await app.until(`!!${ROW(four)} && ${VIEW(three)}?.__was === true && !!${hint(three)}`, 10_000);
    // Narrower it has the page, and J and K are not its: no hint.
    await size(app, 1200, 900);
    await app.until(`${VIEW(three)}?.__was === true && ${ALONE(three)} && !${VIEW(three)}.querySelector('.akv-kh')`, 5_000);
    await size(app, 1440, 900);
    await app.until(`!!${hint(three)}`, 5_000);
  } finally {
    await app.close();
  }
});

test("Snooze beside the list opens the next ask of another thread, the list after the last; one asleep says until when", { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Sleepy" }), "prj");
    const made = (title) => madeId(cmd(app.hub, "thread.create", { project, title }), "thr");
    const ask = (thread, title) => madeId(cmd(app.hub, "ask.raise", { title, context: "It has to be settled before the van is booked.", parts: [{ kind: "approve", action: title, does: "Does it.", where: "Town", undo: "Turn back." }] }, thread), "ask");
    const other = ask(made("The other thread"), "Paint the door");
    const pair = made("Two at once");
    const two = [ask(pair, "Buy the paint"), ask(pair, "Buy the brush")];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`[${[other, ...two].map(ROW).join(", ")}].every(Boolean)`, 20_000);
    const order = await app.run(`[...document.querySelectorAll('.main.akn li[data-ask-id]')].map((l) => l.dataset.askId)`);
    assert.equal(order[2], other, `the newest first, the other thread's last: ${J(order)}`);
    const label = (id) => `${VIEW(id)}?.querySelector('.akv-sz')?.getAttribute('aria-label')`;
    const under = [];
    const menu = async (id, pick) => {
      await app.until(`!!${VIEW(id)}?.querySelector('.akv-sz')`, 15_000);
      // The ask has taken the focus it takes as it opens, and a toast that stepped aside for the last menu is back: what
      // stands over Snooze now is what the press meets.
      // It is back once drawn so: its fade runs on frames and `data-back` on a timer, so on a busy machine the mark can
      // go while the deck is still unseen, and the press then meets a toast that was not there when looked for.
      await app.until(`!!document.activeElement?.closest?.('.main.akv') && !document.querySelector('.u-toast-stack:is([data-back], [data-yield])') && !document.querySelector('.u-toast-stack')?.getAnimations().length`, 10_000);
      const at = await app.run(`(() => { const b = ${VIEW(id)}.querySelector('.akv-sz'), r = b.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2, e = document.elementFromPoint(x, y); return { x, y, clear: b.contains(e), toast: !!e?.closest('.u-toast-item') }; })()`);
      if (at.clear) {
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
      } else {
        // The last snooze's toast stands in the corner, over the title's row: opened from the keyboard, as it is reached
        // while the toast is up (as test/instant-asks.test.mjs opens More). Nothing else may stand there.
        assert.ok(at.toast, `only a toast over Snooze: ${J(at)}`);
        under.push(id);
        await app.run(`(${VIEW(id)}.querySelector('.akv-sz').focus(), true)`);
        const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", ...enter });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
      }
      await app.until(`!!document.querySelector('.snz .mi')`, 5_000).catch(async (e) => {
        const now = await app.run(`(() => { const b = ${VIEW(id)}?.querySelector('.akv-sz'), r = b?.getBoundingClientRect(), e = r && document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2), d = document.activeElement, s = document.querySelector('.u-toast-stack'); return { snooze: r && [r.left, r.top, r.width, r.height], open: b?.getAttribute('aria-expanded'), over: e && e.tagName + '.' + e.getAttribute('class'), focus: d && d.tagName + '.' + d.getAttribute('class'), stack: s && { ...s.dataset }, toasts: [...document.querySelectorAll('.u-toast-item')].map((t) => [t.textContent.slice(0, 60), 'leaving' in t.dataset]), hash: location.hash }; })()`);
        throw new Error(`${e.message}: ${J({ id, at, now })}`);
      });
      await app.run(`new Promise((r) => setTimeout(r, 250))`);
      await app.run(`(() => { const i = [...document.querySelectorAll('.snz .mi')]; (${pick})(i).click(); })()`);
    };
    const preset = `(i) => i.find((x) => !/Unsnooze/.test(x.textContent))`;

    // The first of the pair: its thread's other ask sleeps with it, so the other thread's opens, never the sibling.
    await app.run(`${FACE(order[0])}.click()`);
    await app.until(`${label(order[0])} === 'Snooze'`, 15_000);
    await menu(order[0], preset);
    assert.deepEqual(under, [], "nothing over the first one's Snooze");
    await app.until(`!!${VIEW(other)}?.querySelector('.akv-x') && !${VIEW(order[0])} && ${ROW(other)}?.classList.contains('akr-op')`, 10_000);
    await shot(app, "snooze-next");
    // The last one: the list alone.
    await menu(other, preset);
    assert.deepEqual(under, [other], "the first snooze's toast stands over the next ask's Snooze");
    await app.until(`!document.querySelector('.main.akv') && !!${LIST}`, 10_000);

    // Opened from Snoozed: it says until when, another time keeps it open, and Unsnooze brings it back in place.
    await app.until(`!!document.querySelector('.main.akn [data-group="snoozed"]') || !!document.querySelector('.main.akn .nya .fw')`, 10_000);
    await app.run(`(() => { const b = document.querySelector('.main.akn .nya .fw'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); })()`);
    await app.until(`!!${FACE(other)}`, 10_000);
    await app.run(`${FACE(other)}.click()`);
    await app.until(`/^Snoozed until /.test(${label(other)} ?? "")`, 15_000);
    await shot(app, "snooze-until");
    await menu(other, `(i) => i.filter((x) => !/Unsnooze/.test(x.textContent)).at(-1)`);
    await app.run(`new Promise((r) => setTimeout(r, 500))`);
    assert.match(await app.run(label(other)) ?? "", /^Snoozed until /, "given another time, it stays open");
    await menu(other, `(i) => i.find((x) => /Unsnooze/.test(x.textContent))`);
    await app.until(`${label(other)} === 'Snooze'`, 10_000);

    // Opened by its address, beside the list and not from it: snoozed, it stays, as it does answered.
    const last = [ask(made("By address"), "Hang the sign"), ask(made("Behind it"), "Sweep the step")];
    await app.until(`[${last.map(ROW).join(", ")}].every(Boolean)`, 20_000);
    await app.run(`(location.hash = ${J(`#/p/${project}/inbox/${last[1]}`)}, true)`);
    await app.until(`${label(last[1])} === 'Snooze' && !!${VIEW(last[1])}.querySelector('.akv-x')`, 15_000);
    await menu(last[1], preset);
    await app.until(`/^Snoozed until /.test(${label(last[1])} ?? "")`, 10_000);
    await app.run(`new Promise((r) => setTimeout(r, 400))`);
    assert.equal(await app.run(`!!${VIEW(last[1])}`), true, "it stays open");
  } finally {
    await app.close();
  }
});
