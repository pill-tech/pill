// One ask expanded (waves/active #75715; `asks/askExpand.ts`, `App.tsx`, `asks/AskView.tsx`, `asks/AskCard.tsx`): the ask
// alone in the full column with a Quick review's keys, and none of its queue.
//
// - The pure rules: the state, the keys' reading with `single` (nothing steps), Expand from a card marked only as the
//   move is made, a Quick review started ending it.
// - The stylesheet: tokens alone, the hints and the keycaps where a Quick review's are, 44px on a finger, still under
//   reduced motion.
// - The page: beside the Inbox and back with nothing lost (the same view, a pick, a comment, the list's scroll); an
//   answer, a snooze and a dismissal back to the list, never on into another ask; from a thread's card and back to it,
//   answered in between; on a finger 44px and no keys; an access request the same; ended by a Quick review and by
//   leaving.
// - Home's own Inbox (`#/inbox/home`) kept all the way: the ask opened, expanded, put back, expanded again and closed.
// - A picked Recommended option: its keycap and its chip one tone, read at AA, in Dark and in Light, as in a Quick review.
// - An access request's answer bar docked on the pane's foot, as an ask's; another project's row written draws none of its
//   answers again, and the one under the keyboard keeps the focus.
// - One way out per view, its trail, however it was expanded; Show beside Inbox where there is room for both; Snooze in the
//   title's row, the title at one height beside the list and expanded, and the hints dropped whole beside the sync's words.
// - The keys after an option is clicked with the mouse, here and in a Quick review; S while an answer settles does
//   nothing, and one Escape still leaves.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { openApp, openAppWithRoom } from "./browser.mjs";
import { aboveIn, upFrom } from "./crumbs-up.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { hubPid } from "./hub-pid.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const J = JSON.stringify;
const live = !!process.env.CHROME && existsSync(HUB);
const skip = !live && "needs CHROME and a built pill-hub";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

// ---- The pure rules -------------------------------------------------------------------------------------------------

globalThis.__axGone = [];
globalThis.__axHeld = false;
const [X, RQ, OA] = await loadMany(["asks/askExpand", "asks/reviewQueue", "asks/openAsk"], {
  "../route": "const place = () => ({ project: 'p1', screen: { kind: 'thread', id: 't1' } }); const go = (p, o) => { globalThis.__axGone.push([p, o]); if (!globalThis.__axHeld) o?.taken?.(); }; const goBack = () => {}; const previousPlace = () => null; const hashOf = (p) => JSON.stringify(p);",
});
const { flush } = await import("solid-js");
const now = () => (flush(), [X.expandedAskId(), X.expandedFromSplit()]);

test("the state: one ask at a time, where it came from, and none", () => {
  assert.deepEqual(now(), [null, false]);
  X.expandAsk("a", { fromSplit: true });
  assert.deepEqual(now(), ["a", true]);
  assert.deepEqual([X.isAskExpanded("a"), X.isAskExpanded("b"), X.isAskExpanded(null)], [true, false, false]);
  X.expandAsk("b", { fromSplit: false });
  assert.deepEqual(now(), ["b", false]);
  X.collapseExpandedAsk();
  assert.deepEqual(now(), [null, false]);
  assert.equal(X.isAskExpanded(undefined), false, "none is never one with no id");
});

test("the keys on one ask: nothing steps; the rest as in a Quick review, every guard kept", () => {
  const k = (key, more = {}) => RQ.classifyReviewQueueKey({ key, answerable: true, snoozable: true, single: true, ...more });
  for (const key of ["ArrowLeft", "ArrowRight", "j", "k", "J", "K"]) assert.equal(k(key), null, `${key} steps nowhere`);
  for (let n = 1; n <= 9; n++) assert.deepEqual(k(String(n)), { do: "option", n });
  assert.deepEqual([k("Enter"), k("s"), k("n"), k("Escape")], [{ do: "primary" }, { do: "snooze" }, { do: "note" }, { do: "exit" }]);
  for (const more of [{ meta: true }, { ctrl: true }, { alt: true }, { defaultPrevented: true }, { editable: true }, { popup: true }, { live: true }, { modal: true }]) {
    for (const key of ["1", "Enter", "s", "n", "Escape"]) assert.equal(k(key, more), null, `${key} with ${J(more)}`);
  }
  for (const key of ["1", "Enter"]) assert.equal(k(key, { control: true }), null, `${key} on a control`);
  for (const key of ["1", "Enter", "n"]) assert.equal(k(key, { answerable: false }), null, `${key} on an ask only read`);
  assert.equal(k("s", { snoozable: false }), null);
  assert.deepEqual(RQ.classifyReviewQueueKey({ key: "ArrowRight", answerable: true, snoozable: true }), { do: "step", by: 1 }, "a Quick review still steps");
});

test("an ask's option is no control of its own: clicked, it keeps the ask's keys; any other field, radio or checkbox its own", () => {
  assert.ok(RQ.RQ_CONTROLS.includes("input:not(.aop-o > input)"));
  assert.ok(RQ.RQ_ARROWS.includes('input[type="radio"]'), "a radio's arrows stay its own");
  const input = (more = {}) => ({ disabled: false, closest: () => ({ getClientRects: () => (more.drawn === false ? [] : [{}]) }), ...more });
  const [a, b] = [input(), input()];
  assert.deepEqual(RQ.rqOptionInputs({ querySelectorAll: () => [a, input({ disabled: true }), input({ drawn: false }), b] }), [a, b], "1 to 9 pick from those drawn and not held");
  assert.deepEqual(RQ.rqOptionInputs(null), []);
});

test("from a card: expanded as the move is made, never while a leave guard holds it; a Quick review started ends it", () => {
  X.collapseExpandedAsk();
  globalThis.__axHeld = true;
  OA.openAskExpanded("a");
  assert.deepEqual(now(), [null, false], "held by a guard: nothing marked");
  globalThis.__axHeld = false;
  OA.openAskExpanded("a");
  assert.deepEqual(now(), ["a", false]);
  assert.deepEqual(globalThis.__axGone.at(-1)[0], { project: "p1", screen: { kind: "needs", ask: "a" } });
  assert.equal(globalThis.__axGone.at(-1)[1].via, "jump", "Back goes to the thread");
  assert.equal(RQ.startReviewQueue("p1", []), false);
  assert.deepEqual(now(), ["a", false], "none started: nothing ends");
  assert.equal(RQ.startReviewQueue("p1", ["a", "b"]), true);
  assert.deepEqual(now(), [null, false]);
  RQ.exitReviewQueue();
});

