// Answering and dismissing never wait for the hub (Wave Instant-Client, waves/active #33256; bugs/triage #33252): the
// screen moves in the same press, and the hub's answer only undoes it. Every test holds the hub's answer back
// (`HOLD`) and reads the screen while it is held: Dismiss ask closes its window, says "Dismissed “…”" and opens the
// next ask; the open ask's Approve says "Approved “…”" with Undo and opens the next; a row's tick leaves the list with
// its toast up. Undo pressed while the answer is still on its way takes it back once it lands (the line keeps their
// order). Refused (answered meanwhile, or a value its part does not take), a fault toast says why, the ask
// opens again where the screen still is, and nothing is answered.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { statSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();
const skip = canDrive ? false : "needs CHROME and a built pill-hub";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, asThread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(asThread ? ["--as-thread-id", asThread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, said: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500) };
  }
};
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(120);
  }
};
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);

function freshProject(hub, name) {
  assert.ok(cmd(hub, "project.create", { name }).ok !== false);
  const id = rows(hub, "project").find((p) => p.name === name)?.id;
  assert.ok(id, `${name} made`);
  return id;
}
function discussion(hub, project, title) {
  assert.ok(cmd(hub, "thread.create", { project, title, harness: "claude-code" }).ok !== false);
  const id = rows(hub, "thread").find((t) => t.project === project && t.title === title)?.id;
  assert.ok(id, `${title} made`);
  return id;
}
/** An approval raised in `thread`: its id once the hub has it. `action` is what it approves ("Ship <title>"). */
function approval(hub, thread, title, action = `Ship ${title}`) {
  const out = cmd(hub, "ask.raise", { thread, title, context: "The spring launch needs a yes before Friday.", blocking: false, parts: [{ id: "go", kind: "approve", action, does: "Puts it live.", where: "prod", undo: "Roll it back." }] });
  assert.ok(out.ok !== false, J(out).slice(0, 400));
  const ask = rows(hub, "ask").find((a) => a.title === title);
  assert.ok(ask, `${title} raised`);
  return ask.id;
}

/**
 * Every command the page sends let through, but the answers to `names` held from the page until `window.__letGo()`:
 * the command is on its way (made, drawn ahead, reaching the hub) and the screen is read before its answer.
 */
const HOLD = (names) => `(() => {
  const t = __pill.the();
  if (!t.__realSend) t.__realSend = t.send.bind(t);
  const o = t.__realSend;
  window.__sent = []; window.__held = [];
  t.send = (n, a, x) => {
    window.__sent.push([n, a]);
    const s = o(n, a, x);
    if (!${J(names)}.includes(n)) return s;
    let go;
    const answer = new Promise((res, rej) => (go = () => s.answer.then(res, rej)));
    window.__held.push({ n, go });
    return { id: s.id, answer };
  };
  window.__letGo = () => { const h = window.__held.splice(0); for (const x of h) x.go(); return h.length; };
  return true;
})()`;
/**
 * Commands named `name` about `id` reach the hub with a value its part does not take (a choice for an approval): the
 * hub refuses them (`spec.takes`), and the copy, which drew them ahead, takes back what it drew.
 */
const UNFIT = (name, id) => `(() => {
  const real = Worker.prototype.postMessage;
  window.__unbreak = () => (Worker.prototype.postMessage = real);
  Worker.prototype.postMessage = function (m, ...rest) {
    try { const j = JSON.stringify(m); if (j && j.includes(${J(`"${name}"`)}) && j.includes(${J(id)})) m = JSON.parse(j.split('"value":{"kind":"yes"}').join('"value":{"kind":"chosen","options":["zzz"]}')); } catch {}
    return real.call(this, m, ...rest);
  };
  return true;
})()`;
const held = (app) => app.run(`window.__held.length`);
/** Commands named `name` naming `id` reach the hub naming one it does not have (`swap`): it refuses them. */
const MISROUTE = (name, id, swap) => `(() => {
  const real = Worker.prototype.postMessage;
  window.__unroute = () => (Worker.prototype.postMessage = real);
  Worker.prototype.postMessage = function (m, ...rest) {
    try { const j = JSON.stringify(m); if (j && j.includes(${J(`"${name}"`)}) && j.includes(${J(id)})) m = JSON.parse(j.split(${J(id)}).join(${J(swap)})); } catch {}
    return real.call(this, m, ...rest);
  };
  return true;
})()`;

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const li = (id) => `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${id}"]`)})`;
const openGroups = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;
const TOAST = `document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving])')`;
const toastText = `(${TOAST}?.querySelector('.u-toast-t')?.textContent ?? '').trim()`;
const DIALOG = `document.querySelector('.akd')`;
const dialogOpen = `(() => { const d = ${DIALOG}; return !!d && !!d.querySelector('.akd-keep') && d.getBoundingClientRect().height > 0; })()`;
const ITEM = `[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Dismiss ask')`;
const pressable = (app, key) => app.until(`__pillFocus.pressCounts(${J(key)}, performance.now())`, 10_000);
const centre = (el) => `(() => { const e = ${el}; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.left + Math.min(40, r.width / 2), r.top + r.height / 2]; })()`;
async function click(app, [x, y]) {
  const at = Date.now() / 1000;
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, timestamp: at });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1, timestamp: at });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1, timestamp: at + 0.008 });
}
const pageErrors = (app) => app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::/i.test(s.text));

