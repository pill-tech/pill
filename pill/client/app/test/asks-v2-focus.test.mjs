// Asks v2, slice 4: Needs you in Focus (creative-81's record, owner decisions of 8 and 9 Dec 2026). One thing fills the
// main column at a time, the list or one open ask. The list has two groups and no Recommended batch; each row prints
// the answer its tick sends; ticks pressed in a run share one toast and one Undo; a drag across ticks answers every row
// it crosses but one that sends out or deletes ("One at a time"); a press counts only on what had been in place for
// 400ms. The open ask: Back to the row it came from, the stepper, J, K and Escape, the ledger with its index, every
// question on one page with a field of its own, Skip this one, the answer bar's read-back, the missing-answer guard, a
// follow-up under the answer that calls for it, the next ask after an answer, Open thread and Back with what was typed
// kept, and each ask's project by its own icon, wherever it shows. At 1440, 834 and 390, in Dark and Light, with
// layout-lint's own checks.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 800)} ${String(e.stderr ?? "").slice(0, 400)}`);
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? out?.result?.output?.ask?.id ?? out?.output?.ask?.id ?? null;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};

/**
 * The second press of a mouse that bounces, in the page: `down` as it starts, right after the first press, and `up` on what
 * stands under it by then, let go only once a press starting now would count for `key` (`false`: none ever did). The page
 * times a press from its start (`clickStart`), so this one is too early however long the machine takes to draw.
 */
const BOUNCE = `(() => {
  const at = { bubbles: true, cancelable: true, button: 0 };
  return {
    down: () => document.body.dispatchEvent(new PointerEvent('pointerdown', { ...at, isPrimary: true, pointerType: 'mouse' })),
    up: async (key, el) => {
      for (const end = performance.now() + 5000; !__pillFocus.pressCounts(key, performance.now()); await new Promise((r) => setTimeout(r)))
        if (performance.now() > end) return false;
      return (el().dispatchEvent(new MouseEvent('click', { ...at, detail: 1 })), true);
    },
  };
})()`;

/**
 * Waits until a press on `key` (`row:<ask>`, `ask:<ask>`) would count: the page's own press guard (`focusQueue.ts`),
 * read on the page's clock. However slow the machine draws, the click that follows is one the guard takes.
 */
const settled = (app, key) => app.until(`__pillFocus.pressCounts(${JSON.stringify(key)}, performance.now())`, 10_000);

/** layout-lint's own checks (spacing, overflow, inner scrollers, status dots, orange, contrast, phone targets). */
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

test("Focus, as pure functions: the groups, the next ask, the press guard, a row's answer, the ledger's parts", async () => {
  const F = await load("asks/focusQueue");
  const ask = (id, more = {}) => ({ id, title: id, parts: [], ...more });
  // Given newest first (the model's order): each group keeps it, a blocking ask that holds up more work included.
  const g = F.groupsOf([ask("a"), ask("b", { blocking: true }), ask("c", { behind: 3 }), ask("d"), ask("e", { behind: 9 })]);
  assert.deepEqual(g.map((x) => [x.title, x.asks.map((a) => a.id)]), [["Blocking", ["b", "c", "e"]], ["Non-blocking", ["a", "d"]]], "no Recommended group; each group newest first");
  assert.deepEqual(F.queueIds(g), ["b", "c", "e", "a", "d"]);
  assert.equal(F.nextAfter(["b", "c", "e", "a", "d"], "c", new Set(["b", "e", "a", "d"])), "e");
  assert.equal(F.nextAfter(["b", "c", "e", "a", "d"], "e", new Set(["b", "a", "d"])), "a", "the last blocking: the newest non-blocking");
  assert.equal(F.nextAfter(["b", "c", "e", "a", "d"], "d", new Set(["b", "a"])), null, "after the last: the list");
  assert.equal(F.toastText([{ title: "Ship it", approve: true }]), "Approved “Ship it”");
  assert.equal(F.toastText([{ title: "a", approve: true }, { title: "b", approve: false }]), "Answered 2 asks");
  // The guard: a press counts only when what it lands on had been in place 400ms when it began.
  F.moved(["row:x"], () => 1000);
  assert.equal(F.pressCounts("row:x", 1399), false);
  assert.equal(F.pressCounts("row:x", 1400), true);
  assert.equal(F.pressCounts("row:y", 0), true, "never moved: counts");
  // Brought by the member's own answer: the next press counts 80ms on, past a mouse's bounce and no later.
  F.advanced(["ask:n"], () => 2000);
  assert.equal(F.ADVANCE_HOLD, 80);
  assert.deepEqual([F.pressCounts("ask:n", 1990), F.pressCounts("ask:n", 2079), F.pressCounts("ask:n", 2080)], [false, false, true]);
  // An answer no Undo takes back waits the whole while, whatever brought its ask.
  assert.deepEqual([F.pressSettled("ask:n", 2399), F.pressSettled("ask:n", 2400), F.pressSettled("ask:never", 0)], [false, true, true]);
  // Never before the frame that first shows it, however long that takes.
  const frames = [];
  const had = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = (fn) => frames.push(fn);
  try {
    let at = 3000;
    F.advanced(["ask:slow"], () => at);
    assert.equal(F.pressCounts("ask:slow", 3300), false, "not shown yet");
    at = 3250;
    assert.equal(frames.length, 1, "one frame, never two");
    frames.shift()();
    assert.deepEqual([F.pressCounts("ask:slow", 3249), F.pressCounts("ask:slow", 3250)], [false, true]);
  } finally {
    if (had) globalThis.requestAnimationFrame = had;
    else delete globalThis.requestAnimationFrame;
  }
  // What an answer goes on to: after it, else one above it that still waits, else nothing.
  assert.equal(F.nextOpen(["b", "c", "e", "a", "d"], "c", ["b", "c", "e", "a", "d"]), "e");
  assert.equal(F.nextOpen(["b", "c", "e", "a", "d"], "d", ["b", "a", "d"]), "b", "after the last: the first that waits");
  assert.equal(F.nextOpen(["b", "d"], "d", ["d"]), null, "nothing waits: the list");
  assert.equal(F.nextOpen(["b"], "gone", ["b"]), "b", "one the order never held");
  assert.equal(F.pressTime({ isTrusted: true, timeStamp: 50 }, 100), 50, "timed from when the press began");
  assert.equal(F.pressTime({ isTrusted: false, timeStamp: 50 }, 100), 100);

  const R = await load("asks/rowAnswer");
  const part = (id, kind, more = {}) => ({ id, required: true, ...more, spec: { kind, ...(more.spec ?? {}) } });
  const choice = (id, more = {}) => part(id, "choice", { ...more, spec: { options: [{ id: "x", label: "Ex (Recommended)" }, { id: "y", label: "Why" }], ...(more.spec ?? {}) } });
  const none = () => ({});
  assert.deepEqual(R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, none), { ok: true, parts: R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, none).parts, says: ["Ex"], own: "", label: "Ex" }, "the typed (Recommended) is said once, by the tag");
  assert.deepEqual(R.rowAnswer({ parts: [choice("p")] }, none), { ok: false, why: "No recommendation" });
  assert.deepEqual(R.rowAnswer({ parts: [part("t", "text")] }, none), { ok: false, why: "Words not written yet" });
  assert.deepEqual(R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, () => ({ picked: [] })), { ok: false, why: "Nothing picked" });
  const pick = R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, () => ({ picked: ["y"] }));
  assert.deepEqual([pick.says, pick.own, pick.parts[0].mine], [["Why"], "", "pick"], "the pick is what the row prints: nothing says so again");
  const noted = R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, () => ({ picked: ["y"], note: "Soon" }));
  assert.equal(noted.own, "With your comment", "a comment is not on the row, so it is said");
  assert.equal(R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, () => ({ note: "Soon" })).own, "With your comment");
  const words = R.rowAnswer({ parts: [choice("p")] }, () => ({ picked: [R.WORDS], words: "Neither" }));
  assert.deepEqual([words.says, words.own, words.label], [["Neither"], "", "Send answer"]);
  const two = R.rowAnswer({ parts: [choice("p", { recommended: "x" }), part("a", "approve", { spec: { action: "Ship it" } })] }, none);
  assert.deepEqual([two.says, two.label], [["Ex", "Approve"], "Send 2 answers"]);
  assert.deepEqual(R.rowAnswer({ parts: [part("g", "page", { spec: { page: "pag_1" } })] }, none, () => 2).says, ["Send notes (2)"]);
  // An optional question with nothing planned is left out; one that brings a follow-up in plans it too.
  assert.deepEqual(R.rowAnswer({ parts: [part("a", "approve"), choice("o", { required: false })] }, none).says, ["Approve"]);
  const follow = { parts: [choice("p", { recommended: "y" }), part("f", "text", { when: { selected: { part: "p", option: "y" } } })] };
  // A plan that brings a follow-up in is read on the ask, never ticked behind "+N" (S3c); one that brings none is ticked.
  assert.deepEqual(R.rowAnswer(follow, none), { ok: false, why: "Follow-up inside" });
  assert.deepEqual(R.rowAnswer(follow, (p) => (p === "f" ? { words: "Tents" } : {})), { ok: false, why: "Follow-up inside" }, "even with its words written");
  assert.deepEqual(R.rowAnswer(follow, (p) => (p === "p" ? { picked: ["x"] } : {})).says, ["Ex (Recommended)"], "a pick that opens nothing is ticked (its label as typed: it is not the option recommended)");
  // Notes on what the ask brings go with an answer: the row says so, so a tick never sends what it does not print.
  const noted2 = (pick) => R.rowAnswer({ parts: [choice("p", { recommended: "x" })] }, () => (pick ? { picked: ["y"] } : {}), () => 0, (p) => (p === "p" ? 2 : 0));
  assert.equal(noted2(false).own, "With your notes");
  assert.equal(noted2(true).own, "With your notes");
  assert.equal(R.ownWords(false, true, true), "With your comment and notes");
  assert.equal(R.ownWords(false, true, false), "With your comment");
  assert.equal(R.ownWords(false, false, false), "");
  assert.equal(R.optionLabel("Hall (recommended)", true), "Hall");
  assert.equal(R.optionLabel("Hall (recommended)", false), "Hall (recommended)", "only the option it marks");

  const L = await load("asks/ledger");
  assert.deepEqual(L.sectionsOf("It blocks the launch.\n\n## What I found\nTwo halls.\n\n```\n## not a heading\n```\n### What else I saw\n- a\n- b"), [
    { label: "Why", text: "It blocks the launch." },
    { label: "What I found", text: "Two halls.\n\n```\n## not a heading\n```" },
    { label: "What else I saw", text: "- a\n- b" },
  ]);
  assert.deepEqual(L.sectionsOf("Why this now.\n\nMore about it.\n\nAnd more."), [
    { label: "Why", text: "Why this now." },
    { label: "About", text: "More about it.\n\nAnd more." },
  ]);
  assert.deepEqual(L.sectionsOf("One line only."), [{ label: "Why", text: "One line only." }]);
  assert.equal(L.labelOf("**The plan:**"), "The plan");
  // A heading indented in a list item is the item's words; a fence closes only on its own character, as long or longer.
  assert.deepEqual(L.sectionsOf("Why now.\n\n## Steps\n- one\n   # not a part\n- two"), [
    { label: "Why", text: "Why now." },
    { label: "Steps", text: "- one\n   # not a part\n- two" },
  ]);
  assert.deepEqual(L.sectionsOf("Why now.\n\n## Code\n````\n```\n## inside\n```\n````\nAfter."), [
    { label: "Why", text: "Why now." },
    { label: "Code", text: "````\n```\n## inside\n```\n````\nAfter." },
  ]);
  assert.deepEqual(L.fenceAfter({ ch: "`", len: 4 }, "```"), { ch: "`", len: 4 }, "a shorter fence does not close");
  assert.deepEqual(L.fenceAfter({ ch: "`", len: 3 }, "~~~"), { ch: "`", len: 3 }, "another character does not close");
  assert.equal(L.fenceAfter({ ch: "`", len: 3 }, "````"), null, "a longer one does");

  // Back to an ask that has left the list: the row nearest where it stood.
  assert.equal(F.nearestIn("b", ["a", "c"], ["a", "b", "c"]), "c");
  assert.equal(F.nearestIn("c", ["a"], ["a", "b", "c"]), "a");
  assert.equal(F.nearestIn("z", ["a"], []), "a");
  assert.equal(F.nearestIn("z", [], []), null);
  // Undo takes down its own toast only: one shown while its answers were taken back keeps its place.
  const first = F.showToast({ text: "Approved one", taken: [{ ask: "a", part: "p" }], asks: ["a"], reopen: null, ticks: false }, []);
  const second = F.showToast({ text: "Approved two", taken: [{ ask: "b", part: "p" }], asks: ["b"], reopen: null, ticks: false }, []);
  F.dropToast(first);
  assert.equal(F.currentToast(), second, "the newer toast stays");
  F.dropToast(second);
  assert.equal(F.currentToast(), null);

  // The predictor's reading of `when` is the app's own: the same answers on the same parts.
  const appWhen = await load("asks/when");
  const syncWhen = await import(pathToFileURL(resolve(here, "../../sync/dist/src/when.js")).href);
  const parts = [choice("p"), part("f", "text", { when: { selected: { part: "p", option: "y" } } }), part("n", "text", { when: { not: { answered: { part: "p" } } } })];
  for (const staged of [() => null, (id) => (id === "p" ? { kind: "chosen", options: ["y"] } : null), (id) => (id === "p" ? { kind: "chosen", options: ["x"] } : null)]) {
    assert.deepEqual([...syncWhen.activePartIds(parts, staged)], [...appWhen.activePartIds(parts, staged)]);
  }
});