test("ask-expand.css: tokens alone, hints and keycaps on a mouse's wide pane, 44px on a finger, still under reduced motion", () => {
  const css = readFileSync(resolve(SRC, "asks/ask-expand.css"), "utf8");
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
  assert.ok(!/#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(|orange|signal/i.test(rules), "no colour of its own");
  assert.ok(!css.includes("\u00b7") && !rules.includes(":" + "dir("));
  assert.ok(!/box-shadow|outline/.test(rules), "flat");
  const fine = rules.match(/@media \(hover:hover\) and \(pointer:fine\)\{\s*@container akv-pane \(min-width:593px\)\{[\s\S]*?\n\}/)?.[0] ?? "";
  assert.ok(fine.includes(">.akv-nav>.akv-end>.rq-kh{display:flex;flex-wrap:wrap") && fine.includes("font:var(--u-t-small)"));
  // The row's end is every open ask's, a Quick review's too: its place, its keys, and the room what stands before it keeps.
  const both = ".bd .main.akv[data-keys]>.akv-nav>";
  for (const r of [".akv-end{display:none}", ".sy-st,", ".scp-at>.scp{margin-inline-end:0}"]) assert.ok(rules.replace(fine, "").includes(both + r), r);
  for (const r of [".akv-end{display:flex;flex-shrink:99999}", ".sy-st,", ".scp-at>.scp{margin-inline-end:8px}", ".akv-end>.rq-kh{display:flex"]) assert.ok(fine.includes(both + r), r);
  assert.ok(!rules.replace(fine, "").includes(".rq-kh"), "nowhere else");
  // The keycaps are said once, for every open ask that takes keys: in a Quick review's sheet, never again here.
  assert.ok(!rules.includes("rq-opt"));
  const queue = readFileSync(resolve(SRC, "asks/review-queue.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(queue, /\.bd \.main\.akv\[data-keys\] \.akq\[data-rq-opt-target\] fieldset\.aop \.aop-o:nth-of-type\(-n\+9\)::after\{\s*content:counter\(rq-opt\)/);
  // The mark of a pane at one side turns by itself right to left (turns.ts): turned here too, it would point the wrong way.
  assert.ok(!/scale/i.test(rules), "no mark turned here");
  const finger = rules.match(/@media \(pointer:coarse\),\(any-hover:none\)\{[\s\S]*?\n\}/)?.[0] ?? "";
  for (const c of [".akv-exp", ".akv-col", ".ask-exp"]) assert.ok(finger.includes(c), `${c} on a finger`);
  assert.match(rules, /@media \(prefers-reduced-motion:reduce\)\{[^}]*animation:none\}/);
});

// ---- The page ----------------------------------------------------------------------------------------------------------

const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const KEYS = { Enter: ["Enter", 13, "\r"], Escape: ["Escape", 27], ArrowRight: ["ArrowRight", 39] };
for (const c of "123456789") KEYS[c] = [`Digit${c}`, c.charCodeAt(0), c];
for (const c of "ansjk") KEYS[c] = [`Key${c.toUpperCase()}`, c.toUpperCase().charCodeAt(0), c];
const press = async (app, key) => {
  const [code, windowsVirtualKeyCode, text] = KEYS[key];
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key, code, windowsVirtualKeyCode, ...(text ? { text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode });
};
const blur = (app) => app.run(`(document.activeElement?.blur?.(), true)`);
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const LIST = `document.querySelector('.main.akn')`;
const BESIDE = (id) => `(!!${view(id)} && !${view(id)}.hasAttribute('data-single-expand') && !!${view(id)}.querySelector('.akv-exp') && !!${LIST} && !${LIST}.hidden && !!document.querySelector('.app.ib-on'))`;
const ALONE = (id) => `(!!${view(id)}?.hasAttribute('data-single-expand') && !document.querySelector('.app.ib-on') && (!${LIST} || ${LIST}.hidden))`;
const ONLY_LIST = `(!!${LIST} && !${LIST}.hidden && !document.querySelector('.main.akv[data-ask]') && __pillAskExpand.expandedAskId() === null)`;
/** The three options asked (the row after them, an answer of the member's own, left out). */
const picks = (id) => `[...(${view(id)}?.querySelectorAll('fieldset.aop label.aop-o > input') ?? [])].map((i) => i.checked).slice(0, 3)`;
const keysSaid = (id) => `(() => { const k = ${view(id)}?.querySelector('.akv-nav > .akv-end > .rq-kh'); return k && k.getClientRects().length ? k.textContent.replace(/\\s+/g, ' ').trim() : null; })()`;
/** The ways out drawn over the ask, and what is done with it in its title's row, each in order. */
const outs = (id) => `[...${view(id)}.querySelectorAll('nav.u-cr, .akv-x, .akv-exp, .akv-col, .rq-exit')].filter((b) => b.getClientRects().length).map((b) => ['u-cr', 'akv-x', 'akv-exp', 'akv-col', 'rq-exit'].find((c) => b.classList.contains(c)))`;
/** The view's own bar, for its trail (`crumbs-up.mjs`). */
const barOf = (id) => `.main.akv[data-ask="${id}"]`;
const acts = (id) => `[...${view(id)}.querySelectorAll('.akv-acts :is(a, button)')].filter((b) => b.getClientRects().length).map((b) => ['ask-src', 'akv-sz', 'cpi', 'akd-more'].find((c) => b.classList.contains(c)) ?? b.className)`;
const titleTop = (id) => `${view(id)}.querySelector('.akv-tr .akv-t').getBoundingClientRect().top`;
const MENU = `[...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length)`;
/** The option pressed with a real mouse, which leaves the focus on its radio. */
const clickOption = async (app, id, i) => {
  const at = await app.run(`(() => { const o = ${view(id)}.querySelectorAll('fieldset.aop label.aop-o')[${i}]; o.scrollIntoView({ block: 'center' }); const r = o.getBoundingClientRect(); return { x: r.left + 40, y: r.top + r.height / 2 }; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
  await app.until(`(() => { const r = ${view(id)}.querySelectorAll('fieldset.aop label.aop-o > input')[${i}]; return r.checked && document.activeElement === r; })()`, 3_000);
};
/** The sidebar folded away, or put back, by its own shortcut. */
const fold = async (app, off) => {
  const is = `document.querySelector('.scr.app').classList.contains('sb-off')`;
  for (const mod of [{ metaKey: true }, { ctrlKey: true }]) {
    if ((await app.run(is)) === off) return;
    await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ...${J(mod)} })), true)`);
    await sleep(400);
  }
  assert.equal(await app.run(is), off, "the sidebar folds");
};
/** The hints in the row's end: the words drawn, and any cut (neither whole in the line nor wholly out of it). */
const hintsIn = (id) => `(() => { const k = ${view(id)}.querySelector('.akv-end > .rq-kh'), b = k.getBoundingClientRect(); const said = [], cut = []; for (const s of k.children) { const r = s.getBoundingClientRect(), t = s.textContent.replace(/\\s+/g, ' ').trim(); if (r.top >= b.bottom - 0.5) continue; (r.left >= b.left - 0.5 && r.right <= b.right + 0.5 && r.bottom <= b.bottom + 0.5 ? said : cut).push(t); } return { said, cut }; })()`;
const settled = (app, id) => app.until(`__pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now())`, 10_000);
const stateOf = (app, id) => rows(app.hub, "ask").find((a) => a.id === id)?.state;
const errorsOf = (app) => app.said.filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));

