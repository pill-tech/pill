// A notice's files in the Inbox's rows, live (waves/active #56865): what a row reads its files again by
// (`noticePinsKey`), whether it delivers any before they are read (`pinsComing`), and the read itself (`useNoticePins`):
// again when that key moves and never for anything else on the row, a late answer never over a newer one's, the files
// known staying when a read fails, and never one notice's files on another. The rows and the sheet in a real page: `notice-pins-live-e2e.test.mjs`.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { noticePinsKey, pinsComing } = await load("asks/askPin");

describe("what a notice's row says of its files", () => {
  test("the key moves with the pins alone, where the hub keeps their count", () => {
    const row = { rev: 7, pins_rev: 7, pinned_deliverables_count: 1 };
    assert.equal(noticePinsKey(row), "7|1");
    assert.equal(noticePinsKey({ ...row, rev: 9 }), noticePinsKey(row), "another change to the row is no reason to read");
    assert.notEqual(noticePinsKey({ ...row, pins_rev: 8 }), noticePinsKey(row), "V2 pinned over V1: as many files, read again");
    assert.notEqual(noticePinsKey({ ...row, pinned_deliverables_count: 2 }), noticePinsKey(row));
    assert.equal(noticePinsKey({ rev: 3, pinned_deliverables_count: 0 }), "0|0", "never pinned: `pins_rev` is left out");
  });
  test("an older hub's row, with no count: its revision", () => {
    assert.equal(noticePinsKey({ rev: 3 }), "row|3");
    assert.notEqual(noticePinsKey({ rev: 4 }), noticePinsKey({ rev: 3 }));
    assert.equal(noticePinsKey({}), "row|");
  });
  test("files are coming only where the row says some are", () => {
    assert.equal(pinsComing({ pinned_deliverables_count: 2 }), true);
    for (const row of [{ pinned_deliverables_count: 0 }, {}, null, undefined, { pinned_deliverables_count: "x" }]) assert.equal(pinsComing(row), false);
  });
});

// The browser's Solid, so effects run (Node's export is the server build).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
globalThis.__noticePins = {};
const none = (...names) => `const ${names.map((n) => `${n} = () => null`).join(", ")};`;
const { useNoticePins } = await load("asks/NoticeDetailSheet", {
  "solid-js": `import { For, Show, createEffect, createMemo, createSignal } from ${JSON.stringify(SOLID)};`,
  "../model": none("useModel"),
  "../sync": `const link = () => globalThis.__noticePins.link(); ${none("useRow")}`,
  "../features": none("hasFeature"),
  "../thread/messageable": none("canMessageThread"),
  "../route": none("go", "openThread", "phone"),
  "../md/Words": none("Words"),
  "../kit/Button": none("Btn"),
  "../kit/Sheet": none("Sheet"),
  "../kit/say": none("ago"),
  "../CopyId": none("CopyIdButton"),
  "../ui": none("Ic", "ProjectIcon", "cap", "str"),
  "./NoticeView": "const pinsOfNotice = (id) => globalThis.__noticePins.read(id), samePins = (a, b) => a.length === b.length && a.every((p, i) => p.deliverable === b[i].deliverable && p.revision === b[i].revision);",
  "./LinkCard": none("LinkCard"),
  "./NewDeviceCard": none("NewDeviceCard", "NewDeviceNote", "useNewDevice"),
  "./SignOutNewDevice": none("SignOutNewDevice", "dismissBlockWords", "useDismissBlock"),
  "./noticeAttachments": none("linkName", "noticeLinks", "noticePrimaryLink", "safeWeb"),
  "./NoticeCommentBox": none("CommentButton", "NoticeCommentBox", "createNoticeComment"),
  "./mobileInbox": none("metaWords", "noticeSheetParts"),
  "../shell/threadOrder": none("shortAgo"),
  "./noticeRow": none("isPastNotice"),
});

const settle = async () => {
  for (let i = 0; i < 10; i++) {
    solid.flush();
    await new Promise((r) => setTimeout(r, 0));
  }
};
const file = (deliverable, revision = "r1") => ({ deliverable, revision });

/** One row's read: every read asked, each answered (or refused) when the test says. */
async function row(first, seen = []) {
  const [n, setN] = solid.createSignal(first, { ownedWrite: true });
  const [link, setLink] = solid.createSignal(0, { ownedWrite: true });
  const reads = [];
  Object.assign(globalThis.__noticePins, { link, read: (id) => new Promise((done, failed) => reads.push({ id, done, failed })) });
  let pins;
  const dispose = solid.createRoot((d) => {
    pins = useNoticePins(() => n().id, () => noticePinsKey(n()));
    solid.createEffect(pins, (p) => void seen.push(p));
    return d;
  });
  await settle();
  return { reads, pins, dispose, set: (o) => (setN((was) => ({ ...was, ...o })), settle()), reconnect: () => (setLink((v) => v + 1), settle()) };
}