/** A project of its own with a thread that asks: the list holds only what the test raised, in a known order. */
function seed(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Focus ${tag}` }));
  assert.ok(project, "the project");
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Plan the offsite ${tag}` }));
  assert.ok(thread, "the thread");
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, J(out).slice(0, 400));
    return id;
  };
  // Raised oldest first, so the list (newest first) reads venue, handbook, name, purge, board, colour.
  const colour = raise({ title: `Pick the poster colour ${tag}`, context: "The posters go to print soon and the colour is still open between two.", parts: [{ kind: "choice", question: "Which colour leads?", options: [{ id: "sea", label: "Sea blue", consequence: "Calm, and matches the site." }, { id: "sun", label: "Sun yellow", consequence: "Loud, and stands out on the street." }] }] });
  const board = raise({ title: `Archive the old board ${tag}`, context: "The old planning board is unused since the move to the new one last month.", parts: [{ kind: "approve", action: "Archive the old board", does: "Moves it to the archive.", where: "The planning board", undo: "Restore it from the archive." }] });
  const purge = raise({ title: `Delete the old exports ${tag}`, context: "The old exports take space and nobody has opened them in a year.", parts: [{ kind: "approve", action: "Delete the old exports", does: "Removes last year's exports.", where: "The shared drive", undo: "Cannot be undone once emptied." }] });
  const name = raise({ title: `Name the release ${tag}`, context: "The release needs a name before the notes go out to the team on Monday.", parts: [{ kind: "text", question: "What do we call it?", recommended: "Juniper" }] });
  const handbook = raise({ title: `Publish the handbook ${tag}`, context: "The handbook was reviewed by the team and is ready to go to everyone.", parts: [{ kind: "approve", action: "Publish the handbook", does: "Shares it with the whole team.", where: "The team wiki", undo: "Unpublish it from the wiki." }] });
  const venue = raise({
    title: `Plan the offsite day ${tag}`,
    context:
      "The offsite is in two weeks and the venue must be booked by Friday, so the team can send invites.\n\n## What I found\nThe hall seats forty and has a projector. The park is free but open to the weather.\n\n## What else I saw\n- Catering is optional at both.\n- The hall needs a deposit.",
    figures: [{ label: "Hall", value: "$400", note: "deposit, refunded after" }],
    plan: [{ text: "Book the venue picked", stops_if: "it is taken by Thursday" }],
    not_measured: [{ kind: "pending", text: "The weather forecast for the day." }],
    parts: [
      { id: "venue", kind: "choice", question: "Where do we hold it?", recommended: "hall", options: [{ id: "hall", label: "The hall (Recommended)", consequence: "Indoors, with a projector." }, { id: "park", label: "The park", consequence: "Free, outdoors." }] },
      { id: "rain", kind: "text", question: "What do we do if it rains?", when: { selected: { part: "venue", option: "park" } } },
      { id: "food", kind: "choice", question: "Who brings the food?", required: false, options: [{ id: "us", label: "We cook", consequence: "Cheaper, and more work on the day." }, { id: "them", label: "A caterer", consequence: "Costs more, and nothing to carry." }] },
      { id: "book", kind: "approve", action: "Book the venue", does: "Pays the deposit and holds the date.", where: "The venue's booking page", undo: "Cancel within a week for a refund." },
    ],
  });
  return { project, thread, venue, handbook, name, purge, board, colour };
}

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
// The desktop's and the tablet's rows (`.akrl`), and the phone's own Inbox (`.mbi-l`, MobileInbox.tsx).
const li = (id) => `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${id}"]`)})`;
const openGroups = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;
// Where the page is and what the Inbox draws, said when a row never shows.
const whereNow = `({ hash: location.hash, groups: [...document.querySelectorAll('.main .gp')].map((g) => g.dataset.group + ':' + g.querySelectorAll(':is(.akrl, .mbi-l) > li').length), view: !!document.querySelector('.main.akv') })`;
const part = (id, pid) => `${view(id)}.querySelector(${J(`[data-part="${pid}"]`)})`;
const pickIn = (id, pid, label) => `[...${part(id, pid)}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes(${J(label)})).querySelector('input').click()`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** A Focus row's Snooze, its button and its tick: where each is, whether Snooze has the focus, and whose the tick's middle is. */
const SNOOZE_AT = (id) => `(() => {
  const l = ${li(id)}, ra = l.querySelector(':scope > .ra'), b = ra.querySelector('button:not(.akr-pop)'), t = l.querySelector(':scope > :is(.apr, .mbi-tick)');
  const R = (e) => { const r = e.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, w: Math.round(r.width), h: Math.round(r.height) }; };
  const tick = t ? R(t) : null;
  const hit = tick ? document.elementFromPoint((tick.left + tick.right) / 2, (tick.top + tick.bottom) / 2) : null;
  const a = document.activeElement;
  return { active: a ? a.tagName.toLowerCase() + '.' + String(a.className).slice(0, 40) + ':' + (a.getAttribute('aria-label') ?? '').slice(0, 30) : null, display: getComputedStyle(ra).display, focused: ra.contains(document.activeElement), tickFocused: !!t && t === document.activeElement, expanded: b.getAttribute('aria-expanded'), ra: R(ra), btn: R(b), tick, tickHit: !!hit && t.contains(hit) };
})()`;
/** A key pressed on the keyboard (Tab, Shift+Tab, Escape), as a keyboard sends it, so what it focuses is :focus-visible. */
async function key(app, k, shift = false) {
  const code = { Tab: 9, Escape: 27 }[k];
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: code, modifiers: shift ? 8 : 0 });
  await sleep(150);
}
/** Snooze shown in sight: drawn, a finger's 44 square, ending 8px or more before the tick, and the tick still the tick's. */
const snoozeShown = (x) => x.display !== "none" && x.btn.w >= 44 && x.btn.h >= 44 && x.btn.right <= x.tick.left - 8 + 0.5 && x.btn.left >= 0 && x.tickHit;

test("Focus at 1440: rows that print their answer, the open ask on its own, every question on one page", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const s = seed(app.hub, "1440");
    const list = async () => {
      await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
      await app.until(`!!${li(s.venue)}`, 20_000);
      await app.until(`${openGroups} && !!${li(s.colour)} && !!${li(s.board)}`, 10_000);
    };

    step("the list: two groups, no batch, each row with the answer its tick sends, or why it has none");
    await list();
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.main .akrl > li[data-ask-id]')].map((l) => l.dataset.askId)`), [s.venue, s.handbook, s.name, s.purge, s.board, s.colour], "the newest first");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.main .gp h2 .one')].map((e) => e.firstChild?.textContent)`), ["Non-blocking"]);
    assert.equal(await app.run(`!!document.querySelector('.main [data-batch], .main .ba, .main .qkb')`), false);
    // Where the hub offers it, an answer that can be changed from the row is a button of its own (RowChooser.tsx).
    const rowOf = (id) => app.run(`(() => { const l = ${li(id)}; return { says: l.querySelector('.akr-a1 .rt')?.textContent ?? l.querySelector(':scope > .akr-chw .akr-ch-w')?.textContent ?? null, more: l.querySelector('.akr-a1 .akr-x')?.textContent ?? null, why: l.querySelector('.akr-no')?.textContent ?? null, tick: l.querySelector(':scope > .apr')?.getAttribute('aria-label') ?? null }; })()`);
    assert.deepEqual(await rowOf(s.venue), { says: "The hall", more: "+1", why: null, tick: `Send 2 answers: Plan the offsite day 1440` });
    assert.deepEqual(await rowOf(s.name), { says: "Juniper", more: null, why: null, tick: "Send answer: Name the release 1440" });
    const chooser = await app.run(`(__pill.the().status.features ?? []).includes('feat:inbox_row_chooser')`);
    assert.deepEqual(await rowOf(s.colour), chooser ? { says: "Choose", more: null, why: null, tick: null } : { says: null, more: null, why: "No recommendation", tick: null }, "nothing recommended: no tick, and its answers offered where the hub offers the row's menu");
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the list");

    step("in its thread, the card names its project by icon, and no link back to the thread it is in");
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
    await app.until(`[...document.querySelectorAll('.th article.ask')].some((a) => a.textContent.includes('Plan the offsite day 1440'))`, 20_000);
    const card = `[...document.querySelectorAll('.th article.ask')].find((a) => a.textContent.includes('Plan the offsite day 1440'))`;
    assert.equal(await app.run(`${card}.querySelector('.ask-from .akp .akp-n')?.textContent`), "Focus 1440");
    assert.equal(await app.run(`!!${card}.querySelector('.ask-from a')`), false, "never a link to where it already is");
    // Read it all: the same project and source on the ask's own screen; its Back is the thread, never the list.
    await app.until(`!!${card}?.querySelector('.rdl .lk')`, 10_000);
    await app.run(`${card}.querySelector('.rdl .lk').click()`);
    await app.until(`!!${view(s.venue)}?.querySelector('.ask-from .akp')`, 10_000);
    assert.equal(await app.run(`${view(s.venue)}.querySelector('.ask-from .akp-n')?.textContent`), "Focus 1440");
    assert.equal(await app.run(`!!${view(s.venue)}.querySelector('.akv-sp')`), false, "opened from a thread, it is no step of the list");
    // The ask's own Back (a phone's), else the sidebar's one Back, beside which it draws none (#38479).
    await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(${view(s.venue)}.querySelector('.akv-x'))`);
    await app.until(`location.hash === ${J(`#/p/${s.project}/t/${s.thread}`)}`, 10_000);

    step("a row opens the ask in the column: its own address, the title holding the keyboard, the count of the list");
    await list();
    const order = await app.run(`[...document.querySelectorAll('.main .akrl > li[data-ask-id]')].map((l) => l.dataset.askId)`);
    assert.equal(order.length, 6);
    await app.run(`${li(s.venue)}.querySelector('.ar').click()`);
    await app.until(`location.hash === ${J(`#/p/${s.project}/inbox/${s.venue}`)} && !!${view(s.venue)}?.querySelector('.akq')`, 15_000);
    // A wide window keeps the list, the open one's row marked (`shell/inboxSplit.ts`).
    assert.equal(await app.run(`${li(s.venue)}?.classList.contains('akr-op') ?? null`), true, "the list stays beside it, its row marked");
    assert.equal(await app.run(`document.activeElement?.id`), `akv-${s.venue}-h`);
    assert.equal(await app.run(`${view(s.venue)}.querySelector('.akv-pos')?.textContent.trim()`), `${order.indexOf(s.venue) + 1} of 6`);
    assert.equal(await app.run(`${view(s.venue)}.querySelector('.akv-from .akp .akp-n')?.textContent`), "Focus 1440");

    step("the ledger: Why, the questions' index, the parts named, then what it rests on");
    const labels = await app.run(`[...${view(s.venue)}.querySelectorAll('.akl > .akl-r > dt')].map((d) => d.textContent.trim())`);
    assert.deepEqual(labels, ["Why", "3 questions", "What I found", "What else I saw", "Measured", "Not checked", "Plan"]);
    const story = await app.run(`getComputedStyle(${view(s.venue)}.querySelector('.akl .akl-r > dd')).color === getComputedStyle(${view(s.venue)}.querySelector('.akq-h')).color`);
    assert.equal(story, true, "the agent's words are never greyed");

    step("every question on one page: the recommendation tagged and picked once, a field of its own, Skip this one");
    const venueRows = await app.run(`[...${part(s.venue, "venue")}.querySelectorAll('.aop-o')].map((o) => [o.querySelector('b').textContent, !!o.querySelector('.aop-r'), o.querySelector('input').checked])`);
    assert.deepEqual(venueRows, [["The hall", true, true], ["The park", false, false], ["Answer in words", false, false]]);
    assert.equal(await app.run(`${part(s.venue, "venue")}.querySelector('.akf textarea')?.placeholder`), "Add a comment");
    assert.ok((await app.run(`${part(s.venue, "food")}.textContent`)).includes("Skip this one"));
    assert.equal(await app.run(`!!${part(s.venue, "food")}.querySelector('.akf')`), false, "no field before anything is picked");
    assert.equal(await app.run(`${view(s.venue)}.querySelectorAll('.akf').length`), 1, "never one shared field for several questions");
    assert.equal(await app.run(`[...${view(s.venue)}.querySelectorAll('.akq-h .n')].map((n) => n.textContent).join()`), "1,2,3");
    assert.equal(await app.run(`${view(s.venue)}.querySelector('.akb .btn.pri')?.textContent.trim()`), "Send 1 recommended", "the asker's own pick, said so");

    step("a follow-up arrives under the answer that calls for it; a comment stays with its own question");
    await app.run(pickIn(s.venue, "venue", "The park"));
    await app.until(`!!${part(s.venue, "rain")} && ${part(s.venue, "rain")}.classList.contains('akq-new')`);
    assert.equal(await app.run(`[...${view(s.venue)}.querySelectorAll('.akq-h .n')].map((n) => n.textContent).join()`), "1,2,3,4");
    await app.run(typeInto(`${part(s.venue, "venue")}.querySelector('.akf textarea')`, "Bring tents"));

    step("Send with answers missing sends nothing: it brings the first into view, focused, and says what is missing");
    await settled(app, `ask:${s.venue}`);
    await app.run(`${view(s.venue)}.querySelector('.akb .btn.pri').click()`);
    await app.until(`(${part(s.venue, "rain")}.querySelector('.akq-er')?.textContent ?? '') === 'Write your answer'`);
    await app.until(`document.activeElement === ${part(s.venue, "rain")}.querySelector('textarea')`, 5_000);
    assert.equal(await app.run(`${part(s.venue, "book")}.querySelector('.akq-er')?.textContent`), "Pick one");
    assert.equal(askRow(app.hub, s.venue)?.state, "open", "nothing sent");
    await app.run(typeInto(`${part(s.venue, "rain")}.querySelector('textarea')`, "Move under the trees"));
    await app.until(`!${part(s.venue, "rain")}.querySelector('.akq-er')`);
    await app.run(pickIn(s.venue, "food", "Skip this one"));
    await app.until(`!${part(s.venue, "food")}.querySelector('.akf')`);
    await app.run(pickIn(s.venue, "book", "Approve"));
    await app.until(`!${part(s.venue, "book")}.querySelector('.akq-er')`);
    const readBack = await app.run(`[...${view(s.venue)}.querySelectorAll('.akb-rb .akb-i')].map((b) => b.textContent.trim())`);
    assert.deepEqual(readBack, ["1The park", "2Move under the trees", "3Skipped", "4Approve"]);
    assert.equal(await app.run(`${view(s.venue)}.querySelector('.akb .btn.pri').textContent.trim()`), "Send 3 answers");

    step("a read-back item jumps to its question: focused, a band behind it");
    await app.run(`${view(s.venue)}.querySelector('.akb-rb .akb-i').dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }))`);
    await app.until(`document.activeElement?.id === ${J(`akv-${s.venue}-venue-h`)} && document.activeElement.classList.contains('akq-here')`);

    step("Escape: the list, the keyboard on the row that was open; opened again, what was picked and typed is there");
    await app.run(`document.body.focus(); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
    await app.until(`!!${li(s.venue)} && document.activeElement?.closest('li')?.dataset.askId === ${J(s.venue)}`, 10_000);
    await app.run(`${li(s.venue)}.querySelector('.ar').click()`);
    await app.until(`!!${part(s.venue, "rain")} && ${part(s.venue, "venue")}.querySelector('.akf textarea').value === 'Bring tents'`, 10_000);

    step("J and K step through the list's asks; the count follows");
    const i = order.indexOf(s.venue);
    await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', bubbles: true }))`);
    if (i < order.length - 1) {
      await app.until(`location.hash.endsWith(${J(`/inbox/${order[i + 1]}`)}) && !!${view(order[i + 1])}`);
      assert.equal(await app.run(`${view(order[i + 1])}.querySelector('.akv-pos').textContent.trim()`), `${i + 2} of 6`);
      await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', bubbles: true }))`);
    }
    await app.until(`location.hash.endsWith(${J(`/inbox/${s.venue}`)}) && !!${part(s.venue, "rain")}`);

    step("Open thread, then the browser's Back: the ask again, with what was typed kept");
    await app.until(`!!${view(s.venue)}.querySelector('.akv-acts .ask-src')`);
    assert.equal(await app.run(`${view(s.venue)}.querySelector('.akv-acts .ask-src').textContent.trim()`), "Open thread");
    await app.run(`${view(s.venue)}.querySelector('.akv-acts .ask-src').click()`);
    await app.until(`location.hash === ${J(`#/p/${s.project}/t/${s.thread}`)}`, 10_000);
    await app.run(`history.back(), true`);
    await app.until(`location.hash === ${J(`#/p/${s.project}/inbox/${s.venue}`)} && ${part(s.venue, "rain")}?.querySelector('textarea')?.value === 'Move under the trees'`, 15_000);

    step("sent: every answer at once with its comment, and the next ask is there at once, held from a second press of a mouse that bounces");
    await app.until(`!!${view(s.venue)}?.querySelector('.akb .btn.pri')`);
    // The way back put the stepper's place aside: opened from the list again, so the next follows.
    // Beside the sidebar's one Back, the ask draws none of its own (#38479).
    await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(${view(s.venue)}.querySelector('.akv-x'))`);
    await app.until(`!!${li(s.venue)} && !${view(s.venue)}`);
    await app.run(`${li(s.venue)}.querySelector('.ar').click()`);
    await app.until(`!!${view(s.venue)}?.querySelector('.akb .btn.pri')`);
    await settled(app, `ask:${s.venue}`);
    const next = order.slice(i + 1)[0] ?? null;
    // Answered, and pressed again at once (`BOUNCE`): it lets go on the next ask, once that takes a press.
    const bounced = await app.run(`(async () => {
      const bounce = ${BOUNCE};
      ${view(s.venue)}.querySelector('.akb .btn.pri').click();
      bounce.down();
      if (!${J(next)}) return null;
      for (const end = performance.now() + 5000; performance.now() < end; await new Promise((r) => setTimeout(r))) {
        const b = () => ${view(next)}?.querySelector('.akb .btn.pri');
        if (b()) return bounce.up(${J(`ask:${next}`)}, b);
      }
      return false;
    })()`);
    if (next) assert.equal(bounced, true, "the next ask came up, its answer under the hand");
    const sent = await waitFor("the venue answered", () => (askRow(app.hub, s.venue)?.state === "answered" ? askRow(app.hub, s.venue) : null));
    const ans = Object.fromEntries((sent.parts ?? []).map((p) => [p.id, p.answer ?? null]));
    assert.deepEqual(ans.venue?.value, { kind: "chosen", options: ["park"] });
    assert.equal(ans.venue?.note, "Bring tents");
    assert.deepEqual(ans.rain?.value, { kind: "text", text: "Move under the trees" });
    assert.equal(ans.food, null, "skipped: left out");
    assert.deepEqual(ans.book?.value, { kind: "yes" });
    if (next) {
      await app.until(`location.hash.endsWith(${J(`/inbox/${next}`)}) && !!${view(next)}?.querySelector('.akb .btn')`, 15_000);
      await sleep(300);
      assert.equal(askRow(app.hub, next)?.state, "open", "the ask that opened by itself took no press yet");
    }
    await app.until(`(document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent ?? '').startsWith('Answered')`);

    step("Undo: the answers taken back, and the ask that was answered opens again");
    await app.run(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]').click()`);
    await waitFor("the venue open again", () => askRow(app.hub, s.venue)?.state === "open");
    await app.until(`location.hash.endsWith(${J(`/inbox/${s.venue}`)})`, 10_000);

    step("ticks in a run share one toast and one Undo; a row that just moved takes no press");
    await list();
    await settled(app, `row:${s.handbook}`);
    // Ticked, then the row that closes up under the hand pressed at once (a mouse's bounce): not taken. The one that deletes,
    // pressed as soon as any other row takes a press, is not either: nothing takes that answer back, so it waits longer.
    const early = await app.run(`(async () => {
      const F = __pillFocus, bounce = ${BOUNCE}, tick = (l) => l?.querySelector(':scope > .apr'), end = performance.now() + 8000;
      const until = async (ok) => { while (!ok()) { if (performance.now() > end) return false; await new Promise((r) => setTimeout(r)); } return true; };
      tick(${li(s.handbook)}).click();
      bounce.down();
      if (!(await until(() => !${li(s.handbook)}))) return 'the row never left';
      if (!(await bounce.up(${J(`row:${s.name}`)}, () => tick(${li(s.name)})))) return 'no press on the next row counts';
      if (!(await until(() => F.pressCounts(${J(`row:${s.name}`)}, performance.now()) && F.pressCounts(${J(`row:${s.purge}`)}, performance.now())))) return 'no row takes a press';
      if (F.pressSettled(${J(`row:${s.purge}`)}, performance.now())) return 'the one that deletes waits no longer';
      tick(${li(s.purge)}).click();
      return 'pressed';
    })()`);
    assert.equal(early, "pressed");
    await waitFor("the handbook published", () => askRow(app.hub, s.handbook)?.state === "answered");
    await sleep(250);
    assert.equal(askRow(app.hub, s.name)?.state, "open", "a row that just moved takes no press");
    assert.equal(askRow(app.hub, s.purge)?.state, "open", "nor the one that deletes, a while longer");
    await settled(app, `row:${s.name}`);
    await app.run(`${li(s.name)}.querySelector(':scope > .apr').click()`);
    await waitFor("the release named", () => askRow(app.hub, s.name)?.state === "answered");
    await app.until(`(document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent ?? '') === 'Answered 2 asks'`);
    await app.run(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]').click()`);
    await waitFor("both back", () => askRow(app.hub, s.handbook)?.state === "open" && askRow(app.hub, s.name)?.state === "open");
    await app.until(`!!${li(s.handbook)} && !!${li(s.name)}`, 15_000);

    step("a drag across ticks answers every row it crosses, one at a time for the one that deletes");
    await sleep(600);
    const now = await app.run(`[...document.querySelectorAll('.main .akrl > li[data-ask-id]')].map((l) => l.dataset.askId)`);
    const ticked = now.filter((x) => [s.venue, s.handbook, s.name, s.purge, s.board].includes(x));
    const first = ticked[0];
    const last = ticked[ticked.length - 1];
    const at = async (id) => app.run(`(() => { const r = ${li(id)}.querySelector(':scope > .apr').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    const [x1, y1] = await at(first);
    const [, y2] = await at(last);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
    for (let k = 1; k <= 10; k++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 + ((y2 - y1) * k) / 10, button: "left", buttons: 1 });
    const mid = await app.run(`({ swept: [...document.querySelectorAll('.main .akrl > li.swept')].map((l) => l.dataset.askId), passed: [...document.querySelectorAll('.main .akrl > li.pass')].map((l) => [l.dataset.askId, l.querySelector('.akr-solo')?.textContent, getComputedStyle(l.querySelector(':scope > .apr')).opacity]) })`);
    assert.deepEqual(mid.passed, [[s.purge, "One at a time", "0.4"]], J(mid));
    assert.ok(mid.swept.length >= 2 && !mid.swept.includes(s.purge), J(mid));
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x1, y: y2, button: "left", buttons: 0, clickCount: 1 });
    for (const id of mid.swept) await waitFor(`${id} answered by the drag`, () => askRow(app.hub, id)?.state === "answered");
    assert.equal(askRow(app.hub, s.purge)?.state, "open", "the ask that deletes goes by its own tick");
    await app.until(`(document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent ?? '').endsWith(' ${mid.swept.length} asks')`);
    assert.equal(await app.run(`!!${li(s.colour)}.querySelector(':scope > .apr')`), false, "still no tick where nothing is ready");

    step("Home: every row by its project's icon and name, and no filter bar above them");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`${openGroups} && !!${li(s.colour)}`, 15_000);
    assert.equal(await app.run(`${li(s.colour)}.querySelector('.l2 .akp .akp-n')?.textContent`), "Focus 1440");
    assert.equal(await app.run(`!!${li(s.colour)}.querySelector('.l2 .akp .akp-i')`), true);
    assert.equal(await app.run(`!document.querySelector('.main .nfr')`), true, "no filter bar on Home's Inbox");

    const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("Focus, Step 4: rows answer in one step, a drag holds to what it lit, touch scrolls, an update waits", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Focus fixes" }));
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Plan the fixes" }));
    const context = "The team needs these settled today so the release notes can go out before the weekend.";
    const raise = (title, parts) => {
      const out = cmd(app.hub, "ask.raise", { title, context, parts }, thread);
      const id = madeId(out) ?? rows(app.hub, "ask").find((a) => a.title === title)?.id;
      assert.ok(id, J(out).slice(0, 400));
      return id;
    };
    const opt = (id, label) => ({ id, label, consequence: `${label}, as said.` });
    const approve = (action, id) => ({ ...(id ? { id } : {}), kind: "approve", action, does: `${action}, once.`, where: "The release", undo: "Take it back from the release page." });
    const two = raise("Two at once", [{ id: "c", kind: "choice", question: "Which notes?", recommended: "short", options: [opt("short", "Short notes"), opt("long", "Long notes")] }, approve("Ship the notes", "ok")]);
    const branch = raise("A branch inside", [
      { id: "where", kind: "choice", question: "Where?", recommended: "out", options: [opt("in", "Inside"), opt("out", "Outside")] },
      { id: "rain", kind: "text", question: "And if it rains?", when: { selected: { part: "where", option: "out" } } },
    ]);
    const d1 = raise("Drag one", [approve("Archive the first board")]);
    const d2 = raise("Drag two", [approve("Archive the second board")]);
    const d3 = raise("Drag three", [approve("Archive the third board")]);
    const d4 = raise("Drag four", [approve("Archive the fourth board")]);
    const recs = raise("Pick the tone", [{ id: "tone", kind: "choice", question: "Which tone?", recommended: "warm", options: [opt("warm", "Warm"), opt("plain", "Plain")] }]);
    const later = raise("Name the sprint", [{ id: "name", kind: "choice", question: "Which name?", options: [opt("oak", "Oak"), opt("elm", "Elm")] }]);
    const list = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`${openGroups} && !!${li(d4)} && !!${li(later)}`, 20_000);
    };
    // Every command the page sends, by name, from here on.
    await app.run(`(() => { const p = __pill.the(); if (!p.__sent) { const o = p.send.bind(p); p.send = (n, a, opts) => { window.__sent.push([n, a]); return o(n, a, opts); }; p.__sent = true; } window.__sent = []; return true; })()`);
    const sent = () => app.run(`window.__sent.map(([n, a]) => [n, (a?.answers ?? []).length])`);

    step("a row that sends two answers sends them in one step, all taken or none");
    await list();
    assert.equal(await app.run(`${li(two)}.querySelector(':scope > .apr')?.getAttribute('aria-label')`), "Send 2 answers: Two at once");
    await app.run(`window.__sent.length = 0, true`);
    await settled(app, `row:${two}`);
    await app.run(`${li(two)}.querySelector(':scope > .apr').click()`);
    await waitFor("two answered", () => askRow(app.hub, two)?.state === "answered").catch(async (e) => {
      throw new Error(`${e.message}\n${await app.run(`JSON.stringify({ hash: location.hash, sent: window.__sent.map(([n, a]) => [n, JSON.stringify(a).slice(0, 300)]), err: [...document.querySelectorAll('.ask-err')].map((x) => x.textContent), row: ${li(two)}?.outerHTML.slice(0, 600) ?? null })`)}\n${J(askRow(app.hub, two)).slice(0, 600)}`);
    });
    assert.deepEqual((await sent()).filter(([n]) => n.startsWith("ask.answer")), [["ask.answer_many", 2]], "one atomic step, never one part alone");

    step("a row whose plan brings a follow-up in has no tick: it is read on the ask");
    assert.deepEqual(await app.run(`({ tick: !!${li(branch)}.querySelector(':scope > .apr'), why: ${li(branch)}.querySelector('.akr-no')?.textContent })`), { tick: false, why: "Follow-up inside" });

    step("a drag answers only what it lit, over the rows as they stood: one that leaves meanwhile, or comes under a still pointer, is not taken");
    await sleep(500);
    const ids = await app.run(`[...document.querySelectorAll('.main .akrl > li[data-ask-id]')].map((l) => l.dataset.askId).filter((x) => ${J([d1, d2, d3, d4])}.includes(x))`);
    assert.equal(ids.length, 4);
    const at = async (id) => app.run(`(() => { const r = ${li(id)}.querySelector(':scope > .apr').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    const [x1, y1] = await at(ids[0]);
    const [, y3] = await at(ids[2]);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: x1, y: y1, button: "left", buttons: 1, clickCount: 1 });
    for (let k = 1; k <= 8; k++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x1, y: y1 + ((y3 - y1) * k) / 8, button: "left", buttons: 1 });
    await app.until(`${li(ids[2])}?.classList.contains('swept')`);
    // The middle one leaves the list under the still pointer: the row below moves up under it.
    assert.ok(cmd(app.hub, "ask.withdraw", { ask: ids[1], note: "Not needed after all." }).ok !== false);
    await app.until(`!${li(ids[1])}`, 15_000);
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x1, y: y3, button: "left", buttons: 0, clickCount: 1 });
    await waitFor("the lit rows answered", () => askRow(app.hub, ids[0])?.state === "answered" && askRow(app.hub, ids[2])?.state === "answered");
    await sleep(600);
    assert.equal(askRow(app.hub, ids[3])?.state, "open", "a row that came under the pointer after it was lit is not taken");
    assert.equal(askRow(app.hub, ids[1])?.state, "withdrawn", "the one that left is not answered");
    await app.until(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]')`);
    await app.run(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]').click()`);
    await waitFor("both back", () => askRow(app.hub, ids[0])?.state === "open" && askRow(app.hub, ids[2])?.state === "open");
    await app.until(`!!${li(ids[0])} && !!${li(ids[2])}`, 15_000);

    step("a drag across ticks let go off the rows answers nothing and clears its highlight, as the sidebar's sweep");
    await sleep(600);
    {
      const [ox1, oy1] = await at(ids[0]);
      const [, oy3] = await at(ids[2]);
      // Off the rows: straight beside the third, in the sidebar's column, so the drag never crosses back over a row and
      // is still lit to the third as it is let go (a release that committed would answer the first three).
      const off = await app.run(`(() => { const r = document.querySelector('.app > .col').getBoundingClientRect(); const p = [r.left + r.width / 2, ${oy3}]; const hit = document.elementFromPoint(...p); return hit?.closest('.col') && !hit.closest('[data-ask-id]') ? p : null; })()`);
      assert.ok(off, "beside the rows, in the sidebar's column, is off every row");
      await app.run(`window.__sent.length = 0, true`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: ox1, y: oy1 });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: ox1, y: oy1, button: "left", buttons: 1, clickCount: 1 });
      for (let k = 1; k <= 8; k++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: ox1, y: oy1 + ((oy3 - oy1) * k) / 8, button: "left", buttons: 1 });
      await app.until(`${li(ids[2])}?.classList.contains('swept')`);
      for (let k = 1; k <= 8; k++) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: ox1 + ((off[0] - ox1) * k) / 8, y: oy3, button: "left", buttons: 1 });
      assert.deepEqual(await app.run(`[${li(ids[0])}, ${li(ids[2])}].map((l) => !!l?.classList.contains('swept'))`), [true, true], "still lit to the third as it is let go");
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: off[0], y: off[1], button: "left", buttons: 0, clickCount: 1 });
      await app.until(`document.querySelectorAll('.main .akrl > li.swept').length === 0`);
      // The decision is made in the release's own turn (answering marks a row's tick busy before anything is awaited),
      // so once the highlight is gone nothing can still be on its way.
      assert.deepEqual(
        await app.run(`({ sent: window.__sent.filter(([n]) => n.startsWith('ask.answer')).length, undo: !!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving])'), busy: [${[ids[0], ids[2], ids[3]].map(li).join(", ")}].filter((l) => l?.querySelector(':scope > .apr')?.disabled).length })`),
        { sent: 0, undo: false, busy: 0 },
        "let go off the rows, nothing is sent and there is nothing to undo",
      );
      assert.deepEqual([ids[0], ids[2], ids[3]].map((x) => askRow(app.hub, x)?.state), ["open", "open", "open"], "let go off the rows, nothing is answered");
    }

    step("a finger dragged down the ticks at once scrolls and answers nothing; a tap on one tick answers it (held first, it sweeps: inbox-unified-sweep.test.mjs)");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    await sleep(600);
    const [tx, ty1] = await at(ids[0]);
    const [, ty3] = await at(ids[2]);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: tx, y: ty1 }] });
    for (let k = 1; k <= 6; k++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: tx, y: ty1 + ((ty3 - ty1) * k) / 6 }] });
    assert.equal(await app.run(`document.querySelectorAll('.main .akrl > li.swept').length`), 0, "nothing lit under a finger");
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await sleep(800);
    assert.deepEqual([ids[0], ids[2], ids[3]].map((x) => askRow(app.hub, x)?.state), ["open", "open", "open"], "a swipe answered nothing");
    await settled(app, `row:${ids[3]}`);
    const [qx, qy] = await at(ids[3]);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: qx, y: qy }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await waitFor("a tap answers its row", () => askRow(app.hub, ids[3])?.state === "answered");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });

    step("a row whose answer changes in place waits before its tick counts");
    await sleep(500);
    assert.equal(await app.run(`${li(recs)}.querySelector(':is(.akr-a1 .rt, .akr-ch-w)')?.textContent`), "Warm");
    assert.ok(cmd(app.hub, "ask.update", { ask: recs, reason: "Plain reads better for release notes.", replace_parts: [{ id: "tone", kind: "choice", question: "Which tone?", recommended: "plain", options: [opt("warm", "Warm"), opt("plain", "Plain")] }] }, thread).ok !== false);
    await app.until(`${li(recs)}?.querySelector(':is(.akr-a1 .rt, .akr-ch-w)')?.textContent === 'Plain'`, 15_000);
    await app.run(`${li(recs)}.querySelector(':scope > .apr').click()`);
    await sleep(250);
    assert.equal(askRow(app.hub, recs)?.state, "open", "a tick on an answer that just changed is not taken");

    step("an update while the ask is open waits: one line, nothing moves, what was typed stays; Show changes, and a press waits again");
    await app.run(`${li(later)}.querySelector('.ar').click()`);
    await app.until(`!!${view(later)}?.querySelector('.akb .akf textarea')`, 15_000);
    await app.run(typeInto(`${view(later)}.querySelector('.akb .akf textarea')`, "Short names only."));
    assert.ok(cmd(app.hub, "ask.update", { ask: later, reason: "Added a third name the team suggested.", title: "Name the sprint, three ways", replace_parts: [{ id: "name", kind: "choice", question: "Which name?", options: [opt("oak", "Oak"), opt("elm", "Elm"), opt("ash", "Ash")] }] }, thread).ok !== false);
    await app.until(`(${view(later)}?.querySelector('.akv-up')?.textContent ?? '').includes('updated this ask')`, 15_000);
    assert.equal(await app.run(`${view(later)}.querySelector('h1').textContent.trim()`), "Name the sprint", "nothing moved");
    assert.equal(await app.run(`${view(later)}.querySelectorAll('.aop-o').length`), 3, "the options as they were read (two, and Answer in words)");
    await app.run(`[...${view(later)}.querySelectorAll('.akv-up .btn')].find((b) => b.textContent.trim() === 'Show changes').click()`);
    await app.until(`${view(later)}.querySelector('h1').textContent.trim() === 'Name the sprint, three ways' && !${view(later)}.querySelector('.akv-up')`, 10_000);
    assert.equal(await app.run(`${view(later)}.querySelector('.akl-ch')?.open`), true, "its changes, listed");
    assert.ok((await app.run(`${view(later)}.querySelector('.akl-ch').textContent`)).includes("Added a third name"));
    assert.equal(await app.run(`${view(later)}.querySelector('.akb .akf textarea').value`), "Short names only.", "what was typed stays");
    await app.run(`[...${view(later)}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes('Ash')).querySelector('input').click(); ${view(later)}.querySelector('.akb .btn.pri').click()`);
    await sleep(300);
    assert.equal(askRow(app.hub, later)?.state, "open", "a press right after the update was shown does not count");
    await settled(app, `ask:${later}`);
    await app.run(`${view(later)}.querySelector('.akb .btn.pri').click()`);
    const named = await waitFor("named", () => (askRow(app.hub, later)?.state === "answered" ? askRow(app.hub, later) : null));
    assert.deepEqual(named.parts[0].answer.value, { kind: "chosen", options: ["ash"] });
    assert.equal(named.parts[0].answer.note, "Short names only.");

    step("a value given by its own controls (a private part) holds while an update waits: the update shows, nothing goes; looked at and settled, it goes");
    const secret = raise("Give the staging key", [{ id: "key", kind: "private", what: "The staging API key, so the deploy can run tonight." }]);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`${openGroups} && !!${li(secret)}`, 15_000).catch(async (e) => { throw new Error(`${e.message}\n${J(await app.run(whereNow))}`); });
    await app.run(`${li(secret)}.querySelector('.ar').click()`);
    await app.until(`!!${part(secret, "key")}?.querySelector('.akv-ctl .acts .lk')`, 15_000);
    await app.run(`[...${part(secret, "key")}.querySelectorAll('.akv-ctl .acts .lk')].find((b) => b.textContent.trim() === 'Answer in words').click()`);
    await app.until(`!!${part(secret, "key")}.querySelector('.akv-ctl form input, .akv-ctl form textarea')`);
    await app.run(typeInto(`${part(secret, "key")}.querySelector('.akv-ctl form input, .akv-ctl form textarea')`, "Kept in the vault, under staging."));
    assert.ok(cmd(app.hub, "ask.update", { ask: secret, reason: "The key is for the new staging cluster.", title: "Give the new staging key" }, thread).ok !== false);
    await app.until(`!!${view(secret)}?.querySelector('.akv-up')`, 15_000);
    await app.run(`window.__sent.length = 0, ${part(secret, "key")}.querySelector('.akv-ctl form').requestSubmit(), true`);
    await app.until(`!${view(secret)}.querySelector('.akv-up') && ${view(secret)}.querySelector('h1').textContent.trim() === 'Give the new staging key'`, 10_000);
    await sleep(300);
    assert.deepEqual(await app.run(`window.__sent.filter(([n]) => n.startsWith('ask.answer')).length`), 0, "nothing went while the update waited");
    assert.equal(askRow(app.hub, secret)?.parts?.[0]?.answer ?? null, null);
    assert.equal(await app.run(`${part(secret, "key")}.querySelector('.akv-ctl form input, .akv-ctl form textarea').value`), "Kept in the vault, under staging.", "what was typed stays");
    await settled(app, `ask:${secret}`);
    await app.run(`${part(secret, "key")}.querySelector('.akv-ctl form').requestSubmit(), true`);
    await waitFor("the value given", () => askRow(app.hub, secret)?.parts?.[0]?.answer);

    step("several questions, one a draft: a step the hub refuses sends no draft, and each question says why");
    const MIXED = "Reply to the venue and pick the day";
    assert.ok(cmd(app.hub, "ask.raise", { thread, title: MIXED, parts: [{ id: "day", kind: "choice", question: "Which day?", options: [opt("mon", "Monday"), opt("tue", "Tuesday")] }, { id: "note", kind: "draft", recipient: "the venue", text: "We confirm Monday." }] }).ok !== false);
    const mixed = await waitFor("mixed raised", () => rows(app.hub, "ask").find((a) => a.title === MIXED)?.id);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`${openGroups} && !!${li(mixed)}`, 15_000).catch(async (e) => { throw new Error(`${e.message}\n${J(await app.run(whereNow))}`); });
    await app.run(`${li(mixed)}.querySelector('.ar').click()`);
    await app.until(`!!${part(mixed, "note")}?.querySelector('.aop-o')`, 15_000);
    await app.run(pickIn(mixed, "day", "Monday"));
    await app.run(pickIn(mixed, "note", "Send"));
    // Every answer this page sends is one the hub refuses: an option the question never had.
    await app.run(`(() => { const p = __pill.the(); const o = p.send.bind(p); p.send = (n, a, opts) => o(n, n === 'ask.answer_many' ? { ...a, answers: a.answers.map((x) => ({ ...x, value: { kind: 'chosen', options: ['nope'] } })) } : n === 'ask.answer' ? { ...a, value: { kind: 'chosen', options: ['nope'] } } : a, opts); window.__sent.length = 0; return true; })()`);
    await settled(app, `ask:${mixed}`);
    await app.run(`${view(mixed)}.querySelector('.akb .btn.pri').click()`);
    await app.until(`!!${view(mixed)}?.querySelector('.ask-err')`, 15_000);
    const tried = await app.run(`window.__sent.map(([n, a]) => [n, a?.part ?? (a?.answers ?? []).map((x) => x.part).join()])`);
    assert.ok(!tried.some(([, part]) => part === "note"), `no draft sent before the answers were taken: ${J(tried)}`);
    assert.deepEqual((askRow(app.hub, mixed)?.parts ?? []).map((x) => x.answer ?? null), [null, null], "nothing answered");

    step("Always on a gated approval in Focus: what it grants said under the bar, read with the button; none without a gate");
    const GATED = "Post the notice on the board";
    assert.ok(cmd(app.hub, "ask.raise", { thread, title: GATED, gate: "outside", parts: [{ kind: "approve", action: "Post the notice", does: "Puts it on the board.", where: "The notice board", undo: "Take it down." }] }).ok !== false);
    const gated = await waitFor("gated raised", () => rows(app.hub, "ask").find((a) => a.title === GATED)?.id);
    const plain = raise("Ship the small fix", [approve("Ship the small fix")]);
    const openIt = async (id) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`${openGroups} && !!${li(id)}`, 15_000).catch(async (e) => { throw new Error(`${e.message}\n${J(await app.run(whereNow))}`); });
      await app.run(`${li(id)}.querySelector('.ar').click()`);
      await app.until(`!!${view(id)}?.querySelector('.akb .acts .btn')`, 15_000);
    };
    await openIt(gated);
    const alw = await app.until(`(() => { const v = ${view(gated)}; const b = [...v.querySelectorAll('.akb .acts .btn')].find((x) => x.textContent.trim() === 'Always'); const sc = b && document.getElementById(b.getAttribute('aria-describedby') ?? ''); return sc && { text: sc.textContent, cls: sc.className, inBar: !!sc.closest('.akb') }; })()`, 10_000);
    assert.equal(alw.cls, "ask-alw");
    assert.ok(alw.inBar && /^Always approves every outside action/.test(alw.text), J(alw));
    await openIt(plain);
    assert.deepEqual(await app.run(`({ always: [...${view(plain)}.querySelectorAll('.akb .acts .btn')].some((x) => x.textContent.trim() === 'Always'), scope: !!${view(plain)}.querySelector('.ask-alw') })`), { always: false, scope: false }, "no Always, and no scope line, without a gate");

    const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`Focus at ${width}, in Dark and Light: the list and the open ask fit, every floor of layout-lint held`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    try {
      // A phone is under a finger, said rather than left to headless Chrome, whose own pointer hovers since 160
      // (browser.mjs, `hover`): touch emulation gives the coarse pointer and the no-hover media this pass reads. It holds
      // across the paper pass's navigation (the page's target, not its document).
      if (phone) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        assert.equal(await app.run(`matchMedia('(any-hover: none)').matches && matchMedia('(pointer: coarse)').matches`), true, "390: a finger, nothing that hovers");
      }
      for (const mode of ["ink", "paper"]) {
        const tag = `${width} ${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        const s = seed(app.hub, tag);
        // On the phone, a notice the thread posts (a hub alert is never listed): its foot's Open thread is read with the
        // rows, a finger's 44 target.
        if (phone) cmd(app.hub, "notice.post", { project: s.project, thread: s.thread, text: `The venue shortlist is ready ${tag}`, key: `venue-${tag}` }, s.thread);
        const check = async (where) => {
          const wide = await app.run(`document.scrollingElement.scrollWidth - window.innerWidth`);
          assert.ok(wide <= 1, `${tag} ${where}: the page runs ${wide}px past the screen`);
          assert.deepEqual(await app.run(bareControls), [], `${tag} ${where}: a bare control`);
          const issues = [];
          for (const x of await app.run(lint.audit)) issues.push(x);
          const floors = await app.run(lint.floors(phone));
          for (const x of floors.issues) issues.push(x);
          for (const x of floors.taps.cut) issues.push({ rule: "touch-target-cut", detail: x.detail, within: x.within });
          const mine = issues.filter((x) => /akr|akv|akq|akl|akb|akp|akt|aks|akf|mbi|Needs you|Focus/.test(J(x)));
          assert.deepEqual(mine, [], `${tag} ${where}: layout-lint`);
        };
        step(`${tag} the list`);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
        await app.until(`!!${li(s.venue)}`, 20_000).catch(async (e) => {
          const at = await app.run(`({ hash: location.hash, h1: document.querySelector('.main h1')?.textContent, groups: [...document.querySelectorAll('.main .gp h2')].map((h) => h.textContent + ':' + h.querySelector('.fw')?.getAttribute('aria-expanded')), rows: document.querySelectorAll('.main :is(.akrl, .mbi-l) > li').length, nil: document.querySelector('.main .nil')?.textContent ?? null, copy: __pill.the().row('ask', ${J(s.venue)})?.project ?? null })`);
          throw new Error(`${e.message}\n${J(at)}`);
        });
        await app.until(`${openGroups} && !!${li(s.colour)}`);
        await check("the list");
        if (width === 834) {
          // A tablet's pane beside the sidebar: the answer each tick sends, and the grey why where none is ready, on a
          // line of their own, whole: never cut to a fragment beside who asked.
          const an = await app.run(`[...document.querySelectorAll('.main .akrl > li.akr > .ar.akr')].filter((ar) => ar.getClientRects().length).map((ar) => {
            const own = ar.parentElement.querySelector(':scope > .akr-chw');
            const a = own ?? ar.querySelector('.akr-an');
            const cut = [a, ...a.querySelectorAll('.rt, .akr-x')].filter((e) => e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1).map((e) => e.className);
            return { text: a.textContent.trim(), why: a.classList.contains('akr-no') || a.textContent.trim() === 'Choose', share: Math.round((a.getBoundingClientRect().width / ar.getBoundingClientRect().width) * 100), cut };
          })`);
          assert.ok(an.length >= 4 && an.some((x) => x.why) && an.some((x) => !x.why), `${tag}: rows with an answer and with a why: ${J(an)}`);
          assert.deepEqual(an.filter((x) => x.cut.length || x.share < 70), [], `${tag}: every answer and why whole, across the row`);
          // The row stands from its top (waves/active #40957): the mark, the title's first line, Snooze and the tick on one
          // middle, however many lines the row takes. Who asked and the time share the third line, paired (the grid's
          // 12px between them), never the time stranded at the row's far end; nothing runs past the row.
          const geo = await app.run(`[...document.querySelectorAll('.main .akrl > li.akr:not(.akno)')].filter((li) => li.getClientRects().length).map((li) => {
            const mid = (e) => { if (!e || !e.getClientRects().length) return null; const r = e.getBoundingClientRect(); return r.top + r.height / 2; };
            const ar = li.querySelector(':scope > .ar.akr'), l1 = ar.querySelector(':scope > .l1');
            const who = ar.querySelector(':scope > .l2').getBoundingClientRect(), at = ar.querySelector(':scope > .akr-at').getBoundingClientRect(), row = ar.getBoundingClientRect();
            const line = l1.getBoundingClientRect().top + parseFloat(getComputedStyle(l1).lineHeight) / 2;
            const at3 = [mid(ar.querySelector(':scope > .akr-pi')), mid(li.querySelector(':scope > .ra button')), mid(li.querySelector(':scope > .apr'))].filter((v) => v != null);
            return { title: l1.textContent.trim().slice(0, 30), centre: Math.max(...at3.map((v) => Math.abs(v - line))), n: at3.length, gap: at.left - who.right, sameLine: Math.abs(mid(ar.querySelector(':scope > .l2')) - mid(ar.querySelector(':scope > .akr-at'))), over: ar.scrollWidth - ar.clientWidth, past: at.right - row.right };
          })`);
          assert.ok(geo.length >= 4 && geo.every((x) => x.n >= 2), `${tag}: rows with a mark, Snooze or a tick: ${J(geo)}`);
          assert.deepEqual(geo.filter((x) => x.centre > 1.5), [], `${tag}: the mark, the first title line, Snooze and the tick on one middle`);
          assert.deepEqual(geo.filter((x) => x.gap < 8 || x.gap > 20 || x.sameLine > 1.5), [], `${tag}: who asked and the time paired on one line`);
          assert.deepEqual(geo.filter((x) => x.over > 1 || x.past > 0.5), [], `${tag}: nothing runs past the row`);
        }
        if (phone) {
          // The phone's own Inbox (MobileInbox.tsx): the tick beside the title, a thumb's target.
          const t = await app.run(`[...document.querySelectorAll('.main .mbi-r > .mbi-tick')].map((b) => { const r = b.getBoundingClientRect(); return Math.min(r.width, r.height); })`);
          assert.ok(t.length && t.every((v) => v >= 44), `${tag}: ticks are thumb-sized: ${J(t)}`);
          // Notices are their own tab. A notice's Dismiss, by its time, is a finger's 44 and what a finger there touches;
          // a plain notice opens its sheet, whose Open thread and Dismiss are 44 high and take the touch.
          const HIT = `const hit = (b, x, y) => { const e = document.elementFromPoint(x, y); return !!e && b.contains(e); }; const tap = (b) => { b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(), cx = r.left + r.width / 2, cy = r.top + r.height / 2; const ok = [[cx, cy - 21], [cx, cy + 21], [cx - 21, cy], [cx + 21, cy], [cx, cy]].every(([x, y]) => hit(b, x, y)); return { text: (b.getAttribute('aria-label') || '').slice(0, 40), w: ok ? 44 : Math.round(r.width), h: ok ? 44 : Math.round(r.height), hit: ok }; }; const box = (b) => { b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { text: (b.textContent || b.getAttribute('aria-label') || '').trim().slice(0, 40), w: Math.round(r.width), h: Math.round(r.height), hit: hit(b, r.left + r.width / 2, r.top + 2) && hit(b, r.left + r.width / 2, r.bottom - 2) && hit(b, r.left + r.width / 2, r.top + r.height / 2) }; };`;
          await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
          const xs = await app.until(`(() => { ${HIT} const ls = [...document.querySelectorAll('.main.mbi li.mbi-no .mbi-dx')]; return ls.length && ls.map(tap); })()`, 10_000);
          assert.deepEqual(xs.filter((x) => x.w < 44 || x.h < 44 || !x.hit), [], `${tag}: a notice's Dismiss under 44 or under something else: ${J(xs)}`);
          await app.run(`[...document.querySelectorAll('.main.mbi li.mbi-no > .mbi-face')].find((f) => f.textContent.includes(${J(`The venue shortlist is ready ${tag}`)})).click()`);
          // Measured once the sheet has risen (its slide-in moves the buttons under the probes).
          await app.until(`!!document.querySelector('.u-sheet.mbi-sheet .u-sheet-f button')`, 10_000);
          await app.run(`Promise.race([Promise.all(document.getAnimations().map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
          await sleep(150);
          const lk = await app.run(`(() => { ${HIT} const at = (b) => { const r = b.getBoundingClientRect(); const e = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return e ? e.tagName.toLowerCase() + '.' + String(e.className).slice(0, 40) : null; }; return [...document.querySelectorAll('.u-sheet.mbi-sheet .u-sheet-f button')].map((b) => ({ ...box(b), at: at(b) })); })()`);
          assert.ok(lk.some((x) => x.text === "Open thread") && lk.some((x) => x.text === "Dismiss"), `${tag}: the notice's Open thread and Dismiss: ${J(lk)}`);
          assert.deepEqual(lk.filter((x) => x.h < 44 || !x.hit), [], `${tag}: a notice action under 44 or under something else: ${J(lk)}`);
          await key(app, "Escape");
          await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
          await app.run(`(document.querySelector('.main.mbi #mbi-tab-asks').click(), true)`);
          await app.until(`!!${li(s.venue)}`, 5_000);
          // Snooze, with no column of its own on a phone, waits for a swipe: drawn nowhere over the row, kept 1px for a
          // screen reader (its button too) where nothing hovers, and not drawn at rest where a pointer does.
          const snz = await app.run(`[...document.querySelectorAll('.main .mbi-l > li.mbi-ask:not(.akd-st) > .ra')].map((ra) => { const r = ra.getBoundingClientRect(), b = ra.querySelector('button')?.getBoundingClientRect(); return { display: getComputedStyle(ra).display, ra: [Math.round(r.width), Math.round(r.height)], btn: b ? [Math.round(b.width), Math.round(b.height)] : null }; })`);
          assert.ok(snz.length > 0, `${tag}: rows with Snooze`);
          assert.deepEqual(snz.filter((x) => x.display !== "none" && (x.ra[0] > 1 || x.ra[1] > 1 || (x.btn && (x.btn[0] > 1 || x.btn[1] > 1)))), [], `${tag}: Snooze drawn over a row at rest: ${J(snz)}`);
          // This pass is the one where nothing hovers (a finger, emulated above): Snooze stays on the row, 1x1 and
          // clipped with its button, for a screen reader. The pass with a pointer that hovers is its own test below.
          assert.equal(await app.run(`matchMedia('(any-hover: none)').matches`), true, `${tag}: no pointer hovers here`);
          assert.ok(snz.every((x) => x.display !== "none" && x.ra[0] <= 1 && x.ra[1] <= 1 && x.btn && x.btn[0] <= 1 && x.btn[1] <= 1), `${tag}: Snooze kept 1x1 for a screen reader: ${J(snz)}`);
          // The keyboard reaches it: Tab from the row onto Snooze shows it, a finger's 44, clear of the tick.
          await app.run(`(${li(s.venue)}.scrollIntoView({ block: 'center' }), ${li(s.venue)}.querySelector(':scope > .ar').focus(), true)`);
          await key(app, "Tab");
          const tabbed = await app.run(SNOOZE_AT(s.venue));
          assert.ok(tabbed.focused && snoozeShown(tabbed), `${tag}: Tab onto Snooze shows it clear of the tick: ${J(tabbed)}`);
          await app.run(`(document.activeElement?.blur(), true)`);
        }
        step(`${tag} the open ask: ledger, questions, the bar docked at its foot`);
        await app.run(`${li(s.venue)}.querySelector('.ar').click()`);
        await app.until(`!!${view(s.venue)}?.querySelector('.akb')`, 15_000);
        await app.run(pickIn(s.venue, "venue", "The park"));
        await app.until(`!!${part(s.venue, "rain")}`);
        // The follow-up arrives with a 180ms fade: read once it has arrived.
        await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
        await sleep(100);
        await check("the open ask");
        // On a phone the bar ends the ask, not docked over it (#18505): scrolled to, it is at the foot.
        await app.run(`(() => { const b = ${view(s.venue)}.querySelector('.akb'); if (getComputedStyle(b).position === 'static') b.scrollIntoView({ block: 'end' }); return true; })()`);
        const bar = await app.run(`(() => { const b = ${view(s.venue)}.querySelector('.akb').getBoundingClientRect(); return { bottom: Math.round(b.bottom), inner: window.innerHeight, left: b.left, right: b.right, w: document.documentElement.clientWidth }; })()`);
        assert.ok(bar.bottom <= bar.inner + 1 && bar.left >= -0.5 && bar.right <= bar.w + 0.5, `${tag}: the bar in view at the foot: ${J(bar)}`);
        // The story on one edge at every width: each label above its words.
        const oneCol = await app.run(`(() => { const r = ${view(s.venue)}.querySelector('.akl > .akl-r'); const dt = r.querySelector('dt').getBoundingClientRect(); const dd = r.querySelector('dd').getBoundingClientRect(); return dd.top >= dt.bottom - 1; })()`);
        assert.equal(oneCol, true, `${tag}: a label stands over its words`);
        await app.run(`((x) => (x ? x.click() : __pillRoute.back()))(${view(s.venue)}.querySelector('.akv-x'))`);
        await app.until(`!!${li(s.venue)} && !${view(s.venue)}`, 10_000);
      }
    } finally {
      await app.close();
    }
  });
}