function world(app, name) {
  const project = made(cmd(app.hub, "project.create", { name }));
  assert.ok(project, "the project");
  return project;
}
const newThread = (app, project, title) => made(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" }));
function raise(app, thread, title) {
  cmd(
    app.hub,
    "ask.raise",
    {
      title,
      context: "The launch needs a day before Friday.",
      parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }, { id: "tue", label: "Tuesday", consequence: "After the review." }], recommended: "fri" }],
    },
    thread,
  );
  const id = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
  assert.ok(id, `${title} raised`);
  return id;
}
const inbox = async (app, project) => {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`!!document.querySelector('.main.akn li[data-ask-id]')`, 20_000);
};
/** Opened from its row, beside the list. */
const openBeside = async (app, id) => {
  await app.until(`!!document.querySelector(${J(`.main.akn li[data-ask-id="${id}"] > .ar`)})`, 20_000);
  await app.run(`document.querySelector(${J(`.main.akn li[data-ask-id="${id}"] > .ar`)}).click()`);
  await app.until(`${BESIDE(id)} && !!${view(id)}.querySelector('.akb')`, 15_000);
};
const expand = async (app, id) => {
  await app.run(`${view(id)}.querySelector('.akv-exp').click()`);
  await app.until(ALONE(id), 5_000);
};
const finger = async (app) => {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
};

