// The cross-harness composer against a real hub (NH-4, waves/active #26853 m8): while a turn runs, a queued message
// aimed at another model shows its switch and no Send now (a steer would run it on the turn's own model), a plain one
// keeps Send now; a model picked in the picker is staged, Send becomes Queue, and what is sent is queued stamped with
// the pick (`execution_target`), never steered; and once the turn ends with nothing queued, the thread is handed off to
// the staged pick. Words sent behind a handoff on its way wait for the hub's word on it: cancelled or edited meanwhile,
// given back by a page closed before it came (before the words typed meanwhile, whichever tab they are given back in), and
// a refusal said in its own thread alone. A model picked back before the first pick is answered sends the thread back.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp, evalInSession } from "./browser.mjs";
import { chipOf, closePicker, isOpen, openPicker, pickRow, rowOf } from "./model-picker-ui.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const eventually = async (read, what, ms = 20_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const got = read();
    if (got) return got;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await wait(150);
  }
};
// demo/seed.mjs: a turn of live work held open for 20s.
const LIVE_ASK = "show me live work";

test("a staged pick queues stamped, a row for another model offers no Send now, and the turn's end hands off", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Handoff composer", harness: "claude-code" }).answer`);
    assert.ok(made.ok, J(made));
    const id = made.output.row.id;
    const row = () => rows(app.hub, "thread").find((r) => r.id === id);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: ${J(LIVE_ASK)} }).answer`);
    await app.until(`__pill.the().row('thread', ${J(id)})?.state === 'running'`, 20_000);

    // One plain, one for another model of the same harness.
    for (const a of [{ text: "plain follow-up" }, { text: "for sonnet", execution_target: { harness: "claude-code", model: "Sonnet 5.5" } }]) {
      const sent = await app.run(`__pill.the().send("thread.send", ${J({ thread: id, ...a })}).answer`);
      assert.ok(sent.ok, J(sent));
    }
    await app.until(`!!document.querySelector('.cmp .qs .qh')`, 10_000);
    await app.run(`(document.querySelector('.cmp .qs .qh[aria-expanded=false]')?.click(), true)`);
    const rowOf = (words) => `[...document.querySelectorAll('.cmp .ql > .qr')].find((r) => r.querySelector('.qt')?.textContent.includes(${J(words)}))`;
    await app.until(`!!${rowOf("for sonnet")} && !!${rowOf("plain follow-up")}`, 10_000);
    // Drawn queued for its target from the first frame (the device's own copy carries it, sync/src/predict.ts).
    await app.until(`!!${rowOf("for sonnet")}.querySelector('.qx')`, 5_000);
    const sendNow = (words) => app.run(`[...(${rowOf(words)}?.querySelectorAll('button') ?? [])].some((b) => /Send now/.test(b.textContent))`);
    assert.equal(await sendNow("plain follow-up"), true, "a plain row is sent now into the turn");
    const facts = async () => J(await app.run(`(() => { const r = __pill.the().row('thread', ${J(id)}); return { model: r?.model, harness: r?.harness, effort: r?.effort, role: r?.role, queued: (r?.queued ?? []).map((m) => ({ text: m.text, target: m.execution_target ?? null })) }; })()`));
    assert.equal(await sendNow("for sonnet"), false, `a row for another model waits for its own turn: ${await facts()}`);
    assert.match(await app.run(`${rowOf("for sonnet")}.querySelector('.qx')?.getAttribute('title') ?? ''`), /^Switches to Claude · Sonnet 5\.5$/);
    assert.equal(await app.run(`${rowOf("for sonnet")}.querySelector('.qx .qxl')?.textContent`), "Sonnet 5.5", "the chip says only what changes");
    const starts = await app.run(`[...document.querySelectorAll('.cmp .ql > .qr .qt')].map((t) => t.getBoundingClientRect().left)`);
    assert.equal(new Set(starts).size, 1, `every message starts on one edge, its switch after it: ${J(starts)}`);

    // A model picked while the turn runs is staged: Send becomes Queue, and the words go queued, stamped.
    await openPicker(app, chipOf(".cmp"));
    await pickRow(app, "Haiku 5.5", "Claude");
    await wait(200);
    if (await app.run(isOpen)) await closePicker(app);
    await app.until(`document.querySelector('.cmp .snd-q')?.textContent.trim() === 'Queue'`, 5_000);
    assert.equal(await app.run(`!!document.querySelector('.cmp button.snd')`), false, "no Send that would steer");
    assert.notEqual(row().model, "Haiku 5.5", "nothing handed off under the running turn");
    // A staged switch draws no strip above the composer: a condensed history is said only by the seam in the thread.
    assert.equal(await app.run(`!!document.querySelector('.cmp .hho')`), false, "no hint strip while a switch is staged");
    await app.run(`(() => { const t = document.querySelector('.comp #msg'); t.focus(); t.value = 'staged words'; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.run(`(document.querySelector('.cmp .snd-q').click(), true)`);
    const staged = await eventually(() => (row()?.queued ?? []).find((m) => m.text === "staged words"), "the staged words queued");
    assert.equal(staged.execution_target?.model, "Haiku 5.5", J(staged));
    assert.equal(staged.execution_target?.harness, "claude-code", J(staged));

    // Nothing left queued when the turn ends: the staged pick is the thread's from its next turn.
    for (const m of row().queued ?? []) cmd(app.hub, "thread.queued_cancel", { thread: id, message: m.id });
    await eventually(() => (row()?.queued ?? []).length === 0, "the queue emptied");
    await eventually(() => row()?.state !== "running", "the live turn's end", 40_000);
    await eventually(() => row()?.model === "Haiku 5.5", "the thread handed off to the staged pick", 20_000).catch(async (e) => {
      throw new Error(`${e.message}: ${J({ model: row()?.model, why: await app.run(`document.querySelector('.cmp .cmpw')?.textContent ?? null`) })}`);
    });
    await app.until(`!document.querySelector('.cmp .snd-q')`, 10_000);
  } finally {
    await app.close();
  }
});