// A tablet under a finger is no phone (`.phn` is 600px and under), yet its targets are a finger's: the open ask's bar
// ("Send 2 answers"), its read-back items and the stepper are 44 square, in the window, and each what a finger on it
// touches (WebKit QA #15467).
test("Focus at 834 under a finger: the open ask's bar, read-back and stepper are 44 square, whole and uncovered", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches && !document.querySelector('.phn')`), true, "a finger, and no phone frame");
    const s = seed(app.hub, "834 finger");
    cmd(app.hub, "notice.post", { project: s.project, thread: s.thread, text: "The venue shortlist is ready 834 finger", key: "venue-834-finger" }, s.thread);
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${li(s.venue)}`, 20_000);
    // The list: a notice is one row (owner, 16 Dec 2026): the row's own button and its Dismiss, side by side and never
    // over each other, each a finger's 44 and what a finger on it touches; no link of its own in the row.
    const VENUE = "The venue shortlist is ready 834 finger";
    const row = `[...document.querySelectorAll('.main .akrl > li.akno')].find((l) => l.textContent.includes(${J(VENUE)}))`;
    const BOX = `const box = (b) => { b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { text: (b.getAttribute('aria-label') || b.textContent || '').trim().slice(0, 40), l: r.left, r: r.right, w: Math.round(r.width), h: Math.round(r.height), hit: !!at && b.contains(at) }; };`;
    const parts = await app.until(`(() => { ${BOX} const l = ${row}; if (!l) return null; const face = l.querySelector(':scope > button.ar.akno-face'); const x = l.querySelector(':scope > .akno-x'); return face && x && { face: box(face), x: box(x), nested: l.querySelectorAll('button button').length, links: l.querySelectorAll('.lk, a').length }; })()`, 10_000);
    assert.ok(parts.face.w >= 44 && parts.face.h >= 44 && parts.face.hit && parts.x.w >= 44 && parts.x.h >= 44 && parts.x.hit, `the notice's row and Dismiss: ${J(parts)}`);
    assert.ok(parts.face.r <= parts.x.l + 0.5 && parts.nested === 0 && parts.links === 0, `side by side, nothing nested, no link in the row: ${J(parts)}`);
    // A plain notice opens its sheet, the kit's wide window: Open thread and Dismiss 44 high, each what a finger touches.
    await app.run(`${row}.querySelector(':scope > .akno-face').click()`);
    await app.until(`!!document.querySelector('.u-sheet.mbi-sheet[data-wide] .u-sheet-f button')`, 10_000);
    await app.run(`Promise.race([Promise.all(document.getAnimations().map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
    await sleep(150);
    const links = await app.run(`(() => { ${BOX} return [...document.querySelectorAll('.u-sheet.mbi-sheet .u-sheet-f button')].map(box); })()`);
    assert.ok(links.some((x) => x.text === "Open thread") && links.some((x) => x.text === "Dismiss") && links.every((x) => x.h >= 44 && x.hit), `the notice's sheet: ${J(links)}`);
    await key(app, "Escape");
    await app.until(`!document.querySelector('.u-sheet.mbi-sheet')`, 5_000);
    // Closed, the keyboard is back on the row that opened it.
    await app.until(`document.activeElement === ${row}?.querySelector(':scope > .akno-face')`, 5_000);
    // Snooze in its own column beside the tick, as on the desktop, never a 1px screen-reader stub that left that column
    // an empty 44px gap (#15761): a finger's 44, beside the tick and not over it, and what a finger on it touches.
    assert.equal(await app.run(`matchMedia('(any-hover: none)').matches`), true, "no pointer hovers here");
    const snoozable = await app.run(`[...document.querySelectorAll('.main .akrl > li.akr:not(.akd-st)')].filter((l) => l.getClientRects().length && l.querySelector(':scope > .ra button:not(.akr-pop)') && l.querySelector(':scope > .apr')).map((l) => l.dataset.askId)`);
    assert.ok(snoozable.length >= 2, `rows with Snooze and a tick: ${J(snoozable)}`);
    for (const aid of snoozable) {
      await app.run(`(${li(aid)}.scrollIntoView({ block: 'center' }), true)`);
      const at = await app.run(`(() => { const x = ${SNOOZE_AT(aid)}; const b = ${li(aid)}.querySelector(':scope > .ra button:not(.akr-pop)'); const hit = document.elementFromPoint((x.btn.left + x.btn.right) / 2, (x.btn.top + x.btn.bottom) / 2); return { ...x, btnHit: !!hit && b.contains(hit) }; })()`);
      assert.ok(at.display !== "none" && at.btn.w >= 44 && at.btn.h >= 44 && at.btn.right <= at.tick.left + 0.5 && at.btnHit && at.tickHit && at.ra.w >= 44, `Snooze shown in its column at rest (${aid}): ${J(at)}`);
      // Column 2, beside the tick: the row's 4px column gap between them, never an empty column, and on one line.
      assert.ok(at.tick.left - at.btn.right <= 4.5, `Snooze beside the tick, the row's 4px gap apart (${aid}): ${J(at)}`);
      assert.ok(Math.abs((at.btn.top + at.btn.bottom) / 2 - (at.tick.top + at.tick.bottom) / 2) <= 1, `Snooze and the tick centred on one line (${aid}): ${J(at)}`);      // Open in new window (Wave N3) first in the strip, before Snooze: a finger's 44, what a finger there touches, and
      // never between Snooze and the tick.
      const pop = await app.run(`(() => { const p = ${li(aid)}.querySelector(':scope > .ra > .akr-pop'); if (!p) return null; const r = p.getBoundingClientRect(); const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { left: r.left, right: r.right, w: Math.round(r.width), h: Math.round(r.height), hit: !!at && p.contains(at), opacity: getComputedStyle(p).opacity }; })()`);
      if (pop) assert.ok(pop.w >= 44 && pop.h >= 44 && pop.hit && pop.opacity === "1" && pop.right <= at.btn.left + 0.5, `Open in new window beside Snooze, before it (${aid}): ${J({ pop, snooze: at.btn })}`);
    }
    // Swiped, Snooze leaves its column for the rail in the room the row leaves, a finger's 44 and what a finger there
    // touches, the tick still its own; closed, it is back in its column beside the tick, where it stood.
    {
      const aid = snoozable[0];
      await app.run(`(${li(aid)}.scrollIntoView({ block: 'center' }), true)`);
      await sleep(200);
      const rest = await app.run(SNOOZE_AT(aid));
      const face = await app.run(`(() => { const r = ${li(aid)}.querySelector(':scope > .ar').getBoundingClientRect(); return { x: r.right - 24, y: r.top + r.height / 2 }; })()`);
      const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
      await touch("touchStart", face.x, face.y);
      for (let k = 1; k <= 10; k++) {
        await touch("touchMove", face.x - (150 * k) / 10, face.y);
        await sleep(16);
      }
      await touch("touchEnd");
      await app.until(`${li(aid)}?.dataset.sw === 'open'`, 5_000).catch(async (e) => {
        const why = await app.run(`(() => { const l = ${li(aid)}; return { row: !!l, sw: l?.dataset.sw, sx: l?.style.getPropertyValue('--sx'), ta: l ? getComputedStyle(l).touchAction : null }; })()`).catch((d) => `no diagnostics: ${d.message}`);
        throw new Error(`${e.message}\n${J(why)}`);
      });
      // Once the row's face has slid the rest of the way (.22s).
      await app.run(`Promise.race([Promise.all(document.getAnimations().map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
      await sleep(300);
      const open = await app.run(`(() => { const x = ${SNOOZE_AT(aid)}; const l = ${li(aid)}; const b = l.querySelector(':scope > .ra button:not(.akr-pop)'); const ar = l.querySelector(':scope > .ar').getBoundingClientRect(); const box = l.getBoundingClientRect(); const hit = document.elementFromPoint((x.btn.left + x.btn.right) / 2, (x.btn.top + x.btn.bottom) / 2); return { ...x, sw: l.dataset.sw, position: getComputedStyle(l.querySelector(':scope > .ra')).position, face: { left: ar.left, right: ar.right }, row: { left: box.left, right: box.right, top: box.top, bottom: box.bottom }, btnHit: !!hit && b.contains(hit) }; })()`);
      assert.equal(open.position, "absolute", `swiped, Snooze is in the rail, out of its column: ${J(open)}`);
      assert.equal(await app.run(`(() => { const p = ${li(aid)}.querySelector(':scope > .ra > .akr-pop'); return !p || getComputedStyle(p).display === 'none'; })()`), true, "swiped, the rail holds its own actions alone, never Open in new window");
      assert.ok(open.btn.w >= 44 && open.btn.h >= 44 && open.btnHit, `swiped, Snooze a finger's 44 and what a finger there touches: ${J(open)}`);
      assert.ok(open.btn.left >= open.row.left - 0.5 && open.btn.right <= open.row.right + 0.5 && open.btn.top >= open.row.top - 0.5 && open.btn.bottom <= open.row.bottom + 0.5, `swiped, Snooze inside its row: ${J(open)}`);
      assert.ok(open.face.right <= open.ra.left + 1, `swiped, the row's face slid aside, clear of the rail: ${J(open)}`);
      assert.ok(open.btn.right <= open.tick.left + 0.5 && open.tickHit, `swiped, the tick stays its own, uncovered: ${J(open)}`);
      // A touch elsewhere closes it; the row's face slides back before the rail goes (.22s).
      const h1 = await app.run(`(() => { const r = document.querySelector('.main h1').getBoundingClientRect(); return { x: r.left + 8, y: r.top + r.height / 2 }; })()`);
      await touch("touchStart", h1.x, h1.y);
      await touch("touchEnd");
      await app.until(`!${li(aid)}?.dataset.sw`, 5_000);
      await sleep(100);
      const back = await app.run(`(() => { const x = ${SNOOZE_AT(aid)}; const b = ${li(aid)}.querySelector(':scope > .ra button:not(.akr-pop)'); const hit = document.elementFromPoint((x.btn.left + x.btn.right) / 2, (x.btn.top + x.btn.bottom) / 2); return { ...x, position: getComputedStyle(${li(aid)}.querySelector(':scope > .ra')).position, btnHit: !!hit && b.contains(hit) }; })()`);
      assert.ok(back.position === "static" && back.btn.w >= 44 && back.btn.h >= 44 && back.btnHit && back.tickHit, `closed, Snooze back in its column, a finger's 44: ${J(back)}`);
      assert.ok(back.btn.right <= back.tick.left + 0.5 && back.tick.left - back.btn.right <= 4.5 && Math.abs((back.btn.top + back.btn.bottom) / 2 - (back.tick.top + back.tick.bottom) / 2) <= 1, `closed, Snooze beside the tick on one line: ${J(back)}`);
      assert.ok(Math.abs(back.btn.left - rest.btn.left) <= 1 && Math.abs(back.btn.top - rest.btn.top) <= 1, `closed, Snooze where it stood before the swipe: ${J({ rest: rest.btn, back: back.btn })}`);
    }
    await app.run(`${li(s.venue)}.querySelector('.ar').click()`);
    await app.until(`!!${view(s.venue)}?.querySelector('.akb .akb-acts .btn')`, 15_000);
    // Answers staged (the hall, and the approval where its control is found), so the bar reads them back.
    await app.run(pickIn(s.venue, "venue", "The hall"));
    await app.run(`(() => { const b = [...${part(s.venue, "book")}.querySelectorAll('button, input')].find((e) => /^Approve/.test(e.textContent.trim()) || (e.type === 'radio' && /approve/i.test(e.closest('label')?.textContent ?? ''))); b?.click(); return !!b; })()`);
    await sleep(300);
    const look = await app.run(`(() => {
      const v = ${view(s.venue)};
      const els = [...v.querySelectorAll('.akv-nav .u-cr-a, .akv-sp > .ib, .akv-acts > :is(.btn,.ib), .akv-acts .akd-more, .akb .akb-acts > :is(.btn,.lk), .akb .akb-rb > .akb-i')].filter((e) => e.getClientRects().length);
      return els.map((e) => {
        e.scrollIntoView({ block: 'nearest' });
        const r = e.getBoundingClientRect();
        const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return { what: e.className + ':' + (e.getAttribute('aria-label') || e.textContent.trim().slice(0, 30)), w: Math.round(r.width), h: Math.round(r.height), inside: r.left >= -0.5 && r.right <= document.documentElement.clientWidth + 0.5 && r.bottom <= innerHeight + 0.5 && r.top >= -0.5, hit: !!at && e.contains(at), cut: [e, ...e.querySelectorAll(':scope > .t')].some((x) => x.scrollWidth > x.clientWidth + 1 && getComputedStyle(x).textOverflow === 'ellipsis') };
      });
    })()`);
    assert.ok(look.some((x) => /btn pri/.test(x.what)), `the bar's send button: ${J(look)}`);
    // The head: the trail (or Close beside the list), the stepper, Open thread, Copy ID and More, each there.
    assert.ok(look.some((x) => /u-cr-a/.test(x.what)) || (await app.run(`!!${view(s.venue)}.querySelector('.akv-x')`)), `a way up: ${J(look)}`);
    for (const [name, re] of [["the stepper", /^ib:/], ["Open thread", /:Open thread/], ["Copy ID", /:Copy ask ID/], ["More", /akd-more/]]) assert.ok(look.some((x) => re.test(x.what)), `${name} in the head: ${J(look)}`);
    assert.deepEqual(look.filter((x) => x.w < 44 || x.h < 44 || !x.inside || !x.hit || x.cut), [], `under 44, out of the window, covered or cut: ${J(look)}`);
  } finally {
    await app.close();
  }
});

