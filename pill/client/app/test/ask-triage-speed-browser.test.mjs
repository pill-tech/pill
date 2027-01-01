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
// - An answer no Undo takes back waits longer under a run of quick presses, and offers none.
// - Request changes on a pinned file, refused: the focus is back on it before any key can be, so Enter never sends a yes;
//   sent with words, What changes? opens again and says why, and no toast says it too.
// - An answer refused once the member is two asks on is said in the corner, with the thread it was asked in, never in the
//   next ask's own bar; an Undo that fails is said there too, and no card crosses the page to it.
// - Ctrl+Z never takes back a grant whose line is under a newer one; that one closed, it does. Clear all is the corner's.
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
    // Held long enough that a slow machine has asked the hub before the yes can reach it.
    await app.run(L.LINE(2500));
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

    step("Undo, then Decline, all while the first yes is still being checked: only the no is ever sent");
    await app.run(L.LINE(0));
    await L.openFromList(app, project, undone.ask);
    await app.until(`!!${view(undone.ask)}.querySelector('.akp-file')`, 20_000);
    await sleep(800);
    // Its pins are read only when the test says so; what is sent for the ask is noted.
    await app.run(`(() => {
      const p = __pill.the(), read = p.read.bind(p), send = p.send.bind(p);
      window.__sent = [];
      window.__held = [];
      window.__letRead = () => { p.read = read; for (const go of window.__held.splice(0)) go(); };
      p.read = (n, ...a) => (/pins/.test(n) ? new Promise((ok, no) => window.__held.push(() => read(n, ...a).then(ok, no))) : read(n, ...a));
      p.send = (n, a, ...r) => { if (/^ask\.answer|answer_review/.test(n)) window.__sent.push(n === 'ask.answer' ? a.value.kind : n); return send(n, a, ...r); };
      return true;
    })()`);
    await L.clickAt(app, PRIMARY);
    await app.until(`${SHOWN} !== ${J(undone.ask)} && !!${undoIn("Undone plan")}`, 5_000);
    assert.ok(await app.run(`window.__held.length`), "the check is still out");
    await app.run(`(${undoIn("Undone plan")}.click(), true)`);
    // It waits in the list again at once, and is opened from there and declined.
    await app.until(`!!document.querySelector(${J(`.main.akn li[data-ask-id="${undone.ask}"] > .ar`)})`, 5_000);
    await app.run(`(document.querySelector(${J(`.main.akn li[data-ask-id="${undone.ask}"] > .ar`)}).click(), true)`);
    const decline = `[...(${view(undone.ask)}?.querySelectorAll('.akp-answers button') ?? [])].find((b) => /^(Decline|Request changes)/.test(b.textContent.trim()))`;
    await app.until(`${SHOWN} === ${J(undone.ask)} && !!(${decline}) && __pillFocus.pressSettled(${J(`ask:${undone.ask}`)}, performance.now())`, 10_000);
    await app.run(`(${decline}.click(), true)`);
    // What changes? asks for words where the ask is a file's: said, and sent as the no.
    await sleep(200);
    const words = `${view(undone.ask)}?.querySelector('.akp-req textarea')`;
    if (await app.run(`!!(${words})`)) {
      await app.run(`(${words}.focus(), true)`);
      await app.send("Input.insertText", { text: "Not this week." });
      await app.run(`([...${view(undone.ask)}.querySelectorAll('.akp-req .btn.pri')][0].click(), true)`);
    }
    await sleep(300);
    await app.run(`(window.__letRead(), true)`);
    await L.waitState(app, undone.ask, "answered");
    await sleep(500);
    const sent = await app.run(`window.__sent`);
    assert.ok(!sent.includes("yes") && !sent.includes("deliverable.answer_review") && sent.length === 1, `only the no: ${J(sent)}`);
    const said = L.rows(app.hub, "ask").find((a) => a.id === undone.ask).parts[0].answer.value.kind;
    assert.notEqual(said, "yes", "the record has the member's last word");
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("an answer with no Undo waits longer under a run of quick presses, and offers none: a payment, a Deny, other machines; what opens by itself waits as long", { skip, timeout: 420_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Final");
    const last = L.raise(app.hub, thread, "After all", L.APPROVE("the rest"));
    const pay = L.raise(app.hub, thread, "Pay the invoice", [{ ...L.PREFLIGHT[0], action: "Pay the invoice", target: "Northfield", outward_kind: "payment" }]);
    const plain = L.raise(app.hub, thread, "Plain", L.APPROVE("the plain one"));
    L.connectGithub(app.hub, project);
    const denied = await L.requestAccess(app.hub, project, "Checkout errors");
    const granted = await L.requestAccess(app.hub, project, "Release notes");
    const settled = (id) => app.until(`${SHOWN} === ${J(id)} && __pillFocus.pressSettled(${J(`ask:${id}`)}, performance.now())`, 10_000);
    const undo = (text) => app.run(`!!${undoIn(text)}`);
    const up = (text) => app.until(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].some((i) => i.textContent.includes(${J(text)}))`, 5_000);
    await L.openFromList(app, project, granted);

    step("a grant has an Undo, and the request after it takes a grant at once, but a Deny only later");
    await L.clickAt(app, PRIMARY);
    await takes(app, denied);
    await L.key(app, "3");
    await app.until(`/Deny/.test((${PRIMARY}).textContent)`, 3_000);
    const early = await app.run(`(() => { const k = ${J(`ask:${denied}`)}; const soon = !__pillFocus.pressSettled(k, performance.now()); ${PRIMARY}.click(); return { soon, on: ${SHOWN} }; })()`);
    if (early.soon) {
      await sleep(100);
      assert.equal(await app.run(SHOWN), denied, "pressed too soon: nothing is denied");
    } else t.diagnostic("the machine was too slow to press within the guard");
    if ((await app.run(SHOWN)) === denied) {
      await settled(denied);
      await L.clickAt(app, PRIMARY);
    }
    await app.until(`${SHOWN} === ${J(plain)}`, 5_000);
    await L.waitState(app, denied, "answered");
    await up("denied");
    assert.equal(await undo("denied"), false, "a Deny has no way back, and says none");

    step("a payment's pre-flight: a press right after the last answer sends nothing, a later one does, with no Undo");
    await settled(plain);
    await L.clickAt(app, PRIMARY);
    await takes(app, pay);
    const soon = await app.run(`(() => { const s = !__pillFocus.pressSettled(${J(`ask:${pay}`)}, performance.now()); ${PRIMARY}.click(); return s; })()`);
    await sleep(150);
    if (soon) assert.equal(await app.run(SHOWN), pay, "a run of Approves never pays");
    if ((await app.run(SHOWN)) === pay) {
      assert.equal(L.stateOf(app, pay), "open");
      await settled(pay);
      await L.clickAt(app, PRIMARY);
    }
    await app.until(`${SHOWN} === ${J(last)}`, 5_000);
    await L.waitState(app, pay, "answered");
    await up("Pay the invoice");
    assert.equal(await undo("Pay the invoice"), false, "the hub never takes it back, so no Undo is offered");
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
    // Each from when the page heard the press: a busy machine can hold one back before the page has any part in it. What
    // the page itself held back would show in most of them.
    for (const s of steps) assert.ok(s.press - s.heard < 300, J(s));
    assert.ok(steps.map((s) => s.press).sort((a, b) => a - b)[5] < 300, J(steps));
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
    await app.until(`!!document.querySelector('.akv[data-parked="ready"] .akq')`, 10_000);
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
    step("as narrow as a phone there is no Snooze menu to open: S does nothing, and the keys go on");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: false });
    await app.until(`!!document.querySelector('.app.phn') && ${SHOWN} === ${J(second)}`, 5_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await L.key(app, "s");
    await sleep(300);
    await L.key(app, "3");
    await app.until(`${view(second)}.querySelectorAll('fieldset.aop label.aop-o > input')[2].checked`, 3_000);
    step("an ask drawn ahead takes no room from the one on screen: phone, iPad and desktop");
    for (const [width, height] of [[390, 844], [834, 1194], [1440, 900]]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${width} && !!document.querySelector('.app.phn') === ${width < 600} && !!document.querySelector('.akv[data-parked="ready"]')`, 10_000);
      await sleep(300);
      const at = await app.run(`(() => {
        const frame = document.querySelector('.app.r27'), box = (e) => { const r = e.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(Math.round); };
        const shown = document.querySelector('.main.akv[data-ask]:not([data-parked])'), ahead = [...document.querySelectorAll('.akv[data-parked="ready"]')];
        const both = box(shown), bar = shown.querySelector('.akb').getBoundingClientRect();
        for (const e of ahead) e.style.setProperty('display', 'none', 'important');
        const alone = box(shown);
        for (const e of ahead) e.style.removeProperty('display');
        return { both, alone, foot: frame.getBoundingClientRect().bottom - both[3], bar: bar.top < innerHeight && bar.bottom <= innerHeight + 1, ahead: ahead.map((e) => [getComputedStyle(e).opacity, e.inert, box(e)[2] - box(e)[0]]), over: frame.scrollHeight - frame.clientHeight };
      })()`);
      assert.deepEqual(at.both, at.alone, `${width}: as big as with nothing drawn ahead`);
      assert.ok(at.foot <= 1 && at.bar && at.over <= 0, `${width}: down to the frame's foot, its bar on screen: ${J(at)}`);
      for (const [opacity, inert, wide] of at.ahead) assert.deepEqual([opacity, inert, wide], ["0", true, at.both[2] - at.both[0]], `${width}: out of sight, laid out as wide as it will be shown`);
    }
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

    step("offline with a request on screen and asks ready behind it: the offline bar is the one that can be seen");
    await takes(app, refused);
    await app.until(`!!document.querySelector('.akv[data-parked="ready"]')`, 10_000);
    await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => true)`);
    await app.until(`!!document.querySelector('.akv[data-parked="ready"] .sy-off')`, 5_000);
    // Drawn, not in an ask made ready, and nothing over it: its own middle is it.
    const seen = `[...document.querySelectorAll('.sy-off')].filter((e) => { const r = e.getBoundingClientRect(); const at = r.height > 0 && document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return !!at && e.contains(at) && !e.closest('[data-parked], [inert]'); }).length`;
    await app.until(`${seen} === 1`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('[data-parked] .sy-off:not([hidden])').length`), 0, "none is given to one out of sight");
    await sleep(1000);
    assert.equal(await app.run(seen), 1, "and it stays");
    await app.run(`__pill.showSync(null).then(() => true)`);
    await app.until(`${seen} === 0`, 5_000);

    step("refused: it opens again where the screen went, with why");
    await app.run(`(() => { const p = __pill.the(), send = p.send.bind(p); window.__sendAgain = () => (p.send = send); p.send = (n, a, ...r) => (n === 'integration.resolve_access_request' ? { id: 'x', answer: new Promise((ok) => setTimeout(() => ok({ ok: false, reason: 'the profile asked for is gone' }), 400)) } : send(n, a, ...r)); return true; })()`);
    await takes(app, refused);
    // A Deny has no Undo: it takes a press a moment later.
    const settled = `__pillFocus.pressSettled(${J(`ask:${refused}`)}, performance.now())`;
    await L.key(app, "3");
    await app.until(`/Deny/.test((${PRIMARY}).textContent) && ${settled}`, 5_000);
    await L.clickAt(app, PRIMARY);
    await app.until(`${SHOWN} === ${J(flight)}`, 3_000);
    await app.until(`${SHOWN} === ${J(refused)} && !!${view(refused)}.querySelector('.ask-err')`, 10_000);
    assert.equal(L.stateOf(app, refused) ?? "open", "open");
    await app.until(`document.activeElement === ${PRIMARY}`, 5_000);
    assert.match(await app.run(`(${PRIMARY}).textContent`), /Deny/, "the answer given is still picked: the key that denied, pressed again, never grants");
    const says = `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((i) => i.textContent).join('|')`;
    assert.doesNotMatch(await app.run(says), /profile asked for is gone|denied/i, "its bar says why, and no toast says it again");

    step("opened from elsewhere, refused after the member left it: a toast says why");
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
    await app.until(`!!document.querySelector('.th #th-title')`, 20_000);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(refused)} } }), true)`);
    await app.until(`${SHOWN} === ${J(refused)} && !!(${PRIMARY}) && ${settled}`, 10_000);
    await L.clickAt(app, PRIMARY);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
    await app.until(`/profile asked for is gone/.test(${says})`, 10_000);
    await L.openFromList(app, project, refused);
    await L.key(app, "1");
    await app.until(`/Grant/.test((${PRIMARY}).textContent)`, 3_000);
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

test("Request changes on a pinned file, refused: Enter pressed again never sends a yes; with words, What changes? says why and no toast does", { skip, timeout: 420_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Refused");
    L.raise(app.hub, thread, "Last one", L.APPROVE("the last"));
    const { ask } = L.raisePinned(app.hub, project, thread, "Refused plan");
    // Every answer reaches the hub as one it refuses; what each was, as the page sent it, is kept. From then on the
    // files an ask pins are read `__slow` ms late.
    await app.run(`(() => {
      const p = __pill.the(), send = p.send.bind(p), read = p.read.bind(p);
      window.__sent = []; window.__slow = 0; let late = 0;
      p.send = (n, a, ...r) => {
        if (n !== 'ask.answer') return send(n, a, ...r);
        window.__sent.push(a.value.kind); late = window.__slow;
        return send(n, { ...a, value: { kind: 'chosen', options: ['nope'] } }, ...r);
      };
      p.read = (n, ...a) => (late && /pins/.test(n) ? new Promise((ok) => setTimeout(ok, late)).then(() => read(n, ...a)) : read(n, ...a));
      return true;
    })()`);
    const v = view(ask);
    const req = `[...(${v}?.querySelectorAll('.akp-answers:not(.is-req) [data-answers="no"]') ?? [])].find((b) => b.getClientRects().length)`;
    const field = `[...(${v}?.querySelectorAll('.akp-req textarea') ?? [])].find((b) => b.getClientRects().length)`;
    const sendNo = `[...(${v}?.querySelectorAll('.akp-req [data-answers="no"]') ?? [])].find((b) => b.getClientRects().length)`;
    const toasts = `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((i) => i.textContent).join('|')`;
    // How the app words this refusal: an option the ask never had.
    const WHY = "isn't available for this one";
    /** Frames where Enter would press the filled Approve: it takes a press, and the focus is not at the no. */
    const WATCH = `(() => {
      window.__open = []; window.__watching = true;
      const look = () => {
        if (!window.__watching) return;
        const pri = ${SHOWN} === ${J(ask)} && ${PRIMARY}, on = document.activeElement;
        if (pri && !pri.disabled && pri.dataset.answers === 'yes' && on?.dataset?.answers !== 'no' && !on?.closest?.('.akp-req')) window.__open.push(on?.tagName + '.' + (on?.className ?? ''));
        requestAnimationFrame(look);
      };
      look();
      return true;
    })()`;
    const press = async (el, how) => {
      if (how === "mouse") return L.clickAt(app, el);
      await app.run(`(${el}.focus({ preventScroll: true }), true)`);
      await L.key(app, "Enter");
    };
    const opened = {
      list: () => L.openFromList(app, project, ask),
      address: async () => {
        await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
        await app.until(`!!document.querySelector('.th #th-title')`, 20_000);
        await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } }), true)`);
      },
    };
    /** Request changes sent with `words`, and refused: the ask is on screen again with its answers. */
    const refused = async (from, how, words = "") => {
      await opened[from]();
      await app.until(`!!${v}?.querySelector('.akp-file') && !!(${req}) && !(${req}).disabled && __pillFocus.pressSettled(${J(`ask:${ask}`)}, performance.now())`, 20_000);
      await sleep(500);
      await app.run(`(__pillFocus.dropToast(), window.__sent.length = 0, true)`);
      await press(req, how);
      await app.until(`!!(${field})`, 5_000);
      // Past the guard of a double tap on what it opened.
      await sleep(700);
      if (words) {
        await app.run(`(${field}.focus(), true)`);
        await app.send("Input.insertText", { text: words });
        await sleep(100);
      }
      await press(sendNo, how);
      await app.until(`window.__sent.length === 1`, 10_000);
      await app.run(WATCH);
      await app.until(`${SHOWN} === ${J(ask)} && !!(${words ? field : req}) && !(${words ? sendNo : req}).disabled`, 20_000);
    };

    for (const [from, how, slow, wait] of [["list", "mouse", 0, 0], ["list", "key", 0, 2200], ["address", "mouse", 0, 2200], ["address", "key", 0, 0], ["list", "key", 2500, 2200]]) {
      const what = `opened from ${from}, by ${how}${slow ? ", its file read late" : ""}, Enter ${wait ? "later" : "at once"}`;
      step(what);
      await app.run(`(window.__slow = ${slow}, true)`);
      await refused(from, how);
      await sleep(wait);
      const on = await app.run(`document.activeElement?.dataset?.answers ?? document.activeElement?.tagName`);
      await app.until(`(${toasts}).includes(${J(WHY)})`, 5_000);
      await L.key(app, "Enter");
      await sleep(300);
      // Again, as a hand that saw nothing happen would.
      await L.key(app, "Enter");
      await sleep(1700);
      const got = await app.run(`(window.__watching = false, { sent: window.__sent.slice(), open: [...new Set(window.__open)], frames: window.__open.length })`);
      console.log(`  ${J({ on, ...got })}`);
      assert.ok(!got.sent.includes("yes"), `${what}: ${J(got)}`);
      assert.equal(on, "no", `${what}: the focus is on what was pressed`);
      assert.deepEqual(got.open, [], `${what}: no frame where Enter is an Approve`);
      assert.equal(L.stateOf(app, ask), "open");
    }

    await app.run(`(window.__slow = 0, true)`);
    for (const from of ["list", "address"]) {
      step(`with words, opened from ${from}: What changes? says why, once`);
      await refused(from, "key", "The dates are wrong.");
      await app.until(`document.activeElement === (${field}) && !!${v}.querySelector('.akp-req [role=alert]')`, 5_000);
      await sleep(1000);
      const said = await app.run(`({ text: ${field}.value, why: ${v}.querySelector('.akp-req [role=alert]').textContent.trim(), toasts: ${toasts} })`);
      console.log(`  ${J(said)}`);
      assert.equal(said.text, "The dates are wrong.");
      assert.ok(said.why.includes(WHY), J(said));
      assert.ok(!said.toasts.includes(WHY), `said in What changes? alone: ${J(said)}`);
      assert.deepEqual(await app.run(`(window.__watching = false, [...new Set(window.__open)])`), []);
      await L.clickAt(app, `[...${v}.querySelectorAll('.akp-req-acts > button')].find((b) => b.textContent.trim() === 'Cancel' && b.getClientRects().length)`);
      await app.until(`!(${field})`, 5_000);
    }
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