// The hub's answer to `thread.handoff` held until the test gives it (`__answer(why)`, none for the hub's own), and every
// command sent, by name.
const HOLD = `(() => {
  const p = __pill.the();
  const real = p.send.bind(p);
  window.__sent = [];
  p.send = (name, args, opts) => {
    window.__sent.push(name);
    if (name !== 'thread.handoff') return real(name, args, opts);
    return { id: 'held', answer: new Promise((done) => { window.__answer = (why) => { window.__answer = null; done(why ? { ok: false, reason: why } : real(name, args, opts).answer); }; }) };
  };
  return true;
})()`;
const held = `!!window.__answer`;
const answer = (app, why) => app.run(`(window.__answer(${J(why ?? null)}), true)`);
const gone = `window.__sent.filter((n) => ['thread.send', 'thread.send_attached', 'thread.steer'].includes(n)).length`;
const type = (words) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(words)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const press = `(document.querySelector('.cmp button.snd').click(), true)`;
const lastUsed = `localStorage.getItem('pill.model.last') ?? ''`;
const isChosen = (model) => `${rowOf(model)}?.querySelector('.u-mp-pick')?.getAttribute('aria-current') === 'true'`;

test("words sent behind a handoff wait for the hub's word: refused, they never go; taken, they follow the thread", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Handoff in flight", harness: "claude-code", model: "Sonnet 5.5" }).answer`);
    assert.ok(made.ok, J(made));
    const id = made.output.row.id;
    const row = () => rows(app.hub, "thread").find((r) => r.id === id);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.until(`!!document.querySelector('#msg') && !!${chipOf(".cmp")}`, 15_000);
    assert.ok(await app.run(HOLD));
    const bubble = `document.querySelector('.me-up')`;

    // Refused with the picker still open: it goes back to what the thread runs on.
    await openPicker(app, chipOf(".cmp"));
    await pickRow(app, "Haiku 5.5");
    await app.until(held, 5_000);
    assert.equal(await app.run(isOpen), true, "Haiku has efforts: the picker stays open on them");
    await app.until(isChosen("Haiku 5.5"), 5_000);
    assert.doesNotMatch(await app.run(lastUsed), /Haiku 5\.5/, "not taken yet: new work does not start on it");
    await answer(app, "Haiku is signed out");
    await app.until(`!(${isChosen("Haiku 5.5")})`, 5_000);
    await app.until(`document.querySelector('.cmp')?.textContent.includes('Haiku is signed out')`, 5_000);
    assert.doesNotMatch(await app.run(lastUsed), /Haiku 5\.5/);
    await closePicker(app);

    // Sent while the next one is on its way: nothing goes, and refused, nothing ever does.
    await openPicker(app, chipOf(".cmp"));
    await pickRow(app, "Haiku 5.5");
    await app.until(held, 5_000);
    await closePicker(app);
    await app.run(type("for haiku alone"));
    await app.run(press);
    await app.until(`!!${bubble}`, 5_000);
    await wait(500);
    assert.equal(await app.run(gone), 0, "it waits for the handoff");
    await answer(app, "Haiku is signed out");
    await app.until(`${bubble}?.dataset.phase === 'error'`, 5_000);
    assert.match(await app.run(`${bubble}.textContent`), /Haiku is signed out/);
    await wait(500);
    assert.equal(await app.run(gone), 0, "never on the model the thread was on");
    assert.equal(row().model, "Sonnet 5.5");
    await app.run(`(${bubble}.querySelector('.me-up-x').click(), true)`);
    await app.until(`!${bubble}`, 5_000);

    // Taken: it goes once the thread moved.
    await openPicker(app, chipOf(".cmp"));
    await pickRow(app, "Haiku 5.5");
    await app.until(held, 5_000);
    await closePicker(app);
    await app.run(type("now for haiku"));
    await app.run(press);
    await app.until(`!!${bubble}`, 5_000);
    assert.equal(await app.run(gone), 0);
    await answer(app);
    await app.until(`${gone} === 1`, 10_000);
    await eventually(() => row()?.model === "Haiku 5.5", "the thread moved");
    await app.until(`/Haiku 5\\.5/.test(${lastUsed})`, 5_000);
  } finally {
    await app.close();
  }
});

