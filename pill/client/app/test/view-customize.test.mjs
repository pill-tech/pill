// A View's settings on the app's side (views/customize.ts, sidebar-pages/customize.ts): which of the values kept hold, as
// the hub reads them; what a press sends, one change at a time over the revision it was read at, and what goes back when
// one is refused; the options read from a View's data; words with nothing hidden in them; and the panel's room. The panel
// itself, and the View's frame left alone by it, are in view-customize-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./appearance-lib.mjs";
import { load as loadWith } from "./ts.mjs";
import { flush } from "../node_modules/solid-js/dist/solid.js";

const S = await load("sidebar-pages/customize.ts");
const C = await load("views/customize.ts");

const start = { id: "start", at: "show", type: "choice", label: "Opens on", options: [["all", "All"], ["proof", "Needs proof"]], default: "all", was: ["tab"] };
const columns = { id: "columns", at: "layout", type: "set", order: true, label: "Columns", options: [["checks", "Checks"], ["rollback", "Rollback"], ["owner", "Owner"]], default: ["checks", "rollback"] };
const sections = { id: "sections", at: "layout", type: "set", label: "Sections", options: [["a", "A"], ["b", "B"], ["c", "C"]], default: ["a", "b"] };
const owners = { id: "owners", at: "show", type: "set", label: "Owners", from: { slot: "matrix", field: "owner" }, default: [] };
const stale = { id: "stale", at: "show", type: "number", label: "Stale after", unit: "days", min: 1, max: 90, default: 14 };
const dense = { id: "dense", at: "badge", type: "toggle", label: "Dense", default: false };
const note = { id: "note", at: "show", type: "text", label: "Note", default: "" };
const all = [start, columns, sections, owners, stale, dense, note];

test("which of the values kept hold for a version: by an id or an earlier one, never what it takes no more", () => {
  assert.deepEqual(S.chosen(all, { values: {} }), {});
  assert.deepEqual(S.chosen(all, { values: { tab: "proof", stranger: 1 } }), { start: "proof" }, "renamed");
  assert.deepEqual(S.chosen(all, { values: { tab: "proof", start: "all" } }), { start: "all" }, "its own id first");
  assert.deepEqual(S.chosen(all, { values: { start: "gone", stale: 900, dense: "yes", note: 3 } }), {});
  assert.deepEqual(S.chosen(all, { values: { columns: ["owner", "gone", "checks"], sections: ["gone"] } }), { columns: ["owner", "checks"] }, "a list keeps what is left of it, none left is its default");
  assert.deepEqual(S.chosen(all, { values: { owners: ["Ana", "Bo"] } }), { owners: ["Ana", "Bo"] }, "values of data are any short text");
  assert.deepEqual(S.chosen(all, { values: { owners: ["Ana", "Ana"] } }), {});
  assert.deepEqual(S.chosen([{ ...dense, id: "constructor" }], { values: {} }), {}, "never what every object has");
});

test("a renamed setting is as it was chosen last, whichever name that was under: the hub's own cases", () => {
  // `the_later_choice_of_a_renamed_setting_holds`, sidebar_page_customize.rs.
  const board = [{ ...start, was: ["tab", "first"] }];
  const values = { start: "all", tab: "proof" };
  for (const [revs, holds] of [
    [{ start: 1, tab: 2 }, { start: "proof" }],
    [{ start: 2, tab: 1 }, { start: "all" }],
    [{ tab: 1 }, { start: "proof" }],
    [{ start: 1 }, { start: "all" }],
    [{ start: 1, tab: 1 }, { start: "all" }],
    // Put back since, under an id with no value now.
    [{ start: 1, tab: 2, first: 3 }, {}],
    [{ start: 3, tab: 2, first: 3 }, { start: "all" }],
  ])
    assert.deepEqual(S.chosen(board, { values, revs }), holds, JSON.stringify(revs));
  assert.deepEqual(S.chosen(board, { values: {}, revs: { start: 1 } }), {});
  assert.deepEqual(S.chosen(board, { values: { tab: "all", first: "proof" } }), { start: "all" }, "a hub that says none: its own id's, then as listed");
});

