// A thread's deliverable cards stand in the turn that made or last changed their file (DELIVERABLES_UNIFIED_SPEC 9.1,
// 11.1; waves/active #18911), never all together after the last turn. The placement is pure and run here with no page:
// a tool call's time, a turn's span, a file changed between turns, a file older than the turns read in (left out while
// older turns are still to come, in the first turn once the whole thread is read), a thread with no agent turn, an
// earlier revision's one-line row, and the same arrays when a list read again changed nothing. The wiring that needs a
// page is read from its source: the cards inside the agent turn, the end of the thread for loose cards only, More's
// quick list opened as a card opens it, and the head's two tools.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inEnglish } from "./said.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const said = await inEnglish("thread");
const read = (f) => said(readFileSync(resolve(SRC, f), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

const P = await load("thread/deliverablePlacement");
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const C = await load("thread/DeliverableCard", {
  "solid-js": `import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from ${JSON.stringify(SOLID)};`,
  "../sync": "const link = () => 0;",
  "../route": "const go = () => {}, phone = () => false, place = () => ({ project: null });",
  "../deliverables/hubBridge": "const listDeliverables = () => Promise.resolve({ deliverables: [] }), getDeliverable = () => Promise.reject(new Error(\"none\")), notifyDeliverableChanged = () => {}, onDeliverableChanged = () => () => {}, fileAddressOf = () => null, stagesForDrag = () => false;",
  "../files/desktopNative": "const isLocalAbsolutePath = () => false, localNodeOr = (n, h) => h, mintedStage = (f) => f, useNativeFileDrag = () => ({ available: false, down: () => {}, staging: () => null, bind: () => {} });",
  "./thisComputer": "const useThisComputer = () => () => false;",
  "../deliverables/DeliverableView": "const DeliverableView = () => null;",
  "../deliverables/viewport": "const useNearViewport = () => () => true;",
  "./besideStore": "const besideOf = () => null, openBeside = () => {}, sameTarget = () => false;",
  "../ui": "const Ic = () => null;",
  "../deliverables/release/releaseTypes": "const isReleaseDeliverable = () => false;",
  "../deliverables/pullRequest/prFeature": "const prCardHidden = () => false;",
  "../shell/popout": "const canOpenNewWindow = () => false, capturePopoutClicks = () => {}, deliverablePopoutTarget = () => null, openInNewWindow = () => {}, takePopoutClick = () => false;",
  "../shell/spatialTransition": "const captureOrigin = () => {};",
  "../deliverables/DeliverableSignatureBadge": "const SignatureToken = () => null, useSignature = () => () => null;",
});
const B = await load("deliverables/hubBridge", {
  "../sync": "const read = (...a) => globalThis.__dlp.read(...a); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => ({}); const link = () => 1; const lineTakesBytes = () => false; const mayCrossRelay = () => true; const isSlowRelay = () => false; const the = () => null;",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload')); class ReadStopped extends Error {}",
  "../md/imageRef": "const SVG_MOST = 4 << 20;",
  "../files/threadFile": "const readKept = async () => { throw new Error('none'); }; const readWholeBlob = async () => { throw new Error('none'); };",
});

const S = 1_000;
const T0 = 1_800_000_000_000;
const at = (s) => T0 + s * S;

const me = (key, s) => ({ kind: "me", key, text: "Go on", at: at(s), from: null, mentions: [] });
const work = (key, items) => ({ kind: "work", key, items, from: items[0]?.at ?? 0, to: items[items.length - 1]?.end ?? 0, open: false });
const action = (key, s, e, extra = {}) => ({ kind: "action", key, text: "Read a file", state: "done", at: at(s), end: at(e), ...extra });
const ag = (key, s, e, blocks = []) => ({ kind: "ag", key, head: key, harness: null, model: null, at: at(s), end: at(e), blocks, live: false, how: null, error: null, ended: null });
const del = (id, created, updated = created, extra = {}) => ({ id, name: `${id}.md`, rev: 1, revision_count: 1, created_at: at(created), updated_at: at(updated), ...extra });

/** Each turn's cards as `id:mode`, by turn key. */
const shape = (p) => Object.fromEntries([...p.at].map(([k, list]) => [k, list.map((x) => `${x.deliverable.id}:${x.mode}`)]));

// Three turns a day apart in time: the member's message, then the agent's turn, three times over.
const DAY = 86_400;
const threeTurns = (blocks1 = []) => [me("m1", 0), ag("a1", 1, 60, blocks1), me("m2", DAY), ag("a2", DAY + 1, DAY + 40), me("m3", 2 * DAY), ag("a3", 2 * DAY + 1, 2 * DAY + 30)];

describe("a file's card stands in the turn that made it", () => {
  test("by the call that wrote it (pass 1): the deliverable tool's time, not the turn's span", () => {
    // A steered turn: a1 ran to 20s (its register call returned at 19s), the member steered at 21s, a1b ran on. The
    // file says 21.5s, in a1b's lead: the call says a1 wrote it.
    const turns = [me("m1", 0), ag("a1", 1, 20, [work("w1", [action("x1", 5, 6), action("x2", 18, 19, { toolId: "mcp__pill__deliverable_register" })])]), me("m1b", 21), ag("a1b", 22, 60)];
    const p = P.placeDeliverables(turns, [del("del_a", 21.5)], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_a:live"] });
    assert.deepEqual(p.loose, []);
    // With no call, the span alone: the later part.
    const plain = [me("m1", 0), ag("a1", 1, 20), me("m1b", 21), ag("a1b", 22, 60)];
    assert.deepEqual(shape(P.placeDeliverables(plain, [del("del_a", 21.5)], { hasEarlier: false })), { a1b: ["del_a:live"] });
  });

  test("a call named by the hub's label alone counts, and a read of a deliverable does not", () => {
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverable_patch" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "mcp:pill:deliverable_propose" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverable_inspect" }), false);
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverables_list" }), false);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Registered a deliverable" }), true);
    // The hub's own labels for the three tools (tools.rs, deliverables.rs), and one that only resolves a proposal.
    for (const label of ["Register a deliverable", "Edit a deliverable", "Propose a deliverable edit"]) assert.equal(P.writesDeliverable({ kind: "action", text: label }), true, label);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Resolve a deliverable proposal" }), false);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Read the deliverable" }), false);
    assert.equal(P.writesDeliverable({ kind: "thought", text: "Register the deliverable next" }), false);
  });

  test("by the turn's span (pass 2): a file written while the turn ran, with no call to say so", () => {
    const p = P.placeDeliverables(threeTurns(), [del("del_b", DAY + 20)], { hasEarlier: false });
    assert.deepEqual(shape(p), { a2: ["del_b:live"] });
  });

  test("a file changed between turns (pass 3): the turn begun before it, never the next one", () => {
    // Changed an hour after a1 ended, by the member in the file itself: a1 holds it, though a2 and a3 came after.
    const p = P.placeDeliverables(threeTurns(), [del("del_c", 3_600)], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_c:live"] });
    // After every turn: the last turn begun before it.
    const q = P.placeDeliverables(threeTurns(), [del("del_d", 3 * DAY)], { hasEarlier: false });
    assert.deepEqual(shape(q), { a3: ["del_d:live"] });
  });

  test("a steered turn's parts: the latest part whose span holds the file", () => {
    const turns = [me("m1", 0), ag("a1", 1, 20), me("m1b", 21), ag("a1b", 22, 60)];
    const p = P.placeDeliverables(turns, [del("del_e", 21)], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1b: ["del_e:live"] }, "21s is in a1's tail and a1b's lead: the later part");
  });

  test("several files in one turn, oldest change first, the same order whatever order they were read in", () => {
    const list = [del("del_z", 30), del("del_y", 10), del("del_x", 10)];
    const p = P.placeDeliverables(threeTurns(), list, { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_x:live", "del_y:live", "del_z:live"] });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [...list].reverse(), { hasEarlier: false })), shape(p));
  });
});

