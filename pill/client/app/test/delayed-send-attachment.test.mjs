// #24966: on a phone (390x844, a finger), a PNG placed among formatted words and sent over a slow line: the composer
// clears at Send and the message is drawn as sent from that very moment, once, its words as written and the picture a
// chip in place, through the wait for the hub (its answer and its rows held back until the test has looked), the
// hop to the hub's queue in the hub's own words, the turn that takes it, and its copy: never nothing in the thread with
// the draft gone, never listed as queued, never two. Refused after the wait, the bubble goes and the words, the
// formatting and the chip come back to the composer. A new thread's first message refused while a follow-up keeps the
// thread leaves no ghost of it there, and one sent with a comment and a reference listed is as tall while it is drawn as
// sent as its copy is. A real hub and the stand-in node, the page's feed through a proxy
// of the test's own (latency-proxy.mjs).

import { after, afterEach, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { createLatencyProxy } from "./latency-proxy.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const FIELD = `document.querySelector('.th #msg')`;
const msg = `${FIELD}.value`;
const setMsg = (v) => `(() => { const t = ${FIELD}; t.value = ${J(v)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const caretEnd = `(() => { const t = ${FIELD}; t.focus(); const r = document.createRange(); r.selectNodeContents(t); r.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return true; })()`;
const PNG = `(() => { const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0)); const t = ${FIELD}; t.focus(); const d = new DataTransfer(); d.items.add(new File([png], 'shot.png', { type: 'image/png' })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;

/** The longest from Send to the composer seen clear: loose, for a page kept busy, yet far less than a wait for the hub. */
const CLEARS_MS = 2_000;

/** A tap with a finger at the middle of `sel`, as a phone's. */
async function tap(app, sel) {
  const at = await app.until(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; const r = e.getBoundingClientRect(); return r.width ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : false; })()`);
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y, id: 1 }] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}

/**
 * Watches the thread for `marker`, every frame and on every change, from before Send: how many of its sent messages
 * hold it (drawn as sent or the transcript's), whether the Queued strip lists it, whether the composer is empty, and
 * whether any bubble shows what the agent alone is told. `samples` are eight, 150 ms apart, from the composer clearing
 * at Send; `sampled` waits for the last. `clearedMs` is how long after Send (the form's submit) the composer was seen
 * clear, by the page's own clock.
 */
async function watch(app, marker) {
  await app.run(`(() => {
    const marker = ${J(marker)};
    const w = { frames: 0, zeroAfterClear: 0, most: 0, queued: 0, leak: 0, samples: [], stop: false, cleared: false, clearedMs: null };
    window.__w = w;
    const look = () => {
      const mes = [...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes(marker));
      const q = [...document.querySelectorAll('.qs .qt')].some((e) => e.textContent.includes(marker));
      const f = document.querySelector('.th #msg');
      const empty = !!f && !(f.value ?? '').trim();
      if (empty && w.armed && !w.cleared) { w.cleared = true; w.clearedMs = w.sentAt === undefined ? null : Math.round(performance.now() - w.sentAt); }
      if (w.cleared && mes.length + (q ? 1 : 0) === 0) w.zeroAfterClear++;
      w.most = Math.max(w.most, mes.length + (q ? 1 : 0));
      if (q) w.queued++;
      if (mes.some((e) => /Attached:|pill-attached|pill-att:\\/\\/|\\[\\[pill:/.test(e.textContent))) w.leak++;
      return { n: mes.length, pending: mes.filter((e) => e.hasAttribute('data-pending')).length, chip: mes[0]?.querySelector('button.ech.file')?.dataset.file ?? null, bullets: mes[0] ? [...mes[0].querySelectorAll('.utx')].map((p) => p.textContent).join('\\n') : '', q, empty };
    };
    w.look = look;
    w.observer = new MutationObserver(() => { w.frames++; look(); });
    w.observer.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
    const frame = () => { if (w.stop) return; w.frames++; look(); requestAnimationFrame(frame); };
    requestAnimationFrame(frame);
    w.arm = () => {
      w.armed = true;
      document.addEventListener('submit', () => { w.sentAt ??= performance.now(); }, { capture: true, once: true });
      w.sampler = setInterval(() => { const s = look(); if (w.cleared && w.samples.push(s) === 8) clearInterval(w.sampler); }, 150);
    };
    return true;
  })()`);
  const seen = () => app.run(`(() => { const w = window.__w; return { frames: w.frames, zeroAfterClear: w.zeroAfterClear, most: w.most, queued: w.queued, leak: w.leak, samples: w.samples, cleared: w.cleared, clearedMs: w.clearedMs, now: w.look() }; })()`);
  return {
    arm: () => app.run(`(window.__w.arm(), true)`),
    sampled: () =>
      app.until(`window.__w.samples.length === 8`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}: the composer never cleared at Send, or was not sampled: ${J(await seen())}`);
      }),
    seen,
    stop: () => app.run(`(() => { const w = window.__w; w.stop = true; clearInterval(w.sampler); w.observer.disconnect(); return true; })()`),
  };
}

