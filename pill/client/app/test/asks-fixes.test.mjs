// Needs you, Wave E. Any part answered in words, and an answer the hub refuses said where it was given with the
// words kept; Always only where a standing approval has something to cover, and working there; a choice's options as
// rows with the recommended one picked and named; Recommended's Quick view picking another option or words, which
// is what Accept then sends; a pill.dev setting's change as fields. At 1440, 834 and 390, in Dark and in Light.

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

test("refusals in plain words, Always where it covers something, options, fields and a batch's picks", async () => {
  const R = await load("asks/refusal");
  assert.equal(R.refusalWords("the ask was withdrawn"), "This ask was withdrawn, so your answer was not sent.");
  assert.equal(R.refusalWords("the ask is answered or withdrawn"), "This was already answered.");
  assert.equal(R.refusalWords("part `p1` is already answered; take the answer back first"), "This was already answered.");
  assert.equal(R.refusalWords("`always` is for a gate, and this ask names none; answer `yes`, or add a standing approval"), "Always isn't available for this one. Approve it once instead.");
  assert.equal(R.refusalWords("pick at most 2"), "Pick at most 2.");
  const unknown = R.refusalWords("a `choice` part takes `chosen` with a list of options, or `text` with words in it (ask_01ARZ3NDEKTSV4RRFFQ69G5FAV)");
  assert.equal(unknown, "Your answer was not sent. Try again.", "a wrong kind of answer is not blank words");
  assert.equal(R.refusalWords("an answer in words needs words in it"), "Write an answer first.");
  assert.doesNotMatch(unknown, /`|ask_|chosen/, "never the record's own words");
  // A yes the record can never apply is not told to try again.
  for (const reason of [
    "name the thread whose task may read them: `thread`",
    "name the paths it may read: `paths`",
    "a task's path cannot be empty",
    "not allowed: a thread can only pass file paths it already has",
    "a task names at most 32 paths",
    "a thread is let read at most 128 paths node by node",
    "a task names the folders it needs, never a whole machine, home or system folder: `/` is too broad",
    "a task never reads a folder that holds keys, logins or Pill's own state: `~/.ssh`",
  ]) {
    const said = R.refusalWords(reason);
    assert.equal(said, "This can't be done as asked.", reason);
    assert.doesNotMatch(said, /`|try again/i, reason);
  }
  assert.equal(R.refusalWords("thread thr_01ARZ3NDEKTSV4RRFFQ69G5FAV does not exist"), "This is no longer there.");
  assert.equal(R.refusalWords("connection con_01ARZ3NDEKTSV4RRFFQ69G5FAV does not exist"), "This is no longer there.", "a missing connection row is not the network");
  assert.equal(R.refusalWords("no answer from the hub: timed out"), "Not sent: no connection to the hub. Try again.");

  const approve = (action = "Restart the cache") => ({ id: "p1", spec: { kind: "approve", action } });
  assert.equal(R.canAlways({ gate: "outside" }, approve()), true, "a gate to cover");
  assert.equal(R.canAlways({}, approve()), false, "nothing to cover");
  assert.equal(R.canAlways({ gate: "outside" }, approve("channel.send:imessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:-")), true, "a send, for its recipient");
  assert.equal(R.canAlways({ gate: null }, approve("channel.send:imessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:-")), false, "as the record has it: a gate, always");
  assert.equal(R.canAlways({ gate: "outside" }, { id: "p1", spec: { kind: "spend" } }), false, "only an approval");
  // What Always grants, said before it is tapped (M9): the gate and where, or the recipient and channel of a send.
  const send = approve("channel.send:imessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:-");
  assert.equal(R.alwaysScope({ gate: "outside", project: "prj_1" }, approve(), "Spring launch", null), "Always approves every outside action in Spring launch.");
  assert.equal(R.alwaysScope({ gate: "outside" }, approve(), null, null), "Always approves every outside action anywhere in the workspace.");
  assert.equal(R.alwaysScope({ gate: "outside", project: "prj_1" }, approve(), null, null), "Always approves every outside action in this project.", "the project's name not known yet");
  assert.equal(R.alwaysScope({ gate: "spends" }, approve(), null, null), "Always approves every spend anywhere in the workspace.");
  assert.equal(R.alwaysScope({ gate: "deploys" }, approve(), null, null), "Always approves every “deploys” action anywhere in the workspace.");
  // A send's place is its key's (the hub matches it whole): from threads in one project, or outside any; never the
  // whole workspace, whatever project the ask is in.
  const sendIn = approve("channel.send:imessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:prj_1");
  assert.equal(R.alwaysScope({ gate: "outside", project: "prj_1" }, sendIn, "Spring launch", "Dana Reyes"), "Always approves every message to Dana Reyes on iMessage in Spring launch.");
  assert.equal(R.alwaysScope({ gate: "outside", project: "prj_1" }, sendIn, null, null), "Always approves every message to this contact on iMessage in this project.");
  assert.equal(R.alwaysScope({ gate: "outside" }, send, null, null), "Always approves every message to this contact on iMessage from threads outside a project.");
  assert.equal(R.alwaysScope({ gate: "outside", project: "prj_1" }, send, "Spring launch", "Dana Reyes"), "Always approves every message to Dana Reyes on iMessage from threads outside a project.", "the key's place, not the ask's");
  assert.equal(R.alwaysScope({ gate: "outside", always_scope: { kind: "workspace" } }, send, null, "Dana Reyes"), "Always approves every message to Dana Reyes on iMessage from threads outside a project.");
  assert.equal(R.alwaysLineProject({ gate: "outside", project: "prj_2" }, sendIn), "prj_1", "the project named is the key's");
  assert.equal(R.alwaysLineProject({ gate: "outside", project: "prj_2" }, send), null, "outside a project: none to name");
  assert.equal(R.alwaysLineProject({ gate: "outside", project: "prj_2" }, approve()), "prj_2", "a gate: where the hub keeps it");
  assert.equal(R.alwaysLineProject({ gate: "outside", project: "prj_2" }, approve("channel.send:imessage:ctc_1:sealed")), "prj_2", "sealed: as a gate");
  assert.doesNotMatch(R.alwaysScope({ gate: "outside" }, send, null, null), /channel\.send|ctc_/, "never the key");
  assert.deepEqual(R.sendTo("channel.send:team:chat:ctc_1:prj_1"), { channel: "team:chat", contact: "ctc_1", place: "prj_1" }, "a colon in the channel's name");
  assert.deepEqual(R.sendTo("channel.send:imessage:ctc_1:-"), { channel: "imessage", contact: "ctc_1", place: "-" });
  assert.equal(R.sendTo("Restart the cache"), null);

  const F = await load("asks/fields");
  assert.deepEqual(F.splitFields("Model: Opus 5.5; Effort: high"), [["Model", "Opus 5.5"], ["Effort", "high"]]);
  assert.deepEqual(F.splitFields("Text: Never send; not even drafts; Scope: this project"), [["Text", "Never send; not even drafts"], ["Scope", "this project"]], "a ; inside a value stays in it");
  assert.equal(F.splitFields("never send after 18:00"), null);
  assert.deepEqual(F.changeFields("Active", "State: paused; Note: back Monday", true), { rows: [{ label: "State", after: "paused", before: "" }, { label: "Note", after: "back Monday", before: "" }], now: "Active" });
  assert.deepEqual(F.changeFields("Model: Sonnet 5.5", "Model: Opus 5.5; Effort: high", true).rows[0], { label: "Model", after: "Opus 5.5", before: "Sonnet 5.5" });
  assert.equal(F.changeFields("", "Note: a rule that starts with a word and a colon", false), null, "one field of prose stays prose");
  assert.equal(F.changeFields("", "Removed", true), null);
  assert.equal(F.actionWords("channel.send:imessage:ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV:-"), "");
  assert.equal(F.actionWords("Restart the cache"), "Restart the cache");
  assert.equal(F.actionWords("git.push: force main"), "git.push: force main", "only a send's key is hidden");

  const Q = await load("asks/quick");
  const venue = { id: "p1", recommended: "hall", spec: { kind: "choice", options: [{ id: "hall", label: "The old hall", consequence: "Seats 200." }, { id: "roof", label: "The roof", consequence: "Weather permitting." }, { id: "park", label: "The park", consequence: "Needs a permit." }] } };
  assert.deepEqual(Q.choicesOf(venue).map((c) => [c.id, c.label, c.consequence, c.value]), [
    ["hall", "The old hall", "Seats 200.", { kind: "chosen", options: ["hall"] }],
    ["roof", "The roof", "Weather permitting.", { kind: "chosen", options: ["roof"] }],
    ["park", "The park", "Needs a permit.", { kind: "chosen", options: ["park"] }],
  ]);
  assert.deepEqual(Q.choicesOf({ id: "p1", spec: { kind: "approve" } }).map((c) => c.label), ["Approve", "Decline"]);
  assert.deepEqual(Q.choicesOf({ id: "p1", spec: { kind: "pick", from: ["Legal", "Design"] } }).map((c) => c.id), ["Legal", "Design"]);
  assert.deepEqual(Q.choicesOf({ id: "p1", spec: { kind: "private" } }), []);
  const ask = { id: "a", parts: [venue] };
  const roof = { p1: { part: "p1", id: "roof", value: { kind: "chosen", options: ["roof"] }, label: "The roof" } };
  assert.deepEqual(Q.rowParts(ask, undefined).map((p) => [p.id, p.label, p.changed, p.offered]), [["p1", "The old hall", false, 3]], "the recommendation");
  assert.deepEqual(Q.rowParts(ask, roof).map((p) => [p.label, p.changed]), [["The roof", true]], "another option picked");
  assert.deepEqual(Q.batchAnswers(ask, roof), [{ part: "p1", value: { kind: "chosen", options: ["roof"] } }]);
  assert.equal(Q.batchAnswers(ask, { p1: { part: "p1", id: Q.WORDS, value: { kind: "text", text: "  " }, label: "" } }), null, "words not written yet answer nothing");
  assert.deepEqual(Q.batchAnswers(ask, { p1: { part: "p1", id: Q.WORDS, value: { kind: "text", text: "The library" }, label: "In your words" } }), [{ part: "p1", value: { kind: "text", text: "The library" } }]);
  // A private value or a sign-in is never recommended a yes: such an ask is answered alone (M3).
  assert.equal(Q.recommendationOf({ id: "p1", recommended: "yes", spec: { kind: "private", what: "The code" } }), null);
  assert.equal(Q.recommendationOf({ id: "p1", recommended: "yes", spec: { kind: "connect", account: "work" } }), null);
  assert.equal(Q.recommended({ parts: [{ id: "p1", recommended: "yes", spec: { kind: "private", what: "The code" } }] }), null);
  // A yes or a no reads as its button does.
  assert.equal(Q.recommendationOf({ id: "p1", recommended: "yes", spec: { kind: "approve", action: "Book it" } }).label, "Approve");
  assert.equal(Q.recommendationOf({ id: "p1", recommended: "no", spec: { kind: "spend" } }).label, "Not now");

  // B38: what "Accept all" can answer, as the record decides it.
  const approveP = (action, more = {}) => ({ id: "p1", recommended: "yes", spec: { kind: "approve", action, does: "x", where: "y", undo: "z" }, ...more });
  assert.equal(Q.outsideOrDeleting({ gate: "outside", parts: [venue] }), true, "the outside gate");
  assert.equal(Q.outsideOrDeleting({ gate: "irreversible", parts: [venue] }), true, "the irreversible gate");
  assert.equal(Q.outsideOrDeleting({ gate: "spends", parts: [venue] }), false);
  // For several gates, every one counts, wherever it stands (`Ask::all_gates`).
  for (const [gate, gates, left] of [["spends", ["spends", "irreversible"], true], ["rules", ["rules", "outside"], true], [undefined, ["rules", "outside"], true], ["outside", ["outside", "spends"], true], ["spends", ["spends", "rules"], false], ["rules", [], false]]) {
    assert.equal(Q.outsideOrDeleting({ gate, gates, parts: [venue] }), left, JSON.stringify([gate, gates]));
  }
  assert.deepEqual(Q.gatesOf({ gate: "spends", gates: ["spends", "rules"] }), ["spends", "rules"], "each once");
  assert.deepEqual([Q.gatesOf({}), Q.gatesOf({ gate: null, gates: null })], [[], []]);
  assert.equal(Q.outsideOrDeleting({ parts: [venue, { id: "p2", spec: { kind: "draft", recipient: "Dana", text: "Hi" } }] }), true, "a draft goes outside");
  for (const verb of ["delete", "Remove", "ERASE", "wipe", "Drop", "destroy", "PURGE"]) {
    assert.equal(Q.outsideOrDeleting({ parts: [approveP(`${verb} the old branch`)] }), true, verb);
  }
  assert.equal(Q.outsideOrDeleting({ parts: [approveP("  delete   it")] }), true, "the first word, whatever the spaces");
  assert.equal(Q.outsideOrDeleting({ parts: [approveP("Restart and delete the cache")] }), false, "only the first word");
  assert.equal(Q.outsideOrDeleting({ parts: [approveP("Deleted-branch report")] }), false, "a word that only starts like one");

  assert.equal(Q.recommended({ gate: "outside", parts: [venue] }), null, "never in Recommended");
  assert.equal(Q.recommended({ parts: [approveP("Delete the old branch")] }), null);
  const textNoRec = { id: "p2", spec: { kind: "text", question: "Why?" } };
  assert.equal(Q.recommended({ parts: [venue, textNoRec] }), null, "an open required part with no recommendation: answered alone");
  assert.equal(Q.recommended({ parts: [venue, { ...textNoRec, required: false }] })?.part, "p1", "an optional one does not hold it back");
  assert.equal(Q.recommended({ parts: [venue, { ...textNoRec, answer: { value: { kind: "text", text: "Because" } } }] })?.part, "p1", "an answered one neither");

  const two = { id: "a2", parts: [venue, { id: "p2", recommended: "yes", spec: { kind: "approve", action: "Book it", does: "x", where: "y", undo: "z" } }] };
  assert.deepEqual(Q.batchAnswers(two, undefined), [
    { part: "p1", value: { kind: "chosen", options: ["hall"] } },
    { part: "p2", value: { kind: "yes" } },
  ], "every open recommended part, in one batch");
  assert.deepEqual(Q.batchAnswers(two, roof)[0].value, { kind: "chosen", options: ["roof"] }, "a pick replaces its part's recommendation");
  assert.deepEqual(Q.batchAnswers(two, { p2: { part: "p2", id: "no", value: { kind: "no" }, label: "Decline" } })[1].value, { kind: "no" }, "the second part picked too");
  assert.equal(Q.batchAnswers(two, { p1: { part: "p1", id: Q.WORDS, value: { kind: "text", text: "" }, label: "" } }), null, "empty words: nothing sent");
  assert.deepEqual(Q.rowParts(two, undefined).map((p) => [p.id, p.label]), [["p1", "The old hall"], ["p2", "Approve"]], "every part the row answers is said");
  assert.equal(Q.batchAnswers({ gate: "outside", parts: [venue] }, undefined), null);
  assert.equal(Q.batchAnswers({ parts: [venue, textNoRec] }, undefined), null);
});

