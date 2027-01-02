// A new Home thread whose first message the hub refuses, in the app against a real hub: one carrying a reference the
// thread may not read (a sealed project's thread) leaves the draft whole where it was written, its chip in place, says
// why in plain words (never an id), and leaves no empty "New thread" behind.
//
// Then the refusal that comes while the composer it was written in is still drawn (App.tsx `useShown` holds the screen
// for up to 150 ms), the hub's answers stood in for so that it always does: what was typed, pasted, quoted or put in to
// upload meanwhile, and what an undo gives back after.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, ownThread } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;
const RAW_ID = /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\b/;

const type = (text) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const why = `(document.querySelector('.cmp .cmpw[data-refused]')?.textContent.trim() ?? '')`;
const onNew = `document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('#msg')`;

test("a new thread's refused first message leaves its draft whole, says why, and no empty thread", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    assert.equal(cmd(app.hub, "compartment.create", { name: "Vault", sealed: true }).ok, true);
    const compartment = rows(app.hub, "compartment").find((c) => c.name === "Vault").id;
    const project = madeId(cmd(app.hub, "project.create", { name: "Vault work" }));
    assert.equal(cmd(app.hub, "project.set_compartment", { project, compartment }).ok, true);
    const sealed = madeId(cmd(app.hub, "thread.create", { title: "Audit", project }));
    assert.ok(sealed, "a sealed project's thread");
    const homeThreads = () => rows(app.hub, "thread").filter((t) => !t.project).map((t) => t.id);
    const before = new Set(homeThreads());

    step("a reference the new Home thread may not read: refused, the draft stays with its chip, why in plain words");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(onNew, 20_000);
    const words = `Look at [[pill:ref:thread:${sealed}]] please`;
    await app.run(type(words));
    await app.until(`document.querySelectorAll('#msg .ich').length === 1`);
    await app.run(`document.querySelector('.comp').requestSubmit(); true`);
    const said = await app.until(`(() => { const w = ${why}; return w || false; })()`, 20_000);
    assert.equal(said, "This thread can’t access that conversation");
    assert.ok(!RAW_ID.test(said), said);
    assert.equal(await app.run(onNew), true, "still on the new thread's composer");
    assert.equal(await app.run(`document.querySelectorAll('#msg .ich').length`), 1, "the chip stays");
    assert.equal(await app.run(`document.querySelector('#msg').value`), words, "the words stay in the box");
    assert.equal(await app.run(`localStorage.getItem('pill:draft:new:home')`), words, "the draft stays whole");
    // The thread made for it goes: nothing new is left in Home.
    let left = [];
    for (let i = 0; i < 50; i++) {
      left = homeThreads().filter((id) => !before.has(id));
      if (!left.length) break;
      await new Promise((r) => setTimeout(r, 200));
    }
    assert.deepEqual(left, [], "an empty thread was left behind");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------- refused while its composer is still drawn

/**
 * The hub stood in for, for what a send asks of it: each message's answer waits for `__sends[i].no()` (refused) or
 * `.yes()`, and each upload's for `__ups[i].go()` (then the hub's own). `made`: the thread's own making is the hub's;
 * else it is said made at once, with no row of it, so the screen it opens is still waited for.
 */
const standIn = (made) => `(() => {
  const p = __pill.the();
  p.__real ??= p.send;
  const real = p.__real.bind(p);
  window.__sends = [];
  window.__ups = [];
  p.send = (n, a, x) => {
    if (n === 'thread.create' && !${made}) return { id: 'cmd_made', answer: Promise.resolve({ ok: true, output: { kind: 'done' } }) };
    if (n === 'thread.remove' && !${made}) return { id: 'cmd_gone', answer: Promise.resolve({ ok: true, output: { kind: 'done' } }) };
    if (n === 'attachment.upload') {
      let res;
      const answer = new Promise((r) => (res = r));
      window.__ups.push({ name: a.name, go: () => real(n, a, x).answer.then(res) });
      return { id: 'cmd_up', answer };
    }
    if (!['thread.send', 'thread.steer', 'thread.send_attached'].includes(n)) return real(n, a, x);
    let res;
    const answer = new Promise((r) => (res = r));
    window.__sends.push({ n, text: a.text, no: () => res({ ok: false, reason: 'The hub said no' }), yes: () => res({ ok: true, output: { kind: 'done' } }) });
    return { id: 'cmd_held_' + window.__sends.length, answer };
  };
  return true;
})()`;
const asItWas = `(() => { const p = __pill.the(); if (p.__real) p.send = p.__real; return true; })()`;
const MSG = `document.querySelector('form.comp:not([data-parked] *) #msg')`;
const SEND = `document.querySelector('form.comp:not([data-parked] *)').requestSubmit()`;
const value = `${MSG}.value`;
const pendingChips = `${MSG}.querySelectorAll('.ich[data-pending]').length`;
/** Edit on a message waiting on its files, drawn in the thread or over its composer. */
const EDIT_WAITING = `document.querySelector('.th .me-up .me-up-b, .cmp-up-i .me-up-b')`;
const putFile = (name) => `(() => { const t = ${MSG}; t.focus(); const d = new DataTransfer(); d.items.add(new File([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13])], ${J(name)}, { type: 'image/png' })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
const putWords = (text) => `(() => { const t = ${MSG}; t.focus(); const d = new DataTransfer(); d.setData('text/plain', ${J(text)}); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
const LOG = Array.from({ length: 60 }, (_, i) => `2026-12-21T10:00:${String(i).padStart(2, "0")}Z INFO hub: sync tick ${i}`).join("\n");

/**
 * Sent, `meanwhile` done in the emptied field, then refused, all in microtasks of one task: the 150 ms the screen is
 * held for is a timer, so none of it can run out in between, however slow the machine. `held`: what stood there as the
 * refusal came. `before`: run in the same task, ahead of the send.
 */
const refusedWhileDrawn = (meanwhile = "", before = "") => `(async () => {
  const beat = async () => { for (let i = 0; i < 300; i++) await null; };
  const box = ${MSG};
  const n = window.__sends.length;
  ${before};
  ${SEND};
  await beat();
  const held = { sent: window.__sends.length - n, moved: __pillRoute.place().screen.kind, drawn: ${MSG} === box && box.isConnected, value: box.value };
  ${meanwhile};
  await beat();
  window.__sends[n].no();
  await beat();
  return { held, drawn: ${MSG} === box && box.isConnected, back: __pillRoute.place().screen.kind, value: box.value, pending: ${pendingChips}, why: ${why} };
})()`;
const HELD = { sent: 1, moved: "thread", drawn: true, value: "" };

const undo = async (app) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90, nativeVirtualKeyCode: 90 });
  await new Promise((r) => setTimeout(r, 100));
};
const CODES = { Escape: 27, ArrowUp: 38, ArrowDown: 40, Backspace: 8 };
const press = async (app, key) => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code: key, windowsVirtualKeyCode: CODES[key], nativeVirtualKeyCode: CODES[key] });
  // The editor reads its caret a task later.
  await new Promise((r) => setTimeout(r, 120));
};
/** All of the field selected and deleted, by its keys. */
const wipe = async (app) => {
  await app.run(`(${MSG}.__api.focus(), getSelection().selectAllChildren(${MSG}), true)`);
  // The editor takes the selection on its own event.
  await new Promise((r) => setTimeout(r, 50));
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Delete", code: "Delete", windowsVirtualKeyCode: 46, nativeVirtualKeyCode: 46 });
  await app.until(`${value} === '' && ${MSG}.querySelectorAll('.ich').length === 0`, 5_000);
};
/** Typed after the words given back, as keys type it. */
const typeOn = async (app, text, want) => {
  await app.run(`(${MSG}.__api.focus(), true)`);
  await app.send("Input.insertText", { text });
  await app.until(`${value} === ${J(want)}`, 5_000);
};

