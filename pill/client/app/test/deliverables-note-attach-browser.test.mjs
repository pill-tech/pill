// Files and references on a deliverable's notes, and the composer's live waveform dictation on each Notes field, in
// a real headless Chrome, on the page of deliverables-note-attach-harness.mjs (what App.tsx hands the
// surface, the hub's parts stood in for): a file dropped goes up with how far it is, lands as a chip, and the note goes
// with it and no words; one that failed says why, is tried again or taken off; a paste (a screenshot) and a reference
// (from the Attach window, or dragged from the app) the same; a draft's edit opens with what it carries and sends what
// changed; a reply carries its own, waits with them across a remount and sends them; a bridged file has no Attach; an
// older hub's refusal is said in plain words. Spoken: while a field's mic records, the bar has the field (`.vcb-rec`),
// its words, caret and chips kept under it, nothing sent from under it; Escape drops the recording and leaves Notes
// open; the words land at the cursor. The pure parts: deliverables-note-attach.test.mjs.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";

const J = JSON.stringify;
const AGENT = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" };
const ME = { kind: "member", member: "mem_1" };
const T = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const note = (id, over = {}) => ({ id, deliverable: "del_v", revision: "rev_6", selector: { kind: "whole" }, body: "b", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, ...over });
const SENT = note("dnt_sent", { body: "Check this against the ledger.", author: AGENT, batch_state: "sent", sent_at: 1 });
const STORED = [
  { id: "att_img", name: "totals.png", mime: "image/png", size: 48_000 },
  { id: "att_pdf", name: "ledger-q4.pdf", mime: "application/pdf", size: 182_000 },
];
// As the hub resolves them: a task is `task`, a discussion `discussion` (sent back as `item` and `thread`).
const REF = { kind: "task", id: "itm_01ARZ3NDEKTSV4RRFFQ69G5FB1", title: "Reconcile the ledger totals", read_with: ["item_read"] };