/** The asks one round raises in a thread outside any project, so the member answers them himself. */
function raiseRound(hub, thread, tag) {
  const raise = (title, parts, more = {}) => {
    const out = cmd(hub, "ask.raise", { thread, title: `${title} ${tag}`, parts, ...more });
    assert.ok(out.ok !== false, J(out).slice(0, 400));
    return `${title} ${tag}`;
  };
  return {
    plain: raise("Restart the cache", [{ kind: "approve", action: "Restart the cache", does: "Empties and refills it.", where: "dev", undo: "Nothing to undo." }]),
    gated: raise("Post the notice", [{ kind: "approve", action: "Post the notice", does: "Puts it on the board.", where: "The notice board", undo: "Take it down." }], { gate: "outside" }),
    venue: raise("Which venue", [
      {
        kind: "choice",
        question: "Where should the launch be?",
        options: [
          { id: "hall", label: "The old hall", consequence: "Seats 200, booked for us." },
          { id: "roof", label: "The roof terrace", consequence: "Weather permitting." },
          { id: "park", label: "The park", consequence: "Needs a permit by Friday." },
        ],
        recommended: "hall",
      },
    ]),
    secret: raise("The sign-in code", [{ kind: "private", what: "The sign-in code sent to your phone" }]),
    key: raise("Sign in to the mail account", [{ kind: "connect", account: "work mail" }]),
    refused: raise("Delete the old branch", [{ kind: "approve", action: "Delete the old branch", does: "Removes it.", where: "the repository", undo: "Push it again." }]),
  };
}