test("refused while its composer is still drawn: the words back whole, over nothing put in since, and the member's to undo", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.until("__pill.the().status.caughtUp === true && Array.isArray(__pill.the().status.features)", 30_000);
    const project = app.world.projects[0];
    const draft = `localStorage.getItem(${J(`pill:draft:new:${project}`)})`;
    // A New composer of its own for each, so none has another's undo history.
    const fresh = async (words) => {
      await app.run(asItWas);
      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      await app.until(`!${MSG}`, 20_000);
      await app.run(`(localStorage.removeItem(${J(`pill:draft:new:${project}`)}), __pill.go({ project: ${J(project)}, screen: { kind: "new" } }), true)`);
      await app.until(`!!document.querySelector('#nt-t') && !!${MSG}`, 20_000);
      await app.run(type(""));
      if (words) await app.run(type(words));
      await app.run(standIn(false));
    };

    step("words alone: back in the same field, with why, and kept");
    await fresh("Look at the relay");
    const plain = await app.run(refusedWhileDrawn());
    assert.deepEqual(plain.held, HELD, "sent, the screen still New's");
    assert.ok(plain.why, "why is said");
    assert.deepEqual({ ...plain, held: 0, why: 0 }, { held: 0, drawn: true, back: "new", value: "Look at the relay", pending: 0, why: 0 });
    assert.equal(await app.run(draft), "Look at the relay");

    step("the first edit after it undoes, back to those words; then the emptied field, and no further");
    await typeOn(app, " again", "Look at the relay again");
    await undo(app);
    assert.equal(await app.run(value), "Look at the relay", "the edit undone, the words given back kept");
    for (const what of ["the field the send emptied", "never past the send", "nor on another press"]) {
      await undo(app);
      assert.equal(await app.run(value), "", what);
    }

    step("all of it deleted after it came back: an undo gives it back; then the emptied field, and no further");
    await fresh("Look at the relay");
    assert.deepEqual((await app.run(refusedWhileDrawn())).held, HELD);
    await wipe(app);
    await app.until(`!${draft}`, 5_000);
    await undo(app);
    assert.equal(await app.run(value), "Look at the relay", "the words never delivered come back");
    await app.until(`${draft} === "Look at the relay"`, 5_000);
    for (let i = 0; i < 3; i++) {
      await undo(app);
      assert.equal(await app.run(value), "", "never past the send");
    }

    step("typed meanwhile: what was typed stays, and why is said");
    await fresh("The first words");
    const typed = await app.run(refusedWhileDrawn(type("Something else")));
    assert.deepEqual(typed.held, HELD);
    assert.ok(typed.why);
    assert.equal(typed.value, "Something else");

    step("a file put in meanwhile, still uploading: it goes on, the words before it");
    await fresh("With a picture");
    const up = await app.run(refusedWhileDrawn(putFile("late.png")));
    assert.deepEqual(up.held, HELD);
    assert.equal(up.pending, 1, "its chip still there, still uploading");
    assert.equal(up.value.trim(), "With a picture");
    await app.until(`window.__ups.length === 1`, 10_000);
    await app.run(`(window.__ups[0].go(), true)`);
    await app.until(`${pendingChips} === 0 && /^With a picture\\s+\\[\\[pill:att:att_[0-9A-Z]{26}:late\\.png\\]\\]\\s*$/.test(${value})`, 15_000);
    await app.until(`(${draft} ?? '').includes(':late.png]]')`, 10_000);

    step("a long paste among them: its chip back, drawn as it was, and its words kept");
    await fresh("Read this ");
    await app.run(`(${MSG}.__api.focus(), true)`);
    await app.run(putWords(LOG));
    const label = `(${MSG}.querySelector('.ich[data-type="paste"] .icht')?.textContent ?? '')`;
    await app.until(`!!${label} && ${value}.includes('[[pill:paste:')`, 10_000);
    const [was, drawnAs] = [(await app.run(value)).trim(), await app.run(label)];
    const pasted = await app.run(refusedWhileDrawn());
    assert.deepEqual(pasted.held, HELD);
    assert.equal(pasted.value, was);
    await app.until(`${label} === ${J(drawnAs)}`, 5_000);
    assert.ok((await app.run(`localStorage.getItem(${J(`pill:pastes:new:${project}`)})`))?.includes("sync tick 59"), "its words are kept with the draft");

    step("a citation not in the words yet as they went: back with them, neither over the other");
    await fresh("What about this?");
    // The field takes none until it is sent, so the citation goes as one that still waits.
    await app.run(`(async () => { const api = ${MSG}.__api; window.__quote = api.insertQuote; api.insertQuote = () => false; await __pill.drafts.cite(${J(`new:${project}`)}, 'the cited passage', 'my comment'); return true; })()`);
    const cited = await app.run(refusedWhileDrawn(`${MSG}.__api.insertQuote = window.__quote`));
    assert.deepEqual(cited.held, HELD);
    await app.until(`${value}.includes('What about this?') && ${value}.includes('the cited passage') && ${value}.includes('my comment')`, 5_000);
    assert.deepEqual(await app.run(`__pill.drafts.cites(${J(`new:${project}`)})`), [], "in the words, and off the list");
  } finally {
    await app.close();
  }
});