describe("deliverable note attachments and waveform dictation, in Chrome", { skip: !process.env.CHROME && "CHROME is not set" }, () => {
  let h;
  let page;
  before(async () => {
    const { harness } = await import("./deliverables-note-attach-harness.mjs");
    h = await harness();
    page = h.page;
  });
  after(async () => {
    await page?.run(`(window.__m?.dispose(), true)`).catch(() => {});
    await h?.close();
  });
  const mount = (o) => page.run(`(window.__m?.dispose(), __t.up.auto = ${o.manual ? "false" : "true"}, __t.up.calls.length = 0, window.__m = __t.mount(${J(o)}), true)`);
  const calls = (name) => page.run(`__m.log.calls.filter((c) => c.name === ${J(name)}).map((c) => c.args)`);
  const type = (sel, value) => page.run(`(() => { const f = __q(${J(sel)}); f.focus(); f.value = ${J(value)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); f.setSelectionRange(f.value.length, f.value.length); return true; })()`);
  const ADD = ".dlv-notes-field";
  const submit = `${ADD} button[type=submit]`;
  /** Waits for `expr`; not in time, says what the page holds (the field's attachments, its send, what was sent). */
  const until = (expr, ms) =>
    page.until(expr, ms).catch(async (e) => {
      const state = await page.run(`({ held: __t.held(), send: __q(${J(submit)}) ? [__q(${J(submit)}).disabled, __text(${J(submit)})] : null, error: __text(".dlv-error"), calls: __m.log.calls.map((c) => c.name), rec: __qa(".vcb-rec").length, value: __q(${J(`${ADD} textarea`)})?.value })`).catch(() => null);
      throw new Error(`${e.message}\n${J(state)}`);
    });

  test("every Notes field has Attach beside its mic; a bridged file has none, its mic still there", async () => {
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [SENT, note("dnt_d1")] });
    await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
    assert.equal(await page.run(`!!__q(${J(`${ADD} .dlv-compose-acts > .dlv-att-clip ~ .vb + button[type=submit]`)})`), true, "Attach, the mic, Add note");
    await page.run(`(__btn("Reply").click(), __q('.dlv-note[data-note="dnt_d1"] .dlv-row-actions .dlv-link').click(), true)`);
    await page.until(`!!__q('.dlv-note[data-note="dnt_sent"] form .dlv-att-clip') && !!__q('.dlv-note[data-note="dnt_d1"] .dlv-att-clip')`);
    assert.equal(await page.run(`__qa(".dlv-att-clip ~ .vb").length`), 3, "the clip beside each mic");
    assert.equal(await page.run(`__qa(".dlv-att-clip").every((b) => b.getAttribute("aria-label") === "Attach files or references")`), true);

    await mount({ placement: "panel", thread: T, notesOpen: true, bridged: true, notes: [SENT] });
    await page.until(`!!__q(${J(`${ADD} [data-mic]`)})`);
    assert.equal(await page.run(`__qa(".dlv-att-clip, .dlv-att").length`), 0, "a bridged file: no Attach");
    const dropped = await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("x.pdf")] }))()`);
    assert.equal(dropped.outlined, false, "nor does it take a drop");
    assert.equal(await page.run(`__t.up.calls.length`), 0);
  });

  test("Attach shows the keyboard's focus as a step from its rest, in every field, Side Panel and Expanded, Dark and Light", async () => {
    const { contrast, paintedButton } = await import("./deliverables-voice-harness.mjs");
    for (const placement of ["panel", "fullpage"]) {
      page = await h.open([]);
      await mount({ placement, side: placement === "panel" ? 420 : undefined, thread: T, notesOpen: true, notes: [SENT, note("dnt_d1")] });
      await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
      await page.run(`(__btn("Reply").click(), __q('.dlv-note[data-note="dnt_d1"] .dlv-row-actions .dlv-link').click(), true)`);
      await page.until(`__qa(".dlv-att-clip").length === 3`);
      for (const mode of ["ink", "paper"]) {
        await page.run(`(document.documentElement.dataset.mode = ${J(mode)}, true)`);
        for (let n = 0; n < 3; n++) {
          const clip = `[...__qa(".dlv-att-clip")][${n}]`;
          await page.run(`(document.activeElement?.blur(), true)`);
          const rest = await page.run(paintedButton(clip));
          assert.equal(await page.run(`(${clip}.focus(), document.activeElement === ${clip})`), true);
          const on = await page.run(paintedButton(clip));
          const at = `${placement}, ${mode}, Attach ${n + 1}: ${J({ rest, on })}`;
          assert.ok(on.seen && on.outline === "none" && on.shadow === "none", `the focus shows, no ring: ${at}`);
          assert.ok(contrast(rest.fill, on.fill) >= 1.1 && on.words >= 4.5, `it steps from its rest, its mark read: ${at}`);
        }
      }
    }
    await page.run(`(document.documentElement.dataset.mode = "ink", true)`);
  });

  test("a file dropped: outlined while dragged, going with how far it is, then a chip; the note goes with no words", async () => {
    await mount({ placement: "panel", thread: T, notesOpen: true, manual: true });
    await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
    const left = await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("x.pdf")], leave: true }))()`);
    assert.deepEqual(left, { outlined: true, after: false }, "outlined over it, a child's enter and leave never flicker it, gone once left");
    const r = await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("ledger-q4.pdf", 182000)] }))()`);
    assert.equal(r.after, false, "the outline goes with the drop");
    await page.until(`__t.up.calls.length === 1 && !!__q(${J(`${ADD} .dlv-att-f[data-state=up]`)})`);
    await page.run(`(__t.up.calls[0].progress(91000), true)`);
    await page.until(`__q(${J(`${ADD} .dlv-att-p`)}).getAttribute("aria-valuenow") === "91000"`);
    assert.match(await page.run(`__text(${J(`${ADD} .dlv-att-f[data-state=up] .dlv-att-s`)})`), /89 KB of 178 KB/);
    assert.equal(await page.run(`__q(${J(submit)}).disabled`), true, "nothing goes while a file is on its way");
    assert.equal(await page.run(`__text(${J(submit)})`), "Uploading…");
    await page.run(`(__t.up.calls[0].ok("att_pdf"), true)`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-f[data-state=done][data-file=att_pdf]`)})`);
    assert.equal(await page.run(`__text(${J(`${ADD} .dlv-att-f[data-state=done] .dlv-att-nm`)})`), "ledger-q4.pdf");
    assert.equal(await page.run(`__text(${J(submit)})`), "Add note");
    assert.equal(await page.run(`__q(${J(submit)}).disabled`), false, "a file alone is enough");
    assert.equal(await page.run(`__q(${J(`${ADD} textarea`)}).value`), "");
    await page.run(`(__q(${J(submit)}).click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_add")`);
    const [add] = await calls("deliverable.note_add");
    assert.equal(add.body, "");
    assert.deepEqual(add.files, ["att_pdf"]);
    assert.equal("refs" in add, false, "no references: none sent");
    assert.equal("stored" in add, false, "never `stored`");
    await page.until(`!__q(${J(`${ADD} .dlv-att`)})`);
  });

  test("a file that failed: why, Try again, Remove; Stop on one going", async () => {
    await mount({ placement: "panel", thread: T, notesOpen: true, manual: true });
    await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
    await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("a.pdf"), __t.textFile("b.pdf")] }))()`);
    await page.until(`__t.up.calls.length === 2`);
    await page.run(`(__t.up.calls[0].fail("The file is too large for this hub"), true)`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-f[data-state=failed]`)})`);
    assert.equal(await page.run(`__text(${J(`${ADD} .dlv-att-f[data-state=failed] .dlv-att-why`)})`), "The file is too large for this hub");
    assert.ok(await page.run(`!!__btn("Try again: a.pdf") && !!__btn("Remove a.pdf")`));
    // Nothing goes without it: the send held, and the field says why.
    await type(`${ADD} textarea`, "With the file");
    await page.until(`__text(${J(`${ADD} .dlv-att-said`)}) === "Retry or remove failed uploads first"`);
    assert.equal(await page.run(`__q(${J(submit)}).disabled`), true, "held while a file failed");
    await page.run(`(__q(${J(ADD)}).requestSubmit(), true)`);
    assert.equal(await page.run(`__m.log.calls.length`), 0, "even a submit by the keys sends nothing");
    await page.run(`(__btn("Try again: a.pdf").click(), true)`);
    await page.until(`__t.up.calls.length === 3 && !__q(${J(`${ADD} .dlv-att-f[data-state=failed]`)})`);
    await page.until(`!__q(${J(`${ADD} .dlv-att-said`)})`, 5000);
    await page.run(`(__t.up.calls[2].ok("att_a"), true)`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-f[data-file=att_a]`)})`);
    // Stop the one still going: it is told, and taken off.
    await page.run(`(__btn("Stop uploading b.pdf").click(), true)`);
    await page.until(`!__q(${J(`${ADD} .dlv-att-f[data-state=up]`)})`);
    assert.equal(await page.run(`__t.up.calls[1].stopped()`), true);
    // A failed one taken off.
    await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("c.pdf")] }))()`);
    await page.until(`__t.up.calls.length === 4`);
    await page.run(`(__t.up.calls[3].fail("Couldn't upload c.pdf"), true)`);
    await page.until(`!!__btn("Remove c.pdf")`);
    await page.run(`(__btn("Remove c.pdf").click(), true)`);
    await page.until(`!__q(${J(`${ADD} .dlv-att-f[data-state=failed]`)})`);
    // The uploaded one taken off too, and the words: the field empty again, its send off.
    await page.run(`(__btn("Remove a.pdf").click(), true)`);
    await page.until(`!__q(${J(`${ADD} .dlv-att`)})`);
    await type(`${ADD} textarea`, "");
    await page.until(`__q(${J(submit)}).disabled`);
  });

  test("a screenshot pasted and references (the Attach window, a drag from the app) go with the words", async () => {
    await mount({ placement: "panel", thread: T, notesOpen: true });
    await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
    await type(`${ADD} textarea`, "See the totals");
    await page.run(`(async () => __t.paste(${J(`${ADD} textarea`)}, [await __t.pngFile("totals.png")]))()`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-f[data-state=done] img.dlv-att-th`)})`, 5000);
    assert.equal(await page.run(`__q(${J(`${ADD} textarea`)}).value`), "See the totals", "the words kept: the paste was a file");
    // The Attach window: a reference picked.
    await page.run(`(__q(${J(`${ADD} .dlv-att-clip`)}).click(), true)`);
    await page.until(`!!document.querySelector(".t-picker")`);
    await page.run(`(document.querySelector('.t-pick[data-id="${"out_01ARZ3NDEKTSV4RRFFQ69G5FB0"}"]').click(), true)`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-ref[data-ref=out_01ARZ3NDEKTSV4RRFFQ69G5FB0]`)})`);
    assert.equal(await page.run(`__text(${J(`${ADD} .dlv-att-ref .dlv-att-nm`)})`), "Close Q4 books");
    // The same reference again: once.
    await page.run(`(__q(${J(`${ADD} .dlv-att-clip`)}).click(), true)`);
    await page.until(`!!document.querySelector(".t-picker")`);
    await page.run(`(document.querySelector('.t-pick[data-id="out_01ARZ3NDEKTSV4RRFFQ69G5FB0"]').click(), true)`);
    assert.equal(await page.run(`__qa(${J(`${ADD} .dlv-att-ref`)}).length`), 1);
    // Dragged from the app: a task.
    const r = await page.run(`(async () => __t.drop(${J(ADD)}, { ref: { kind: "item", id: "itm_drag", title: "Dragged task" } }))()`);
    assert.equal(r.outlined, true);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-ref[data-ref=itm_drag]`)})`);
    // The file's own thread is no reference: said, never taken.
    await page.run(`(async () => __t.drop(${J(ADD)}, { ref: { kind: "thread", id: ${J(T)}, title: "This thread" } }))()`);
    await page.until(`/this file's thread/.test(__text(${J(`${ADD} .dlv-att-said`)}))`);
    // A reference's title opens it.
    await page.run(`(__q(${J(`${ADD} .dlv-att-ref[data-ref=itm_drag] .dlv-att-o`)}).click(), true)`);
    assert.deepEqual(await page.run(`__t.opened.at(-1)`), { kind: "item", id: "itm_drag" });
    await page.run(`(__q(${J(submit)}).click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_add")`);
    const [add] = await calls("deliverable.note_add");
    assert.equal(add.body, "See the totals");
    assert.equal(add.files.length, 1);
    assert.deepEqual(add.refs, [{ kind: "outcome", id: "out_01ARZ3NDEKTSV4RRFFQ69G5FB0" }, { kind: "item", id: "itm_drag" }]);
  });

  test("a draft's edit opens with what it carries; Save sends only what changed, `[]` once the last is taken off", async () => {
    const d = note("dnt_d1", { body: "Tighten the intro", files: ["att_img", "att_pdf"], stored: STORED, refs: [REF] });
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [d] });
    const row = '.dlv-note[data-note="dnt_d1"]';
    await page.until(`!!__q(${J(`${row} .dlv-att-saved`)})`);
    assert.equal(await page.run(`__qa(${J(`${row} .dlv-att-saved .dlv-att-f`)}).length`), 3, "two files and a reference, read back");
    assert.equal(await page.run(`!!__q(${J(`${row} .dlv-att-saved img.dlv-att-th`)})`), true, "a picture shows itself");
    await page.run(`(__q(${J(`${row} .dlv-att-saved .dlv-att-f[data-file=att_pdf] .dlv-att-o`)}).click(), true)`);
    await page.until(`__t.downloads.length > 0`);
    assert.deepEqual(await page.run(`__t.downloads.at(-1)`), { id: "att_pdf", name: "ledger-q4.pdf" });
    await page.run(`(__q(${J(`${row} .dlv-row-actions .dlv-link`)}).click(), true)`);
    await page.until(`!!__q(${J(`${row} .dlv-edit-compose .dlv-att-f[data-file=att_pdf]`)})`);
    assert.equal(await page.run(`__qa(${J(`${row} .dlv-edit-compose .dlv-att-f`)}).length`), 3, "the draft's own, in its edit");
    await page.run(`(__btn("Remove ledger-q4.pdf").click(), true)`);
    await page.until(`!__q(${J(`${row} .dlv-edit-compose .dlv-att-f[data-file=att_pdf]`)})`);
    await page.run(`(__btn("Save").click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_update")`);
    assert.deepEqual(await calls("deliverable.note_update"), [{ note: "dnt_d1", body: "Tighten the intro", files: ["att_img"] }], "refs unchanged: left out");

    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [d] });
    await page.until(`!!__q(${J(`${row} .dlv-row-actions .dlv-link`)})`);
    await page.run(`(__q(${J(`${row} .dlv-row-actions .dlv-link`)}).click(), true)`);
    await page.until(`!!__q(${J(`${row} .dlv-edit-compose .dlv-att-f`)})`);
    for (const name of ["totals.png", "ledger-q4.pdf", "Reconcile the ledger totals"]) await page.run(`(__btn(${J(`Remove ${name}`)}).click(), true)`);
    await page.until(`!__q(${J(`${row} .dlv-edit-compose .dlv-att`)})`);
    await page.run(`(__btn("Save").click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_update")`);
    assert.deepEqual(await calls("deliverable.note_update"), [{ note: "dnt_d1", body: "Tighten the intro", files: [], refs: [] }]);
  });

  test("a Save that answers after Notes was drawn again never takes the attachments off the same draft's edit opened since", async () => {
    const d = note("dnt_d1", { body: "Tighten the intro", files: ["att_img", "att_pdf"], stored: STORED, refs: [REF] });
    const row = '.dlv-note[data-note="dnt_d1"]';
    // The hub slow to answer: Notes drawn again (the file moved) while the Save is on its way.
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [d], slow: 300 });
    await page.until(`!!__q(${J(`${row} .dlv-row-actions .dlv-link`)})`);
    await page.run(`(__q(${J(`${row} .dlv-row-actions .dlv-link`)}).click(), true)`);
    await page.until(`__qa(${J(`${row} .dlv-edit-compose .dlv-att-f`)}).length === 3`);
    await page.run(`(__btn("Save").click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_update")`);
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [d] });
    await page.until(`!!__q(${J(`${row} .dlv-row-actions .dlv-link`)})`);
    await page.run(`(__q(${J(`${row} .dlv-row-actions .dlv-link`)}).click(), true)`);
    await page.until(`__qa(${J(`${row} .dlv-edit-compose .dlv-att-f`)}).length === 3`);
    // The first Save answers now: the edit opened since keeps what it carries.
    await new Promise((r) => setTimeout(r, 450));
    assert.equal(await page.run(`__qa(${J(`${row} .dlv-edit-compose .dlv-att-f`)}).length`), 3, "the edit's attachments kept");
    assert.deepEqual(await page.run(`(({ held }) => [held.files.length, held.refs.length])(__t.held("edit:dnt_d1"))`), [2, 1], "its slot still held");
  });

  test("a draft's references the hub resolved as `task` and `discussion`, one more added: Save sends `item` and `thread` (P2-3)", async () => {
    const d = note("dnt_k", { body: "Tie these together", refs: [REF, { kind: "discussion", id: "thr_disc", title: "Ledger chat", read_with: [] }] });
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [d] });
    const row = '.dlv-note[data-note="dnt_k"]';
    await page.until(`!!__q(${J(`${row} .dlv-row-actions .dlv-link`)})`);
    await page.run(`(__q(${J(`${row} .dlv-row-actions .dlv-link`)}).click(), true)`);
    await page.until(`__qa(${J(`${row} .dlv-edit-compose .dlv-att-ref`)}).length === 2`);
    await page.run(`(async () => __t.drop(${J(`${row} .dlv-edit-compose`)}, { ref: { kind: "outcome", id: "out_k", title: "Close Q4 books" } }))()`);
    await page.until(`__qa(${J(`${row} .dlv-edit-compose .dlv-att-ref`)}).length === 3`);
    await page.run(`(__btn("Save").click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_update")`);
    assert.deepEqual(await calls("deliverable.note_update"), [{ note: "dnt_k", body: "Tie these together", refs: [{ kind: "item", id: REF.id }, { kind: "thread", id: "thr_disc" }, { kind: "outcome", id: "out_k" }] }]);
  });

  test("a reply carries its own files and references, waits with them across a remount, and sends them with no words", async () => {
    await page.run(`(__t.clearReplies("del_v"), true)`);
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [SENT] });
    await page.until(`!!__btn("Reply")`);
    await page.run(`(__btn("Reply").click(), true)`);
    const form = '.dlv-note[data-note="dnt_sent"] form';
    await page.until(`!!__q(${J(`${form} .dlv-att-clip`)})`);
    await page.run(`(async () => __t.drop(${J(form)}, { files: [await __t.pngFile("fixed.png")] }))()`);
    await page.until(`!!__q(${J(`${form} .dlv-att-f[data-state=done]`)})`, 5000);
    await page.run(`(async () => __t.drop(${J(form)}, { ref: { kind: "outcome", id: "out_r", title: "Close Q4 books" } }))()`);
    await page.until(`!!__q(${J(`${form} .dlv-att-ref`)})`);
    assert.equal(await page.run(`!!__q(${J(`${ADD} .dlv-att`)})`), false, "taken by the reply's field alone, never Add note's too");
    assert.equal(await page.run(`__q(${J(`${form} button[type=submit]`)}).disabled`), false);
    await page.run(`(__q(${J(`${form} button[type=submit]`)}).click(), true)`);
    // It waits inside the card it answers (#36396), with what it carries read back under it.
    const waiting = '.dlv-note[data-note="dnt_sent"] [data-reply="waiting"]';
    await page.until(`!!__q(${J(`${waiting} .dlv-att-saved`)})`);
    assert.equal(await page.run(`!!__q(${J(`${waiting} .dlv-reply > span:not(.dlv-note-by)`)})`), false, "no words: no empty line");
    assert.equal(await page.run(`__qa(${J(`${waiting} .dlv-att-saved .dlv-att-f`)}).length`), 2);
    // Moved (the surface drawn again): the reply and what it carries still wait.
    await mount({ placement: "fullpage", thread: T, notesOpen: true, notes: [SENT] });
    await page.until(`!!__q(${J(`${waiting} .dlv-att-saved`)})`);
    // Edited again: its field opens with them.
    await page.run(`(__btn("Edit", ${J(waiting)}).click(), true)`);
    await page.until(`__qa(${J(`${form} .dlv-att-f`)}).length === 2`);
    await page.run(`(__q(${J(`${form} button[type=submit]`)}).click(), true)`);
    await page.until(`!!__q(${J(`${waiting} .dlv-att-saved`)})`);
    // Sent with the batch, in its `replies` (#36396): one event, one wake, and what it carries goes with it.
    await page.run(`(__q(".dlv-tray-foot .dlv-btn.is-primary").click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_send_batch")`);
    const [b] = await calls("deliverable.note_send_batch");
    assert.equal(b.replies.length, 1);
    const [u] = b.replies;
    assert.equal(u.note, "dnt_sent");
    assert.equal(u.body, "");
    assert.equal(u.files.length, 1);
    assert.deepEqual(u.refs, [{ kind: "outcome", id: "out_r" }]);
    assert.ok(!("stored" in u) && !("reopen" in u));
    assert.deepEqual(await calls("deliverable.note_update"), [], "never on its own beside the batch");
    await page.until(`__t.queuedReplies("del_v").size === 0`);
  });

  test("sent notes and replies read back what they carried, with no empty line where there were no words", async () => {
    const sent = note("dnt_s", { body: "", author: ME, batch_state: "sent", sent_at: 1, files: ["att_img"], stored: [STORED[0]], refs: [REF], replies: [{ author: AGENT, body: "Matched.", at: 2, files: ["att_pdf"], stored: [STORED[1]] }, { author: ME, body: "Thanks", at: 3, voice: true }] });
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [sent] });
    const row = '.dlv-note[data-note="dnt_s"]';
    await page.until(`!!__q(${J(`${row} > .dlv-att-saved`)})`);
    assert.equal(await page.run(`!!__q(${J(`${row} > .dlv-note-body`)})`), false);
    assert.equal(await page.run(`__qa(${J(`${row} > .dlv-att-saved .dlv-att-f`)}).length`), 2);
    assert.equal(await page.run(`__qa(${J(`${row} .dlv-reply .dlv-att-saved .dlv-att-f`)}).length`), 1);
    await page.run(`(__q(${J(`${row} > .dlv-att-saved .dlv-att-ref .dlv-att-o`)}).click(), true)`);
    assert.deepEqual(await page.run(`__t.opened.at(-1)`), { kind: "item", id: REF.id }, "a reference opens what it names");
  });

  test("an older hub that refuses attachments: said in plain words, the note and its file kept", async () => {
    await mount({ placement: "panel", thread: T, notesOpen: true, oldHub: true });
    await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
    await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("a.pdf")] }))()`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-f[data-state=done]`)})`, 5000);
    await page.run(`(__q(${J(submit)}).click(), true)`);
    await until(`/can't take attachments on notes yet/.test(__text(".dlv-error"))`);
    assert.equal(await page.run(`!!__q(${J(`${ADD} .dlv-att-f[data-state=done]`)})`), true, "never dropped");
  });

  test("spoken: the bar has the field while its mic records, the words and chips kept; Escape drops it, Notes stays; the words land", async () => {
    await mount({ placement: "panel", thread: T, notesOpen: true, notes: [SENT, note("dnt_d1", { body: "Tighten the intro" })] });
    await page.until(`!!__q(${J(`${ADD} [data-mic]`)})`);
    await type(`${ADD} textarea`, "Check the totals");
    await page.run(`(async () => __t.drop(${J(ADD)}, { files: [__t.textFile("a.pdf")] }))()`);
    await page.until(`!!__q(${J(`${ADD} .dlv-att-f[data-state=done]`)})`, 5000);
    await page.run(`(() => { const f = __q(${J(`${ADD} textarea`)}); f.focus(); f.setSelectionRange(5, 5); return true; })()`);
    const before = await page.run(`__q(${J(ADD)}).getBoundingClientRect().height`);
    const mic = await page.run(`__q(${J(`${ADD} [data-mic]`)}).dataset.mic`);
    assert.equal(await page.run(`__t.stage("recording", ${J(mic)}, { since: Date.now() - 3000 })`), true);
    await page.until(`__q(${J(ADD)}).classList.contains("vcb-rec") && !!__q(${J(`${ADD} > .dlv-compose-box > .vcb`)})`);
    assert.equal(await page.run(`__q(${J(ADD)}).dataset.voicePhase`), "recording");
    const facts = await page.run(`(() => { const f = __q(${J(ADD)}); const t = f.querySelector("textarea"); const shown = (e) => getComputedStyle(e).display !== "none"; const bar = f.querySelector(".vcb"); return { field: shown(t), acts: shown(f.querySelector(".dlv-compose-acts")), chips: shown(f.querySelector(".dlv-att")), at: shown(f.querySelector(".dlv-compose-at")), bar: shown(bar) && getComputedStyle(bar).visibility === "visible", barH: bar.getBoundingClientRect().height, value: t.value, chip: !!f.querySelector(".dlv-att-f[data-state=done]"), h: f.getBoundingClientRect().height, sub: f.querySelector("button[type=submit]").disabled }; })()`);
    assert.deepEqual({ field: facts.field, acts: facts.acts, chips: facts.chips, at: facts.at, bar: facts.bar }, { field: false, acts: false, chips: false, at: true, bar: true }, "the bar has the row; what the note is on stays; the rest folded away, still mounted");
    assert.equal(facts.value, "Check the totals", "the words kept");
    assert.equal(facts.chip, true, "the chips kept");
    assert.ok(facts.barH >= 58 && facts.h <= before + 1, `one even row, never a taller field (${before} → ${facts.h}, bar ${facts.barH})`);
    assert.equal(facts.sub, true, "nothing sent from under it");
    // Escape: the recording's, never Notes' or the surface's.
    await page.run(`((document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })), true)`);
    await page.until(`!__q(${J(ADD)}).classList.contains("vcb-rec")`);
    assert.equal(await page.run(`!!__q(".dlv-notes") && __q(".t-probe").dataset.notesOpen === "true"`), true, "Notes still open");
    assert.equal(await page.run(`__q(${J(`${ADD} textarea`)}).value`), "Check the totals");
    // Again, and the words written down: at the cursor, the focus back in the field.
    await page.run(`(() => { const f = __q(${J(`${ADD} textarea`)}); f.focus(); f.setSelectionRange(5, 5); return true; })()`);
    await page.run(`__t.stage("recording", ${J(mic)})`);
    await page.until(`__q(${J(ADD)}).classList.contains("vcb-rec")`);
    await page.run(`(__t.stage(null, ${J(mic)}, { text: "again" }), true)`);
    await page.until(`!__q(${J(ADD)}).classList.contains("vcb-rec")`);
    assert.equal(await page.run(`__q(${J(`${ADD} textarea`)}).value`), "Check again the totals");
    await page.until(`document.activeElement === __q(${J(`${ADD} textarea`)})`);
    await page.run(`(__q(${J(submit)}).click(), true)`);
    await until(`__m.log.calls.some((c) => c.name === "deliverable.note_add")`);
    const [add] = await calls("deliverable.note_add");
    assert.deepEqual({ body: add.body, voice: add.voice, files: add.files.length }, { body: "Check again the totals", voice: true, files: 1 });

    // A reply's field and a draft's edit take the bar the same way.
    await page.run(`(__btn("Reply").click(), __q('.dlv-note[data-note="dnt_d1"] .dlv-row-actions .dlv-link').click(), true)`);
    for (const scope of ['.dlv-note[data-note="dnt_sent"] form', '.dlv-note[data-note="dnt_d1"] .dlv-edit-compose']) {
      await page.until(`!!__q(${J(`${scope} [data-mic]`)})`);
      const id = await page.run(`__q(${J(`${scope} [data-mic]`)}).dataset.mic`);
      await page.run(`__t.stage("recording", ${J(id)})`);
      await page.until(`__q(${J(scope)}).classList.contains("vcb-rec") && !!__q(${J(`${scope} > .vcb`)})`);
      assert.equal(await page.run(`__qa(".vcb-rec").length`), 1, `${scope}: one recording, one bar`);
      await page.run(`(__t.cancel(), true)`);
      await page.until(`!__q(${J(scope)}).classList.contains("vcb-rec")`);
    }
  });

  test("a finger's Attach, chips and bar: 44px on a tablet and a phone; chips two to a line on a phone, nothing past the edge", async () => {
    const { COARSE_FLAGS } = await import("./deliverables-note-attach-harness.mjs");
    page = await h.open(COARSE_FLAGS);
    const box = (sel) => page.run(`(() => { const r = __q(${J(sel)}).getBoundingClientRect(); return { l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) }; })()`);
    for (const d of [
      { name: "tablet", width: 834, height: 1194, touch: true, mobile: false, placement: "fullpage" },
      { name: "phone", width: 390, height: 844, touch: true, mobile: true, placement: "mobile" },
    ]) {
      await page.emulate(d);
      await mount({ placement: d.placement, thread: T, notesOpen: true });
      await page.until(`!!__q(${J(`${ADD} .dlv-att-clip`)})`);
      // Notes at rest first: as a sheet it rises for a third of a second, and boxes read one call apart would each be at another height.
      await page.until(`!document.getAnimations().some((a) => a.playState === "running" && a.effect?.getComputedTiming().endTime !== Infinity && a.effect?.target?.closest?.(".dlv-notes"))`, 5000);
      await page.run(`(async () => __t.drop(${J(ADD)}, { files: [await __t.pngFile("totals-q4-final.png"), __t.textFile("ledger-q4-reconciliation.pdf")], ref: null }))()`);
      await page.run(`(async () => __t.drop(${J(ADD)}, { ref: { kind: "outcome", id: "out_1", title: "Close Q4 books" } }))()`);
      await page.until(`__qa(${J(`${ADD} .dlv-att-f[data-state=done], ${ADD} .dlv-att-ref`)}).length === 3`, 5000);
      // Measured one box at a time, so only once a phone's sheet has risen and stands still.
      await page.run(`(async () => { const at = () => { const r = __q(${J(ADD)}).getBoundingClientRect(); return r.top + "/" + r.height; }; for (let was = "", same = 0, n = 0; same < 5 && n < 300; n++) { await new Promise((r) => requestAnimationFrame(r)); const now = at(); same = now === was ? same + 1 : 0; was = now; } return true; })()`);
      const clip = await box(`${ADD} .dlv-att-clip`);
      assert.ok(clip.w >= 44 && clip.h >= 44, `${d.name}: Attach is ${clip.w}×${clip.h}`);
      for (const x of await page.run(`__qa(${J(`${ADD} .dlv-att-x`)}).map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })`)) assert.ok(x[0] >= 44 && x[1] >= 44, `${d.name}: Remove is ${x}`);
      const field = await box(ADD);
      for (const c of await page.run(`__qa(${J(`${ADD} .dlv-att-f`)}).map((c) => { const r = c.getBoundingClientRect(); return { l: r.left, r: r.right, t: Math.round(r.top) }; })`)) assert.ok(c.l >= field.l - 0.5 && c.r <= field.r + 0.5, `${d.name}: a chip inside the field (${J(c)} in ${J(field)})`);
      if (d.name === "phone") {
        const rows = await page.run(`(() => { const m = new Map(); for (const c of __qa(${J(`${ADD} .dlv-att-f`)})) { const t = Math.round(c.getBoundingClientRect().top); m.set(t, (m.get(t) ?? 0) + 1); } return [...m.values()]; })()`);
        assert.ok(rows.every((n) => n <= 2), `phone: at most two chips to a line (${J(rows)})`);
      }
      if (d.name === "phone") {
        // #49152's one capsule: the words, then Attach, the mic and Add note on its row; the chips a line of their own
        // under them, inside it.
        const words = await box(`${ADD} textarea`);
        const acts = await box(`${ADD} .dlv-compose-acts`);
        const add = await box(submit);
        const capsule = await box(`${ADD} .dlv-compose-box`);
        assert.ok(acts.t < words.b && words.r <= acts.l + 0.5, `phone: the buttons beside the words (${J(acts)} / ${J(words)})`);
        const chipTop = await page.run(`Math.min(...__qa(${J(`${ADD} .dlv-att-f`)}).map((c) => c.getBoundingClientRect().top))`);
        assert.ok(chipTop >= Math.max(words.b, acts.b) - 0.5 && (await box(`${ADD} .dlv-att`)).b <= capsule.b + 0.5, `phone: the chips under them, inside the capsule (${chipTop} / ${J(capsule)})`);
        assert.ok(add.h >= 44 && add.w > clip.w, `phone: Add note a finger's pill (${J(add)})`);
        assert.ok(clip.r <= (await box(`${ADD} [data-mic] > button:last-child`)).l + 0.5 && (await box(`${ADD} [data-mic] > button:last-child`)).r <= add.l + 0.5, "phone: Attach, the mic, Add note in that order");
      }
      // Chips never overlap one another or the buttons.
      const overlap = await page.run(`(() => { const els = [...__qa(${J(`${ADD} .dlv-att-f`)}), __q(${J(`${ADD} .dlv-compose-acts`)}), __q(${J(`${ADD} textarea`)})]; const rs = els.map((e) => e.getBoundingClientRect()); for (let i = 0; i < rs.length; i++) for (let j = i + 1; j < rs.length; j++) { const a = rs[i], b = rs[j]; if (a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5) return [els[i].className, els[j].className]; } return null; })()`);
      assert.equal(overlap, null, `${d.name}: nothing overlaps`);
      assert.equal(await page.run(`document.documentElement.scrollWidth <= innerWidth && __m.el.scrollWidth <= __m.el.clientWidth`), true, `${d.name}: nothing past the screen`);
      // Recording: the bar a finger's height, the field's place kept.
      const before = await box(ADD);
      const mic = await page.run(`__q(${J(`${ADD} [data-mic]`)}).dataset.mic`);
      await page.run(`__t.stage("recording", ${J(mic)})`);
      await page.until(`!!__q(${J(`${ADD} > .dlv-compose-box > .vcb`)})`);
      const bar = await box(`${ADD} > .dlv-compose-box > .vcb`);
      assert.ok(bar.h >= 58 && bar.l >= before.l - 0.5 && bar.r <= before.r + 0.5 && (await box(ADD)).h <= before.h + 1, `${d.name}: the bar ${J(bar)} in the field's row ${J(before)}`);
      for (const b of await page.run(`[...__q(${J(`${ADD} > .dlv-compose-box > .vcb`)}).querySelectorAll("button")].map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })`)) assert.ok(b[0] >= 44 && b[1] >= 44, `${d.name}: a bar button is ${b}`);
      // The bar alone has the field's row, as on a desktop: the words, the chips and the buttons fold away (the phone's
      // own row of buttons too: never a second timer and stop under the bar); what the note is on stays.
      const shown = await page.run(`(() => { const f = __q(${J(ADD)}); const on = (sel) => getComputedStyle(f.querySelector(sel)).display !== "none"; return { field: on("textarea"), acts: on(".dlv-compose-acts"), chips: on(".dlv-att"), at: on(".dlv-compose-at"), bar: on(":scope > .dlv-compose-box > .vcb") }; })()`);
      assert.deepEqual(shown, { field: false, acts: false, chips: false, at: true, bar: true }, `${d.name}: only the bar and what the note is on while recording`);
      await page.run(`(__t.cancel(), true)`);
    }
  });
});
