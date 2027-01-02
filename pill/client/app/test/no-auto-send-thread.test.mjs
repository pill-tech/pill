// Never an auto-sent thread (waves/active #20239): every way of starting a thread for the member (Notice Focus, a
// deliverable's own Start thread, Files, Create a plugin with an agent) opens a new thread's composer carrying a brief
// (`discussBrief`, the `BriefHeader`, "Not sent") where they read what goes, add their own words, pick the model and
// press Start. The explicit user composers are the only places in the app that make a thread (`thread.create`): the
// thread composer, and the Menu Bar Quick Capture (`#/tray`), which sends only the member's own typed words on their
// Enter or Send. What waits on a deliverable (draft notes, queued replies) goes to the new thread only once Start made it.
//
// The pure parts are compiled and run (the briefs, the draft seed, the carry, the line under a brief), the wiring is
// read from its source, and Notice Focus is driven end to end in the app against a real hub.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/.*$/gm, "$1").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const J = JSON.stringify;
/** An id as the hub writes one (`del_…`, `rev_…`, `ntc_…`, `nod_…`): never in what the member reads. */
const RAW_ID = /\b[a-z]{3}_[0-9A-HJKMNP-TV-Z]{26}\b|\b(?:del|rev|ntc|nod|thr|note?)_[A-Za-z0-9]+\b/;

const DRAFTS_STUB = {
  "../drafts":
    'const __drafts = (globalThis.__pillDrafts ??= new Map()); const draftOf = (k) => __drafts.get(k) ?? ""; const keepDraft = (k, w) => void (w.trim() ? __drafts.set(k, w) : __drafts.delete(k)); const newDraftKey = (p) => `new:${p ?? "home"}`; const __said = (globalThis.__pillDictated ??= new Set()); const keepDictated = (k, on) => void (on ? __said.add(k) : __said.delete(k));',

  "./hubBridge":
    "const sendDeliverableCommand = (name, args) => (globalThis.__pillSent.push([name, args]), globalThis.__pillRefuse === name ? Promise.reject(new Error('refused')) : Promise.resolve({})); const listNotes = async (_id, a) => ({ notes: [{ id: a.note }], more: false });",
};
globalThis.__pillSent = [];
const [briefs, brief, carry, replies] = await loadMany(["deliverables/threadBrief", "thread/brief", "deliverables/carry", "deliverables/replyQueue"], DRAFTS_STUB);
const drafts = globalThis.__pillDrafts;
const dictated = globalThis.__pillDictated ?? new Set();

// ------------------------------------------------------------------------------------------------ the one maker

/** Every source file of the app, as a path under src/. */
function sources(dir = SRC) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...sources(p));
    else if (/\.(ts|tsx)$/.test(name)) out.push(relative(SRC, p).replaceAll("\\", "/"));
  }
  return out;
}

/** The explicit user composers: the only places a thread is made, each only on the member's own Start/Send. */
const COMPOSERS = ["thread/Composer.tsx", "tray/TrayPopover.tsx"];