/** The toasts up, newest first: what each says, where it stands, and whether it can be seen and pressed. */
const UP = `[...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])')].map((i) => {
  const r = i.getBoundingClientRect(), q = (s) => i.querySelector(s)?.textContent.trim() ?? null;
  return { text: q('.u-toast-t'), sub: q('.u-toast-s'), dock: i.dataset.dock ?? null, line: i.dataset.line === '1', seen: !i.inert && Number(getComputedStyle(i).opacity) > 0.9, undo: !!i.querySelector('.u-toast-a[data-undo]'), left: Math.round(r.left), top: Math.round(r.top), right: Math.round(r.right), bottom: Math.round(r.bottom) };
})`;
/** Until `window.__seen` is read: each place a toast with `text` in it was drawn at, frame by frame, however faint. */
const FOLLOW = (text) => `(() => {
  window.__seen = []; window.__following = true;
  const look = () => {
    if (!window.__following) return;
    for (const i of document.querySelectorAll('.u-toasts .u-toast-item')) if (i.textContent.includes(${J(text)})) { const r = i.getBoundingClientRect(); window.__seen.push({ dock: i.dataset.dock ?? null, line: i.dataset.line ?? null, left: Math.round(r.left), top: Math.round(r.top) }); }
    requestAnimationFrame(look);
  };
  look();
  return true;
})()`;
/** The corner's place at 1440: 356 wide and 16 in, 14 down, and the little a card moves as it comes in. */
const inCorner = (f) => f.dock === null && f.line === null && f.left >= 1440 - 16 - 356 - 1 && f.left <= 1440 - 16 - 356 + 40 && f.top >= 0 && f.top <= 24;

