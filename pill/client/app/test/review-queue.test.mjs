// Review queue (Wave N11, waves/active #38361; `asks/reviewQueue.ts`, `asks/ReviewQueueBar.tsx`, `asks/AskView.tsx`):
// a keyboard-first focus session over the asks that wait, with no way around any gate the ask keeps.
//
// - The pure rules: the queue's order and count (never a channel thread's ask, a project's alone), the session's
//   counter (monotonic as asks are answered, snoozed or dismissed), the next ask (wrapping to one stepped past), a
//   cleared session resumed by Undo, and every key's reading with its suppressions (`classifyReviewQueueKey`).
// - The source: the queue's keys run only in a session, after the ask's own modal and field guards; Enter passes the
//   unseen-update, press, secret and busy gates before it presses the ask's own filled button; the stylesheet is
//   tokens only, no `:dir()`, no mid-dot, no orange, 44px on a finger, the hints on a desktop's wide pane alone.
// - The page: a session from the Inbox, 1 to 9 picking (never sending), N focusing (never typing), Enter answering
//   only after the 400ms guard, Enter on a control left to the control, S snoozing and moving on, Escape leaving,
//   Queue cleared with its counts, Undo resuming; a secret ask and a pinned file changed since (Compare) never sent by
//   Enter; a modal and a field keeping every key.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
const J = JSON.stringify;
/** `first` stands before `then` in `text`, both there: a missing one (-1) never passes as earlier. */
const inOrder = (text, first, then, why) => {
  const [i, j] = [text.indexOf(first), text.indexOf(then)];
  assert.ok(i >= 0, `${why}: no ${first}`);
  assert.ok(j >= 0, `${why}: no ${then}`);
  assert.ok(i < j, `${why}: ${first} before ${then}`);
};

globalThis.__rqOpened = [];
globalThis.__rqPlace = null;
globalThis.__rqHooks = [];
const RQ = await load("asks/reviewQueue", {
  "./openAsk": "const openAsk = (id, opts) => void globalThis.__rqOpened.push([id, opts]); const onAskOpenedFromList = (fn) => (globalThis.__rqHooks.push(fn), () => {});",
  "../route": "const place = () => ({ project: globalThis.__rqPlace, screen: { kind: 'needs', ...(globalThis.__rqHome ? { home: true } : {}) } });",
});

const ask = (id, extra = {}) => ({ id, thread: `t-${id}`, ...extra });

// ---- The pure rules -------------------------------------------------------------------------------------------------

test("the queue's asks: never a channel thread's, a project's alone when named, Blocking then Non-blocking", () => {
  const asks = [ask("a1"), ask("a2", { blocking: true }), ask("a3", { thread: "t-ch" }), ask("a4", { behind: 2 }), ask("a5")];
  const threads = new Map([["t-ch", { id: "t-ch", origin: { kind: "channel" } }], ["t-a1", { id: "t-a1", origin: { kind: "member" } }]]);
  const projectOf = (a) => (a.id === "a5" ? "p2" : "p1");
  assert.deepEqual(RQ.waitingQueueIds(asks, threads, projectOf), ["a2", "a4", "a1", "a5"]);
  assert.deepEqual(RQ.waitingQueueIds(asks, threads, projectOf, "p1"), ["a2", "a4", "a1"]);
  assert.deepEqual(RQ.waitingQueueIds(asks, threads, projectOf, null), ["a2", "a4", "a1", "a5"]);
  assert.equal(RQ.waitingQueueIds(asks, threads, projectOf, "p2").length, 1);
  assert.deepEqual(RQ.waitingQueueIds(asks, threads, (a) => (a.id === "a4" ? "" : "p1"), "home"), ["a4"], "Home's own: those of no project");
  assert.deepEqual(RQ.waitingQueueIds([], threads, projectOf), []);
  // Open access requests first, as the list has them; an answered one, or another place's, never.
  const requests = [{ id: "irq_1", place: { kind: "project", project: "p1" } }, { id: "irq_2", place: { kind: "home" } }, { id: "irq_3", state: "answered", place: { kind: "home" } }];
  assert.deepEqual(RQ.waitingQueueIds(asks, threads, projectOf, null, requests), ["irq_1", "irq_2", "a2", "a4", "a1", "a5"]);
  assert.deepEqual(RQ.waitingQueueIds([], threads, projectOf, "p1", requests), ["irq_1"]);
  assert.deepEqual(RQ.waitingQueueIds([], threads, projectOf, "home", requests), ["irq_2"]);
});

test("starting: nothing when no ask waits; else the first opens as one from the list, in the place named", () => {
  globalThis.__rqOpened.length = 0;
  RQ.clearReviewQueue();
  assert.equal(RQ.startReviewQueue("p1", []), false);
  assert.equal(RQ.reviewQueue(), null, "no session for an empty queue");
  assert.equal(globalThis.__rqOpened.length, 0);

  assert.equal(RQ.startReviewQueue("p1", ["x", "y"]), true);
  assert.deepEqual(globalThis.__rqOpened.at(-1), ["x", { fromList: true, project: "p1" }]);
  assert.equal(RQ.isReviewQueueActive(), true);
  assert.equal(RQ.reviewQueue().project, "p1");

  // From the command bar with no ids: the Inbox drawn now gives its own; unregistered, nothing.
  const off = RQ.registerReviewQueueSource((p) => (p === "p9" ? ["q1", "q2"] : []));
  assert.equal(RQ.startReviewQueue("p9"), true);
  assert.deepEqual(globalThis.__rqOpened.at(-1), ["q1", { fromList: true, project: "p9" }]);
  off();
  RQ.exitReviewQueue();
  assert.equal(RQ.startReviewQueue("p9"), false);
  // Started with no project named: the place shown now, decided once, for the source, the session and the ask opened
  // (P2-3): a Home Inbox's, then a project's.
  assert.equal(RQ.startReviewQueue(undefined, ["z"]), true);
  assert.deepEqual(globalThis.__rqOpened.at(-1), ["z", { fromList: true, project: null }]);
  assert.equal(RQ.reviewQueue().project, null);
  globalThis.__rqPlace = "p7";
  const asked = [];
  const off7 = RQ.registerReviewQueueSource((p) => (asked.push(p), p === "p7" ? ["w1"] : []));
  assert.equal(RQ.startReviewQueue(), true);
  assert.deepEqual(asked, ["p7"], "the source asked for the place shown");
  assert.deepEqual(globalThis.__rqOpened.at(-1), ["w1", { fromList: true, project: "p7" }]);
  assert.equal(RQ.reviewQueue().project, "p7", "the session is that Inbox's: Queue cleared shows there, never at Home");
  off7();
  globalThis.__rqPlace = null;
  // From Home's own Inbox: its session, never every place's.
  globalThis.__rqHome = true;
  const offH = RQ.registerReviewQueueSource((p) => (p === "home" ? ["m1"] : []));
  assert.equal(RQ.startReviewQueue(), true);
  assert.deepEqual(globalThis.__rqOpened.at(-1), ["m1", { fromList: true, project: null, home: true }]);
  assert.equal(RQ.reviewQueue().project, "home", "Queue cleared shows there, never at every place's");
  offH();
  globalThis.__rqHome = false;
  RQ.exitReviewQueue();
});

test("the counter is monotonic: done + where the ask stands among those still waiting, each ask counted once", () => {
  const q = { answered: [], snoozed: [], dismissed: [] };
  assert.deepEqual(RQ.queuePosition(q, "a", ["a", "b", "c"]), { current: 1, total: 3, done: 0 });
  assert.deepEqual(RQ.queuePosition(q, "b", ["a", "b", "c"]), { current: 2, total: 3, done: 0 });
  // a answered: still listed for a moment, it is counted once, never twice.
  const q1 = { answered: ["a"], snoozed: [], dismissed: [] };
  assert.deepEqual(RQ.queuePosition(q1, "b", ["a", "b", "c"]), { current: 2, total: 3, done: 1 });
  assert.deepEqual(RQ.queuePosition(q1, "b", ["b", "c"]), { current: 2, total: 3, done: 1 });
  // b snoozed and c dismissed: 3 of 3, then nothing left.
  const q2 = { answered: ["a"], snoozed: ["b"], dismissed: [] };
  assert.deepEqual(RQ.queuePosition(q2, "c", ["c"]), { current: 3, total: 3, done: 2 });
  // A new ask arrives mid-session: the total grows, the place never goes back.
  assert.deepEqual(RQ.queuePosition(q2, "c", ["c", "d"]), { current: 3, total: 4, done: 2 });
  // The ask on screen, not acted on and not listed for a moment (an answer just undone, its row not back in the copy
  // yet): still counted, after what is done. The first of two answered: "2 / 2", never "1 / 1".
  assert.deepEqual(RQ.queuePosition(q1, "b", []), { current: 2, total: 2, done: 1 });
  assert.deepEqual(RQ.queuePosition(q2, "gone", ["c"]), { current: 3, total: 4, done: 2 });
  // One acted on that has left is counted once, as done, never past the total.
  assert.deepEqual(RQ.queuePosition(q2, "b", ["c"]), { current: 3, total: 3, done: 2 });
  assert.deepEqual(RQ.queuePosition(q2, "b", []), { current: 2, total: 2, done: 2 });
  assert.deepEqual(RQ.queuePosition(null, "a", []), { current: 0, total: 0, done: 0 });
});

test("the next ask: after it in the order, else one stepped past, else none (Queue cleared)", () => {
  const order = ["a", "b", "c", "d"];
  assert.equal(RQ.nextQueueAsk(order, "b", ["a", "b", "c", "d"]), "c");
  assert.equal(RQ.nextQueueAsk(order, "b", ["a", "b", "d"]), "d", "one gone meanwhile is skipped");
  assert.equal(RQ.nextQueueAsk(order, "d", ["a", "b", "d"]), "a", "after the last, back to one stepped past");
  assert.equal(RQ.nextQueueAsk(order, "d", ["a", "b", "d"], new Set(["a"])), "b", "never one already done");
  assert.equal(RQ.nextQueueAsk(order, "d", ["d"]), null);
  assert.equal(RQ.nextQueueAsk(order, "d", []), null);
  // The current ask is never its own next, even while still listed.
  assert.equal(RQ.nextQueueAsk(["a"], "a", ["a"]), null);
});

test("each ask counted once under the last thing done to it; cleared; an ask done in it opened again resumes it", () => {
  RQ.clearReviewQueue();
  RQ.startReviewQueue(null, ["a", "b", "c"]);
  RQ.recordQueueAction("answered", "a");
  RQ.recordQueueAction("answered", "a");
  RQ.recordQueueAction("snoozed", "b");
  RQ.recordQueueAction("dismissed", "b");
  assert.deepEqual([RQ.reviewQueue().answered, RQ.reviewQueue().snoozed, RQ.reviewQueue().dismissed], [["a"], [], ["b"]]);
  assert.deepEqual(RQ.reviewQueuePosition("c", ["c"]), { current: 3, total: 3, done: 2 });
  assert.equal(RQ.nextReviewAsk(["a", "b", "c"], "c", ["a", "c"]), null, "an ask done in the session is never next");
  RQ.recordQueueAction("answered", "c");
  RQ.completeReviewQueue();
  assert.equal(RQ.isReviewQueueCompleted(), true);
  assert.equal(RQ.isReviewQueueActive(), false);
  // Nothing counts once cleared.
  RQ.recordQueueAction("answered", "zzz");
  assert.deepEqual(RQ.reviewQueue().answered, ["a", "c"]);
  // An ask never in it opened: nothing changes.
  assert.equal(RQ.resumeReviewQueueOnReopen("other"), false);
  assert.equal(RQ.isReviewQueueCompleted(), true);
  // Undo on the last answer: it is back in the queue, and the session runs again.
  assert.equal(RQ.resumeReviewQueueOnReopen("c"), true);
  assert.equal(RQ.isReviewQueueActive(), true);
  assert.deepEqual(RQ.reviewQueue().answered, ["a"]);
  assert.deepEqual(RQ.reviewQueuePosition("c", ["c"]), { current: 3, total: 3, done: 2 });
  RQ.exitReviewQueue();
  assert.equal(RQ.reviewQueue(), null);
});

test("the keys: what each does, and every place it is not the queue's", () => {
  const base = { answerable: true, snoozable: true };
  const k = (key, more = {}) => RQ.classifyReviewQueueKey({ key, ...base, ...more });
  for (let n = 1; n <= 9; n++) assert.deepEqual(k(String(n)), { do: "option", n });
  assert.equal(k("0"), null, "0 picks nothing");
  assert.deepEqual(k("Enter"), { do: "primary" });
  assert.deepEqual(k("s"), { do: "snooze" });
  assert.deepEqual(k("S", { shift: true }), { do: "snooze" });
  assert.deepEqual(k("n"), { do: "note" });
  assert.deepEqual(k("ArrowRight"), { do: "step", by: 1 });
  assert.deepEqual(k("ArrowLeft"), { do: "step", by: -1 });
  assert.deepEqual(k("ArrowRight", { rtl: true }), { do: "step", by: -1 }, "right to left: the arrows step the way it reads");
  assert.deepEqual(k("j"), { do: "step", by: 1 });
  assert.deepEqual(k("k"), { do: "step", by: -1 });
  assert.deepEqual(k("Escape"), { do: "exit" });
  assert.equal(k("a"), null, "A stays the ask's own key");
  assert.equal(k("x"), null);

  // Never with a modifier, nor once the page took the key, nor in a field, a popup, a toast, or under a modal.
  for (const more of [{ meta: true }, { ctrl: true }, { alt: true }, { defaultPrevented: true }, { editable: true }, { popup: true }, { live: true }, { modal: true }]) {
    for (const key of ["1", "Enter", "s", "n", "ArrowRight", "Escape", "j"]) assert.equal(k(key, more), null, `${key} with ${J(more)}`);
  }
  // A held key: never a pick, a press, a snooze or a note again.
  for (const key of ["1", "Enter", "s", "n"]) assert.equal(k(key, { repeat: true }), null, `${key} repeated`);
  // An ask not answerable here (only read, settling): no pick, no press, no note; Snooze needs a thread.
  for (const key of ["1", "Enter", "n"]) assert.equal(k(key, { answerable: false }), null, `${key} on an ask only read`);
  assert.equal(k("s", { snoozable: false }), null, "no thread (a View's ask): S does nothing");
  // 1 to 9 on a control of its own (a tab, a composite widget, anything Tab reaches) are the control's (R2-M2); a
  // question's heading is no control, so they pick there.
  for (const key of ["1", "5", "9"]) assert.equal(k(key, { control: true }), null, `${key} on a control`);
  // Enter on a control of its own is the control's; Shift+Enter is never a send.
  assert.equal(k("Enter", { control: true }), null);
  assert.equal(k("Enter", { shift: true }), null);
  // The arrows inside a radio group, a slider or a tab list are theirs; Shift+arrow too.
  assert.equal(k("ArrowRight", { arrows: true }), null);
  assert.equal(k("ArrowLeft", { shift: true }), null);
  // Interactive controls and popups named as the page reads them.
  for (const sel of ["button", "a[href]", "summary", "input", "textarea", "select", '[role="button"]', '[role="link"]', '[role="menuitem"]', '[role="tab"]']) assert.ok(RQ.RQ_CONTROLS.includes(sel), sel);
  for (const sel of ['[role="menu"]', '[role="dialog"]', '[role="listbox"]', '[role="combobox"]']) assert.ok(RQ.RQ_POPUPS.includes(sel), sel);
  // ARIA composite widgets have their own Enter and arrows (P1-1), and anything Tab reaches is a control of its own.
  for (const role of ["grid", "gridcell", "treegrid", "tree", "treeitem", "listbox", "option", "checkbox", "switch", "radio", "spinbutton", "toolbar", "menubar", "application"]) {
    assert.ok(RQ.RQ_CONTROLS.includes(`[role="${role}"]`) && RQ.RQ_ARROWS.includes(`[role="${role}"]`) && RQ.RQ_COMPOSITES.includes(`[role="${role}"]`), role);
  }
  for (const list of [RQ.RQ_CONTROLS, RQ.RQ_ARROWS]) assert.ok(list.includes('[tabindex]:not([tabindex="-1"])'));
  assert.equal(RQ.RQ_OWN_KEYS, ".akp-file", "a pinned file in the column keeps every key");
});

// ---- The source --------------------------------------------------------------------------------------------------------

