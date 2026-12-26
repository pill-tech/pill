// "Send notes" (waves/active #18052). Once the member has left notes that go with an ask's answer (open notes on a page
// the ask shows, notes made in Review on what it brings, drafts and replies on a file it pins), sending them back is
// the main thing: the filled button reads "Send notes" ("Send notes (2)" for several) and the yes steps down, on the
// ask's answer bar, a pinned file's answers (inline and Expanded), the card, and the Inbox row's tick. A choice whose
// recommendation was picked for the member is never sent over their notes: it sends them in words until they pick.
// Pure first, then the ask's own screen at 1440: a sign-off with a page block, a choice with a recommended Approve, and
// a pinned file.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const read = (f) => readFileSync(resolve(SRC, f), "utf8");

const part = (id, kind, more = {}) => ({ id, required: true, ...more, spec: { kind, ...(more.spec ?? {}) } });
const choice = (id, more = {}) => part(id, "choice", { ...more, spec: { options: [{ id: "approve", label: "Approve and lock it" }, { id: "rework", label: "Rework it" }], ...(more.spec ?? {}) } });
const none = () => ({});

test("the label, and every page an ask shows, once each", async () => {
  const N = await load("asks/askReviewNotes");
  assert.equal(N.sendNotesLabel(1), "Send notes");
  assert.equal(N.sendNotesLabel(0), "Send notes");
  assert.equal(N.sendNotesLabel(2), "Send notes (2)");
  const ask = {
    blocks: [
      { kind: "page", page: "pag_a" },
      { kind: "compare", items: [{ block: { kind: "page", page: "pag_b" } }, { block: { kind: "compare", items: [{ block: { kind: "page", page: "pag_c" } }] } }, { block: { kind: "media", at: "x" } }] },
    ],
    attachments: [{ kind: "page", page: "pag_d" }, { kind: "picture", at: "y" }, { kind: "page", page: "pag_a" }],
    parts: [
      part("pg", "page", { spec: { page: "pag_e" }, blocks: [{ kind: "page", page: "pag_f" }] }),
      choice("ch", { spec: { options: [{ id: "o", label: "O", blocks: [{ kind: "page", page: "pag_g" }] }] } }),
    ],
  };
  assert.deepEqual(N.askPageIds(ask, ask.parts[0]).sort(), ["pag_a", "pag_b", "pag_c", "pag_d", "pag_e", "pag_f"]);
  assert.deepEqual(N.askPageIds(ask, ask.parts[1]).sort(), ["pag_a", "pag_b", "pag_c", "pag_d", "pag_g"]);
  assert.deepEqual(N.askPageIds(ask).sort(), ["pag_a", "pag_b", "pag_c", "pag_d", "pag_e", "pag_f", "pag_g"], "every part's with none named");
  assert.deepEqual(N.askPageIds(null, ask.parts[0]).sort(), ["pag_e", "pag_f"], "a part alone, with no ask read");
  const open = { pag_a: 1, pag_e: 2, pag_g: 5 };
  assert.equal(N.reviewNotes(ask, ask.parts[0], { pageNotes: (p) => open[p] ?? 0 }), 3);
  assert.equal(N.reviewNotes(ask, ask.parts[0], { pageNotes: (p) => open[p] ?? 0, blockNotes: (p) => (p === "pg" ? 2 : 0), pinned: 1 }), 6);
  assert.equal(N.notesAnswer(part("s", "sign_off"), {}, 1), "no");
  assert.equal(N.notesAnswer(choice("c"), {}, 1), "words");
  assert.equal(N.notesAnswer(choice("c"), { picked: ["rework"] }, 1), null, "picked by the member: their pick");
  assert.equal(N.notesAnswer(choice("c"), { open: true }, 1), null, "written in words: their words");
  assert.equal(N.notesAnswer(choice("c"), {}, 0), null);
  assert.equal(N.notesAnswer(part("t", "text"), {}, 3), null);
  // A page read is taken for an ask from when it was raised (`created_rev`), whatever the hub rewrites of it since.
  assert.equal(N.openSince({ open: 2, rev: 50 }, 40), 2, "read after the ask was raised: kept");
  assert.equal(N.openSince({ open: 2, rev: 40 }, 40), 2);
  assert.equal(N.openSince({ open: 2, rev: 39 }, 40), undefined, "read before the ask: not taken");
  assert.equal(N.openSince({ open: 2, rev: 50 }, 0), 2, "an ask with no created_rev takes any read");
  assert.equal(N.openSince(undefined, 40), undefined);
});

