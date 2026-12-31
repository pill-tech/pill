// What a project's Overview says of each outcome's open tasks (outcome/figures.ts): its parts' at any
// depth with its own, and how many are open only once every one of its lists has been counted by the hub. Pure.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const F = await load("outcome/figures");

const outcome = (id, parent = null, state = "open") => ({ id, parent, state });
const item = (id, of, stand = "next", created_rev = 1) => ({ id, outcome: of, stand, created_rev });
const standOf = (i) => i.stand;

test("tasks roll up to the outcome at the top, through parts at any depth; those in none are apart", () => {
  const outcomes = [outcome("a"), outcome("a1", "a"), outcome("a11", "a1"), outcome("a111", "a11"), outcome("b")];
  const items = [item("1", "a", "moving"), item("2", "a1", "stuck"), item("3", "a11", "moving"), item("4", "a111", "you"), item("5", "b"), item("6", null, "moving"), item("7", "b", "waiting")];
  const t = F.rollUp(outcomes, items, standOf);
  assert.deepEqual(t.get("a"), { open: 4, active: 2, you: 1, stuck: 1 });
  assert.deepEqual(t.get("b"), { open: 2, active: 0, you: 0, stuck: 0 });
  assert.deepEqual(t.get(""), { open: 1, active: 1, you: 0, stuck: 0 });
  assert.equal(t.has("a1"), false);
});

test("a parent not held, or a loop of them, ends the climb", () => {
  assert.equal(F.topOf([outcome("x", "gone")]).get("x"), "x");
  const loop = F.topOf([outcome("x", "y"), outcome("y", "x")]);
  assert.ok(["x", "y"].includes(loop.get("x")) && ["x", "y"].includes(loop.get("y")));
});

test("an outcome's lists are its own and its open and later parts', in the order the outcomes are listed", () => {
  const outcomes = [outcome("b"), outcome("a"), outcome("a1", "a"), outcome("a2", "a", "later"), outcome("a3", "a", "done"), outcome("a11", "a1"), outcome("c")];
  const lists = F.listsOf(outcomes, ["a", "b"]);
  assert.deepEqual([...lists], [["a", ["a", "a1", "a2", "a11"]], ["b", ["b"]]]);
  assert.deepEqual([...F.partsOf(outcomes)], [["a", 2], ["a1", 1]], "direct parts alone, open or later");
});

test("the rank of what a thread has taken up is its outcome's at the top, the first of several; none on no ranked one", () => {
  const outcomes = [outcome("a"), outcome("a1", "a"), outcome("b"), outcome("l", null, "later")];
  const claimed = (id, of, thread) => ({ ...item(id, of), claim: { thread } });
  const owed = [claimed("1", "a1", "t1"), claimed("2", "b", "t2"), claimed("3", "a", "t2"), claimed("4", "l", "t3"), claimed("5", null, "t4"), item("6", "a")];
  assert.deepEqual([...F.ranksOn(outcomes, owed, ["b", "a"])], [["t1", 2], ["t2", 1]]);
  assert.deepEqual([...F.ranksOn(outcomes, owed, ["a", "b"])], [["t1", 1], ["t2", 1]], "and follows the order");
});

test("no open count until every list of the outcome is counted; then all of them together, never fewer than are held", () => {
  const held = { open: 3, active: 2, you: 0, stuck: 1 };
  const said = (o) => new Map(Object.entries(o).map(([k, total]) => [k, F.counted(total, 1, undefined)]));
  assert.equal(F.figureOf(held, ["a", "a1"], said({}), false).open, null);
  assert.equal(F.figureOf(held, ["a", "a1"], said({ a: 90 }), false).open, null, "a part still to come");
  assert.deepEqual(F.figureOf(held, ["a", "a1"], said({ a: 90, a1: 41 }), false), { ...held, open: 131 });
  assert.equal(F.figureOf(held, ["a"], said({ a: 1 }), false).open, 3);
  assert.deepEqual(F.figureOf(undefined, ["a"], said({ a: 0 }), false), { open: 0, active: 0, you: 0, stuck: 0 });
  assert.equal(F.figureOf(held, ["a"], said({}), true).open, 3, "a copy that holds every task is the count");
});