test("the groups are the panel's three, in its order, an empty one left out", () => {
  assert.deepEqual(C.groupsIn(all).map((g) => [g.at, g.controls.map((c) => c.id)]), [["show", ["start", "owners", "stale", "note"]], ["layout", ["columns", "sections"]], ["badge", ["dense"]]]);
  assert.deepEqual(C.groupsIn([dense]).map((g) => g.at), ["badge"]);
  assert.deepEqual(C.groupsIn([]), []);
});

test("whether anything differs from its default: an order counts only where it is the member's", () => {
  assert.equal(C.changed(all, {}), false);
  assert.equal(C.changed(all, { sections: ["b", "a"] }), false);
  assert.equal(C.changed(all, { columns: ["rollback", "checks"] }), true);
  assert.equal(C.changed(all, { dense: true }), true);
  assert.equal(C.changed(all, { sections: [] }), true);
});

test("a list's option put in or out, and moved", () => {
  assert.deepEqual(C.toggled(sections, ["c"], "a"), ["a", "c"], "as the View lists them");
  assert.deepEqual(C.toggled(columns, ["owner"], "checks"), ["owner", "checks"], "at the end of the member's own order");
  assert.deepEqual(C.toggled(sections, ["a", "c"], "a"), ["c"]);
  assert.deepEqual(C.movedTo(["a", "b", "c"], 0, 2), ["b", "c", "a"]);
  assert.deepEqual(C.movedTo(["a", "b", "c"], 2, 0), ["c", "a", "b"]);
  assert.deepEqual(C.movedTo(["a", "b", "c"], 0, -1), ["a", "b", "c"]);
  assert.deepEqual(C.movedTo(["a", "b"], 1, 9), ["a", "b"]);
});

test("a number is held to its bounds and its own step", () => {
  assert.equal(C.stepOf(stale), 1);
  assert.equal(C.stepOf({ ...stale, min: 0.25, default: 1 }), 0.01);
  assert.equal(C.numberIn(stale, 0), 1);
  assert.equal(C.numberIn(stale, 900), 90);
  assert.equal(C.numberIn(stale, 7.6), 8);
  assert.equal(C.numberIn({ ...stale, default: 0.5, min: undefined, max: undefined }, 0.1 + 0.2), 0.3);
  assert.equal(C.numberIn(stale, Number.NaN), null);
});

test("a View's words are drawn with nothing hidden or turned round in them", () => {
  assert.equal(C.plainLabel("Ow\u200bner\u202e s\u2066\ufeff"), "Owner s");
  for (const c of ["\u202a", "\u202b", "\u202c", "\u202d", "\u202e", "\u2066", "\u2067", "\u2068", "\u2069", "\u200e", "\u200f", "\u200b", "\u200c", "\u200d", "\ufeff"]) assert.equal(C.plainLabel(`a${c}b`), "ab", c.codePointAt(0).toString(16));
  assert.equal(C.plainLabel("\u200b\u202e", "start on"), "start on", "nothing left: what it is called instead");
  assert.equal(C.optionName({ ...start, options: [["x", "\u202eX"]] }, "x"), "X");
  assert.equal(C.optionName(owners, "Ana\u200f"), "Ana");
});

test("options read from a View's data: distinct short text, at most a hundred; an answer's rows wherever it keeps them", () => {
  const rows = [{ owner: "Ana" }, { owner: "Bo" }, { owner: "Ana" }, { owner: "" }, { owner: null }, { owner: { x: 1 } }, { owner: 7 }, { owner: ["Cy", "Bo"] }, { owner: "x".repeat(81) }, { owner: "\u200b" }, {}];
  assert.deepEqual(C.valuesIn(rows, "owner"), ["Ana", "Bo", "7", "Cy"]);
  assert.deepEqual(C.valuesIn(rows, "constructor"), []);
  assert.equal(C.valuesIn(Array.from({ length: 300 }, (_, i) => ({ owner: `o${i}` })), "owner").length, 100);
  for (const data of [rows, { items: rows, next: null }, { rows }, { as_of: "today", services: rows }]) assert.equal(C.rowsIn(data).length, rows.length);
  for (const data of [null, undefined, 3, "x", {}, { a: [1, 2] }]) assert.deepEqual(C.rowsIn(data), []);
});