test("AskView: the queue's keys run only in a session, after every guard the ask's own keys meet; outside one nothing changed", () => {
  const v = code(read("asks/AskView.tsx"));
  // After the field, popup, toast, queued and modal guards; before the ask's own Escape, J, K and A.
  const at = (s) => {
    const i = v.indexOf(s);
    assert.ok(i >= 0, s);
    return i;
  };
  const guard = at("if (rqOn() && queueKey(e, t)) return;");
  // A pinned file's own keys come first (P1-1): before the queue's, and before J, K and A, with nothing prevented.
  // An Escape the file left alone falls through to the queue's exit (R2-M3).
  const fileGuard = at('if (rqOn() && e.key !== "Escape" && pressedIn(e, RQ_OWN_KEYS)) return;');
  assert.ok(at("if (modalOver()) return;") < fileGuard && fileGuard < guard);
  assert.match(v, /const t = \(e\.composedPath\?\.\(\)\[0\] \?\? e\.target\) as HTMLElement \| null;/, "the target through shadow roots");
  assert.match(v, /if \(k === "a" && \(pressedIn\(e, RQ_OWN_KEYS\) \|\| pressedIn\(e, RQ_COMPOSITES\)\)\) \{\s*return;/, "A never taken from a pinned file or a widget");
  // S opens Snooze through its controller with the focus in it (P2-1); an ask moves the queue on once (P2-2).
  assert.match(v, /setRqSnooze\(true\);\s*void snoozeMenu\.open\(\{ focus: "first" \}\);/);
  assert.match(v, /if \(rqAdvanced\) return null;\s*rqAdvanced = true;\s*if \(kind\) recordQueueAction\(kind, props\.id\);/);
  assert.match(v, /if \(!fromList && !sameRqSession\) return said;/, "a part answered by its own controls moves on as any answer does");
  assert.match(v, /rqMoveOn\(kind, undefined, byHand\(/, "an ask gone with no move here moves the queue on");
  assert.ok(at('if (t && (t.isContentEditable || t.matches?.("textarea, select, input:not(.aop-o > input)") || (t instanceof HTMLInputElement && t.value === WORDS))) return;') < guard, "a field has its keys; an option is no field, but for Answer in words");
  assert.ok(at("if (inPath(e, KEEP_LIVE)) return;") < guard);
  assert.ok(at("if (modalOver()) return;") < guard);
  // Outside a session every open ask has the same keys (owner, 30 Dec 2026), after the same guards; a pinned file's are its own.
  const always = at("if (!rqOn() && !single) {");
  assert.ok(guard < always);
  assert.match(v.slice(always, always + 260), /if \(e\.key !== "Escape" && pressedIn\(e, RQ_OWN_KEYS\)\) return;\s*if \(queueKey\(e, t\)\) return;/);
  assert.match(v, /const rqOn = \(\) => isReviewQueueActive\(\) && queued\(\);/);
  // The stepper and its keys give way to the bar in a session alone.
  assert.match(v, /<Show when=\{!phone\(\)\}>\s*<ReviewQueueKeys root=/, "the hints on every open ask, a session's too, at the row's end");
  assert.equal(v.match(/<ReviewQueueKeys /g).length, 1);
  assert.match(v, /<Show when=\{queued\(\) && pos\(\) >= 0 && !rqOn\(\)\}>\s*<QueueSteps at=/);
  assert.match(v, /data-review-queue=\{rqRow\(\) \? "" : undefined\}/, "never in a pop-out, which has no bar for it");
  assert.match(v, /class=\{\{ main: stands\(\) !== "", nar: true, akv: true \}\} data-parked=\{stands\(\)\} aria-hidden=\{parked\(\) \? "true" : undefined\} inert=\{parked\(\) \? true : undefined\}/, "the view's classes kept, on one drawn ahead too, which takes and says nothing");
  // No trail in a session but in a pop-out, which has no bar; the keys at the row's end.
  assert.match(v, /const rqRow = \(\) => rqOn\(\) && !isPopoutWindow\(\);/);
  assert.equal(v.match(/<ScreenTrail /g).length, 2);
  assert.match(v, /<Show when=\{!rqRow\(\)\}>\s*<ScreenTrail /);
  assert.match(v, /<Show when=\{rqRow\(\)\} fallback=\{<ScreenTrail shape="stacked" onGo=\{goUp\} \/>\}>/);

  // Enter: the unseen update shown, the press guard, a secret focused, then the ask's own filled button, never while busy.
  // The filled button is never an open request's (bugs/triage #41004): its bar is focused instead.
  assert.equal(RQ.RQ_PRIMARY, ":is(.akb:not(.is-req, .akb-slot), .akp-answers:not(.is-req)) .btn.pri", "an open request's button is never the primary");
  assert.ok(v.includes("const PRIMARY = RQ_PRIMARY;"), "the view presses the one the queue's hint reads");
  const enter = v.slice(at("const pressPrimary ="), at("const queueKey ="));
  const order = ["if (waiting())", "showChanges();", "pressCounts(`ask:${props.id}`, pressTime(e))", "focusSecretIn(root)", "focusOpenRequest(root)", "root.querySelector<HTMLButtonElement>(PRIMARY)", "if (!pri || pri.disabled) return false;", "if (busy() || uploading() || dictating()) return true;", "pri.click();"];
  let last = -1;
  for (const s of order) {
    const i = enter.indexOf(s);
    assert.ok(i > last, `Enter: ${s} in order`);
    last = i;
  }
  assert.ok(!enter.includes("submit(") && !enter.includes("answered(") && !enter.includes("answerStart("), "Enter never sends by itself: only the button does");

  // 1 to 9: only the questions the answer bar answers (never a secret's, a sign-in's or a spend's controls), never a send.
  const pick = v.slice(at("const pickOption ="), at("const pressPrimary ="));
  assert.match(pick, /const ours = new Set\(qs\(\)\.map/);
  assert.match(pick, /input\.click\(\)/);
  assert.ok(!/btn\.pri|submit\(|answered\(/.test(pick), "a pick never presses or sends");
  // N: the field focused, the key never typed.
  const noteAt = at('case "note": {');
  const noteEnd = v.indexOf("return true;", noteAt);
  assert.ok(noteEnd >= 0, "the note case ends in return true");
  const note = v.slice(noteAt, noteEnd);
  inOrder(note, "e.preventDefault();", ".focus(", "N");
  // N on a comment folded to its icon (a bar under 700px): the icon opens it first, and only while the field is away, so
  // N again on an opened, empty field focuses it rather than folding it shut. A bundle's folded comment opens the same way.
  assert.match(note, /const row = field\?\.closest<HTMLElement>\("\.akb-row\[data-fold\]"\);/);
  assert.match(note, /const cm = row\?\.querySelector<HTMLButtonElement>\(":scope > \.akb-acts > \.akb-cm"\) \?\? field\?\.closest\("\.akq"\)\?\.querySelector<HTMLButtonElement>\("\.abn-cm"\);/);
  assert.match(note, /if \(field && cm && cm\.getClientRects\(\)\.length > 0 && field\.getClientRects\(\)\.length === 0\) cm\.click\(\);/);
  inOrder(note, "e.preventDefault();", "cm.click()", "the key never typed, folded or not");
  inOrder(note, "cm.click()", "field?.focus({ preventScroll: true });", "opened, then focused");
  // S: the bar's Snooze opened; Escape: the session left and the list shown.
  assert.match(v, /case "snooze":\s*e\.preventDefault\(\);\s*setRqSnooze\(true\);/);
  assert.match(v, /filter\(\(f\) => !f\.closest\("\.um-secret-wrap, \.um-secret-wf"\)\)/, "N never focuses a secret's own field");
  assert.match(read("asks/ReviewQueueBar.tsx"), /some\(\(f\) => !f\.closest\("\.um-secret-wrap, \.um-secret-wf"\)\)/, "nor says N on a secret ask");
  assert.match(v, /case "exit":\s*e\.preventDefault\(\);\s*exitQueue\(\);/);
  assert.match(v, /const exitQueue = \(\) =>\s*leave\(\(\) => \{\s*exitReviewQueue\(\);\s*backToList\(\);\s*\}\);/, "and a draft's unsaved edits are asked about first");
  // Moving on: answered, dismissed and snoozed each counted, then the next or Queue cleared.
  assert.match(v, /if \(isReviewQueueActive\(\)\) return \{ \.\.\.said, went: rqMoveOn\("answered"\) \};/);
  assert.match(v, /if \(isReviewQueueActive\(\)\) return void rqMoveOn\("dismissed"\);/);
  assert.match(v, /rqMoveOn\("snoozed", /);
  const move = v.slice(at("const rqMoveOn ="), at("const rqSnoozed ="));
  inOrder(move, "recordQueueAction(kind, props.id)", "nextReviewAsk(", "counted, then moved on");
  assert.match(move, /\(hand \? advanced : moved\)\(\[`ask:\$\{next\}`\]\);\s*if \(hand\) handOff\(rootEl, hand\);\s*openAsk\(next, \{ replace: true \}\);/, "the member's own answer's next takes a press at once; one that came by itself waits");
  assert.match(move, /completeReviewQueue\(\{ remote: !hand \}\);\s*if \(hand\) leaveLast\(hand, gone\);\s*else backToList\(\);/);
  // The last one left: pictured as it goes, then the list, always (Wave N9e).
  assert.match(v, /const leaveLast = \(verb: QueueAction, gone: ReadonlySet<string> = new Set\(\)\) => \{[\s\S]{0,260}?backToList\(\);\s*\};/);
});

test("the Inbox, the phone's Inbox, Undo and the question: the way in, the cleared panel, the resume, the keys' mark", () => {
  const needs = code(read("asks/NeedsYou.tsx"));
  assert.match(needs, /<Show when=\{queueAll\(\)\.length > 0\}>\s*<button type="button" class="btn rq-go" onClick=\{startQueue\}>\s*Quick review\s*<span class="num rq-cnt">\{queueAll\(\)\.length\}<\/span>/);
  assert.match(needs, /if \(untrack\(isReviewQueueActive\) && !untrack\(openBeside\)\) exitReviewQueue\(\);/, "the list shown again, with nothing open beside it, ends a running session");
  assert.match(needs, /registerReviewQueueSource\(/);
  assert.match(needs, /<ReviewQueueComplete/);
  const mobile = code(read("asks/MobileInbox.tsx"));
  assert.match(mobile, /<Show when=\{tab\(\) === "asks" && queueAll\(\)\.length > 0\}>\s*<Btn kind="quiet" class="mbi-rq" onClick=\{startQueue\}>\s*Quick review/);
  assert.match(mobile, /<ReviewQueueComplete/);
  const open = code(read("asks/openAsk.ts"));
  assert.match(open, /if \(fromList && !opts\?\.replace\) for \(const fn of \[\.\.\.fromListHooks\]\) fn\(id\);/);
  const q = code(read("asks/Questions.tsx"));
  assert.match(q, /data-rq-opt-target=\{props\.rqOptTarget \? "" : undefined\}/);
  // The options themselves are never touched: the keycaps are the stylesheet's alone.
  assert.ok(!code(read("asks/Options.tsx")).includes("rq-"), "Options.tsx unchanged");
});

test("what the queue says: no mid-dot, no prose on the cleared panel, counts as tokens", () => {
  const bar = read("asks/ReviewQueueBar.tsx") + read("asks/reviewQueue.ts");
  assert.ok(!bar.includes("·") && !bar.includes("\\u00b7"), "no mid-dot");
  for (const w of ["Quick review complete", "answered`", "snoozed`", "dismissed`", '"Quick review"', ">Quick review<", '"Exit quick review"', "Done", "Exit", "Snooze"]) assert.ok(bar.includes(w), w);
  // Owner, 21 Dec 2026: "Call it quick review not review queue". Nothing a member reads says Review queue or Queue cleared
  // (the code's own names, `startReviewQueue` and the rest, stay for the command bar's hook).
  for (const f of ["asks/ReviewQueueBar.tsx", "asks/NeedsYou.tsx", "asks/MobileInbox.tsx", "asks/AskView.tsx", "asks/reviewQueue.ts", "asks/openAsk.ts"]) {
    assert.doesNotMatch(code(read(f)), /review queue|queue cleared/i, `${f}: no user-facing "review queue" or "queue cleared"`);
  }
  assert.ok(!/<p[^>]*class="[^"]*rq-done/.test(bar), "the cleared panel says no sentence");
});

test("review-queue.css: tokens only, no :dir() nor mid-dot nor orange, 44px on a finger, hints and keycaps on a desktop's wide pane alone, still under reduced motion", () => {
  const css = read("asks/review-queue.css");
  const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
  assert.ok(!/#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i.test(rules), "no colour literal");
  assert.ok(!/orange|signal/i.test(rules), "no orange");
  assert.ok(!rules.includes(":" + "dir("), "never :dir()");
  assert.ok(rules.includes(":is([dir=rtl],[dir=rtl] *)"), "right to left by the attribute");
  assert.ok(!css.includes("·"), "no mid-dot");
  for (const m of rules.matchAll(/\b(?:background|color|border(?:-color)?):\s*([^;}]+)/g)) {
    assert.ok(/^(none|var\(--u-[a-z0-9-]+\)|color-mix\(in srgb,var\(--u-text\) \d+%,var\(--step\)\)|1px solid var\(--u-[a-z0-9-]+\)|currentColor|inherit|transparent)$/.test(m[1].trim()), `a token: ${m[0]}`);
  }
  // Moves by opacity and transform alone.
  for (const m of rules.matchAll(/transition:\s*([^;}]+)/g)) assert.match(m[1], /^(none$|(transform|opacity) )/, m[0]);
  for (const m of rules.matchAll(/@keyframes [\w-]+\{([\s\S]*?\})\}/g)) assert.ok(!/(?:^|[{;])\s*(?!opacity|transform)[a-z-]+:/.test(m[1].replace(/from\{|to\{|\}/g, ";")), m[0]);
  assert.match(rules, /@media \(prefers-reduced-motion:reduce\)\{[^}]*animation:none\}/);
  // The keys and the keycaps: a mouse that hovers and a column over 560px (a 592px pane), never a finger, never the phone.
  assert.match(rules, /\.bd \.rq-kh\{display:none\}/);
  const blocks = [...rules.matchAll(/@media \(hover:hover\) and \(pointer:fine\)\{\s*@container akv-pane \(min-width:593px\)\{([\s\S]*?)\}\s*\}/g)].map((m) => m[0]);
  const fine = blocks.join("\n");
  // Laid out at the row's end by ask-expand.css, for every open ask alike.
  const lay = read("asks/ask-expand.css").replace(/\/\*[\s\S]*?\*\//g, "").match(/@media \(hover:hover\) and \(pointer:fine\)\{\s*@container akv-pane \(min-width:593px\)\{[\s\S]*?\n\}/)?.[0] ?? "";
  assert.ok(lay.includes(".bd .main.akv[data-keys]>.akv-nav>.akv-end>.rq-kh{display:flex"), "the keys only there");
  assert.ok(!/\.rq-kh\{[^}]*display:(?!none)/.test(rules), "never drawn by this sheet");
  assert.ok(fine.includes("::after{") && fine.includes("counter(rq-opt)"), "the keycaps only there");
  assert.ok(!blocks.reduce((r, b) => r.replace(b, ""), rules).includes("counter(rq-opt)"), "no keycap anywhere else");
  assert.match(rules, /\.bd \.phn \.rq-kh\{display:none !important\}/);
  // A keycap on a picked or hovered option, whose fill is the keycap's own, steps past it with Recommended's own tone
  // (asks-fixes.css); and a count is a chip on the panel alone: All clear's has no panel under it, nor a box.
  const step = "background:color-mix(in srgb,var(--u-text) 8%,var(--step))";
  assert.ok(fine.includes(`.aop-o:is(:hover,:has(>input:checked))::after{${step};color:var(--u-text)}`));
  assert.ok(read("design/asks-fixes.css").includes(`.aop .aop-o:is(:hover,:has(>input:checked)) .aop-r{${step}}`), "Recommended's tone on the same row");
  assert.match(rules, /\.bd \.rq-done-t>li\{(?![^}]*background)[^}]*\}/);
  assert.match(rules, /\.bd \.rq-done-b>\.rq-done-t>li\{background:var\(--u-control\)\}/);
  // A finger: 44px controls.
  assert.match(rules, /@media \(pointer:coarse\),\(any-hover:none\)\{\s*\.bd \.rq-bar :is\(\.ib,\.btn\)\{min-width:44px;min-height:44px\}/);
  assert.match(rules, /\.bd \.phn \.rq-bar \.ib\{width:44px;height:44px;min-width:44px;min-height:44px\}/);
  // No progress line, and one ask expanded keeps its own bar: what is the queue's alone is not its.
  assert.ok(!/rq-(?:track|fill)/.test(css + read("asks/ReviewQueueBar.tsx") + read("kit/handoff.ts")), "the count alone says how far along");
  assert.ok(rules.includes(".rq-bar:not(.akv-one){gap:0}"));
  assert.ok(!/(?:^|[;{])order:/m.test(rules), "drawn in the page's own order, as Tab goes");
  // The ask view's container names are left alone.
  assert.ok(!rules.includes("container-name"), "akv-pane named by ask-view.css alone");
});

// ---- Wave N11 follow-up: Quick review in ⌘K, and the Review 1 and 2 minors (waves/active #41798) ---------------------

globalThis.__oaGone = [];
const OA = await load("asks/openAsk", {
  "../route": "const place = () => ({ project: 'p1', screen: { kind: 'needs' } }); const go = (p, o) => void globalThis.__oaGone.push([p, o]); const goBack = () => {}; const previousPlace = () => null; const hashOf = (p) => JSON.stringify(p);",
  "./focusQueue": "const markOpened = () => {};",
});

test("M6: openAsk imports nothing of the queue's; its hook runs for an ask opened from the list, never one stepped to in place", () => {
  const open = code(read("asks/openAsk.ts"));
  assert.doesNotMatch(open, /from "\.\/reviewQueue"/, "no import of reviewQueue: the cycle is gone");
  assert.doesNotMatch(open, /resumeReviewQueueOnReopen/);
  assert.match(code(read("asks/reviewQueue.ts")), /onAskOpenedFromList\(\(id\) => \{\s*resumeReviewQueueOnReopen\(id\);\s*\}\);/, "the queue registers its resume");
  const seen = [];
  const off = OA.onAskOpenedFromList((id) => seen.push(id));
  OA.openAsk("a1"); // on the Inbox: from the list
  OA.openAsk("a2", { replace: true }); // a sibling stepped to in place
  OA.openAsk("a3", { fromList: true, replace: true });
  OA.openAsk("a4", { fromList: false });
  OA.openAsk("a5", { fromList: true, project: "p9" });
  off();
  OA.openAsk("a6");
  assert.deepEqual(seen, ["a1", "a5"]);
  // The queue's own hook, as it registered it: an ask it acted on, opened again from the list, resumes it.
  assert.equal(globalThis.__rqHooks.length, 1, "registered once, as the module loads");
  RQ.clearReviewQueue();
  RQ.startReviewQueue(null, ["a", "b"]);
  RQ.recordQueueAction("answered", "a");
  RQ.completeReviewQueue();
  globalThis.__rqHooks[0]("a");
  assert.equal(RQ.isReviewQueueActive(), true);
  assert.deepEqual(RQ.reviewQueue().answered, []);
  RQ.exitReviewQueue();
});

test("M3: an answer that never landed is no longer counted (a cleared session runs again once its ask is opened); an ask acted on is stepped over", () => {
  RQ.clearReviewQueue();
  RQ.startReviewQueue("p1", ["a", "b", "c"]);
  RQ.recordQueueAction("answered", "a");
  RQ.recordQueueAction("dismissed", "b");
  assert.equal(RQ.isQueueActedOn("a"), true);
  assert.equal(RQ.isQueueActedOn("b"), true);
  assert.equal(RQ.isQueueActedOn("c"), false);
  assert.equal(RQ.unrecordQueueAction("b"), false, "only an answer is taken back");
  assert.equal(RQ.unrecordQueueAction("zzz"), false);
  RQ.recordQueueAction("answered", "c");
  RQ.completeReviewQueue();
  assert.equal(RQ.unrecordQueueAction("c"), true, "refused or undone: not answered");
  assert.equal(RQ.isReviewQueueActive(), false, "M5: the cleared session is not running under whatever the member has open now");
  assert.equal(RQ.resumeReviewQueueOnReopen("zzz"), false, "nor on another ask opened");
  assert.equal(RQ.isReviewQueueCompleted(), true);
  assert.equal(RQ.resumeReviewQueueOnReopen("c"), true, "opened again, it runs on from it");
  assert.equal(RQ.isReviewQueueActive(), true);
  assert.equal(RQ.resumeReviewQueueOnReopen("c"), false, "once");
  assert.deepEqual([RQ.reviewQueue().answered, RQ.reviewQueue().dismissed], [["a"], ["b"]]);
  assert.deepEqual(RQ.reviewQueuePosition("c", ["a", "b", "c"]), { current: 3, total: 3, done: 2 });
  RQ.exitReviewQueue();
  assert.equal(RQ.isQueueActedOn("a"), false, "no session: nothing acted on");
  assert.equal(RQ.unrecordQueueAction("a"), false);

  const v = code(read("asks/AskView.tsx"));
  // M3a (an answer landing after ← or → counts once, in the session it was sent in) is proven in Chrome below.
  assert.match(v, /if \(s\.ok\) return void landIn\(push, rqSessionId\);\s*endAtOnce\(id, token\);\s*stay\(id, token\);\s*(?:\/\/[^\n]*\n\s*)*if \(token\.over\) \{\s*dropPlace\(from\);\s*return void unsay\(taken, s\.taken\);\s*\}\s*unrecordQueueAction\(id\);/, "refused or undone: never counted, but by an answer given since");
  // M3b: ← and → step over an ask already acted on, and the bar's Previous and Next read the same order (Minor 1).
  assert.match(v, /const rqOrder = \(\) => \(rqOn\(\) \? order\(\)\.filter\(\(id\) => id === props\.id \|\| !isQueueActedOn\(id\)\) : order\(\)\);/);
  assert.match(v, /const step = \(d: number, sure = false\): void => \{\s*const o = rqOrder\(\);\s*const i = o\.indexOf\(props\.id\);/);
  assert.match(v, /canPrev=\{rqPos\(\) > 0\}\s*canNext=\{rqPos\(\) >= 0 \? rqPos\(\) < rqOrder\(\)\.length - 1 : state\(\) === "answered" \|\| !!nextReviewAsk\(lastOrder, props\.id, rqOrder\(\)\)\}/);
});

test("P2-1: each session has its own id, kept through everything done in it; a new session another", () => {
  RQ.clearReviewQueue();
  RQ.startReviewQueue(null, ["a", "b", "c"]);
  const first = RQ.reviewQueue().id;
  assert.equal(typeof first, "number");
  RQ.recordQueueAction("answered", "a");
  RQ.recordQueueAction("snoozed", "b");
  RQ.rejoinSnoozedAsk("b");
  RQ.recordQueueAction("dismissed", "b");
  RQ.completeReviewQueue();
  RQ.resumeReviewQueueOnReopen("b");
  RQ.recordQueueAction("answered", "c");
  RQ.unrecordQueueAction("c");
  RQ.syncReviewQueueRejoin(new Set(["c"]));
  RQ.syncReviewQueueRejoin(new Set(["a", "c"]));
  assert.equal(RQ.reviewQueue().id, first, "the same session throughout");
  RQ.exitReviewQueue();
  RQ.startReviewQueue(null, ["a"]);
  assert.ok(RQ.reviewQueue().id > first, "a session started again is another");
  RQ.exitReviewQueue();
  RQ.syncReviewQueueRejoin(new Set());
});

test("P2-2: a cleared session keeps an answer that leaves and comes back for Undo's resume; only asks that rejoined are said", () => {
  RQ.clearReviewQueue();
  RQ.syncReviewQueueRejoin(new Set());
  RQ.startReviewQueue(null, ["a"]);
  RQ.recordQueueAction("answered", "a");
  RQ.completeReviewQueue();
  // Answered: it leaves the asks; Undo puts it back, and the live rows land before Undo's Done reopens it.
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set()), []);
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["a"])), [], "nothing rejoined in a cleared session");
  assert.deepEqual(RQ.reviewQueue().answered, ["a"], "still counted");
  assert.equal(RQ.isReviewQueueCompleted(), true);
  assert.equal(RQ.resumeReviewQueueOnReopen("a"), true, "Undo's Done resumes the session on it");
  assert.equal(RQ.isReviewQueueActive(), true);
  assert.deepEqual(RQ.reviewQueue().answered, []);
  RQ.exitReviewQueue();
  RQ.syncReviewQueueRejoin(new Set());
});

test("Minor 2: the hints read again for a change in the ask, even with the ask itself inside a dialog; never for a menu or dialog within it", () => {
  // A tiny tree: `closest` and `contains` as the DOM does them.
  const node = (sel, parent = null) => {
    const n = { nodeType: 1, sel, parent, parentElement: parent };
    n.matches = (s) => s.split(",").map((x) => x.trim()).includes(sel);
    n.closest = (s) => { for (let x = n; x; x = x.parent) if (x.matches(s)) return x; return null; };
    n.contains = (o) => { for (let x = o; x; x = x.parent) if (x === n) return true; return false; };
    return n;
  };
  const text = (parent) => ({ nodeType: 3, parentElement: parent });
  const dialog = node('[role="dialog"]');
  const ask = node(".akv", dialog); // the ask, mounted in a dialog
  const field = node("fieldset", ask);
  const menu = node('[role="menu"]', ask);
  const hints = node(".rq-kh", ask);
  assert.equal(RQ.rqMatters({ target: field }, ask), true, "inside a dialog: the ask's own change counts");
  assert.equal(RQ.rqMatters({ target: text(field) }, ask), true, "its text too");
  assert.equal(RQ.rqMatters({ target: node("span", menu) }, ask), false, "a menu within the ask: ignored");
  assert.equal(RQ.rqMatters({ target: hints }, ask), false, "the hints themselves: ignored");
  const plain = node(".akv");
  assert.equal(RQ.rqMatters({ target: node("i", plain) }, plain), true);
  assert.equal(RQ.rqMatters({ target: node("i", node('[role="dialog"]', plain)) }, plain), false, "a dialog within the ask: ignored");
  assert.equal(RQ.rqMatters({ target: node("i", menu) }), false, "no root: every match ignored, as before");
});

test("the undone snooze: a snoozed ask that left the asks and came back rejoins the session's order, counter and next", () => {
  RQ.clearReviewQueue();
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["x"])), [], "no session: nothing");
  RQ.startReviewQueue(null, ["a", "b", "c"]);
  RQ.recordQueueAction("answered", "a");
  RQ.recordQueueAction("snoozed", "b");
  // Snoozed from the bar: still listed for a moment, then gone with its thread.
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["a", "b", "c"])), [], "never left: stays counted");
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["c"])), []);
  assert.deepEqual(RQ.reviewQueuePosition("c", ["c"]), { current: 3, total: 3, done: 2 });
  assert.equal(RQ.nextReviewAsk(["a", "b", "c"], "c", ["c"]), null);
  // Undo on the snooze's toast: b waits again.
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["b", "c"])), ["b"]);
  assert.deepEqual(RQ.reviewQueue().snoozed, []);
  assert.equal(RQ.isReviewQueueActive(), true, "the session runs on as it stood");
  assert.deepEqual(RQ.reviewQueuePosition("c", ["b", "c"]), { current: 3, total: 3, done: 1 }, "back in the counter");
  assert.equal(RQ.nextReviewAsk(["a", "b", "c"], "c", ["b", "c"]), "b", "and next");
  // An answer taken back with Undo pressed on the next ask (opened in place, no reopen from the list) rejoins too.
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["a", "b", "c"])), ["a"]);
  assert.deepEqual(RQ.reviewQueue().answered, []);
  // rejoinSnoozedAsk by itself: a completed session keeps its status, and shows no snooze undone.
  RQ.recordQueueAction("snoozed", "c");
  RQ.completeReviewQueue();
  assert.equal(RQ.rejoinSnoozedAsk("c"), true);
  assert.equal(RQ.isReviewQueueCompleted(), true);
  assert.equal(RQ.rejoinSnoozedAsk("c"), false);
  RQ.exitReviewQueue();
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set()), [], "the tracker cleared with the session");
  // A new session never inherits what the last saw leave.
  RQ.startReviewQueue(null, ["b"]);
  RQ.recordQueueAction("snoozed", "b");
  assert.deepEqual(RQ.syncReviewQueueRejoin(new Set(["b"])), [], "listed still: never rejoined from an old session's sighting");
  RQ.exitReviewQueue();
  RQ.syncReviewQueueRejoin(new Set());
  // Wired once in the model, never in settle.tsx.
  const model = code(read("model.ts"));
  assert.match(model, /createEffect\(\s*\(\) => \(reviewQueueHasActed\(\) \? new Set\(\[\.\.\.asks\(\)\.map\(\(a\) => str\(a\.id\)\), \.\.\.integrationRows\(\)\.requests\(\)\.map\(\(r\) => r\.id\)\]\) : null\),\s*\(live\) => \{\s*syncReviewQueueRejoin\(live \?\? new Set\(\)\);/);
  assert.doesNotMatch(code(read("shell/settle.tsx")), /reviewQueue|syncReviewQueueRejoin|rejoinSnoozedAsk/, "settle.tsx untouched");
});