/** Opens `first` from the Inbox's list, so its answer or dismissal moves on to the next in the list's order. */
async function openFromList(app, project, first) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`!!${li(first)}`, 20_000);
  await app.run(openGroups);
  await click(app, await app.run(centre(`${li(first)}.querySelector(':scope > button.ar')`)));
  await app.until(`!!${view(first)}?.querySelector('.akb .btn.pri') && __pillFocus.openedFromList() === ${J(first)}`, 20_000);
  await pressable(app, `ask:${first}`);
}
/** More, then Dismiss ask. `byKey`: More opened from the keyboard, as it is reached while the last ask's toast stands over
 *  the title's row in the corner (as test/ask-dismiss.test.mjs does); it says so, and fails once it is no longer under it. */
async function askToDismiss(app, id, { byKey = false } = {}) {
  await app.until(`!!${view(id)}?.querySelector('.akd-more')`, 20_000);
  await app.until(`!!document.activeElement?.closest?.('.main.akv')`, 10_000);
  if (byKey) {
    const under = await app.run(`(() => { const m = ${view(id)}.querySelector('.akd-more').getBoundingClientRect(), t = ${TOAST}?.querySelector('.u-toast-card')?.getBoundingClientRect(); return { more: [m.left, m.top, m.right, m.bottom], toast: t && [t.left, t.top, t.right, t.bottom], over: !!t && t.left < m.right && m.left < t.right && t.top < m.bottom && m.top < t.bottom }; })()`);
    assert.ok(under.over, `More under the last ask's toast: ${J(under)}`);
    await app.run(`(${view(id)}.querySelector('.akd-more').focus(), true)`);
    const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", ...enter });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
  } else await click(app, await app.run(centre(`${view(id)}.querySelector('.akd-more')`)));
  await app.until(`!!${ITEM}`, 10_000);
  await click(app, await app.run(centre(ITEM)));
  await app.until(dialogOpen, 10_000);
}