test("the options shown keep what was chosen and is there no more, so it can be let go; an own order leads with what is chosen", () => {
  const ready = (values) => ({ state: "ready", values });
  assert.deepEqual(C.shownOptions(owners, ready(["Ana", "Bo"]), ["Zed"]), ["Ana", "Bo", "Zed"]);
  assert.deepEqual(C.shownOptions(owners, { state: "unavailable" }, ["Zed"]), ["Zed"]);
  assert.deepEqual(C.shownOptions(owners, { state: "loading" }, []), []);
  assert.deepEqual(C.shownOptions(columns, { state: "loading" }, ["owner", "checks"]), ["owner", "checks", "rollback"]);
});

// ------------------------------------------------------------------------------------------------ the queue

/** A change as the hub settles and keeps it (`Block::settle`, `customize` and `SidebarPageCustom::note`): what is kept after, or null for none made. */
function taken(kept, { set = {}, clear = false }) {
  const out = Object.fromEntries(Object.entries(set).flatMap(([id, v]) => [...(all.find((c) => c.id === id)?.was ?? []).map((was) => [was, null]), [id, v]]));
  const values = clear ? {} : { ...kept.values };
  for (const [id, v] of Object.entries(out)) v === null ? delete values[id] : (values[id] = v);
  const at = (id) => kept.revs?.[id] ?? 0;
  const outdone = Math.max(0, ...Object.keys(kept.revs ?? {}).filter((id) => (clear ? (out[id] ?? null) === null : out[id] === null)).map(at));
  if (JSON.stringify(values) === JSON.stringify(kept.values) && !Object.entries(out).some(([id, v]) => v !== null && outdone > at(id))) return null;
  const rev = kept.rev + 1;
  const revs = clear ? {} : { ...kept.revs };
  for (const id of [...Object.keys(out).filter((id) => out[id] !== null), ...Object.keys(kept.values).filter((id) => !(id in values))]) revs[id] = rev;
  // One put back is remembered only while an older value could come back in its place.
  const oldest = Math.min(...Object.keys(values).map((id) => revs[id] ?? 0));
  for (const id of Object.keys(revs)) if (!(id in values) && revs[id] <= oldest) delete revs[id];
  return { values, rev, ...(Object.keys(values).length && Object.keys(revs).length ? { revs } : {}) };
}

/** A row and a hub that takes, refuses or holds what it is sent. `lag`: how many looks at the row it takes to say a change made. */
function hub(values = {}, rev = 3, revs = undefined) {
  const row = { values: { ...values }, rev, ...(revs ? { revs } : {}) };
  let kept = structuredClone(row);
  const sent = [];
  const why = [];
  let hold = null;
  let refuse = null;
  let lag = 0;
  let behind = null;
  const say = (now) => (delete row.revs, Object.assign(row, structuredClone(now)));
  const tell = () => {
    if (!lag) return void say(kept);
    behind = { left: lag, to: structuredClone(kept) };
  };
  const settings = C.makeSettings({
    row: () => structuredClone(row),
    send: async (change) => {
      sent.push(structuredClone(change));
      if (hold) await hold.promise;
      if (refuse) {
        const why = refuse;
        refuse = null;
        return { ok: false, why };
      }
      if (change.expected_rev !== kept.rev) return { ok: false, why: "conflict", conflict: true };
      const next = taken(kept, change);
      if (next) (kept = next), tell();
      return { ok: true };
    },
    refused: (w) => why.push(w),
    wait: () =>
      new Promise((r) =>
        setImmediate(() => {
          if (behind && --behind.left <= 0) say(behind.to), (behind = null);
          r();
        }),
      ),
  });
  // A signal set is read back once it settles.
  const now = () => (flush(), S.chosen(all, settings.values(structuredClone(row))));
  const settled = async () => {
    for (let i = 0; i < 1000 && (flush(), settings.busy()); i++) await new Promise((r) => setImmediate(r));
    assert.equal(settings.busy(), false);
  };
  return {
    row, sent, why, settings, now, settled,
    kept: () => kept.values,
    /** Another device's change, taken by the hub now: of these, or every one put back. */
    other: (set) => ((kept = taken(kept, set === "reset" ? { clear: true } : { set }) ?? kept), tell()),
    lagging: (n) => (lag = n),
    holding: () => (hold = Promise.withResolvers()),
    go: () => (hold?.resolve(), (hold = null)),
    /** The next one it is sent is refused, for `w`. */
    refusing: (w) => (refuse = w),
  };
}