test("R2-M4: inPath reads the key's whole way, through shadow roots, else the target's own ancestors", () => {
  const el = (sel, parent = null) => ({ matches: (s) => s.split(",").map((x) => x.trim()).includes(sel), closest(s) { for (let n = this; n; n = n.parent) if (n.matches(s)) return n; return null; }, parent });
  const dialog = el('[role="dialog"]');
  const host = el("pill-host", dialog); // a shadow host inside the dialog
  const inner = el("button"); // inside the shadow root: its own `closest` stops at the root
  const ev = (path, target = path[0] ?? null) => ({ composedPath: () => path, target });
  assert.equal(RQ.inPath(ev([inner, host, dialog, { nodeType: 9 }, globalThis]), RQ.RQ_POPUPS), true, "a dialog past a shadow root");
  assert.equal(inner.closest(RQ.RQ_POPUPS), null, "closest alone never crosses it");
  assert.equal(RQ.inPath(ev([inner, el("main")]), RQ.RQ_POPUPS), false);
  assert.equal(RQ.inPath(ev([el('[role="combobox"]')]), RQ.RQ_POPUPS), true, "a combobox too");
  assert.equal(RQ.inPath({ target: el("span", dialog) }, RQ.RQ_POPUPS), true, "no path: the target's ancestors");
  assert.equal(RQ.inPath({ composedPath: () => [], target: el("span") }, RQ.RQ_POPUPS), false);
  assert.equal(RQ.inPath({ target: null }, RQ.RQ_POPUPS), false);
  const v = code(read("asks/AskView.tsx"));
  const onKey = v.slice(v.indexOf("const onKey = (e: KeyboardEvent) => {"), v.indexOf('window.addEventListener("keydown", onKey);'));
  assert.match(onKey, /if \(inPath\(e, RQ_POPUPS\)\) return;/);
  assert.match(onKey, /if \(inPath\(e, KEEP_LIVE\)\) return;/);
  assert.doesNotMatch(onKey, /t\?\.closest\?\./, "no closest that stops at a shadow root");
});