test("words waiting on a handoff: Edit and Cancel take them back, a page closed gives them back, and its refusal is said in its own thread alone", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const make = async (title) => {
      const made = await app.run(`__pill.the().send("thread.create", ${J({ project: null, title, harness: "claude-code", model: "Sonnet 5.5" })}).answer`);
      assert.ok(made.ok, J(made));
      return made.output.row.id;
    };
    const [a, b] = [await make("Handoff here"), await make("Another thread")];
    const open = async (id) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
      await app.until(`__pill.route?.()?.screen?.id === ${J(id)} || location.hash.includes(${J(id)}) || location.pathname.includes(${J(id)})`, 5_000);
      await app.until(`!!document.querySelector('#msg') && !!${chipOf(".cmp")}`, 15_000);
    };
    const bubble = `document.querySelector('.me-up')`;
    const words = `document.querySelector('#msg').value`;
    const pickHaiku = async () => {
      await openPicker(app, chipOf(".cmp"));
      await pickRow(app, "Haiku 5.5");
      await app.until(held, 5_000);
      await closePicker(app);
    };
    const sendWords = async (text) => {
      await app.run(type(text));
      await app.run(press);
      await app.until(`!!${bubble}`, 5_000);
    };
    await open(a);
    assert.ok(await app.run(HOLD));

    // Nothing of it is sent yet: both are offered, and work.
    await pickHaiku();
    await sendWords("to edit");
    assert.equal(await app.run(`${bubble}.dataset.phase`), "uploading");
    await app.run(`(${bubble}.querySelector('.me-up-b').click(), true)`);
    await app.until(`!${bubble} && ${words} === 'to edit'`, 5_000);
    await app.run(press);
    await app.until(`!!${bubble}`, 5_000);
    await app.run(`(${bubble}.querySelector('.me-up-x').click(), true)`);
    await app.until(`!${bubble}`, 5_000);

    // Another thread is opened before the answer: the refusal is not said there.
    await open(b);
    await answer(app, "Haiku is signed out");
    await wait(500);
    assert.doesNotMatch(await app.run(`document.querySelector('.cmp').textContent`), /Haiku is signed out/);
    await open(a);
    await wait(300);
    assert.equal(await app.run(gone), 0, "taken back: never sent");

    // The page closed before any answer: the words are the thread's draft again.
    await pickHaiku();
    await sendWords("not lost");
    assert.equal(await app.run(words), "");
    await app.run(`(window.__old = true, setTimeout(() => location.reload(), 0), true)`).catch(() => {});
    await app.until(`!window.__old && typeof __pill !== 'undefined' && !!document.querySelector('#msg')`, 30_000);
    await app.until(`${words} === 'not lost'`, 10_000);
    assert.equal(await app.run(`Object.keys(localStorage).some((k) => k.includes('waiting:'))`), false, "given back once");
    assert.equal(rows(app.hub, "thread").find((r) => r.id === a).model, "Sonnet 5.5");
  } finally {
    await app.close();
  }
});