describe("useNoticePins", () => {
  test("a file pinned on a notice already listed is read at once, and nothing else on its row reads", async () => {
    const r = await row({ id: "ntc_1", rev: 1, pinned_deliverables_count: 0 });
    assert.equal(r.reads.length, 1);
    assert.equal(r.pins(), undefined, "not known while first read");
    r.reads[0].done([]);
    await settle();
    assert.deepEqual(r.pins(), []);
    await r.set({ rev: 2, text: "Edited" });
    assert.equal(r.reads.length, 1, "the row's own change reads nothing");
    await r.set({ rev: 3, pins_rev: 3, pinned_deliverables_count: 1 });
    assert.equal(r.reads.length, 2, "one read for the pin");
    r.reads[1].done([file("del_a")]);
    await settle();
    assert.deepEqual(r.pins(), [file("del_a")]);
    // V2 over V1: as many files, another revision.
    await r.set({ rev: 4, pins_rev: 4 });
    assert.deepEqual(r.pins(), [file("del_a")], "the file known stays while it is read again");
    r.reads[2].done([file("del_a", "r2")]);
    await settle();
    assert.deepEqual(r.pins(), [file("del_a", "r2")]);
    r.dispose();
  });

  test("a read answered after a later one was asked says nothing, whichever way it ends", async () => {
    const r = await row({ id: "ntc_1", rev: 1, pinned_deliverables_count: 0 });
    await r.set({ rev: 2, pins_rev: 2, pinned_deliverables_count: 1 });
    await r.set({ rev: 3, pins_rev: 3, pinned_deliverables_count: 2 });
    assert.equal(r.reads.length, 3);
    r.reads[2].done([file("del_a"), file("del_b")]);
    await settle();
    r.reads[0].done([]);
    r.reads[1].failed(new Error("late"));
    await settle();
    assert.deepEqual(r.pins(), [file("del_a"), file("del_b")]);
    r.dispose();
  });

  test("a read that fails keeps the files known, and says none only when none were ever read", async () => {
    const r = await row({ id: "ntc_1", rev: 1, pins_rev: 1, pinned_deliverables_count: 1 });
    r.reads[0].done([file("del_a")]);
    await settle();
    const drawn = r.pins();
    await r.reconnect();
    assert.equal(r.reads.length, 2, "the line back reads again");
    r.reads[1].failed(new Error("offline"));
    await settle();
    assert.equal(r.pins(), drawn);
    // Read again the same: the very same list, so nothing is drawn again.
    await r.reconnect();
    r.reads[2].done([file("del_a")]);
    await settle();
    assert.equal(r.pins(), drawn);
    r.dispose();
    const cold = await row({ id: "ntc_2", rev: 1, pinned_deliverables_count: 0 });
    cold.reads[0].failed(new Error("offline"));
    await settle();
    assert.deepEqual(cold.pins(), []);
    cold.dispose();
  });

  test("another notice's files are never the last one's; the same notice's stay while they are read again", async () => {
    const seen = [];
    const r = await row({ id: "ntc_1", rev: 1, pins_rev: 1, pinned_deliverables_count: 1 }, seen);
    r.reads[0].done([file("del_a")]);
    await settle();
    seen.length = 0;
    await r.set({ rev: 2, pins_rev: 2 });
    assert.deepEqual([r.pins(), seen], [[file("del_a")], []], "read again for its own pins: nothing blinks");
    // Another notice, its row's key the same: not known, and what was asked for the last one says nothing.
    await r.set({ id: "ntc_2" });
    assert.equal(r.reads.at(-1).id, "ntc_2");
    assert.equal(r.pins(), undefined);
    r.reads[1].done([file("del_a", "r2")]);
    await settle();
    assert.equal(r.pins(), undefined, "a late answer for the last notice");
    r.reads[2].failed(new Error("offline"));
    await settle();
    assert.deepEqual(r.pins(), [], "its own read failed: none, never the last one's");
    r.dispose();
  });

  test("an older hub's row reads again as its revision moves", async () => {
    const r = await row({ id: "ntc_1", rev: 1 });
    await r.set({ rev: 2 });
    assert.equal(r.reads.length, 2);
    r.dispose();
  });
});