test("R2-M1 and R2-M3: outside a session J and K in a pinned file are the file's; in one, an Escape the file left alone exits", () => {
  const v = code(read("asks/AskView.tsx"));
  assert.match(v, /if \(!rqOn\(\) && !single\) \{\s*if \(e\.key !== "Escape" && pressedIn\(e, RQ_OWN_KEYS\)\) return;\s*if \(queueKey\(e, t\)\) return;/);
  assert.match(v, /if \(rqOn\(\) && e\.key !== "Escape" && pressedIn\(e, RQ_OWN_KEYS\)\) return;/);
  // An Escape the file used (a cell's edit, a menu, Compare) is prevented, and the view's keys return on it first.
  const onKey = v.slice(v.indexOf("const onKey = (e: KeyboardEvent) => {"), v.indexOf('window.addEventListener("keydown", onKey);'));
  assert.ok(onKey.indexOf("e.defaultPrevented) return;") < onKey.indexOf('e.key !== "Escape" && pressedIn(e, RQ_OWN_KEYS)'));
});

test("M5: the keycaps and 1 to 9 on a yes or no among several questions, following the question focused", () => {
  const v = code(read("asks/AskView.tsx"));
  assert.match(v, /return k === "choice" \|\| k === "pick" \|\| \(VERDICTS\.has\(k\) && numbers\(\)\.has\(str\(q\.part\.id\)\)\);/, "as Questions.tsx draws them as options");
  assert.match(code(read("asks/Questions.tsx")), /VERDICTS\.has\(kind\) && !single\(\) \? verdicts\(\)/, "Questions.tsx: verdicts as options among several");
  assert.match(v, /const focused = rqFocusPart\(\);/);
  assert.match(v, /root\.addEventListener\("focusin", into\);\s*root\.addEventListener\("focusout", out\);/);
  assert.match(v, /if \(!isPopoutWindow\(\)\) setRqFocusPart\(partOf\(e\.target\)\);/, "on every ask open here, but in a window of its own");
  assert.match(v, /rqOptTarget=\{!isPopoutWindow\(\) && optTarget\(\) === str\(p\(\)\.id\)\}/);
});

test("M7: one fromChannel, in focusQueue.ts, re-exported by AskOrigin and used by the queue", () => {
  const fq = code(read("asks/focusQueue.ts"));
  assert.match(fq, /export function fromChannel\(thread: Row \| null \| undefined\): boolean \{\s*const origin = thread\?\.origin as Row \| null \| undefined;\s*return !!origin && typeof origin === "object" && origin\.kind === "channel";/);
  const origin = code(read("asks/AskOrigin.tsx"));
  assert.match(origin, /export \{ fromChannel \} from "\.\/focusQueue";/);
  assert.doesNotMatch(origin, /function fromChannel/);
  const rq = code(read("asks/reviewQueue.ts"));
  assert.doesNotMatch(rq, /startedOnChannel/);
  assert.match(rq, /import \{ fromChannel, groupsOf, nextOpen, queueIds \} from "\.\/focusQueue";/);
  assert.match(rq, /asks\.filter\(\(a\) => !fromChannel\(askThreads\.get\(str\(a\.thread\)\)\)\)/);
  assert.doesNotMatch(fq, /from "\.\/AskOrigin"|from "solid-js\/web"|\.css"/, "focusQueue stays pure");
});

test("M9: the hints read again only for the ask's own changes, never a pal, the hints, a menu, a dialog or a modal", () => {
  assert.equal(RQ.RQ_KEYS_IGNORED, '.pal-l1, .rq-kh, [aria-modal="true"], dialog[open], [role="menu"], [role="dialog"]');
  const bar = code(read("asks/ReviewQueueBar.tsx"));
  assert.match(bar, /new MutationObserver\(\(records\) => \{\s*if \(!records\.some\(\(m\) => rqMatters\(m, root\)\)\) return;\s*if \(!frame\) frame = requestAnimationFrame\(look\);/, "scoped to the ask's root");
});

test("M1: the Enter hint says what Enter does: nothing while What changes? is open, never its send; Compare, Answer, or nothing on a held button", () => {
  // A root drawn as `sel` answers: each selector to the elements it finds.
  const el = ({ text = "", disabled = false, drawn = true, inert = false } = {}) => ({ textContent: text, disabled, getClientRects: () => (drawn ? [{}] : []), closest: (s) => (s === "[inert]" && inert ? {} : null) });
  const rootOf = (found) => ({
    querySelector: (s) => (found[s] ?? [])[0] ?? null,
    querySelectorAll: (s) => found[s] ?? [],
  });
  const REQ = ".akp-req textarea, .akb.is-req textarea";
  const P = RQ.RQ_PRIMARY;
  assert.equal(RQ.rqEnterHint(rootOf({ [P]: [el({ text: "Approve" })] })), "Answer");
  assert.equal(RQ.rqEnterHint(rootOf({ [P]: [el({ text: " Compare changes " })] })), "Compare");
  assert.equal(RQ.rqEnterHint(rootOf({ [P]: [el({ text: "Approve all 14" })] })), "Approve all 14", "a bundle: Enter approves every change, and says so");
  assert.equal(RQ.rqEnterHint(rootOf({ [P]: [el({ text: "Send 14 answers" })] })), "Answer");
  assert.equal(RQ.rqEnterHint(rootOf({ [P]: [el({ text: "Approve", disabled: true })] })), null, "a held button: nothing said");
  assert.equal(RQ.rqEnterHint(rootOf({})), null, "no filled button: nothing said");
  // What changes? open: Enter puts the caret in it, so the hint says no press, even with a filled button beside it.
  assert.equal(RQ.rqEnterHint(rootOf({ [REQ]: [el()], [P]: [el({ text: "Approve" })] })), null, "What changes? open: no Enter");
  assert.equal(RQ.rqEnterHint(rootOf({ [REQ]: [el({ drawn: false })], [P]: [el({ text: "Approve" })] })), "Answer", "one not drawn is not open");
  assert.equal(RQ.rqEnterHint(rootOf({ [REQ]: [el({ inert: true })], [P]: [el({ text: "Approve" })] })), "Answer", "one under inert is not open");
  const field = el();
  assert.equal(RQ.openRequestField(rootOf({ [REQ]: [el({ drawn: false }), field] })), field, "the first drawn field");
  assert.equal(RQ.openRequestField(null), null);
  // The hint and the view read the one selector and the one open check: no stale lookup left in the bar.
  const bar = code(read("asks/ReviewQueueBar.tsx"));
  assert.match(bar, /enter: rqEnterHint\(root\),/);
  assert.doesNotMatch(bar, /\.btn\.pri"/, "no primary selector of the bar's own");
  const v = code(read("asks/AskView.tsx"));
  assert.match(v, /function focusOpenRequest\(root: ParentNode \| null \| undefined\): boolean \{\s*const field = openRequestField\(root\);/);
});

// The palette's own module, with the queue's state it reads (one copy of each, shared).
globalThis.__rqpOpened = [];
const [RQP_Q, RQP, CMD] = await loadMany(["asks/reviewQueue", "asks/reviewQueuePalette", "search/commands"], {
  "./openAsk": "const openAsk = (id, opts) => void globalThis.__rqpOpened.push([id, opts]); const onAskOpenedFromList = () => () => {};",
  "../route": "const place = () => ({ project: null, screen: { kind: 'needs' } });",
});

test("Quick review in ⌘K: its contract, where it lands on an empty open, its fallback to Home, its count, and its run", () => {
  const asks = [ask("h1", { project: "p1", blocking: true }), ask("h2", { project: "p1" }), ask("h3", { project: "p2" }), ask("ch", { project: "p1", thread: "t-ch" })];
  const threads = new Map([["t-ch", { id: "t-ch", origin: { kind: "channel" } }]]);
  let live = asks;
  const read = { asks: () => live, askThreads: () => threads, projectOf: (a) => a.project ?? "" };
  const ctxOf = (over = {}) => ({ project: "p1", screen: "needs", thread: null, theme: "dark", shown: "dark", asks: { count: 3, first: { id: "h1", project: "p1" } }, deliverable: { beside: false, screen: false }, idle: [], apple: true, newShortcutWorks: false, ...over });
  CMD.resetPaletteRegistry();
  RQP_Q.clearReviewQueue();
  const off = RQP.registerQuickReviewPaletteCommand(read);

  // On a project's Inbox with asks waiting there: offered on an empty open, first, with that Inbox's count.
  const inbox = ctxOf();
  const cmds = CMD.paletteCommands(inbox);
  const qr = cmds.find((c) => c.id === "asks.quick-review");
  assert.ok(qr, "offered");
  assert.equal(qr.title, "Quick review");
  assert.equal(qr.icon, "i-ask");
  assert.deepEqual([...qr.keywords], ["quick", "review", "asks", "ask", "triage", "waiting", "answer", "focus"]);
  assert.ok(!qr.keywords.includes("inbox"), "Go to → Inbox stays uncontested");
  assert.deepEqual([qr.meta, qr.contextual, qr.offer], ["2 waiting", true, "both"], "never a channel thread's ask");
  assert.equal(CMD.emptyActions(cmds, inbox, new Map())[0].id, "asks.quick-review", "Inbox: row 1");

  // On a thread: after the thread's own, right above Jump to next waiting Ask, inside the empty open's cut (`EMPTY_ACTIONS_LIMIT`, frecency aside).
  const thread = ctxOf({ screen: "thread", thread: { id: "t1", title: "T", project: "p1", pinned: false, movable: true } });
  const tc = CMD.paletteCommands(thread);
  const ids = CMD.emptyActions(tc, thread, new Map([["new", 50], ["settings", 40], ["asks.next", 30]])).map((c) => c.id);
  assert.deepEqual(ids.slice(0, 4), ["thread.pin", "thread.move", "deliverable.panel", "asks.quick-review"], `thread: row 4 (${J(ids)})`);
  assert.ok(ids.length <= CMD.EMPTY_ACTIONS_LIMIT && ids.includes("asks.quick-review"));
  assert.deepEqual(CMD.emptyActions(tc, thread, new Map()).slice(3, 5).map((c) => c.id), ["asks.quick-review", "asks.next"], "directly above Jump to next waiting Ask");
  // Words: "quick" finds it first; "inbox" never does.
  assert.equal(CMD.matchCommands(tc, "quick")[0]?.id, "asks.quick-review");
  assert.equal(CMD.matchCommands(tc, "review")[0]?.id, "asks.quick-review");
  assert.ok(!CMD.matchCommands(tc, "inbox").some((c) => c.id === "asks.quick-review"));

  // A project with none waiting: Home's asks, every place's.
  const quiet = ctxOf({ project: "p3" });
  const q3 = CMD.paletteCommands(quiet).find((c) => c.id === "asks.quick-review");
  assert.deepEqual([q3.meta, q3.contextual, q3.offer], ["3 waiting", true, "both"]);
  q3.run(quiet, { toast: () => assert.fail("no toast") });
  assert.deepEqual(globalThis.__rqpOpened.at(-1), ["h1", { fromList: true, project: null }], "started over Home's Inbox");
  assert.equal(RQP_Q.reviewQueue().project, null);
  RQP_Q.exitReviewQueue();

  // Home's own Inbox: its asks when any wait there, else every place's.
  const own = ctxOf({ project: null, homeInbox: true });
  assert.equal(CMD.paletteCommands(own).find((c) => c.id === "asks.quick-review").meta, "3 waiting", "none of Home's: every place's");
  live = [...asks, ask("h4", { project: "" })];
  const qh = CMD.paletteCommands(own).find((c) => c.id === "asks.quick-review");
  assert.equal(qh.meta, "1 waiting");
  qh.run(own, { toast: () => assert.fail("no toast") });
  assert.deepEqual(globalThis.__rqpOpened.at(-1), ["h4", { fromList: true, project: null, home: true }]);
  RQP_Q.exitReviewQueue();
  live = asks;

  // Home itself.
  assert.equal(CMD.paletteCommands(ctxOf({ project: null, screen: "home" })).find((c) => c.id === "asks.quick-review").meta, "3 waiting");

  // Run reads the asks afresh: one answered since the palette drew is never opened.
  const drawn = CMD.paletteCommands(inbox).find((c) => c.id === "asks.quick-review");
  live = asks.filter((a) => a.id !== "h1");
  drawn.run(inbox, { toast: () => assert.fail("no toast") });
  assert.deepEqual(globalThis.__rqpOpened.at(-1), ["h2", { fromList: true, project: "p1" }], "the first still waiting, in the place shown");
  assert.equal(RQP_Q.isReviewQueueActive(), true);
  // In a running session on the Inbox: never offered again; elsewhere it is (a restart from a thread).
  assert.equal(CMD.paletteCommands(inbox).some((c) => c.id === "asks.quick-review"), false);
  assert.equal(CMD.paletteCommands(thread).some((c) => c.id === "asks.quick-review"), true);
  RQP_Q.exitReviewQueue();

  // None waiting: for words alone, saying Inbox clear, and a toast if run.
  live = [];
  const none = CMD.paletteCommands(inbox);
  const q0 = none.find((c) => c.id === "asks.quick-review");
  assert.deepEqual([q0.meta, q0.contextual, q0.offer], ["Inbox clear", false, "query"]);
  assert.ok(!CMD.emptyActions(none, inbox, new Map()).some((c) => c.id === "asks.quick-review"), "never on an empty open");
  assert.equal(CMD.matchCommands(none, "quick")[0]?.id, "asks.quick-review", "still found by words");
  const toasts = [];
  const before = globalThis.__rqpOpened.length;
  q0.run(inbox, { toast: (t) => toasts.push(t) });
  assert.deepEqual(toasts, ["No asks waiting"]);
  assert.equal(globalThis.__rqpOpened.length, before, "nothing opened");
  assert.equal(RQP_Q.reviewQueue(), null, "no session");

  // Taken away again.
  off();
  assert.equal(CMD.paletteCommands(inbox).some((c) => c.id === "asks.quick-review"), false);
  CMD.resetPaletteRegistry();
});

test("Quick review in ⌘K: registered by the model, disposed with it; zero Review queue words; none of the waves' files touched", () => {
  const model = code(read("model.ts"));
  const make = model.slice(model.indexOf("export function makeModel()"), model.indexOf("/** How a thread's claim"));
  assert.match(make, /onCleanup\(registerQuickReviewPaletteCommand\(\{ asks, askThreads, projectOf, requests: [^\n]* \}\)\);/);
  const pal = read("asks/reviewQueuePalette.ts");
  assert.match(pal, /registerPaletteCommandProvider\(QUICK_REVIEW_ID, /);
  assert.match(pal, /export const QUICK_REVIEW_ID = "asks\.quick-review";/);
  for (const f of ["asks/reviewQueuePalette.ts", "asks/focusQueue.ts", "asks/AskOrigin.tsx", "model.ts"]) {
    assert.doesNotMatch(code(read(f)), /review queue|queue cleared/i, `${f}: no user-facing "review queue"`);
  }
  assert.ok(!pal.includes("·"), "no mid-dot");
  // The palette's own files are left to their waves: nothing of Quick review's is written into them.
  assert.doesNotMatch(read("search/commands.ts"), /quick-review|Quick review/);
  assert.doesNotMatch(read("search/Search.tsx"), /quick-review|registerQuickReview/);
});

// ---- The page ----------------------------------------------------------------------------------------------------------

const { openApp } = await import("./browser.mjs");
const { cmd, rows, registerKept, uploadKept, hubRead } = await import("./deliverables-seed.mjs");
const { withHubEnv } = await import("./integrations-live-node.mjs");

const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const SHOWN = `(() => { const m = [...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0); return m ? m.dataset.ask : null; })()`;
const IN_QUEUE = `!!document.querySelector('.main.akv[data-review-queue]')`;
const POS = `document.querySelector('.main.akv[data-review-queue] .rq-pos')?.textContent.replace(/\\s+/g, ' ').replace('Ask ', '').replace(' of ', ' ').trim()`;
const KEYS = {
  Enter: { key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 },
  Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 },
  ArrowRight: { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 },
  ArrowLeft: { key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 },
  ArrowDown: { key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 },
};
for (const c of "123456789") KEYS[c] = { key: c, code: `Digit${c}`, text: c, windowsVirtualKeyCode: c.charCodeAt(0) };
for (const c of "nsjk") KEYS[c] = { key: c, code: `Key${c.toUpperCase()}`, text: c, windowsVirtualKeyCode: c.toUpperCase().charCodeAt(0) };
/** A key pressed and let go by the browser's own keyboard, at what has the focus. */
const press = async (app, name) => {
  const k = KEYS[name];
  await app.send("Input.dispatchKeyEvent", { type: k.text ? "keyDown" : "rawKeyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k.key, code: k.code, windowsVirtualKeyCode: k.windowsVirtualKeyCode });
};
const blur = (app) => app.run(`(document.activeElement?.blur?.(), true)`);
const askState = (app, id) => rows(app.hub, "ask").find((a) => a.id === id)?.state;
const errorsOf = (app) => app.said.filter((s) => s.level === "error" && !s.text.startsWith("[network]")).map((s) => s.text.slice(0, 300));

function world(app, name) {
  const project = made(cmd(app.hub, "project.create", { name }));
  assert.ok(project, "the project");
  const thread = made(cmd(app.hub, "thread.create", { project, title: `${name}: the thread` }));
  assert.ok(thread, "the thread");
  return { project, thread };
}
function newThread(app, project, title) {
  const thread = made(cmd(app.hub, "thread.create", { project, title }));
  assert.ok(thread, title);
  return thread;
}
function raise(app, thread, title, extra = {}) {
  cmd(
    app.hub,
    "ask.raise",
    {
      title,
      context: "The launch needs a day before Friday.",
      parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }, { id: "tue", label: "Tuesday", consequence: "After the review." }], recommended: "fri" }],
      ...extra,
    },
    thread,
  );
  const id = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
  assert.ok(id, `${title} raised`);
  return id;
}
const inbox = async (app, project) => {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  await app.until(`!!document.querySelector('.main.akn')`, 20_000);
};
/** The session started from the Inbox's button, as the member starts it; the first ask on screen. */
async function startFromInbox(app, project, count) {
  await inbox(app, project);
  // A phone's Inbox has its own button, with no count on it.
  await app.until(`!!document.querySelector('.main.akn.mbi .mbi-rq') || document.querySelector('.main.akn .rq-go .rq-cnt')?.textContent.trim() === ${J(String(count))}`, 20_000);
  await app.run(`document.querySelector('.main.akn.mbi .mbi-rq, .main.akn .rq-go').click()`);
  await app.until(IN_QUEUE, 20_000);
  const first = await app.run(SHOWN);
  // Its title is in the article, or on a phone in the page's head.
  await app.until(`!!${view(first)}?.querySelector('.akv-a') && !!${view(first)}.querySelector('.akv-t')`, 20_000);
  return first;
}
/**
 * Waits for what the app does on a frame (the press guard's start, a row's measure, the hints). A busy machine's Chrome
 * may draw no frame for half a minute while the page still answers, and the app can do none of these before one. So `ms`
 * is time in which frames are drawn: a gap between two counts as 100ms of it at most. `STALLED_MS` ends a page that
 * draws none at all.
 */
const STALLED_MS = 100_000;
async function untilDrawn(app, expression, ms = 10_000) {
  await app.run(`(() => {
    const c = (window.__drawn = { ms: 0, frames: 0, on: true });
    let last = performance.now();
    const frame = () => {
      const now = performance.now();
      c.ms += Math.min(now - last, 100);
      c.frames++;
      last = now;
      if (c.on) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    return true;
  })()`);
  try {
    const got = await app.until(`(() => { const v = ${expression}; return v || __drawn.ms > ${ms} ? { v, frames: __drawn.frames } : null; })()`, STALLED_MS);
    if (!got.v) throw new Error(`not in time, ${got.frames} frames drawn: ${expression}`);
    return got.v;
  } finally {
    await app.run(`(__drawn.on = false, true)`).catch(() => {});
  }
}
/** The ask has been in its place past the 400ms guard. */
const settled = (app, id) => untilDrawn(app, `__pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now())`);
/** Its row in the list has. */
const rowSettled = (app, id) => untilDrawn(app, `__pillFocus.pressCounts(${J(`row:${id}`)}, performance.now())`);
const checked = (app, id) => app.run(`[...(${view(id)}?.querySelectorAll('.akq[data-rq-opt-target] fieldset.aop label.aop-o > input') ?? [])].map((i) => i.checked).slice(0, 3)`);

test("a session from the Inbox: the bar, 1 to 9 pick, N focuses, Enter answers past the guard, Enter on a control is the control's, S snoozes and moves on, Escape leaves", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue session");
    const solo = newThread(app, project, "Queue session: snoozed alone");
    // Newest first: c, b (one thread), then a alone in its own (S snoozes a thread, so it takes no other ask with it).
    const a = raise(app, solo, "Pick the venue day");
    const b = raise(app, thread, "Pick the release day");
    const c = raise(app, thread, "Pick the review day");
    const d = raise(app, thread, "Pick the retro day");

    step("the Inbox's button, with how many wait");
    const first = await startFromInbox(app, project, 4);
    assert.equal(first, d, "the newest first");
    // The hints are read from the ask as drawn, again a frame after each change of it (`ReviewQueueKeys`): its options,
    // its button and its comment field may be drawn after its title.
    const KEYS_SAID = ["Pick", "Enter", "Snooze", "Comment", "Move", "Esc"];
    await untilDrawn(app, `${J(KEYS_SAID)}.every((w) => ${view(first)}?.querySelector('.akv-end > .rq-kh')?.textContent.includes(w))`);
    const bar = await app.run(`(() => { const v = ${view(first)}; const kh = v.querySelector('.akv-end > .rq-kh'); return {
      pos: ${POS}, stepper: !!v.querySelector('.akv-sp'), oldKeys: !!v.querySelector('.akv-kh'), trail: !!v.querySelector('.u-cr'),
      row: [...v.querySelectorAll('.akv-nav :is(button, .rq-name, .rq-pos, .rq-kh)')].map((e) => e.classList.contains('ib') ? e.getAttribute('aria-label') : [...e.classList].at(-1)),
      dir: v.querySelector('.rq-pos').getAttribute('dir'),
      keys: kh && getComputedStyle(kh).display !== 'none' ? kh.textContent.replace(/\\s+/g, ' ').trim() : null,
      cap: getComputedStyle(v.querySelector('.akq[data-rq-opt-target] fieldset.aop label.aop-o'), '::after').content,
      exit: v.querySelector('.rq-exit')?.getAttribute('aria-label'), snooze: !!v.querySelector('.rq-snz'),
    }; })()`);
    step(`bar: ${J(bar)}`);
    assert.equal(bar.pos, "1 / 4");
    assert.equal(bar.stepper, false, "the bar in the stepper's place");
    assert.equal(bar.oldKeys, false);
    assert.equal(bar.trail, false, "no trail: Close is the way out");
    assert.deepEqual(bar.row, ["Exit quick review", "Previous ask", "Next ask", "rq-name", "rq-pos", "Snooze", "rq-kh"], "in the order it is read");
    assert.equal(bar.dir, "ltr");
    assert.ok(bar.keys && KEYS_SAID.every((w) => bar.keys.includes(w)), `the keys: ${bar.keys}`);
    assert.ok(!bar.keys.includes("·"));
    assert.notEqual(bar.cap, "none", "1 to 9 drawn on the options");
    assert.equal(bar.exit, "Exit quick review");
    assert.equal(bar.snooze, true);

    step("right to left: the row mirrors, the count still reads 1 / 4, its room before it");
    const rtl = await app.run(`(() => { document.documentElement.dir = 'rtl'; const v = ${view(first)}, box = (s) => v.querySelector(s).getBoundingClientRect(), pos = v.querySelector('.rq-pos');
      const nums = [...pos.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim()).map((n) => { const r = document.createRange(); r.selectNode(n); return r.getBoundingClientRect().left; });
      const got = { across: ['.rq-exit', '.rq-prev', '.rq-next', '.rq-name', '.rq-pos', '.rq-snz'].map((s) => box(s).left), nums, room: box('.rq-name').left - box('.rq-pos').right, turned: getComputedStyle(v.querySelector('.rq-prev svg')).transform };
      document.documentElement.removeAttribute('dir'); return got; })()`);
    assert.deepEqual(rtl.across, [...rtl.across].sort((a, b) => b - a), `from the right: ${J(rtl)}`);
    assert.ok(rtl.nums.length === 2 && rtl.nums[0] < rtl.nums[1], `where it stands, then how many: ${J(rtl)}`);
    assert.ok(Math.abs(rtl.room - 8) <= 0.5, `8px between the name and the count: ${J(rtl)}`);
    assert.equal(rtl.turned, "matrix(-1, 0, 0, 1, 0, 0)", "the steps' marks turned");

    step("2 picks Monday, never sends; 2 again keeps it; 1 picks Friday");
    await settled(app, d);
    await blur(app);
    await press(app, "2");
    await app.until(`${J(J([false, true, false]))} === JSON.stringify([...(${view(d)}?.querySelectorAll('.akq[data-rq-opt-target] fieldset.aop label.aop-o > input') ?? [])].map((i) => i.checked).slice(0, 3))`, 3000);
    await press(app, "2");
    await sleep(200);
    assert.deepEqual(await checked(app, d), [false, true, false]);
    await press(app, "9");
    await sleep(200);
    assert.deepEqual(await checked(app, d), [false, true, false], "no ninth option: nothing");
    await press(app, "1");
    await sleep(200);
    assert.deepEqual(await checked(app, d), [true, false, false]);
    assert.equal(askState(app, d), "open", "a pick never sends");
    assert.equal(await app.run(SHOWN), d);

    step("N: the comment field focused, the key never typed into it");
    await blur(app);
    await press(app, "n");
    await app.until(`document.activeElement?.tagName === 'TEXTAREA' && !!document.activeElement.closest('.main.akv')`, 3000);
    assert.equal(await app.run(`document.activeElement.value`), "", "no n typed");
    step("in the field, the keys are the field's: 1 and s are typed, nothing picked, no menu");
    await press(app, "2");
    await press(app, "s");
    await sleep(200);
    assert.equal(await app.run(`document.activeElement.value`), "2s");
    assert.deepEqual(await checked(app, d), [true, false, false]);
    assert.equal(await app.run(`!!document.querySelector('[role="menu"]')`), false);
    await app.run(`(() => { const t = document.activeElement; const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set; set.call(t, ''); t.dispatchEvent(new Event('input', { bubbles: true })); t.blur(); return true; })()`);

    step("Enter on Next (a control) is Next's: the queue steps, nothing is answered");
    await app.run(`(${view(d)}.querySelector('.rq-next').focus(), true)`);
    await press(app, "Enter");
    await app.until(`${SHOWN} === ${J(c)}`, 10_000);
    assert.equal(askState(app, d), "open", "Enter on a button never answered the ask");
    assert.equal(await app.run(POS), "2 / 4");
    step("← steps back");
    await blur(app);
    await press(app, "ArrowLeft");
    await app.until(`${SHOWN} === ${J(d)}`, 10_000);

    step("Enter: the ask's own filled button, past the guard: answered, the next opens by itself");
    await settled(app, d);
    await blur(app);
    const pressed = await app.run(`performance.now()`);
    await press(app, "Enter");
    await app.until(`${SHOWN} === ${J(c)}`, 15_000);
    for (let i = 0; i < 40 && askState(app, d) === "open"; i++) await sleep(250);
    assert.equal(askState(app, d), "answered");
    assert.equal(await app.run(POS), "2 / 4", "monotonic: one done, the second of four");

    step("Enter at once on the ask its answer brought: the guard against a bounce holds it");
    assert.equal(await app.run(`(__pillFocus.placed.get(${J(`ask:${c}`)}) ?? 0) >= ${pressed}`), true, "the advance itself had the incoming ask wait");
    // A key of a session, once its hints say so. How long after the advance a slow machine presses is its own affair, so
    // the time is set here: the guard's clock reads the very press as begun 1ms before one counts.
    await untilDrawn(app, `!!${view(c)}?.querySelector('.akv-end > .rq-kh')?.textContent.includes('Enter')`);
    await app.run(`(() => {
      window.__held = null;
      addEventListener('keydown', (e) => { if (e.key === 'Enter') __pillFocus.placed.set(${J(`ask:${c}`)}, e.timeStamp + 1); }, { capture: true, once: true });
      addEventListener('keydown', (e) => { window.__held = [e.key, e.isTrusted, e.defaultPrevented]; }, { once: true });
      return true;
    })()`);
    await press(app, "Enter");
    await sleep(700);
    assert.deepEqual(await app.run(`window.__held`), ["Enter", true, true], "the press reached the queue, which took it");
    assert.equal(askState(app, c), "open", "a press right after the advance never answers the incoming ask");
    assert.equal(await app.run(SHOWN), c);

    step("→ steps on to b; S opens Snooze with the focus on its first preset; ↓ and Enter alone snooze its thread (and c with it), and the queue moves on to a");
    await blur(app);
    await press(app, "ArrowRight");
    await app.until(`${SHOWN} === ${J(b)}`, 10_000);
    await blur(app);
    await press(app, "s");
    await app.until(`[...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length > 0) && !!document.activeElement?.closest('[role="menu"]')`, 5000);
    await press(app, "ArrowDown");
    await app.until(`document.activeElement?.getAttribute('role') === 'menuitem' && [...document.querySelectorAll('[role="menuitem"]')].filter((m) => m.getClientRects().length > 0).indexOf(document.activeElement) === 1`, 3000);
    await press(app, "Enter");
    await app.until(`${SHOWN} === ${J(a)}`, 15_000);
    await app.until(`[...document.querySelectorAll('.u-toast-item')].some((t) => /Snoozed until/.test(t.textContent))`, 10_000);
    assert.equal(askState(app, b), "open", "snoozed, never answered");
    const q = await app.run(`({ ...__pillReviewQueue.reviewQueue() })`);
    assert.deepEqual([q.answered, q.snoozed], [[d], [b]]);

    step("Escape: the session left, back on the list");
    await blur(app);
    await press(app, "Escape");
    await app.until(`!!document.querySelector('.main.akn') && !document.querySelector('.main.akv')`, 10_000);
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue()`), null);
    assert.equal(askState(app, a), "open");

    step("the ask opened from the list afterwards: no bar, the stepper as before");
    await app.until(`!!document.querySelector(${J(`.main .akrl > li[data-ask-id="${a}"] .ar`)})`, 10_000);
    await rowSettled(app, a);
    await app.run(`document.querySelector(${J(`.main .akrl > li[data-ask-id="${a}"] .ar`)}).click()`);
    await app.until(`!!${view(a)}?.querySelector('.akv-a')`, 10_000);
    assert.equal(await app.run(`({ q: !!document.querySelector('.main.akv[data-review-queue]'), bar: !!document.querySelector('.rq-bar'), sp: !!document.querySelector('.main.akv .akv-sp') })`).then(J), J({ q: false, bar: false, sp: true }));
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

/** A script approval: a routine that runs a program, proposed by a thread outside any project (Home's Inbox has its ask). */
function proposeScript(app, name) {
  const thread = made(cmd(app.hub, "thread.create", { title: `${name}: the proposer` }));
  assert.ok(thread, "the proposer");
  cmd(
    app.hub,
    "routine.propose",
    {
      scope: { kind: "workspace" },
      name,
      note: "Moves finished PDFs out of Downloads every hour.",
      when: { kind: "every", interval: 3_600_000 },
      does: { kind: "script", script: { kind: "inline", interpreter: "/bin/sh", content: "echo sorted\n" } },
      settings: { ends: { kind: "never" }, limits: { per_day: 24 } },
    },
    thread,
  );
  const id = rows(app.hub, "ask").find((a) => a.thread === thread && a.state === "open")?.id;
  assert.ok(id, `${name}: the script approval`);
  return id;
}

/** A finger: touch on, nothing that hovers (an iPad's or a phone's). */
async function coarse(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

// N on a bar under 700px of ask (itm_01MAFHJQSPHD6X5H7WY88VE5E2): the comment is folded to its icon there
// (`commentFold.ts`, `asks-focus.css`), so N opens it first, then puts the caret in it; an opened one is focused again,
// never folded shut; Escape in it empty folds it back and leaves the session running; words typed go with the answer.
// A script approval has a bar and a fold of its own (`scriptFold`, `.akv-scb` in AskView.tsx): the same, once, at 680.
for (const at of [
  { name: "a narrow desktop", width: 680, height: 900, hover: true, phone: false },
  { name: "a script approval, a narrow desktop", width: 680, height: 900, hover: true, phone: false, script: true },
  { name: "an iPad", width: 834, height: 1194, hover: false, phone: false },
  { name: "a phone", width: 390, height: 844, hover: false, phone: true },
]) {
  test(`N on ${at.name} (${at.width}x${at.height}): the folded comment opened and focused, never typed in, never folded shut by N again; Escape folds it, the comment goes with the answer`, async (t) => {
    const app = await openApp({ width: at.width, height: at.height, hover: at.hover, signal: t.signal });
    await app.listen();
    try {
      if (!at.hover) await coarse(app);
      assert.equal(await app.run(`matchMedia('(any-hover: none)').matches`), !at.hover, "the pointer asked for");
      let id;
      if (at.script) {
        id = proposeScript(app, `Sort the downloads at ${at.width}`);
        step("a session over the script approval alone, in Home's Inbox (the seed's own asks wait there too)");
        await inbox(app, null);
        assert.equal(await app.run(`__pillReviewQueue.startReviewQueue(null, ${J([id])})`), true);
      } else {
        const { project, thread } = world(app, `Fold ${at.width}`);
        id = raise(app, thread, `Pick the launch day at ${at.width}`);
        step(at.phone ? "the phone's Inbox: Quick review" : "the Inbox: Quick review");
        await inbox(app, project);
        const go = at.phone ? ".main.akn.mbi .mbi-rq" : ".main.akn .rq-go";
        await app.until(`!!document.querySelector(${J(go)})?.getClientRects().length`, 20_000);
        await app.run(`document.querySelector(${J(go)}).click()`);
      }
      await app.until(IN_QUEUE, 20_000);
      await app.until(`${SHOWN} === ${J(id)}`, 20_000);
      await app.until(`!!${view(id)}?.querySelector('.akb .akb-row')`, 20_000);
      assert.equal(await app.run(`!!${view(id)}.querySelector('.akb.akv-scb .akb-row')`), !!at.script, "the script approval's own bar, on one alone");
      // The ask's title takes a focus left on the page for 1.5 s after it opens: N is pressed after that, as a person would.
      await settled(app, id);
      await sleep(1700);
      const state = () =>
        app.run(`(() => { const v = ${view(id)}; const row = v?.querySelector('.akb .akb-row'); const cm = row?.querySelector(':scope > .akb-acts > .akb-cm'); const f = v?.querySelector('.akb textarea'); const a = document.activeElement;
          return { fold: !!row && row.hasAttribute('data-fold'), icon: !!cm && cm.getClientRects().length > 0, field: !!f && f.getClientRects().length > 0, focus: a === f ? 'field' : a === cm ? 'icon' : (a?.tagName ?? null), value: f?.value ?? null, queue: ${IN_QUEUE}, shown: ${SHOWN}, ask: Math.round(v?.querySelector('.akv-b')?.getBoundingClientRect().width ?? 0) }; })()`);
      const until = (want, what) =>
        app.until(`(() => { const v = ${view(id)}; const row = v?.querySelector('.akb .akb-row'); const cm = row?.querySelector(':scope > .akb-acts > .akb-cm'); const f = v?.querySelector('.akb textarea');
          return !!row && row.hasAttribute('data-fold') === ${want.fold} && !!f && (f.getClientRects().length > 0) === ${want.field} && (document.activeElement === f) === ${want.focused}; })()`, 5000).catch(async (e) => { throw new Error(`${what}: ${e.message} ${J(await state())}`); });

      step("folded at first: the icon on screen, the field away");
      const first = await state();
      step(`first: ${J(first)}`);
      assert.ok(first.ask > 0 && first.ask < 700, `the ask is under 700px: ${first.ask}`);
      assert.deepEqual([first.fold, first.icon, first.field], [true, true, false], J(first));

      step("N: opened, the caret in it, no n typed");
      await blur(app);
      await press(app, "n");
      await until({ fold: false, field: true, focused: true }, "N opens the folded comment");
      assert.equal(await app.run(`document.activeElement.value`), "", "no n typed");
      assert.equal((await state()).icon, true, "the icon stays, as the toggle that folds it back");

      step("blurred, N again: still open, focused again, never folded shut");
      await blur(app);
      await sleep(150);
      assert.equal((await state()).fold, false, "a blur folds nothing opened");
      await press(app, "n");
      await until({ fold: false, field: true, focused: true }, "N again on the opened comment");
      await sleep(200);
      assert.deepEqual(await state().then((s) => [s.fold, s.field, s.focus, s.value]), [false, true, "field", ""], "still open after N again");

      step("Escape in the empty field: folded back to its icon, the session still running");
      await press(app, "Escape");
      await until({ fold: true, field: false, focused: false }, "Escape folds the empty comment");
      await sleep(200);
      const esc = await state();
      assert.equal(esc.queue, true, "Escape in the field never leaves Quick review");
      assert.equal(esc.shown, id);
      assert.equal(esc.focus, "icon", "the focus on the icon");

      step(`N, words typed, ${at.script ? "" : "1 and "}Enter: the comment goes with the answer`);
      await press(app, "n");
      await until({ fold: false, field: true, focused: true }, "N opens it again");
      await app.send("Input.insertText", { text: "Only if the venue holds." });
      await app.until(`document.activeElement?.value === "Only if the venue holds."`, 3000);
      await blur(app);
      await sleep(150);
      assert.equal((await state()).fold, false, "words held: never folded");
      if (!at.script) {
        await press(app, "1");
        await app.until(`${J(J([true, false, false]))} === JSON.stringify([...(${view(id)}?.querySelectorAll('.akq[data-rq-opt-target] fieldset.aop label.aop-o > input') ?? [])].map((i) => i.checked).slice(0, 3))`, 3000);
        await blur(app);
      }
      await press(app, "Enter");
      let answer = null;
      for (let i = 0; i < 60 && !answer; i++) {
        answer = rows(app.hub, "ask").find((a) => a.id === id && a.state === "answered")?.parts?.[0]?.answer ?? null;
        if (!answer) await sleep(250);
      }
      assert.ok(answer, `answered: ${J(await state())}`);
      assert.equal(answer.note, "Only if the venue holds.", J(answer));
      assert.deepEqual(answer.value, at.script ? { kind: "yes" } : { kind: "chosen", options: ["fri"] }, J(answer));
      assert.deepEqual(errorsOf(app), [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

test("Queue cleared: the counts as tokens, then Undo on the last answer resumes the session on it; leaving forgets it", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue cleared");
    const x = raise(app, thread, "Pick the launch day");
    const y = raise(app, thread, "Pick the demo day");
    const first = await startFromInbox(app, project, 2);
    assert.equal(first, y);
    await settled(app, y);
    await blur(app);
    await press(app, "Enter");
    await app.until(`${SHOWN} === ${J(x)}`, 15_000);
    await settled(app, x);
    await blur(app);
    await press(app, "Enter");
    step("the last answered: the list, with Queue cleared");
    await app.until(`!!document.querySelector('.main.akn .rq-done')`, 15_000);
    const done = await app.run(`(() => { const p = document.querySelector('.main.akn .rq-done'); return { h: p.querySelector('.rq-done-h').textContent.trim(), t: [...p.querySelectorAll('.rq-done-t > li')].map((l) => l.textContent.trim()), acts: [...p.querySelectorAll('button')].map((b) => b.textContent.trim()), text: p.textContent, nil: !!document.querySelector('.main.akn p.nil'), go: !!document.querySelector('.main.akn .rq-go') }; })()`);
    step(`panel: ${J(done)}`);
    assert.equal(done.h, "All clear");
    assert.deepEqual(done.t, ["2 answered"]);
    // Alone in the Inbox, there is nothing under it to go back to: no button (Wave N9e).
    assert.deepEqual(done.acts, []);
    assert.ok(!done.text.includes("·"));
    assert.equal(done.nil, false, "never Nothing in your Inbox under it");
    assert.equal(done.go, false, "no Review queue with nothing waiting");
    await app.until(`document.activeElement?.classList.contains('rq-done-h')`, 3000);

    step("Undo on the last answer: the ask back, the session running on it");
    const UNDO = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) button')].find((b) => /^Undo/.test(b.textContent.trim()))`;
    await app.until(`!!${UNDO}`, 10_000);
    // Every counter drawn from the press on: the ask opens before its row is back in the page's copy, and the counter
    // must hold through that gap ("1 / 1" was drawn for some 40 to 100 ms).
    await app.run(`(() => { const seen = (globalThis.__rqPosSeen = []); const read = () => { const p = ${POS}; if (p && seen.at(-1) !== p) seen.push(p); }; new MutationObserver(read).observe(document.body, { childList: true, subtree: true, characterData: true }); })()`);
    await app.run(`${UNDO}.click()`);
    await app.until(`${SHOWN} === ${J(x)} && ${IN_QUEUE}`, 20_000);
    for (let i = 0; i < 40 && askState(app, x) !== "open"; i++) await sleep(250);
    assert.equal(askState(app, x), "open");
    assert.equal(await app.run(POS), "2 / 2");
    assert.equal(await app.run(`__pillReviewQueue.isReviewQueueActive()`), true);

    step("answered again: cleared again; leaving the Inbox forgets it");
    await settled(app, x);
    await blur(app);
    await press(app, "Enter");
    await app.until(`!!document.querySelector('.main.akn .rq-done')`, 15_000);
    assert.deepEqual(await app.run(`__rqPosSeen`), ["2 / 2"], "the counter never dropped, from Undo through the row's return to the second answer");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!document.querySelector('.main.akn')`, 5000);
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue()`), null);
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("Enter never sends past a gate: a secret ask focuses its field, a pinned file changed since opens Compare, a modal keeps every key", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue gates");
    // A pinned file the thread changed since it was pinned: its answer is Compare first, never Approve.
    const bytes = Buffer.from("# Launch note\n\n- Ships Friday\n", "utf8");
    const deliverable = registerKept(app.hub, { project, thread, name: "Launch note.md", mime: "text/markdown", bytes });
    const d0 = hubRead(app.hub, "deliverables.get", { deliverable });
    const head = d0?.head?.id ?? d0?.deliverable?.head_revision ?? null;
    assert.ok(head, "the head");
    const pinned = raise(app, thread, "Sign off the launch note", { parts: [{ id: "ok", kind: "approve", action: "Ship the launch note", does: "Publishes it.", where: "dev", undo: "Nothing to undo." }] });
    cmd(app.hub, "deliverable.pin", { ask: pinned, deliverables: [{ deliverable, revision: head }] });
    const next = Buffer.from("# Launch note\n\n- Ships Monday\n", "utf8");
    const att = uploadKept(app.hub, "Launch note.md", "text/markdown", next);
    cmd(app.hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(next).digest("hex"), byte_size: next.length, summary: "Monday now", expect_head: head }, thread);

    // Raised after the pinned ask: the newest, first in the Inbox order the queue steps through.
    const name = `RQ_TOKEN_${Date.now().toString(36).toUpperCase()}`;
    cmd(app.hub, "ask.raise", { thread, title: "Add the release token", context: "The release needs it.", parts: [{ id: "s", kind: "secret", name, what: "A token to push the release with" }] }, thread);
    const secret = rows(app.hub, "ask").find((a) => a.title === "Add the release token" && a.state === "open")?.id;
    assert.ok(secret, "the secret ask");

    step("a session over the secret ask, then the pinned one");
    await inbox(app, project);
    await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J([secret, pinned])})`);
    await app.until(`${SHOWN} === ${J(secret)} && ${IN_QUEUE}`, 20_000);
    await app.until(`!!${view(secret)}?.querySelector('.um-secret-in')`, 20_000);
    await settled(app, secret);
    await blur(app);
    await press(app, "Enter");
    await app.until(`document.activeElement?.classList.contains('um-secret-in')`, 3000);
    await sleep(300);
    assert.equal(askState(app, secret), "open", "Enter on a secret ask only focuses its field");
    assert.equal(await app.run(`document.activeElement.value`), "", "nothing typed");
    assert.equal(await app.run(SHOWN), secret);
    const hints = await app.run(`${view(secret)}.querySelector('.akv-end > .rq-kh')?.textContent.replace(/\\s+/g, ' ') ?? ''`);
    assert.ok(hints.includes("Snooze") && !hints.includes("Comment") && !hints.includes("Enter"), `a secret ask's keys say neither N nor Enter: ${hints}`);

    step("a modal over the ask: 1, Enter, S, N, → and Escape are never the queue's");
    await app.run(`(() => { const d = document.createElement('div'); d.id = 'modal-over'; d.setAttribute('role', 'dialog'); d.setAttribute('aria-modal', 'true'); d.style.cssText = 'position:fixed;inset:30%;z-index:9999'; d.textContent = 'Over the ask'; document.body.append(d); return true; })()`);
    for (const k of ["1", "Enter", "s", "n", "ArrowRight", "Escape"]) {
      await blur(app);
      await press(app, k);
      await sleep(200);
      assert.equal(await app.run(SHOWN), secret, `${k} under a modal`);
      assert.equal(await app.run(`!!document.querySelector('[role="menu"]')`), false);
    }
    assert.equal(await app.run(IN_QUEUE), true);
    await app.run(`(document.getElementById('modal-over').remove(), true)`);

    step("→ to the pinned file changed since: Enter opens Compare, never approves");
    await blur(app);
    await press(app, "ArrowRight");
    await app.until(`${SHOWN} === ${J(pinned)}`, 10_000);
    const PRI = `${view(pinned)}?.querySelector('.akp-answers .btn.pri')`;
    await app.until(`/^Compare\\b/.test(${PRI}?.textContent.trim() ?? '')`, 40_000);
    await app.until(`/Enter Compare/.test(${view(pinned)}.querySelector('.akv-end > .rq-kh')?.textContent.replace(/\\s+/g, ' ') ?? '')`, 5000);
    await settled(app, pinned);
    await blur(app);
    await press(app, "Enter");
    await sleep(1500);
    assert.equal(askState(app, pinned), "open", "Compare first: nothing approved");
    assert.equal(await app.run(SHOWN), pinned);
    assert.ok(await app.run(`!!document.querySelector('.akpin .akp-file[data-placement="compare"], [data-placement="compare"]')`), "Compare opened");
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("M1: with What changes? open the keys never say Enter Answer; Enter puts the caret in it, and Cancel brings Enter Answer back", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue request hint");
    const pinned = pinnedAsk(app, project, thread, "Release note");
    const HINT = `(${view(pinned)}?.querySelector('.akv-end > .rq-kh')?.textContent.replace(/\\s+/g, ' ') ?? '')`;
    const PRI = `${view(pinned)}?.querySelector('.akp-answers .btn.pri')`;
    const FIELD = `${view(pinned)}?.querySelector('.akp-req textarea')`;
    const SEND = `${view(pinned)}?.querySelector('.akp-req-acts > button[data-answers="no"]')`;
    const button = (sel, text) => `[...${view(pinned)}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;

    step("a session over the pinned ask: Enter Answer");
    assert.equal(await startFromInbox(app, project, 1), pinned);
    await app.until(`!!${PRI} && !/^Compare\\b/.test(${PRI}.textContent.trim()) && !${PRI}.disabled`, 40_000);
    await app.until(`/Enter Answer/.test(${HINT})`, 5000);

    step("Request changes: What changes? open, Enter no longer said");
    await app.run(button(".akp-answers > button", "Request changes"));
    await app.until(`!!${FIELD}`, 5000);
    await app.until(`!/Enter/.test(${HINT}) && /Snooze/.test(${HINT})`, 5000);

    step("Enter puts the caret back in What changes?, never a send");
    await settled(app, pinned);
    await blur(app);
    await press(app, "Enter");
    await app.until(`document.activeElement === ${FIELD}`, 3000);
    await sleep(300);
    assert.equal(askState(app, pinned), "open", "nothing sent");
    assert.ok(!/Enter/.test(await app.run(HINT)), "still no Enter while it is open");

    // Sent with words, then undone: What changes? is drawn again with its send filled (`.btn.pri`), the one state where a
    // hint that read any filled button would say Enter Answer. Cancel drops the words, so only an Undo gets here.
    step("sent with words, then Undo: What changes? open again, its send filled, still no Enter");
    await app.run(`(() => { const f = ${FIELD}; Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(f, 'Say Monday.'); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.until(`${SEND}?.classList.contains('pri')`, 5000);
    await app.run(`${SEND}.click()`);
    const UNDO = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) button')].find((b) => /^Undo/.test(b.textContent.trim()))`;
    await app.until(`!!${UNDO}`, 15_000);
    // The toast is up at the press, before the hub has the answer.
    for (let i = 0; i < 40 && askState(app, pinned) === "open"; i++) await sleep(250);
    assert.notEqual(askState(app, pinned), "open", "the request sent");
    await app.run(`${UNDO}.click()`);
    await app.until(`${SHOWN} === ${J(pinned)} && ${IN_QUEUE} && ${FIELD}?.value === 'Say Monday.'`, 20_000);
    for (let i = 0; i < 40 && askState(app, pinned) !== "open"; i++) await sleep(250);
    assert.equal(askState(app, pinned), "open", "taken back");
    // Its send can be pressed and the keys are drawn (Snooze), so a missing Enter is the hint's own answer.
    await untilDrawn(app, `!!${SEND}?.classList.contains('pri') && !${SEND}.disabled && /Snooze/.test(${HINT}) && !/Enter/.test(${HINT})`);
    // Read again on a change in the ask, with the send filled: still nothing said.
    await app.run(`(() => { const s = document.createElement('span'); ${view(pinned)}.querySelector('.akv-a').append(s); s.remove(); return true; })()`);
    await untilDrawn(app, `__drawn.frames > 3`);
    assert.ok(await app.run(`${SEND}.classList.contains('pri') && !${SEND}.disabled`), "the send still filled");
    assert.ok(!/Enter/.test(await app.run(HINT)), "no Enter with words in What changes?");
    await settled(app, pinned);
    await blur(app);
    await press(app, "Enter");
    await app.until(`document.activeElement === ${FIELD}`, 3000);
    await sleep(300);
    assert.equal(askState(app, pinned), "open", "Enter never sends the words again");

    step("Cancel: What changes? closed, Enter Answer again");
    await app.run(button(".akp-req-acts > button", "Cancel"));
    await app.until(`!${view(pinned)}.querySelector('.akp-req')`, 5000);
    await app.until(`/Enter Answer/.test(${HINT})`, 5000);
    assert.equal(askState(app, pinned), "open");
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("P1-1: in a pinned file's grid, Enter, the arrows and 1 are the grid's: the ask is never answered, stepped or picked", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue pinned grid");
    const other = raise(app, thread, "Pick the retro day");
    const id = raise(app, thread, "Pick the budget day");
    const bytes = Buffer.from("Region,Budget,Spent\nGulf,42000,31200\nLevant,25000,14980\nMaghreb,18000,2100\n", "utf8");
    const deliverable = registerKept(app.hub, { project, thread, name: "Q4 budget.csv", mime: "text/csv", bytes });
    const d0 = hubRead(app.hub, "deliverables.get", { deliverable });
    const head = d0?.head?.id ?? d0?.deliverable?.head_revision ?? null;
    assert.ok(head, "the head");
    cmd(app.hub, "deliverable.pin", { ask: id, deliverables: [{ deliverable, revision: head }] });

    step("a session; the pinned CSV drawn in the column as a grid");
    const first = await startFromInbox(app, project, 2);
    assert.equal(first, id);
    const GRID = `${view(id)}?.querySelector('.akp-file [role="grid"]')`;
    await app.until(`!!${GRID}`, 40_000);
    await settled(app, id);
    const before = await checked(app, id);

    for (const k of ["Enter", "ArrowRight", "ArrowLeft", "1", "2", "j", "n", "s"]) {
      await app.run(`(${GRID}.focus({ preventScroll: true }), true)`);
      assert.equal(await app.run(`!!document.activeElement?.closest('.akp-file')`), true, "the focus in the pinned file");
      await press(app, k);
      await sleep(300);
      assert.equal(await app.run(SHOWN), id, `${k} in the grid leaves the ask on screen`);
      assert.equal(askState(app, id), "open", `${k} in the grid answers nothing`);
      assert.deepEqual(await checked(app, id), before, `${k} in the grid picks no option`);
      assert.equal(await app.run(`[...document.querySelectorAll('[role="menu"]')].some((m) => m.getClientRects().length > 0)`), false, `${k}: no Snooze`);
    }
    assert.equal(await app.run(`__pillReviewQueue.isReviewQueueActive()`), true, "still in the session");

    step("the focus off the file: → is the queue's again");
    await blur(app);
    await press(app, "ArrowRight");
    await app.until(`${SHOWN} === ${J(other)}`, 10_000);
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("P2-2: a secret saved by its own controls counts as answered and moves the queue on; the last one clears it", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue secret saved");
    const other = raise(app, thread, "Pick the ship day");
    const name = `RQ_SAVED_${Date.now().toString(36).toUpperCase()}`;
    cmd(app.hub, "ask.raise", { thread, title: "Add the deploy token", context: "The deploy needs it.", parts: [{ id: "s", kind: "secret", name, what: "A token to deploy with" }] }, thread);
    const secret = rows(app.hub, "ask").find((a) => a.title === "Add the deploy token" && a.state === "open")?.id;
    assert.ok(secret, "the secret ask");

    const first = await startFromInbox(app, project, 2);
    assert.equal(first, secret, "the secret ask is the newest");
    const FIELD = `${view(secret)}?.querySelector('.um-secret-in')`;
    await app.until(`!!${FIELD}`, 20_000);
    await settled(app, secret);

    step("the value pasted and saved with the secret's own button");
    await app.run(`(${FIELD}.focus(), true)`);
    await app.send("Input.insertText", { text: "rq-test-value-0123456789" });
    const SAVE = `${view(secret)}?.querySelector('.um-secret-bar .u-btn.pri')`;
    await app.until(`/Save secret/.test(${SAVE}?.textContent ?? '') && !${SAVE}.disabled`, 10_000);
    await app.run(`${SAVE}.click()`);
    await app.until(`${SHOWN} === ${J(other)}`, 20_000);
    for (let i = 0; i < 40 && askState(app, secret) === "open"; i++) await sleep(250);
    assert.equal(askState(app, secret), "answered");
    assert.deepEqual(await app.run(`__pillReviewQueue.reviewQueue().answered`), [secret]);
    assert.equal(await app.run(POS), "2 / 2");

    step("the last one answered: Queue cleared, both counted once");
    await settled(app, other);
    await blur(app);
    await press(app, "Enter");
    await app.until(`!!document.querySelector('.main.akn .rq-done')`, 15_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.main.akn .rq-done-t > li')].map((l) => l.textContent.trim())`), ["2 answered"]);
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("P2-2 and P2-3: started with no project named from a project's Inbox, an ask answered elsewhere moves the queue on, and Queue cleared shows in that Inbox alone", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue project scope");
    const second = raise(app, thread, "Pick the press day");
    const first = raise(app, thread, "Pick the launch day");
    await inbox(app, project);
    // Both asks listed: started on the first alone, the queue would open the older and never hold the newer.
    await app.until(`document.querySelector('.main.akn .rq-go .rq-cnt')?.textContent.trim() === '2'`, 20_000);

    step("started from the command bar's way in, with no project and no ids: this Inbox's asks");
    assert.equal(await app.run(`__pillReviewQueue.startReviewQueue()`), true);
    await app.until(`${SHOWN} === ${J(first)} && ${IN_QUEUE}`, 20_000);
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue().project`), project);

    step("the ask on screen answered from outside this view (its thread, another device): the queue moves on by itself");
    cmd(app.hub, "ask.answer", { ask: first, part: "day", value: { kind: "chosen", options: ["mon"] } });
    await app.until(`${SHOWN} === ${J(second)}`, 20_000);
    assert.deepEqual(await app.run(`__pillReviewQueue.reviewQueue().answered`), [first]);

    step("answered here: Queue cleared in this project's Inbox; Home's Inbox shows none");
    await settled(app, second);
    await blur(app);
    await press(app, "Enter");
    await app.until(`!!document.querySelector('.main.akn .rq-done')`, 15_000);
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue()?.project`), project);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.akn') && !document.querySelector('.main.akv')`, 20_000);
    await sleep(500);
    assert.equal(await app.run(`!!document.querySelector('.main.akn .rq-done')`), false, "no Queue cleared leaks into Home");
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue()`), null, "leaving the Inbox put the cleared panel away");
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("the last ask, answered, kept for an optional secret its answer brings in: Next still goes on, the ask counted, to Queue cleared", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue last ask late");
    const id = raise(app, thread, "How the bot signs in", {
      parts: [
        { id: "how", kind: "choice", question: "How should the bot sign in?", options: [{ id: "app", label: "Built into the app", consequence: "One key for everyone." }, { id: "own", label: "Bring your own", consequence: "A key each." }], recommended: "app" },
        { id: "key", kind: "secret", secret_kind: "custom", name: "queue-late-key", label: "Bot key", what: "The bot's key", service: "Telegram", fields: [{ key: "bot_key", label: "Bot key", input: "secret" }], required: false, when: { selected: { part: "how", option: "app" } } },
      ],
    });
    assert.equal(await startFromInbox(app, project, 1), id);
    const next = `${view(id)}?.querySelector('.rq-next')`;
    assert.equal(await app.run(`${next}.disabled`), true, "nothing after it, and not answered: nowhere to go");

    await settled(app, id);
    // By its button: with a secret on the page, Enter goes to the secret's field and never sends (`focusSecretIn`).
    await app.run(`${view(id)}.querySelector('.akb .btn.pri').click()`);
    await app.until(`!!${view(id)}?.querySelector('[data-part="key"] .vf-f[data-key="bot_key"] :is(input, textarea)') && ${next}?.disabled === false`, 20_000);
    for (let i = 0; i < 40 && askState(app, id) !== "answered"; i++) await sleep(250);
    assert.equal(askState(app, id), "answered");
    // Past the moment the queue would have moved on by itself: it stays, its secret there to give.
    await sleep(800);
    assert.equal(await app.run(SHOWN), id);

    await app.run(`${next}.click()`);
    await app.until(`!!document.querySelector('.main.akn .rq-done')`, 15_000);
    assert.deepEqual(await app.run(`__pillReviewQueue.reviewQueue().answered`), [id], "counted once");
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

for (const at of [{ name: "desktop", width: 1440, height: 900, by: "button" }, { name: "iPad", width: 834, height: 1194, by: "button" }, { name: "phone", width: 390, height: 844, by: "key" }]) {
  test(`the last ask a yes to a proposed project, on ${at.name}: Next ends the queue at once, never waiting for the project's setup`, async (t) => {
    const app = await openApp({ width: at.width, height: at.height, hover: at.name === "desktop", signal: t.signal });
    await app.listen();
    try {
      const { project, thread } = world(app, "Queue last ask project");
      assert.ok(cmd(app.hub, "project.propose", { name: "Harbour queue", context: "You asked for a project. This makes it, with its team." }, thread), "proposed");
      const id = rows(app.hub, "ask").find((a) => a.title === "Create project Harbour queue" && a.state === "open")?.id;
      assert.ok(id, "asked");
      assert.equal(await startFromInbox(app, project, 1), id);
      // The project it makes takes a while to reach this copy: the wait before its setup discussion opens (`HELD_MS`).
      await app.run(`(() => { const t = __pill.the(); const w = t.watchRow.bind(t); t.watchRow = (kind, key, fn) => (kind === 'project' ? () => {} : w(kind, key, fn)); return true; })()`);
      await settled(app, id);
      await app.until(`${view(id)}?.querySelector('.akb .btn.pri')?.disabled === false`, 10_000);
      await app.run(`${view(id)}.querySelector('.akb .btn.pri').click()`);
      await app.until(`${view(id)}?.dataset.state === 'answered'`, 2_500);
      if (at.by === "button") {
        const next = `${view(id)}?.querySelector('.rq-next')`;
        await app.until(`${next}?.disabled === false`, 1_000);
        await app.run(`${next}.click()`);
      } else {
        await blur(app);
        await press(app, "ArrowRight");
      }
      await app.until(`!!document.querySelector('.rq-done')`, 1_000);
      assert.deepEqual(await app.run(`__pillReviewQueue.reviewQueue().answered`), [id], "counted once");
      assert.ok(rows(app.hub, "project").some((p) => p.name === "Harbour queue"), "the project is made all the same");
      // Past the wait: the member moved on, so the setup discussion never takes the screen from them.
      await sleep(4_500);
      assert.equal(await app.run(`!!document.querySelector('.rq-done')`), true, "still where Next went");
      assert.deepEqual(errorsOf(app), [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

/** The next answer to `id` never reaches the hub: held here, then refused when `window.__rqRefuse()` says so. */
const refuseLater = (app, id) =>
  app.run(`(() => {
    const p = __pill.the();
    const orig = p.send.bind(p);
    window.__rqRefuse = null;
    p.send = (name, args, opts) => {
      if (name !== 'ask.answer' || args?.ask !== ${J(id)}) return orig(name, args, opts);
      return { id: p.newId(''), answer: new Promise((res) => { window.__rqRefuse = () => { window.__rqRefuse = null; res({ ok: false, reason: 'that part is already answered' }); return true; }; }) };
    };
    return true;
  })()`);

test("M5: a yes refused after the queue was cleared never puts the member in Quick review: not on the list, nor on an ask they open from it", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue refused late");
    assert.ok(cmd(app.hub, "project.propose", { name: "Harbour refused", context: "You asked for a project. This makes it, with its team." }, thread), "proposed");
    const id = rows(app.hub, "ask").find((a) => a.title === "Create project Harbour refused" && a.state === "open")?.id;
    assert.ok(id, "asked");
    assert.equal(await startFromInbox(app, project, 1), id);
    await settled(app, id);
    await app.until(`${view(id)}?.querySelector('.akb .btn.pri')?.disabled === false`, 10_000);

    step("the yes waits on a slow line, the ask answered elsewhere meanwhile; Next clears the queue");
    await refuseLater(app, id);
    await app.run(`${view(id)}.querySelector('.akb .btn.pri').click()`);
    await app.until(`!!window.__rqRefuse`, 10_000);
    assert.ok(cmd(app.hub, "ask.answer", { ask: id, part: rows(app.hub, "ask").find((a) => a.id === id).parts[0].id, value: { kind: "no" } }), "answered elsewhere");
    await app.until(`${view(id)}?.dataset.state === 'answered' && ${view(id)}?.querySelector('.rq-next')?.disabled === false`, 20_000);
    await app.run(`${view(id)}.querySelector('.rq-next').click()`);
    await app.until(`!!document.querySelector('.main.akn .rq-done')`, 15_000);

    step("refused now: no longer counted, and no session runs under the list");
    await app.run(`window.__rqRefuse()`);
    await app.until(`__pillReviewQueue.reviewQueue()?.answered.length === 0`, 10_000);
    assert.equal(await app.run(`__pillReviewQueue.isReviewQueueActive()`), false);
    assert.equal(await app.run(`!!document.querySelector('.main.akn .rq-done')`), true, "the member stays where Next went");

    step("another ask, opened from the list by hand, is no Quick review");
    const other = raise(app, thread, "Pick the harbour");
    const row = `document.querySelector(${J(`.main.akn button.akr[data-ask="${other}"]`)})`;
    await app.until(`!!${row}`, 20_000);
    await app.run(`${row}.click()`);
    await app.until(`${SHOWN} === ${J(other)}`, 10_000);
    await sleep(500);
    assert.equal(await app.run(IN_QUEUE), false);
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// ---- Wave N11 follow-up, in Chrome --------------------------------------------------------------------------------------

/** ⌘K (Ctrl+K off an Apple device): the palette, its field focused. */
const openPalette = async (app) => {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "k", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: 2 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "k", code: "KeyK", windowsVirtualKeyCode: 75, modifiers: 2 });
  await app.until(`!!document.querySelector('.srw .pcm')`, 10_000);
  await app.until(`[...document.querySelectorAll('.srw .rgl')].some((l) => l.textContent.trim() === 'Actions')`, 10_000);
  await sleep(250);
};
/** The palette's Actions as drawn: each row's name and its token. */
const ACTIONS = `(() => { const g = [...document.querySelectorAll('.srw .res .rg')].find((x) => x.querySelector('.rgl')?.textContent.trim() === 'Actions'); return g ? [...g.querySelectorAll('.rr')].map((r) => ({ name: r.querySelector('.rn')?.childNodes[0]?.textContent.trim() ?? '', token: r.querySelector('.pat, .ra')?.textContent.trim() ?? '' })) : []; })()`;
const pressRow = (app, name) => app.run(`(() => { const row = [...document.querySelectorAll('.srw .res .rr')].find((r) => r.querySelector('.rn')?.childNodes[0]?.textContent.trim() === ${J(name)}); if (!row) return false; row.click(); return true; })()`);
const TWO_YES_NO = [
  { id: "go", kind: "approve", action: "Book the hall", does: "Holds the date.", where: "The old hall", undo: "Cancel by the 20th." },
  { id: "pay", kind: "approve", action: "Pay the deposit", does: "Pays the hall's deposit.", where: "The hall's invoice", undo: "Refundable until the 30th." },
];

test("⌘K Quick review from the Inbox and a thread; a yes or no among several takes 1 and 2 and follows the heading focused; a snooze undone rejoins", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Palette quick review");
    const solo = newThread(app, project, "Palette quick review: snoozed alone");
    const a = raise(app, thread, "Pick the venue day");
    const b = raise(app, solo, "Pick the release day");
    const m = raise(app, thread, "Book and pay for the hall", { parts: TWO_YES_NO });

    step("⌘K on the Inbox: Quick review, row 1, with the Inbox's count");
    await inbox(app, project);
    await openPalette(app);
    const onInbox = await app.run(ACTIONS);
    assert.deepEqual(onInbox[0], { name: "Quick review", token: "3 waiting" }, J(onInbox));
    await press(app, "Escape");
    await app.until(`!document.querySelector('.srw .pcm')`, 5000);

    step("⌘K on a thread: after the thread's own, above Jump to next waiting Ask, inside the cut");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`location.hash.includes(${J(thread)})`, 10_000);
    await sleep(500);
    await openPalette(app);
    const onThread = await app.run(ACTIONS);
    const at = onThread.findIndex((r) => r.name === "Quick review");
    assert.ok(at >= 0 && at < 7, `in the cut: ${J(onThread)}`);
    assert.equal(onThread[at].token, "3 waiting");
    assert.equal(onThread[at + 1]?.name, "Jump to next waiting Ask", J(onThread));

    step("pressed: the session over this project's Inbox, the newest first");
    assert.equal(await pressRow(app, "Quick review"), true);
    await app.until(`${IN_QUEUE} && ${SHOWN} === ${J(m)}`, 20_000);
    await app.until(`!!${view(m)}?.querySelector('.akq[data-part="pay"] fieldset.aop')`, 20_000);
    assert.equal(await app.run(POS), "1 / 3");
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue().project`), project);

    step("M5: the yes or no rows of the first question carry the keycaps; the hints say Pick");
    const TARGET = `${view(m)}.querySelector('.akq[data-rq-opt-target]')?.dataset.part`;
    assert.equal(await app.run(TARGET), "go");
    const cap = await app.run(`getComputedStyle(${view(m)}.querySelector('.akq[data-rq-opt-target] fieldset.aop label.aop-o'), '::after').content`);
    assert.notEqual(cap, "none", "1 drawn on Yes");
    await app.until(`/Pick/.test(${view(m)}.querySelector('.rq-kh')?.textContent ?? '')`, 5000);
    const opts = (part) => app.run(`[...${view(m)}.querySelectorAll(${J(`.akq[data-part="${part}"] fieldset.aop label.aop-o > input`)})].map((i) => i.checked).slice(0, 2)`);
    await settled(app, m);
    await blur(app);
    await press(app, "1");
    await app.until(`${J(J([true, false]))} === JSON.stringify([...${view(m)}.querySelectorAll('.akq[data-part="go"] fieldset.aop label.aop-o > input')].map((i) => i.checked).slice(0, 2))`, 3000);

    step("the second question's heading focused: the keycaps follow it, and 2 picks its No");
    await app.run(`(${view(m)}.querySelector('.akq[data-part="pay"] .akq-h').focus(), true)`);
    await app.until(`${TARGET} === "pay"`, 3000);
    await press(app, "2");
    await sleep(250);
    assert.deepEqual(await opts("pay"), [false, true]);
    assert.deepEqual(await opts("go"), [true, false], "the first question untouched");
    assert.equal(askState(app, m), "open", "a pick never sends");
    await blur(app);
    await app.until(`${TARGET} === "go"`, 3000);

    step("→ to b (its own thread); S, Enter: snoozed, the queue on to a");
    await press(app, "ArrowRight");
    await app.until(`${SHOWN} === ${J(b)}`, 10_000);
    await blur(app);
    await press(app, "s");
    await app.until(`[...document.querySelectorAll('[role="menu"]')].some((x) => x.getClientRects().length > 0) && !!document.activeElement?.closest('[role="menu"]')`, 5000);
    await press(app, "Enter");
    await app.until(`${SHOWN} === ${J(a)}`, 15_000);
    assert.deepEqual(await app.run(`__pillReviewQueue.reviewQueue().snoozed`), [b]);
    for (let i = 0; i < 40 && !rows(app.hub, "thread").find((t) => t.id === solo)?.snoozed_until; i++) await sleep(250);
    await sleep(800);

    step("Undo on the snooze's toast: b waits again, back in the session (never on Undo's own reopen)");
    const TOASTS = `[...document.querySelectorAll('.u-toast-item')].map((x) => x.textContent.replace(/\\s+/g, ' ').trim())`;
    const undone = await app.run(`(() => { const t = [...document.querySelectorAll('.u-toast-item')].find((x) => /Snoozed/.test(x.textContent)); const u = t && [...t.querySelectorAll('button, [role="button"]')].find((x) => x.textContent.trim().startsWith('Undo')); if (!u) return false; u.click(); return true; })()`);
    assert.equal(undone, true, `the snooze's Undo (toasts: ${J(await app.run(TOASTS))})`);
    for (let i = 0; i < 60 && rows(app.hub, "thread").find((t) => t.id === solo)?.snoozed_until > Date.now(); i++) await sleep(250);
    const rejoined = await app.until(`__pillReviewQueue.reviewQueue()?.snoozed.length === 0`, 15_000).then(() => true, () => false);
    assert.ok(rejoined, `b rejoined once its snooze was undone: ${J({ q: await app.run(`__pillReviewQueue.reviewQueue()`), shown: await app.run(SHOWN), pos: await app.run(POS), hubSnoozed: rows(app.hub, "thread").find((t) => t.id === solo)?.snoozed_until ?? null, now: Date.now(), toasts: await app.run(TOASTS) })}`);
    assert.equal(await app.run(`__pillReviewQueue.isReviewQueueActive()`), true);
    await app.until(`${POS} === "3 / 3"`, 5000);
    step("← from a steps to b again: it rejoined the order");
    await blur(app);
    await press(app, "ArrowLeft");
    await app.until(`${SHOWN} === ${J(b)}`, 10_000);

    step("in a running session on the Inbox, ⌘K offers no second Quick review");
    await openPalette(app);
    assert.ok(!(await app.run(ACTIONS)).some((r) => r.name === "Quick review"));
    await press(app, "Escape");
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("R2-M3 and R2-M1: an Escape a pinned file leaves alone exits the session; outside one, J in the file is the file's", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue file escape");
    const other = raise(app, thread, "Pick the retro day");
    const id = raise(app, thread, "Pick the budget day");
    const bytes = Buffer.from("Region,Budget\nGulf,42000\nLevant,25000\n", "utf8");
    const deliverable = registerKept(app.hub, { project, thread, name: "Budget.csv", mime: "text/csv", bytes });
    const d0 = hubRead(app.hub, "deliverables.get", { deliverable });
    const head = d0?.head?.id ?? d0?.deliverable?.head_revision ?? null;
    assert.ok(head, "the head");
    cmd(app.hub, "deliverable.pin", { ask: id, deliverables: [{ deliverable, revision: head }] });
    const FILE = `${view(id)}?.querySelector('.akp-file')`;
    // The focus on the file's own frame (a reader's Tab stop), where nothing of the file's takes Escape or J.
    const focusFile = () => app.run(`(() => { const f = ${FILE}; f.setAttribute('tabindex', '-1'); f.focus({ preventScroll: true }); return document.activeElement === f; })()`);

    const first = await startFromInbox(app, project, 2);
    assert.equal(first, id);
    await app.until(`!!${FILE}`, 40_000);
    await settled(app, id);
    step("in a session, j in the file is the file's; Escape there leaves the session");
    assert.equal(await focusFile(), true);
    await press(app, "j");
    await sleep(300);
    assert.equal(await app.run(SHOWN), id, "j in the file never steps");
    await press(app, "Escape");
    await app.until(`!!document.querySelector('.main.akn') && !document.querySelector('.main.akv')`, 10_000);
    assert.equal(await app.run(`__pillReviewQueue.reviewQueue()`), null, "the session left, as the bar's Esc says");

    step("outside a session: J in the file stays the file's; off it, J steps");
    await app.until(`!!document.querySelector(${J(`.main .akrl > li[data-ask-id="${id}"] .ar`)})`, 10_000);
    await rowSettled(app, id);
    await app.run(`document.querySelector(${J(`.main .akrl > li[data-ask-id="${id}"] .ar`)}).click()`);
    await app.until(`!!${FILE}`, 40_000);
    assert.equal(await app.run(IN_QUEUE), false);
    assert.equal(await focusFile(), true);
    await press(app, "j");
    await sleep(400);
    assert.equal(await app.run(SHOWN), id, "J in the file is never a step");
    await blur(app);
    await press(app, "j");
    await app.until(`${SHOWN} === ${J(other)}`, 10_000);
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// ---- Wave N11 follow-up Step 4, in Chrome ---------------------------------------------------------------------------

/**
 * Holds the member's answer to `ask` on this device (a slow line): the command is sent only on `__rqRelease()`, so the
 * answer waits while the member steps on. Everything else goes as it does.
 */
const holdAnswers = (app) =>
  app.run(`(() => {
    const p = __pill.the();
    const orig = p.send.bind(p);
    window.__rqHold = null;
    window.__rqHeld = 0;
    window.__rqRelease = null;
    p.send = (name, args, opts) => {
      if (name !== 'ask.answer' || !args || args.ask !== window.__rqHold) return orig(name, args, opts);
      const id = p.newId('');
      let res, rej;
      const answer = new Promise((a, b) => { res = a; rej = b; });
      window.__rqHeld++;
      window.__rqRelease = () => { window.__rqRelease = null; orig(name, args, { ...(opts ?? {}), id }).answer.then(res, rej); return true; };
      return { id, answer };
    };
    return true;
  })()`);

/** A pinned file the ask signs off. */
function pinnedAsk(app, project, thread, title) {
  const bytes = Buffer.from(`# ${title}\n\n- Ships Friday\n`, "utf8");
  const deliverable = registerKept(app.hub, { project, thread, name: `${title}.md`, mime: "text/markdown", bytes });
  const d0 = hubRead(app.hub, "deliverables.get", { deliverable });
  const head = d0?.head?.id ?? d0?.deliverable?.head_revision ?? null;
  assert.ok(head, `${title}: the head`);
  const id = raise(app, thread, title, { parts: [{ id: "ok", kind: "approve", action: `Ship ${title}`, does: "Publishes it.", where: "dev", undo: "Nothing to undo." }] });
  cmd(app.hub, "deliverable.pin", { ask: id, deliverables: [{ deliverable, revision: head }] });
  return id;
}

/** A draft to send: its Send goes outside, so the screen waits for the hub's word and is never gone on from at once. */
const draftAsk = (app, thread, title) => raise(app, thread, title, { parts: [{ id: "note", kind: "draft", recipient: "the venue", text: "We confirm Monday." }] });

/** The draft's own Send, pressed past the guard; its answer held. */
async function approveHeld(app, id) {
  const PRI = `${view(id)}?.querySelector('.akb .btn.pri')`;
  await app.until(`!!${PRI} && !${PRI}.disabled`, 40_000);
  await settled(app, id);
  await untilDrawn(app, `__pillFocus.pressSettled(${J(`ask:${id}`)}, performance.now())`);
  await app.run(`(window.__rqHold = ${J(id)}, true)`);
  const held = await app.run(`window.__rqHeld`);
  await app.run(`${PRI}.click()`);
  await app.until(`window.__rqHeld === ${held + 1} && !!window.__rqRelease`, 15_000);
}

test("P2-1: an answer that waits while the member steps on with → counts in the session it was sent in, once, and never in a session started since", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  await app.listen();
  try {
    const { project, thread } = world(app, "Queue answer waits");
    // Its thread's role may write what goes outside: a member's to allow, or the hub refuses the drafts.
    cmd(app.hub, "role.update", { role: rows(app.hub, "thread").find((x) => x.id === thread).role, drafts_outward: true });
    const older2 = raise(app, thread, "Pick the press day");
    const older1 = raise(app, thread, "Pick the launch day");
    // Raised last: the newest, first in the session.
    const sent = draftAsk(app, thread, "Launch note");
    await holdAnswers(app);

    step("the draft sent; its answer waits on the line");
    const first = await startFromInbox(app, project, 3);
    assert.equal(first, sent, "the newest first");
    assert.equal(await app.run(POS), "1 / 3");
    const session = await app.run(`__pillReviewQueue.reviewQueue().id`);
    await approveHeld(app, sent);
    assert.equal(askState(app, sent), "open", "nothing sent yet");

    step("→ while it waits: the next ask, nothing counted yet");
    await blur(app);
    await press(app, "ArrowRight");
    await app.until(`${SHOWN} === ${J(older1)} && ${IN_QUEUE}`, 10_000);
    assert.deepEqual(await app.run(`__pillReviewQueue.reviewQueue().answered`), []);
    assert.equal(await app.run(POS), "2 / 3");

    step("the answer lands: counted as answered in this session, the member stays, the total holds");
    assert.equal(await app.run(`window.__rqRelease()`), true);
    for (let i = 0; i < 40 && askState(app, sent) !== "answered"; i++) await sleep(250);
    assert.equal(askState(app, sent), "answered");
    await app.until(`__pillReviewQueue.reviewQueue()?.answered.includes(${J(sent)})`, 15_000);
    await app.until(`!document.querySelector('.main.akv[data-ask=${J(sent)}]')?.getClientRects().length && ${POS} === '2 / 3'`, 15_000);
    const q = await app.run(`({ ...__pillReviewQueue.reviewQueue() })`);
    assert.deepEqual([q.id, q.status, q.answered, q.snoozed, q.dismissed], [session, "active", [sent], [], []], "once, in its session");
    assert.equal(await app.run(SHOWN), older1, "the member stays where they went");
    assert.equal(await app.run(POS), "2 / 3", "the total never shrinks under the member");

    step("another answer waits; the member leaves and starts a session again before it lands: never counted there");
    await app.run(`__pillReviewQueue.exitReviewQueue()`);
    const sent2 = draftAsk(app, thread, "Press note");
    await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J([sent2, older2])})`);
    await app.until(`${SHOWN} === ${J(sent2)} && ${IN_QUEUE}`, 20_000);
    const old = await app.run(`__pillReviewQueue.reviewQueue().id`);
    await approveHeld(app, sent2);
    await blur(app);
    // → walks the Inbox's live order, newest first: the press note, then the launch day.
    await press(app, "ArrowRight");
    await app.until(`${SHOWN} === ${J(older1)} && ${IN_QUEUE}`, 10_000);
    await blur(app);
    await press(app, "Escape");
    await app.until(`__pillReviewQueue.reviewQueue() === null`, 10_000);
    await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J([older2, older1])})`);
    await app.until(`${SHOWN} === ${J(older2)} && ${IN_QUEUE}`, 20_000);
    const fresh = await app.run(`__pillReviewQueue.reviewQueue().id`);
    assert.notEqual(fresh, old, "a session started again is another");
    assert.equal(await app.run(`window.__rqRelease()`), true);
    for (let i = 0; i < 40 && askState(app, sent2) !== "answered"; i++) await sleep(250);
    assert.equal(askState(app, sent2), "answered");
    await sleep(1000);
    const q2 = await app.run(`({ ...__pillReviewQueue.reviewQueue() })`);
    assert.deepEqual([q2.id, q2.status, q2.answered], [fresh, "active", []], "the old session's answer is never the new one's");
    assert.equal(await app.run(SHOWN), older2, "the member stays");
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});

for (const at of [{ name: "a desktop", width: 1440, height: 900 }, { name: "an iPad on its side", width: 1366, height: 1024, touch: true }]) {
  test(`a file beside the decision on ${at.name} ends over the answer bar: a yes or no's, and a choice's, taller by its comment's line`, async (t) => {
    const app = await withHubEnv({ PILL_HUB_FEATURES: "redpill" }, () => openApp({ width: at.width, height: at.height, hover: !at.touch, signal: t.signal }));
    try {
      if (at.touch) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: at.width, height: at.height, deviceScaleFactor: 0, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 24, topMax: 24, left: 0, leftMax: 0, right: 0, rightMax: 0, bottom: 20, bottomMax: 20 } });
      }
      const { project, thread } = world(app, "Files beside");
      const yes = pinnedAsk(app, project, thread, "Launch note");
      const choice = raise(app, thread, "Pick the day from the note");
      const pin = rows(app.hub, "deliverable").find((d) => d.name === "Launch note.md" || J(d).includes("Launch note.md"));
      const d0 = hubRead(app.hub, "deliverables.get", { deliverable: pin.id });
      cmd(app.hub, "deliverable.pin", { ask: choice, deliverables: [{ deliverable: pin.id, revision: d0?.head?.id ?? d0?.deliverable?.head_revision }] });
      await inbox(app, project);
      const bars = [];
      for (const [id, line] of [[yes, false], [choice, true]]) {
        await app.run(`__pillReviewQueue.startReviewQueue(${J(project)}, ${J([id])})`);
        await app.until(`${SHOWN} === ${J(id)} && /Launch note/.test(${view(id)}.querySelector('.akpin')?.textContent ?? '') && !!${view(id)}.querySelector('.akb .btn.pri')`, 40_000);
        await sleep(800);
        const m = await app.run(`(() => {
          const v = ${view(id)}, box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom }; };
          const seen = (sel) => [...v.querySelectorAll(sel)].find((e) => e.getClientRects().length > 0);
          return { stage: v.hasAttribute('data-stage'), file: box(seen('.akpin')), decision: box(seen('.akv-b > :not(.akpin)')), bar: box(seen('.akb')), line: !!seen('.akb > .akb-row > .akf-w') };
        })()`);
        console.log(`  beside ${at.name} ${J(m)}`);
        assert.ok(m.stage && m.file.r <= m.decision.l, `the file beside the decision: ${J(m)}`);
        assert.equal(m.line, line, `the comment's line over the bar's buttons: ${J(m)}`);
        assert.ok(m.bar.t - m.file.b >= 8 && m.bar.t - m.file.b <= 40, `the file ends just over the bar: ${J(m)}`);
        bars.push(m.bar.b - m.bar.t);
        await app.run(`__pillReviewQueue.exitReviewQueue()`);
        await inbox(app, project);
      }
      assert.ok(bars[1] > bars[0] + 40, `a choice's bar is the taller: ${J(bars)}`);
      assert.deepEqual(errorsOf(app), [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}