test("beside the Inbox, expanded and back: the same view, its pick, its comment and the list's scroll kept; the keys one ask's; Esc and the button back, Close to the list", { skip }, async (t) => {
  const app = await openApp({ width: 1440, height: 620, hover: true, signal: t.signal });
  await app.listen();
  try {
    const project = world(app, "Expanded");
    const ids = [];
    for (let i = 1; i <= 12; i++) ids.push(raise(app, newThread(app, project, `Errand ${i}`), `Pick day ${i}`));
    await inbox(app, project);
    await app.run(`[...document.querySelectorAll('.main.akn .lk.sa')].find((b) => /more/.test(b.textContent))?.click()`);
    await app.until(`document.querySelectorAll('.main.akn li[data-ask-id]').length === 12`, 10_000);
    const id = ids[8];
    await openBeside(app, id);

    step("a pick and a comment beside the list, and the list scrolled");
    const scroller = `(() => { let e = ${LIST}?.querySelector('.akn-l'); while (e && !(e.scrollHeight > e.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(e).overflowY))) e = e.parentElement; return e; })()`;
    await sleep(400);
    await app.run(`(${view(id)}.querySelectorAll('fieldset.aop label.aop-o > input')[1].click(), true)`);
    // The pick's own look: its ring filled, its tick out, no other's.
    const marks = await app.run(`[...${view(id)}.querySelectorAll('fieldset.aop .aop-m')].map((m) => [getComputedStyle(m.querySelector('.ic')).visibility, getComputedStyle(m, '::before').backgroundColor !== 'rgba(0, 0, 0, 0)']).slice(0, 3)`);
    assert.deepEqual(marks, [["hidden", false], ["visible", true], ["hidden", false]], "the picked option alone is marked");
    await app.run(`(() => { const f = ${view(id)}.querySelector('.akb textarea'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(f, 'After lunch'); f.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const top = await app.run(`(() => { const s = ${scroller}; s.scrollTop = Math.round((s.scrollHeight - s.clientHeight) / 2); ${view(id)}.__was = true; ${LIST}.__was = true; return s.scrollTop; })()`);
    assert.ok(top > 0, "the list scrolls");
    const held = async (what) => {
      const s = await app.run(`({ same: ${view(id)}.__was === true, list: ${LIST}?.__was === true, picks: ${picks(id)}, words: ${view(id)}.querySelector('.akb textarea').value })`);
      assert.deepEqual(s, { same: true, list: true, picks: [false, true, false], words: "After lunch" }, what);
    };

    step("Expand: the title where it was");
    const y = await app.run(titleTop(id));
    await expand(app, id);
    await held("expanded");
    assert.equal(await app.run(titleTop(id)), y, "the title never moves");
    await app.until(`document.activeElement?.closest('.akv-t') !== null && document.activeElement !== document.body`, 3_000);
    const seen = await app.run(`(() => { const v = ${view(id)}; const a = v.querySelector('.akv-h').getBoundingClientRect(); return {
      queue: !!v.querySelector('.rq-pos, .rq-step, .rq-name, .akv-sp, .akv-kh') || v.hasAttribute('data-review-queue'), wide: Math.round(a.width),
      cap: getComputedStyle(v.querySelector('.akq[data-rq-opt-target] label.aop-o'), '::after').content }; })()`);
    assert.deepEqual(await app.run(outs(id)), ["u-cr", "akv-col"], "its trail, then the way back beside the list: no Close, no Exit");
    assert.equal(await aboveIn(app, barOf(id)), "Inbox");
    assert.deepEqual(await app.run(acts(id)), ["ask-src", "akv-sz", "cpi", "akd-more"], "Snooze in the title's row, as beside the list");
    assert.equal(seen.queue, false, "nothing of a queue");
    assert.equal(seen.wide, 752, "the full column");
    assert.notEqual(seen.cap, "none", "1 to 9 on the options");
    const said = await app.run(keysSaid(id));
    assert.ok(said && ["Pick", "Enter", "Snooze", "Comment", "Esc"].every((w) => said.includes(w)) && !said.includes("Move"), `the keys: ${said}`);
    const rows9 = await app.run(`Math.min(9, ${view(id)}.querySelectorAll('.akq[data-rq-opt-target] label.aop-o > input').length)`);
    assert.ok(said.includes(`1–${rows9} Pick`) && said.endsWith("Esc Beside Inbox"), `the options there are, and where Escape goes: ${said}`);
    assert.deepEqual((await app.run(hintsIn(id))).cut, [], "none cut");

    step("the sidebar folded and the sync's words in the row: hints drop whole, the title stays, and no second way out");
    await fold(app, true);
    await app.run(`__pill.showSync({ phase: "history", initial: false, rows: 3460, totalRows: 10175 }).then(() => true)`);
    await app.until(`[...${view(id)}.querySelectorAll('.akv-nav > .sy-st')].some((e) => e.getClientRects().length && /Syncing/.test(e.textContent))`, 5_000);
    const beside = await app.run(hintsIn(id));
    assert.deepEqual(beside.cut, [], `none cut beside the words: ${J(beside)}`);
    assert.ok(beside.said.length >= 1, J(beside));
    const row = await app.run(`(() => { const v = ${view(id)}, w = [...v.querySelectorAll('.akv-nav > .sy-st')].find((e) => e.getClientRects().length), b = v.querySelector('.akv-col').getBoundingClientRect(); return { words: w.textContent.trim(), cut: w.scrollWidth > w.clientWidth, gap: w.getBoundingClientRect().left - b.right }; })()`);
    assert.ok(row.words === "Syncing 34%" && !row.cut && row.gap >= 7.5, `the words whole, clear of the button: ${J(row)}`);
    assert.equal(await app.run(titleTop(id)), y, "the title still where it was");
    assert.deepEqual(await app.run(outs(id)), ["u-cr", "akv-col"]);
    await app.run(`__pill.showSync(null).then(() => true)`);
    await fold(app, false);

    step("J, K and the arrows step nowhere");
    await blur(app);
    for (const key of ["j", "k", "ArrowRight"]) await press(app, key);
    await sleep(300);
    assert.equal(await app.run(ALONE(id)), true);
    step("S opens Snooze; Escape closes the menu alone");
    await press(app, "s");
    await app.until(`!!document.querySelector('[role="menu"]')?.getClientRects().length && !!document.activeElement?.closest('[role="menu"]')`, 5_000);
    await press(app, "Escape");
    await app.until(`![...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length)`, 5_000);
    assert.equal(await app.run(ALONE(id)), true, "still expanded");

    step("an option clicked with the mouse, the focus on it: 1 to 9, S and N as ever");
    await clickOption(app, id, 0);
    await press(app, "3");
    await app.until(`${J(J([false, false, true]))} === JSON.stringify(${picks(id)})`, 3_000);
    await press(app, "s");
    await app.until(MENU, 5_000);
    await press(app, "Escape");
    await app.until(`!${MENU}`, 5_000);
    await clickOption(app, id, 1);
    await press(app, "n");
    await app.until(`document.activeElement === ${view(id)}.querySelector('.akb textarea')`, 3_000);
    assert.equal(await app.run(`document.activeElement.value`), "After lunch", "the key only takes the focus there");

    step("Escape: beside the list again");
    await blur(app);
    await press(app, "Escape");
    await app.until(BESIDE(id), 5_000);
    await held("back beside the list");
    assert.equal(await app.run(`${scroller}?.scrollTop`), top, "the list where it was");
    step("again, back by the button, the focus on Expand");
    await expand(app, id);
    // Pressed from the keyboard: the button pressed goes with the bar, and takes its focus with it.
    await app.run(`(${view(id)}.querySelector('.akv-col').focus(), true)`);
    await press(app, "Enter");
    await app.until(`${BESIDE(id)} && document.activeElement === ${view(id)}.querySelector('.akv-exp')`, 5_000);
    await held("back by the button");
    step("Escape once more closes it, as beside the list it always has");
    await press(app, "Escape");
    await app.until(ONLY_LIST, 5_000);
    step("expanded, up to the Inbox: the list alone");
    await openBeside(app, id);
    assert.deepEqual(await app.run(outs(id)), ["akv-x", "akv-exp"], "beside the list, no trail: it closes");
    await expand(app, id);
    await upFrom(app, barOf(id));
    await app.until(ONLY_LIST, 5_000);
    step("the next one opened is beside the list, never expanded");
    await openBeside(app, ids[7]);
    step("expanded and put back at once, the ask just opened: the focus on Expand, where the last press left it");
    for (let i = 0; i < 5; i++) {
      const v = view(ids[7]);
      await app.run(`(async () => { const v = ${v}; const e = v.querySelector('.akv-exp'); e.focus(); e.click(); await new Promise((r) => { const ch = new MessageChannel(); ch.port1.onmessage = r; ch.port2.postMessage(0); }); const c = v.querySelector('.akv-col'); c.focus(); c.click(); return true; })()`);
      await app.until(`${BESIDE(ids[7])} && document.activeElement === ${v}.querySelector('.akv-exp')`, 5_000);
      await sleep(250);
      assert.equal(await app.run(`document.activeElement === ${v}.querySelector('.akv-exp')`), true, `and it stays there (${i})`);
    }
    step("an option clicked, then Escape twice: beside the list, then the list");
    await expand(app, ids[7]);
    await clickOption(app, ids[7], 1);
    await press(app, "Escape");
    await app.until(BESIDE(ids[7]), 5_000);
    await app.run(`(${view(ids[7])}.querySelectorAll('fieldset.aop label.aop-o > input')[1].focus(), true)`);
    await press(app, "Escape");
    await app.until(ONLY_LIST, 5_000);
    assert.equal(stateOf(app, id), "open");
    assert.deepEqual(errorsOf(app), []);
  } finally {
    await app.close();
  }
});

test("expanded and answered, snoozed, dismissed: back to the list each time, never on into another ask; a narrower window exits; a Quick review and leaving end it", { skip }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const project = world(app, "Left alone");
    const [a, b, c, d, e] = ["one", "two", "three", "four", "five"].map((n) => raise(app, newThread(app, project, `Thread ${n}`), `Pick day ${n}`));
    await inbox(app, project);
    /** The ask shown at every frame from now on, and whether the list and an ask ever stood together. */
    const watch = () => app.run(`(() => { const w = (window.__axw = { asks: [], split: 0, on: true }); const f = () => { if (!w.on) return; const v = [...document.querySelectorAll('.main.akv[data-ask]')].find((x) => x.getClientRects().length); if (v && w.asks.at(-1) !== v.dataset.ask) w.asks.push(v.dataset.ask); if (document.querySelector('.app.ib-on')) w.split++; requestAnimationFrame(f); }; f(); return true; })()`);
    const watched = () => app.run(`(() => { window.__axw.on = false; return { asks: window.__axw.asks, split: window.__axw.split }; })()`);

    step("3, an option clicked, then Enter with the focus still on it: answered, the list, no other ask on the way");
    await openBeside(app, a);
    await expand(app, a);
    await settled(app, a);
    await blur(app);
    await watch();
    await press(app, "3");
    await app.until(`${J(J([false, false, true]))} === JSON.stringify(${picks(a)})`, 3_000);
    await clickOption(app, a, 1);
    await press(app, "Enter");
    await app.until(ONLY_LIST, 10_000);
    await sleep(500);
    assert.deepEqual(await watched(), { asks: [a], split: 0 }, "straight to the list");
    for (let i = 0; i < 40 && stateOf(app, a) === "open"; i++) await sleep(250);
    assert.equal(stateOf(app, a), "answered");

    step("S and a preset: snoozed, the list");
    await openBeside(app, b);
    await expand(app, b);
    await blur(app);
    await watch();
    await press(app, "s");
    await app.until(`!!document.activeElement?.closest('[role="menu"]')`, 5_000);
    await press(app, "Enter");
    await app.until(ONLY_LIST, 10_000);
    await sleep(500);
    assert.deepEqual(await watched(), { asks: [b], split: 0 });
    await app.until(`[...document.querySelectorAll('.u-toast-item')].some((x) => /Snoozed until/.test(x.textContent))`, 10_000);
    assert.equal(stateOf(app, b), "open");

    step("dismissed from More: the list");
    await openBeside(app, c);
    await expand(app, c);
    await watch();
    await app.run(`(${view(c)}.querySelector('.akd-more').focus(), true)`);
    await press(app, "Enter");
    const ITEM = `[...document.querySelectorAll('[role="menuitem"]')].find((m) => m.getClientRects().length && /Dismiss/.test(m.textContent))`;
    await app.until(`!!${ITEM}`, 5_000);
    await app.run(`${ITEM}.click()`);
    const YES = `[...document.querySelectorAll('.akd .btn, [role="dialog"] .btn')].find((x) => x.getClientRects().length && /^Dismiss/.test(x.textContent.trim()))`;
    await app.until(`!!${YES}`, 5_000);
    await app.run(`${YES}.click()`);
    await app.until(ONLY_LIST, 10_000);
    await sleep(500);
    assert.deepEqual(await watched(), { asks: [c], split: 0 });

    step("a narrower window: the trail alone; wider, the way back beside the list again");
    await openBeside(app, d);
    await expand(app, d);
    const size = async (width) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });
      await app.until(`innerWidth === ${width}`, 5_000);
    };
    await size(1100);
    await app.until(`${ALONE(d)} && ${J(J(["u-cr"]))} === JSON.stringify(${outs(d)})`, 5_000);
    await size(1440);
    await app.until(`${ALONE(d)} && ${J(J(["u-cr", "akv-col"]))} === JSON.stringify(${outs(d)})`, 5_000);
    await size(1100);
    await app.until(`!${view(d)}.querySelector('.akv-col')`, 5_000);
    await blur(app);
    await press(app, "Escape");
    await app.until(ONLY_LIST, 5_000);
    await size(1440);

    step("a Quick review started on the expanded ask takes it over");
    await openBeside(app, d);
    await expand(app, d);
    assert.equal(await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J([d, e])})`), true);
    await app.until(`!!${view(d)}?.hasAttribute('data-review-queue') && !${view(d)}.hasAttribute('data-single-expand') && !!${view(d)}.querySelector('.rq-pos')`, 10_000);
    step("in it too, an option clicked with the mouse keeps 1 to 9 and Escape");
    await clickOption(app, d, 0);
    await press(app, "2");
    await app.until(`${J(J([false, true, false]))} === JSON.stringify(${picks(d)})`, 3_000);
    await press(app, "Escape");
    await app.until(ONLY_LIST, 10_000);
    assert.equal(stateOf(app, d), "open");

    step("left for another screen and come back to: as any ask, beside the list");
    await openBeside(app, e);
    await expand(app, e);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "overview" } })`);
    await app.until(`!document.querySelector('.main.akv') && __pillAskExpand.expandedAskId() === null`, 10_000);
    await inbox(app, project);
    await openBeside(app, e);
    assert.deepEqual(errorsOf(app), []);
  } finally {
    await app.close();
  }
});

for (const at of [
  { name: "a desktop", width: 1440, height: 900, touch: false, phone: false },
  { name: "an iPad", width: 834, height: 1194, touch: true, phone: false },
  { name: "a phone", width: 390, height: 844, touch: true, phone: true },
]) {
  test(`from its card in a thread on ${at.name}: expanded, out again to the thread; answered, it says so and stays; snoozed, the thread`, { skip }, async (t) => {
    const app = await openApp({ width: at.width, height: at.height, hover: !at.touch, signal: t.signal });
    await app.listen();
    try {
      if (at.touch) await finger(app);
      const project = world(app, `Carded ${at.width}`);
      const thread = newThread(app, project, "Ship it");
      const id = raise(app, thread, `Pick the release day ${at.width}`);
      const other = raise(app, thread, `Pick the retro day ${at.width}`);
      const CARD = (x) => `[...document.querySelectorAll('.th article.ask')].find((c) => c.getAttribute('aria-label') === ${J(x === id ? `Pick the release day ${at.width}` : `Pick the retro day ${at.width}`)})`;
      const THREAD = `(location.hash.includes(${J(thread)}) && !document.querySelector('.main.akv') && !!${CARD(other)} && __pillAskExpand.expandedAskId() === null)`;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`!!${CARD(id)}?.querySelector('.ask-exp') && !!${CARD(other)}`, 30_000);
      const box = (sel) => `(() => { const el = ${sel}, r = el.getBoundingClientRect(); return { is: el.getAttribute('aria-label') ?? el.textContent.trim(), w: Math.round(r.width), h: Math.round(r.height), l: Math.round(r.left), r: Math.round(r.right) }; })()`;
      const onCard = await app.run(`(() => { const c = ${CARD(id)}; c.scrollIntoView({ block: 'center' }); return { exp: ${box(`c.querySelector('.ask-exp')`)}, copy: ${box(`c.querySelector('.ask-copy')`)} }; })()`);
      assert.equal(onCard.exp.is, "Expand");
      if (at.touch) assert.ok(onCard.exp.w >= 44 && onCard.exp.h >= 44 && onCard.exp.r <= onCard.copy.l + 0.5, `a finger's own room: ${J(onCard)}`);

      const open = async (x) => {
        await app.run(`${CARD(x)}.querySelector('.ask-exp').click()`);
        await app.until(`${ALONE(x)} && !!${view(x)}.querySelector('.akb') && !${LIST}`, 15_000);
      };
      step("Expand: alone, no list and no queue");
      await open(id);
      const v = await app.run(`(() => { const v = ${view(id)}; return { controls: [...v.querySelectorAll('.u-cr-a, .akv-nav button, .akv-acts :is(a, button)')].filter((b) => b.getClientRects().length).map((b) => ${box("b")}), queue: !!v.querySelector('.rq-pos, .akv-sp, .akv-col'), over: document.documentElement.scrollWidth > innerWidth + 1, cap: getComputedStyle(v.querySelector('.akq[data-rq-opt-target] label.aop-o'), '::after').content }; })()`);
      assert.deepEqual(await app.run(outs(id)), ["u-cr"], "one way out");
      assert.equal(await aboveIn(app, barOf(id)), "Ship it", "the thread it was opened from");
      assert.deepEqual(await app.run(acts(id)), at.phone ? ["ask-src", "akv-sz", "akd-more"] : ["ask-src", "akv-sz", "cpi", "akd-more"]);
      assert.equal(await app.run(`!!${view(id)}.querySelector('.akv-m > .akv-acts')`), false, "no second line of actions");
      assert.deepEqual([v.queue, v.over], [false, false]);
      if (at.touch) {
        for (const c of v.controls) assert.ok(c.w >= 44 && c.h >= 44 && c.r <= at.width - 6, J(c));
        assert.deepEqual([await app.run(keysSaid(id)), v.cap], [null, "none"], "no keys on a finger");
      } else {
        assert.notEqual(v.cap, "none");
        assert.match(await app.run(keysSaid(id)), /Esc Exit$/, "the keys, though it is not the list's");
      }

      step("up: the thread, and nothing left expanded");
      await upFrom(app, barOf(id));
      await app.until(THREAD, 10_000);
      if (!at.phone) {
        step("the sidebar folded: the same trail alone, and it ends the expanding too");
        await fold(app, true);
        await open(id);
        assert.deepEqual(await app.run(outs(id)), ["u-cr"]);
        await upFrom(app, barOf(id));
        await app.until(THREAD, 10_000);
        await fold(app, false);
        step("Escape, pressed twice at once: the thread, never a screen further back");
        await open(id);
        await blur(app);
        await app.run(`(() => { for (let i = 0; i < 2; i++) window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true })); return true; })()`);
        await app.until(THREAD, 10_000);
        await sleep(300);
        assert.equal(await app.run(THREAD), true);
      }

      step("answered: said where it is, and the way back still the thread's");
      await open(id);
      await settled(app, id);
      if (at.phone) await app.run(`${view(id)}.querySelector('.akb .btn.pri').click()`);
      else {
        await blur(app);
        await press(app, "2");
        await app.until(`${picks(id)}[1] === true`, 3_000);
        await press(app, "Enter");
      }
      await app.until(`${view(id)}?.dataset.state === 'answered'`, 15_000);
      assert.equal(await app.run(`document.querySelectorAll('.main.akv[data-ask]').length`), 1, "no other ask opened");
      await upFrom(app, barOf(id));
      await app.until(THREAD, 10_000);

      step("snoozed: the thread");
      await open(other);
      await app.run(`(${view(other)}.querySelector('.akv-acts > .akv-sz').focus(), true)`);
      await press(app, "Enter");
      const PRESET = `[...document.querySelectorAll('[role="menuitem"]')].find((m) => m.getClientRects().length)`;
      await app.until(`!!${PRESET}`, 5_000);
      await sleep(300);
      if (!at.phone) {
        const lies = await app.run(`(() => { const v = ${view(other)}, m = ${PRESET}.closest('[role="menu"]').getBoundingClientRect(), b = v.querySelector('.akv-acts > .akv-sz').getBoundingClientRect(); return { menu: Math.round(m.left), pane: Math.round(v.getBoundingClientRect().left), end: Math.round(m.right), button: Math.round(b.right) }; })()`);
        assert.ok(lies.menu >= lies.pane, `the menu over its own pane, never the sidebar: ${J(lies)}`);
        assert.ok(Math.abs(lies.end - lies.button) <= 1, `the menu ends with its button: ${J(lies)}`);
      }
      await app.run(`${PRESET}.click()`);
      await app.until(`location.hash.includes(${J(thread)}) && !document.querySelector('.main.akv') && __pillAskExpand.expandedAskId() === null`, 10_000);
      assert.deepEqual(errorsOf(app), []);
    } finally {
      await app.close();
    }
  });
}