test("refused in a thread: an undo gives back the refused words, never those sent before; an upload begun since goes on", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.until("__pill.the().status.caughtUp === true", 30_000);
    const away = (await ownThread(app, "Gone to")).id;
    const here = (await ownThread(app, "Refused here")).id;
    await app.run(standIn(true));
    const sendNow = async (words) => {
      await app.run(type(words));
      const n = await app.run(`window.__sends.length`);
      await app.run(`(${SEND}, true)`);
      await app.until(`window.__sends.length === ${n + 1} && ${value} === ''`, 5_000);
      return n;
    };

    step("one message taken, the next refused and given back: an edit undoes to it, then to the emptied field, never to the first");
    await app.run(`(window.__sends[${await sendNow("The first, taken")}].yes(), true)`);
    await app.run(`(window.__sends[${await sendNow("The second, refused")}].no(), true)`);
    await app.until(`${value} === 'The second, refused'`, 5_000);
    await typeOn(app, " today", "The second, refused today");
    await undo(app);
    assert.equal(await app.run(value), "The second, refused");
    for (let i = 0; i < 4; i++) {
      await undo(app);
      assert.equal(await app.run(value), "", "neither sent message comes back");
    }

    step("the next refused too, and all of it deleted: an undo gives it back, then the emptied field, never the first");
    await app.run(`(window.__sends[${await sendNow("The next, refused")}].no(), true)`);
    await app.until(`${value} === 'The next, refused'`, 5_000);
    await wipe(app);
    await undo(app);
    assert.equal(await app.run(value), "The next, refused");
    for (let i = 0; i < 6; i++) {
      await undo(app);
      assert.equal(await app.run(value), "", "nothing sent before comes back");
    }

    step("deleted again, then another thread opened and back: its empty draft opened over the empty field, an undo still gives them back");
    await app.run(`(window.__sends[${await sendNow("The next, refused")}].no(), true)`);
    await app.until(`${value} === 'The next, refused'`, 5_000);
    await wipe(app);
    await app.run(`window.__field = ${MSG}, true`);
    for (const id of [away, here]) {
      await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
      await app.until(`location.hash.includes(${J(id)}) && !!${MSG} && (${MSG} === window.__field) === ${id === here}`, 20_000);
    }
    assert.equal(await app.run(value), "");
    await app.run(`(${MSG}.__api.focus(), true)`);
    await undo(app);
    assert.equal(await app.run(value), "The next, refused");

    step("the same words sent again and taken: no undo brings them back");
    await app.run(`(window.__sends[${await sendNow("The next, refused")}].yes(), true)`);
    for (let i = 0; i < 3; i++) {
      await undo(app);
      assert.equal(await app.run(value), "", "taken: it stays sent");
    }

    step("a message waiting on its file, back by Edit, then all deleted: an undo gives it back");
    await app.run(type("Waits on its file"));
    await app.run(putFile("waits.png"));
    await app.until(`${pendingChips} === 1 && window.__ups.length === 1`, 10_000);
    await app.run(`(${SEND}, true)`);
    await app.until(`${value} === '' && ${pendingChips} === 0 && !!${EDIT_WAITING}`, 10_000);
    await app.run(`(${EDIT_WAITING}.click(), true)`);
    await app.until(`${value}.trim() === 'Waits on its file' && ${pendingChips} === 1`, 5_000);
    await wipe(app);
    await undo(app);
    assert.equal((await app.run(value)).trim(), "Waits on its file");
    await undo(app);
    assert.equal(await app.run(value), "", "then the emptied field");
    await app.run(standIn(true));
    await app.run(type(""));

    step("a file put in before the refusal came: it goes on uploading, the words before it");
    const third = await sendNow("The third, refused");
    await app.run(putFile("here.png"));
    await app.until(`${pendingChips} === 1 && window.__ups.length === 1`, 10_000);
    await app.run(`(window.__sends[${third}].no(), true)`);
    await app.until(`${value}.trim() === 'The third, refused'`, 5_000);
    assert.equal(await app.run(pendingChips), 1, "still uploading");
    await app.run(`(window.__ups[0].go(), true)`);
    await app.until(`${pendingChips} === 0 && /^The third, refused\\s+\\[\\[pill:att:att_[0-9A-Z]{26}:here\\.png\\]\\]\\s*$/.test(${value})`, 15_000);

    step("that file taken off, then all the words deleted: an undo gives the words back");
    await app.run(`(${MSG}.__api.focus(), true)`);
    // The caret's place is the editor's: at the end of it all, past the chip.
    await app.run(`(getSelection().selectAllChildren(${MSG}), getSelection().collapseToEnd(), true)`);
    await new Promise((r) => setTimeout(r, 50));
    // The space after the chip, the chip (picked first, perhaps) and the blank line before it, never the words.
    for (let i = 0; i < 6 && (await app.run(value)) !== "The third, refused"; i++) await press(app, "Backspace");
    assert.equal(await app.run(value), "The third, refused");
    // Deletes within half a second of each other are one step to the editor's undo: the next is a step of its own.
    await new Promise((r) => setTimeout(r, 700));
    await wipe(app);
    await undo(app);
    assert.equal(await app.run(value), "The third, refused");

    step("a new thread kept, written in since: its refused first words go to its own field, before the file uploading there");
    await app.run(type(""));
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('#nt-t') && !!${MSG}`, 20_000);
    await app.run(standIn(true));
    await app.run(type("First in a new thread"));
    await app.run(`(${SEND}, true)`);
    await app.until(`window.__sends.length === 1 && !document.querySelector('#nt-t') && !!document.querySelector('.th #msg') && ${value} === ''`, 20_000);
    await sendNow("Then another");
    await app.run(putFile("kept.png"));
    await app.until(`${pendingChips} === 1 && window.__ups.length === 1`, 10_000);
    await app.run(`(window.__sends[0].no(), true)`);
    await app.until(`${value}.trim() === 'First in a new thread'`, 10_000);
    assert.equal(await app.run(pendingChips), 1, "still uploading");
    await app.run(`(window.__ups[0].go(), true)`);
    await app.until(`${pendingChips} === 0 && /^First in a new thread\\s+\\[\\[pill:att:att_[0-9A-Z]{26}:kept\\.png\\]\\]\\s*$/.test(${value})`, 15_000);
  } finally {
    await app.close();
  }
});

test("sent, then only looked at: a message delivered or still queued, brought up and let go, is not undone into the field", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.until("__pill.the().status.caughtUp === true", 30_000);
    // A model its turns run on at once, so the first message is delivered and not queued.
    const set = await app.run(`__pill.the().send("workspace.set_default_model", { model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" }).answer`);
    assert.equal(set.ok, true, J(set));
    const hubSays = async (what, holds) => {
      for (const end = Date.now() + 60_000; !holds(); await new Promise((r) => setTimeout(r, 200))) assert.ok(Date.now() < end, what);
    };
    await hubSays("the default model", () => rows(app.hub, "workspace")[0]?.default_model?.model === "Sonnet 5.5");
    const { id } = await ownThread(app, "Looked at here");
    const row = () => rows(app.hub, "thread").find((x) => x.id === id);
    const queued = () => (row()?.queued ?? []).map((q) => String(q.text));
    const sendNow = async (words) => {
      await app.run(type(words));
      await app.run(`(${SEND}, true)`);
      await app.until(`${value} === ''`, 5_000);
    };
    const shows = (want, what) =>
      app.until(`${value} === ${J(want)}`, 10_000).catch(async (e) => assert.fail(`${what}: ${e.message}: ${J(await app.run(value))}`));
    /** Undo pressed in the emptied field, more than once: it stays empty. */
    const staysEmpty = async (what) => {
      await shows("", what);
      await app.run(`(${MSG}.__api.focus(), true)`);
      assert.equal(await app.run(`${MSG}.contains(document.activeElement)`), true, `${what}: the field has the focus`);
      for (let i = 0; i < 3; i++) {
        await undo(app);
        assert.equal(await app.run(value), "", `${what}: it stays sent`);
      }
    };

    step("delivered, then Up and Escape, or Up and Down: no undo brings it back");
    await sendNow("Delivered already");
    await app.until(`[...document.querySelectorAll('.th article.me[data-k]')].some((m) => m.textContent.includes('Delivered already'))`, 20_000);
    await hubSays("its turn over", () => !["running", "queued"].includes(row()?.state) && !queued().length);
    for (const letGo of ["Escape", "ArrowDown"]) {
      await app.run(`(${MSG}.__api.focus(), true)`);
      await press(app, "ArrowUp");
      await shows("Delivered already", `Up, before ${letGo}`);
      await press(app, letGo);
      await staysEmpty(`Up, then ${letGo}`);
    }

    step("still queued, then Edit and Escape: no undo brings it back, and it is still queued");
    // An ask that blocks: what is sent meanwhile waits in the queue, however long this takes.
    cmd(app.hub, "ask.raise", { thread: id, title: "Add queue-hold-token", context: "The release needs it.", parts: [{ id: "s", kind: "secret", name: "queue-hold-token", what: "A token to push the release with", service: "GitHub" }], blocking: true });
    await hubSays("the ask", () => rows(app.hub, "ask").some((a) => a.thread === id && a.state === "open"));
    await sendNow("Waits in the queue");
    await hubSays("in the queue", () => queued().includes("Waits in the queue"));
    const edit = `document.querySelector('.qs .qr [aria-label="Edit in the composer"]')`;
    await app.until(`!!${edit} || !!document.querySelector('.qs .qh')`, 15_000);
    if (!(await app.run(`!!${edit}`))) await app.run(`(document.querySelector('.qs .qh').click(), true)`);
    await app.until(`!!${edit}`, 5_000);
    await app.run(`(${edit}.click(), true)`);
    await app.until(`!!document.querySelector('.cmp-ed')`, 5_000);
    await shows("Waits in the queue", "Edit");
    await press(app, "Escape");
    await app.until(`!document.querySelector('.cmp-ed')`, 5_000);
    await staysEmpty("Edit, then Escape");
    assert.deepEqual(queued(), ["Waits in the queue"]);
  } finally {
    await app.close();
  }
});
