// Answering asks one after another, in the real app on a real hub (30 Dec 2026): the next ask is on screen, readable and
// taking a press in the step that answers this one, whatever kind it is, and the hub's word only ever undoes it.
//
// - An approval with a file pinned to it goes on at once while the file is still being checked, and is sent after; a file
//   that changed under it stops the yes, brings the ask back in Compare, and nothing is answered; Undo pressed before it is
//   sent sends nothing.
// - Ten approvals in a row, each pressed as soon as the page takes it: ten answered, none dropped, none twice.
// - The keys on every open ask, with no Quick review: 1 to 9, Enter, A, S, N, J, K, the arrows, Escape.
// - An access request is first in the order, answered and gone on from; refused, it is there again with why.
// - A pre-flight approval and a secret saved go on as any; the last ask in the list goes on to one above it.
// - A wide window's Inbox opens the first thing that waits, once a visit.
// - An ask drawn ahead says what its asker says now, and is never taken as read.
//
//   CHROME="$(sh ../sync/bench/chrome.sh)" node --test test/ask-triage-speed-browser.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { openApp, openAppWithRoom } from "./browser.mjs";
import { HUB } from "./deliverables-seed.mjs";
import * as L from "./ask-triage-lib.mjs";

const { J, SHOWN, PRIMARY, sleep, view } = L;
const skip = !(process.env.CHROME && existsSync(HUB)) && "needs CHROME and a built pill-hub";
const step = (what) => console.log(`step: ${what}`);
const TOAST = `document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving])')`;
const undoIn = (text) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].find((i) => i.textContent.includes(${J(text)}))?.querySelector('.u-toast-a[data-undo]')`;
const takes = (app, id) => app.until(`${SHOWN} === ${J(id)} && !!(${PRIMARY}) && !(${PRIMARY}).disabled && __pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now())`, 10_000);
const world = (app, name) => {
  const project = L.makeProject(app.hub, name);
  return { project, thread: L.makeThread(app.hub, project, `${name} asks`) };
};
const open = async (t, opts = {}) => {
  const app = await openAppWithRoom({ width: 1440, height: 900, hover: true, signal: t.signal, ...opts });
  await app.listen();
  return app;
};

test("a pinned file's approval goes on at once and is sent once the file is checked; changed, it comes back in Compare; undone on its way, nothing is sent", { skip, timeout: 300_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Pinned");
    const last = L.raise(app.hub, thread, "Last one", L.APPROVE("the last"));
    const undone = L.raisePinned(app.hub, project, thread, "Undone plan");
    const moved = L.raisePinned(app.hub, project, thread, "Moved plan");
    const clean = L.raisePinned(app.hub, project, thread, "Clean plan");
    await L.openFromList(app, project, clean.ask);
    await app.until(`!!${view(clean.ask)}.querySelector('.akp-file')`, 20_000);
    await sleep(800);

    step("gone on from while its file is still being checked");
    await app.run(L.LINE(700));
    const took = await L.timed(app, () => L.clickAt(app, PRIMARY));
    assert.equal(took.to, moved.ask);
    assert.ok(took.press < 400, `the next takes a press before the hub said anything: ${J(took)}`);
    assert.equal(L.stateOf(app, clean.ask), "open", "not sent yet");
    assert.equal(await app.run(`!!document.querySelector(${J(`.akn li[data-ask-id="${clean.ask}"]`)})`), false, "and in no list meanwhile");
    await L.waitState(app, clean.ask, "answered");
    assert.equal(await app.run(SHOWN), moved.ask, "the screen stays where it went");

    step("its file changed since it was drawn: the yes is never sent, and the ask is back in Compare");
    await app.until(`!!${view(moved.ask)}.querySelector('.akp-file')`, 20_000);
    await app.run(L.LINE(0));
    await sleep(1200);
    await app.run(L.LINE(300));
    L.moveFile(app.hub, moved, "# Moved plan\n\nThe dates moved to May.\n");
    await L.clickAt(app, PRIMARY);
    await app.until(`${SHOWN} === ${J(undone.ask)}`, 5_000);
    await app.until(`${SHOWN} === ${J(moved.ask)} && !!document.querySelector('.akp-file[data-placement="compare"]')`, 15_000);
    assert.equal(L.stateOf(app, moved.ask), "open", "nothing answered");
    assert.match(await app.run(`${TOAST}?.textContent ?? ''`), /changed/i);
    await L.key(app, "Escape");
    await app.until(`!document.querySelector('.akp-file[data-placement="compare"]')`, 5_000);

    step("Undo pressed before it is sent: it is back, and never answered");
    await app.run(L.LINE(0));
    await L.openFromList(app, project, undone.ask);
    await app.until(`!!${view(undone.ask)}.querySelector('.akp-file')`, 20_000);
    await sleep(800);
    await app.run(L.LINE(1500));
    await L.clickAt(app, PRIMARY);
    await app.until(`${SHOWN} !== ${J(undone.ask)} && !!${undoIn("Undone plan")}`, 5_000);
    await app.run(`(${undoIn("Undone plan")}.click(), true)`);
    await app.until(`${SHOWN} === ${J(undone.ask)}`, 15_000);
    await sleep(2_000);
    assert.equal(L.stateOf(app, undone.ask), "open");
    assert.equal(L.stateOf(app, last), "open");
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("ten approvals in a row, each as soon as the page takes it: ten answered; the last goes on to one above it", { skip, timeout: 300_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Streak");
    const ids = [];
    for (let i = 11; i >= 0; i--) ids.unshift(L.raise(app.hub, thread, `Release ${i}`, L.APPROVE(`release ${i}`)));
    // Opened on the second: the first is stepped past, and waits above.
    await L.openFromList(app, project, ids[1]);
    await app.run(L.LINE(120));
    const steps = [];
    for (let i = 1; i <= 10; i++) {
      await takes(app, ids[i]);
      steps.push(await L.timed(app, () => (i % 2 ? L.key(app, "Enter") : L.clickAt(app, PRIMARY))));
      assert.equal(steps.at(-1).to, ids[i + 1]);
    }
    step(`press to the next painted: ${steps.map((s) => Math.round(s.paint)).join(" ")} ms; to its taking a press: ${steps.map((s) => Math.round(s.press)).join(" ")} ms`);
    for (const s of steps) assert.ok(s.press < 300, J(s));
    await takes(app, ids[11]);
    await L.key(app, "a");
    await app.until(`${SHOWN} === ${J(ids[0])}`, 5_000);
    for (const id of ids.slice(1)) await L.waitState(app, id, "answered");
    assert.equal(L.stateOf(app, ids[0]), "open", "never answered by a press meant for another");
    assert.equal(await app.run(`document.querySelectorAll('.main.akv').length`), 1);
    await takes(app, ids[0]);
    await L.key(app, "Enter");
    await app.until(`!${SHOWN} && !!document.querySelector('.main.akn .aclr')`, 10_000);
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("the keys on an ask beside the list, with no Quick review; one drawn ahead says what its asker says now", { skip, timeout: 300_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Keys");
    const third = L.raise(app.hub, thread, "Third", L.APPROVE("the third"));
    const second = L.raise(app.hub, thread, "Second", L.CHOICE);
    const first = L.raise(app.hub, thread, "First", L.CHOICE);
    await L.openFromList(app, project, first);
    const picked = (id) => app.run(`[...${view(id)}.querySelectorAll('fieldset.aop label.aop-o > input')].findIndex((i) => i.checked)`);
    await L.key(app, "2");
    await app.until(`${view(first)}.querySelectorAll('fieldset.aop label.aop-o > input')[1].checked`, 3_000);
    assert.equal(L.stateOf(app, first), "open", "a pick is never a send");
    step("the hints say what each does, whole or not at all");
    assert.match(await app.run(`${view(first)}.querySelector('.akv-end > .rq-kh').textContent.replace(/\\s+/g, ' ')`), /Pick.*Answer.*Snooze.*Comment.*Move.*Close/);
    step("steps");
    for (const [k, to] of [["j", second], ["k", first], ["ArrowRight", second], ["ArrowLeft", first]]) {
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await L.key(app, k);
      await app.until(`${SHOWN} === ${J(to)}`, 5_000);
    }
    assert.equal(await picked(first), 1, "the pick is kept through steps");
    step("N, S and their own Escape");
    await L.key(app, "n");
    await app.until(`document.activeElement?.matches('.main.akv textarea')`, 3_000);
    await app.run(`(document.activeElement.blur(), true)`);
    await L.key(app, "s");
    await app.until(`[...document.querySelectorAll('[role=menu]')].some((m) => m.getClientRects().length)`, 5_000);
    await L.key(app, "Escape");
    await app.until(`![...document.querySelectorAll('[role=menu]')].some((m) => m.getClientRects().length)`, 5_000);
    assert.equal(await app.run(SHOWN), first, "the menu's Escape, not the ask's");
    step("the next, drawn ahead and rewritten meanwhile: read as it is now, nothing said to have changed");
    await app.until(`!!document.querySelector(${J(`.akv[data-parked][data-ask="${second}"] .akq`)})`, 10_000);
    L.cmd(app.hub, "ask.update", { ask: second, reason: "A clearer question", title: "Second, said better" }, thread);
    // What is out of sight takes its new words as it is shown: the page's own copy of the ask says they came.
    await app.until(`__pill.the().row('ask', ${J(second)})?.title === 'Second, said better'`, 10_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(500);
    await L.key(app, "Enter");
    await app.until(`${SHOWN} === ${J(second)}`, 5_000);
    assert.match(await app.run(`${view(second)}.querySelector('.akv-t').textContent`), /said better/);
    assert.equal(await app.run(`!!${view(second)}.querySelector('.akv-up, .apchg')`), false);
    await L.waitState(app, first, "answered");
    assert.deepEqual(L.rows(app.hub, "ask").find((a) => a.id === first).parts[0].answer.value.options, ["mon"], "what was picked");
    step("Escape closes it, and it stays closed");
    await L.key(app, "Escape");
    await app.until(`!${SHOWN} && !!document.querySelector('.main.akn')`, 5_000);
    assert.equal(L.stateOf(app, third), "open");
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("a pre-flight approval, a secret saved and an access request each go on to the next; a refused request is back with why", { skip, timeout: 420_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Kinds");
    const last = L.raise(app.hub, thread, "After all", L.APPROVE("the rest"));
    const secret = L.raise(app.hub, thread, "The key", [{ id: "s", kind: "secret", name: "NORTHFIELD_KEY", what: "Reads the orders" }]);
    const flight = L.raise(app.hub, thread, "Rotate", L.PREFLIGHT);
    L.connectGithub(app.hub, project);
    const refused = await L.requestAccess(app.hub, project, "Checkout errors");
    const granted = await L.requestAccess(app.hub, project, "Release notes");
    await L.openFromList(app, project, granted);
    await app.run(L.LINE(300));

    step("an access request, first in the order, granted by Enter: the next is there before the hub answers");
    assert.match(await app.run(`document.querySelector('.main.akv .akv-pos')?.textContent ?? ''`), /1 of 5/);
    await L.key(app, "3");
    await app.until(`/Deny/.test((${PRIMARY}).textContent)`, 3_000);
    await L.key(app, "1");
    await app.until(`/Grant/.test((${PRIMARY}).textContent)`, 3_000);
    const took = await L.timed(app, () => L.key(app, "Enter"));
    assert.equal(took.to, refused);
    assert.ok(took.press < 280, J(took));
    await L.waitState(app, granted, "answered");
    assert.equal(L.rows(app.hub, "integration_access_request").find((r) => r.id === granted).decision, "grant_to_project");

    step("refused: it opens again where the screen went, with why");
    await app.run(`(() => { const p = __pill.the(), send = p.send.bind(p); window.__sendAgain = () => (p.send = send); p.send = (n, a, ...r) => (n === 'integration.resolve_access_request' ? { id: 'x', answer: new Promise((ok) => setTimeout(() => ok({ ok: false, reason: 'the profile asked for is gone' }), 400)) } : send(n, a, ...r)); return true; })()`);
    await takes(app, refused);
    await L.clickAt(app, PRIMARY);
    await app.until(`${SHOWN} === ${J(flight)}`, 3_000);
    await app.until(`${SHOWN} === ${J(refused)} && !!${view(refused)}.querySelector('.ask-err')`, 10_000);
    assert.equal(L.stateOf(app, refused) ?? "open", "open");
    await app.run(`(window.__sendAgain(), true)`);
    await takes(app, refused);
    await L.clickAt(app, PRIMARY);
    await app.until(`${SHOWN} === ${J(flight)}`, 5_000);
    await L.waitState(app, refused, "answered");

    step("a pre-flight approval goes on at once");
    await takes(app, flight);
    const flew = await L.timed(app, () => L.clickAt(app, PRIMARY), { swapOnly: true });
    assert.equal(flew.to, secret);
    assert.ok(flew.paint < 280, J(flew));
    await L.waitState(app, flight, "answered");

    step("a secret goes on once the hub has kept it");
    // The value's own field: the switch between it and the vault stands before it.
    const value = `${view(secret)}.querySelector('.um-secret textarea')`;
    await app.until(`!!${value}?.getClientRects().length`, 5_000);
    await app.run(`(${value}.focus(), true)`);
    await app.send("Input.insertText", { text: "northfield-secret-value-1" });
    // Typed in one stroke here, faster than a hand: the press waits out the guard of what the last answer brought.
    await app.until(`${value}.value.length > 0 && __pillFocus.pressCounts(${J(`ask:${secret}`)}, performance.now())`, 5_000);
    await app.run(`(${view(secret)}.querySelector('.um-secret-bar .u-btn.pri, .um-secret-acts .u-btn.pri').click(), true)`);
    await app.until(`${SHOWN} === ${J(last)}`, 15_000).catch(async (e) => {
      const was = await app.run(`(() => { const v = ${view(secret)}; return { field: v?.querySelector('.um-secret-wrap textarea')?.value.length ?? null, bar: v?.querySelector('.um-secret-acts')?.outerHTML.slice(0, 500) ?? null, said: v?.querySelector('.um-secret')?.innerText.slice(0, 400) ?? null }; })()`);
      throw new Error(`${e.message}: the secret is ${L.stateOf(app, secret)}, the page ${J(was)}`);
    });
    assert.equal(L.stateOf(app, secret), "answered", "never gone on from before it was kept");
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("a wide window's Inbox opens the first thing that waits beside the list, once a visit", { skip, timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal, opensFirst: true });
  await app.listen();
  try {
    const { project, thread } = world(app, "Visit");
    const second = L.raise(app.hub, thread, "Second", L.APPROVE("the second"));
    const first = L.raise(app.hub, thread, "First", L.APPROVE("the first"));
    const go = (screen, p = project) => app.run(`(__pill.go({ project: ${J(p)}, screen: ${J(screen)} }), true)`);
    await go({ kind: "needs" });
    await app.until(`${SHOWN} === ${J(first)} && !!document.querySelector('.app.ib-on') && !document.querySelector('.main.akn').hidden`, 20_000);
    await takes(app, first);
    step("closed by Escape, it stays closed; a new ask opens nothing");
    await L.key(app, "Escape");
    await app.until(`!${SHOWN}`, 5_000);
    const later = L.raise(app.hub, thread, "Later", L.APPROVE("the later one"));
    await app.until(`!!document.querySelector(${J(`.akn li[data-ask-id="${later}"]`)})`, 10_000);
    await sleep(800);
    assert.equal(await app.run(SHOWN), null);
    step("come back to, it opens again; Back from it is the list, never a loop");
    await go({ kind: "none" }, null);
    await app.until(`!document.querySelector('.main.akn')`, 5_000);
    await go({ kind: "needs" });
    await app.until(`${SHOWN} === ${J(later)}`, 10_000);
    await app.run(`(history.back(), true)`);
    await app.until(`!${SHOWN} && !!document.querySelector('.main.akn')`, 5_000);
    await sleep(600);
    assert.equal(await app.run(SHOWN), null);
    step("in a narrower window the list is what is come to");
    await go({ kind: "none" }, null);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1024, height: 800, deviceScaleFactor: 0, mobile: false });
    await go({ kind: "needs" });
    await app.until(`!!document.querySelector('.main.akn li[data-ask-id]')`, 10_000);
    await sleep(900);
    assert.equal(await app.run(SHOWN), null);
    assert.ok(second);
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});