test("a count is kept current: closed is one fewer, made since or moved in one more, and one that only now came to the device is none", () => {
  const held = (o) => new Map(Object.entries(o).map(([list, tasks]) => [list, new Map(Object.entries(tasks))]));
  const at = (counts) => Object.fromEntries([...counts].map(([k, c]) => [k, c.total]));
  const start = held({ a: { 1: 5, 2: 6 }, b: { 3: 7 } });
  let counts = new Map([["a", F.counted(100, 50, start.get("a"))], ["b", F.counted(20, 50, start.get("b"))]]);
  assert.equal(F.follow(counts, start), counts, "nothing changed: the same map");
  counts = F.follow(counts, held({ a: { 2: 6 }, b: { 3: 7 } }));
  assert.deepEqual(at(counts), { a: 99, b: 20 }, "one closed");
  counts = F.follow(counts, held({ a: { 2: 6, 9: 80 }, b: { 3: 7 } }));
  assert.deepEqual(at(counts), { a: 100, b: 20 }, "one made since");
  counts = F.follow(counts, held({ a: { 2: 6, 9: 80, 4: 8 }, b: { 3: 7 } }));
  assert.deepEqual(at(counts), { a: 100, b: 20 }, "an old one an agent took up: counted already");
  counts = F.follow(counts, held({ a: { 2: 6, 9: 80 }, b: { 3: 7 } }));
  assert.deepEqual(at(counts), { a: 99, b: 20 }, "and closed after");
  counts = F.follow(counts, held({ a: { 9: 80 }, b: { 3: 7, 2: 6 } }));
  assert.deepEqual(at(counts), { a: 98, b: 21 }, "moved from one to the other");
  const late = F.follow(new Map([["a", F.counted(10, 50, new Map([["1", 5], ["2", 60]]))]]), held({ a: { 1: 5, 2: 60 } }));
  assert.deepEqual(at(late), { a: 11 }, "made after the count was taken, held before it came");
});

test("a list is to be read again when a row of it came or went: what is seen here may be half of what happened", () => {
  const held = (o) => new Map(Object.entries(o).map(([list, tasks]) => [list, new Map(Object.entries(tasks))]));
  const start = held({ a: { 1: 5, 2: 6 }, b: { 3: 7 } });
  const counts = new Map([["a", F.counted(100, 50, start.get("a"))], ["b", F.counted(20, 50, start.get("b"))]]);
  assert.deepEqual(F.changed(counts, start), []);
  assert.deepEqual(F.changed(counts, held({ a: { 2: 6 }, b: { 3: 7 } })), [{ list: "a", came: null }], "one left");
  assert.deepEqual(F.changed(counts, held({ a: { 1: 5, 2: 6, 9: 12 }, b: { 3: 7 } })), [{ list: "a", came: "9" }], "one came, which: a page of the list may have brought it");
  assert.deepEqual(F.changed(counts, held({ a: { 1: 5 }, b: { 2: 6, 3: 7 } })), [{ list: "a", came: null }, { list: "b", came: "2" }], "moved: both");
  assert.deepEqual(F.changed(counts, held({ a: { 1: 5, 2: 6 }, b: { 3: 7 }, c: { 4: 8 } })), [], "one not counted yet");
});

test("lists are read in order, four at a time; one that fails is tried again after the rest", async () => {
  const lists = Array.from({ length: 11 }, (_, i) => `o${i}`);
  const began = [];
  let now = 0, most = 0, failed = false;
  await F.readInOrder(lists, async (list) => {
    began.push(list);
    most = Math.max(most, ++now);
    await new Promise((r) => setTimeout(r, 2));
    now--;
    if (list === "o1" && !failed) throw ((failed = true), new Error("busy"));
  }, () => true);
  assert.equal(most, 4);
  assert.deepEqual(began, [...lists, "o1"]);
  const tries = [];
  await F.readInOrder(["x"], async (l) => (tries.push(l), Promise.reject(new Error("no"))), () => true);
  assert.equal(tries.length, 3, "and no more than twice again");
  const some = [];
  await F.readInOrder(lists, async (l) => void some.push(l), () => some.length < 5);
  assert.ok(some.length < lists.length, "stops with the line");
});

test("a new line reads them again with the last numbers standing meanwhile", () => {
  const before = new Map([["a", F.counted(12, 5, undefined)]]);
  assert.equal(F.figureOf(undefined, ["a"], before, false).open, 12);
  const after = new Map(before).set("a", F.counted(14, 90, undefined));
  assert.equal(F.figureOf(undefined, ["a"], after, false).open, 14);
});