// A phone with a pointer that hovers (a narrow desktop window, a tablet with a trackpad at phone width): Snooze is not
// drawn at rest; a hover on the row, the keyboard on the row, on Snooze or on the tick beside it, or its open menu show
// it, a finger's 44, clear of the tick, which stays the tick's (Step 3 audit P2-1, M1).
test("Focus at 390 with a pointer that hovers: Snooze waits for the hover, the keyboard or its menu, clear of the tick", async (t) => {
  const app = await openApp({ width: 390, height: 844, hover: true, signal: t.signal });
  try {
    assert.deepEqual(await app.run(`({ hover: matchMedia('(any-hover: hover)').matches, phone: !!document.querySelector('.phn') })`), { hover: true, phone: true }, "a pointer that hovers, on the phone frame");
    const s = seed(app.hub, "390 hover");
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${li(s.venue)}`, 20_000);
    await app.until(`${openGroups} && !!${li(s.colour)}`, 10_000);
    await app.run(`${li(s.venue)}.scrollIntoView({ block: 'center' })`);
    await sleep(200);

    step("at rest: no Snooze drawn on any row");
    const rest = await app.run(`[...document.querySelectorAll('.main .mbi-l > li.mbi-ask:not(.akd-st) > .ra')].map((ra) => getComputedStyle(ra).display)`);
    assert.ok(rest.length && rest.every((d) => d === "none"), `Snooze at rest: ${J(rest)}`);

    step("hovered: Snooze shows, clear of the tick");
    const row = await app.run(`(() => { const r = ${li(s.venue)}.querySelector(':scope > .ar').getBoundingClientRect(); return { x: r.left + 40, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: row.x, y: row.y });
    await sleep(150);
    const hovered = await app.run(SNOOZE_AT(s.venue));
    assert.ok(snoozeShown(hovered), `hovered: ${J(hovered)}`);

    step("the keyboard: Tab onto Snooze shows it; Tab on to the tick keeps it; Shift+Tab back finds it");
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 5 });
    await sleep(150);
    assert.equal((await app.run(SNOOZE_AT(s.venue))).display, "none", "the pointer gone: hidden again");
    // Onto the row by the keyboard, as a keyboard reaches it (its focus then :focus-visible): back one, and on again.
    await app.run(`(${li(s.venue)}.querySelector(':scope > .ar').focus(), true)`);
    await key(app, "Tab", true);
    await key(app, "Tab");
    assert.equal(await app.run(`document.activeElement === ${li(s.venue)}.querySelector(':scope > .ar') && document.activeElement.matches(':focus-visible')`), true, "the row has the keyboard's focus");
    assert.notEqual((await app.run(SNOOZE_AT(s.venue))).display, "none", "the keyboard on the row shows Snooze");
    await key(app, "Tab");
    const tabbed = await app.run(SNOOZE_AT(s.venue));
    assert.ok(tabbed.focused && snoozeShown(tabbed), `Tab onto Snooze: ${J(tabbed)}`);
    await key(app, "Tab");
    const onTick = await app.run(SNOOZE_AT(s.venue));
    assert.ok(onTick.tickFocused && onTick.display !== "none", `on the tick, Snooze still shown for Shift+Tab: ${J(onTick)}`);
    await key(app, "Tab", true);
    assert.equal((await app.run(SNOOZE_AT(s.venue))).focused, true, "Shift+Tab from the tick lands on Snooze");
    await app.run(`(document.activeElement?.blur(), true)`);

    step("its menu open: Snooze stays when the pointer leaves");
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: row.x, y: row.y });
    await sleep(150);
    const b = (await app.run(SNOOZE_AT(s.venue))).btn;
    const at = { x: (b.left + b.right) / 2, y: (b.top + b.bottom) / 2 };
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    await app.until(`${li(s.venue)}.querySelector(':scope > .ra button:not(.akr-pop)')?.getAttribute('aria-expanded') === 'true'`, 5_000);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 5 });
    await sleep(150);
    const menu = await app.run(SNOOZE_AT(s.venue));
    assert.ok(menu.expanded === "true" && menu.display !== "none", `with its menu open: ${J(menu)}`);
    await key(app, "Escape");
  } finally {
    await app.close();
  }
});
// ---------------------------------------------------------------- the bar on long words
// The owner's report (15 Dec 2026): a long option picked, with a long consequence, took the docked answer bar past the
// ask's right side, out of centre. The ask's one column and the bar's are bounded now: the bar stays flush with the
// ask (the phone's reaching both screen edges, as it always did), its one line of what happens next ends in an ellipsis
// inside it, and a long label wraps inside its button, read whole (inbox-spacing A1), never past the bar. At 1440 (a
// mouse), 834 and 390 (a finger), in Dark and Light. With ASK_BAR_SHOTS=<dir>, each state's picture is kept there for the
// UI gate's visual audit.