// As `HOLD`, every handoff held on its own: what each asked, and its answer to give (`__held[i].say(why)`).
const HOLD_EACH = `(() => {
  const p = __pill.the();
  // Held anew, never over the one before: what that lets go would be held a second time.
  const real = (p.__unheld ??= p.send.bind(p));
  window.__sent = [];
  window.__held = [];
  p.send = (name, args, opts) => {
    window.__sent.push(name);
    if (name !== 'thread.handoff') return real(name, args, opts);
    return { id: 'held', answer: new Promise((done) => window.__held.push({ args, say: (why) => done(why ? { ok: false, reason: why } : real(name, args, opts).answer) })) };
  };
  return true;
})()`;
const heldCount = (n) => `window.__held.length === ${n}`;
const say = (app, i, why) => app.run(`(window.__held[${i}].say(${J(why ?? null)}), true)`);

test("picked back before the first pick is answered: the thread is sent back, whichever way the first goes", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Picked back", harness: "claude-code", model: "Sonnet 5.5" }).answer`);
    assert.ok(made.ok, J(made));
    const id = made.output.row.id;
    const row = () => rows(app.hub, "thread").find((r) => r.id === id);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.until(`!!document.querySelector('#msg') && !!${chipOf(".cmp")}`, 15_000);
    const bubble = `document.querySelector('.me-up')`;
    const thereAndBack = async (words) => {
      assert.ok(await app.run(HOLD_EACH));
      await openPicker(app, chipOf(".cmp"));
      await pickRow(app, "Haiku 5.5");
      await app.until(heldCount(1), 5_000);
      // The same one again is no other pick.
      await pickRow(app, "Haiku 5.5");
      await pickRow(app, "Sonnet 5.5");
      await app.until(heldCount(2), 5_000);
      await closePicker(app);
      assert.deepEqual(await app.run(`window.__held.map((h) => h.args.model)`), ["Haiku 5.5", "Sonnet 5.5"]);
      await app.run(type(words));
      await app.run(press);
      await app.until(`!!${bubble}`, 5_000);
    };

    // The first refused: the thread never left, nothing is said of it, and the words go.
    await thereAndBack("never left");
    await say(app, 0, "Haiku is signed out");
    await wait(300);
    assert.equal(await app.run(gone), 0, "the last pick is not answered yet");
    await say(app, 1);
    await app.until(`${gone} === 1 && !${bubble}`, 10_000);
    assert.doesNotMatch(await app.run(`document.querySelector('.cmp').textContent`), /signed out|did not change/);
    assert.equal(row().model, "Sonnet 5.5");
    await eventually(() => !row()?.turn && !(row()?.queued ?? []).length, "its turn's end", 40_000);
    await app.until(`!document.querySelector('.cmp .snd-q')`, 10_000);
    await wait(500);

    // Taken: it went, and came back before the words did.
    await thereAndBack("there and back");
    await say(app, 0);
    await eventually(() => row()?.model === "Haiku 5.5", "the thread moved");
    assert.equal(await app.run(gone), 0);
    await say(app, 1);
    await app.until(`${gone} === 1`, 10_000);
    await eventually(() => row()?.model === "Sonnet 5.5", "the thread came back");
  } finally {
    await app.close();
  }
});

/** Another tab of the same browser, on the thread `id`. */
async function tabOn(app, id) {
  const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params) => app.cdp(method, params, sessionId);
  await send("Page.enable", {});
  await send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" });
  await send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time in the other tab: ${expression}`);
      await wait(50);
    }
  };
  await until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true`, 30_000);
  await run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await until(`!!document.querySelector('#msg') && !!${chipOf(".cmp")}`, 15_000);
  return { run, until, send, close: () => app.cdp("Target.closeTarget", { targetId }) };
}