const card = (title) => `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
/** Presses the button of `words` among `sel` inside `within`, saying which there are when it is not there. */
const press = (within, sel, words) =>
  `(() => { const all = [...${within}.querySelectorAll(${J(sel)})]; const b = all.find((b) => b.textContent.trim() === ${J(words)}); if (!b) throw new Error(${J(`no ${words} in ${sel}: `)} + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40)))); b.click(); })()`;

/**
 * An ask on its own screen (Focus, `.main.akv`), opened from the Inbox at Home as the member opens it: its row, by its
 * title. Answering in words lives here since Unified UX: a card in a thread has no Answer in words (U2-A edc56b187,
 * T1 / 7.2 rule 4; `words={props.inThread ? false : ...}`, asks/AskCard.tsx), and every card is drawn in a thread now.
 */
async function focus(app, title) {
  const id = rows(app.hub, "ask").find((a) => a.title === title)?.id;
  assert.ok(id, `the ask ${title}`);
  const view = `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
  const row = `[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(title)})`;
  await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
  await app.until(`(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return !!${row}; })()`, 20_000);
  await app.run(`${row}.scrollIntoView({ block: 'center' }); ${row}.click()`);
  await app.until(`!!${view}?.querySelector('.akb, .akv-ctl')`, 15_000);
  // A press counts once the ask has been in place a moment (asks/focusQueue.ts `pressCounts`).
  await app.until(`globalThis.__pillFocus ? __pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now()) : true`, 10_000);
  return view;
}