let app;
let proxy;

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 390, height: 844, signal: stop.signal });
  // A model a new Home thread runs on at once, as the stand-in node runs it.
  const set = await app.run(`__pill.the().send("workspace.set_default_model", { model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" }).answer`);
  assert.equal(set.ok, true, J(set));
  proxy = await createLatencyProxy(app.port);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${proxy.port}/` });
  await app.until(`location.port === ${J(String(proxy.port))} && typeof __pill !== 'undefined' && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 60_000);
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
});

after(async () => {
  await proxy?.close().catch(() => {});
  await app?.close();
  stop.abort();
});

// Whatever a failed test left held goes on, so the next one's rows still reach the page.
afterEach(() => {
  proxy?.release("thread.send_attached");
  proxy?.releaseRows();
});

/** What the page and the hub hold of the thread's last messages, for a failure's message. */
const diagnose = (thread) =>
  app.run(`(async () => {
    const r = __pill.the().row('thread', ${J(thread)});
    const pending = [...document.querySelectorAll('.th article.me-snt')].map((e) => ({ id: e.dataset.pending, text: e.textContent.slice(0, 200) }));
    const copies = [...document.querySelectorAll('.th article.me[data-k]')].slice(-3).map((e) => ({ k: e.dataset.k, text: e.textContent.slice(0, 200) }));
    const hub = await __pill.the().read('thread.member_messages', { thread: ${J(thread)}, limit: 3 }).then((x) => (x.messages ?? []).map((m) => ({ seq: m.seq, text: String(m.text ?? '') })), (e) => String(e?.message ?? e));
    return JSON.stringify({ state: r?.state, queued: (r?.queued ?? []).map((q) => ({ id: q.id, local: !!q.local, cmd: q.cmd ?? null, text: String(q.text).slice(0, 300) })), pending, copies, hub });
  })()`);