test("Dismiss ask: the window closes, the toast says so and the next ask opens before the hub answers; refused, a fault toast says why", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant dismiss");
    const thread = discussion(app.hub, project, "Launch (instant dismiss)");
    // Newest first: the one raised last is listed first.
    const third = approval(app.hub, thread, "Release C");
    const second = approval(app.hub, thread, "Release B");
    const first = approval(app.hub, thread, "Release A");
    await openFromList(app, project, first);
    await app.run(HOLD(["ask.withdraw"]));

    step("dismissed with its answer held: closed, said and moved on at once");
    await askToDismiss(app, first);
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen} && ${toastText}.startsWith('Dismissed “') && !!${view(second)}`, 5_000);
    assert.equal(await held(app), 1, "all of it before the hub answered");
    assert.deepEqual(await app.run(`window.__sent.filter(([n]) => n.startsWith('ask.')).map(([n, a]) => [n, a.ask])`), [["ask.withdraw", first]]);
    await app.run(`window.__letGo()`);
    await waitFor("withdrawn", () => askRow(app.hub, first)?.state === "withdrawn");
    assert.equal(await app.run(`${toastText}.startsWith('Dismissed “')`), true, "taken: nothing more to say");

    step("answered elsewhere meanwhile: moved on at once, then the hub's refusal is said as a fault");
    await pressable(app, `ask:${second}`);
    await askToDismiss(app, second, { byKey: true });
    assert.ok(cmd(app.hub, "ask.answer", { ask: second, part: "go", value: { kind: "yes" } }).ok !== false);
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen} && ${toastText}.startsWith('Dismissed “')`, 5_000);
    assert.equal(await held(app), 1);
    await app.run(`window.__letGo()`);
    await app.until(`${toastText} === 'This was already answered.'`, 15_000);
    assert.equal(await app.run(`!!${TOAST}.querySelector('.u-toast-a[data-undo]')`), false, "a fault, never an Undo");
    assert.equal(askRow(app.hub, second).state, "answered", "the first answer stands");
    assert.equal(askRow(app.hub, third).state, "open");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("Approve on the open ask: the toast and the next ask before the hub answers; Undo while it is on its way takes it back", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant answer");
    const thread = discussion(app.hub, project, "Launch (instant answer)");
    const second = approval(app.hub, thread, "Deploy B");
    const first = approval(app.hub, thread, "Deploy A");
    await openFromList(app, project, first);
    await app.run(HOLD(["ask.answer", "ask.answer_many"]));

    step("Approve, its answer held: Approved with Undo, and the next ask, at once");
    await click(app, await app.run(centre(`${view(first)}.querySelector('.akb .btn.pri')`)));
    await app.until(`${toastText}.startsWith('Approved “') && !!${TOAST}.querySelector('.u-toast-a[data-undo]') && !!${view(second)}`, 5_000);
    assert.equal(await held(app), 1, "before the hub answered");

    step("Undo while the answer is on its way: taken back once it lands, and the ask opens again");
    await app.run(`${TOAST}.querySelector('.u-toast-a[data-undo]').click()`);
    await sleep(150);
    await app.run(`window.__letGo()`);
    await waitFor("answered, then taken back", () => askRow(app.hub, first)?.state === "open" && !(askRow(app.hub, first).parts ?? []).some((p) => p.answer));
    await app.until(`!!${view(first)}`, 15_000);
    const sent = await app.run(`window.__sent.filter(([n]) => n.startsWith('ask.')).map(([n]) => n)`);
    assert.deepEqual(sent, ["ask.answer", "ask.take_back"], "the take-back after the answer, never waiting for it");
    assert.notEqual(await app.run(toastText), "Couldn't undo that answer.", "no failed Undo");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("Approve refused by the hub: the next ask at once, then the ask opens again and says why itself, in no toast, and nothing is answered", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant refusal");
    const thread = discussion(app.hub, project, "Launch (instant refusal)");
    const second = approval(app.hub, thread, "Rollout B");
    const first = approval(app.hub, thread, "Rollout A");
    await openFromList(app, project, first);
    await app.run(HOLD(["ask.answer"]));
    await app.run(UNFIT("ask.answer", first));

    await click(app, await app.run(centre(`${view(first)}.querySelector('.akb .btn.pri')`)));
    await app.until(`${toastText}.startsWith('Approved “') && !!${view(second)}`, 5_000);
    assert.equal(await held(app), 1, "moved on before the hub answered");
    const before = await app.run(`performance.now()`);
    await app.run(`window.__letGo()`);
    await app.until(`!${toastText}.startsWith('Approved')`, 15_000);
    assert.equal(await app.run(`!!${TOAST}?.querySelector('.u-toast-a[data-undo]')`), false, "the Undo for what was refused is gone");
    await app.until(`!!${view(first)}?.querySelector('.akb .ask-err')`, 15_000);
    assert.equal(await app.run(`!!${TOAST}`), false, "its bar says why: no toast says it again over its header");
    // P2-1: it came back under the pointer, not by the member's hand: a press right as it lands does not count.
    const key = J(`ask:${first}`);
    const guard = await app.run(`(() => { const p = __pillFocus.placed.get(${key}); if (p === undefined) return null; return { since: p === Infinity || p >= ${before}, held: !__pillFocus.pressCounts(${key}, p === Infinity ? performance.now() : p - 1), after: p !== Infinity && __pillFocus.pressCounts(${key}, p) }; })()`);
    assert.ok(guard?.since && guard.held, `the reopened ask waits before a press counts: ${J(guard)}`);
    await pressable(app, `ask:${first}`);
    assert.equal(askRow(app.hub, first).state, "open", "nothing answered");
    await app.run(`window.__unbreak()`);
  } finally {
    await app.close();
  }
});