/**
 * Answers the ask on show in words: one approval by its answer bar's Answer in words and Send answer
 * (asks/Questions.tsx `AnswerBar`), a private value or a sign-in by its own controls' Answer in words and the field
 * that opens in their place (`.akv-ctl`, `PartControls`). Gives back the field the words are in.
 */
async function answerInWords(app, view, words, { send = true } = {}) {
  const bar = await app.run(`!${view}.querySelector('.akv-ctl')`);
  if (bar) {
    await app.run(press(`${view}.querySelector('.akb')`, ".acts .lk", "Answer in words"));
    const field = `${view}.querySelector('.akb .akf textarea')`;
    await app.until(`!!${field}`);
    await app.run(typeInto(field, words));
    await app.until(`${view}.querySelector('.akb .btn.pri')?.textContent.trim() === 'Send answer'`);
    if (send) await app.run(`${view}.querySelector('.akb .btn.pri').click()`);
    return field;
  }
  await app.run(press(`${view}.querySelector('.akv-ctl')`, ".acts .lk", "Answer in words"));
  const field = `${view}.querySelector('.akv-ctl form input, .akv-ctl form textarea')`;
  await app.until(`!!${field}`);
  await app.run(typeInto(field, words));
  if (send) await app.run(`${view}.querySelector('.akv-ctl form button[type=submit]').click()`);
  return field;
}
const partAnswer = (hub, title) => rows(hub, "ask").find((a) => a.title === title)?.parts?.[0]?.answer ?? null;