test("what a part stands for with notes waiting, and what a row's tick sends", async () => {
  const R = await load("asks/rowAnswer");
  const rec = choice("c", { recommended: "approve" });
  assert.deepEqual(R.pickedOf(rec, {}), ["approve"]);
  assert.deepEqual(R.pickedOf(rec, {}, 2), [], "never the recommendation over notes");
  assert.deepEqual(R.pickedOf(rec, { picked: ["approve"] }, 2), ["approve"], "the member's own pick stands");
  assert.deepEqual(R.pickedOf(part("s", "sign_off", { recommended: "yes" }), {}, 1), ["no"]);
  assert.deepEqual(R.pickedOf(part("p", "page", { spec: { page: "pag_1" } }), {}, 1), ["no"]);
  assert.deepEqual(R.stagedValue(rec, { note: " Tighten the intro. " }, 2), { value: { kind: "text", text: "Tighten the intro." }, skipped: false, words: false, sendsNotes: true });
  assert.deepEqual(R.stagedValue(rec, {}, 0), { value: { kind: "chosen", options: ["approve"] }, skipped: false, words: false, sendsNotes: false }, "no notes: as before");
  assert.deepEqual(R.stagedValue(part("s", "sign_off"), {}, 1).value, { kind: "no" });

  // A sign-off with a page block on the ask, a note open on it: sent back.
  const signOff = { blocks: [{ kind: "page", page: "pag_1" }], parts: [part("s", "sign_off", { spec: { what: "The plan" } })] };
  const one = R.rowAnswer(signOff, none, (p) => (p === "pag_1" ? 1 : 0));
  assert.deepEqual([one.ok, one.says, one.label, one.parts[0].step.value], [true, ["Send notes"], "Send notes", { kind: "no" }]);
  assert.equal(R.approves(one.parts), false, "never said as Approved");
  assert.deepEqual(R.rowAnswer(signOff, none, () => 0).says, ["Sign off"], "no notes: Sign off");
  // A choice with Approve recommended, two notes on a page attached: the notes, in words, never the recommendation.
  const pick = { attachments: [{ kind: "page", page: "pag_2" }], parts: [rec] };
  const two = R.rowAnswer(pick, none, (p) => (p === "pag_2" ? 2 : 0));
  assert.deepEqual([two.says, two.label, two.parts[0].step.value], [["Send notes (2)"], "Send notes (2)", { kind: "text", text: "" }]);
  const picked = R.rowAnswer(pick, () => ({ picked: ["approve"] }), () => 2);
  assert.deepEqual([picked.says, picked.parts[0].step.value], [["Approve and lock it"], { kind: "chosen", options: ["approve"] }], "picked by the member: sent as picked");
  // Notes made in Review count too, with the page's.
  assert.deepEqual(R.rowAnswer(pick, none, () => 1, (p) => (p === "c" ? 2 : 0)).says, ["Send notes (3)"]);
  // What the ask shows as a whole goes with its first open part only; a pick of several is left as it is.
  const wide = R.rowAnswer({ blocks: [{ kind: "page", page: "pag_4" }], parts: [part("s", "sign_off"), choice("c", { recommended: "approve" })] }, none, (p) => (p === "pag_4" ? 1 : 0));
  assert.deepEqual(wide.says, ["Send notes", "Approve and lock it"], "one note on the ask's page sends back its first part, not every part");
  const pickPart = part("k", "pick", { recommended: "a", spec: { from: ["a", "b"] } });
  assert.deepEqual(R.pickedOf(pickPart, {}, 2), ["a"], "a pick keeps its recommendation");
  // Several parts: each counts its own notes.
  const several = R.rowAnswer({ parts: [part("p", "page", { spec: { page: "pag_3" } }), part("a", "approve", { spec: { action: "Ship it" } })] }, none, (p) => (p === "pag_3" ? 1 : 0));
  assert.deepEqual([several.says, several.label], [["Send notes", "Approve"], "Send 2 answers"]);
});