test("a row's tick: the row leaves and the toast is up before the hub answers; refused, the toast goes and the ask opens", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant ticks");
    const thread = discussion(app.hub, project, "Launch (instant ticks)");
    const two = approval(app.hub, thread, "Publish two");
    const one = approval(app.hub, thread, "Publish one");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${li(one)} && !!${li(two)}`, 20_000);
    await app.run(openGroups);
    await app.run(HOLD(["ask.answer_many"]));

    step("ticked, its answer held: gone from the list, Approved with Undo");
    await pressable(app, `row:${one}`);
    await app.run(`${li(one)}.querySelector(':scope > .apr').click()`);
    await app.until(`!${li(one)} && ${toastText}.startsWith('Approved “') && !!${TOAST}.querySelector('.u-toast-a[data-undo]')`, 5_000);
    assert.equal(await held(app), 1, "before the hub answered");
    await app.run(`window.__letGo()`);
    await waitFor("one answered", () => askRow(app.hub, one)?.state === "answered");

    step("refused: the toast for it goes, and the ask opens with why");
    // A tick of its own, not one joining the run of the one before.
    await app.run(`__pillFocus.dropToast(); true`);
    await app.run(UNFIT("ask.answer_many", two));
    await sleep(500);
    await pressable(app, `row:${two}`);
    // Only the page's answer is held: the copy hears the refusal at once and puts the row back, often within one look of
    // `until`. So the page itself notes the moment the row is gone with its toast up.
    await app.run(`(() => {
      window.__left = false;
      const look = () => { if (!${li(two)} && ${toastText}.includes('Publish two')) { window.__left = true; seen.disconnect(); } };
      const seen = new MutationObserver(look);
      seen.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
      ${li(two)}.querySelector(':scope > .apr').click();
      look();
      return true;
    })()`);
    await app.until(`window.__left`, 5_000);
    await app.run(`window.__letGo()`);
    await app.until(`!!${view(two)}`, 15_000);
    assert.equal(await app.run(`${toastText}.includes('Publish two') && !!${TOAST}?.querySelector('.u-toast-a[data-undo]')`), false, "no Undo for what the hub refused");
    assert.equal(askRow(app.hub, two).state, "open", "nothing answered");
    await app.run(`window.__unbreak()`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a row's tick on an ask the record answers part by part waits for the hub: no Undo before its parts are taken (P1-1)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant deleting");
    const thread = discussion(app.hub, project, "Cleanup (instant deleting)");
    const del = approval(app.hub, thread, "Old bucket", "Delete the old bucket");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${li(del)}`, 20_000);
    await app.run(openGroups);
    await app.run(HOLD(["ask.answer_many", "ask.answer"]));
    await pressable(app, `row:${del}`);
    await app.run(`${li(del)}.querySelector(':scope > .apr').click()`);
    await sleep(600);
    assert.equal(await app.run(`!!${TOAST}?.querySelector('.u-toast-a[data-undo]')`), false, "no Undo while the batch's answer is on its way");
    assert.deepEqual(await app.run(`window.__sent.filter(([n]) => n.startsWith('ask.')).map(([n]) => n)`), ["ask.answer_many"], "the batch alone, no part answered yet");
    await app.run(`window.__letGo()`);
    // The hub left it for part by part: its part goes now, held in turn, then let go.
    await app.until(`window.__held.length > 0`, 15_000);
    await app.run(`window.__letGo()`);
    await waitFor("answered", () => askRow(app.hub, del)?.state === "answered");
    await app.until(`!!${TOAST}?.querySelector('.u-toast-a[data-undo]')`, 15_000);
    step("Undo now: every answer it takes back has reached the hub, so it is taken back");
    await app.run(`${TOAST}.querySelector('.u-toast-a[data-undo]').click()`);
    await waitFor("open again", () => askRow(app.hub, del)?.state === "open");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("Undo pressed while an answer is on its way, the answer then refused: one fault about the answer, never a failed Undo", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant undo refused");
    const thread = discussion(app.hub, project, "Launch (undo refused)");
    const second = approval(app.hub, thread, "Gate B");
    const first = approval(app.hub, thread, "Gate A");
    await openFromList(app, project, first);
    await app.run(HOLD(["ask.answer"]));
    await app.run(UNFIT("ask.answer", first));
    await click(app, await app.run(centre(`${view(first)}.querySelector('.akb .btn.pri')`)));
    await app.until(`${toastText}.startsWith('Approved “') && !!${TOAST}.querySelector('.u-toast-a[data-undo]') && !!${view(second)}`, 5_000);
    await app.run(`${TOAST}.querySelector('.u-toast-a[data-undo]').click()`);
    await sleep(150);
    await app.run(`window.__letGo()`);
    await sleep(2500);
    const said = await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-t')].map((t) => t.textContent.trim())`);
    assert.ok(!said.some((t) => /undo|taken back/i.test(t)), `no failed Undo said: ${J(said)}`);
    assert.equal(askRow(app.hub, first).state, "open", "nothing answered");
    await app.run(`window.__unbreak()`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a dismissal the hub refuses while the ask stays open: a fault says so, and Dismiss opens again with the note", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant dismiss refused");
    const thread = discussion(app.hub, project, "Launch (dismiss refused)");
    const id = approval(app.hub, thread, "Gate kept");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`!!${view(id)}?.querySelector('.akb .btn.pri')`, 20_000);
    await app.run(MISROUTE("ask.withdraw", id, "ask_00000000000000000000000000"));
    await askToDismiss(app, id);
    await app.run(`(() => { const t = ${DIALOG}.querySelector('textarea'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Handled in the standup.'); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen}`, 5_000);
    await app.until(`${toastText} === 'The ask was not dismissed. Check the connection and try again.'`, 15_000);
    assert.equal(askRow(app.hub, id).state, "open");
    await app.run(`window.__unroute()`);
    // The fault said, its toast taken down: nothing lies over the ask's head row when More is pressed again.
    await app.run(`__pillFocus.dropToast(); true`);
    await app.until(`!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving])')`, 5_000);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`!!${view(id)}?.querySelector('.akb .btn.pri')`, 20_000);
    await sleep(500);
    await askToDismiss(app, id);
    assert.equal(await app.run(`${DIALOG}.querySelector('textarea').value`), "Handled in the standup.", "the note kept for the next Dismiss");
  } finally {
    await app.close();
  }
});