for (const [width, height] of [
  [1440, 900],
  [834, 1112],
  [390, 844],
]) {
  test(`asks at ${width}: words on any part, refusals kept, Always, options`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
      assert.ok(thread, "the Weekend plans thread");
      for (const mode of ["ink", "paper"]) {
        const tag = `(${width} ${mode})`;
        const t = raiseRound(app.hub, thread, tag);
        if (mode === "paper") {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === 'paper' && !!document.querySelector('.col, .main')`, 30_000);
        }
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`!!${card(t.key)}`, 20_000);

        step(`${tag} Always only where it covers something`);
        const buttons = (title) => `[...${card(title)}.querySelectorAll('.acts .btn')].map((b) => b.textContent.trim())`;
        assert.ok(!(await app.run(buttons(t.plain))).includes("Always"), "no Always without a gate");
        assert.ok((await app.run(buttons(t.gated))).includes("Always"), "Always on a gate's ask");
        // What it grants is said under the answers before it is tapped, and read with the button.
        const scope = await app.run(`(() => { const b = [...${card(t.gated)}.querySelectorAll('.acts .btn')].find((b) => b.textContent.trim() === 'Always'); return document.getElementById(b.getAttribute('aria-describedby'))?.textContent ?? null; })()`);
        assert.equal(scope, "Always approves every outside action anywhere in the workspace.");
        assert.equal(await app.run(`!!${card(t.plain)}.querySelector('.ask-alw')`), false, "nothing said where there is no Always");
        await app.run(`(() => { const all = [...${card(t.gated)}.querySelectorAll('.acts .btn')]; const b = all.find((b) => b.textContent.trim() === 'Always'); if (!b) throw new Error('no Always in .acts .btn: ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40))) + ' card ' + !!${card(t.gated)}); b.click(); })()`);
        const always = await waitFor("Always answered", () => partAnswer(app.hub, t.gated));
        assert.equal(always.value.kind, "always");
        assert.ok(rows(app.hub, "rule").some((r) => r.kind?.kind === "standing" && r.kind?.standing?.gate === "outside" && r.state === "active"), "a standing approval for the gate");
        // Answered, it leaves the thread's open asks (or shows what was decided while it goes).
        await app.until(`!${card(t.gated)} || ${card(t.gated)}.querySelector('.dec b')?.textContent === 'Approved, and from now on'`);

        step(`${tag} a choice: every option a row, the recommended one picked and named`);
        await app.run(`${card(t.venue)}.scrollIntoView({ block: 'center' })`);
        const opts = await app.run(`[...${card(t.venue)}.querySelectorAll('.aop .aop-o')].map((o) => ({ label: o.querySelector('b').textContent, rec: !!o.querySelector('.aop-r'), on: o.querySelector('input').checked, type: o.querySelector('input').type, said: o.querySelector('.aop-c')?.textContent ?? '' }))`);
        assert.deepEqual(opts.map((o) => o.label), ["The old hall", "The roof terrace", "The park"]);
        assert.deepEqual(opts.map((o) => [o.rec, o.on]), [[true, true], [false, false], [false, false]], "the recommended row picked and named");
        assert.ok(opts.every((o) => o.type === "radio" && o.said), "one answer, each with its consequence");
        const touch = await app.run(`Math.min(...[...${card(t.venue)}.querySelectorAll('.aop .aop-o')].map((o) => o.getBoundingClientRect().height))`);
        assert.ok(touch >= 40, `rows big enough to tap: ${touch}`);
        await app.run(`${card(t.venue)}.querySelectorAll('.aop .aop-o input')[2].click()`);
        await app.until(`${card(t.venue)}.querySelectorAll('.aop .aop-o input')[2].checked && !${card(t.venue)}.querySelectorAll('.aop .aop-o input')[0].checked`);
        if (SHOTS) await app.shot(join(SHOTS, `ask-options-${width}-${mode}.png`));
        await app.run(`(() => { const all = [...${card(t.venue)}.querySelectorAll('.acts .btn')]; const b = all.find((b) => b.textContent.trim() === 'Choose'); if (!b) throw new Error('no Choose in .acts .btn: ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40))) + ' card ' + !!${card(t.venue)}); b.click(); })()`);
        const chose = await waitFor("the choice answered", () => partAnswer(app.hub, t.venue));
        assert.deepEqual(chose.value, { kind: "chosen", options: ["park"] }, "what was picked, not the recommendation");

        step(`${tag} words on an approval, a private value and a sign-in, on each ask's own screen`);
        // A card in the thread has no Answer in words (edc56b187): each is answered in words on its own screen.
        assert.equal(await app.run(`[...${card(t.plain)}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Answer in words')`), false, "no Answer in words on a card in a thread");
        const inWords = [
          [t.plain, "Not now: restart it after the demo."],
          [t.secret, "I don't have my phone today, ask me tomorrow."],
          [t.key, "Use the shared mailbox instead."],
        ];
        for (const [title, words] of inWords) {
          const view = await focus(app, title);
          if (title === t.secret) {
            await app.run(press(`${view}.querySelector('.akv-ctl')`, ".acts .lk", "Answer in words"));
            await app.until(`!!${view}.querySelector('.akv-ctl form input')`);
            assert.match(await app.run(`${view}.querySelector('.akv-ctl .ask-hint')?.textContent ?? ''`), /leave the value itself out/);
            await app.run(typeInto(`${view}.querySelector('.akv-ctl form input')`, words));
            await app.run(`${view}.querySelector('.akv-ctl form button[type=submit]').click()`);
          } else await answerInWords(app, view, words);
          const given = await waitFor(`${title} answered in words`, () => partAnswer(app.hub, title));
          assert.deepEqual(given.value, { kind: "text", text: words });
          assert.equal(rows(app.hub, "ask").find((a) => a.title === title).state, "answered");
        }
        // Back in the thread, each card says what was decided, or has gone.
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`!!${card(t.refused)}`, 20_000);
        for (const [title, words] of inWords) await app.until(`!${card(title)} || ${card(title)}.querySelector('.dec b')?.textContent === ${J(words)}`);

        step(`${tag} a refusal says why, and the words stay`);
        // The hub refusing, stood in for: the answer comes back refused, as when the ask was withdrawn meanwhile.
        await app.run(`(() => { const s = __pill.the(); if (!s.__real) { s.__real = s.send.bind(s); s.send = (name, args, opts) => name === 'ask.answer' && globalThis.__refuse ? { answer: Promise.resolve({ id: 'x', ok: false, reason: 'the ask was withdrawn', rejected: { kind: 'conflict' } }) } : s.__real(name, args, opts); } globalThis.__refuse = true; return true; })()`);
        // Words, on the ask's own screen (edc56b187): refused, the answer bar says why and the words stay in its field.
        {
          const view = await focus(app, t.refused);
          const field = await answerInWords(app, view, "Keep it until the release is out.");
          await app.until(`${view}.querySelector('.akb [role=alert]')?.textContent.trim() === 'This ask was withdrawn, so your answer was not sent.'`);
          assert.equal(await app.run(`${field}.value`), "Keep it until the release is out.", "the words stay in the field");
          assert.equal(partAnswer(app.hub, t.refused), null, "nothing was answered");
        }
        // And a refused button answer says why on its row, on its card in the thread.
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`!!${card(t.refused)}`, 20_000);
        await app.run(`${card(t.refused)}.scrollIntoView({ block: 'center' })`);
        // The words held open on the ask's own screen open its field on the card too: Cancel puts the buttons back.
        if (await app.run(`[...${card(t.refused)}.querySelectorAll('form .btn')].some((b) => b.textContent.trim() === 'Cancel')`)) await app.run(press(card(t.refused), "form .btn", "Cancel"));
        await app.until(`[...${card(t.refused)}.querySelectorAll('.acts .btn')].some((b) => b.textContent.trim() === 'Approve')`);
        // No refusal on the row before Approve (the words' one, shared through `held.ts`, is gone with Cancel), and what
        // Approve sends is counted: the refusal read below is this press's own.
        assert.equal(await app.run(`!${card(t.refused)}.querySelector('.acts [role=alert]')`), true, "no refusal on the row before Approve");
        await app.run(`(() => { const s = __pill.the(); if (!s.__tried) { const o = s.send; s.__tried = true; s.send = (n, a, x) => (n === 'ask.answer' && globalThis.__tried?.push(a?.value?.kind), o(n, a, x)); } globalThis.__tried = []; return true; })()`);
        await app.run(press(card(t.refused), ".acts .btn", "Approve"));
        await app.until(`globalThis.__tried.includes('yes') && ${card(t.refused)}.querySelector('.acts [role=alert]')?.textContent === 'This ask was withdrawn, so your answer was not sent.'`);
        if (SHOTS) await app.shot(join(SHOTS, `ask-refused-${width}-${mode}.png`));
        await app.run(`globalThis.__refuse = false`);
        assert.equal(partAnswer(app.hub, t.refused), null, "nothing was answered");

        const over = await app.run(`(() => { const out = []; for (const c of document.querySelectorAll('article.ask')) { const r = c.getBoundingClientRect(); for (const e of c.querySelectorAll('*')) { const b = e.getBoundingClientRect(); if (b.width && (b.right > r.right + 0.5 || b.left < r.left - 0.5)) out.push(e.tagName + '.' + e.className); } } return out; })()`);
        assert.deepEqual(over, [], `${tag}: nothing runs past a card`);
        assert.deepEqual(await app.run(bareControls), [], `${tag}: a bare control`);
        assert.equal(await app.run(`[...document.querySelectorAll('article.ask')].some((a) => a.textContent.includes('\\u00b7'))`), false, "no mid-dot");
      }
    } finally {
      await app.close();
    }
  });
}