test("beside the list, an option clicked with the mouse: J steps and the pick is kept, A sends it; Answer in words clicked: what is typed is no key", { skip }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const project = world(app, "Clicked");
    // The newest first: c, b, a.
    const [a, b, c] = ["one", "two", "three"].map((n) => raise(app, newThread(app, project, `Thread ${n}`), `Pick day ${n}`));
    await inbox(app, project);
    await openBeside(app, b);
    await settled(app, b);
    step("J, then K: the next ask and back, the pick kept");
    await clickOption(app, b, 1);
    await press(app, "j");
    await app.until(BESIDE(a), 5_000);
    await press(app, "k");
    await app.until(BESIDE(b), 5_000);
    assert.deepEqual(await app.run(picks(b)), [false, true, false]);
    assert.equal(stateOf(app, b), "open", "nothing sent");

    step("Answer in words, with words held: A sends nothing, J and K step nowhere");
    const WORDS_AT = 3;
    const FIELD = `${view(b)}.querySelector('.akb textarea')`;
    await clickOption(app, b, WORDS_AT);
    await app.until(`!!${FIELD}`, 3_000);
    await app.run(`(() => { const f = ${FIELD}; Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(f, 'Any day but Friday'); f.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await clickOption(app, b, 0);
    await clickOption(app, b, WORDS_AT);
    await app.until(`${FIELD}?.value === 'Any day but Friday'`, 3_000);
    const kept = async (what) => {
      await sleep(400);
      assert.deepEqual(await app.run(`({ ask: ${view(b)}?.dataset.ask ?? null, words: ${view(b)}?.querySelectorAll('fieldset.aop label.aop-o > input')[${WORDS_AT}].checked, held: ${FIELD}?.value, menu: ${MENU} })`), { ask: b, words: true, held: "Any day but Friday", menu: false }, what);
      assert.equal(stateOf(app, b), "open", what);
    };
    for (const key of ["a", "j", "k"]) {
      await press(app, key);
      await kept(`${key} beside the list`);
    }
    step("the same expanded: no digit picks, S opens nothing");
    await expand(app, b);
    await clickOption(app, b, 0);
    await clickOption(app, b, WORDS_AT);
    for (const key of ["a", "s", "1", "Enter"]) {
      await press(app, key);
      await kept(`${key} expanded`);
    }
    await app.run(`${view(b)}.querySelector('.akv-col').click()`);
    await app.until(BESIDE(b), 5_000);

    step("an option clicked, then A: that option sent, the next ask beside the list");
    await clickOption(app, b, 2);
    await press(app, "a");
    for (let i = 0; i < 60 && stateOf(app, b) === "open"; i++) await sleep(250);
    const sent = rows(app.hub, "ask").find((x) => x.id === b);
    assert.equal(sent?.state, "answered");
    assert.match(J(sent.parts[0].answer), /tue/, "the option clicked");
    assert.deepEqual([stateOf(app, a), stateOf(app, c)], ["open", "open"]);
    assert.deepEqual(errorsOf(app), []);
  } finally {
    await app.close();
  }
});

test("S while an answer settles: no menu, no hint, and one Escape still leaves", { skip }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  let paused = 0;
  const resume = () => {
    if (paused) process.kill(paused, "SIGCONT");
    paused = 0;
  };
  try {
    const project = world(app, "Settling");
    const thread = newThread(app, project, "Ship it");
    const id = raise(app, thread, "Pick the release day");
    const CARD = `[...document.querySelectorAll('.th article.ask')].find((c) => c.getAttribute('aria-label') === 'Pick the release day')`;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!${CARD}?.querySelector('.ask-exp')`, 30_000);
    await app.run(`${CARD}.querySelector('.ask-exp').click()`);
    await app.until(`${ALONE(id)} && !!${view(id)}.querySelector('.akb')`, 15_000);
    await settled(app, id);
    await blur(app);
    assert.match(await app.run(keysSaid(id)), /S Snooze/);

    step("answered with the hub held: the answer on its way");
    paused = hubPid(app.hub);
    process.kill(paused, "SIGSTOP");
    await press(app, "2");
    await app.until(`${picks(id)}[1] === true`, 3_000);
    await press(app, "Enter");
    await app.until(`${view(id)}?.querySelector('.akv-b')?.getAttribute('aria-busy') === 'true'`, 10_000);
    assert.deepEqual(await app.run(`({ state: ${view(id)}.dataset.state, snooze: !!${view(id)}.querySelector('.akv-sz') })`), { state: "open", snooze: false });
    assert.doesNotMatch((await app.run(keysSaid(id))) ?? "", /Snooze/, "not said while it does nothing");

    step("S, then one Escape: out");
    await blur(app);
    await press(app, "s");
    await sleep(300);
    assert.equal(await app.run(MENU), false, "nothing opens");
    await press(app, "Escape");
    await app.until(`location.hash.includes(${J(thread)}) && !document.querySelector('.main.akv') && __pillAskExpand.expandedAskId() === null`, 5_000);
    resume();
    for (let i = 0; i < 60 && stateOf(app, id) === "open"; i++) await sleep(250);
    assert.equal(stateOf(app, id), "answered");
    assert.deepEqual(errorsOf(app), []);
  } finally {
    resume();
    await app.close();
  }
});