describe("never stuck after the last turn", () => {
  test("older than the turns read in, older turns still to come: left out of the flow (More still lists it)", () => {
    const turns = threeTurns().slice(2); // m2, a2, m3, a3: a1 is above Show earlier
    const p = P.placeDeliverables(turns, [del("del_old", 30)], { hasEarlier: true });
    assert.deepEqual(shape(p), {});
    assert.deepEqual(p.loose, [], "never a loose card at the end of the thread");
    assert.deepEqual(p.all.map((d) => d.id), ["del_old"], "More lists it");
  });

  test("once its turn is read in, it stands there", () => {
    const p = P.placeDeliverables(threeTurns(), [del("del_old", 30)], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_old:live"] });
  });

  test("older than the first turn of a thread read whole: in the first agent turn, never under the last", () => {
    const p = P.placeDeliverables(threeTurns(), [del("del_pre", -600)], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_pre:live"] });
    assert.deepEqual(p.loose, []);
  });

  test("a thread with no turn read in: every file at the end, the only place there is", () => {
    const p = P.placeDeliverables([], [del("del_s", 5), del("del_r", 3)], { hasEarlier: false });
    assert.deepEqual(shape(p), {});
    assert.deepEqual(p.loose.map((d) => d.id), ["del_r", "del_s"]);
  });

  test("a thread with messages but no agent turn: loose while in the window, left out above it", () => {
    const turns = [me("m1", 0), me("m2", 100)];
    assert.deepEqual(P.placeDeliverables(turns, [del("del_q", 50)], { hasEarlier: false }).loose.map((d) => d.id), ["del_q"]);
    assert.deepEqual(P.placeDeliverables(turns, [del("del_q", -500)], { hasEarlier: true }).loose, []);
  });
});

describe("an earlier revision folds to one line", () => {
  test("made in a1, changed in a3: a quiet row in a1, the live card in a3, nothing in a2", () => {
    const d = del("del_f", 30, 2 * DAY + 10, { revision_count: 2, rev: 4 });
    const p = P.placeDeliverables(threeTurns(), [d], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_f:folded"], a3: ["del_f:live"] });
    assert.equal(p.at.get("a1")[0].key, "del_f|folded");
    assert.equal(p.at.get("a3")[0].key, "del_f|live");
  });

  test("one revision, or both in the same turn: no folded row", () => {
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [del("del_g", 30, 2 * DAY + 10)], { hasEarlier: false })), { a3: ["del_g:live"] }, "revision_count 1");
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [del("del_h", 10, 40, { revision_count: 3 })], { hasEarlier: false })), { a1: ["del_h:live"] });
  });

  test("made above Show earlier: the live card only; the folded row waits for its turn too", () => {
    const turns = threeTurns().slice(2);
    const d = del("del_i", 30, 2 * DAY + 10, { revision_count: 2 });
    assert.deepEqual(shape(P.placeDeliverables(turns, [d], { hasEarlier: true })), { a3: ["del_i:live"] });
  });

  test("a turn's cards oldest change first; the folded row stays in the turn that made the file", () => {
    const a = del("del_j", 30, 2 * DAY + 10, { revision_count: 2 });
    const b = del("del_k", 2 * DAY + 5, 2 * DAY + 5);
    const p = P.placeDeliverables(threeTurns(), [b, a], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_j:folded"], a3: ["del_k:live", "del_j:live"] });
  });
});