const LONG_PICK =
  "Move every nightly export to the new cold-storage bucket in the second region and keep the old bucket read-only for ninety days";
const LONG_DOES =
  "Copies about four terabytes across regions over two nights, switches the nightly job to the new bucket once the copy checks out, and leaves the old bucket readable until the end of March so nothing that still points at it breaks.";
const TOKEN = "s3://pill-exports-cold-storage-second-region/nightly/2026/12/15/full-snapshot-with-every-table-and-index.tar.zst";

function seedLong(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Bar ${tag}` }));
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Move the exports ${tag}` }));
  assert.ok(project && thread, "the project and its thread");
  const raise = (args) => {
    const out = cmd(hub, "ask.raise", args, thread);
    const id = madeId(out) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, J(out).slice(0, 400));
    return id;
  };
  const context = "The nightly exports outgrew the hot bucket, and the bill doubled last month.";
  const long = raise({
    title: `Where do the exports go ${tag}`,
    context,
    parts: [{ id: "p", kind: "choice", question: "Where do the nightly exports go from now on?", options: [{ id: "move", label: LONG_PICK, consequence: LONG_DOES }, { id: "keep", label: "Keep them", consequence: "Nothing moves." }] }],
  });
  const short = raise({
    title: `Keep or move ${tag}`,
    context,
    parts: [{ id: "p", kind: "choice", question: "Keep the exports where they are?", options: [{ id: "keep", label: "Keep", consequence: "Nothing moves." }, { id: "move", label: "Move", consequence: "They move." }] }],
  });
  const verdict = raise({
    title: `Start the copy ${tag}`,
    context,
    parts: [{ kind: "approve", action: "Start the copy to the cold bucket", does: LONG_DOES, where: "The storage console", undo: "Stop the copy; nothing is deleted." }],
  });
  const many = raise({
    title: `Plan the move ${tag}`,
    context,
    parts: [
      { id: "where", kind: "choice", question: "Where do they go?", options: [{ id: "move", label: LONG_PICK, consequence: "They move over two nights." }, { id: "keep", label: "Keep them", consequence: "Nothing moves." }] },
      { id: "path", kind: "text", question: "Which path does the copy start from?" },
      { id: "go", kind: "approve", action: "Start the copy", does: "Starts it tonight.", where: "The storage console", undo: "Stop the copy; nothing is deleted." },
    ],
  });
  return { project, thread, long, short, verdict, many };
}