test("a change is drawn at once, sent over the revision read, and its default is let go of rather than kept", async () => {
  const h = hub({}, 3);
  h.settings.set(start, "proof");
  assert.deepEqual(h.now(), { start: "proof" });
  await h.settled();
  assert.deepEqual(h.sent, [{ set: { start: "proof" }, expected_rev: 3 }]);
  h.settings.set(start, "all");
  assert.deepEqual(h.now(), {});
  await h.settled();
  assert.deepEqual(h.sent.at(-1), { set: { start: null }, expected_rev: 4 });
  h.settings.set(stale, 900);
  h.settings.set(owners, ["Ana", "Ana"]);
  assert.equal(h.sent.length, 2, "a value it does not take is never sent");
  assert.deepEqual(h.why, []);
});

test("changes made while one is out wait, fold into one, and go over the revision it made", async () => {
  const h = hub({}, 0);
  h.holding();
  h.settings.set(start, "proof");
  h.settings.set(dense, true);
  h.settings.set(stale, 20);
  h.settings.set(stale, 21);
  assert.deepEqual(h.now(), { start: "proof", stale: 21, dense: true });
  assert.equal(h.sent.length, 1);
  h.go();
  await h.settled();
  assert.deepEqual(h.sent, [{ set: { start: "proof" }, expected_rev: 0 }, { set: { dense: true, stale: 21 }, expected_rev: 1 }]);
  assert.deepEqual(h.why, []);
  assert.deepEqual(h.now(), { start: "proof", stale: 21, dense: true });
});

test("refused, what it drew goes back and why is said; what was changed since goes on", async () => {
  const h = hub({ start: "proof" }, 5);
  h.holding();
  h.settings.set(start, "all");
  h.settings.set(dense, true);
  assert.deepEqual(h.now(), { dense: true });
  h.refusing("Not saved");
  h.go();
  await h.settled();
  assert.deepEqual(h.why, ["Not saved"]);
  assert.deepEqual(h.now(), { start: "proof", dense: true });
  assert.deepEqual(h.kept(), { start: "proof", dense: true });
});

test("another's change taken first: what it left alone goes again over it, and what waited too, however late the row says it", async () => {
  for (const lag of [0, 3]) {
    const h = hub({}, 5);
    h.lagging(lag);
    h.holding();
    h.settings.set(start, "proof");
    h.settings.set(dense, true);
    h.settings.set(stale, 20);
    h.other({ note: "theirs" });
    h.go();
    await h.settled();
    assert.deepEqual(h.why, [], `lag ${lag}`);
    assert.deepEqual(h.kept(), { note: "theirs", start: "proof", dense: true, stale: 20 }, `lag ${lag}`);
    assert.deepEqual(h.now(), h.kept());
    assert.deepEqual(h.sent.map((c) => c.expected_rev), [5, 6, 7], "never twice over a revision known to be spent");
  }
});