describe("read again with nothing changed: the same arrays, so no card is drawn again", () => {
  test("keepRecords: new objects with the same ids and revisions are the list before", () => {
    const a = [del("del_a", 10), del("del_b", 20)];
    const again = a.map((d) => ({ ...d }));
    assert.equal(P.keepRecords(a, again), a);
    const moved = [{ ...a[0], rev: 2, updated_at: at(30) }, a[1]];
    assert.equal(P.keepRecords(a, moved), moved, "a file moved on: the new list");
    const shorter = [a[0]];
    assert.equal(P.keepRecords(a, shorter), shorter, "a file gone: the new list");
  });

  test("keepPlacement: the whole placement kept, and only the turn that changed made anew", () => {
    const list = [del("del_a", 10), del("del_b", DAY + 10)];
    const first = P.placeDeliverables(threeTurns(), list, { hasEarlier: false });
    const kept = P.keepPlacement(undefined, first);
    assert.equal(kept, first);
    const second = P.keepPlacement(kept, P.placeDeliverables(threeTurns(), list.map((d) => ({ ...d })), { hasEarlier: false }));
    assert.equal(second, kept, "nothing moved: the placement before");
    const changed = [list[0], { ...list[1], rev: 2 }];
    const third = P.keepPlacement(second, P.placeDeliverables(threeTurns(), changed, { hasEarlier: false }));
    assert.notEqual(third, second);
    assert.equal(third.at.get("a1"), second.at.get("a1"), "a1's cards unchanged: the same array");
    assert.notEqual(third.at.get("a2"), second.at.get("a2"), "a2's card moved on: a new array");
    assert.equal(third.at.get("a2")[0].key, second.at.get("a2")[0].key, "keyed the same: updated in place, never mounted again");
  });
});

// One file written from several threads (waves/active #42207): thread A made an app build, thread B published a new one
// onto it. Each thread's list says what that thread wrote (`thread_revision`): B's card stands on B's turn with no
// earlier-revision row for a build B never made; A's stays on A's turn and A's build while another thread wrote after.
const tr = (latestS, earliestS, count, later, extra = {}) => ({
  latest: { id: `rev_${latestS}`, seq: count, state: "committed", created_at: at(latestS), summary: "Build", ...extra },
  earliest_at: at(earliestS),
  count,
  other_thread_later: later,
});