test("an access request: Close and Expand beside the Inbox; expanded, Show beside Inbox and Escape go back, Close to the list, the answer picked kept; the last press keeps the focus; in a narrower window Escape leaves", { skip }, async (t) => {
  const app = await openAppWithRoom({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { hub } = app;
    const project = world(app, "Access");
    const other = world(app, "Elsewhere");
    const studio = rows(hub, "node").find((x) => /studio/i.test(String(x.name))) ?? rows(hub, "node")[0];
    cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
    cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
    assert.deepEqual(signInSeeded(HUB, hub).refused, []);
    const work = rows(hub, "integration_profile").find((p) => p.integration_id === "github" && p.name === "Work");
    cmd(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: work.id, max_capability_tier: "read_only" }] });
    const asker = newThread(app, project, "Checkout errors");
    cmd(hub, "thread.send", { thread: asker, text: "show me integrations" });
    for (let i = 0; i < 60 && !rows(hub, "integration_access_request").length; i++) await sleep(500);
    const id = rows(hub, "integration_access_request")[0]?.id;
    assert.ok(id, "an access request came");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const FACE = `document.querySelector(${J(`.main.akn li[data-request-id="${id}"] > .ar`)})`;
    const open = async () => {
      await app.until(`!!${FACE}`, 20_000);
      await app.run(`${FACE}.click()`);
      await app.until(`${BESIDE(id)} && !!${view(id)}.querySelector('.akv-x')`, 10_000);
      assert.equal(await app.run(`${FACE}.closest('li').classList.contains('akr-op')`), true, "its row marked in the list, as an ask's is");
    };
    await open();
    step("its answers an ask's options, the bar docked on the pane's foot and following the answer picked");
    const bar = `(() => { const v = ${view(id)}, b = v.querySelector(':scope > .akv-a > .akb'), r = b?.getBoundingClientRect(), m = v.getBoundingClientRect(); return b && { foot: Math.round(m.bottom - r.bottom), wide: v.clientWidth - Math.round(r.width), says: b.querySelector('.btn.pri').textContent.trim(), all: v.querySelectorAll('.btn.pri').length, rec: [...v.querySelectorAll('.akq-card .aop-o')].map((o) => !!o.querySelector('.aop-r')) }; })()`;
    const docked = { foot: 0, wide: 0, all: 1, rec: [true, false, false] };
    assert.deepEqual(await app.run(bar), { ...docked, says: "Grant to Access" });
    await app.run(`(${view(id)}.__was = true, ${view(id)}.querySelectorAll('.aop-o input')[1].click(), true)`);
    await app.until(`${bar}.says === 'Allow once'`, 3_000);
    const held = async () => assert.deepEqual(await app.run(`({ same: ${view(id)}.__was === true, pick: [...${view(id)}.querySelectorAll('.aop-o input')].map((i) => i.checked) })`), { same: true, pick: [false, true, false] });
    step("another project's row written twice: the same answers, the second still under the keyboard");
    await app.run(`(() => { window.__answers = [...${view(id)}.querySelectorAll('.aop-o input')]; window.__answers[1].focus(); return true; })()`);
    const answers = `(() => { const now = [...${view(id)}.querySelectorAll('.aop-o input')]; return { same: now.map((e, i) => e === window.__answers[i] && e.isConnected), focus: document.activeElement === window.__answers[1] }; })()`;
    const kept = { same: [true, true, true], focus: true };
    assert.deepEqual(await app.run(answers), kept, "focused");
    for (const name of ["Elsewhere again", "Elsewhere still"]) {
      cmd(hub, "project.rename", { project: other, name });
      await app.until(`document.querySelector(${J(`.rail button[data-project="${other}"]`)})?.getAttribute('aria-label')?.startsWith(${J(name)})`, 10_000);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
      assert.deepEqual(await app.run(answers), kept, `after ${name}`);
    }
    await held();
    await expand(app, id);
    await held();
    assert.deepEqual(await app.run(bar), { ...docked, says: "Allow once" }, "docked as well expanded");
    assert.deepEqual(await app.run(outs(id)), ["u-cr", "akv-col"]);
    assert.equal(await aboveIn(app, barOf(id)), "Inbox");
    await app.run(`${view(id)}.querySelector('.akv-col').click()`);
    await app.until(BESIDE(id), 5_000);
    await expand(app, id);
    await app.run(`(${view(id)}.querySelectorAll('.aop-o input')[1].focus(), true)`);
    await press(app, "Escape");
    await app.until(BESIDE(id), 5_000);
    await held();
    step("expanded and put back at once: the focus on Expand, where the last press left it");
    for (let i = 0; i < 5; i++) {
      const v = view(id);
      await app.run(`(async () => { const v = ${v}; const e = v.querySelector('.akv-exp'); e.focus(); e.click(); await new Promise((r) => { const ch = new MessageChannel(); ch.port1.onmessage = r; ch.port2.postMessage(0); }); const c = v.querySelector('.akv-col'); c.focus(); c.click(); return true; })()`);
      await app.until(`${BESIDE(id)} && document.activeElement === ${v}.querySelector('.akv-exp')`, 5_000);
      await sleep(250);
      assert.equal(await app.run(`document.activeElement === ${v}.querySelector('.akv-exp')`), true, `and it stays there (${i})`);
    }
    await expand(app, id);
    await upFrom(app, barOf(id));
    await app.until(ONLY_LIST, 5_000);
    step("a narrower window, no room beside the list: Escape leaves for the list");
    await open();
    await expand(app, id);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1100, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`innerWidth === 1100 && ${ALONE(id)} && ${J(J(["u-cr"]))} === JSON.stringify(${outs(id)})`, 5_000);
    await blur(app);
    await press(app, "Escape");
    await app.until(ONLY_LIST, 5_000);
    assert.deepEqual(errorsOf(app), []);
  } finally {
    await app.close();
  }
});