for (const synced of [true, false])
  test(`words given back while the member types there: neither is lost, nor the field changed under them (drafts ${synced ? "synced" : "this device's alone"})`, { timeout: 240_000 }, async (t) => {
    const had = process.env.PILL_DEMO_HUB_ENV;
    process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: synced ? "synced_drafts" : "-synced_drafts" });
    const app = await openApp({ hover: true, signal: t.signal }).finally(() => {
      if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
      else process.env.PILL_DEMO_HUB_ENV = had;
    });
    try {
      const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Given back", harness: "claude-code", model: "Sonnet 5.5" }).answer`);
      assert.ok(made.ok, J(made));
      const id = made.output.row.id;
      const words = `document.querySelector('#msg').value`;
      const stored = `localStorage.getItem(${J(`pill:draft:${id}`)})`;
      const waiting = `Object.keys(localStorage).some((k) => k.startsWith('pill:draft:waiting:'))`;
      const key = (text) => app.send("Input.insertText", { text });
      /** A tab with `text` waiting there on its handoff, and this one started since: it is given them once that tab goes. */
      const leftWaiting = async (text) => {
        const other = await tabOn(app, id);
        assert.ok(await other.run(HOLD));
        await openPicker(other, chipOf(".cmp"));
        await pickRow(other, "Haiku 5.5");
        await other.until(held, 5_000);
        await closePicker(other);
        await other.run(type(text));
        await other.run(press);
        await other.until(waiting, 5_000);
        await app.send("Page.bringToFront", {});
        await app.run(`(window.__old = true, setTimeout(() => location.reload(), 0), true)`).catch(() => {});
        await app.until(`!window.__old && typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true`, 30_000);
        await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
        await app.until(`!!document.querySelector('#msg') && !!${chipOf(".cmp")}`, 15_000);
        await wait(1_000);
        assert.equal(await app.run(words), "", "that tab will send them");
        await app.run(`(document.querySelector('#msg').focus(), true)`);
        return other;
      };

      const other = await leftWaiting("given back");
      let typed = "";
      const keyed = async (text) => (await key(text), (typed += text));
      await keyed("mine");
      await other.close();
      for (let i = 0; i < 60 && !(await app.run(`(${stored} ?? '').includes('given back')`)); i++) await (keyed("."), wait(150));
      for (const more of [" goes", " on"]) {
        await keyed(more);
        assert.deepEqual(await app.run(`[${words}, ${stored}]`), [typed, `given back\n\n${typed}`], "kept before what is typed, and not drawn under it");
        await wait(100);
      }
      await app.until(`${words} === ${J(`given back\n\n${typed}`)}`, 6_000);
      assert.equal(await app.run(waiting), false, "given back once");
      await keyed("!");
      assert.deepEqual(await app.run(`[${words}, ${stored}]`), [`given back\n\n${typed}`, `given back\n\n${typed}`], "typed on where the caret was");

      // Sent before they are drawn: what the member saw goes, alone, and the rest is there after.
      await app.run(type(""));
      await wait(2_000);
      const again = await leftWaiting("still here");
      await key("only this");
      await again.close();
      for (let i = 0; i < 60 && !(await app.run(`(${stored} ?? '').includes('still here')`)); i++) await (key("."), wait(150));
      await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); window.__texts = []; p.send = (n, a, x) => { if (/^thread\\.(send|steer|send_attached)$/.test(n)) window.__texts.push(a.text); return o(n, a, x); }; return true; })()`);
      await app.run(press);
      await app.until(`window.__texts.length === 1`, 5_000);
      assert.match((await app.run(`window.__texts`))[0], /^only this\.*$/);
      await app.until(`${words} === 'still here'`, 6_000);
      assert.equal(await app.run(stored), "still here");

      // All of theirs selected as they are drawn, and what came back spoken: nothing selected goes, nor is that a change
      // of theirs, and the message is still marked as spoken.
      await app.run(type(""));
      await wait(2_000);
      const aloud = await leftWaiting("said aloud");
      await aloud.run(`(() => { const k = Object.keys(localStorage).find((k) => k.startsWith('pill:draft:waiting:')); localStorage.setItem(k.replace('pill:draft:', 'pill:dictated:'), '1'); return true; })()`);
      await key("keep all of this");
      await aloud.close();
      for (let i = 0; i < 60 && !(await app.run(`(${stored} ?? '').includes('said aloud')`)); i++) await (key("."), wait(150));
      const theirs = await app.run(words);
      assert.match(theirs, /^keep all of this\.*$/, "not drawn yet");
      const mark = `!!document.querySelector('.cmp .comp-r.has-vcd')`;
      assert.equal(await app.run(mark), false);
      await app.run(`(document.getSelection().selectAllChildren(document.querySelector('#msg')), true)`);
      await wait(100);
      assert.equal(await app.run(`document.getSelection().toString().replace(/\\u200b/g, '')`), theirs, "selected");
      const both = `said aloud\n\n${theirs}`;
      await app.until(`${words} === ${J(both)}`, 6_000);
      await wait(300);
      assert.deepEqual(await app.run(`[${words}, ${stored}]`), [both, both], "nothing selected is lost");
      assert.equal(await app.run(mark), true, "spoken");
      assert.equal(await app.run(`localStorage.getItem(${J(`pill:dictated:${id}`)})`), "1");
      await key("!");
      assert.equal(await app.run(words), `${both}!`, "the caret where what was selected ended");
    } finally {
      await app.close();
    }
  });