test("a setting both changed is the other's, and said; the rest of the same change goes on", async () => {
  const h = hub({}, 5);
  h.lagging(2);
  h.holding();
  h.settings.set(note, "first");
  h.settings.set(start, "proof");
  h.settings.set(stale, 20);
  h.go();
  await h.settled();
  h.holding();
  h.settings.set(note, "mine");
  h.other({ note: "theirs" });
  h.go();
  await h.settled();
  assert.deepEqual(h.why, ["conflict"]);
  assert.deepEqual(h.now(), { note: "theirs", start: "proof", stale: 20 });
  // Under a name the setting had before, too.
  const g = hub({}, 1);
  g.holding();
  g.settings.set(start, "proof");
  g.other({ tab: "all" });
  g.go();
  await g.settled();
  assert.deepEqual(g.why, ["conflict"]);
  assert.deepEqual(g.now(), { start: "all" });
});

test("a conflict the row never explains is a refusal: said once, and nothing goes on trying", async () => {
  const h = hub({}, 5);
  h.lagging(100_000);
  h.other({ note: "theirs" });
  h.settings.set(dense, true);
  await h.settled();
  assert.equal(h.sent.length, 1);
  assert.deepEqual(h.why, ["conflict"]);
  assert.deepEqual(h.now(), {});
});

test("a change refused as it was made again is not said twice", async () => {
  const h = hub({}, 1);
  h.holding();
  h.settings.set(stale, 20);
  h.settings.set(stale, 25);
  h.other({ note: "theirs" });
  h.go();
  await h.settled();
  assert.deepEqual(h.why, []);
  assert.deepEqual(h.now(), { stale: 25, note: "theirs" });
});

test("a send that fails is a refusal: nothing it drew is left, and the next change goes", async () => {
  let fails = true;
  const row = { values: {}, rev: 1 };
  const [sent, why] = [[], []];
  const settings = C.makeSettings({
    row: () => structuredClone(row),
    send: async (change) => {
      if (fails) throw new Error("no line");
      sent.push(change);
      row.values = change.set;
      row.rev++;
      return { ok: true };
    },
    refused: (w) => why.push(w),
    wait: () => new Promise((r) => setImmediate(r)),
  });
  const rest = async () => {
    for (let i = 0; i < 100 && (flush(), settings.busy()); i++) await new Promise((r) => setImmediate(r));
    assert.equal(settings.busy(), false);
  };
  settings.set(dense, true);
  await rest();
  assert.deepEqual(why, [""]);
  assert.deepEqual(settings.values(row), { values: {} });
  fails = false;
  settings.set(stale, 3);
  await rest();
  assert.deepEqual(sent, [{ set: { stale: 3 }, expected_rev: 1 }]);
});

test("a setting kept under a name it had before is put back at once, and stays so until the row lets that name go", async () => {
  const h = hub({ tab: "proof" }, 1);
  h.lagging(3);
  assert.deepEqual(h.now(), { start: "proof" });
  h.settings.set(start, "all");
  assert.deepEqual(h.now(), {});
  assert.deepEqual(h.sent, [{ set: { start: null }, expected_rev: 1 }], "the hub lets the old name go itself");
  // Taken, and not said by the row yet: the old name never shows again, and the next change waits for the row.
  h.settings.set(dense, true);
  for (let i = 0; i < 2; i++) await new Promise((r) => setImmediate(r)), assert.deepEqual(h.now(), { dense: true });
  await h.settled();
  assert.deepEqual(h.sent.map((c) => c.expected_rev), [1, 2]);
  assert.deepEqual(h.why, []);
  assert.deepEqual(h.now(), { dense: true });
});

test("a change made here is the newest there is, whatever the row says of an earlier name", async () => {
  const h = hub({ start: "all", tab: "proof" }, 9, { start: 3, tab: 8 });
  assert.deepEqual(h.now(), { start: "proof" });
  h.holding();
  h.settings.set(start, "all");
  assert.deepEqual(h.now(), {});
  h.go();
  await h.settled();
});