test("a notice comment refused after another notice was opened: kept for its own notice, never put in the other's field (P2-2)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, width: 1200, signal: t.signal });
  const typeIn = (text) => `(() => { const f = document.querySelector('.u-sheet :is(.nc-input, .nc-line textarea)'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(f, ${J(text)}); f.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
  const COMMENT = `[...document.querySelectorAll('.u-sheet button')].find((b) => b.textContent.trim() === 'Comment')`;
  // A hub that offers the reply line (`asks_notices_ux_v2`): it is there from the start, with no Comment to press.
  const LINE = `document.querySelector('.u-sheet .nc-line textarea')`;
  const FIELD = `document.querySelector('.u-sheet :is(.nc-input, .nc-line textarea)')`;
  const write = async () => {
    await app.until(`!!${COMMENT} || !!${LINE}`, 10_000);
    await app.run(`${COMMENT}?.click()`);
    await app.until(`!!${FIELD}`, 5_000);
  };
  const SEND = `[...document.querySelectorAll('.u-sheet .nc-box button')].find((b) => /^Send/.test(b.textContent.trim() || b.getAttribute('aria-label') || ''))`;
  const face = (n) => `document.querySelector(${J(`.akno-face[data-notice="${n}"], button[data-notice="${n}"]`)})`;
  const escape = async () => {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  };
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant notices");
    const thread = discussion(app.hub, project, "Weekly numbers (instant)");
    const post = (text, key) => {
      const out = cmd(app.hub, "notice.post", { text, key, thread, project }, thread);
      return J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.text === text)?.id;
    };
    const a = post("Numbers for week A\n\nRevenue is up.", "instant-a");
    const b = post("Numbers for week B\n\nRevenue is flat.", "instant-b");
    assert.ok(a && b, "both notices posted");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${face(a)} && !!${face(b)}`, 30_000);

    step("comment on A, its answer held and refused; B opened meanwhile");
    await app.run(`${face(a)}.click()`);
    await write();
    await app.run(typeIn("Split A by region."));
    await app.run(HOLD(["thread.send"]));
    await app.run(MISROUTE("thread.send", thread, "thr_00000000000000000000000000"));
    await app.run(`${SEND}.click()`);
    await app.until(`!document.querySelector('.nc-box:not(.nc-line)') && !${FIELD}?.value`, 5_000);
    await escape();
    await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 10_000);
    await app.run(`${face(b)}.click()`);
    await app.until(`!!${COMMENT} || !!${LINE}`, 10_000);
    await app.run(`window.__letGo()`);
    await app.until(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-t')].some((t) => t.textContent.trim() === 'Comment not sent')`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.nc-box:not(.nc-line)')`), false, "B's field is not opened with A's words");
    await write();
    assert.deepEqual(await app.run(`({ words: ${FIELD}.value, error: !!document.querySelector('.u-sheet .nc-error') })`), { words: "", error: false }, "B's field starts empty, nothing said under it");
    await escape();

    step("back on A: its Comment opens with the refused words and why");
    await escape();
    await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 10_000);
    await app.run(`window.__unroute()`);
    await app.run(`${face(a)}.click()`);
    await write();
    assert.equal(await app.run(`${FIELD}.value`), "Split A by region.", "never lost");
    assert.equal(await app.run(`!!document.querySelector('.u-sheet .nc-error')`), true, "why is said");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

// Review 2 residuals (waves/active #39948, R1-R3): a note on an ask's page that the hub refuses once its box has gone
// (the member moved on) keeps its words: the toast says "Note not added" with View back to the ask, and the page's
// box opens again with them there. Two refused on one page are both kept, the first opened first, the second once
// the first's box is done. An earlier version on screen never opens one (its anchor is on the newest), nor uses it up:
// back on the newest, it opens; pressed while a box is open and another is kept, that one stays kept too (m1).
test("page notes refused after the screen moved on: kept with View, opened again in turn, never on an earlier version", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
  const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
  const press = (scope, sel, text) => `[...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant page notes");
    const thread = discussion(app.hub, project, "Launch plan (instant notes)");
    const page = madeId(cmd(app.hub, "page.create", { project, title: "launch-plan.md", kind: "markdown", content: "# Launch plan\n\nWe ship in the spring.\n\nThe budget is set in March.\n\nThe team is five." }));
    assert.ok(page, "the page");
    assert.ok(cmd(app.hub, "page.add_version", { page, content: "# Launch plan\n\nWe ship in April.\n\nThe budget is set in March.\n\nThe team is five." }).ok !== false, "version 2");
    assert.ok(cmd(app.hub, "ask.raise", { thread, title: "Read the launch plan", context: "Before it goes to the team.", blocking: false, parts: [{ kind: "page", page }] }).ok !== false);
    const ask = rows(app.hub, "ask").find((a) => a.title === "Read the launch plan")?.id;
    assert.ok(ask, "raised");
    const pg = `${view(ask)}?.querySelector('.pgr')`;
    const box = `${pg}?.querySelector('.cmb textarea')`;
    const open = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`${pg}?.querySelector('.pgr-b')?.textContent.trim() === 'v2' && (${pg}.querySelector('.pgc')?.textContent ?? '').includes('April')`, 20_000);
    };
    /** A note on the `n`th paragraph with `words`, sent (its answer held). */
    const note = async (n, words) => {
      await app.run(`${pg}.querySelectorAll('.rvpg p')[${n}].click()`);
      await app.until(`!!${box}`, 10_000);
      await app.run(typeInto(box, words));
      await app.run(press(`${pg}.querySelector('.cmb')`, "button", "Add note"));
      await app.until(`!${box}`, 5_000);
    };
    const notAdded = `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((t) => t.querySelector('.u-toast-t')?.textContent.trim() === 'Note not added')`;

    step("three notes, their answers held and refused once the ask's screen has gone");
    await open();
    await app.run(press(`${pg}.querySelector('.pgr-a')`, "button", "Add notes"));
    await app.until(`${pg}.querySelector('.rvpg')?.classList.contains('on')`, 10_000);
    await app.run(HOLD(["note.add"]));
    await app.run(MISROUTE("note.add", page, "pag_00000000000000000000000000"));
    await note(0, "Say which week.");
    await note(1, "Name the budget's owner.");
    await note(2, "Is five enough?");
    assert.equal(await held(app), 3, "all three on their way");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!${view(ask)}`, 10_000);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded}.length > 0`, 15_000);
    const said = await app.run(`${notAdded}.map((t) => ({ sub: t.querySelector('.u-toast-s')?.textContent ?? '', view: [...t.querySelectorAll('.u-toast-a')].some((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View') }))`);
    assert.ok(said.every((t) => t.view), `"Note not added" offers View back to the ask: ${J(said)}`);
    assert.ok(said.some((t) => /Say which week\.|Name the budget/.test(t.sub)), `the note's words are said: ${J(said)}`);

    step("View: the ask again, the first note's box open with its words and why");
    await app.run(`[...${notAdded}.at(-1).querySelectorAll('.u-toast-a')].find((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View').click()`);
    await app.until(`${box}?.value === 'Say which week.'`, 20_000);
    assert.equal(await app.run(`!!${pg}.querySelector('.ask-err')`), true, "why is said under it");

    step("its box done, the second opens with its own words: never overwritten");
    await app.run(press(`${pg}.querySelector('.cmb')`, "button", "Cancel"));
    await app.until(`${box}?.value === "Name the budget's owner."`, 10_000);

    step("Version 1 pressed with the second's box open and the third kept: no box there; back on Version 2, the third opens");
    await app.run(press(`${pg}.querySelector('.pgr-vs')`, "button", "Version 1"));
    await app.until(`${pg}.querySelector('.pgr-b')?.textContent.trim() === 'v1' && (${pg}.querySelector('.pgc')?.textContent ?? '').includes('spring')`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${box}`), false, "an earlier version chosen never opens the next kept note's box");
    await app.run(press(`${pg}.querySelector('.pgr-vs')`, "button", "Version 2"));
    await app.until(`${box}?.value === 'Is five enough?'`, 15_000);
    assert.equal(await app.run(`${pg}.querySelector('.pgr-b')?.textContent.trim()`), "v2");
    await app.run(press(`${pg}.querySelector('.cmb')`, "button", "Cancel"));
    await sleep(300);
    assert.equal(await app.run(`!!${box}`), false, "nothing more kept");

    step("refused while Version 1 is read: kept, not opened there; back on Version 2, opened");
    await note(2, "Who are the five?");
    await app.run(press(`${pg}.querySelector('.pgr-vs')`, "button", "Version 1"));
    await app.until(`${pg}.querySelector('.pgr-b')?.textContent.trim() === 'v1' && (${pg}.querySelector('.pgc')?.textContent ?? '').includes('spring')`, 15_000);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded}.some((t) => (t.querySelector('.u-toast-s')?.textContent ?? '').includes('Who are the five?')) && !!${pg}.querySelector('.ask-err')`, 15_000);
    await sleep(400);
    assert.equal(await app.run(`!!${box}`), false, "an earlier version never opens a note's box");
    await app.run(press(`${pg}.querySelector('.pgr-vs')`, "button", "Version 2"));
    await app.until(`${box}?.value === 'Who are the five?'`, 15_000);
    assert.equal(await app.run(`${pg}.querySelector('.pgr-b')?.textContent.trim()`), "v2");
    await app.run(`window.__unroute()`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

// Instant-Client minors (waves/active #46184, m2): a note refused once its ask's screen has gone, while another ask's
// view of the same page is up and free, is left kept: that view never opens it (nor takes the focus), and the toast's
// View opens it on its own ask. Kept while a view of its own ask stays free, it opens there at once. (A view that comes
// free afterwards, drawn anew or its box done, opens the first kept whichever ask it was written for: PageReview.tsx.)
test("a page note refused while another ask's view of its page is up and free: left kept while that view stays free, opened on its own ask", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ hover: true, signal: t.signal });
  const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
  const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
  const press = (scope, sel, text) => `[...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;
  try {
    await app.listen();
    const project = freshProject(app.hub, "Instant page notes across asks");
    const thread = discussion(app.hub, project, "Launch plan (two asks)");
    const page = madeId(cmd(app.hub, "page.create", { project, title: "launch-plan.md", kind: "markdown", content: "# Launch plan\n\nWe ship in the spring.\n\nThe budget is set in March.\n\nThe team is five." }));
    assert.ok(page, "the page");
    assert.ok(cmd(app.hub, "page.add_version", { page, content: "# Launch plan\n\nWe ship in April.\n\nThe budget is set in March.\n\nThe team is five." }).ok !== false, "version 2");
    const raise = (title) => {
      assert.ok(cmd(app.hub, "ask.raise", { thread, title, context: "Before it goes to the team.", blocking: false, parts: [{ kind: "page", page }] }).ok !== false);
      const id = rows(app.hub, "ask").find((a) => a.title === title)?.id;
      assert.ok(id, `${title} raised`);
      return id;
    };
    const x = raise("Read the launch plan (X)");
    const y = raise("Read the launch plan (Y)");
    const pg = (ask) => `${view(ask)}?.querySelector('.pgr')`;
    const box = (ask) => `${pg(ask)}?.querySelector('.cmb textarea')`;
    const open = async (ask) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      await app.until(`${pg(ask)}?.querySelector('.pgr-b')?.textContent.trim() === 'v2' && (${pg(ask)}.querySelector('.pgc')?.textContent ?? '').includes('April')`, 20_000);
    };
    /** A note in `ask`'s view on the `n`th paragraph with `words`, sent (its answer held). */
    const note = async (ask, n, words) => {
      await app.run(`${pg(ask)}.querySelectorAll('.rvpg p')[${n}].click()`);
      await app.until(`!!${box(ask)}`, 10_000);
      await app.run(typeInto(box(ask), words));
      await app.run(press(`${pg(ask)}.querySelector('.cmb')`, "button", "Add note"));
      await app.until(`!${box(ask)}`, 5_000);
    };
    const notAdded = (words) => `[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].filter((t) => t.querySelector('.u-toast-t')?.textContent.trim() === 'Note not added' && (t.querySelector('.u-toast-s')?.textContent ?? '').includes(${J(words)}))`;

    step("a note in X, its answer held; Y's view of the same page up and free as it is refused");
    await open(x);
    await app.run(press(`${pg(x)}.querySelector('.pgr-a')`, "button", "Add notes"));
    await app.until(`${pg(x)}.querySelector('.rvpg')?.classList.contains('on')`, 10_000);
    await app.run(HOLD(["note.add"]));
    await app.run(MISROUTE("note.add", page, "pag_00000000000000000000000000"));
    await note(x, 0, "Say which week.");
    assert.equal(await held(app), 1, "on its way");
    await open(y);
    assert.equal(await app.run(`!!${view(x)}`), false, "X's view is gone");
    // Y's view is where notes go (`canNote`: its ask open, `live`), so it is free as the note is refused, not barred.
    assert.equal(
      await app.run(`[...${pg(y)}.querySelectorAll('.pgr-a button')].some((b) => b.textContent.trim() === 'Add notes')`),
      true,
      "Y's view offers Add notes",
    );
    await sleep(400);
    await app.run(`window.__letGo()`);
    await app.until(`${notAdded("Say which week.")}.length > 0`, 15_000);
    await sleep(400);
    assert.deepEqual(
      await app.run(`({ box: !!${box(y)}, why: !!${pg(y)}.querySelector('.ask-err'), focus: !!document.activeElement?.closest?.('.cmb') })`),
      { box: false, why: false, focus: false },
      "Y's view never opens X's note, says nothing under its page, nor takes the focus",
    );

    step("View: X opens with the note's words and why");
    await app.run(`[...${notAdded("Say which week.")}.at(-1).querySelectorAll('.u-toast-a')].find((b) => (b.querySelector('.u-toast-a-full')?.textContent ?? b.textContent).trim() === 'View').click()`);
    await app.until(`${box(x)}?.value === 'Say which week.'`, 20_000);
    assert.equal(await app.run(`!!${pg(x)}.querySelector('.ask-err')`), true, "why is said under it");
    await app.run(press(`${pg(x)}.querySelector('.cmb')`, "button", "Cancel"));
    await sleep(300);
    assert.equal(await app.run(`!!${box(x)}`), false, "nothing more kept");

    step("same ask: a note in X refused once X's screen has gone, X drawn again and free: it opens there at once");
    await note(x, 1, "Name the budget's owner.");
    await open(y);
    await open(x);
    await sleep(400);
    assert.equal(await app.run(`!!${box(x)}`), false, "nothing kept yet");
    await app.run(`window.__letGo()`);
    await app.until(`${box(x)}?.value === "Name the budget's owner."`, 15_000);
    assert.equal(await app.run(`!!${pg(x)}.querySelector('.ask-err')`), true, "why is said under it");
    await app.run(`window.__unroute()`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});