describe("the explicit user composers are the only makers of a thread", () => {
  const all = sources();
  test("`thread.create` is sent from thread/Composer.tsx and tray/TrayPopover.tsx alone", () => {
    assert.ok(all.length > 100, `the app's sources found (${all.length})`);
    const makers = all.filter((f) => /["'`]thread\.create["'`]/.test(code(read(f)))).sort();
    assert.deepEqual(makers, [...COMPOSERS].sort());
  });
  test("startThreadAbout is gone", () => {
    assert.deepEqual(all.filter((f) => read(f).includes("startThreadAbout")), []);
  });
});

describe("Quick Capture (tray/TrayPopover.tsx) never sends a thread on its own", () => {
  const src = code(read("tray/TrayPopover.tsx"));
  /** The first `re` (ending on its opening `{`) at or after `from`, up to its matching close brace. */
  const block = (re, from = 0, what = String(re)) => {
    const m = new RegExp(re.source, "g");
    m.lastIndex = from;
    const hit = m.exec(src);
    assert.ok(hit && hit[0].endsWith("{"), `${what} found`);
    let depth = 0;
    for (let i = hit.index + hit[0].length - 1; i < src.length; i++) {
      if (src[i] === "{") depth++;
      else if (src[i] === "}" && --depth === 0) return { start: hit.index, end: i + 1, text: src.slice(hit.index, i + 1) };
    }
    assert.fail(`${what} closes`);
  };
  /** The body of `const <name> = … => {`. */
  const body = (name) => block(new RegExp(`const ${name} = (?:async )?\\([^)]*\\) => \\{`), 0, name);
  const capture = body("capture");
  const onKey = body("onComposerKey");
  /** onComposerKey's Enter branch: `if (e.key === "Enter" && !e.shiftKey …) {`, whose `…` may call (`!isImeComposing(e)`). */
  const onEnter = block(/if \(e\.key === "Enter" && !e\.shiftKey(?:[^(){}]|\([^(){}]*\))*\) \{/, onKey.start, "the Enter branch");

  test("`thread.create` is sent once, inside capture()", () => {
    const at = [...src.matchAll(/["'`]thread\.create["'`]/g)].map((m) => m.index);
    assert.equal(at.length, 1, "one thread.create");
    assert.ok(at[0] > capture.start && at[0] < capture.end, "inside capture()");
  });

  test("capture() sends only the member's own non-empty words", () => {
    assert.match(capture.text, /const words = text\(\)\.trim\(\);/);
    assert.match(capture.text, /if \(!words \|\| busy\(\)\) return;/);
    const guard = capture.text.search(/if \(!words \|\| busy\(\)\) return;/);
    assert.ok(guard < capture.text.search(/["'`]thread\.create["'`]/), "the guard comes before the send");
  });

  test("capture() runs only on the member's Enter or Send, never on mount or an effect", () => {
    // Every mention of `capture` (the placeholder's "Ask or capture…" aside): defined, Enter, Send. A bare reference
    // (`queueMicrotask(capture)`, `createEffect(text, capture)`, `capture?.()`, an alias) would be a fourth.
    const refs = [...src.matchAll(/\bcapture\b(?!…)/g)].map((m) => m.index);
    assert.equal(refs.length, 3, `capture: defined, and run from Enter and Send alone (${refs.length})`);
    const calls = [...src.matchAll(/\bcapture\(\)/g)].map((m) => m.index);
    assert.equal(calls.length, 2, `capture() called (${calls.length})`);
    assert.ok(onEnter.end <= onKey.end, "the Enter branch is onComposerKey's own");
    const inKey = calls.filter((i) => i > onEnter.start && i < onEnter.end);
    assert.equal(inKey.length, 1, "once, inside onComposerKey's Enter branch");
    const sends = [...src.matchAll(/<button\b[^>]*?onClick=\{\(\) => void capture\(\)\}[^>]*>/g)];
    assert.equal(sends.length, 1, "one Send button runs capture()");
    assert.match(sends[0][0], /disabled=\{!text\(\)\.trim\(\)/, "Send is disabled while the words are empty");
    const onSend = sends[0].index + sends[0][0].indexOf("capture()");
    assert.deepEqual(calls.filter((i) => !inKey.includes(i) && i !== onSend), [], "no other caller of capture()");
    assert.match(src, /onKeyDown=\{onComposerKey\}/, "the key handler is the field's own");
    assert.equal([...src.matchAll(/\bonComposerKey\b/g)].length, 2, "onComposerKey: defined, and bound to the field alone");
  });
});

// ------------------------------------------------------------------------------------------------- the briefs

describe("deliverableBrief", () => {
  const sel = { kind: "cells", sheet_name: "Budget", range: "b2:c9" };
  const b = briefs.deliverableBrief({
    project: "prj_01JD000000000000000000000A",
    deliverable: "del_01JD000000000000000000000B",
    name: "Q4 budget.xlsx",
    revision: { id: "rev_01JD000000000000000000000C", seq: 2 },
    notice: { id: "ntc_01JD000000000000000000000D", title: "The Q4 budget is final" },
    source: { node: "nod_01JD000000000000000000000E", path: "/work/Q4 budget.xlsx" },
    selection: sel,
    draftIds: ["dnt_01JD000000000000000000000F", "dnt_01JD000000000000000000000G"],
    queuedReplies: 1,
  });

  test("named as the member knows it, scannable facts, Not sent", () => {
    assert.equal(b.kind, "Deliverable");
    assert.equal(b.subject, "Q4 budget.xlsx");
    assert.equal(b.title, "Q4 budget.xlsx");
    assert.equal(b.project, "prj_01JD000000000000000000000A");
    assert.deepEqual(b.facts, [
      ["Deliverable", "Q4 budget.xlsx"],
      ["Revision", "Rev 2"],
      ["Notice", "The Q4 budget is final"],
      ["Selection", "Budget!B2:C9"],
      ["Notes", "2 drafts · 1 reply"],
    ]);
    assert.match(b.instruction, /^Read the deliverable "Q4 budget\.xlsx" at rev 2, starting at Budget!B2:C9, then do what I ask\./);
    assert.match(b.instruction, /My notes on it come to this thread as it starts/);
  });

  test("zero raw ids in what is drawn; every id in what goes unseen", () => {
    for (const [k, v] of b.facts) assert.doesNotMatch(`${k} ${v}`, RAW_ID, `${k}: ${v}`);
    assert.doesNotMatch(b.instruction, RAW_ID);
    assert.doesNotMatch(b.prompt ?? "", RAW_ID);
    for (const id of ["del_01JD000000000000000000000B", "rev_01JD000000000000000000000C", "ntc_01JD000000000000000000000D", "nod_01JD000000000000000000000E", "/work/Q4 budget.xlsx", '"range":"b2:c9"']) assert.ok(b.context.includes(id), id);
    assert.equal(b.contextNote, null, "no line saying a spec goes with it");
    assert.equal(brief.briefContextLine(b), null);
  });

  test("carries what waits, only when something does", () => {
    assert.deepEqual(b.deliverableCarry, { deliverable: "del_01JD000000000000000000000B", draftIds: ["dnt_01JD000000000000000000000F", "dnt_01JD000000000000000000000G"], hasQueuedReplies: true });
    const bare = briefs.deliverableBrief({ project: null, deliverable: "del_1", name: "Plan.md" });
    assert.equal(bare.deliverableCarry, undefined);
    assert.deepEqual(bare.facts, [["Deliverable", "Plan.md"]]);
    assert.equal(bare.instruction, 'Read the deliverable "Plan.md", then do what I ask.');
    const replyOnly = briefs.deliverableBrief({ project: null, deliverable: "del_1", name: "Plan.md", queuedReplies: 2, draftIds: [] });
    assert.deepEqual(replyOnly.deliverableCarry, { deliverable: "del_1", hasQueuedReplies: true });
    assert.deepEqual(replyOnly.facts.at(-1), ["Notes", "2 replies"]);
    assert.doesNotMatch(replyOnly.instruction, /My notes/, "replies alone: no notes come to the thread to read");
    // A page or an attachment opened as a deliverable is named as what it is, in what goes unseen.
    assert.match(briefs.deliverableBrief({ project: null, deliverable: "pag_1", name: "Plan", refLabel: "Page" }).context, /^- Page: pag_1$/m);
    assert.match(briefs.deliverableBrief({ project: null, deliverable: "att_1", name: "a.png", refLabel: "Attachment" }).context, /^- Attachment: att_1$/m);
    assert.match(bare.context, /^- Deliverable: del_1$/m);
    // The heading names the deliverable tools only for a deliverable.
    assert.match(bare.context, /^References for the deliverable tools:\n/);
    assert.match(briefs.deliverableBrief({ project: null, deliverable: "pag_1", name: "Plan", refLabel: "Page" }).context, /^References:\n/);
    assert.match(briefs.deliverableBrief({ project: null, deliverable: "att_1", name: "a.png", refLabel: "Attachment" }).context, /^References:\n/);
    // The whole file picked says nothing a name does not.
    assert.equal(briefs.deliverableBrief({ project: null, deliverable: "del_1", name: "a", selection: { kind: "whole" } }).facts.length, 1);
  });

  test("withBrief: the member's words first, then the brief and what goes unseen", () => {
    const sent = brief.withBrief("Tighten the summary.", b);
    assert.ok(sent.startsWith("Tighten the summary.\n\nBrief: Deliverable, Q4 budget.xlsx\n"), sent);
    assert.ok(sent.includes("del_01JD000000000000000000000B"), "the agent gets the ids");
    // Started, the thread folds the brief under the words: never the ids, the path or the selector meant for the agent.
    const split = brief.splitBrief(sent);
    assert.equal(split.words, "Tighten the summary.");
    assert.equal(split.head, "Deliverable, Q4 budget.xlsx");
    assert.doesNotMatch(split.body, RAW_ID, split.body);
    assert.doesNotMatch(split.body, /\/work\/|"range"|References/, split.body);
  });
});

describe("fileBrief", () => {
  test("a file, its machine when there are several, the part picked; ids unseen", () => {
    const b = briefs.fileBrief({ name: "Shot list.txt", path: "/home/me/Film/Shot list.txt", node: "nod_01JD000000000000000000000E", machine: "Studio Mac", selection: { kind: "code", start_line: 3, end_line: 9 } });
    assert.equal(b.kind, "File");
    assert.equal(b.subject, "Shot list.txt");
    assert.equal(b.title, "Shot list.txt");
    assert.equal(b.project, null);
    assert.equal(b.facts[0][0], "File");
    assert.deepEqual(b.facts.slice(0, 2), [["File", "Shot list.txt"], ["Machine", "Studio Mac"]]);
    assert.equal(b.facts[2][0], "Selection");
    assert.match(b.instruction, /^Read "Shot list\.txt" on Studio Mac, starting at .+, then do what I ask\.$/);
    assert.doesNotMatch(b.instruction, /\/home\/|`/, "the path goes unseen, never in the brief drawn");
    assert.match(b.context, /^- Path: \/home\/me\/Film\/Shot list\.txt$/m);
    for (const [k, v] of b.facts) assert.doesNotMatch(`${k} ${v}`, RAW_ID);
    assert.doesNotMatch(b.instruction, RAW_ID);
    assert.ok(b.context.includes("nod_01JD000000000000000000000E"));
    assert.equal(b.contextNote, null);
    assert.equal(b.deliverableCarry, undefined);
    const one = briefs.fileBrief({ name: "a.csv", path: "/a.csv" });
    assert.deepEqual(one.facts, [["File", "a.csv"]]);
    assert.equal(one.instruction, 'Read "a.csv", then do what I ask.');
  });
});

describe("seedNewDraft", () => {
  test("the words typed go into the new thread's draft, after what it held, once", () => {
    drafts.clear();
    briefs.seedNewDraft(null, "   ");
    assert.equal(drafts.size, 0, "nothing typed: the draft is left alone");
    briefs.seedNewDraft(null, " Check the totals. ");
    assert.equal(drafts.get("new:home"), "Check the totals.");
    briefs.seedNewDraft(null, "Check the totals.");
    assert.equal(drafts.get("new:home"), "Check the totals.", "never doubled");
    drafts.set("new:prj_1", "Something of my own\n");
    briefs.seedNewDraft("prj_1", "And this.");
    assert.equal(drafts.get("new:prj_1"), "Something of my own\n\nAnd this.", "never clobbered");
    assert.equal(drafts.get("new:home"), "Check the totals.", "another place's draft untouched");
    // A short word inside a longer one is not already there: only a paragraph of its own is.
    drafts.set("new:prj_2", "Use the prefix table.");
    briefs.seedNewDraft("prj_2", "fix");
    assert.equal(drafts.get("new:prj_2"), "Use the prefix table.\n\nfix");
    briefs.seedNewDraft("prj_2", "fix");
    assert.equal(drafts.get("new:prj_2"), "Use the prefix table.\n\nfix");
    assert.equal(dictated.size, 0, "typed words mark nothing");
  });

  test("spoken words (signed by the steer) go in unsigned, and the draft keeps the dictated mark", async () => {
    const { DICTATION_SIGNATURE: SIG } = await import("./ts.mjs").then((m) => m.load("dictation/signature"));
    drafts.clear();
    dictated.clear();
    briefs.seedNewDraft("prj_3", `About this file\n\n${SIG}`);
    assert.equal(drafts.get("new:prj_3"), "About this file", "the words alone, never the signature");
    assert.equal(dictated.has("new:prj_3"), true, "the composer signs them when the thread is started");
    briefs.seedNewDraft("prj_3", `About this file\n\n${SIG}`);
    assert.equal(drafts.get("new:prj_3"), "About this file", "a second press: never doubled");
    briefs.seedNewDraft("prj_3", "Typed after");
    assert.equal(dictated.has("new:prj_3"), true, "typed words never take the mark off what was spoken");
    briefs.seedNewDraft("prj_4", SIG);
    assert.equal(drafts.has("new:prj_4"), false, "a signature alone seeds nothing");
    assert.equal(dictated.has("new:prj_4"), false);
  });
});

describe("the line under a brief", () => {
  test("a spec says so; references say nothing; no context, no line", () => {
    assert.equal(brief.briefContextLine({ context: "# Protocol" }), "The full spec and its checks go with it.");
    assert.equal(brief.briefContextLine({ context: "# Protocol", contextNote: "The check goes with it." }), "The check goes with it.");
    assert.equal(brief.briefContextLine({ context: "refs", contextNote: null }), null);
    assert.equal(brief.briefContextLine({}), null);
    assert.equal(brief.briefContextLine({ context: "  " }), null);
    const header = code(read("thread/BriefHeader.tsx"));
    assert.match(header, /<Show when=\{briefContextLine\(props\.brief\)\}>\{\(line\) => <p class="brx">\{line\(\)\}<\/p>\}<\/Show>/);
    assert.doesNotMatch(header, /The full spec and its checks go with it/);
  });
});

describe("flushDeliverableCarry", () => {
  test("the drafts and the replies as ONE batch to the new thread: one wake there, none per reply (#36396 P2-3)", async () => {
    globalThis.__pillSent = [];
    replies.queueReply("del_1", "dnt_a", "Yes, round them.");
    await Promise.resolve();
    const n = await carry.flushDeliverableCarry({ deliverable: "del_1", draftIds: ["dnt_x", "dnt_y"], hasQueuedReplies: true }, "thr_new");
    assert.deepEqual(n, { sent: 3, failed: 0 });
    assert.deepEqual(globalThis.__pillSent, [
      ["deliverable.note_send_batch", { deliverable: "del_1", notes: ["dnt_x", "dnt_y"], thread: "thr_new", replies: [{ note: "dnt_a", body: "Yes, round them." }] }],
    ]);
    await Promise.resolve();
    assert.equal(replies.queuedReplies("del_1").size, 0, "a reply leaves the queue once the batch is taken");
    globalThis.__pillSent = [];
    assert.deepEqual(await carry.flushDeliverableCarry({ deliverable: "del_1" }, "thr_new"), { sent: 0, failed: 0 });
    assert.deepEqual(globalThis.__pillSent, [], "nothing waits: nothing sent");
  });
  test("a refused batch: what failed is counted, and stays on the file (the replies queued for the next send)", async () => {
    globalThis.__pillSent = [];
    globalThis.__pillRefuse = "deliverable.note_send_batch";
    replies.queueReply("del_2", "dnt_b", "Done.");
    await Promise.resolve();
    try {
      const r = await carry.flushDeliverableCarry({ deliverable: "del_2", draftIds: ["dnt_gone"], hasQueuedReplies: true }, "thr_new");
      assert.deepEqual(r, { sent: 0, failed: 2 });
      assert.deepEqual(globalThis.__pillSent.map(([name]) => name), ["deliverable.note_send_batch"]);
      await Promise.resolve();
      assert.equal(replies.queuedReplies("del_2").size, 1, "never lost, never posted on its own");
    } finally {
      globalThis.__pillRefuse = null;
      replies.clearReplies("del_2");
    }
    // The composer says so in plain words, never silently.
    const c = code(read("thread/Composer.tsx"));
    assert.match(c, /\.then\(\(r\) => void \(r\.failed && toast\(notesNotSent\(\)\)\)\)/);
    assert.match(c, /const notesNotSent = \(\) => "Notes not sent\. They're still on the file\.";/);
  });
});

// ------------------------------------------------------------------------------------------------- the wiring

describe("every Start thread opens the composer, nothing sent", () => {
  test("Notice Focus: a brief with what waits, at once once the file is read; before, what waits is read first, never dropped", () => {
    const v = code(read("asks/NoticeView.tsx"));
    const start = v.slice(v.indexOf("const startThread = "), v.indexOf("const actions = "));
    assert.match(start, /^const startThread = \(\) => \{/, "never async itself: a read file opens the brief at once");
    assert.match(start, /const p = focus\(\);[\s\S]*?const id = p\.deliverable;\s*const l = loadedOf\(id\);/, "the pin names the file before it is read");
    // Several files in the column: one brief about all of them, nothing read first.
    assert.match(start, /if \(!p\) \{\s*const all = pins\(\) \?\? \[\];\s*if \(all\.length > 1\) openFilesBrief\(all\);\s*return;\s*\}/);
    assert.match(start, /if \(l\) return openBrief\(id, l\);/, "read: at once, nothing awaited");
    // Pressed before the file told what it holds (`itm_01MA5Y69P3ECQ5G36ZP61WA1YW`): the drafts, edits and revisions
    // read from the hub, one read at a time, the brief opened only while Notice Focus is still this notice.
    assert.match(start, /if \(starting\(\)\) return;\s*setStarting\(true\);/);
    // `itm_01MA6PWSN5KW9E1S3N1RWZ67M7` M1: Start is pressable again whatever the read did, a throw while mapping too.
    assert.match(start, /void readStartCarried\(id\)\s*\.then\(\(f\) => \{\s*if \(alive && props\.id === at\) openBrief\(id, loadedOf\(id\) \?\? f\);\s*\}\)\s*\.finally\(\(\) => void \(alive && setStarting\(false\)\)\);/);
    assert.match(v, /function readStartCarried\(id: string\): Promise<StartCarried \| null> \{\s*return readStartFacts\(id\)\s*\.then\([^;]*\)\s*\.catch\(\(\) => null\);/);
    // M4: the outer flag is `alive`, never shadowed by the foot's `here`.
    assert.match(v, /let alive = true;\s*onCleanup\(\(\) => void \(alive = false\)\);/);
    assert.doesNotMatch(v, /let here\b/);
    const r = code(read("deliverables/readStartFacts.ts"));
    // Every draft, a page at a time past one page (DL-2C follow-up R1).
    assert.match(r, /listAllNotes\(id, \{ batch_state: "draft", limit: OWN_DRAFTS_MOST \}\)/);
    assert.match(r, /\)\s*\.then\(\(\[detail, revs, ns\]\)[\s\S]*?\}\)\s*(\/\/[^\n]*\s*)*\.catch\(\(\) => null\);/, "M1: a throw while mapping is null too");
    assert.doesNotMatch(r, /,\s*\(\) => null,?\s*\)/, "never `.then(map, () => null)`");
    assert.match(r, /return Promise\.race\(\[read, late\]\)/, "a read that never answers opens the brief without it");
    const open = v.slice(v.indexOf("const openBrief = "), v.indexOf("const startThread = "));
    assert.match(open, /discussBrief\(\s*deliverableBrief\(\{/);
    assert.match(open, /const seq = revision \? l\?\.revisions\.find\(\(r\) => r\.id === revision\)\?\.seq : undefined;/);
    assert.doesNotMatch(v, /startThreadAbout|note_send_batch|flushReplies\(|"thread\.(create|send)"|Started a thread|setBusy/);
    // M2: busy while what waits is read (up to `START_READ_MS`): a press there does nothing, and says so. Nor while the
    // notice's files are still read or their read failed (`pinPending`): there is no file to name yet.
    assert.match(v, /<button type="button" class="btn" aria-busy=\{starting\(\) \? "true" : undefined\} disabled=\{starting\(\) \|\| pinPending\(\)\} onClick=\{startThread\}>/);
  });

  test("a deliverable's own Start thread: the brief, the words in the draft, null so nothing is flushed early", () => {
    const v = code(read("deliverables/DeliverableView.tsx"));
    const start = v.slice(v.indexOf("const startThread = "), v.indexOf("const upgrade = "));
    assert.match(start, /\(text: string, about: DeliverableSelector \| null, opts\?: StartThreadOptions\): Promise<ThreadId \| null>/);
    assert.match(start, /t\.kind === "node"\s*\? fileBrief\(\{ project, name: r\.name, path: t\.path, node: t\.node, selection: about \}\)/);
    assert.match(start, /const draftIds = drafts\.map\(\(d\) => d\.id\);/);
    assert.match(start, /: deliverableBrief\(\{[\s\S]*selection: about,[\s\S]*draftIds,/);
    assert.match(start, /seedNewDraft\(project, text\);\s*discussBrief\(b\);\s*return Promise\.resolve\(null\);/);
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /onStartThread\?: \(text: string, about: DeliverableSelector \| null, opts\?: StartThreadOptions\) => Promise<ThreadId \| null> \| void;/);
    // The words and the part picked go as they are; a host that opens the composer gives null and nothing is sent.
    assert.match(s, /const made = await props\.onStartThread\(text, about, \{ withEdits: !keepEdits \}\);\s*if \(!made\) return;/);
    assert.doesNotMatch(s, /About \$\{describeSelector\(about\)\}: \$\{text\}`[^;]*onStartThread/);
  });

  test("Files: always the file's brief, never a thread made or a path pasted into the draft", () => {
    const f = code(read("files/Files.tsx"));
    const start = f.slice(f.indexOf("const startThread = "), f.indexOf("const copyPath = "));
    assert.match(start, /fileBrief\(\{ project: null, name: s\.name, path: s\.path, node: s\.node, machine: many\(\) \? nameOfNode\(s\.node\) \|\| null : null, selection: about \}\)/);
    assert.match(start, /if \(text\.trim\(\)\) seedNewDraft\(null, text\);/);
    assert.match(start, /queueMicrotask\(\(\) => discussBrief\(b\)\);/, "the reader's close steps first: nothing left inert");
    assert.doesNotMatch(start, /keepDraft|`\\`/);
    assert.match(f, /onStartThread=\{\(text, about\) => \(startThread\(s, text, about\), Promise\.resolve\(null\)\)\}/);
    assert.doesNotMatch(f, /startThreadAbout|"thread\.(create|send)"/);
  });

  test("Create a plugin with an agent: the brief with the service, Open in a new thread", () => {
    const l = code(read("assistant/Lines.tsx"));
    const page = l.slice(l.indexOf("function channelPluginBrief("), l.indexOf("function Routine("));
    assert.match(page, /facts: \[\["Service", named\]\]/);
    assert.match(page, /instruction: `The service: \$\{named\}\\n\\n\$\{base\.instruction\}`/);
    assert.match(page, /discussBrief\(channelPluginBrief\(answer\(\)\)\);/);
    assert.match(page, /<span>Open in a new thread<\/span>/);
    assert.doesNotMatch(page, /send\(|withBrief|Start thread/);
  });

  test("the composer: what waits goes only once Start made the thread and it took the message, at most once", () => {
    const c = code(read("thread/Composer.tsx"));
    assert.match(c, /const carry = b\?\.deliverableCarry \?\? null;\s*let carriedOver = false;\s*const flushCarry = \(\) => \{\s*if \(!carry \|\| carriedOver\) return;\s*carriedOver = true;/);
    assert.match(c, /import\("\.\.\/deliverables\/carry"\)\s*\.then\(\(m\) => m\.flushDeliverableCarry\(carry, id\)\)/);
    // Three calls only: after the first message was taken (and the thread made), after a message with attachments was
    // (waited for), and after one opened at once with attachments was (UI Perf Wave E).
    assert.equal(c.match(/flushCarry\(\)/g)?.length, 3, "flushed from three places only");
    assert.match(c, /if \(s\.ok\) return void created\.answer\.then\(\(c\) => void \(c\.ok && flushCarry\(\)\), \(\) => \{\}\);/);
    assert.match(c, /a\.ok \? void created\.answer\.then\(\(c\) => void \(c\.ok && flushCarry\(\)\), \(\) => \{\}\) : refused\(/);
    assert.match(c, /if \(s\.ok\) \{\s*setWhySent\(""\);\s*flushCarry\(\);\s*return landed\(\);/);
    // Only in the new-thread branch, where `b` is the brief carried.
    assert.ok(c.indexOf("const flushCarry") > c.indexOf('const created = p.send("thread.create"'));
  });

  test("a started thread draws its first message without what goes unseen, and an edit sends that on untouched", () => {
    const t = code(read("thread/Thread.tsx"));
    // Only a member's own in-app message is cut (`mayCarryBrief`, #39137 N3): any other is drawn whole.
    assert.match(t, /const meBriefable = \(\) => \{\s*const turn = t\(\);\s*return turn\.kind === "me" && mayCarryBrief\(turn\);\s*\};\s*const meCut = \(\) => \(meBriefable\(\) \? stripBriefContext\(meText\(\)\) : \{ shown: meText\(\), tail: "" \}\);\s*const meShown = \(\) => meCut\(\)\.shown;/);
    assert.match(t, /<EditableMessage[\s\S]*?text=\{meShown\(\)\}\s*hiddenTail=\{meCut\(\)\.tail\}/);
    assert.match(t, /fallback=\{<Said text=\{meShown\(\)\}/, "the plain fallback (before the brief folds) draws the cut words");
    assert.doesNotMatch(t, /<Said text=\{meText\(\)\}/);
    const v = code(read("thread/Versions.tsx"));
    assert.match(v, /hiddenTail\?: string;/);
    assert.match(v, /setDraft\(words\(\)\.text\);/, "the edit's field opens with the drawn words only");
    assert.match(v, /const signed = resigned\(props\.allowPastes !== false \? editToSend\(text, props\.text\) : text, words\(\)\.dictated\);\s*const a = await send\("thread\.edit", \{ thread: props\.thread, message: props\.seq, text: props\.hiddenTail \? `\$\{signed\}\$\{props\.hiddenTail\}` : signed, version: props\.version \}\)/);
    assert.match(code(read("thread/brief.ts")), /export function splitBrief\(full: string\): \{ words: string; own: string; head: string; body: string \} \| null \{\s*const \{ text, block: attached \} = splitAttached\(stripBriefContext\(full\)\.shown\);/);
    // The bubble drawn as sent, before the hub's copy takes its place, is cut the same way.
    // (A new thread's first message sent with what it carries draws `shown`, its chips over the words: UI Perf Wave E.)
    assert.match(t, /const text = p\(\)\.shown \?\? p\(\)\.text;\s*const aid = attachedAsk\(\);\s*return aid \? stripAskContext\(text, aid\) : text;/);
    // ... where the message it stands for may carry a brief (#44299 P1-2): a channel's or another sender's is drawn whole.
    assert.match(t, /fallback=\{\s*<Said\s+text=\{pBriefable\(\) \? stripBriefContext\(raw\(\)\)\.shown : raw\(\)\}/);
  });

  test("a queued briefed message: its row, title, menu and edit never show what goes unseen, and its edit sends that on", () => {
    const c = code(read("thread/Composer.tsx"));
    // Every preview of a queued row (its words, title, labels, the phone's menu) is read through `plain`, which cuts first.
    // ... unless it may carry no brief (`mayCarryBrief`, #39137 N3): a channel's or another sender's, read whole. Nor is a
    // `pill-attached` block read in one that may carry none (`mayCarryAttached`, #39885).
    // (and, after them, whether its words may carry inline chips or the dictation signature: #44299 N2/N3).
    assert.match(c, /function plain\(full: string, allowBrief = true, allowAttached = true, allowInline = true, allowDictated = true\): string \{\s*const text = allowBrief \? stripBriefContext\(full\)\.shown : full;\s*const a = allowAttached \? readAttached\(text\) : null;/);
    assert.match(c, /function dictatedText\(text: string, allowBrief = true, allowAttached = true, allowDictated = true\): boolean \{\s*if \(!allowDictated\) return false;\s*const shown = allowBrief \? stripBriefContext\(text\)\.shown : text;/);
    assert.doesNotMatch(c, /title=\{str\(m\(\)\.text\)\}|>\s*\{str\(m\(\)\.text\)\}\s*</, "no row draws its raw text");
    // Edited: the field opens with the cut words; the hub gets them with what went unseen, as it was queued.
    // One that may carry no signature (`mayCarryDictated`, #44299 M2) keeps it as its words, never dictated.
    assert.match(c, /const shownText = mayCarryBrief\(m\) \? stripBriefContext\(str\(m\.text\)\)\.shown : str\(m\.text\);\s*const read = mayCarryDictated\(m\) \? queuedParts\(shownText\) : \{ words: shownText, dictated: false, tail: "" \};\s*editPastes = mayCarryInline\(m\);\s*const chips = editPastes \? sentPastesAsTokens\(`\$\{read\.words\}\$\{read\.tail\}`\) : \{ text: `\$\{read\.words\}\$\{read\.tail\}`, pastes: \[\] \};\s*const words = holdSentPastes\(chips\.text, chips\.pastes, true\);\s*editBriefed = !!read\.tail;/);
    // Read before its brief, a dictated edit is signed again there (`resigned`), never after the brief.
    assert.match(c, /const signed = editing\(\) && editBriefed \? resigned\(marked, spoken\) : signedIf\(marked, spoken\);/);
    assert.match(c, /function dictatedText\(text: string, allowBrief = true, allowAttached = true, allowDictated = true\): boolean \{\s*if \(!allowDictated\) return false;\s*const shown = allowBrief \? stripBriefContext\(text\)\.shown : text;\s*return queuedParts\(\(allowAttached \? readAttached\(shown\)\?\.words : undefined\) \?\? shown\)\.dictated;/);
    assert.match(c, /const q = \(\(props\.row\?\.queued as Row\[\] \| undefined\) \?\? \[\]\)\.find\(\(q\) => str\(q\.id\) === was\);\s*const tail = q && mayCarryBrief\(q\) \? stripBriefContext\(str\(q\.text\)\)\.tail : "";\s*send(?:Said)?\("thread\.queued_edit", \{ thread: props\.thread, message: was, text: plainViewChips\(plainNoticeChips\(`\$\{words\}\$\{tail\}`\)\)/);
  });

  test("the bridge keeps only the steer of a thread that exists", () => {
    const h = code(read("deliverables/hubBridge.ts"));
    assert.doesNotMatch(h, /startThreadAbout|"thread\.create"/);
    assert.match(h, /export async function sendToThread\(thread: ThreadId, text: string\)/);
  });
});

// --------------------------------------------------------------------------- Notice Focus, end to end on a hub

const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive = !!process.env.CHROME && (() => {
  try {
    return statSync(HUB).isFile();
  } catch {
    return false;
  }
})();

test("Notice Focus: Start thread opens the brief, makes nothing; Start makes the thread and sends the draft notes to it", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const app = await openApp({ listen: true, signal: t.signal });
  try {
    const world = seedDeliverables(app.hub);
    assert.ok(world.notice, "the notice that delivers the file");
    const name = hubRead(app.hub, "deliverables.get", { deliverable: world.deliverable }).deliverable.name;
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body: "Round the totals.", send: false });
    const notes = () => hubRead(app.hub, "deliverables.notes", { deliverable: world.deliverable }).notes;
    const draft = notes().find((n) => n.body === "Round the totals.");
    assert.equal(draft?.batch_state, "draft", J(draft));
    // Threads about the file only: the demo's own routines and helpers make threads of their own meanwhile.
    const threads = () => rows(app.hub, "thread").filter((t) => t.title === name && t.id !== world.thread).length;
    const before = threads();
    // A notice its thread posted: Start new thread beside the tray's send back to that thread, which is never pressed here.
    const START = `[...document.querySelectorAll('.akn-actions button')].find((b) => /^Start (new )?thread/.test(b.textContent.trim()))`;

    // Pressed before the file is read (`itm_01MA5Y69P3ECQ5G36ZP61WA1YW`): its bytes' reads are held, so the file never
    // tells Notice Focus what waits on it, while the hub's reads of the deliverable go on. Start still carries the draft
    // and numbers the revision.
    await app.run(`(() => {
      const e = __pill.the();
      if (!e.__heldRead) {
        e.__heldRead = e.read;
        e.read = function (n, a) {
          if (globalThis.__holdBytes && (n === "files.stream_ticket" || n === "attachment.file")) return new Promise((ok, no) => globalThis.__heldReads.push(() => e.__heldRead.call(e, n, a).then(ok, no)));
          return e.__heldRead.call(e, n, a);
        };
      }
      globalThis.__heldReads = [];
      globalThis.__holdBytes = true;
      return true;
    })()`);
    await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "needs", notice: ${J(world.notice)} } })`);
    await app.until(`${START}?.textContent.trim() === 'Start new thread' && globalThis.__heldReads.length > 0`, 30_000);
    const DISMISS = `[...document.querySelectorAll('.akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')`;
    assert.equal(await app.run(`${DISMISS}.classList.contains('pri')`), true, "the file has not told what waits on it yet");
    await app.run(`${START}.click()`);
    await app.until(`location.hash.endsWith('/new') && document.querySelector('.brc .brk')?.textContent === 'Deliverable' && document.querySelector('.brc .brn')?.textContent === 'Not sent'`, 15_000);
    assert.equal(await app.run(`document.querySelector('.brc h2')?.textContent`), name);
    const carried = await app.run(`__pill.briefs.get()`);
    assert.deepEqual(carried.deliverableCarry, { deliverable: world.deliverable, draftIds: [draft.id] }, J(carried));
    assert.ok(carried.facts.some(([k, v]) => k === "Revision" && /^Rev \d+$/.test(v)), J(carried.facts));
    await app.run(`(globalThis.__holdBytes = false, globalThis.__heldReads.splice(0).forEach((go) => go()), true)`);
    // Opened: the facts and the instruction, no ids, and no line saying a spec goes with it.
    await app.run(`document.querySelector('.brc .brt').click()`);
    await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'true'`);
    const drawn = await app.run(`document.querySelector('.brc').textContent`);
    assert.doesNotMatch(drawn, RAW_ID, drawn);
    assert.ok(await app.run(`[...document.querySelectorAll('.brc dt')].map((d) => d.textContent).join(',')`).then((t) => /Deliverable/.test(t) && /Notes/.test(t)));
    assert.equal(await app.run(`!!document.querySelector('.brc .brx')`), false);
    await sleep(1000);
    assert.equal(threads(), before, "no thread made before Start");
    assert.equal(notes().find((n) => n.id === draft.id)?.batch_state, "draft", "no note sent before Start");

    // Removed, then left: nothing made, nothing sent.
    await app.run(`document.querySelector('.brc [aria-label="Remove the brief"]').click()`);
    await app.until(`!document.querySelector('.brc')`);
    await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "needs", notice: ${J(world.notice)} } })`);
    await app.until(`${START}?.textContent.trim() === 'Start new thread'`, 30_000);
    await sleep(500);
    assert.equal(threads(), before);
    assert.equal(notes().find((n) => n.id === draft.id)?.batch_state, "draft");

    // Pressed once the file is read (the draft known here: Dismiss steps back beside the tray's send): the same carry.
    await app.until(`${DISMISS}?.classList.contains('pri') === false`, 30_000);
    // Start: the thread is made with the member's words, and the draft note goes to it.
    await app.run(`${START}.click()`);
    await app.until(`document.querySelector('.brc .brk')?.textContent === 'Deliverable'`, 15_000);
    const read = await app.run(`__pill.briefs.get()`);
    assert.deepEqual(read.deliverableCarry, { deliverable: world.deliverable, draftIds: [draft.id] }, J(read));
    assert.deepEqual(read.facts, carried.facts, "the same brief before the file is read as after");
    await app.run(`(() => { const t = document.querySelector('#msg'); (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'Tighten the summary.') : (t.value = 'Tighten the summary.')); t.dispatchEvent(new Event('input', { bubbles: true })); (document.querySelector('.comp .snd-start') ?? document.querySelector('.comp .snd')).click(); return true; })()`);
    await app.until(`location.hash.includes('/t/')`, 15_000);
    // On landing, before the brief folds (its turn not known yet, or the row still the device's guess), the message is
    // drawn as written: never the mark, an id or the references meant for the agent.
    await app.until(`!!document.querySelector('.th .me')`, 15_000);
    for (let i = 0; i < 20; i++) {
      const drawn = await app.run(`[...document.querySelectorAll('.th .me')].map((m) => m.textContent).join('\\n')`);
      assert.doesNotMatch(drawn, /pill:brief-context|References for/, drawn);
      assert.doesNotMatch(drawn, RAW_ID, drawn);
      if (await app.run(`!!document.querySelector('.th .me ul.brs-c')`)) break;
      await sleep(100);
    }
    const made = async () => {
      for (let i = 0; i < 150; i++) {
        const t = rows(app.hub, "thread").find((x) => x.title === name && x.id !== world.thread);
        if (t) return t;
        await sleep(100);
      }
      return null;
    };
    const fresh = await made();
    assert.ok(fresh, "the thread made on Start");
    assert.equal(fresh.project ?? null, world.project ?? null);
    let sent = null;
    for (let i = 0; i < 150 && !sent; i++) {
      const n = notes().find((x) => x.id === draft.id);
      if (n?.batch_state === "sent") sent = n;
      else await sleep(100);
    }
    assert.ok(sent, "the draft note sent once Start made the thread");
    assert.equal(sent.thread, fresh.id, "to the new thread, never the one that made the file");
    await app.until(`!!document.querySelector('.th')?.textContent.includes('Tighten the summary.')`, 15_000);
    // A Deliverable brief is drawn as a chip to the deliverable under the words (#38280), never the folded
    // boilerplate: named as the member knows it, never an id, a path or JSON meant for the agent.
    await app.until(`!!document.querySelector('.th .me ul.brs-c button.acb')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.th .me ul.brs-c .acw').textContent`), name);
    assert.equal(await app.run(`document.querySelector('.th .me ul.brs-c button.acb').getAttribute('aria-label')`), `Open deliverable ${name}`);
    assert.equal(await app.run(`document.querySelectorAll('.th .me details.brs').length`), 0, "no folded brief beside the chip");
    const bubble = await app.run(`document.querySelector('.th .me').textContent`);
    assert.doesNotMatch(bubble, RAW_ID, bubble);
    assert.doesNotMatch(bubble, /Read the deliverable|References|brief-context|"kind"/, bubble);
    // Edit: the field holds the words and the brief as drawn, never what goes unseen; Cancel leaves the message as it was.
    const edit = `document.querySelector('.th .me .me-edit')`;
    if (await app.until(`!!${edit}`, 10_000).then(() => true, () => false)) {
      await app.run(`${edit}.click()`);
      await app.until(`!!document.querySelector('.th .me .me-ed-t')`, 5_000);
      const field = await app.run(`document.querySelector('.th .me .me-ed-t').value`);
      assert.match(field, /Tighten the summary\./);
      assert.doesNotMatch(field, /pill:brief-context|References for/, field);
      assert.doesNotMatch(field, RAW_ID, field);
      await app.run(`[...document.querySelectorAll('.th .me .me-ed-a button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
      await app.until(`!document.querySelector('.th .me .me-ed-t') && !!document.querySelector('.th .me ul.brs-c')`, 5_000);
    } else console.log("note: the first message was not editable here (a turn still running): the edit field was not opened");
    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

test("Notice Focus from a thread: Send updates to thread sends the draft notes to that thread, once, and makes none", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, hubRead, seedDeliverables } = await import("./deliverables-seed.mjs");
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const app = await openApp({ listen: true, signal: t.signal });
  try {
    const world = seedDeliverables(app.hub);
    assert.ok(world.notice && world.thread, "a notice the file's thread posted");
    cmd(app.hub, "deliverable.note_add", { deliverable: world.deliverable, revision: world.head, selector: { kind: "whole" }, body: "Send this back.", send: false });
    const notes = () => hubRead(app.hub, "deliverables.notes", { deliverable: world.deliverable }).notes;
    const draft = notes().find((n) => n.body === "Send this back.");
    assert.equal(draft?.batch_state, "draft", J(draft));
    // Threads about the file only: the demo's own routines and helpers make threads of their own meanwhile.
    const name = hubRead(app.hub, "deliverables.get", { deliverable: world.deliverable }).deliverable.name;
    const threads = () => rows(app.hub, "thread").filter((t) => t.title === name && t.id !== world.thread).length;
    const threadsBefore = threads();
    const SEND = `document.querySelector('.akpin .dlv-tray-foot button[aria-label="Send updates to thread"]')`;

    await app.run(`__pill.go({ project: ${J(world.project)}, screen: { kind: "needs", notice: ${J(world.notice)} } })`);
    await app.until(`!!${SEND}`, 30_000);
    // One primary while something waits: the tray's send; Dismiss steps back beside it.
    assert.equal(await app.run(`document.querySelectorAll('.akn-focus button[aria-label="Send updates to thread"]').length`), 1);
    assert.equal(await app.run(`[...document.querySelectorAll('.akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')?.classList.contains('pri')`), false);
    await sleep(500);
    assert.equal(notes().find((n) => n.id === draft.id)?.batch_state, "draft", "nothing sent before the press");

    await app.run(`${SEND}.click()`);
    let sent = null;
    for (let i = 0; i < 150 && !sent; i++) {
      const n = notes().find((x) => x.id === draft.id);
      if (n?.batch_state === "sent") sent = n;
      else await sleep(100);
    }
    assert.ok(sent, "the draft sent on the press");
    assert.equal(sent.thread, world.thread, "to the thread that posted the notice");
    await app.until(`!${SEND}`, 15_000);
    await app.until(`[...document.querySelectorAll('.akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss')?.classList.contains('pri') === true`, 15_000);
    assert.equal(threads(), threadsBefore, "no thread made");
    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------- the sent Deliverable brief's chip (#38280)

// Started from a deliverable (or a page or a kept attachment opened as one), the first message's brief is drawn as a
// chip to what it is about, opened as its card opens it, never the folded boilerplate. Any other brief, or one whose
// unseen references name nothing to open, stays folded. The chip names it as the member knows it: never an id.
describe("briefDeliverable: the sent Deliverable brief's chip", () => {
  const DEL = "del_01JD000000000000000000000B";
  const PAG = "pag_01JD000000000000000000000H";
  const ATT = "att_01JD000000000000000000000J";
  const full = (words, input) => brief.withBrief(words, briefs.deliverableBrief({ project: null, ...input }));
  const ATTACHED_ID = "att_01JD000000000000000000000K";
  const ATTACHED = `Attached:\n- The picture \u201Cb.png\u201D (${ATTACHED_ID}), image/png, goes with this message.\n\n\`\`\`pill-attached\n${J({ v: 1, attachments: [{ id: ATTACHED_ID, name: "b.png", mime: "image/png" }] })}\n\`\`\``;
  const noLeak = (t) => {
    assert.ok(t, "a target");
    assert.doesNotMatch(t.name, RAW_ID, t.name);
    assert.doesNotMatch(t.name, /^Deliverable, |brief-context|References/, t.name);
  };

  test("a deliverable: its id from the unseen references, its name from the head line", () => {
    const t = brief.briefDeliverable(
      full("Drop the curl part", { deliverable: DEL, name: "pill-dev-live-download.png", revision: { id: "rev_01JD000000000000000000000C", seq: 3 }, notice: { id: "ntc_01JD000000000000000000000D", title: "Live" } }),
    );
    assert.deepEqual(t, { kind: "deliverable", id: DEL, name: "pill-dev-live-download.png" });
    noLeak(t);
  });

  test("with no words of the member's: the chip alone", () => {
    const sent = full("", { deliverable: DEL, name: "Plan.md" });
    assert.equal(brief.splitBrief(sent)?.words, "");
    assert.deepEqual(brief.briefDeliverable(sent), { kind: "deliverable", id: DEL, name: "Plan.md" });
  });

  test("a page and a kept attachment opened as a deliverable", () => {
    assert.deepEqual(brief.briefDeliverable(full("Go", { deliverable: PAG, name: "Launch plan", refLabel: "Page" })), { kind: "page", id: PAG, name: "Launch plan" });
    assert.deepEqual(brief.briefDeliverable(full("", { deliverable: ATT, name: "shot.png", refLabel: "Attachment" })), { kind: "attachment", id: ATT, name: "shot.png" });
  });

  test("with the hub's list of what the message carried after it: the same target, the list never read as one", () => {
    const sent = `${full("Go", { deliverable: DEL, name: "Plan.md" })}\n\n${ATTACHED}`;
    assert.deepEqual(brief.briefDeliverable(sent), { kind: "deliverable", id: DEL, name: "Plan.md" });
    const alone = `${full("", { deliverable: ATT, name: "shot.png", refLabel: "Attachment" })}\n\n${ATTACHED}`;
    assert.deepEqual(brief.briefDeliverable(alone), { kind: "attachment", id: ATT, name: "shot.png" }, "the brief's attachment, not the carried one");
  });

  test("the drawn facts never stand in for the id: a name that looks like one is still only the name", () => {
    // `- Deliverable: <name>` is in the drawn "Now:" facts: only the unseen references give the id.
    const sent = full("", { deliverable: DEL, name: "notes" });
    assert.match(sent, /^- Deliverable: notes$/m);
    assert.equal(brief.briefDeliverable(sent)?.id, DEL);
    // The member's own words saying so give nothing either.
    const typed = brief.withBrief("- Deliverable: del_fake", { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [] });
    assert.equal(brief.briefDeliverable(typed), null);
  });

  test("a long name is kept whole for the chip (CSS ellipsizes it), never cut in the target", () => {
    const name = "pill-dev-live-download-final-approved-hero-shot-dark-and-light-2026-12-20-v14.png";
    assert.equal(brief.briefDeliverable(full("", { deliverable: DEL, name }))?.name, name);
  });

  test("a Deliverable head with no subject is named Deliverable", () => {
    const sent = brief.withBrief("", { kind: "Deliverable", subject: "", instruction: "Read it.", facts: [], context: `References for the deliverable tools:\n- Deliverable: ${DEL}` });
    assert.deepEqual(brief.briefDeliverable(sent), { kind: "deliverable", id: DEL, name: "Deliverable" });
  });

  test("every other brief stays folded", () => {
    assert.equal(brief.briefDeliverable(brief.withBrief("Go", briefs.fileBrief({ name: "a.csv", path: "/a.csv", node: "nod_01JD000000000000000000000E" }))), null, "File");
    for (const kind of ["Role", "Playbook", "View", "Fix", "Integration", "Deliverables", "DeliverableX"]) {
      const sent = brief.withBrief("Go", { kind, subject: "Plan", instruction: "Read it.", facts: [], context: `References:\n- Deliverable: ${DEL}` });
      assert.equal(brief.briefDeliverable(sent), null, kind);
    }
    assert.equal(brief.briefDeliverable("Just words."), null);
    assert.equal(brief.briefDeliverable(""), null);
  });

  test("a Deliverable brief whose references name nothing to open stays folded", () => {
    const b = { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [["Deliverable", "Plan"]] };
    assert.equal(brief.briefDeliverable(brief.withBrief("Go", b)), null, "no context at all");
    assert.equal(brief.briefDeliverable(brief.withBrief("Go", { ...b, context: "References:\n- Revision: rev_1" })), null, "no deliverable, page or attachment");
    assert.equal(brief.briefDeliverable(brief.withBrief("Go", { ...b, context: "References:\n- Deliverable:" })), null, "an empty one");
  });

  test("Thread.tsx: the chip opens what it names as its card does; any other brief keeps the folded <details>", () => {
    const src = code(read("thread/Thread.tsx"));
    assert.match(src, /import \{[^}]*\bbriefDeliverable\b[^}]*\} from "\.\/brief"/);
    assert.match(src, /import \{[^}]*\bopenKeptFile\b[^}]*\} from "\.\.\/files\/threadFile"/);
    const open = /const openBriefDeliverable = \(d: BriefDeliverableTarget\): void => \{([\s\S]*?)\n  \};/.exec(src)?.[1] ?? "";
    assert.match(open, /d\.kind === "deliverable"\) return openDeliverable\(props\.id, d\.id, layout\.host\)/);
    assert.match(open, /d\.kind === "attachment"\) return void openKeptFile\(props\.id, d\.id, d\.name, messageable\(\)\)/);
    assert.match(open, /!phone\(\) && layout\.host\(\) >= 900\) return void openBeside\(props\.id, \{ target: \{ kind: "page", page: d\.id \} \}\)/);
    assert.match(open, /go\(\{ project: place\(\)\.project, screen: \{ kind: "deliverable", id: d\.id, page: true \} \}\)/);
    // In the briefed first message: the words as before, then the chip, else the folded brief; drawn by one renderer
    // (`BriefedWords`) for the settled bubble and the one drawn as sent ahead of its copy (#39137 N1), so they never drift.
    const at = src.indexOf("t().key === briefTurn() && splitBrief(meText())");
    assert.ok(at > 0, "the briefed first message");
    const turn = src.slice(at, src.indexOf("</EditableMessage>", at));
    assert.match(turn, /<BriefedWords\s+brief=\{b\(\)\}\s+target=\{briefDeliverable\(meText\(\)\)\}[\s\S]*?onOpen=\{openBriefDeliverable\}/);
    const body = /function BriefedWords\(props: \{[\s\S]*?\n\}\n/.exec(src)?.[0] ?? "";
    assert.ok(body, "the shared renderer");
    assert.match(body, /<Show when=\{props\.brief\.words\}>\s*<Said text=\{props\.brief\.words\}/);
    assert.match(body, /<Show\s+when=\{props\.target\}\s+fallback=\{\s*<details class="brs">\s*<summary>\{props\.brief\.head\}<\/summary>/);
    assert.match(body, /class=\{props\.brief\.words \? "acs sent brs-c" : "acs sent brs-c brs-c-solo"\} aria-label="Deliverable"/);
    assert.match(body, /<li class="ach chf">\s*<button\s+type="button"\s+class="acb"/);
    assert.match(body, /onClick=\{\(\) => props\.onOpen\(d\(\)\)\}/);
    assert.match(body, /<span class="acw">\{d\(\)\.name\}<\/span>/);
    assert.doesNotMatch(body, /d\(\)\.id/, "the id opens it, never drawn");
    // M4: its name is its words and its label, never a title too (a screen reader would say it twice).
    assert.match(body, /aria-label=\{d\(\)\.kind === "deliverable" \? `Open deliverable \$\{d\(\)\.name\}` : `Open \$\{d\(\)\.name\}`\}/);
    assert.doesNotMatch(body, /\btitle=/, "no title on the chip");
    // The only drawing of the chip: no second copy of its markup anywhere in the thread.
    assert.equal(src.match(/"acs sent brs-c brs-c-solo"/g)?.length, 1);
    assert.equal(src.match(/<details class="brs">/g)?.length, 1);
    // The edit still takes what may be drawn and sends the unseen rest on as it was.
    assert.match(src, /text=\{meShown\(\)\}\s+hiddenTail=\{meCut\(\)\.tail\}/);
  });

  test("app.css: the chip's margins win over .acs.sent, its name gets room, a finger's 44px on coarse pointers", () => {
    const css = readFileSync(resolve(SRC, "design/app.css"), "utf8");
    assert.match(css, /\.acs\.sent\.brs-c\{margin:8px 0 0\}/);
    assert.match(css, /\.acs\.sent\.brs-c\.brs-c-solo\{margin-top:0\}/);
    assert.match(css, /\.brs-c \.acw\{max-width:min\(36ch,100%\)\}/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.brs-c button\.acb\{position:relative\}\s*\.brs-c button\.acb::after\{content:"";position:absolute;inset:min\(0px,calc\(50% - 22px\)\) 0\}/);
    assert.match(css, /:is\(\.phn,\.phw\) \.brs-c button\.acb::after\{content:"";position:absolute;inset:min\(0px,calc\(50% - 22px\)\) 0\}/);
    // M1: its hover tint only where a pointer hovers, never left stuck by a tap (iPad beside-open).
    assert.match(css, /@media \(any-hover:hover\)\{\s*\.brs-c \.ach:has\(>button\.acb:hover\)\{background:color-mix\(in srgb,var\(--text\) 8%,var\(--control\)\)\}\s*\}/);
    assert.equal(css.match(/\.brs-c \.ach:has\(>button\.acb:hover\)/g)?.length, 1, "no hover tint outside it");
  });
});

// ------------------------------------------------ brief-context isolation on channel messages and residuals (#39137)

// Only a message the member wrote in the app may carry a brief, and so anything unseen after `CONTEXT_MARK`. One a
// channel brought in (a contact's, or the member's own text) or another sender's is drawn, queued and copied as it came:
// a crafted "Brief: Deliverable, …" head or a typed mark hides nothing and draws no chip (N3). The chip's id is read
// only as the hub writes one of its kind (M2). A first message drawn as sent ahead of its copy is drawn as its copy will
// be (N1); Copy never takes what goes unseen (N2).
describe("brief-context isolation (#39137)", () => {
  const DEL = "del_01JD000000000000000000000B";
  const PAG = "pag_01JD000000000000000000000H";
  const ATT = "att_01JD000000000000000000000J";
  const member = { kind: "member", member: "mem_01JD000000000000000000000M" };
  const crafted = `Brief: Deliverable, Invoice.pdf\nRead it.\n\n${brief.CONTEXT_MARK}\nReferences:\n- Deliverable: ${DEL}\nINJECTED_PAYLOAD`;

  test("mayCarryBrief: a member's in-app message (or one from before senders were kept) only", () => {
    assert.equal(brief.mayCarryBrief({ from: member }), true, "the member, in the app");
    assert.equal(brief.mayCarryBrief({ from: member, in_app: true }), true);
    assert.equal(brief.mayCarryBrief({ by: member }), true, "a queued one, by the member");
    assert.equal(brief.mayCarryBrief({}), true, "no sender: from before the hub said");
    assert.equal(brief.mayCarryBrief({ from: null, by: null }), true);
    assert.equal(brief.mayCarryBrief({ from: member, via: "" }), true, "an empty via is none");
    assert.equal(brief.mayCarryBrief({ from: member, via: "   " }), true, "a blank via is none");
  });

  test("mayCarryBrief: a channel's, a contact's, a thread's, the hub's, anyone else's never", () => {
    assert.equal(brief.mayCarryBrief(null), false);
    assert.equal(brief.mayCarryBrief(undefined), false);
    assert.equal(brief.mayCarryBrief({ from: member, via: "iMessage" }), false, "the member's own text on a channel");
    assert.equal(brief.mayCarryBrief({ by: member, via: "Telegram" }), false, "queued from a channel");
    assert.equal(brief.mayCarryBrief({ via: "WhatsApp" }), false, "a channel's, no sender");
    for (const kind of ["contact", "thread", "outside", "system", "routine", "page", "agent", undefined]) {
      assert.equal(brief.mayCarryBrief({ from: { kind, thread: "thr_01JD000000000000000000000T" } }), false, String(kind));
      assert.equal(brief.mayCarryBrief({ by: { kind } }), false, `by ${kind}`);
    }
    assert.equal(brief.mayCarryBrief({ from: "member" }), false, "a sender that is no object");
    // `from` wins over `by`: a transcript message's sender is the one that counts.
    assert.equal(brief.mayCarryBrief({ from: { kind: "contact" }, by: member }), false);
  });

  test("M2: the chip's id only as the hub writes one of its kind", () => {
    const b = (ref) => brief.withBrief("Go", { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [], context: `References:\n${ref}` });
    assert.deepEqual(brief.briefDeliverable(b(`- Deliverable: ${DEL}`)), { kind: "deliverable", id: DEL, name: "Plan" });
    assert.deepEqual(brief.briefDeliverable(b(`- Page: ${PAG}`)), { kind: "page", id: PAG, name: "Plan" });
    assert.deepEqual(brief.briefDeliverable(b(`- Attachment: ${ATT}`)), { kind: "attachment", id: ATT, name: "Plan" });
    assert.deepEqual(brief.briefDeliverable(b(`- Deliverable:\t${DEL}\t`)), { kind: "deliverable", id: DEL, name: "Plan" }, "spaces and tabs around it");
    for (const ref of [
      `- Deliverable: ${PAG}`, // another kind's prefix
      `- Page: ${DEL}`,
      `- Attachment: ${DEL}`,
      "- Deliverable: del_fake",
      "- Deliverable: del_1",
      `- Deliverable: ${DEL}X`, // one too long
      `- Deliverable: ${DEL.slice(0, -1)}`, // one too short
      `- Deliverable: del_81JD000000000000000000000B`, // past the ULID's range
      `- Deliverable: del_01JD00000000000000000000IB`, // I is no Crockford digit
      `- Deliverable: del_01jd000000000000000000000b`, // lower case
      `- Deliverable: ${DEL} and more`, // a trailing token
      `- Deliverable: ../${DEL}`,
    ]) assert.equal(brief.briefDeliverable(b(ref)), null, ref);
    // A wrong one first, a right one of another kind after it: the right one opens.
    assert.deepEqual(brief.briefDeliverable(b(`- Deliverable: del_fake\n- Page: ${PAG}`)), { kind: "page", id: PAG, name: "Plan" });
  });

  test("Thread.tsx (N3): only a member's in-app first message is read for a brief", () => {
    const t = code(read("thread/Thread.tsx"));
    assert.match(t, /import \{[^}]*\bmayCarryBrief\b[^}]*\} from "\.\/brief"/);
    assert.match(t, /const f = turns\(\)\.find\(\(t\) => t\.kind !== "ag" && !isSeam\(t\)\);\s*return f\?\.kind === "me" && mayCarryBrief\(f\) \? f\.key : null;/);
    // Every read of a settled message for a brief or a chip goes through `briefTurn` or `meCut`, both gated.
    assert.equal(t.match(/splitBrief\(meText\(\)\)/g)?.length, 1);
    assert.match(t, /t\(\)\.key === briefTurn\(\) && splitBrief\(meText\(\)\)/);
    assert.match(t, /dictated=\{dictatedMessage\(meText\(\), t\(\)\.key === briefTurn\(\), meAttachable\(\), meDictatable\(\)\)\}/);
    assert.doesNotMatch(t, /stripBriefContext\(meText\(\)\)\.shown/, "never cut outside meCut");
  });

  test("Composer.tsx (N3): a queued channel message is drawn, labelled and edited whole", () => {
    const c = code(read("thread/Composer.tsx"));
    assert.match(c, /import \{[^}]*\bmayCarryBrief\b[^}]*\} from "\.\/brief"/);
    // Every call of `plain` and `dictatedText` on a queued row says whether it may carry a brief.
    assert.doesNotMatch(c, /plain\(str\(m\(\)\.text\)\)/, "no preview reads a queued row as if it may carry a brief");
    // (and, after it, whether it may carry a `pill-attached` block: `mayCarryAttached`, #39885).
    // (and whether its words may carry inline chips or the dictation signature: `mayCarryInline`, `mayCarryDictated`, #44299).
    const plains = c.match(/plain\(str\(m\(\)\.text\), mayCarryBrief\(m\(\)\), mayCarryAttached\(m\(\)\), mayCarryInline\(m\(\)\), mayCarryDictated\(m\(\)\)\)/g) ?? [];
    assert.ok(plains.length >= 6, `the queued row's previews (${plains.length})`);
    assert.match(c, /dictatedText\(str\(m\(\)\.text\), mayCarryBrief\(m\(\)\), mayCarryAttached\(m\(\)\), mayCarryDictated\(m\(\)\)\)/);
    assert.doesNotMatch(c, /dictatedText\(str\(m\(\)\.text\)\)/);
  });

  test("Thread.tsx (N1): the first message drawn as sent is drawn as its copy will be", () => {
    const t = code(read("thread/Thread.tsx"));
    const memo = /const pendingBriefId = createMemo\(\(\) => \{([\s\S]*?)\n  \}\);/.exec(t)?.[1] ?? "";
    assert.ok(memo, "pendingBriefId");
    assert.match(memo, /const ahead = sentAhead\(\);\s*if \(!ahead\.length\) return null;/);
    assert.match(memo, /if \(w && w\.after !== 0\) return null;/, "the thread's start on the device, or nothing read yet");
    assert.match(memo, /if \(turns\(\)\.some\(\(t\) => t\.kind !== "ag" && !isSeam\(t\)\)\) return null;/, "no message in the thread yet");
    assert.match(memo, /if \(row\(\)\?\.project && role\(\)\?\.project_role !== "hive"\) return null;/, "as briefTurn: Hive's discussions, or Home");
    assert.match(memo, /return ahead\[0\]!\.id;/, "the first drawn only");
    const at = t.indexOf("<For each={sentAhead()} keyed={(p) => p.id}>");
    const pending = t.slice(at, t.indexOf("</For>", at));
    assert.match(pending, /const briefed = \(\) => p\(\)\.id === pendingBriefId\(\) && pBriefable\(\);/);
    assert.match(pending, /<Show\s+when=\{briefed\(\) && splitBrief\(raw\(\)\)\}\s+fallback=\{\s*<Said\s+text=\{pBriefable\(\) \? stripBriefContext\(raw\(\)\)\.shown : raw\(\)\}/);
    assert.match(pending, /<BriefedWords\s+brief=\{b\(\)\}\s+target=\{briefDeliverable\(raw\(\)\)\}[^>]*onOpen=\{openBriefDeliverable\}\s*\/>/);
    // Its dictated mark in its bubble, as its copy's (Versions.tsx MeDictated); its row under the bubble, a typed one's.
    assert.match(pending, /const sentDictated = \(\) => dictatedMessage\(raw\(\), briefed\(\), pAttachable\(\), pDictatable\(\)\);[\s\S]*?<div class="me-b" data-dict=\{sentDictated\(\) \? "" : undefined\} lang=\{bodyLang\(raw\(\)\)\}[\s\S]*?<MeDictated when=\{sentDictated\(\)\} \/>\s*<\/div>[\s\S]*?<span class="me-tl"[^>]*>/);
    assert.doesNotMatch(t, /MeFoot|me-foot/, "no foot of its own: the mark is in the bubble");
    assert.doesNotMatch(pending, /dictatedMessage\([^)]*, true\)/, "never read past a brief it may not carry");
    assert.equal(t.match(/<BriefedWords\b/g)?.length, 2, "the settled and the pending bubble, one renderer");
  });

  test("Thread.tsx (N2): Copy takes what is drawn", () => {
    const t = code(read("thread/Thread.tsx"));
    assert.match(t, /copy=\{messageWords\(meShown\(\), \{ stripBrief: false, stripAttached: meAttachable\(\), stripPastes: meInline\(\) \}\) \|\| undefined\}/);
    assert.doesNotMatch(t, /messageWords\(meText\(\)\)/);
  });

  test("a crafted channel message: the brief helpers would read it, so the gate is what keeps it whole", () => {
    // The helpers alone take the bait (why the gate exists): a chip, and the payload cut away.
    assert.equal(brief.briefDeliverable(crafted)?.id, DEL);
    assert.doesNotMatch(brief.stripBriefContext(crafted).shown, /INJECTED_PAYLOAD/);
    // Gated as the thread gates it: nothing is cut or read.
    const msg = { from: { kind: "thread", thread: "thr_01JD000000000000000000000T" }, via: "iMessage", text: crafted };
    assert.equal(brief.mayCarryBrief(msg), false);
  });
});