test("Step 4: a real refusal comes back where it was given, words on a recommended approval read in full, and no words where nobody reads them", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(thread, "the Weekend plans thread");
    const raise = (args) => {
      const out = cmd(app.hub, "ask.raise", args);
      assert.ok(out.ok !== false, J(out).slice(0, 400));
      return args.title;
    };

    step("a refusal through the real engine: the answer is drawn, the hub refuses, the card comes back saying why, as picked");
    const PICK = raise({ thread, title: "Who reviews the copy?", parts: [{ kind: "pick", question: "Who reviews the copy?", from: ["Legal", "Finance", "Design"], at_most: 2 }] });
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!${card(PICK)}?.querySelector('.aop')`, 20_000);
    await app.run(`${card(PICK)}.scrollIntoView({ block: 'center' })`);
    for (const i of [0, 1, 2]) {
      await app.run(`${card(PICK)}.querySelectorAll('.aop .aop-o input')[${i}].click()`);
      await app.until(`${card(PICK)}.querySelectorAll('.aop .aop-o input')[${i}].checked`);
    }
    await app.until(`[...${card(PICK)}.querySelectorAll('.acts .btn')].some((b) => b.textContent.trim() === 'Choose 3')`);
    await app.run(`(() => { const all = [...${card(PICK)}.querySelectorAll('.acts .btn')]; const b = all.find((b) => b.textContent.trim() === 'Choose 3'); if (!b) throw new Error('no Choose 3 in .acts .btn: ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40))) + ' card ' + !!${card(PICK)}); b.click(); })()`);
    await app.until(`${card(PICK)}?.querySelector('[role=alert]')?.textContent === 'Pick at most 2.'`, 15_000);
    assert.deepEqual(await app.run(`[...${card(PICK)}.querySelectorAll('.aop .aop-o input')].map((i) => i.checked)`), [true, true, true], "as it was picked");
    assert.equal(partAnswer(app.hub, PICK), null, "nothing was answered");
    // Two picked: taken, and nothing held is left.
    await app.run(`${card(PICK)}.querySelectorAll('.aop .aop-o input')[2].click()`);
    await app.until(`!${card(PICK)}.querySelector('[role=alert]')`);
    await app.run(`(() => { const all = [...${card(PICK)}.querySelectorAll('.acts .btn')]; const b = all.find((b) => b.textContent.trim() === 'Choose 2'); if (!b) throw new Error('no Choose 2 in .acts .btn: ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40))) + ' card ' + !!${card(PICK)}); b.click(); })()`);
    const picked = await waitFor("the pick answered", () => partAnswer(app.hub, PICK));
    assert.deepEqual(picked.value, { kind: "chosen", options: ["Legal", "Finance"] });

    step("read in full: Answer in words on a recommended approval sends words, not an option");
    // With something to read, its card in the thread opens it on its own screen.
    const LONG = "The photographer we liked has Saturday free, and her studio holds the date until Thursday. ".repeat(6);
    const BOOK = raise({ thread, title: "Book the photographer", context: LONG, attachments: [{ kind: "link", at: "https://example.com/studio", title: "The studio's page" }], parts: [{ kind: "approve", action: "Book the photographer", does: "Books her for Saturday.", where: "The studio", undo: "Cancel by Thursday.", recommended: "yes" }] });
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!${card(BOOK)}?.querySelector('.rdl .lk')`, 20_000);
    await app.run(`${card(BOOK)}.scrollIntoView({ block: 'center' }); ${card(BOOK)}.querySelector('.rdl .lk').click()`);
    await app.until(`!!document.querySelector('.main.akv .akb .btn')`, 15_000);
    await app.run(press(`document.querySelector('.main.akv .akb')`, ".lk", "Answer in words"));
    await app.until(`document.querySelector('.main.akv .akb .btn.pri')?.textContent.trim() === 'Send answer'`);
    await app.run(typeInto(`document.querySelector('.main.akv .akb .akf-w textarea')`, "Only if she can do Sunday instead."));
    await app.run(`document.querySelector('.main.akv .akb .btn.pri').click()`);
    const booked = await waitFor("the approval answered in words", () => partAnswer(app.hub, BOOK));
    assert.deepEqual(booked.value, { kind: "text", text: "Only if she can do Sunday instead." });

    step("no Answer in words on an ask no thread raised, where nobody would read the words");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    const LOOSE = raise({ title: "Turn the backup on again?", parts: [{ kind: "approve", action: "Turn the backup on", does: "Runs it nightly.", where: "The office machine", undo: "Turn it off." }] });
    await app.run(`(async () => { for (let i = 0; i < 3; i++) { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); await new Promise((r) => setTimeout(r, 60)); } return true; })()`);
    await app.until(`[...document.querySelectorAll('.main .ar .l1 .pal-t')].some((e) => e.textContent === ${J(LOOSE)})`, 20_000);
    await app.run(`[...document.querySelectorAll('.main .ar')].find((r) => r.querySelector('.l1 .pal-t')?.textContent === ${J(LOOSE)}).click()`);
    // Focus: the ask beside the list, answered from the bar at its foot.
    await app.until(`!!document.querySelector('.main.akv .akb .acts .btn')`, 15_000);
    // The buttons on screen, but for the comment's icon (`.akb-cm`), drawn only where the bar is narrow.
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.main.akv .akb .acts button:not(.akb-cm)')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim())`), ["Approve", "Decline"]);
  } finally {
    await app.close();
  }
});