test("an answer refused two asks on is said in the corner with its thread, never in the open ask's bar; so is an Undo that fails", { skip, timeout: 300_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Late");
    const ledger = L.makeThread(app.hub, project, "Ledger import");
    const last = L.raise(app.hub, thread, "After all", L.APPROVE("the rest"));
    const c = L.raise(app.hub, thread, "Third", L.APPROVE("the third"));
    const b = L.raise(app.hub, thread, "Second", L.APPROVE("the second"));
    const a = L.raise(app.hub, ledger, "First", L.APPROVE("the first"));
    const WHY = "too many answers at once";
    // The first ask's answer waits for the test, then is refused; so is each take-back, at once.
    await app.run(`(() => {
      const p = __pill.the(), send = p.send.bind(p);
      p.send = (n, x, ...r) => {
        if (n.startsWith('ask.answer') && x.ask === ${J(a)}) return { id: 'x', answer: new Promise((ok) => (window.__refuse = () => ok({ ok: false, reason: ${J(WHY)} }))) };
        if (n === 'ask.take_back') return { id: 'y', answer: Promise.resolve({ ok: false, reason: 'gone' }) };
        return send(n, x, ...r);
      };
      return true;
    })()`);
    /** The open ask's own bar: its words, the room made in it, and where its filled button stands. */
    const bar = `(() => { const b = document.querySelector('.main.akv[data-ask] .akb'); return { text: b.innerText, room: b.dataset.said ?? null, pri: Math.round(${PRIMARY}.getBoundingClientRect().bottom) }; })()`;
    await L.openFromList(app, project, a);
    const empty = await app.run(bar);

    step("the first two answered, the screen on the third; the first is refused under the second's Undo");
    await L.clickAt(app, PRIMARY);
    await takes(app, b);
    await L.clickAt(app, PRIMARY);
    await takes(app, c);
    await app.until(`!!window.__refuse && ${UP}.some((x) => x.undo && x.dock === 'bar' && x.seen)`, 5_000);
    // The pointer on the line holds its time, however slow the machine.
    const over = (await app.run(UP))[0];
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: over.left + 60, y: (over.top + over.bottom) / 2 });
    await app.run(`(window.__refuse(), true)`);
    await sleep(600);
    const waits = await app.run(UP);
    assert.ok(waits.length === 1 && waits[0].undo && /Second|the second/.test(waits[0].text), `the second's Undo is never taken away by it: ${J(waits)}`);

    step("its line closed: the failure is a card in the corner that names the first's thread");
    await app.run(FOLLOW("answer"));
    await app.run(`(${TOAST}.querySelector('.u-toast-x').click(), true)`);
    await app.until(`${UP}.length === 1 && !${UP}[0].undo && ${UP}[0].seen`, 5_000);
    await sleep(700);
    const [said] = await app.run(UP);
    const frames = await app.run(`(window.__following = false, window.__seen)`);
    console.log(`  ${J({ said, places: [...new Set(frames.map(J))].length })}`);
    assert.ok(said.sub?.includes("Ledger import"), `the ask it means is told by its thread: ${J(said)}`);
    assert.deepEqual([said.dock, said.line], [null, false], J(said));
    assert.ok(inCorner({ ...said, dock: null, line: null }), J(said));
    assert.deepEqual(frames.filter((f) => !inCorner(f)), [], "in no frame anywhere else");
    const open3 = await app.run(bar);
    assert.ok(!open3.text.includes(said.text), `the third's bar says nothing of it: ${J(open3)}`);
    assert.deepEqual([open3.room, open3.pri], [null, empty.pri], "and has no room made in it");
    assert.deepEqual([await app.run(SHOWN), L.stateOf(app, c), L.stateOf(app, a)], [c, "open", "open"]);

    step("the third answered, and its Undo refused: said in the corner, and the line goes from where it is");
    await takes(app, c);
    await L.clickAt(app, PRIMARY);
    await takes(app, last);
    await app.until(`${UP}.some((x) => x.undo && x.dock === 'bar' && x.seen)`, 5_000);
    assert.equal((await app.run(UP)).length, 1, "one toast for the asks: the failure before it has gone");
    const line = (await app.run(UP))[0];
    await app.run(`(() => { window.__line = ${TOAST}; window.__went = []; const look = () => { if (!window.__line.isConnected) return; const r = window.__line.getBoundingClientRect(); window.__went.push([Math.round(r.left), window.__line.dataset.dock ?? null]); requestAnimationFrame(look); }; look(); return true; })()`);
    await app.run(FOLLOW("undo"));
    await app.run(`(${TOAST}.querySelector('.u-toast-a[data-undo]').click(), true)`);
    await app.until(`${UP}.length === 1 && !${UP}[0].undo && ${UP}[0].seen && ${UP}[0].dock === null`, 10_000);
    await sleep(700);
    const failed = (await app.run(UP))[0];
    const went = await app.run(`window.__went`);
    const card = await app.run(`(window.__following = false, window.__seen.filter((f) => f.dock === null))`);
    console.log(`  ${J({ failed, line: [...new Set(went.map(J))], card: [...new Set(card.map(J))].length })}`);
    assert.ok(failed.sub?.includes("Late asks"), J(failed));
    assert.ok(card.length > 0 && card.every(inCorner), `the card is in the corner from its first frame: ${J(card.filter((f) => !inCorner(f)).slice(0, 5))}`);
    assert.ok(went.every(([x, dock]) => dock === "bar" && x === line.left), `the line never leaves the bar: ${J([...new Set(went.map(J))])}`);
    assert.equal(await app.run(SHOWN), last);
    assert.deepEqual(L.pageErrors(app), []);
  } finally {
    await app.close();
  }
});