for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`The answer bar at ${width}, in Dark and Light: a long option keeps the bar flush with the ask, its button in the middle`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    const finger = width < 1440;
    const shots = process.env.ASK_BAR_SHOTS || "";
    const touch = async () => {
      if (!finger) return;
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    };
    try {
      if (shots) (await import("node:fs")).mkdirSync(shots, { recursive: true });
      for (const mode of ["ink", "paper"]) {
        const tag = `${width} ${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        await touch();
        const s = seedLong(app.hub, tag);
        // The answers at the ask's head stand the bar's chips down while they are in view (asks-notices.test.mjs, and the
        // Cite suite, hold that): out of the way here, where the chips are what is read.
        const open = async (id) => {
          await app.run(`(() => { if (!document.getElementById('no-head')) { const s = document.createElement('style'); s.id = 'no-head'; s.textContent = '.main.akv .akl .agl{display:none}'; document.head.append(s); } return true; })()`);
          await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(id)} } })`);
          await app.until(`!!${view(id)}?.querySelector('.akb .acts .btn')`, 20_000);
        };
        const settle = async () => {
          await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.effect && a.effect.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
          await sleep(150);
        };
        // The bar against the ask it docks under, and everything in it against the bar.
        const measure = (id) =>
          app.run(`(() => {
            const v = ${view(id)}; const a = v.querySelector('article.akv-a > .akv-b'); const b = v.querySelector('.akb');
            const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, w: r.width, h: r.height }; };
            const m = getComputedStyle(v); const ml = v.getBoundingClientRect().left + v.clientLeft + parseFloat(m.paddingLeft); const mr = v.getBoundingClientRect().left + v.clientLeft + v.clientWidth - parseFloat(m.paddingRight);
            const vb = v.getBoundingClientRect(); const bb = box(b);
            // The read-back's chips scroll inside their line (.akb-rb), which cuts them at its edges: the line itself is measured.
            const past = [...b.querySelectorAll('*')].filter((e) => !e.parentElement.closest('.akb-rb')).filter((e) => { const r = e.getBoundingClientRect(); return r.width && (r.right > bb.r + 0.5 || r.left < bb.l - 0.5); }).map((e) => e.tagName + '.' + e.className);
            const pri = b.querySelector('.btn.pri'); const ta = b.querySelector('.akf textarea'); const nx = b.querySelector('.akb-next');
            return {
              art: box(a), bar: bb, first: Math.min(...[...b.children].filter((e) => e.getBoundingClientRect().width > 1).map((e) => { const r = e.getBoundingClientRect(); const c = e.matches('.akb-rb') && e.querySelector('.akb-i'); return c ? (e.scrollWidth > e.clientWidth ? c.getBoundingClientRect().left : r.left + parseFloat(getComputedStyle(e).paddingLeft)) : r.left; })), main: { l: ml, r: mr }, pane: { l: vb.left + v.clientLeft, r: vb.left + v.clientLeft + v.clientWidth }, past,
              mainOver: v.scrollWidth - v.clientWidth, pageOver: document.scrollingElement.scrollWidth - window.innerWidth, vw: document.documentElement.clientWidth,
              pri: pri && { ...box(pri), text: pri.textContent.trim(), cutW: pri.scrollWidth - pri.clientWidth, cutH: pri.scrollHeight - pri.clientHeight },
              btnH: [...b.querySelectorAll('.acts > .btn')].map((x) => x.getBoundingClientRect().height),
              ta: ta && box(ta),
              next: nx && { ...box(nx), ellipsis: getComputedStyle(nx).textOverflow === 'ellipsis', cut: nx.scrollWidth > nx.clientWidth },
              rail: ((e) => e && { ...box(e), left: e.scrollLeft })(b.querySelector('.akb-rb')),
              rb: [...b.querySelectorAll('.akb-rb > .akb-i')].map((e) => box(e)),
            };
          })()`);
        const holds = async (id, where) => {
          const m = await measure(id);
          const at = `${tag} ${where}: ${J(m)}`;
          assert.ok(m.mainOver <= 1 && m.pageOver <= 1, `${at}: nothing runs sideways`);
          assert.deepEqual(m.past, [], `${at}: nothing in the bar runs past it`);
          // The ask holds its column: never wider than the main column's box.
          assert.ok(m.art.l >= m.main.l - 1 && m.art.r <= m.main.r + 1, `${at}: the ask inside the main column`);
          if (phone) {
            // The phone's bar reaches both screen edges, past the ask's 16px sides, and no further.
            assert.ok(m.bar.l >= -0.5 && m.bar.r <= m.vw + 0.5, `${at}: the bar on the screen`);
            assert.ok(m.bar.l <= m.art.l + 0.5 && m.bar.r >= m.art.r - 0.5, `${at}: the bar edge to edge`);
            assert.ok(m.btnH.every((h) => h >= 44), `${at}: 44px targets`);
          } else {
            // The bar end to end across the pane, what it holds on the ask's own column.
            assert.ok(Math.abs(m.bar.l - m.pane.l) <= 1 && Math.abs(m.bar.r - m.pane.r) <= 1, `${at}: the bar flush with the pane`);
            assert.ok(Math.abs(m.first - m.art.l) <= 1, `${at}: what the bar holds starts where the ask does`);
            // The ask and its bar centred in the pane (the owner's "falls out of center"): at least 16px each side,
            // and past 752px of ask the same gutter on both, never the start's alone with the end at 16px.
            const left = m.art.l - m.pane.l;
            const right = m.pane.r - m.art.r;
            assert.ok(left >= 15 && right >= 15, `${at}: 16px gutters at least`);
            assert.ok(m.art.w <= 752 + 1, `${at}: the ask is at most 752px wide`);
            if (m.pane.r - m.pane.l >= 752 + 32) assert.ok(Math.abs(left - right) <= 1.5, `${at}: the ask and its bar centred in the pane (${left} | ${right})`);
          }
          if (m.pri) {
            assert.ok(m.pri.r <= m.bar.r + 0.5 && m.pri.l >= m.bar.l - 0.5, `${at}: the button inside the bar`);
            assert.ok(m.pri.cutW <= 1 && m.pri.cutH <= 1, `${at}: its label read whole, never cut`);
          }
          return m;
        };
        const keep = async (name) => {
          if (!shots) return;
          await app.run(`(() => { const b = document.querySelector('.main.akv .akb'); b?.scrollIntoView({ block: 'end' }); return true; })()`);
          await sleep(120);
          const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 88 });
          (await import("node:fs")).writeFileSync(join(shots, `ask-bar-${name}-${phone ? "phone" : finger ? "tablet" : "desktop"}-${width}x${height}-${mode === "ink" ? "dark" : "light"}.jpg`), Buffer.from(g.data, "base64"));
        };
        const lintHolds = async (where) => {
          assert.deepEqual(await app.run(bareControls), [], `${tag} ${where}: a bare control`);
          const floors = await app.run(lint.floors(phone));
          const issues = [...(await app.run(lint.audit)), ...floors.issues, ...floors.taps.cut.map((x) => ({ rule: "touch-target-cut", detail: x.detail, within: x.within }))];
          assert.deepEqual(issues.filter((x) => /akv|akq|akl|akb|akf/.test(J(x))), [], `${tag} ${where}: layout-lint`);
        };

        step(`${tag} the long option picked: its words whole on the bar's button`);
        await open(s.long);
        await app.run(pickIn(s.long, "p", LONG_PICK.slice(0, 40)));
        await app.until(`${view(s.long)}.querySelector('.akb .btn.pri')?.textContent.trim() === ${J(LONG_PICK)}`, 10_000);
        await settle();
        const long = await holds(s.long, "the long option");
        assert.equal(long.pri.text, LONG_PICK, `${tag}: the button reads the whole option`);
        assert.ok(long.btnH.length >= 1);
        assert.equal(long.next, null, `${tag}: the consequence stands under its option, never again over the bar's button`);
        assert.ok(Math.abs((long.pri.l + long.pri.r) / 2 - (long.bar.l + long.bar.r) / 2) <= 30, `${tag}: the button in the bar's middle: ${J([long.pri, long.bar])}`);
        if (!phone && width >= 1440) assert.ok(long.ta && long.ta.w >= 196, `${tag}: the comment keeps its room beside the button: ${J(long.ta)}`);
        await lintHolds("the long option");
        await keep("long-option");

        step(`${tag} a short option: the button at its own width, the comment the rest`);
        await open(s.short);
        await app.run(pickIn(s.short, "p", "Keep"));
        await app.until(`${view(s.short)}.querySelector('.akb .btn.pri')?.textContent.trim() === 'Keep'`, 10_000);
        await settle();
        const short = await holds(s.short, "the short option");
        if (width >= 1440) {
          assert.ok(short.pri.w < 160, `${tag}: a short label keeps a short button: ${J(short.pri)}`);
          assert.ok(short.ta && short.ta.w > short.bar.w / 2, `${tag}: the comment takes the rest: ${J(short.ta)}`);
        }
        await keep("short-option");

        step(`${tag} a verdict with a long consequence`);
        await open(s.verdict);
        await settle();
        const verdict = await holds(s.verdict, "the verdict");
        // What it does is said once, in the part's lead (Does), never again over the bar (UX-32, F2b).
        assert.equal(verdict.next, null, `${tag}: no line over the bar repeats what it does`);
        assert.equal(await app.run(`${view(s.verdict)}.innerText.split(${J(LONG_DOES)}).length - 1`), 1, `${tag}: what it does, said once`);
        await keep("verdict");

        step(`${tag} several questions: a long read-back and one long token`);
        await open(s.many);
        await app.run(pickIn(s.many, "where", LONG_PICK.slice(0, 40)));
        await app.run(typeInto(`${part(s.many, "path")}.querySelector('textarea')`, TOKEN));
        await app.until(`/Send [23] answers/.test(${view(s.many)}.querySelector('.akb .btn.pri')?.textContent ?? '')`, 10_000);
        await settle();
        const many = await holds(s.many, "the read-back");
        assert.ok(many.rail.l >= many.bar.l - 0.5 && many.rail.r <= many.bar.r + 0.5, `${tag}: the read-back inside the bar: ${J(many.rail)}`);
        assert.equal(many.rb.length, 3, `${tag}: every question read back, on a phone too`);
        assert.ok(many.rail.left === 0 && many.rb[0].l >= many.rail.l - 0.5, `${tag}: the first answer in reach: ${J(many.rb[0])}`);
        assert.ok(many.rail.h <= 44.5, `${tag}: the read-back on one line: ${J(many.rail)}`);
        await lintHolds("the read-back");
        await keep("multi-readback");

        // A notice's focus page shares the ask's `.main.akv` column (asks-focus.css): centred in the pane past 752px too.
        if (!phone) {
          const posted = cmd(app.hub, "notice.post", { project: s.project, thread: s.thread, text: `The exports moved ${tag}`, key: `bar-${tag}` }, s.thread);
          const nid = madeId(posted) ?? rows(app.hub, "notice").find((n) => n.key === `bar-${tag}`)?.id;
          assert.ok(nid, J(posted).slice(0, 400));
          await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", notice: ${J(nid)} } })`);
          const nc = await app.until(`(() => { const v = document.querySelector(${J(`.main.akv.akn-focus[data-notice="${nid}"]`)}); const a = v?.querySelector('article.akv-a > .akv-h'); if (!a) return null; const p = v.getBoundingClientRect(), c = a.getBoundingClientRect(); return { l: c.left - p.left - v.clientLeft, r: p.left + v.clientLeft + v.clientWidth - c.right, pane: v.clientWidth }; })()`, 15_000);
          assert.ok(nc.l >= 15 && nc.r >= 15 && (nc.pane < 752 + 32 || Math.abs(nc.l - nc.r) <= 1.5), `${tag}: the notice centred in the pane: ${J(nc)}`);
        }
      }
    } finally {
      await app.close();
    }
  });
}

// Eight questions, two of them answered by a long draft written ahead (the owner's report, 26 Dec 2026: the bar's
// read-back wrapped each draft whole and took the screen from the questions). The read-back is one line of chips that
// scrolls sideways: the bar's height never follows how many questions there are or how long an answer is, every chip is
// reached and jumps to its question, on a phone too, and a line that fits stands in the middle. At 1440 (a mouse), an
// iPad's 1376 beside the list and 834, and 390 (a finger), in Dark and Light. ASK_BAR_SHOTS keeps the pictures.
// A draft is raised in at most 400 characters (the hub's own bound on `recommended`), then written on past 500 here.
const DRAFT = (who) =>
  `Hi ${who},\n\nThank you for coming back to us so quickly on the autumn workshop. We would like to take the second of the two dates, with the room set for forty people and a table by the door.\n\nCould the projector be tested the evening before? Last year the adapter was missing.\n\nKind regards,\nThe workshop team`;
const LONGER = (who) =>
  `${DRAFT(who)}\n\nPS: Two small things before we confirm.\n\n1. Could lunch be served at half past twelve rather than one, so the afternoon starts on time?\n2. Could the agreement come over this week, so we can sign it the same day and tell everyone where to be?`;