test("from Home's own Inbox: opened, expanded, put back, expanded again and closed, always at #/inbox/home, its list Home's alone", { skip }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const home = made(cmd(app.hub, "thread.create", { title: "House errands", harness: "claude-code" }));
    const mine = [raise(app, home, "Pick the plumber's day"), raise(app, home, "Pick the piano tuner")];
    const other = raise(app, newThread(app, world(app, "Elsewhere"), "Launch"), "Pick the launch day");
    const [id] = mine;
    const at = async (hash, what) => assert.equal(await app.run(`location.hash`), hash, what);
    /** Home's two in the list on screen, and never the project's. */
    const listed = async (what) => assert.deepEqual(await app.run(`${J([...mine, other])}.map((a) => !!${LIST}?.querySelector('li[data-ask-id="' + a + '"]')?.getClientRects().length)`), [true, true, false], what);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs", home: true } })`);
    await app.until(`${ONLY_LIST} && !!${LIST}.querySelector(${J(`li[data-ask-id="${id}"]`)})`, 20_000);
    await at("#/inbox/home", "Home's own Inbox");
    await listed("Home's alone");
    step("its row pressed: beside Home's list");
    await openBeside(app, id);
    await at(`#/inbox/home/${id}`, "opened");
    await listed("beside it");
    step("Expand");
    await expand(app, id);
    await at(`#/inbox/home/${id}`, "expanded");
    step("Show beside Inbox");
    await app.run(`${view(id)}.querySelector('.akv-col').click()`);
    await app.until(BESIDE(id), 5_000);
    await at(`#/inbox/home/${id}`, "put back");
    await listed("beside it again");
    step("Expand again, and its trail's Inbox");
    await expand(app, id);
    await at(`#/inbox/home/${id}`, "expanded again");
    assert.equal(await aboveIn(app, barOf(id)), "Inbox");
    await upFrom(app, barOf(id));
    await app.until(ONLY_LIST, 5_000);
    await at("#/inbox/home", "closed");
    await listed("Home's list as it was");
    step("the next one opens beside the list: nothing left expanded");
    await openBeside(app, mine[1]);
    await at(`#/inbox/home/${mine[1]}`, "the next");
    assert.deepEqual(errorsOf(app), []);
  } finally {
    await app.close();
  }
});