test("a value picked again over an earlier name's later reset stays as picked, and the next change waits for the row to say it", async () => {
  // Kept as `proof` at 2, then put back under its old name at 5: at its default, as the hub reads it.
  const h = hub({ start: "proof", stale: 30 }, 5, { stale: 1, start: 2, tab: 5 });
  h.lagging(4);
  assert.deepEqual(h.now(), { stale: 30 });
  h.settings.set(start, "proof");
  h.settings.set(dense, true);
  for (let i = 0; i < 4; i++) await new Promise((r) => setImmediate(r)), assert.deepEqual(h.now(), { start: "proof", stale: 30, dense: true }, `look ${i}`);
  await h.settled();
  assert.deepEqual(h.sent, [{ set: { start: "proof" }, expected_rev: 5 }, { set: { dense: true }, expected_rev: 6 }]);
  assert.deepEqual(h.why, []);
  assert.deepEqual(h.now(), { start: "proof", stale: 30, dense: true });
});

test("a value picked again that changes nothing there is over at once, an earlier name's older reset still remembered", async () => {
  const h = hub({ start: "proof", stale: 30 }, 6, { stale: 1, tab: 5, start: 6 });
  let looks = 0;
  h.settings.set(start, "proof");
  while ((flush(), h.settings.busy())) looks++, await new Promise((r) => setImmediate(r));
  assert.ok(looks < 20, `${looks} looks`);
  assert.equal(h.row.rev, 6);
  assert.deepEqual(h.why, []);
});

test("two devices making the same change: the second is as it asked, and nothing is said", async () => {
  const both = async (mine, theirs, from = {}, more = () => {}) => {
    const h = hub(from, 5);
    h.lagging(2);
    h.holding();
    mine(h.settings);
    more(h.settings);
    h.other(theirs);
    h.go();
    await h.settled();
    assert.deepEqual(h.why, []);
    return h;
  };
  const one = await both((s) => s.set(start, "proof"), { start: "proof" });
  assert.equal(one.sent.length, 1, "nothing left to send again");
  assert.deepEqual(one.now(), { start: "proof" });
  // What waited behind it goes on.
  const more = await both((s) => s.set(start, "proof"), { start: "proof" }, {}, (s) => s.set(dense, true));
  assert.deepEqual(more.now(), { start: "proof", dense: true });
  // Put back by both; the same options in another order, for a setting that has none; every one reset by both.
  assert.deepEqual((await both((s) => s.set(start, "all"), { start: null }, { start: "proof", stale: 3 })).now(), { stale: 3 });
  assert.deepEqual((await both((s) => s.set(sections, ["c", "a"]), { sections: ["a", "c"] })).now(), { sections: ["a", "c"] });
  assert.deepEqual((await both((s) => s.reset(all), "reset", { start: "proof", stale: 3 })).now(), {});
});

test("a setting another device chose again as it was is the other's; one whose old reset it only let be forgotten is not", async () => {
  // Changed there and changed back, while something else was picked here.
  const h = hub({ note: "kept", stale: 30 }, 5, { stale: 1, note: 2 });
  h.holding();
  h.settings.set(note, "mine");
  h.other({ note: "theirs" });
  h.other({ note: "kept" });
  h.go();
  await h.settled();
  assert.deepEqual(h.why, ["conflict"], "back at the same value, and chosen since");
  assert.deepEqual(h.now(), { note: "kept", stale: 30 });
  // Their change of the oldest value kept lets the old name's reset be forgotten: no change of this setting.
  const g = hub({ start: "all", stale: 30 }, 5, { stale: 1, start: 5, tab: 4 });
  g.holding();
  g.settings.set(start, "proof");
  g.other({ stale: 40 });
  assert.equal(Object.hasOwn(g.row.revs, "tab"), false);
  g.go();
  await g.settled();
  assert.deepEqual(g.why, []);
  assert.deepEqual(g.now(), { start: "proof", stale: 40 });
});