test("Ctrl+Z never takes back a grant whose line is under a newer one; that one closed, it does. Clear all is the corner's alone", { skip, timeout: 420_000 }, async (t) => {
  const app = await open(t);
  try {
    const { project, thread } = world(app, "Hidden");
    const plain = L.raise(app.hub, thread, "After all", L.APPROVE("the rest"));
    L.connectGithub(app.hub, project);
    const denied = await L.requestAccess(app.hub, project, "Checkout errors");
    const granted = await L.requestAccess(app.hub, project, "Release notes");
    const settled = (id) => app.until(`${SHOWN} === ${J(id)} && __pillFocus.pressSettled(${J(`ask:${id}`)}, performance.now())`, 10_000);
    /** What the project may do with GitHub's account, as the hub has it. */
    const access = () => J(L.rows(app.hub, "integration_access").filter((r) => r.integration_id === "github" && r.place?.project === project).map((r) => [r.all_profiles, r.max_capability_tier, (r.profiles ?? []).map((p) => p.max_capability_tier)]));
    const undo = async () => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90 });
    };
    const before = access();
    // One account, by name: the whole's own level is then "read_only" in the record, whatever was sent for it.
    assert.equal(before, J([[false, "read_only", ["read_only"]]]));
    await L.openFromList(app, project, granted);

    step("granted, then the next denied: one line, the denial's, with the grant's held under it");
    await L.clickAt(app, PRIMARY);
    await takes(app, denied);
    await app.until(`${UP}.some((x) => x.undo && x.dock === 'bar' && x.seen)`, 5_000);
    // The pointer on the line holds the time of both, however slow the machine: the denial is by the keys and the page.
    const onLine = async (i, x) => {
      const over = (await app.run(UP))[i];
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: over.left + x, y: (over.top + over.bottom) / 2 });
    };
    await onLine(0, 60);
    await L.waitState(app, granted, "answered");
    const given = access();
    console.log(`  ${J({ before, given })}`);
    assert.notEqual(given, before, "the grant is in the record");
    await L.key(app, "3");
    await app.until(`/Deny/.test((${PRIMARY}).textContent)`, 3_000);
    await settled(denied);
    await app.run(`(${PRIMARY}.click(), true)`);
    await app.until(`${SHOWN} === ${J(plain)}`, 5_000);
    await L.waitState(app, denied, "answered");
    await app.until(`${UP}.length === 2 && ${UP}[0].seen && !${UP}[1].seen`, 5_000);
    const two = await app.run(UP);
    assert.ok(/denied/i.test(two[0].text) && !two[0].undo && two[1].undo, J(two));

    step("Ctrl+Z: nothing");
    await undo();
    await sleep(1200);
    assert.equal(access(), given, "the grant stands");
    assert.deepEqual((await app.run(UP)).map((x) => [x.text, x.seen]), two.map((x) => [x.text, x.seen]), "and both lines are as they were");

    step("Clear all, over the line: the corner's two cards are counted, and they alone go");
    await app.run(`(__pill.toast({ id: "one", text: "Thread ID copied", duration: 600000 }), __pill.toast({ id: "two", text: "Link copied", duration: 600000 }), true)`);
    const clear = `document.querySelector('.u-toasts .u-toast-clear .u-toast-a')`;
    await app.until(`${UP}.length === 4`, 5_000);
    // Offered while the pointer is on the toasts, the line among them.
    await onLine((await app.run(UP)).findIndex((x) => x.dock && x.seen), 64);
    await app.until(`!!${clear}`, 5_000);
    assert.equal(await app.run(`${clear}.textContent.trim()`), "Clear all (2)");
    await app.run(`(${clear}.click(), true)`);
    await app.until(`${UP}.length === 2`, 5_000);
    assert.deepEqual((await app.run(UP)).map((x) => [x.text, x.seen]), two.map((x) => [x.text, x.seen]), "the lines at the ask's foot stay");

    step("the denial closed: the grant's line is back, and Ctrl+Z takes the grant back");
    await app.run(`([...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving], [data-tucked])')].find((i) => /denied/i.test(i.textContent)).querySelector('.u-toast-x').click(), true)`);
    await app.until(`${UP}.length === 1 && ${UP}[0].seen && ${UP}[0].undo && ${UP}[0].dock === 'bar'`, 5_000);
    assert.equal(access(), given);
    await undo();
    for (const end = Date.now() + 15_000; Date.now() < end && access() !== before; ) await sleep(150);
    assert.equal(access(), before, "what the project had before the grant");
    await app.until(`${UP}.length === 0`, 5_000);
    assert.equal(await app.run(SHOWN), plain);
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
    // It opened by itself: a key meant for the list as it opens answers nothing.
    await app.run(`(() => { const f = () => (${SHOWN} ? (window.__atOnce = __pillFocus.pressCounts('ask:' + ${SHOWN}, performance.now())) : requestAnimationFrame(f)); f(); return true; })()`);
    // Both are here before the Inbox is: come to with only one of them, it opens that one, and rightly stays on it.
    await app.until(`[${J(first)}, ${J(second)}].every((id) => !!__pill.the().row('ask', id))`, 20_000);
    await go({ kind: "needs" });
    await app.until(`${SHOWN} === ${J(first)} && !!document.querySelector('.app.ib-on') && !document.querySelector('.main.akn').hidden`, 20_000);
    assert.equal(await app.run(`window.__atOnce`), false, "guarded as anything that comes by itself");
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