test("Wave E follow-up: a refused one-tap answer on an ask read in full stays on that ask, a row that can't be sent stays unticked, and what a part held goes once it is answered another way", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(thread, "the Weekend plans thread");
    const raise = (args) => {
      const out = cmd(app.hub, "ask.raise", args);
      assert.ok(out.ok !== false, J(out).slice(0, 400));
      return rows(app.hub, "ask").find((a) => a.title === args.title).id;
    };

    step("R5: a refusal held on a part goes once the hub says it was answered another way, so it never comes back stale");
    const PICK = "Who signs the lease?";
    const pickId = raise({ thread, title: PICK, parts: [{ kind: "pick", question: PICK, from: ["Legal", "Finance", "Design"], at_most: 2 }] });
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`!!${card(PICK)}?.querySelector('.aop')`, 20_000);
    await app.run(`${card(PICK)}.scrollIntoView({ block: 'center' })`);
    for (const i of [0, 1, 2]) {
      await app.run(`${card(PICK)}.querySelectorAll('.aop .aop-o input')[${i}].click()`);
      await app.until(`${card(PICK)}.querySelectorAll('.aop .aop-o input')[${i}].checked`);
    }
    await app.run(`(() => { const all = [...${card(PICK)}.querySelectorAll('.acts .btn')]; const b = all.find((b) => b.textContent.trim() === 'Choose 3'); if (!b) throw new Error('no Choose 3 in .acts .btn: ' + JSON.stringify(all.map((x) => x.textContent.trim().slice(0, 40))) + ' card ' + !!${card(PICK)}); b.click(); })()`);
    await app.until(`${card(PICK)}?.querySelector('[role=alert]')?.textContent === 'Pick at most 2.'`, 15_000);
    // Answered elsewhere (another device, Hive), then taken back: open again, fresh.
    const part = rows(app.hub, "ask").find((a) => a.id === pickId).parts[0].id;
    assert.ok(cmd(app.hub, "ask.answer", { ask: pickId, part, value: { kind: "chosen", options: ["Design"] }, through: "cli" }).ok !== false);
    await app.until(`!${card(PICK)}?.querySelector('.aop .aop-o input')`, 15_000);
    assert.ok(cmd(app.hub, "ask.take_back", { ask: pickId, part }).ok !== false);
    await app.until(`${card(PICK)}?.querySelectorAll('.aop .aop-o input').length === 3`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.deepEqual(await app.run(`[...${card(PICK)}.querySelectorAll('.aop .aop-o input')].map((i) => i.checked)`), [false, false, false], "the old picks are gone");
    assert.equal(await app.run(`!!${card(PICK)}.querySelector('[role=alert]')`), false, "the old refusal is gone");

    // R4 (a Recommended row's box) is gone with the Recommended batch (Asks v2, slice 4): a row with nothing ready to
    // send has no tick at all, and says why (asks-v2-focus, needs).

    step("R3: a one-tap answer refused on an ask read in full from its thread stays on that ask, saying why");
    // Long enough (past 80 words) to be read in full.
    const long = "It books the hall for the whole weekend, with the tables, the chairs, the lights and the sound system the band asked for, and pays the deposit the owner wants before Friday so nobody else takes the date; the caterer is told the same day, and the florist after that. The keys are picked up on Friday evening from the caretaker, the doors open at nine on Saturday, the cleaning crew comes on Sunday night, and whatever is left over goes back to the rental company first thing on Monday morning.";
    const HALL = "Book the hall for the weekend";
    const hallId = raise({ thread, title: HALL, parts: [{ kind: "approve", action: "Book the hall", does: long, where: "The hall's site", undo: "Cancel within a week for a refund." }] });
    const bandId = raise({ thread, title: "Book the band", parts: [{ kind: "approve", action: "Book the band", does: long, where: "The band's agent", undo: "Cancel within a week." }] });
    // Read in full from its card in the thread (Needs you opens an ask on its own screen in Focus).
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`(() => { const c = ${card(HALL)}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.rdl .lk'); })()`, 20_000);
    await app.run(`${card(HALL)}.querySelector('.rdl .lk').click()`);
    const hallView = `document.querySelector(${J(`.main.akv[data-ask="${hallId}"]`)})`;
    await app.until(`!!${hallView}?.querySelector('.akb .btn')`, 15_000);
    // Through the real engine, drawn ahead: sent as an answer the hub refuses for an approval.
    await app.run(`(() => { const s = __pill.the(); if (!s.__real) s.__real = s.send.bind(s); s.send = (name, args, opts) => s.__real(name, name === 'ask.answer' && args.ask === ${J(hallId)} ? { ...args, value: { kind: 'chosen', options: ['nope'] } } : args, opts); return true; })()`);
    // Every ask the screen shows from here on, in order, seen on each change (never missed between two looks).
    await app.run(`(() => { window.__look?.disconnect(); const look = () => { const id = document.querySelector('.main.akv')?.dataset.ask ?? 'none'; if (window.__pages.at(-1) !== id) window.__pages.push(id); }; window.__pages = []; look(); window.__look = new MutationObserver(look); window.__look.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-ask'] }); return true; })()`);
    await app.run(press(`${hallView}.querySelector('.akb')`, ".btn", "Approve"));
    await app
      // Whatever the words of the refusal (an answer made up to be refused), it is said here, on this ask.
      .until(`!!${hallView}?.querySelector('.akb [role=alert]')?.textContent`, 15_000)
      .catch(async (e) => {
        const seen = await app.run(`({ page: document.querySelector('.main.akv')?.dataset.ask ?? null, alert: document.querySelector('.main.akv [role=alert]')?.textContent ?? null, foot: [...document.querySelectorAll('.main.akv .akb .btn')].map((b) => b.textContent.trim()) })`);
        throw new Error(`${e.message}\n${J(seen)}`);
      });
    await app.run(`(() => { const s = __pill.the(); s.send = s.__real; window.__look.disconnect(); return true; })()`);
    const pages = await app.run(`window.__pages`);
    assert.deepEqual(pages, [hallId], `only the hall's ask, never another's: ${J(pages)}`);
    assert.ok(bandId, "the band's ask is open beside it");
    assert.equal(rows(app.hub, "ask").find((a) => a.id === hallId).state, "open", "nothing was answered");
  } finally {
    await app.close();
  }
});