test("Reset settings clears every one in one change; its Undo puts them back until something else is changed", async () => {
  const h = hub({ start: "proof", stale: 30 }, 7);
  const undo = h.settings.reset(all);
  assert.deepEqual(h.now(), {});
  await h.settled();
  assert.deepEqual(h.sent, [{ clear: true, expected_rev: 7 }]);
  undo();
  assert.deepEqual(h.now(), { start: "proof", stale: 30 });
  await h.settled();
  assert.deepEqual(h.sent.at(-1), { set: { start: "proof", stale: 30 }, expected_rev: 8 });
  // Reset over a change still out: that one is what Undo puts back.
  h.holding();
  h.settings.set(dense, true);
  const again = h.settings.reset(all);
  h.go();
  await h.settled();
  assert.deepEqual(h.now(), {});
  again();
  await h.settled();
  assert.deepEqual(h.now(), { start: "proof", stale: 30, dense: true });
  // A value picked since is not written over.
  const late = h.settings.reset(all);
  h.settings.set(stale, 5);
  late();
  await h.settled();
  assert.deepEqual(h.now(), { stale: 5 });
  assert.deepEqual(h.why, []);
});

test("Reset leaves what is kept for a setting this version has not, which an Undo could not put back", async () => {
  const h = hub({ tab: "proof", stale: 30, left_behind: 1 }, 7);
  const undo = h.settings.reset(all);
  await h.settled();
  assert.deepEqual(h.sent, [{ set: { start: null, stale: null }, expected_rev: 7 }]);
  assert.deepEqual(h.kept(), { left_behind: 1 });
  undo();
  await h.settled();
  assert.deepEqual(h.kept(), { left_behind: 1, start: "proof", stale: 30 });
});

test("a Reset refused is always said, with changes waiting behind it, which go on", async () => {
  const h = hub({ start: "proof", stale: 30 }, 7);
  h.lagging(2);
  h.holding();
  h.settings.reset(all);
  h.settings.set(dense, true);
  h.other({ note: "theirs" });
  h.go();
  await h.settled();
  assert.deepEqual(h.why, ["conflict"]);
  assert.deepEqual(h.now(), { start: "proof", stale: 30, note: "theirs", dense: true });
});

test("a Reset with nothing kept any more is over at once: the change after it does not wait it out", async () => {
  const h = hub({}, 4);
  let looks = 0;
  const { settings } = h;
  settings.reset(all);
  settings.set(dense, true);
  while ((flush(), settings.busy())) looks++, await new Promise((r) => setImmediate(r));
  assert.ok(looks < 20, `${looks} looks`);
  assert.deepEqual(h.kept(), { dense: true });
});

// ------------------------------------------------------------------------------------------------ its room

test("the panel is 400px beside the View, 360 to half when dragged, and folds the sidebar while the View would be under 900", () => {
  assert.equal(C.panelWidth(1180, null), 400);
  assert.equal(C.panelWidth(1180, 100), 360);
  assert.equal(C.panelWidth(1180, 900), 590);
  assert.equal(C.panelWidth(700, 900), 360, "never under its least");
  // 1440: the sidebar (288) and the rail (52) leave 1100, less 400 is 700.
  assert.equal(C.foldsFor(1440, 340, null), true);
  assert.equal(C.foldsFor(1920, 436, null), false);
  assert.equal(C.foldsFor(1920, 436, 640), true, "dragged wider, the sidebar goes");
  const [left, host] = [100, 1000];
  assert.equal(C.widthAt(left + 600, left, host, false), 400);
  assert.equal(C.widthAt(left + 400, left, host, true), 400);
  assert.equal(C.widthAt(left + 990, left, host, false), 360);
  assert.equal(C.widthAfter(400, "ArrowLeft", false, false), 416);
  assert.equal(C.widthAfter(400, "ArrowLeft", false, true), 384);
  assert.equal(C.widthAfter(400, "ArrowRight", true, false), 352);
  assert.equal(C.widthAfter(500, "Home", false, false), 400);
  assert.equal(C.widthAfter(400, "a", false, false), null);
  const kept = new Map();
  const store = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), removeItem: (k) => void kept.delete(k) };
  assert.equal(C.savedWidth(store), null);
  C.saveWidth(store, 512.4);
  assert.equal(C.savedWidth(store), 512);
  C.saveWidth(store, null);
  assert.equal(C.savedWidth(store), null);
  assert.equal(C.savedWidth({ getItem: () => "wide" }), null);
});