/** A new Home thread no turn runs in, opened: the model it runs on is the stand-in node's. */
async function freshThread(title) {
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)} }).answer`);
  assert.equal(made.ok, true, J(made));
  let thread;
  for (let n = 0; n < 100 && !thread; n++) (thread = rows(app.hub, "thread").find((t) => t.title === title)?.id), thread || (await sleep(150));
  if (thread) await app.until(`!!__pill.the().row('thread', ${J(thread)})`, 15_000);
  assert.ok(thread, "the new thread");
  return thread;
}

/** A thread no turn runs in, opened, an uploaded PNG kept in its composer among formatted words; the words returned. */
async function draftWithPicture(marker, alone = false) {
  const home = { id: await freshThread(`Delayed send ${marker}`), project: null };
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(home.id)} } })`);
  await app.until(`!!${FIELD} && !!document.querySelector('.th .comp .snd')`, 15_000);
  await app.run(setMsg(""));
  await app.run(caretEnd);
  await app.run(PNG);
  const token = await app.until(`!document.querySelector('#msg .ich[data-pending]') && (/\\[\\[pill:att:att_[0-9A-Z]{26}:shot\\.png\\]\\]/.exec(${msg}) ?? [false])[0]`, 20_000);
  const words = alone ? token : `${marker} — reply OK and take no action.\n\n- first bullet\n- second bullet\n\n${token}`;
  await app.run(setMsg(words));
  await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 1`);
  await app.run(caretEnd);
  return { thread: home.id, words };
}

test("a delayed send of a PNG among formatted words on a phone: one pending bubble at once, then its copy (#24966)", async () => {
  const marker = "QA pending transition";
  const { thread, words } = await draftWithPicture(marker);
  const w = await watch(app, marker);

  // Held until the samples are taken, not for a time: a turn's copy comes in the hub's `pieces`, which `holdRows` lets
  // by, so it may rightly take the bubble's place as soon as the hub has the message.
  step("Send, held on its way to the hub, and the hub's rows held back");
  proxy.hold("thread.send_attached", {});
  proxy.holdRows();
  await w.arm();
  await tap(app, ".th .comp .snd");
  const cmd = await proxy.seen("thread.send_attached");
  assert.equal(cmd.args?.text ?? words, words, "sent as written");
  await w.sampled();
  assert.equal(cmd.forwardedAt, undefined, "still held once sampled");
  let seen = await w.seen();
  assert.ok(seen.clearedMs !== null && seen.clearedMs < CLEARS_MS, `the composer cleared at Send: ${J(seen)}`);
  for (const [i, s] of seen.samples.entries()) {
    assert.equal(s.n, 1, `sample ${i}: one bubble while the hub's answer is on its way: ${J(seen)}`);
    assert.equal(s.pending, 1, `sample ${i}: drawn as sent: ${J(seen)}`);
    assert.equal(s.q, false, `sample ${i}: never listed as queued: ${J(seen)}`);
    assert.equal(s.chip, "picture", `sample ${i}: the picture a chip in place: ${J(seen)}`);
  }
  assert.ok(seen.samples[0].bullets.includes("- first bullet\n- second bullet"), `the formatting as written: ${J(seen.samples[0])}`);

  step("the hub has it, its rows still held back");
  proxy.release("thread.send_attached");
  await sleep(300);

  step("the line catches up: the hub's queue, the turn, its copy");
  proxy.releaseRows();
  await app.until(`(() => { const m = [...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes(${J(marker)})); return m.length === 1 && m[0].hasAttribute('data-k'); })()`, 60_000).catch(async (e) => {
    const r = rows(app.hub, "thread").find((x) => x.id === thread);
    throw new Error(`${e.message}: never its copy: ${J({ state: r?.state, queued: r?.queued })} ${J(await w.seen())} ${await diagnose(thread)}`);
  });
  await sleep(2_000);
  seen = await w.seen();
  await w.stop();
  console.log(`delayed send: ${J({ clearedMs: seen.clearedMs, frames: seen.frames, most: seen.most, zeroAfterClear: seen.zeroAfterClear, queued: seen.queued, leak: seen.leak })}`);
  const why = await diagnose(thread);
  assert.equal(seen.zeroAfterClear, 0, `never the draft gone with nothing in the thread: ${J(seen)}`);
  assert.equal(seen.most, 1, `in one place at a time, never split or doubled: ${J(seen)} ${why}`);
  assert.equal(seen.queued, 0, `never listed as queued: ${J(seen)}`);
  assert.equal(seen.leak, 0, `nothing the agent alone is told: ${J(seen)}`);
  assert.deepEqual([seen.now.n, seen.now.pending, seen.now.chip], [1, 0, "picture"], `its copy, once, the chip in place: ${J(seen.now)} ${why}`);
  const delivered = rows(app.hub, "thread").find((x) => x.id === thread);
  assert.equal((delivered?.queued ?? []).length, 0, "delivered: nothing left waiting");
});