test("Wave E follow-up 2: Always says what it grants before the copy has the ask, and a draft's refused Send on an ask read in full says why there, from its bar or the keyboard", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(thread, "the Weekend plans thread");
    const raise = (args) => {
      const out = cmd(app.hub, "ask.raise", args);
      assert.ok(out.ok !== false, J(out).slice(0, 400));
      return rows(app.hub, "ask").find((a) => a.title === args.title).id;
    };

    step("Minor b: Always on an ask this device's copy does not hold yet reads its line, drawn from the ask on screen");
    const FLYER = "Post the flyer on the board";
    const realId = raise({ thread, title: FLYER, gate: "outside", parts: [{ kind: "approve", action: "Post the flyer", does: "Pins it on the notice board.", where: "The notice board", undo: "Take it down." }] });
    // The same ask under an id the copy has never held: the hub's record (`record.rows`) is all the screen has of it,
    // as when an ask is opened from a notification while the copy catches up.
    const ghost = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    const shown = { ...rows(app.hub, "ask").find((a) => a.id === realId), id: ghost, title: `${FLYER}, not synced yet` };
    await app.run(`(() => { const s = __pill.the(); if (!s.__realRead) s.__realRead = s.read.bind(s); s.read = (name, args) => name === 'record.rows' && args?.collection === 'asks' && args?.id === ${J(ghost)} ? Promise.resolve({ rows: [${J(shown)}] }) : s.__realRead(name, args); return true; })()`);
    try {
      await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(ghost)} } })`);
      const view = `document.querySelector(${J(`.main.akv[data-ask="${ghost}"]`)})`;
      const always = `[...(${view}?.querySelectorAll('.akb button') ?? [])].find((b) => b.textContent.trim() === 'Always')`;
      await app.until(`!!${always}`, 20_000);
      assert.equal(await app.run(`!!__pill.the().row('ask', ${J(ghost)})`), false, "the copy does not hold it");
      const scope = await app.run(`(() => { const to = ${always}.getAttribute('aria-describedby'); return { to, said: to ? document.getElementById(to)?.textContent ?? null : null }; })()`);
      assert.ok(scope.to, "Always names what describes it");
      assert.equal(scope.said, "Always approves every outside action anywhere in the workspace.", `never a dangling aria-describedby: ${J(scope)}`);
    } finally {
      await app.run(`(() => { const s = __pill.the(); if (s.__realRead) s.read = s.__realRead; return true; })()`);
    }

    step("#3873 e: a draft's Send refused on an ask read in full, and Cmd or Ctrl with Enter in its draft, stay on it and say why");
    // Long enough (past 80 words) to be read in full.
    const long = "Hi, this is about the keys for the hall this weekend. We will pick them up on Friday evening at six from your office, as agreed on the phone, and bring them back on Monday morning before nine. The band arrives on Saturday at noon to set up, the caterer at four, and the doors open to guests at seven. The cleaning crew comes on Sunday night. If anything changes on your side, text me and I will move things around so nobody waits at a locked door.";
    const KEYS = "Answer the caretaker about the keys";
    const keysId = raise({ thread, title: KEYS, parts: [{ kind: "draft", recipient: "The caretaker", text: long }] });
    const keysView = `document.querySelector(${J(`.main.akv[data-ask="${keysId}"]`)})`;
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`(() => { const c = ${card(KEYS)}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.rdl .lk'); })()`, 20_000);
    await app.run(`${card(KEYS)}.querySelector('.rdl .lk').click()`);
    await app.until(`!!${keysView}?.querySelector('.akb .btn')`, 15_000);
    // Through the real engine, drawn ahead: the yes sent as an answer the hub refuses for a draft.
    await app.run(`(() => { const s = __pill.the(); if (!s.__real) s.__real = s.send.bind(s); s.send = (name, args, opts) => s.__real(name, name === 'ask.answer' && args.ask === ${J(keysId)} ? { ...args, value: { kind: 'chosen', options: ['nope'] } } : args, opts); return true; })()`);
    // Every ask the screen shows, in order, seen on each change (never missed between two looks).
    const watchPages = `(() => { window.__look?.disconnect(); const look = () => { const id = document.querySelector('.main.akv')?.dataset.ask ?? 'none'; if (window.__pages.at(-1) !== id) window.__pages.push(id); }; window.__pages = []; look(); window.__look = new MutationObserver(look); window.__look.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-ask'] }); return true; })()`;
    const staysWithWhy = async (how) => {
      await app.until(`!!${keysView}?.querySelector('[role=alert]')?.textContent && !!${keysView}.querySelector('.akb .btn:not(:disabled)')`, 15_000).catch(async (e) => {
        const seen = await app.run(`({ pages: window.__pages, page: document.querySelector('.main.akv')?.dataset.ask ?? null, alert: document.querySelector('.main.akv [role=alert]')?.textContent ?? null })`);
        throw new Error(`${how}: ${e.message}\n${J(seen)}`);
      });
      const pages = await app.run(`window.__pages`);
      assert.deepEqual(pages, [keysId], `${how}: only this ask, never another's: ${J(pages)}`);
      assert.equal(rows(app.hub, "ask").find((a) => a.id === keysId).state, "open", `${how}: nothing was answered`);
    };
    try {
      await app.run(watchPages);
      await app.run(press(`${keysView}.querySelector('.akb')`, ".btn", "Send"));
      await staysWithWhy("the bar's Send");

      // Read again from its thread: why is still said on it, then said afresh by the keyboard's Send.
      await app.run(watchPages);
      const sent = await app.run(`(window.__sends = 0, (() => { const s = __pill.the(); const was = s.send; s.send = (name, args, opts) => (name === 'ask.answer' && window.__sends++, was(name, args, opts)); return true; })())`);
      assert.ok(sent);
      await app.run(`(() => { const d = ${keysView}.querySelector('.drp'); d.focus(); d.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true })); return true; })()`);
      await app.until(`window.__sends === 1`, 10_000);
      await staysWithWhy("Ctrl with Enter in the draft");
    } finally {
      await app.run(`(() => { const s = __pill.the(); if (s.__real) s.send = s.__real; window.__look?.disconnect(); return true; })()`);
    }
  } finally {
    await app.close();
  }
});