describe("a file written from another thread", () => {
  test("thread B's first publish onto A's file: B's card on B's turn, no folded row for A's build", () => {
    // A made it at 30s (as B's first turn ran), B published at DAY + 20.
    const d = del("del_app", 30, DAY + 20, { revision_count: 2, thread_revision: tr(DAY + 20, DAY + 20, 1, false) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [d], { hasEarlier: false })), { a2: ["del_app:live"] });
    // The same record with no thread's view (an older hub): the row folds as before.
    const { thread_revision: _, ...bare } = d;
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [bare], { hasEarlier: false })), { a1: ["del_app:folded"], a2: ["del_app:live"] });
  });

  test("thread B publishes twice: its first build folds on its turn, the newest live on the next", () => {
    const d = del("del_app", 30, 2 * DAY + 10, { revision_count: 3, thread_revision: tr(2 * DAY + 10, DAY + 20, 2, false) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [d], { hasEarlier: false })), { a2: ["del_app:folded"], a3: ["del_app:live"] });
  });

  test("thread A, once another thread wrote after it: its card stays on its own turn, never moved to the last", () => {
    const d = del("del_app", 30, 2 * DAY + 10, { revision_count: 2, thread_revision: tr(30, 30, 1, true) });
    const p = P.placeDeliverables(threeTurns(), [d], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_app:live"] });
    // A's own two builds, then B's: A's first folds, its second live, nothing on the turn B's landed in.
    const twice = del("del_app", 30, 2 * DAY + 10, { revision_count: 3, thread_revision: tr(DAY + 20, 30, 2, true) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [twice], { hasEarlier: false })), { a1: ["del_app:folded"], a2: ["del_app:live"] });
  });

  test("a person's edit after A's revision moves A's card on as it always has", () => {
    // The hub counts a person's edit in A's window: A's card is on it (latest), A's own first folds.
    const d = del("del_f", 30, 2 * DAY + 10, { revision_count: 2, rev: 4, thread_revision: tr(2 * DAY + 10, 30, 2, false) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [d], { hasEarlier: false })), { a1: ["del_f:folded"], a3: ["del_f:live"] });
  });

  test("a pinned file sorts by its own revision's time, in a turn and in More", () => {
    const pinned = del("del_pin", 40, 2 * DAY + 10, { revision_count: 2, thread_revision: tr(40, 40, 1, true) });
    const later = del("del_later", 50);
    const p = P.placeDeliverables(threeTurns(), [pinned, later], { hasEarlier: false });
    assert.deepEqual(shape(p), { a1: ["del_pin:live", "del_later:live"] });
    assert.deepEqual(p.all.map((d) => d.id), ["del_later", "del_pin"]);
  });

  test("threadTimes: by the file with no thread's view, by the thread's own revision while pinned", () => {
    assert.deepEqual(P.threadTimes(del("del_a", 10, 20, { revision_count: 2 })), { live: at(20), made: at(10), multiple: true });
    assert.deepEqual(P.threadTimes(del("del_a", 10, 20, { revision_count: 2, thread_revision: tr(15, 15, 1, true) })), { live: at(15), made: at(15), multiple: false });
    // Unpinned too: the revision the hub says the card is on, never the file's own newest change (P2-1).
    assert.deepEqual(P.threadTimes(del("del_a", 10, 20, { revision_count: 2, thread_revision: tr(15, 12, 2, false) })), { live: at(15), made: at(12), multiple: true });
    assert.deepEqual(P.threadTimes(del("del_a", 10, 20, { revision_count: 3, thread_revision: tr(15, 15, 1, false) })), { live: at(15), made: at(15), multiple: false });
  });

  test("P2-1a: B's proposal turned down, then a person's edit: A's card never jumps to the resolve, then follows the edit", () => {
    // A built at 30s; B proposed at DAY + 20, turned down (the file's updated_at moves); nothing of A's after it.
    const rejected = del("del_app", 30, DAY + 25, { revision_count: 2, thread_revision: tr(30, 30, 1, false, { id: "rev_1", seq: 1 }) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [rejected], { hasEarlier: false })), { a1: ["del_app:live"] });
    assert.equal(C.pinnedRevision(rejected), null, "free again: it follows the file");
    // A person then commits r3 at 2 * DAY + 10: in A's window, A's card moves on, A's own first folds.
    const edited = del("del_app", 30, 2 * DAY + 10, { revision_count: 3, thread_revision: tr(2 * DAY + 10, 30, 2, false, { id: "rev_3", seq: 3 }) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [edited], { hasEarlier: false })), { a1: ["del_app:folded"], a3: ["del_app:live"] });
    assert.equal(P.threadRevisionSeq(edited), 3);
  });

  test("P2-1b: a person's edit before another thread takes over stays in A's card, never rolled back", () => {
    // A at 30s, a person at DAY + 20, then B at 2 * DAY + 10: A is held on the person's revision.
    const d = del("del_app", 30, 2 * DAY + 10, { revision_count: 3, thread_revision: tr(DAY + 20, 30, 2, true, { id: "rev_2", seq: 2 }) });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [d], { hasEarlier: false })), { a1: ["del_app:folded"], a2: ["del_app:live"] });
    assert.equal(C.pinnedRevision(d)?.id, "rev_2");
    assert.equal(C.inlineRev(d, false), "rev_2");
    assert.equal(P.threadRevisionSeq(d), 2);
  });

  test("P2-1c: B's only revision turned down: B's card stays on it, never the live file's head", () => {
    // B proposed at DAY + 20, turned down; a person committed r3 at 2 * DAY + 10.
    const d = del("del_app", 30, 2 * DAY + 10, {
      revision_count: 3,
      head_revision: "rev_3",
      thread_revision: tr(DAY + 20, DAY + 20, 1, false, { id: "rev_p2", seq: 2, state: "rejected", resolved_at: at(DAY + 25) }),
    });
    assert.deepEqual(shape(P.placeDeliverables(threeTurns(), [d], { hasEarlier: false })), { a2: ["del_app:live"] });
    const pin = C.pinnedRevision(d);
    assert.equal(pin?.id, "rev_p2");
    assert.equal(C.cardStatus(pin), "Rev 2, rejected");
    assert.equal(C.inlineRev(d, true), "rev_p2", "a release's crop too: never the head");
    assert.equal(C.cardProposal(pin, { proposed: [{ id: "rev_9", seq: 9, state: "proposed" }] }), null, "no other proposal offered");
    assert.equal(P.threadRevisionSeq(d), 2);
  });

  test("m3: More, the turn scrubber and the assets drawer say the card's own revision", () => {
    assert.equal(P.threadRevisionSeq(del("del_a", 10, 20, { revision_count: 4 })), 4, "no thread's view: the file's");
    assert.equal(P.threadRevisionSeq(del("del_a", 10, 20, { revision_count: 4, thread_revision: tr(15, 15, 1, true, { seq: 2 }) })), 2);
    assert.equal(P.quickMeta(del("del_a", 10, 20, { revision_count: 4, thread_revision: tr(15, 15, 1, true, { seq: 2 }) }), false), "Rev 2");
    assert.equal(P.quickMeta(del("del_a", 10, 20, { revision_count: 4, thread_revision: tr(15, 15, 1, true, { seq: 1 }) }), false), "", "its first: no number");
    assert.equal(P.quickMeta(del("del_a", 10, 20, { revision_count: 4 }), false), "Rev 4");
    assert.equal(P.quickMeta(del("del_a", 10, 20, { revision_count: 4 }), true), "Beside");
    const thread = code(read("thread/Thread.tsx"));
    const marks = thread.slice(thread.indexOf("const landmarks = createMemo"), thread.indexOf("const assetCache"));
    assert.match(marks, /revision_count: threadRevisionSeq\(x\.deliverable\)/);
    assert.match(marks, /looseDeliverables: p\.loose\.map\(\(d\) => \(\{ id: d\.id, name: d\.name, revision_count: threadRevisionSeq\(d\) \}\)\)/);
    assert.doesNotMatch(marks, /revision_count: (x\.deliverable|d)\.revision_count/);
    const assets = thread.slice(thread.indexOf("const assets = createMemo"));
    assert.match(assets.slice(0, 1200), /revision_count: threadRevisionSeq\(d\),\s*updated_at: threadTimes\(d\)\.live,/);
  });

  test("keepRecords and keepPlacement follow a thread's view: pinned, a new own revision, or nothing new", () => {
    // A made it at 30s and a person edited it at DAY + 20: A's card on that edit, A's own first folded.
    const a = [del("del_app", 30, DAY + 20, { revision_count: 2, thread_revision: tr(DAY + 20, 30, 2, false) })];
    assert.equal(P.keepRecords(a, a.map((d) => ({ ...d, thread_revision: structuredClone(d.thread_revision) }))), a, "the same view: the list before");
    const flipped = [{ ...a[0], thread_revision: tr(30, 30, 1, true) }];
    assert.equal(P.keepRecords(a, flipped), flipped, "another thread wrote after: the new list");
    const newer = [{ ...a[0], thread_revision: tr(30, 30, 1, false, { id: "rev_other", seq: 3 }) }];
    assert.equal(P.keepRecords(a, newer), newer, "a newer revision of its own");
    const proposed = [{ ...a[0], thread_revision: tr(30, 30, 1, false, { state: "proposed", parents: ["rev_1"] }) }];
    assert.equal(P.keepRecords(a, proposed), proposed, "its state");
    const gained = [{ ...a[0] }];
    delete gained[0].thread_revision;
    assert.equal(P.keepRecords(a, gained), gained, "an older hub's list");
    const first = P.keepPlacement(undefined, P.placeDeliverables(threeTurns(), a, { hasEarlier: false }));
    const next = P.keepPlacement(first, P.placeDeliverables(threeTurns(), flipped, { hasEarlier: false }));
    assert.notEqual(next, first);
    assert.deepEqual(shape(first), { a1: ["del_app:folded"], a2: ["del_app:live"] });
    assert.deepEqual(shape(next), { a1: ["del_app:live"] });
  });
});

