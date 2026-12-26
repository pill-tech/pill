// Asks v2, slice 1. An agent's ask reads cold: who asked and its context come first on the card and on the reading
// page, above what it asks, the context clamped on the card with Show more. A note goes beside any answer (a choice,
// an approval, a draft's Send), typed or spoken, distinct from Answer in words; it reaches the hub as the answer's
// `note`, and an answered part shows it under its decision. An agent's ask without context is refused. The cards here
// are in their thread, where Answer in words is the composer's and Add a comment the card's (#17930); the reading page
// keeps both. At 1440, 834 and 390, in Dark and in Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
/** A command as a thread; refused, what the CLI said (it may exit with an error), as `{ ok: false, said }`. */
const cmdAs = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--as-thread-id", thread, "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    const said = `${e.stdout ?? ""}${e.stderr ?? ""}`;
    try {
      return { ok: false, ...JSON.parse(String(e.stdout ?? "")), said };
    } catch {
      return { ok: false, said };
    }
  }
};
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const waitFor = async (what, get, ms = 10_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await new Promise((r) => setTimeout(r, 120));
  }
};

test("provenance, context and the note beside an answer, as pure functions", async () => {
  const L = await load("asks/lead");
  assert.equal(L.provenance({ role: "Workhorse", thread: "Launch plan", item: "Book the venue" }), "Workhorse in Launch plan, about Book the venue");
  assert.equal(L.provenance({ hive: true, thread: "Launch plan" }), "Hive in Launch plan");
  assert.equal(L.provenance({ role: "Workhorse", thread: "Launch plan", inThread: true }), "Workhorse", "in its own thread, the thread is not said again");
  assert.equal(L.provenance({ item: "Book the venue" }), "Book the venue");
  assert.equal(L.provenance({}), "");

  assert.equal(L.contextOf({ brief: { context: "  The venue wrote back.  " } }), "The venue wrote back.");
  assert.equal(L.contextOf({}), "", "an older ask with no brief reads as before");
  assert.equal(L.contextOf({ brief: {} }), "");
  assert.equal(L.contextOf(null), "");
  assert.equal(L.LEAD_LINES, 4);

  assert.equal(L.joinWords("A note.", "Words."), "A note.\n\nWords.", "both, in order");
  assert.equal(L.joinWords("  ", " Words. "), "Words.");
  assert.equal(L.joinWords("A note.", undefined), "A note.");
  // Never dropped for being inside the other: a decline kept beside words that hold its letters.
  assert.equal(L.joinWords("no", "Go ahead, but notify Ana first."), "no\n\nGo ahead, but notify Ana first.");
  assert.equal(L.joinWords("ok", "Rotate the token first."), "ok\n\nRotate the token first.");
  assert.equal(L.joinWords("wait", "Still awaiting the quote."), "wait\n\nStill awaiting the quote.");
  assert.equal(L.joinWords("Keep it.", "Wait. Keep it."), "Keep it.\n\nWait. Keep it.");
  // The same words twice, spacing aside, are said once.
  assert.equal(L.joinWords("Keep it", "Keep  it"), "Keep it");
  assert.equal(L.joinWords(" Keep\nit ", "Keep it"), "Keep\nit");

  for (const kind of ["approve", "choice", "pick", "draft", "sign_off", "change", "spend", "page"]) assert.equal(L.takesNote(kind), true, kind);
  for (const kind of ["text", "private", "connect", ""]) assert.equal(L.takesNote(kind), false, kind);
  assert.equal(L.noteWith({ kind: "chosen" }, "  Yes, but on a dark background.  "), "Yes, but on a dark background.");
  assert.equal(L.noteWith({ kind: "yes" }, "   "), undefined, "an empty note is none");
  assert.equal(L.noteWith({ kind: "yes" }, undefined), undefined);
  assert.equal(L.noteWith({ kind: "text", text: "words" }, "a note"), undefined, "words are the answer: no note beside them");
});