test("a delayed send of a PNG refused after the wait: the bubble goes, the words and the chip come back", async () => {
  const marker = "QA refused transition";
  const { words } = await draftWithPicture(marker);
  const w = await watch(app, marker);
  proxy.hold("thread.send_attached", { refuse: { reason: "Held by the test" } });
  await w.arm();
  await tap(app, ".th .comp .snd");
  await proxy.seen("thread.send_attached");
  await sleep(600);
  let seen = await w.seen();
  assert.equal(seen.now.n, 1, `drawn as sent while the answer is on its way: ${J(seen)}`);
  proxy.release("thread.send_attached");
  await app.until(`(${msg}) === ${J(words)}`, 10_000).catch(async (e) => {
    throw new Error(`${e.message}: the draft, not back: ${J(await app.run(msg))}`);
  });
  await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 1`, 5_000);
  await app.until(`![...document.querySelectorAll('.th article.me')].some((e) => e.textContent.includes(${J(marker)}))`, 5_000);
  seen = await w.seen();
  await w.stop();
  assert.equal(seen.most, 1, `never two: ${J(seen)}`);
  assert.equal(seen.queued, 0, `never left listed as queued: ${J(seen)}`);
  await app.run(setMsg(""));
});

test("a PNG sent alone, its chip the only words: one pending bubble, then its copy in its place, none left behind", async () => {
  const { thread } = await draftWithPicture("alone", true);
  await app.run(`window.__alone = { most: 0, stop: false }; (() => { const w = window.__alone; const look = () => { const n = document.querySelectorAll('.th article.me-snt').length + document.querySelectorAll('.th article.me[data-k] button.ech.file[data-file=picture]').length; w.most = Math.max(w.most, n); }; const f = () => { if (w.stop) return; look(); requestAnimationFrame(f); }; requestAnimationFrame(f); })(); true`);
  proxy.hold("thread.send_attached", {});
  await tap(app, ".th .comp .snd");
  await proxy.seen("thread.send_attached");
  await sleep(300);
  assert.equal(await app.run(`document.querySelectorAll('.th article.me-snt').length`), 1, `drawn as sent at once: ${await diagnose(thread)}`);
  proxy.release("thread.send_attached");
  await app.until(`document.querySelectorAll('.th article.me[data-k] button.ech.file[data-file=picture]').length === 1`, 60_000).catch(async (e) => {
    throw new Error(`${e.message}: never its copy: ${await diagnose(thread)}`);
  });
  await app.until(`(() => { const r = __pill.the().row('thread', ${J(thread)}); return !!r && r.state !== 'running' && !(r.queued ?? []).length; })()`, 60_000).catch(() => null);
  await sleep(1_500);
  const left = await app.run(`document.querySelectorAll('.th article.me-snt').length`);
  const most = await app.run(`(window.__alone.stop = true, window.__alone.most)`);
  assert.equal(left, 0, `no bubble left drawn as sent once its copy came: ${await diagnose(thread)}`);
  assert.equal(most, 1, `never two: ${await diagnose(thread)}`);
});

test("a new thread's first message carrying a PNG, refused after a follow-up was sent there: the thread stays, with no ghost of it (#24966 P2-A)", async () => {
  const marker = "QA refused first";
  const next = "And one more thing";
  await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
  await app.until(`!location.hash.includes('/t/') && !!document.querySelector('#msg')`, 15_000);
  const NEW = `document.querySelector('#msg')`;
  const onNew = (js) => js.replaceAll(FIELD, NEW);
  await app.run(onNew(setMsg("")));
  await app.run(onNew(caretEnd));
  await app.run(onNew(PNG));
  const token = await app.until(`!document.querySelector('#msg .ich[data-pending]') && (/\\[\\[pill:att:att_[0-9A-Z]{26}:shot\\.png\\]\\]/.exec(${NEW}.value) ?? [false])[0]`, 20_000);
  await app.run(onNew(setMsg(`${marker}\n\n${token}`)));
  await app.until(`document.querySelectorAll('#msg .ich[data-token-type=att]').length === 1`);

  step("Send: the thread opens at once, the message drawn as sent, its answer held");
  proxy.hold("thread.send_attached", { refuse: { reason: "Held by the test" } });
  await app.run(`(document.querySelector('.comp').requestSubmit(), true)`);
  const PENDING = `[...document.querySelectorAll('.th article.me-snt')].filter((e) => e.textContent.includes(${J(marker)}))`;
  await app.until(`location.hash.includes('/t/') && ${PENDING}.length === 1`, 3_000);
  const refused = await proxy.seen("thread.send_attached");
  const thread = await app.run(`location.hash.split('/t/')[1].split(/[/?]/)[0]`);

  step("a follow-up in the thread keeps it");
  await app.until(`!!${FIELD}`, 5_000);
  await app.run(setMsg(next));
  await app.run(`(document.querySelector('.th .comp').requestSubmit(), true)`);
  // The hub's own row or copy of it, not the page's: the refusal finds it there every time.
  await app.until(`(__pill.the().row('thread', ${J(thread)})?.queued ?? []).some((q) => q.text === ${J(next)} && !q.local) || [...document.querySelectorAll('.th article.me[data-k]')].some((e) => e.textContent.includes(${J(next)}))`, 15_000);

  step("refused: its words back in the thread's own composer, and never again a bubble or a queued row of it");
  assert.equal(proxy.release("thread.send_attached"), 1, "still held until the hub has the follow-up");
  await app.until(`${FIELD}?.value.includes(${J(marker)})`, 15_000).catch(async (e) => {
    throw new Error(`${e.message}: refused at ${refused.refusedAt}: ${J(await app.run(`({ hash: location.hash, msg: ${FIELD}?.value })`))} ${await diagnose(thread)}`);
  });
  const ghosts = `(() => ([...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes(${J(marker)})).length + [...document.querySelectorAll('.qs .qt')].filter((e) => e.textContent.includes(${J(marker)})).length))()`;
  await app.until(`${ghosts} === 0`, 3_000);
  await app.run(`(() => { const g = (window.__g = { looks: 0, most: 0, stop: false }); const f = () => { if (g.stop) return; g.looks++; g.most = Math.max(g.most, ${ghosts}); requestAnimationFrame(f); }; requestAnimationFrame(f); return true; })()`);
  // Through the follow-up's turn, start to end: the moment a message gone from the queue is taken for one handed over.
  await app.until(`[...document.querySelectorAll('.th article.me[data-k]')].some((e) => e.textContent.includes(${J(next)}))`, 60_000).catch(async (e) => {
    throw new Error(`${e.message}: the follow-up never landed: ${await diagnose(thread)}`);
  });
  await sleep(3_000);
  const g = await app.run(`(window.__g.stop = true, window.__g)`);
  console.log(`refused first send: ${J(g)}`);
  assert.ok(g.looks > 10, J(g));
  assert.equal(g.most, 0, `a ghost of the refused message: ${J(g)} ${await diagnose(thread)}`);
  assert.ok(await app.run(`location.hash.includes(${J(thread)})`), "still in the thread the follow-up kept");
  assert.ok(rows(app.hub, "thread").some((t) => t.id === thread), "which the hub still has");
  await app.run(setMsg(""));
});

test("sent into a thread with a comment and a reference listed: drawn with both from the start, as tall as its copy", async () => {
  const marker = "QA listed preview";
  const thread = await freshThread("Listed preview");
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await app.until(`!!${FIELD} && location.hash.includes(${J(thread)})`, 15_000);
  const other = rows(app.hub, "thread").find((t) => t.id !== thread && !t.project && t.state !== "archived" && !t.origin?.hidden && !t.assistant);
  assert.ok(other, "a Home thread to refer to");
  await app.run(`__pill.drafts.ref(${J(thread)}, { kind: 'thread', id: ${J(other.id)}, title: ${J(other.title || "Referred")} })`);
  await app.run(`__pill.drafts.note(${J(thread)}, 'Keep the retry window under a minute', { path: 'src/billing/retry.ts', line: 42 })`);
  await app.run(setMsg(marker));
  proxy.hold("thread.send_attached", {});
  await tap(app, ".th .comp .snd");
  await proxy.seen("thread.send_attached");
  const LOOK = `(() => {
    const mes = [...document.querySelectorAll('.th article.me')].filter((e) => e.textContent.includes(${J(marker)}));
    const m = mes[0];
    return m && { n: mes.length, pending: m.hasAttribute('data-pending'), refs: m.querySelectorAll('.acs.sent[aria-label=References] li').length, notes: m.querySelectorAll('.anl[aria-label=Comments] li').length, h: Math.round(m.querySelector('.me-b').getBoundingClientRect().height), raw: /Attached:|pill-attached/.test(m.textContent) };
  })()`;
  await sleep(600);
  const drawn = await app.run(LOOK);
  assert.deepEqual({ ...drawn, h: 0 }, { n: 1, pending: true, refs: 1, notes: 1, h: 0, raw: false }, J(drawn));
  proxy.release("thread.send_attached");
  await app.until(`${LOOK}?.pending === false`, 60_000).catch(async (e) => {
    throw new Error(`${e.message}: never its copy: ${await diagnose(thread)}`);
  });
  await sleep(600);
  const copy = await app.run(LOOK);
  console.log(`listed preview: ${J({ drawn, copy })}`);
  assert.deepEqual({ ...copy, h: 0 }, { n: 1, pending: false, refs: 1, notes: 1, h: 0, raw: false }, J(copy));
  assert.ok(Math.abs(copy.h - drawn.h) <= 1, `no jump as its copy lands: ${J({ drawn, copy })}`);
});