test("a picked Recommended option: its keycap and its chip one tone, a step past the row's, read at AA in Dark and in Light; expanded and in a Quick review", { skip }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
      const project = world(app, `Tones ${mode}`);
      const ids = [1, 2].map((n) => raise(app, newThread(app, project, `Tones ${n}`), `Pick the ${mode} day ${n}`));
      const id = ids[0];
      // Each colour as the screen paints it, whatever space it is said in.
      const tones = `(() => {
        const o = ${view(id)}.querySelector('.akq[data-rq-opt-target] label.aop-o'), cap = getComputedStyle(o, '::after'), rec = getComputedStyle(o.querySelector('.aop-r'));
        const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
        const px = (v) => { c.clearRect(0, 0, 1, 1); c.fillStyle = v; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data]; };
        const lum = (p) => p.slice(0, 3).map((x) => (x /= 255) <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4).reduce((s, x, i) => s + x * [0.2126, 0.7152, 0.0722][i], 0);
        const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return (x + 0.05) / (y + 0.05); };
        const row = px(getComputedStyle(o).backgroundColor), cb = px(cap.backgroundColor), rb = px(rec.backgroundColor), ct = px(cap.color), rt = px(rec.color);
        return { on: o.querySelector('input').checked, key: cap.content, cap: [cb, ct], rec: [rb, rt], row, contrast: ratio(ct, cb), solid: cb[3] };
      })()`;
      const check = async (where) => {
        await blur(app);
        await press(app, "1");
        await app.until(`${tones}.on`, 3_000);
        await sleep(250);
        const s = await app.run(tones);
        const say = `${mode}, ${where}: ${J(s)}`;
        assert.notEqual(s.key, "none", `a keycap: ${say}`);
        assert.deepEqual(s.cap, s.rec, `one tone, one ink: ${say}`);
        assert.notDeepEqual(s.cap[0], s.row, `a step off the row: ${say}`);
        assert.ok(s.solid === 255 && s.contrast >= 4.5, `AA: ${say}`);
        console.log(`tones: ${say}`);
      };
      await inbox(app, project);
      await openBeside(app, id);
      await expand(app, id);
      await check("expanded");
      assert.equal(await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J(ids)})`), true);
      await app.until(`!!${view(id)}?.hasAttribute('data-review-queue') && !!${view(id)}.querySelector('.akq[data-rq-opt-target] label.aop-o')`, 15_000);
      await check("in a Quick review");
      await app.run(`(__pillReviewQueue.exitReviewQueue(), true)`);
    }
  } finally {
    await app.close();
  }
});