const CONTEXT =
  "The events team at the old hall wrote this morning asking us to confirm a venue for the spring launch by Friday. Both places are free that week. " +
  "Choosing here books it and sends them a confirmation; declining means we look again next week and may lose both dates. " +
  "I recommend the old hall: it seats everyone, but it costs a little more than the roof terrace. " +
  "The terrace is cheaper and has the better view, but it depends on the weather, holds only 120 people standing, and needs a rain plan " +
  "we have not costed yet. Either way the deposit is refundable until the end of the month, and catering is booked separately next week.";
const SHORT = "Deploy notes for the billing fix: approving restarts the cache once on dev, and nothing else changes.";

/** Asks one round raises in a thread outside any project, as the thread itself, so the member answers them. */
function raiseRound(hub, thread, tag) {
  const as = (title, parts, more = {}) => {
    const out = cmdAs(hub, "ask.raise", { thread, title: `${title} ${tag}`, parts, ...more }, thread);
    assert.ok(out.ok !== false, J(out).slice(0, 400));
    return `${title} ${tag}`;
  };
  return {
    venue: as(
      "Which venue",
      [
        {
          kind: "choice",
          question: "Where should the launch be?",
          options: [
            { id: "hall", label: "The old hall", consequence: "Seats 200, booked for us." },
            { id: "roof", label: "The roof terrace", consequence: "Weather permitting." },
          ],
          recommended: "hall",
        },
      ],
      { context: CONTEXT },
    ),
    cache: as("Restart the cache", [{ kind: "approve", action: "Restart the cache", does: "Empties and refills it.", where: "dev", undo: "Nothing to undo." }], { context: SHORT }),
    words: as("Restart the queue", [{ kind: "approve", action: "Restart the queue", does: "Drains and restarts it.", where: "dev", undo: "Nothing to undo." }], { context: SHORT }),
    // Two parts: large, so it is read in full beside the screen.
    big: as(
      "Ship the release",
      [
        { id: "go", kind: "approve", action: "Ship the release", does: "Publishes it.", where: "production", undo: "Roll back." },
        { id: "when", kind: "choice", question: "When?", options: [{ id: "now", label: "Now", consequence: "Today." }, { id: "mon", label: "Monday", consequence: "Next week." }], recommended: "now" },
      ],
      { context: SHORT },
    ),
    // Two parts, each answered with its own note on the card.
    pair: as(
      "Book and pay",
      [
        { id: "book", kind: "approve", action: "Book the hall", does: "Holds the date.", where: "The old hall", undo: "Cancel by the 20th." },
        { id: "pay", kind: "choice", question: "How do we pay?", options: [{ id: "card", label: "Card", consequence: "Paid today." }, { id: "invoice", label: "Invoice", consequence: "Paid in 30 days." }], recommended: "card" },
      ],
      { context: SHORT },
    ),
    // Answered from Needs you, with keys pressed in its note.
    keys: as("Restart the worker", [{ kind: "approve", action: "Restart the worker", does: "Stops and starts it.", where: "dev", undo: "Nothing to undo." }], { context: SHORT }),
    // A draft is the member's own to raise here (a thread raises one only if its role drafts outward).
    draft: (() => {
      const title = `Reply to the venue ${tag}`;
      const out = cmd(hub, "ask.raise", { thread, title, context: CONTEXT, parts: [{ kind: "draft", recipient: "the events team", text: "Thank you, we confirm the old hall.", quoted: "Can you confirm the venue?" }] });
      assert.ok(out.ok !== false, J(out).slice(0, 400));
      return title;
    })(),
  };
}

const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const ask = (hub, title) => rows(hub, "ask").find((a) => a.title === title);
const partAnswer = (hub, title, part = 0) => ask(hub, title)?.parts?.[part]?.answer ?? null;
/** A real key press, as the keyboard sends it: into whatever has the focus. */
async function press(app, key) {
  const named = { Escape: { code: "Escape", windowsVirtualKeyCode: 27 } }[key];
  const k = named ? { key, ...named } : { key, code: `Key${key.toUpperCase()}`, windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0), text: key };
  await app.send("Input.dispatchKeyEvent", { type: named ? "rawKeyDown" : "keyDown", ...k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k, text: undefined });
}
const focused = (sel) => `document.activeElement === ${sel}`;
// Not there, it says what is: the words of every match, so a card drawn otherwise names itself.
const click = (scope, sel, text) => `(() => { const all = [...${scope}.querySelectorAll(${J(sel)})]; const b = all.find((b) => b.textContent.trim() === ${J(text)}); if (!b) throw new Error('no ' + ${J(text)} + ' in ' + ${J(sel)} + ': ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40)))); b.click(); })()`;