function seedEight(hub, tag) {
  const project = madeId(cmd(hub, "project.create", { name: `Workshop ${tag}` }));
  const thread = madeId(cmd(hub, "thread.create", { project, title: `Prepare the workshop ${tag}` }));
  assert.ok(project && thread, "the project and its thread");
  const raise = (args) => {
    const id = madeId(cmd(hub, "ask.raise", args, thread)) ?? rows(hub, "ask").find((a) => a.title === args.title)?.id;
    assert.ok(id, args.title);
    return id;
  };
  const context = "The workshop is six weeks out, and the venue and the caterer both wait for a reply this week.";
  const pick = (id, question, a, b, more = {}) => ({ id, kind: "choice", question, options: [{ id: "a", label: a, consequence: "Settled this week." }, { id: "b", label: b, consequence: "Left as it was last year." }], ...more });
  const eight = raise({
    title: `Settle the workshop ${tag}`,
    context,
    parts: [
      pick("date", "Which date do we take?", "The second date", "The first date", { recommended: "a" }),
      { id: "venue", kind: "text", question: "What do we write to the venue?", recommended: DRAFT("Morgan") },
      pick("room", "How is the room set?", "Round tables", "Rows", { recommended: "a" }),
      { id: "caterer", kind: "text", question: "What do we write to the caterer?", recommended: DRAFT("Robin") },
      pick("badges", "Do we print badges?", "Print them", "Write them by hand"),
      pick("stream", "Do we stream the talks?", "Stream them", "Record only"),
      { id: "book", kind: "approve", action: "Book the room", does: "Holds the room for the day.", where: "The venue's booking page", undo: "Cancel within a week." },
      pick("after", "Where do we go after?", "The garden", "Nowhere", { required: false }),
    ],
  });
  const two = raise({ title: `Two small things ${tag}`, context, parts: [pick("tea", "Tea or coffee?", "Tea", "Coffee"), pick("rain", "What if it rains?", "Move under the trees", "Stay in")] });
  return { project, thread, eight, two };
}

for (const [width, height, name] of [
  [1440, 900, "desktop"],
  [1376, 1032, "ipad"],
  [834, 1194, "tablet"],
  [390, 844, "phone"],
]) {
  test(`The answer bar at ${width} on eight questions with two long drafts, in Dark and Light: one line of chips, never over the questions`, async (t) => {
    // A mouse on the desktop, said: headless Chrome's own pointer may hover over nothing, and then it gets a finger's 44.
    const app = await openApp({ width, height, hover: width >= 1440, signal: t.signal });
    const lint = lintChecks();
    const phone = width <= 600;
    const finger = width < 1440;
    const shots = process.env.ASK_BAR_SHOTS || "";
    try {
      if (shots) (await import("node:fs")).mkdirSync(shots, { recursive: true });
      for (const mode of ["ink", "paper"]) {
        const tag = `eight ${width} ${mode}`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        if (finger) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        const s = seedEight(app.hub, tag);
        // The answers at the ask's head stand the bar's chips down while they are in view (asks-notices.test.mjs, and the
        // Cite suite, hold that): out of the way here, where the chips are what is read.
        const open = async (id, n) => {
          await app.run(`(() => { if (!document.getElementById('no-head')) { const s = document.createElement('style'); s.id = 'no-head'; s.textContent = '.main.akv .akl .agl{display:none}'; document.head.append(s); } return true; })()`);
          if (name === "ipad") {
            // From its row, so the list stays beside it, as the owner had it.
            await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
            await app.until(`${openGroups} && !!${li(id)}`, 20_000);
            await app.run(`${li(id)}.querySelector('.ar').click()`);
          } else await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(id)} } })`);
          await app.until(`${view(id)}?.querySelectorAll('.akb-rb > button.akb-i').length === ${n}`, 20_000);
          await app.run(`Promise.race([Promise.all(document.getAnimations().filter((a) => a.timeline === document.timeline && a.effect?.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
          await sleep(150);
        };
        // Until the pane and the line have both stopped scrolling: what each holds unmoved for ten frames.
        const rest = () =>
          app.run(`new Promise((done) => {
            const at = () => [document.activeElement, ...document.querySelectorAll('.main.akv .akb-rb > .akb-i:first-child')].map((e) => { const r = e.getBoundingClientRect(); return r.left + ',' + r.top; }).join();
            let last = at(), still = 0; const from = performance.now();
            const tick = () => { const now = at(); still = now === last ? still + 1 : 0; last = now; still >= 10 || performance.now() - from > 4000 ? done(still >= 10) : requestAnimationFrame(tick); };
            requestAnimationFrame(tick);
          })`);
        // A chip's fill against the bar's, and against another chip's at rest (as drawn: a mixed colour read off a canvas).
        const fills = (id, i, other) =>
          app.run(`(() => {
            const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
            const rgb = (e) => { c.clearRect(0, 0, 1, 1); c.fillStyle = getComputedStyle(e).backgroundColor; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3); };
            const lum = (v) => v.map((x) => x / 255).map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)).reduce((a, x, k) => a + x * [0.2126, 0.7152, 0.0722][k], 0);
            const over = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
            const chips = ${view(id)}.querySelectorAll('.akb-rb > .akb-i'), chip = chips[${i}];
            const chip0 = rgb(chip), bar = rgb(${view(id)}.querySelector('.akb'));
            return { chip: chip0, other: rgb(chips[${other}]), bar, ratio: over(chip0, bar), hover: chip.matches(':hover'), focus: chip.matches(':focus-visible') };
          })()`);
        const middle = (id, i) => app.run(`(() => { const r = ${view(id)}.querySelectorAll('.akb-rb > .akb-i')[${i}].getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        const keep = async (what) => {
          if (!shots) return;
          await sleep(150);
          const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 88 });
          (await import("node:fs")).writeFileSync(join(shots, `ask-eight-${what}-${name}-${width}x${height}-${mode === "ink" ? "dark" : "light"}.jpg`), Buffer.from(g.data, "base64"));
        };
        // Every chip's box is read with the line scrolled to its start, then to its end.
        const measure = (id) =>
          app.run(`(() => {
            const v = ${view(id)}; const b = v.querySelector('.akb'); const l = b.querySelector('.akb-rb');
            const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, w: r.width, h: r.height }; };
            const chips = [...l.querySelectorAll(':scope > .akb-i')];
            const card = v.querySelector('.akq-card'), acts = b.querySelector('.akb-acts');
            l.scrollLeft = 0; const first = box(chips[0]); const boxes = chips.map(box);
            l.scrollLeft = l.scrollWidth; const last = box(chips.at(-1)); const end = l.scrollLeft; l.scrollLeft = 0;
            return {
              bar: box(b), line: box(l), card: card && box(card), gap: acts.getBoundingClientRect().top - l.getBoundingClientRect().bottom, over: l.scrollWidth - l.clientWidth, end, first, last, boxes,
              chips: chips.map((c) => ({ text: c.textContent, title: c.title, empty: c.hasAttribute('data-empty'), cut: c.querySelector('.t').scrollWidth > c.querySelector('.t').clientWidth + 1 })),
              mainOver: v.scrollWidth - v.clientWidth, pageOver: document.scrollingElement.scrollWidth - window.innerWidth,
            };
          })()`);

        step(`${tag}: the bar stays low, its line one line`);
        await open(s.eight, 8);
        if (name === "ipad") assert.equal(await app.run(`!!${li(s.eight)}`), true, `${tag}: the list beside it`);
        const filled = await app.run(`[...${view(s.eight)}.querySelectorAll('.akb-rb > .akb-i')].slice(0, 4).map((c) => c.title)`);
        assert.deepEqual(filled, ["The second date", DRAFT("Morgan"), "Round tables", DRAFT("Robin")].map((x) => x.replace(/\s+/g, " ")), `${tag}: what is filled ahead reads back`);
        for (const [pid, who] of [["venue", "Morgan"], ["caterer", "Robin"]]) await app.run(typeInto(`${part(s.eight, pid)}.querySelector('textarea')`, LONGER(who)));
        await app.until(`${view(s.eight)}.querySelectorAll('.akb-rb > .akb-i')[3].title.includes('PS:')`, 5_000);
        await sleep(200);
        const m = await measure(s.eight);
        const at = `${tag}: ${J(m)}`;
        assert.ok(m.bar.h <= (finger ? 136 : 120), `${at}: the bar's height`);
        assert.ok(m.line.h <= (finger ? 44.5 : 32.5), `${at}: one line`);
        assert.ok(m.mainOver <= 1 && m.pageOver <= 1, `${at}: nothing but the line runs sideways`);
        assert.ok(m.line.l >= m.bar.l - 0.5 && m.line.r <= m.bar.r + 0.5, `${at}: the line inside the bar`);
        assert.ok(Math.abs(m.gap - 12) <= 0.5, `${at}: 12px from the line to Send`);
        // Under the page's 752px column (the bar's 16px sides beside it) the line runs to the bar's two edges; wider, it is
        // that column. Its first chip starts where the question's card does, either way.
        if (m.bar.w - 32 < 751.98) assert.ok(Math.abs(m.line.l - m.bar.l) <= 0.5 && Math.abs(m.line.r - m.bar.r) <= 0.5, `${at}: the line to both edges of a narrow pane`);
        else assert.ok(Math.abs(m.line.w - 752) <= 0.5, `${at}: the line as wide as the page's column`);
        assert.ok(m.card && Math.abs(m.first.l - m.card.l) <= 0.5, `${at}: the first chip on the card's edge`);
        assert.ok(m.over > 0 && m.end > 0, `${at}: eight answers scroll`);
        assert.ok(m.first.l >= m.line.l - 0.5, `${at}: the first in reach at the start`);
        assert.ok(m.last.r <= m.line.r + 0.5, `${at}: the last in reach at the end`);
        if (finger) assert.deepEqual(m.boxes.filter((b) => b.w < 44 || b.h < 44), [], `${at}: a finger's 44`);
        const draft = (who) => LONGER(who).replace(/\s+/g, " ");
        assert.ok(DRAFT("Morgan").length <= 400 && LONGER("Morgan").length > 500, "a draft of over 500 characters");
        const none = "No answer yet";
        // The last need not be answered: Optional, as the summary at the ask's head says it, never as if it were missing.
        const said = ["The second date", draft("Morgan"), "Round tables", draft("Robin"), none, none, none, "Optional"];
        assert.deepEqual(m.chips.map((c) => c.text), said.map((x, i) => `${i + 1}${x}`), `${tag}: each answer whole in its chip's words`);
        assert.deepEqual(m.chips.map((c) => c.title), said, `${tag}: and whole on a hover`);
        assert.deepEqual(m.chips.map((c) => c.cut), said.map((x) => x.length > 100), `${at}: only the drafts end in an ellipsis`);
        assert.deepEqual(m.chips.map((c) => c.empty), said.map((x) => x === none || x === "Optional"), `${tag}: the unanswered ones said quietly`);
        assert.deepEqual(await app.run(bareControls), [], `${tag}: a bare control`);
        const floors = await app.run(lint.floors(phone));
        const issues = [...(await app.run(lint.audit)), ...floors.issues, ...floors.taps.cut.map((x) => ({ rule: "touch-target-cut", detail: x.detail, within: x.within }))];
        assert.deepEqual(issues.filter((x) => /akv|akq|akl|akb|akf/.test(J(x))), [], `${tag}: layout-lint`);
        await keep("open");

        step(`${tag}: every chip jumps to its question`);
        let centred = 0;
        for (const [i, pid] of ["date", "venue", "room", "caterer", "badges", "stream", "book", "after"].entries()) {
          await app.run(`${view(s.eight)}.querySelectorAll('.akb-rb > .akb-i')[${i}].dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }))`);
          await app.until(`document.activeElement?.id === ${J(`akv-${s.eight}-${pid}-h`)}`, 5_000);
          assert.equal(await rest(), true, `${tag} ${pid}: at rest`);
          // The question's whole card in sight under the pane's top, its heading never under the bar where that is docked,
          // and the chip pressed whole in its line.
          const j = await app.run(`(() => {
            const v = ${view(s.eight)}, h = document.activeElement, b = v.querySelector('.akb'), line = b.querySelector('.akb-rb'), l = line.getBoundingClientRect(), c = b.querySelectorAll('.akb-rb > .akb-i')[${i}].getBoundingClientRect();
            const foot = getComputedStyle(b).position === 'sticky' ? b.getBoundingClientRect().top : innerHeight;
            return { top: (h.closest('.akq-card') ?? h).getBoundingClientRect().top - Math.max(0, v.getBoundingClientRect().top), under: h.getBoundingClientRect().bottom - foot, chip: { l: c.left, r: c.right }, line: { l: l.left, r: l.right },
              off: c.left + c.width / 2 - (l.left + l.width / 2), at: line.scrollLeft, max: line.scrollWidth - line.clientWidth };
          })()`);
          assert.ok(j.top >= 8, `${tag} ${pid}: the card clear of the pane's top: ${J(j)}`);
          assert.ok(j.under <= 0, `${tag} ${pid}: the heading clear of the bar: ${J(j)}`);
          assert.ok(j.chip.l >= j.line.l - 0.5 && j.chip.r <= j.line.r + 0.5, `${tag} ${pid}: the pressed chip whole in its line: ${J(j)}`);
          // In the line's middle, or the line at the end that stops it short of there.
          const middled = Math.abs(j.off) <= 1.5;
          assert.ok(middled || (j.off < 0 && j.at <= 1) || (j.off > 0 && j.at >= j.max - 1), `${tag} ${pid}: the pressed chip in the middle, or its line at an end: ${J(j)}`);
          if (middled) centred++;
          if (pid === "caterer") await keep("jumped");
        }
        assert.ok(centred >= 2, `${tag}: chips with room on both sides come to the middle: ${centred}`);

        // A chip whose end lies under a fade, most of it in sight, is one Chromium's own focus scroll leaves there.
        step(`${tag}: Tab and Shift+Tab onto a chip partly under a fade bring it clear, left to right and right to left`);
        for (const dir of ["ltr", "rtl"]) {
          await app.run(`(document.documentElement.dir = ${J(dir)}, ${view(s.eight)}.querySelector('.akb').scrollIntoView({ block: 'end' }), true)`);
          await sleep(150);
          for (const back of [false, true]) {
            // One the line has room to put there: the fourth, going back, takes nearly all a desktop line can scroll.
            const to = back ? 2 : 4;
            const read = () =>
              app.run(`(() => {
                const line = ${view(s.eight)}.querySelector('.akb-rb'), chip = line.querySelectorAll(':scope > .akb-i')[${to}], l = line.getBoundingClientRect(), c = chip.getBoundingClientRect();
                return { left: c.left - l.left, right: l.right - c.right, w: c.width, on: document.activeElement === chip && chip.matches(':focus-visible'), dir: getComputedStyle(line).direction };
              })()`);
            // The chip before it holds the focus; then its far end is set 10px inside the line's edge, under the 24px fade.
            await app.run(`(() => {
              const line = ${view(s.eight)}.querySelector('.akb-rb'), chips = line.querySelectorAll(':scope > .akb-i');
              chips[${back ? to + 1 : to - 1}].focus({ preventScroll: true });
              const l = line.getBoundingClientRect(), c = chips[${to}].getBoundingClientRect();
              line.scrollBy({ left: ${back === (dir === "rtl")} ? c.right - (l.right - 10) : c.left - (l.left + 10), behavior: 'instant' });
              return true;
            })()`);
            await sleep(100);
            const was = await read();
            const what = `${tag} ${dir} ${back ? "Shift+Tab" : "Tab"}`;
            assert.equal(was.dir, dir, what);
            assert.ok(Math.abs(Math.min(was.left, was.right) - 10) <= 1 && was.w > 60, `${what}: its end under the fade: ${J(was)}`);
            await key(app, "Tab", back);
            assert.equal(await rest(), true, `${what}: at rest`);
            const now = await read();
            assert.ok(now.on, `${what}: the keyboard on it: ${J(now)}`);
            assert.ok(now.left >= 24 && now.right >= 24, `${what}: clear of both fades: ${J({ was, now })}`);
          }
        }
        await app.run(`(document.documentElement.removeAttribute('dir'), true)`);

        step(`${tag}: a chip under a mouse or the keyboard stands clear of the bar; a finger's tap leaves no fill behind`);
        const toStart = `(() => { const v = ${view(s.eight)}; v.querySelector('.akb').scrollIntoView({ block: 'end' }); v.querySelector('.akb-rb').scrollLeft = 0; return true; })()`;
        await app.run(toStart);
        await rest();
        // The second: a phone's window holds its middle with the line at its start, not the third's.
        const p = await middle(s.eight, 1);
        if (finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p.x, y: p.y }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
          await app.until(`document.activeElement?.id === ${J(`akv-${s.eight}-venue-h`)}`, 5_000);
          await rest();
          await sleep(300);
          const f = await fills(s.eight, 1, 0);
          assert.deepEqual(f.chip, f.other, `${tag}: tapped, a chip goes back to its own fill: ${J(f)}`);
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y });
          await sleep(300);
          const f = await fills(s.eight, 1, 0);
          assert.ok(f.hover && f.ratio >= 1.15, `${tag}: hovered, clear of the bar: ${J(f)}`);
          await keep("hovered");
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 5 });
          await app.run(`(${view(s.eight)}.querySelector('.akb-rb > .akb-i').focus({ preventScroll: true }), true)`);
          await key(app, "Tab");
          await sleep(300);
          const k = await fills(s.eight, 1, 3);
          assert.ok(k.focus && k.ratio >= 1.15, `${tag}: on the keyboard, clear of the bar: ${J(k)}`);
        }
        await app.run(toStart);
        await rest();
        await keep("bar");
        await app.run(`(() => { const l = ${view(s.eight)}.querySelector('.akb-rb'); l.scrollLeft = l.scrollWidth; return true; })()`);
        await keep("bar-scrolled");

        step(`${tag}: two short answers stand in the middle`);
        await open(s.two, 2);
        const w = await measure(s.two);
        assert.ok(w.over <= 0, `${tag}: they fit: ${J(w)}`);
        assert.ok(Math.abs((w.boxes[0].l + w.boxes[1].r) / 2 - (w.line.l + w.line.r) / 2) <= 1, `${tag}: in the middle: ${J(w)}`);
        await app.run(`(${view(s.two)}.querySelector('.akb').scrollIntoView({ block: 'end' }), true)`);
        await keep("two");

        step(`${tag}: at the largest text, a short answer is still read whole`);
        await app.run(pickIn(s.two, "rain", "Move under the trees"));
        await app.run(`(() => { const r = document.documentElement; r.style.setProperty('--u-scale', '1.25'); r.dataset.uSized = ''; return true; })()`);
        await sleep(200);
        const big = await app.run(`(() => { const t = ${view(s.two)}.querySelectorAll('.akb-rb > .akb-i')[1].querySelector('.t'); return { text: t.textContent, over: t.scrollWidth - t.clientWidth, w: t.clientWidth, size: getComputedStyle(t).fontSize }; })()`);
        assert.equal(big.text, "Move under the trees");
        assert.ok(parseFloat(big.size) > 15, `${tag}: the text is larger: ${J(big)}`);
        assert.ok(big.over <= 0, `${tag}: uncut at 125%: ${J(big)}`);
        await app.run(`(() => { const r = document.documentElement; r.style.removeProperty('--u-scale'); delete r.dataset.uSized; return true; })()`);
      }
    } finally {
      await app.close();
    }
  });
}