test("dragged from one end to the other, the sidebar folds once and the panel follows the pointer: never back and forth", () => {
  for (const windowW of [1440, 1728, 1920, 2560])
    for (const takes of [300, 340, 436]) {
      let wanted = C.PANEL_LEAST;
      let folded = C.foldsFor(windowW, takes, wanted);
      let flips = 0;
      let last = 0;
      for (let x = windowW - 300; x >= windowW / 2; x -= 4) {
        // What the edge measures is the room as it is now, the sidebar in or out.
        const left = folded ? 0 : takes;
        wanted = C.widthAt(x, left, windowW - left, false);
        const next = C.foldsFor(windowW, takes, wanted);
        if (next !== folded) flips++;
        folded = next;
        const width = C.panelWidth(windowW - (folded ? 0 : takes), wanted);
        assert.ok(width >= last, `${windowW}/${takes}: ${last} then ${width}`);
        last = width;
      }
      assert.ok(flips <= 1, `${windowW}/${takes}: ${flips} flips`);
    }
});

test("what a row keeps for its settings: its values, and a revision that goes on past a reset", () => {
  assert.deepEqual(C.customOf({ custom: { values: { a: 1 }, rev: 3 }, custom_rev: 3 }), { values: { a: 1 }, rev: 3 });
  assert.deepEqual(C.customOf({ custom_rev: 4 }), { values: {}, rev: 4 }, "reset: no values, and the next change is made from its revision");
  for (const row of [null, undefined, {}, { custom: "x" }, { custom: { values: [1], rev: "2" } }]) assert.deepEqual(C.customOf(row), { values: {}, rev: 0 });
  assert.deepEqual(C.customOf({ custom: { values: { a: 1 }, rev: 3, revs: { a: 3, b: "x" } }, custom_rev: 3 }), { values: { a: 1 }, revs: { a: 3, b: 0 }, rev: 3 });
});

test("Customize in a row's menu: the View, then its panel once the View's own move is made, a screen that asks first or not", async () => {
  const at = { place: { project: null, screen: { kind: "wiki" } }, moves: [], asks: false, answer: null };
  globalThis.__row = at;
  const { openCustomize } = await loadWith("views/openCustomize", {
    // A move made at once, or (the screen shown asks) as it is answered; one asked meanwhile is dropped, as `route.ts` does.
    "../route": `const go = (to, opts) => { const w = globalThis.__row; const make = () => { opts?.taken?.(); w.moves.push(to); w.place = to; }; if (w.answer) return; if (!w.asks) return make(); w.asks = false; w.answer = (yes) => { w.answer = null; if (yes) make(); }; }; const place = () => globalThis.__row.place;`,
    "./data": `const viewPlace = (v, params, customize) => ({ project: v.project, screen: { kind: "view", slug: v.slug, ...(params ? { params } : {}), ...(customize ? { customize: true } : {}) } });`,
  });
  const v = { project: "prj_a", slug: "board" };
  const bare = { project: "prj_a", screen: { kind: "view", slug: "board" } };
  const open = { project: "prj_a", screen: { kind: "view", slug: "board", customize: true } };
  openCustomize(v);
  await Promise.resolve();
  assert.deepEqual(at.moves, [bare, open]);
  Object.assign(at, { place: { project: null, screen: { kind: "wiki" } }, moves: [], asks: true });
  openCustomize(v);
  await Promise.resolve();
  assert.deepEqual(at.moves, [], "asked: nothing yet");
  at.answer(true);
  await Promise.resolve();
  assert.deepEqual(at.moves, [bare, open], "both, once it is answered");
  // On the View already: its panel alone, at the route the View is at.
  Object.assign(at, { place: { project: "prj_a", screen: { kind: "view", slug: "board", params: { week: "2" } } }, moves: [] });
  openCustomize(v);
  assert.deepEqual(at.moves, [{ project: "prj_a", screen: { kind: "view", slug: "board", params: { week: "2" }, customize: true } }]);
});