for (const [width, height] of [
  [1440, 900],
  [834, 1112],
  [390, 844],
]) {
  test(`asks at ${width}: context first, a note beside any answer`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
      assert.ok(thread, "the Weekend plans thread");

      step("an agent's ask with no context, or a placeholder, is refused and told how to write it");
      for (const context of [undefined, "   ", "n/a", "see thread"]) {
        const out = cmdAs(app.hub, "ask.raise", { thread, title: `No context ${width}`, ...(context === undefined ? {} : { context }), parts: [{ kind: "text", question: "Which?" }] }, thread);
        assert.equal(out.ok, false, J(out).slice(0, 300));
        assert.match(J(out), /not in the loop/, J(out).slice(0, 400));
      }
      assert.equal(rows(app.hub, "ask").some((a) => a.title === `No context ${width}`), false);

      for (const mode of ["ink", "paper"]) {
        const tag = `(${width} ${mode})`;
        const t = raiseRound(app.hub, thread, tag);
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`!!${card(t.venue)} && !!${card(t.draft)}`, 20_000);

        step(`${tag} the context comes before what is asked, clamped with Show more`);
        await app.run(`${card(t.venue)}.scrollIntoView({ block: 'center' })`);
        const leadOf = (title) => `(() => { const c = ${card(title)}; const l = c.querySelector('.alead'); const p = c.querySelector('.pt'); const lh = parseFloat(getComputedStyle(l).lineHeight); return { text: l?.textContent.trim() ?? '', before: !!l && !!p && !!(l.compareDocumentPosition(p) & Node.DOCUMENT_POSITION_FOLLOWING), clip: l.classList.contains('clip'), fade: l.classList.contains('fade'), h: l.getBoundingClientRect().height, full: l.scrollHeight, lh, more: [...c.querySelectorAll('.alead-t')].map((b) => [b.textContent.trim(), b.getAttribute('aria-expanded')]) }; })()`;
        await app.until(`${card(t.venue)}.querySelector('.alead')?.classList.contains('fade')`);
        const lead = await app.run(leadOf(t.venue));
        assert.ok(lead.text.includes("The events team at the old hall wrote this morning"), J(lead));
        assert.ok(lead.before, "the context is above the parts");
        assert.ok(lead.clip && lead.fade && lead.full > lead.h + 1, `long context is clamped on the card, and fades where it goes on: ${J(lead)}`);
        assert.deepEqual(lead.more, [["Show more", "false"]]);
        assert.ok(lead.lh >= 20 && Math.abs(lead.h - 4 * lead.lh) <= 1, `four whole lines: ${J(lead)}`);
        step(`${tag} Show more, then Show less`);
        await app.run(click(card(t.venue), ".alead-t", "Show more"));
        await app.until(`!${card(t.venue)}.querySelector('.alead').classList.contains('clip')`);
        const opened = await app.run(leadOf(t.venue));
        assert.ok(!opened.fade && Math.abs(opened.h - opened.full) <= 1 && opened.h > lead.h, `all of it: ${J(opened)}`);
        assert.deepEqual(opened.more, [["Show less", "true"]]);
        await app.run(click(card(t.venue), ".alead-t", "Show less"));
        await app.until(`${card(t.venue)}.querySelector('.alead').classList.contains('fade')`);
        const closed = await app.run(leadOf(t.venue));
        assert.ok(Math.abs(closed.h - lead.h) <= 1, J(closed));
        assert.deepEqual(closed.more, [["Show more", "false"]]);
        const short = await app.run(leadOf(t.cache));
        assert.equal(short.text, SHORT);
        assert.ok(!short.fade && short.full <= short.h + 1, `short context shown whole: ${J(short)}`);
        assert.deepEqual(short.more, [], "no Show more when nothing more");

        step(`${tag} a choice with a note: the option and the note both reach the hub`);
        assert.ok(!(await app.run(`!!${card(t.venue)}.querySelector('.anote')`)), "no field until asked for");
        await app.run(click(card(t.venue), ".acts .lk", "Add a comment"));
        await app.until(`!!${card(t.venue)}.querySelector('.anote textarea')`);
        await app.until(focused(`${card(t.venue)}.querySelector('.anote textarea')`), 5_000);
        const field = await app.run(`(() => { const c = ${card(t.venue)}; const f = c.querySelector('.anote'); return { label: f.querySelector('textarea').getAttribute('aria-label'), mic: !!f.querySelector('.vb'), x: f.querySelector('button[aria-label="Remove the comment"]') !== null, words: [...c.querySelectorAll('.acts .lk')].map((b) => b.textContent.trim()), above: !!(f.compareDocumentPosition(c.querySelector('.pt .acts')) & Node.DOCUMENT_POSITION_FOLLOWING) }; })()`);
        assert.equal(field.label, "Comment with your answer");
        assert.ok(field.mic && field.x, J(field));
        assert.ok(!field.words.includes("Answer in words") && !field.words.includes("Add a comment"), `in a thread, no Answer in words; the toggle gave way to its field: ${J(field.words)}`);
        assert.ok(field.above, "the note sits above the buttons that send it");
        await app.run(typeInto(`${card(t.venue)}.querySelector('.anote textarea')`, "Yes, the old hall, but keep the terrace as a backup."));
        if (SHOTS) await app.shot(join(SHOTS, `ask-note-${width}-${mode}.png`));
        await app.run(click(card(t.venue), ".acts .btn", "Choose"));
        const chose = await waitFor("the choice answered", () => partAnswer(app.hub, t.venue));
        assert.deepEqual(chose.value, { kind: "chosen", options: ["hall"] });
        assert.equal(chose.note, "Yes, the old hall, but keep the terrace as a backup.");
        // Answered, it leaves the thread's open asks, or shows the decision with its note under it while it goes.
        await app.until(`!${card(t.venue)} || ${card(t.venue)}.querySelector('.anote-s')?.textContent.includes('keep the terrace as a backup')`);

        step(`${tag} an approval with a spoken-or-typed note`);
        await app.run(`${card(t.cache)}.scrollIntoView({ block: 'center' })`);
        await app.run(click(card(t.cache), ".acts .lk", "Add a comment"));
        await app.until(`!!${card(t.cache)}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${card(t.cache)}.querySelector('.anote textarea')`, "Only after 6pm."));
        await app.run(click(card(t.cache), ".acts .btn", "Approve"));
        const approved = await waitFor("the approval answered", () => partAnswer(app.hub, t.cache));
        assert.deepEqual(approved.value, { kind: "yes" });
        assert.equal(approved.note, "Only after 6pm.");

        step(`${tag} a note put away is not sent; one opened again starts empty and goes with Decline`);
        await app.run(`${card(t.words)}.scrollIntoView({ block: 'center' })`);
        await app.run(click(card(t.words), ".acts .lk", "Add a comment"));
        await app.until(`!!${card(t.words)}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${card(t.words)}.querySelector('.anote textarea')`, "this is dropped"));
        await app.run(`${card(t.words)}.querySelector('.anote button[aria-label="Remove the comment"]').click()`);
        await app.until(`!${card(t.words)}.querySelector('.anote')`);
        await app.run(click(card(t.words), ".acts .lk", "Add a comment"));
        await app.until(`!!${card(t.words)}.querySelector('.anote textarea')`);
        await app.until(`${card(t.words)}.querySelector('.anote textarea').value === ''`);
        await app.run(typeInto(`${card(t.words)}.querySelector('.anote textarea')`, "Keep tonight's logs."));
        await app.run(click(card(t.words), ".acts .btn", "Decline"));
        const declined = await waitFor("declined with a note", () => partAnswer(app.hub, t.words));
        assert.deepEqual(declined.value, { kind: "no" });
        assert.equal(declined.note, "Keep tonight's logs.", "only the note kept, never the one put away");

        step(`${tag} two parts, a note each, neither in the other`);
        await app.run(`${card(t.pair)}.scrollIntoView({ block: 'center' })`);
        const pt = (i) => `${card(t.pair)}.querySelectorAll('.pt')[${i}]`;
        await app.run(click(pt(0), ".acts .lk", "Add a comment"));
        await app.until(`!!${pt(0)}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${pt(0)}.querySelector('.anote textarea')`, "Hold it under the launch name."));
        assert.equal(await app.run(`!!${pt(1)}.querySelector('.anote')`), false, "the other part's note is not opened");
        await app.run(click(pt(1), ".acts .lk", "Add a comment"));
        await app.until(`!!${pt(1)}.querySelector('.anote textarea')`);
        assert.equal(await app.run(`${pt(1)}.querySelector('.anote textarea').value`), "", "nor filled");
        await app.run(typeInto(`${pt(1)}.querySelector('.anote textarea')`, "Use the company card."));
        assert.equal(await app.run(`${pt(0)}.querySelector('.anote textarea').value`), "Hold it under the launch name.");
        await app.run(click(pt(0), ".acts .btn", "Approve"));
        const booked = await waitFor("the first part answered", () => partAnswer(app.hub, t.pair, 0));
        assert.deepEqual([booked.value, booked.note], [{ kind: "yes" }, "Hold it under the launch name."]);
        await app.until(`[...${card(t.pair)}.querySelectorAll('.pt')].some((p) => p.querySelector('.anote textarea')?.value === 'Use the company card.')`);
        await app.run(`[...${card(t.pair)}.querySelectorAll('.pt')].find((p) => p.querySelector('.anote textarea')?.value === 'Use the company card.').querySelector('.acts .btn.pri').click()`);
        const paid = await waitFor("the second part answered", () => partAnswer(app.hub, t.pair, 1));
        assert.deepEqual([paid.value, paid.note], [{ kind: "chosen", options: ["card"] }, "Use the company card."]);

        step(`${tag} a draft's Send carries the note`);
        await app.run(`${card(t.draft)}.scrollIntoView({ block: 'center' })`);
        await app.run(click(card(t.draft), ".acts .lk", "Add a comment"));
        await app.until(`!!${card(t.draft)}.querySelector('.anote textarea')`);
        await app.run(typeInto(`${card(t.draft)}.querySelector('.anote textarea')`, "Copy in the caterer next time."));
        await app.run(click(card(t.draft), ".acts .btn", "Send"));
        const sent = await waitFor("the draft answered", () => partAnswer(app.hub, t.draft));
        assert.deepEqual(sent.value, { kind: "yes" });
        assert.equal(sent.note, "Copy in the caterer next time.");

        step(`${tag} Read it all: the ask's own screen, who and the context first, then the parts; Back is the thread`);
        await app.run(`${card(t.big)}.scrollIntoView({ block: 'center' })`);
        const at = await app.run(`location.hash`);
        const bigId = ask(app.hub, t.big).id;
        await app.run(click(card(t.big), ".rdl .lk", "Read it all"));
        const pane = `document.querySelector(${J(`.main.akv[data-ask="${bigId}"]`)})`;
        await app.until(`location.hash.endsWith(${J(`/inbox/${bigId}`)}) && ${pane}?.querySelectorAll('.akq').length === 2`, 15_000);
        const order = await app.run(`(() => { const p = ${pane}; const from = p.querySelector('.ask-from'), led = p.querySelector('.akl'), q = p.querySelector('.akq'); const before = (a, b) => !!a && !!b && !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING); return { from: before(from, led), above: before(led, q), text: led?.textContent ?? '' }; })()`);
        assert.ok(order.from && order.above && order.text.includes(SHORT), J(order));
        assert.equal(await app.run(`document.querySelectorAll('.rpg, .sheet').length`), 0, "no pane and no sheet over the thread");
        // The ask's own Back (a phone's), else the sidebar's one Back, beside which it draws none (#38479).
        await app.run(`(${pane}.querySelector('.akv-bk, .akv-x') ?? document.querySelector('.app.r27 > .sh > .sh-back')).click()`);
        await app.until(`location.hash === ${J(at)} && !document.querySelector('.main.akv')`, 15_000);

        step(`${tag} Needs you: the note has the focus, A, D and Escape are typed in it, and Approve sends it`);
        await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
        // By its title's own span: the row's line 1 also says ", new" to a screen reader while the ask is new.
        const row = `[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(t.keys)})`;
        await app.until(`document.querySelectorAll('.main .ar').length > 0`, 20_000);
        // Every group open, and all of each shown: again on each look, as rows arrive after the first page.
        const openAll = `(async () => { for (let i = 0; i < 3; i++) { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); await new Promise((r) => setTimeout(r, 60)); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); await new Promise((r) => setTimeout(r, 60)); } return true; })()`;
        await app.until(`(async () => { await ${openAll}; return !!${row}; })()`, 20_000);
        await app.run(`${row}.scrollIntoView({ block: 'center' }); ${row}.click()`);
        // Focus: the ask fills the column, its comment field in the answer bar at its foot.
        const akv = `document.querySelector('.main.akv')`;
        await app.until(`!!${akv}?.querySelector('.akb .akf textarea')`, 15_000);
        // Under 700px of ask the empty comment is folded to its icon (`commentFold.ts`): the icon opens it and puts the
        // caret in it (never pressed again once open: that folds it back). At 700px and over the icon is never drawn and
        // the field takes the focus as it is. The ask's own width decides, not the window's: at 1440 the Inbox keeps its
        // list beside the ask (`shell/inboxSplit.ts`), which may leave the ask under 700px there too.
        const fold = await app.run(`(() => { const ask = ${akv}.querySelector('.akv-b').getBoundingClientRect().width; const b = ${akv}.querySelector('.akb .akb-acts>.akb-cm'); if (!b?.getClientRects().length || b.getAttribute('aria-expanded') === 'true') return { ask, clicked: false }; b.click(); return { ask, clicked: true }; })()`);
        step(`${tag} the ask is ${Math.round(fold.ask)}px: ${fold.clicked ? "folded to its icon" : "the field as it is"}`);
        assert.equal(fold.clicked, fold.ask < 700, `${tag}: the comment is folded to its icon under 700px of ask, and only there: ${J(fold)}`);
        await app.run(`${akv}.querySelector('.akb .akf textarea').focus()`);
        await app.until(focused(`${akv}.querySelector('.akb .akf textarea')`), 5_000);
        for (const key of ["a", "d", "Escape"]) await press(app, key);
        await app.until(`${akv}?.querySelector('.akb .akf textarea')?.value === 'ad'`);
        assert.equal(partAnswer(app.hub, t.keys), null, "A and D typed in the note answer nothing");
        assert.equal(ask(app.hub, t.keys).state, "open");
        assert.ok(await app.run(`!!${akv}`), "Escape in the note leaves the ask open");
        await new Promise((r) => setTimeout(r, 450));
        await app.run(click(`${akv}.querySelector('.akb')`, ".acts .btn", "Approve"));
        const keyed = await waitFor("approved from Needs you", () => partAnswer(app.hub, t.keys));
        assert.deepEqual([keyed.value, keyed.note], [{ kind: "yes" }, "ad"]);
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);

        const over = await app.run(`(() => { const out = []; for (const c of document.querySelectorAll('article.ask')) { const r = c.getBoundingClientRect(); for (const e of c.querySelectorAll('*')) { const b = e.getBoundingClientRect(); if (b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5)) out.push(e.tagName + '.' + e.className); } } return out; })()`);
        assert.deepEqual(over, [], `${tag}: nothing runs past a card`);
        assert.deepEqual(await app.run(bareControls), [], `${tag}: a bare control`);
      }
    } finally {
      await app.close();
    }
  });
}