// Nothing in the Inbox list is drawn as picked (owner, 20 Dec 2026: "No need for anything to be selected here at all"):
// it opens with no row picked; a row opened and left (its Back, or Escape) gives the keyboard back to that row quietly,
// with no cursor and no fill, and the row to return to is forgotten; J still picks a row, and a press anywhere or
// Escape lets it go. Under a finger (834 and 390), a real tap and Back leave no sticky :hover fill behind. At 1440,
// 834 and 390, in Dark and Light; INBOX_NOSEL_SHOTS=<dir> keeps a picture of each list after Back.
for (const [width, height] of [
  [1440, 900],
  [834, 1194],
  [390, 844],
]) {
  test(`Inbox at ${width}, in Dark and Light: no row picked on open, after Back or Escape; J picks, a press or Escape lets go`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    await app.listen();
    const phone = width <= 600;
    const finger = width < 1440;
    const shots = process.env.INBOX_NOSEL_SHOTS || "";
    const CUR = `document.querySelectorAll('.main :is(.akrl, .mbi-l) > li.cur').length`;
    // A row's own fill against the kit's step fill (a hover's or a cursor's), and against a row nobody touched.
    const fillOf = (id, other) => `(() => {
      const a = ${li(id)}?.querySelector(':scope > .ar'), b = ${li(other)}?.querySelector(':scope > .ar');
      if (!a || !b) return null;
      const p = document.createElement('i'); p.style.background = 'var(--step)'; a.appendChild(p);
      const step = getComputedStyle(p).backgroundColor; p.remove();
      return { row: getComputedStyle(a).backgroundColor, rest: getComputedStyle(b).backgroundColor, step, hover: a.matches(':hover') };
    })()`;
    const touch = async () => {
      if (!finger) return;
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    };
    /** A real press on what `expr` names: a finger's tap where one is emulated, else the mouse. */
    const press = async (expr) => {
      const r = await app.run(`(() => { const e = ${expr}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      if (finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: r.x, y: r.y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else {
        for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: r.x, y: r.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
      }
      return r;
    };
    try {
      if (shots) (await import("node:fs")).mkdirSync(shots, { recursive: true });
      for (const mode of ["ink", "paper"]) {
        const tag = `${width} ${mode} nosel`;
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        await touch();
        const s = seed(app.hub, tag);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
        await app.until(`!!${li(s.venue)} && !!${li(s.handbook)}`, 20_000).catch(async (e) => {
          throw new Error(`${e.message}\n${J(await app.run(whereNow))}`);
        });

        step(`${tag}: the list opens with no row picked`);
        await sleep(300);
        assert.equal(await app.run(CUR), 0, `${tag}: no row picked on open`);

        step(`${tag}: a row pressed opens its ask; Back returns the keyboard to it, with no cursor and no fill`);
        await settled(app, `row:${s.handbook}`);
        await press(`${li(s.handbook)}.querySelector(':scope > .ar')`);
        await app.until(`!!${view(s.handbook)}`, 15_000);
        assert.equal(await app.run(`__pillFocus.rowToFocus()`), s.handbook, `${tag}: the row to return to is kept while its ask is open`);
        // Up to the list by the ask's trail, or its Close beside the list.
        const back = `[...document.querySelectorAll('.main.akv :is(.akv-x, nav.u-cr .u-cr-it[data-parent]>.u-cr-a)')].find((b) => b.getClientRects().length > 0)`;
        await app.until(`!!${view(s.handbook)}?.querySelector('.akq, .akb')`, 10_000).catch(() => null);
        if (await app.run(`!!${back}`)) await press(back);
        else await app.run(`(history.back(), true)`);
        await app.until(`!!${li(s.handbook)} && document.activeElement?.closest('li')?.dataset.askId === ${J(s.handbook)}`, 10_000).catch(async (e) => {
          throw new Error(`${e.message}: ${J(await app.run(`({ hash: location.hash, active: document.activeElement?.outerHTML?.slice(0, 160) ?? null })`))}`);
        });
        await sleep(300);
        assert.equal(await app.run(CUR), 0, `${tag}: no row picked after Back`);
        assert.equal(await app.run(`__pillFocus.rowToFocus()`), null, `${tag}: the row to return to is forgotten once taken`);
        // The mouse, where one hovers, leaves the rows: its hover is its own feedback, not a pick. A finger never moves
        // away, and its tap's :hover must paint nothing.
        if (!finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: width - 4, y: 4 });
        await sleep(200);
        const fill = await app.run(fillOf(s.handbook, s.venue));
        assert.ok(fill && fill.row === fill.rest && fill.row !== fill.step, `${tag}: the row left drawn like any other, no step fill: ${J(fill)}`);
        if (finger) {
          // A finger's sticky :hover, held on the row for certain (the last tap may have landed on the ask's Back, not
          // on the row): under (hover:none) it paints no step fill.
          const sel = `.main :is(.akrl, .mbi-l) > li[data-ask-id="${s.handbook}"] > .ar`;
          await app.send("DOM.enable");
          await app.send("CSS.enable");
          const { root } = await app.send("DOM.getDocument", { depth: 0 });
          const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: sel });
          assert.ok(nodeId, `${tag}: the row's face found for a forced :hover`);
          await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["hover"] });
          try {
            await sleep(100);
            const held = await app.run(fillOf(s.handbook, s.venue));
            assert.ok(held && held.hover === true && held.row === held.rest && held.row !== held.step, `${tag}: a sticky :hover paints no step fill under a finger: ${J(held)}`);
          } finally {
            await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] });
          }
        }
        if (shots) {
          await app.run(`(window.scrollTo(0, 0), document.querySelector('.main')?.scrollTo?.(0, 0), true)`);
          await sleep(150);
          const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 88 });
          (await import("node:fs")).writeFileSync(join(shots, `inbox-no-selection-after-back-${phone ? "phone" : finger ? "tablet" : "desktop"}-${width}x${height}-${mode === "ink" ? "dark" : "light"}.jpg`), Buffer.from(g.data, "base64"));
        }

        step(`${tag}: Escape from an open ask: the list, the keyboard on its row, nothing picked`);
        await settled(app, `row:${s.name}`);
        await app.run(`${li(s.name)}.querySelector(':scope > .ar').click()`);
        await app.until(`!!${view(s.name)}`, 15_000);
        await app.run(`document.body.focus(); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
        await app.until(`!!${li(s.name)} && document.activeElement?.closest('li')?.dataset.askId === ${J(s.name)}`, 10_000);
        await sleep(300);
        assert.equal(await app.run(CUR), 0, `${tag}: no row picked after Escape`);
        assert.equal(await app.run(`__pillFocus.rowToFocus()`), null, `${tag}: forgotten after Escape too`);

        if (!phone) {
          step(`${tag}: J picks a row; Escape on the list lets it go`);
          const jkey = `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', bubbles: true }))`;
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(jkey);
          await app.until(`${CUR} === 1`, 5_000);
          await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true`);
          await app.until(`${CUR} === 0`, 5_000);
          assert.equal(await app.run(`!!document.querySelector('.main .akrl')`), true, `${tag}: Escape on the list keeps the list`);

          step(`${tag}: J picks again; a press elsewhere lets it go`);
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await app.run(jkey);
          await app.until(`${CUR} === 1`, 5_000);
          await press(`document.querySelector('.main h1')`);
          await app.until(`${CUR} === 0`, 5_000);
        } else {
          step(`${tag}: the phone draws no cursor, J or not`);
          await app.run(`(document.activeElement?.blur?.(), true), window.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', bubbles: true }))`);
          await sleep(200);
          assert.equal(await app.run(CUR), 0, `${tag}: no cursor on the phone`);
        }
      }
      const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

// A answers the J/K cursor's row alone, the only row drawn as picked, never a row that merely has the focus (Review 1
// P2-1, #38567): no focus ring is drawn (no-focus-outline.css), so a focused row looks like any other. Pressed by the
// browser's own keyboard (Input.dispatchKeyEvent), so the focus it leaves is :focus-visible, as a person's is. Also: a
// press under a modal keeps the cursor, and the Inbox opened again after leaving an ask by the sidebar picks nothing.
test("Inbox at 1440 by the keyboard: A answers only the J/K cursor's row; a modal keeps the cursor; a revisit picks nothing", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  const KEYS = {
    j: { key: "j", code: "KeyJ", text: "j", windowsVirtualKeyCode: 74 },
    a: { key: "a", code: "KeyA", text: "a", windowsVirtualKeyCode: 65 },
    Escape: { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 },
    Tab: { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 },
  };
  const press = async (name) => {
    const k = KEYS[name];
    await app.send("Input.dispatchKeyEvent", { type: k.text ? "keyDown" : "rawKeyDown", ...k });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k.key, code: k.code, windowsVirtualKeyCode: k.windowsVirtualKeyCode });
    await sleep(150);
  };
  const CUR = `document.querySelectorAll('.main .akrl > li.cur').length`;
  const CURSOR = `(document.querySelector('.main .akrl > li.akr.cur[data-ask-id]')?.dataset.askId ?? null)`;
  const FOCUSED = `(document.activeElement?.closest?.('.main .akrl > li[data-ask-id]')?.dataset.askId ?? null)`;
  /** Nothing answered: no toast, and every ask still open. */
  const nothing = async (ids, why) => {
    await sleep(500);
    assert.equal(await app.run(`__pillFocus.currentToast() === null`), true, `${why}: no answer's toast`);
    assert.deepEqual(ids.map((id) => askRow(app.hub, id)?.state), ids.map(() => "open"), `${why}: every ask still open`);
  };
  try {
    const s = seed(app.hub, "1440 keys");
    const all = [s.venue, s.handbook, s.name, s.purge, s.board, s.colour];
    const list = async () => {
      await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
      await app.until(`!!${li(s.venue)} && !!${li(s.colour)}`, 20_000).catch(async (e) => {
        throw new Error(`${e.message}\n${J(await app.run(whereNow))}`);
      });
      await app.until(`${openGroups} && !!${li(s.colour)}`);
      await sleep(300);
    };
    await list();
    assert.equal(await app.run(CUR), 0, "no row picked on open");

    step("J, then Escape, then A: the cursor gone, the focused row is not answered");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await press("j");
    await app.until(`${CUR} === 1`, 5_000);
    const first = await app.run(CURSOR);
    await app.until(`${FOCUSED} === ${J(first)} && document.activeElement.matches(':focus-visible')`, 5_000);
    await press("Escape");
    await app.until(`${CUR} === 0`, 5_000);
    assert.equal(await app.run(FOCUSED), first, "the focus stays on the row, undrawn");
    await press("a");
    await nothing(all, "J, Escape, A");

    step("Escape from an open ask by the keyboard, then A: the row left is not answered");
    await settled(app, `row:${s.handbook}`);
    await app.run(`${li(s.handbook)}.querySelector(':scope > .ar').click()`);
    await app.until(`!!${view(s.handbook)}`, 15_000);
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await press("Escape");
    await app.until(`!!${li(s.handbook)} && ${FOCUSED} === ${J(s.handbook)}`, 10_000);
    await sleep(300);
    assert.equal(await app.run(CUR), 0, "no row picked after Escape");
    await press("a");
    await nothing(all, "Escape from the ask, A");

    step("Tab onto a row, then A: the row tabbed to is not answered");
    await app.run(`(${li(s.venue)}.querySelector(':scope > .ar').focus(), true)`);
    await press("Tab");
    await app.until(`!!document.activeElement && document.activeElement.matches(':focus-visible') && !!document.activeElement.closest('.main .akrl')`, 5_000);
    // Tab again until it lands on a row's own face (past the first row's Snooze and tick).
    for (let i = 0; i < 6 && !(await app.run(`!!document.activeElement?.matches?.('.main .akrl > li[data-ask-id] > .ar')`)); i++) await press("Tab");
    assert.equal(await app.run(`document.activeElement?.matches?.('.main .akrl > li[data-ask-id] > .ar:focus-visible') ?? false`), true, "Tab reached a row's face, :focus-visible");
    assert.equal(await app.run(CUR), 0, "Tab picks nothing");
    await press("a");
    await nothing(all, "Tab, A");

    step("a press under a modal keeps the cursor");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await press("j");
    await app.until(`${CUR} === 1`, 5_000);
    const kept = await app.run(CURSOR);
    await app.run(`(() => { const d = document.createElement('div'); d.id = 'nosel-modal'; d.setAttribute('role', 'dialog'); d.setAttribute('aria-modal', 'true'); d.style.cssText = 'position:fixed;inset:200px;z-index:99999;background:#888'; document.body.appendChild(d); return true; })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: 720, y: 450, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    await sleep(200);
    assert.equal(await app.run(CURSOR), kept, "the cursor stays under a modal");
    await app.run(`(document.getElementById('nosel-modal')?.remove(), true)`);
    // With the modal gone, a press lets it go.
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1400, y: 860 });
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: 1400, y: 860, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    await app.until(`${CUR} === 0`, 5_000);

    step("an ask opened, the Inbox left by the sidebar, then opened again: nothing picked, the row to return to forgotten");
    await settled(app, `row:${s.name}`);
    await app.run(`${li(s.name)}.querySelector(':scope > .ar').click()`);
    await app.until(`!!${view(s.name)}`, 15_000);
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
    await app.until(`location.hash === ${J(`#/p/${s.project}/t/${s.thread}`)}`, 10_000);
    await list();
    assert.equal(await app.run(CUR), 0, "no row picked on the revisit");
    assert.equal(await app.run(`__pillFocus.rowToFocus()`), null, "the row to return to forgotten on the revisit");
    await nothing(all, "the revisit");

    step("J, then A: the cursor's row answered, the cursor steps on; A on the last answerable row lets it go");
    // A project of two asks that each have their answer ready, so the last row is one A answers.
    const project = madeId(cmd(app.hub, "project.create", { name: "Focus 1440 keys pair" }));
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Two to approve 1440 keys" }));
    const raise = (title) => {
      const out = cmd(app.hub, "ask.raise", { title, context: "Ready to go out once approved by the team.", parts: [{ kind: "approve", action: title, does: "Ships it.", where: "The release page", undo: "Take it back from the release page." }] }, thread);
      return madeId(out) ?? rows(app.hub, "ask").find((a) => a.title === title)?.id;
    };
    const older = raise("Ship the notes 1440 keys");
    const newer = raise("Ship the site 1440 keys");
    assert.ok(older && newer, "two asks");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${li(older)} && !!${li(newer)}`, 20_000);
    await sleep(300);
    const order = await app.run(`[...document.querySelectorAll('.main .akrl > li[data-ask-id]')].map((l) => l.dataset.askId)`);
    assert.deepEqual(order, [newer, older], "the newest first");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await press("j");
    await app.until(`${CURSOR} === ${J(newer)}`, 5_000);
    await press("a");
    await waitFor("the cursor's row answered", () => askRow(app.hub, newer)?.state !== "open");
    assert.equal(askRow(app.hub, older)?.state, "open", "only the cursor's row");
    await app.until(`${CURSOR} === ${J(older)}`, 5_000);
    await press("a");
    await waitFor("the last row answered", () => askRow(app.hub, older)?.state !== "open");
    await app.until(`${CUR} === 0`, 5_000);

    const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});