test("a pinned file's answers: Send notes first, the step forward second, never greyed", async () => {
  const P = await load("asks/askPin");
  const ME = { kind: "member", member: "mem_1" };
  const OTHER = { kind: "thread", thread: "thr_1" };
  const fresh = P.askPinModel({ pin: { is_stale: false }, me: ME });
  assert.deepEqual([fresh.primary, fresh.secondary], [{ label: "Approve", does: "approve" }, { label: "Request changes", does: "request" }]);
  const noted = P.askPinModel({ pin: { is_stale: false }, me: ME, notes: 1 });
  assert.deepEqual([noted.primary, noted.secondary], [{ label: "Send notes", does: "request" }, { label: "Approve", does: "approve" }]);
  const edited = P.askPinModel({ pin: { is_stale: false }, me: ME, edits: 2, notes: 3 });
  assert.deepEqual([edited.primary.label, edited.secondary.label], ["Send notes (3)", "Approve with my edits (2)"]);
  const stale = P.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 1, headSeq: 2, notes: 2 });
  assert.deepEqual([stale.primary.label, stale.secondary], ["Send notes (2)", { label: "Compare rev 1 with rev 2", does: "compare" }]);
  const compared = P.askPinModel({ pin: { is_stale: true, moved_by: OTHER, pinned_state: "committed" }, me: ME, pinnedSeq: 1, headSeq: 2, notes: 2, compared: true });
  assert.deepEqual(compared.secondary, { label: "Approve rev 2", does: "approve" });
  // Approve rev 2, stepped down behind Send notes, still names the revision approved.
  assert.deepEqual(P.carryPlan({ verdict: "yes", lead: { model: compared, head: "rev_2" }, draftIds: ["dnt_1"] }), { edited_revision: "rev_2", attached_note_ids: ["dnt_1"] });
  assert.deepEqual(P.carryPlan({ verdict: "no", lead: { model: compared, head: "rev_2" }, draftIds: ["dnt_1"] }), { attached_note_ids: ["dnt_1"] }, "Send notes approves nothing");
  assert.equal(P.carryPlan({ verdict: "yes", lead: { model: stale, head: "rev_2" }, draftIds: [] }), null, "not compared: nothing approved");
});