describe("a pinned card's revision", () => {
  test("pinned only while another thread wrote after; the proposal is the pinned one's own, never another's", () => {
    const head = { id: "rev_2", seq: 2, state: "committed", summary: "B's build", change_set_summary: { headline: "B changed it" } };
    const waiting = { id: "rev_3", seq: 3, state: "proposed", summary: "B's idea", parents: ["rev_2"] };
    const detail = { head, proposed: [waiting] };
    const mine = tr(30, 30, 1, true, { id: "rev_1", seq: 1, summary: "A's build", headline: "A made it" });
    assert.equal(C.pinnedRevision({}), null, "no thread's view");
    assert.equal(C.pinnedRevision({ thread_revision: { ...mine, other_thread_later: false } }), null, "nothing after it");
    assert.equal(C.pinnedRevision({ thread_revision: mine }), mine.latest);
    // Turned down or given way: the card stays on it with nothing after it, never the live head.
    for (const state of ["rejected", "superseded"]) {
      const gone = { ...mine, other_thread_later: false, latest: { ...mine.latest, state } };
      assert.equal(C.pinnedRevision({ thread_revision: gone }), gone.latest, state);
    }
    assert.equal(C.pinnedRevision({ thread_revision: { ...mine, other_thread_later: false, latest: { ...mine.latest, state: "proposed" } } }), null, "its own waiting proposal follows the file");
    assert.equal(C.cardProposal(null, detail), waiting, "unpinned: the newest waiting");
    assert.equal(C.cardProposal(mine.latest, detail), null, "pinned on a commit: no other thread's proposal");
    const ownProposal = { ...mine.latest, state: "proposed", parents: ["rev_0"] };
    assert.equal(C.cardProposal(ownProposal, detail), ownProposal);
    assert.equal(C.cardStatus(mine.latest), "Rev 1");
    assert.equal(C.cardStatus(ownProposal), "Proposed rev 1");
    assert.equal(C.cardStatus({ ...mine.latest, state: "rejected" }), "Rev 1, rejected");
  });

  test("its words: the change set's headline, the list's headline, else the summary", () => {
    assert.equal(C.cardSummary({ id: "r", seq: 1, state: "committed", summary: "s", change_set_summary: { headline: "h" } }), "h");
    assert.equal(C.cardSummary({ id: "r", seq: 1, state: "committed", created_at: 0, summary: "s", headline: "lh" }), "lh");
    assert.equal(C.cardSummary({ id: "r", seq: 1, state: "committed", created_at: 0, summary: "s" }), "s");
    assert.equal(C.cardSummary(null), "");
  });

  test("its crop shows the pinned revision; a release its head, else the head as it moves", () => {
    const pinned = { head_revision: "rev_2", thread_revision: tr(30, 30, 1, true, { id: "rev_1" }) };
    assert.equal(C.inlineRev(pinned, true), "rev_1", "A's build, not B's");
    assert.equal(C.inlineRev(pinned, false), "rev_1");
    assert.equal(C.inlineRev({ head_revision: "rev_2" }, true), "rev_2");
    assert.equal(C.inlineRev({ head_revision: "rev_2", thread_revision: tr(30, 30, 1, false) }, false), undefined);
    // The proposal the head names crops when nothing is pinned; a pin and a release's head come first.
    assert.equal(C.inlineRev({ head_revision: "rev_2" }, false, "rev_p3"), "rev_p3");
    assert.equal(C.inlineRev({ head_revision: "rev_2" }, false, null), null);
    assert.equal(C.inlineRev(pinned, false, "rev_p3"), "rev_1", "the thread's own revision, never another's proposal");
    assert.equal(C.inlineRev({ head_revision: "rev_2" }, true, "rev_p3"), "rev_2");
  });

  test("its drag out hands over the revision its crop shows: the pinned one, a waiting proposal, else the head", () => {
    // A's card pinned on its own rev_1 while B's rev_2 is the head: dragging A's card out stages A's rev_1.
    const pinned = { head_revision: "rev_2", thread_revision: tr(30, 30, 1, true, { id: "rev_1" }) };
    assert.equal(C.dragRev(pinned), "rev_1", "A's revision, not B's head");
    assert.equal(C.dragsLocal(pinned), false, "the file on this computer is B's head: never handed out for A's");
    for (const state of ["rejected", "superseded"]) {
      const gone = { head_revision: "rev_2", thread_revision: tr(30, 30, 1, false, { id: "rev_1", state }) };
      assert.equal(C.dragRev(gone), "rev_1", state);
      assert.equal(C.dragsLocal(gone), false, state);
    }
    // Pinned on the head itself (B's later write a proposal still waiting): the head, and the local file is it.
    const onHead = { head_revision: "rev_1", thread_revision: tr(30, 30, 1, true, { id: "rev_1" }) };
    assert.equal(C.dragRev(onHead), "rev_1");
    assert.equal(C.dragsLocal(onHead), true);
    // Unpinned: the head as it moves; no revision at all: the live file.
    const unpinned = { head_revision: "rev_2", thread_revision: tr(30, 30, 1, false, { id: "rev_1" }) };
    assert.equal(C.dragRev(unpinned), "rev_2");
    assert.equal(C.dragsLocal(unpinned), true);
    assert.equal(C.dragRev({ head_revision: "rev_2" }), "rev_2");
    assert.equal(C.dragRev({}), null);
    assert.equal(C.dragsLocal({}), true);
    // Unpinned with a proposal the head names (`cropRev`): that proposal, never the older head or the file as it stands.
    const own = { head_revision: "rev_1", thread_revision: tr(30, 30, 2, false, { id: "rev_p2", state: "proposed" }) };
    for (const d of [own, { head_revision: "rev_1" }, {}]) {
      assert.equal(C.dragRev(d, "rev_p2"), "rev_p2", "the proposal the crop shows");
      assert.equal(C.dragsLocal(d, "rev_p2"), false, "the file on this computer is not the proposal");
      assert.equal(C.dragRev(d, "rev_p2"), C.inlineRev(d, false, "rev_p2"), "the drag and the crop name one revision");
    }
    // A pin comes first, as in the crop; no proposal named: the head.
    assert.equal(C.dragRev(pinned, "rev_p3"), "rev_1", "the thread's own revision, never another's proposal");
    assert.equal(C.dragsLocal(pinned, "rev_p3"), false);
    for (const none of [null, undefined]) {
      assert.equal(C.dragRev(unpinned, none), "rev_2");
      assert.equal(C.dragsLocal(unpinned, none), true);
    }
    // Wired: the stage's key and address both name `dragRev`, the local file only while the card shows the head, and
    // both are told the proposal the crop shows.
    const card = code(read("thread/DeliverableCard.tsx"));
    const from = card.indexOf("const dragOut = (): DragOut | null => {");
    const body = card.slice(from, card.indexOf("const staging", from));
    assert.ok(from > 0 && body.length > 0, "the card's dragOut");
    assert.match(body, /if \(s && dragsLocal\(d, cropRev\(\)\) && here\(\) && isLocalAbsolutePath\(s\.path\)\) return \{ kind: "local"/);
    assert.match(body, /const rev = dragRev\(d, cropRev\(\)\);/);
    assert.match(body, /key: `dlv:\$\{d\.id\}:\$\{rev \?\? "live"\}`/);
    assert.match(body, /fileAddressOf\(d, rev, "attachment"/);
    assert.doesNotMatch(body, /head_revision/, "never the record's head directly");
  });

  test("m-A: its detail is read again when its pin moves or lifts in place, never on nothing", () => {
    const base = { id: "dlv_1", rev: 7 };
    const pinned = { ...base, thread_revision: tr(30, 30, 1, true, { id: "rev_1" }) };
    const keys = new Set([
      C.detailKey(base),
      C.detailKey(pinned),
      // B's build lifts A's pin: the record's `rev` may not move on A's list, but `other_thread_later` does.
      C.detailKey({ ...base, thread_revision: tr(30, 30, 1, false, { id: "rev_1" }) }),
      // A's own revision turned down in place.
      C.detailKey({ ...base, thread_revision: tr(30, 30, 1, true, { id: "rev_1", state: "rejected" }) }),
      // A newer revision of A's.
      C.detailKey({ ...base, thread_revision: tr(31, 30, 2, true, { id: "rev_3" }) }),
      C.detailKey({ ...base, rev: 8 }),
    ]);
    assert.equal(keys.size, 6, "each change reads the detail again");
    assert.equal(C.detailKey({ ...pinned }), C.detailKey(pinned), "the same pin: the same key, no read");
    const card = code(read("thread/DeliverableCard.tsx"));
    // The pin's key and a change said elsewhere (`deliverableBus.ts`) read the detail again; the newest read wins.
    // Keyed on a memo of the two (m-D): an effect on the bare key would read again on every equal notify.
    assert.match(card, /const detailSeen = createMemo\(\(\) => `\$\{detailKey\(props\.deliverable\)\}\|\$\{changed\(\)\}`\);\s*createEffect\(detailSeen, \(\) => \{\s*const n = \+\+detailAsked;/);
    assert.doesNotMatch(card, /createEffect\(\s*\(\) => `\$\{detailKey\(/, "never an effect on the bare key");
  });

  test("Open still opens the live file; Compare and Review the pinned proposal", () => {
    const card = code(read("thread/DeliverableCard.tsx"));
    const body = card.slice(card.indexOf("export function DeliverableCard("));
    assert.match(body, /const pinned = \(\) => pinnedRevision\(props\.deliverable\);/);
    assert.match(body, /const proposal = \(\) => cardProposal\(pinned\(\), detail\(\)\);/);
    assert.match(body, /const pin = pinned\(\);\s*if \(pin\) return pin;/);
    // A pinned committed build crops its own revision, yet Open opens the live file: only a proposal the head names opens itself.
    assert.match(body, /const r = shownRev\(\);\s*return r && r\.state === "proposed" \? r\.id : null;/);
    assert.match(body, /const rev = compare \? proposal\(\)\?\.id : \(cropRev\(\) \?\? undefined\);/);
    assert.match(body, /rev=\{inlineRev\(props\.deliverable, release\(\), cropRev\(\)\)\}/);
  });
});

describe("listDeliverables hands each record its thread's view", () => {
  test("hydrated from `thread_revisions`; an older hub's list is passed on as it came", async () => {
    const view = tr(30, 30, 1, true);
    let answer = { deliverables: [{ id: "del_a" }, { id: "del_b" }], count: 2, more: false, thread_revisions: { del_a: view } };
    globalThis.__dlp = { read: async () => answer };
    const got = await B.listDeliverables({ thread: "thr_a", limit: 50 });
    assert.deepEqual(got.deliverables, [{ id: "del_a", thread_revision: view }, { id: "del_b" }]);
    assert.equal(got.count, 2);
    answer = { deliverables: [{ id: "del_a" }], count: 1, more: true };
    const old = await B.listDeliverables({ thread: "thr_a" });
    assert.equal(old, answer, "no view: the answer itself");
    assert.equal(old.deliverables[0].thread_revision, undefined);
  });
});

describe("More's quick list", () => {
  test("newest change first; Beside while open beside the thread, else its revision", () => {
    const p = P.placeDeliverables(threeTurns(), [del("del_a", 10), del("del_b", DAY + 10), del("del_c", DAY + 10)], { hasEarlier: false });
    assert.deepEqual(p.all.map((d) => d.id), ["del_c", "del_b", "del_a"]);
    assert.equal(P.quickMeta({ revision_count: 3 }, true), "Beside");
    assert.equal(P.quickMeta({ revision_count: 3 }, false), "Rev 3");
    assert.equal(P.quickMeta({ revision_count: 1 }, false), "");
    assert.equal(P.QUICK_MOST, 8);
  });
});

describe("the wiring", () => {
  const thread = code(read("thread/Thread.tsx"));
  const card = code(read("thread/DeliverableCard.tsx"));

  test("the cards are drawn inside the agent turn, after its blocks and before its failure", () => {
    const turn = thread.slice(thread.indexOf("function AgentTurn("), thread.indexOf("function spoken("));
    const cards = turn.indexOf("<TurnDeliverables thread={props.thread} placed={props.deliverables} host={props.host} />");
    assert.ok(cards > turn.indexOf("</For>") && cards < turn.indexOf("<Show when={failure()}>"), "after the blocks, before the failure");
    assert.match(thread, /deliverables=\{placed\(\)\.at\.get\(t\(\)\.key\)\}/);
  });

  test("the end of the thread holds loose cards only: no list of every file after the last turn", () => {
    assert.doesNotMatch(thread, /\bThreadDeliverables\b/);
    assert.doesNotMatch(card, /export function ThreadDeliverables\b/);
    assert.match(thread, /<LooseDeliverables thread=\{props\.id\} list=\{placed\(\)\.loose\} host=\{layout\.host\} \/>/);
    assert.match(thread, /placeDeliverables\(turns\(\), threadFiles\.list\(\), \{ hasEarlier: !!w\?\.more \}\)/);
  });

  test("read again when a turn settles or a call that writes a file returns, not only every 20s", () => {
    assert.match(thread, /useThreadDeliverables\(\s*tid,\s*\(\) => `\$\{running\(\)\}\|\$\{fileCalls\(\)\}`,\s*undefined,\s*parked,?\s*\)/);
    // At most once a second, the last move always (thread-deliverables-tid.test.mjs runs it).
    assert.match(card, /const spaced = spacedReads\(read\);/);
    assert.match(card, /createEffect\(settle, \(_, was\) => \{\s*if \(was !== undefined && !untrack\(parked\)\) spaced\.soon\(\);/);
    assert.match(card, /const now = keepRecords\(untrack\(list\), fresh\);\s*setList\(\(\) => now\);/);
    // The end of the thread is kept through a card that arrives in the live turn.
    // `placed()` is one of the bottom-follow deps; more may follow it (the live line, computer use, ...).
    assert.match(thread, /\(\) => \[turns\(\), sentAhead\(\), inlineQueued\(\), looseAsks\(\), perchOn\(\), desk\(\), placed\(\)(?:, [\w.]+\(\))*\]/);
  });

  test("a turn's cards keyed by the file and its mode; a folded row opens the file as its card does", () => {
    assert.match(card, /<For each=\{props\.placed \?\? \[\]\} keyed=\{\(p\) => p\.key\}>/);
    // A group in each turn; the one landmark is the loose list's at the end.
    assert.match(card, /<div class="dlc-list" role="group" aria-label="Deliverables">/);
    assert.match(card, /<section class="dlc-list dlc-loose" aria-label="Deliverables">/);
    assert.match(card, /class="act dlc-folded"/);
    // It grows out of the row it was opened from (#41670): the row is its origin, then the file opens as a card's does.
    assert.match(card, /onClick=\{\(e\) => \{\s*captureOrigin\(e\.currentTarget\.closest\("\.dlc-folded"\)\);\s*openDeliverable\(props\.thread, props\.deliverable\.id, props\.host\);\s*\}\}/);
    assert.match(card, /openDeliverable\(props\.thread, props\.deliverable\.id, props\.host, compare, rev\)/);
  });

  test("the shared opening rule: beside from 900px of host, Expanded under it, Full screen on a phone", () => {
    const open = card.slice(card.indexOf("export function openDeliverable("), card.indexOf("export function useThreadDeliverables("));
    assert.match(open, /const roomy = !phone\(\) && \(host\?\.\(\) \?\? 1200\) >= 900;/);
    assert.match(open, /if \(roomy && !compare\) return void openBeside\(thread, \{ target: \{ kind: "deliverable", id \}, \.\.\.\(rev \? \{ rev \} : \{\}\) \}\);/);
    assert.match(open, /go\(\{ project: place\(\)\.project, screen: \{ kind: "deliverable", id,/);
  });

  test("More lists the thread's files and opens them through the same rule; the head adds only the compact Deliverables and files control", () => {
    assert.match(thread, /<For each=\{placed\(\)\.all\.slice\(0, QUICK_MOST\)\} keyed=\{\(d\) => d\.id\}>/);
    assert.match(thread, /value=\{`deliverable:\$\{d\(\)\.id\}`\}/);
    assert.match(thread, /if \(v\.startsWith\("deliverable:"\)\) openDeliverable\(props\.id, v\.slice\("deliverable:"\.length\), layout\.host\);/);
    const head = thread.slice(thread.indexOf('<header class="thh u-trail-h">'), thread.indexOf("</header>", thread.indexOf('<header class="thh u-trail-h">')));
    const menu = head.slice(head.indexOf("<Menu"));
    const before = head.slice(0, head.indexOf("<Menu"));
    // Outside the More menu the head draws its trail, the title, the Deliverables and files control (Wave N13, owner-approved,
    // shown only once the thread has any) and Lineage: no other button for files.
    const tools = before.slice(before.indexOf("</div>"));
    assert.doesNotMatch(tools, /<button/);
    assert.equal((tools.match(/<ThreadAssetsButton\b/g) ?? []).length, 1, "one compact Deliverables and files control");
    assert.match(tools, /<Show when=\{assets\(\)\.length > 0 && !covered\(\)\}>\s*<ThreadAssetsButton /);
    assert.ok(tools.indexOf("<ThreadAssetsButton") < tools.indexOf("{lineageControl()}"), "before Lineage and More");
    assert.equal((head.match(/<MenuTrigger/g) ?? []).length, 1);
    assert.match(before, /\{lineageControl\(\)\}/);
    assert.match(menu, /dlmi/);
    // The files' quiet heading over their rows, nothing to press.
    assert.match(menu, /<div class="mi-lbl" aria-hidden="true">\s*Deliverables\s*<\/div>/);
  });
});

// m-D: Solid 2 effects never compare. A turn's card is updated in place (`keepPlacement`), so its row is handed again
// whenever a sibling in the turn changes: on the bare key each equal notify read the card's detail again. Run here on
// Solid's own client runtime with the app's own key and bus, wired as the card wires them (m-A holds that wiring).
describe("m-D: an equal row handed again reads nothing", () => {
  test("the card's detail: read once per pin and once per change said elsewhere, never for the same row", async () => {
    const solid = await import(SOLID);
    const bus = await load("deliverables/deliverableBus");
    const base = { id: "dlv_1", rev: 7, thread_revision: tr(30, 30, 1, true, { id: "rev_1" }) };
    // Every write notifies, an equal one too.
    const [row, setRow] = solid.createSignal(base, { equals: false });
    const reads = { bare: 0, memo: 0 };
    const dispose = solid.createRoot((d) => {
      const [changed, setChanged] = solid.createSignal(0, { ownedWrite: true });
      solid.createEffect(() => `${C.detailKey(row())}|${changed()}`, () => void reads.bare++);
      const detailSeen = solid.createMemo(() => `${C.detailKey(row())}|${changed()}`);
      solid.createEffect(detailSeen, () => void reads.memo++);
      const id = solid.createMemo(() => row().id);
      solid.createEffect(id, (v) => bus.onDeliverableChanged(v, () => setChanged((n) => n + 1)));
      return d;
    });
    const hand = (r) => (setRow(r), solid.flush());
    /** Said changed: told a microtask later, then the signals settle. */
    const say = async (id) => {
      bus.notifyDeliverableChanged(id);
      await Promise.resolve();
      solid.flush();
    };
    solid.flush();
    assert.deepEqual(reads, { bare: 1, memo: 1 }, "one read on mount");
    for (let i = 0; i < 3; i++) hand({ ...base, name: `sibling ${i}`, thread_revision: { ...base.thread_revision, latest: { ...base.thread_revision.latest } } });
    assert.equal(reads.memo, 1, "the same pin handed again three times: no read");
    assert.equal(reads.bare, 4, "the bare key reads every time (what the memo closes)");
    // The pin lifts in place: one read, and none for the same row after it.
    const lifted = { ...base, thread_revision: { ...base.thread_revision, other_thread_later: false } };
    hand(lifted);
    assert.equal(reads.memo, 2, "a moved pin: one read");
    hand({ ...lifted });
    assert.equal(reads.memo, 2);
    // Said changed elsewhere with the row as it was: one read each time; another file's change, none.
    await say("dlv_1");
    assert.equal(reads.memo, 3, "a change said elsewhere: one read");
    await say("dlv_1");
    assert.equal(reads.memo, 4, "said again: one more");
    await say("dlv_2");
    hand({ ...lifted });
    assert.equal(reads.memo, 4, "another file's change, or the same row after it: no read");
    dispose();
    solid.flush();
    assert.equal(bus.listenerCount("dlv_1"), 0, "the card gone, nothing listens");
  });
});