test("the screens are wired to the one count", () => {
  const pin = read("asks/AskPin.tsx");
  assert.doesNotMatch(pin, /Request changes with/, "no label written over the model's");
  assert.match(pin, /props\.onNotesCount\?\.\(n\)/);
  assert.match(pin, /modelOf\(l\.pin, pinNotes\(\) \+ Math\.max\(0, props\.extraNotes \?\? 0\)\)/);
  const view = read("asks/AskView.tsx");
  assert.match(view, /const PRIMARY = RQ_PRIMARY;/);
  assert.match(read("asks/reviewQueue.ts"), /export const RQ_PRIMARY = ":is\(\.akb:not\(\.is-req\), \.akp-answers:not\(\.is-req\)\) \.btn\.pri";/, "A presses a pinned file's filled answer too");
  assert.match(view, /querySelector<HTMLButtonElement>\(PRIMARY\)/);
  assert.match(view, /onNotesCount=\{setPinNotes\}/);
  assert.match(view, /stateOf\(props\.id, p, notesFor\(p\)\)/);
  // The signal is made before the memos that read it run (a computation runs at once).
  assert.ok(view.indexOf("createSignal(0, { ownedWrite: true });") < view.indexOf("const qs = createMemo("));
  const bar = read("asks/Questions.tsx");
  assert.match(bar, /const filled = \(\) => \(q\(\)\.notes > 0 \? "no"/);
  const cardSrc = read("asks/AskCard.tsx");
  assert.match(cardSrc, /<Match when=\{notes\(\) > 0 && VERDICT_KINDS\.has\(kind\(\)\)\}>/);
  assert.match(cardSrc, /!sendsNotes\(\) && rec\(\)/, "the card's Choose never picks the recommendation over notes");
  assert.match(cardSrc, /props\.always && \(kind\(\) === "approve" \|\| kind\(\) === "change"\) && !\(notes\(\) > 0\)/, "no Always scope without its Always");
  assert.doesNotMatch(bar, /new Set\(\["approve"/, "one set of yes-or-no kinds, from askReviewNotes");
  assert.match(bar, /const notes = createMemo\(\(\) => props\.notes \?\? 0\)/);
  assert.match(pin, /onCleanup\(\(\) => props\.onNotesCount\?\.\(0\)\)/);
  const rows = read("asks/NeedsYou.tsx");
  assert.match(rows, /revalidatePages\(got\[0\], got\[1\]\)/, "a row reads again the pages older than its ask");
  // The Inbox's rows and an overview's read what they would send from one place (`answerRows.ts`).
  assert.match(rows, /from "\.\/answerRows"/);
  for (const [f, src] of [["answerRows", read("asks/answerRows.ts")], ["AskView", view], ["AskCard", cardSrc]]) {
    assert.match(src, /created_rev \?\? 0\)/, `${f}: notes taken as of when the ask was raised, not its rev`);
    assert.doesNotMatch(src, /openNotesOf\([a-z]+, rev\)/, `${f}: never gated on the ask's rev`);
  }
  assert.match(readFileSync(resolve(SRC, "design/asks-focus.css"), "utf8"), /\.bd \.phn \.akv \.akb\{position:static;margin-bottom:-16px[;}]/, "the phone's bar ends the ask, never docked over it");
  assert.match(read("asks/pageCache.ts"), /if \(!\(\(drawn\.get\(page\) \?\? 0\) > 0\)\) void readPage\(page\)/, "a page no view draws is read at once");
  const cache = read("asks/pageCache.ts");
  assert.match(cache, /if \(kept0 && settled\.has\(kept0\)\) \{/, "the newest version kept from before is read again on opening");
  assert.match(cache, /\(\) => link\(\),/, "and every page drawn, once the line is back");
});

// ---- On the ask's own screen, at 1440 ----

const card = (title) => `[...document.querySelectorAll('.main.akv')].find((v) => v.querySelector('h1')?.textContent.trim() === ${J(title)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const click = (scope, sel, text) => `[...${scope}.querySelectorAll(${J(sel)})].find((b) => b.textContent.trim() === ${J(text)}).click()`;
/** The labels of the answer bar's buttons, the filled one marked: its comment icon (`.akb-cm`, no words) aside. */
const buttons = (scope) => `[...${scope}.querySelectorAll('.akb .acts > button:not(.akb-cm)')].map((b) => (b.classList.contains('pri') ? '*' : '') + b.textContent.trim())`;
const pinButtons = (scope) => `[...${scope}.querySelectorAll('.akpin > .akp-answers > button')].map((b) => (b.classList.contains('pri') ? '*' : '') + b.textContent.trim())`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
};
const PROOFS = [{ what: "The plan's review", version: "v1" }];
const V1 = "# Launch plan\n\nWe ship in the spring, with the whole team.\n\nThe budget is set at the start of the quarter.";

/** A note on the page drawn in `scope`, as the member adds one: Add notes, a paragraph, its words. */
async function notePage(app, scope, words) {
  await app.until(`!!${scope}.querySelector('.pgr .rvpg p, .pgr .pgc p')`, 20_000);
  await app.run(click(`${scope}.querySelector('.pgr-a')`, "button", "Add notes"));
  await app.until(`${scope}.querySelector('.pgr .rvpg')?.classList.contains('on')`);
  // A paragraph clicked opens the note's field; a page still settling (its read landing) may take a second click.
  let open = false;
  for (let i = 0; i < 4 && !open; i++) {
    await app.run(`${scope}.querySelector('.pgr .rvpg p').scrollIntoView({ block: 'center' })`);
    await app.run(`${scope}.querySelector('.pgr .rvpg p').click()`);
    open = await app.until(`!!${scope}.querySelector('.pgr .cmb textarea')`, 4_000).then(() => true, () => false);
  }
  if (!open) {
    const seen = await app.run(`(() => { const r = ${scope}.querySelector('.pgr'); return { on: r?.querySelector('.rvpg')?.className, ps: r?.querySelectorAll('.rvpg p').length, add: [...(r?.querySelectorAll('.pgr-a button') ?? [])].map((b) => b.textContent.trim() + ':' + b.getAttribute('aria-pressed')), cmb: !!document.querySelector('.cmb textarea') }; })()`);
    throw new Error(`no note field opened: ${J(seen)}`);
  }
  await app.run(typeInto(`${scope}.querySelector('.pgr .cmb textarea')`, words));
  await app.run(click(`${scope}.querySelector('.pgr .cmb')`, "button", "Add note"));
}

test("Send notes on the ask's own screen: a sign-off with a page, a choice recommending Approve, a pinned file", { skip: !existsSync(HUB) && "needs target/release/pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, seedDeliverables } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const project = app.world.projects[0];
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const made = cmd(app.hub, "thread.create", { project, title: "Routine run, send notes", origin: { kind: "routine", routine: routine.id } });
    const ran = J(made).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(ran, "the run");
    const go = (ask) => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
    const raise = (args) => {
      cmd(app.hub, "ask.raise", { thread: ran, ...args });
      const a = rows(app.hub, "ask").find((x) => x.title === args.title && x.state === "open");
      assert.ok(a, args.title);
      return a;
    };
    const answerOf = (title) => waitFor(`${title} answered`, () => rows(app.hub, "ask").find((a) => a.title === title)?.parts?.[0]?.answer ?? null);

    // (a) A sign-off with the page on the ask, in a block.
    const SIGN = "Sign off the launch plan with notes";
    const page = J(cmd(app.hub, "page.create", { project, title: "launch-plan-signoff.md", kind: "markdown", content: V1 })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(page, "the page");
    const a = raise({ title: SIGN, context: "The plan, for you to sign off.", blocks: [{ kind: "page", page }], parts: [{ kind: "sign_off", what: "The launch plan", proofs: PROOFS }] });
    await go(a.id);
    const c = card(SIGN);
    await app.until(`!!${c}?.querySelector('.akb')`, 20_000);
    await app.until(`${J(J(["*Sign off", "Not now", "Answer in words"]))} === JSON.stringify(${buttons(c)})`, 15_000);
    await notePage(app, c, "Say which week.");
    // At once: the note added is counted with no read again of the page asked for.
    await app.until(`${J(J(["*Send notes", "Sign off", "Answer in words"]))} === JSON.stringify(${buttons(c)})`, 10_000);
    assert.equal(await app.run(`${c}.querySelector('.akb .akb-next')?.textContent.trim()`), "Your notes go back to be fixed.");
    await app.run(click(`${c}.querySelector('.akb .acts')`, "button", "Send notes"));
    assert.deepEqual((await answerOf(SIGN)).value, { kind: "no" });

    // (b) A choice with "Approve and lock it" recommended, the page attached: a note turns its button into Send notes,
    // and the recommendation is no longer picked for the member.
    const PICK = "Lock the launch plan with notes";
    const page2 = J(cmd(app.hub, "page.create", { project, title: "launch-plan-choice.md", kind: "markdown", content: V1 })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    const b = raise({
      title: PICK,
      context: "Lock it, or send it back.",
      blocks: [{ kind: "page", page: page2 }],
      parts: [{ id: "lock", kind: "choice", question: "Lock it?", recommended: "approve", options: [{ id: "approve", label: "Approve and lock it", consequence: "No more changes." }, { id: "rework", label: "Rework it", consequence: "The agent takes it back." }] }],
    });
    await go(b.id);
    const k = card(PICK);
    await app.until(`!!${k}?.querySelector('.akb')`, 20_000);
    await app.until(`${J(J(["*Approve and lock it"]))} === JSON.stringify(${buttons(k)})`, 15_000);
    assert.equal(await app.run(`${k}.querySelector('.aop-o input[value="approve"]').checked`), true, "recommended, and picked");
    await notePage(app, k, "Name the owner.");
    await app.until(`${J(J(["*Send notes"]))} === JSON.stringify(${buttons(k)})`, 10_000);
    assert.equal(await app.run(`${k}.querySelector('.aop-o input[value="approve"]').checked`), false, "the recommendation is not picked over the notes");
    assert.equal(await app.run(`${k}.querySelector('.akb .akb-next')?.textContent.trim()`), "Your notes go back to be fixed.");
    // Picked by the member, the recommendation itself: that pick again, filled and enabled, and it is what is sent.
    await app.run(`${k}.querySelector('.aop-o input[value="approve"]').click()`);
    await app.until(`${J(J(["*Approve and lock it"]))} === JSON.stringify(${buttons(k)})`, 10_000);
    assert.equal(await app.run(`${k}.querySelector('.akb .btn.pri').disabled`), false);
    await app.run(`${k}.querySelector('.akb .btn.pri').click()`);
    assert.deepEqual((await answerOf(PICK)).value, { kind: "chosen", options: ["approve"] });

    // The same, sent as notes: the comment typed is the answer's words.
    const WORDS = "Send the plan back in words";
    const page3 = J(cmd(app.hub, "page.create", { project, title: "launch-plan-words.md", kind: "markdown", content: V1 })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    const w = raise({ title: WORDS, context: "Lock it, or send it back.", blocks: [{ kind: "page", page: page3 }], parts: [{ id: "lock", kind: "choice", question: "Lock it?", recommended: "approve", options: [{ id: "approve", label: "Approve and lock it", consequence: "No more changes." }, { id: "rework", label: "Rework it", consequence: "The agent takes it back." }] }] });
    await go(w.id);
    const wk = card(WORDS);
    await app.until(`!!${wk}?.querySelector('.akb')`, 20_000);
    await notePage(app, wk, "Shorter.");
    await app.until(`${J(J(["*Send notes"]))} === JSON.stringify(${buttons(wk)})`, 10_000);
    await app.run(typeInto(`${wk}.querySelector('.akb textarea')`, "Tighten the intro."));
    await app.run(`${wk}.querySelector('.akb .btn.pri').click()`);
    assert.deepEqual((await answerOf(WORDS)).value, { kind: "text", text: "Tighten the intro." });

    // (d) A page read on one ask, then changed on the hub (a version added, its note addressed) while the app stayed in
    // front: another ask that shows it reads it again on opening, never the version kept from before.
    const SEEN = "Sign off the plan read before";
    const page4 = J(cmd(app.hub, "page.create", { project, title: "launch-plan-kept.md", kind: "markdown", content: V1 })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    cmd(app.hub, "note.add", { page: page4, kind: "text", body: "Which week?" });
    const d1 = raise({ title: SEEN, context: "The plan, for you to sign off.", blocks: [{ kind: "page", page: page4 }], parts: [{ kind: "sign_off", what: "The launch plan", proofs: PROOFS }] });
    await go(d1.id);
    const s1 = card(SEEN);
    await app.until(`${J(J(["*Send notes", "Sign off", "Answer in words"]))} === JSON.stringify(${buttons(s1)})`, 20_000);
    assert.equal(await app.run(`${s1}.querySelector('.pgr .pgr-b')?.textContent.trim()`), "v1");
    const kept = (await app.run(`__pill.the().page(${J(page4)})`)).notes[0].id;
    cmd(app.hub, "page.add_version", { page: page4, content: V1.replace("in the spring", "in week 3 of April") });
    cmd(app.hub, "note.address", { note: kept, version: 2, how: "Week 3 of April." });
    const AGAIN = "Sign off the plan, again";
    const d2 = raise({ title: AGAIN, context: "The plan again, after the fix.", blocks: [{ kind: "page", page: page4 }], parts: [{ kind: "sign_off", what: "The launch plan", proofs: PROOFS }] });
    await go(d2.id);
    const s2 = card(AGAIN);
    await app.until(`${s2}?.querySelector('.pgr .pgr-b')?.textContent.trim() === 'v2' && (${s2}.querySelector('.pgr .pgc')?.textContent ?? '').includes('week 3 of April')`, 15_000);
    await app.until(`${J(J(["*Sign off", "Not now", "Answer in words"]))} === JSON.stringify(${buttons(s2)})`, 10_000);

    // (e) The same through the Inbox: a page noted on one ask (sent back), changed on the hub since, and another ask
    // that shows it. Its row never prints Send notes from the read kept for the first: it says Sign off, and its tick
    // signs off.
    const page5 = J(cmd(app.hub, "page.create", { project, title: "launch-plan-row.md", kind: "markdown", content: V1 })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    const R1 = "Sign off the plan, first round";
    const r1 = raise({ title: R1, context: "The plan, for you to sign off.", blocks: [{ kind: "page", page: page5 }], parts: [{ kind: "sign_off", what: "The launch plan", proofs: PROOFS }] });
    await go(r1.id);
    const rc1 = card(R1);
    await app.until(`!!${rc1}?.querySelector('.akb')`, 20_000);
    await notePage(app, rc1, "Which week?");
    await app.until(`${J(J(["*Send notes", "Sign off", "Answer in words"]))} === JSON.stringify(${buttons(rc1)})`, 10_000);
    await app.run(click(`${rc1}.querySelector('.akb .acts')`, "button", "Send notes"));
    assert.deepEqual((await answerOf(R1)).value, { kind: "no" });
    const noted = (await app.run(`__pill.the().page(${J(page5)})`)).notes.find((n) => n.state === "open");
    cmd(app.hub, "page.add_version", { page: page5, content: V1.replace("in the spring", "in week 3 of April") });
    cmd(app.hub, "note.address", { note: noted.id, version: 2, how: "Week 3 of April." });
    const R2 = "Sign off the plan, second round";
    const r2 = raise({ title: R2, context: "The plan again, after the fix.", blocks: [{ kind: "page", page: page5 }], parts: [{ kind: "sign_off", what: "The launch plan", proofs: PROOFS }] });
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const li2 = `document.querySelector('.main .ar[data-ask=${J(r2.id)}]')?.closest('li')`;
    await app.until(`(() => { if (!${li2}) { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); } return !!${li2}; })()`, 20_000);
    await app.until(`${li2}.querySelector(':is(.akr-a1 .rt, .akr-ch-w)')?.textContent.trim() === 'Sign off'`, 15_000);
    await sleep(700);
    assert.equal(await app.run(`${li2}.querySelector(':is(.akr-a1 .rt, .akr-ch-w)')?.textContent.trim()`), "Sign off", "never Send notes from the read kept for the first ask");
    await app.run(`(${li2}.scrollIntoView({ block: 'center' }), true)`);
    await sleep(600);
    await app.run(`${li2}.querySelector(':scope > .apr').click()`);
    assert.deepEqual((await answerOf(R2)).value, { kind: "yes" });

    // (c) A pinned file: a draft note of the member's turns its answers into Send notes, Approve second.
    const world = seedDeliverables(app.hub);
    assert.ok(world.ask, "the ask that pins the file");
    const pinTitle = rows(app.hub, "ask").find((x) => x.id === world.ask)?.title;
    await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "needs", ask: ${J(world.ask)} } })`);
    const pc = card(pinTitle);
    await app.until(`${J(J(["*Approve", "Request changes"]))} === JSON.stringify(${pinButtons(pc)})`, 30_000);
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body: "Round the totals.", send: false });
    // Read again as the member comes back to it.
    await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.akn')`, 15_000);
    await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "needs", ask: ${J(world.ask)} } })`);
    await app.until(`${J(J(["*Send notes", "Approve"]))} === JSON.stringify(${pinButtons(pc)})`, 30_000);
    // Expanded: its foot is the same answers, in one line. Send notes may show from the hub's count before the file has
    // loaded; the file's bar draws Expand only once it has.
    const expand = `[...${pc}.querySelectorAll('.akpin section.dlv :is(.dlv-expand, .dlv-btn, .dlv-icon-btn)')].find((x) => x.classList.contains('dlv-expand') || /^expand$/i.test(x.textContent.trim() || x.getAttribute('aria-label') || ''))`;
    await app.until(`!!${expand}`, 30_000);
    await app.run(`(${expand}.click(), true)`);
    await app.until(`[...document.querySelectorAll('.dlv-host-foot .akp-answers .btn.pri')].some((x) => x.textContent.trim() === 'Send notes')`, 20_000);

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});
