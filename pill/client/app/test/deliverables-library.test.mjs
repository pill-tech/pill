// The Deliverables screen's list (`src/deliverables/library.ts`): what each thing is, where it came from and which day
// it stands under. Pure; no page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const L = await load("deliverables/library");
const NOW = new Date(2026, 11, 22, 15, 0).getTime();
const HOUR = 3_600_000;
const rec = (over = {}) => ({ id: "del_1", scope: "owner", name: "plan.md", media_type: "text/markdown", source: { kind: "artifact" }, revision_count: 1, archived: false, created_at: NOW, updated_at: NOW, created_by: { kind: "member", member: "mem_1" }, rev: 1, created_rev: 1, ...over });

test("a file is what its name says first, then its type", () => {
  assert.equal(L.kindOf("plan.md", "text/markdown"), "document");
  assert.equal(L.kindOf("fix.diff", "text/plain"), "code", "an agent's diff is often sent as text");
  assert.equal(L.kindOf("page.HTML"), "page");
  assert.equal(L.kindOf("numbers.xlsx"), "data");
  assert.equal(L.kindOf("shot", "image/png"), "media");
  assert.equal(L.kindOf("archive.zip", "application/zip"), "file");
  for (const [name, type] of [["Bracket.step", "model/step"], ["Pin.stp", "text/plain"], ["Housing.iges", "model/iges"], ["Housing.igs", "text/plain"], ["Floor plan.dxf", "image/vnd.dxf"], ["Site.dwg", "image/vnd.dwg"]])
    assert.equal(L.kindOf(name, type), "file", `${name}: neither a picture nor a document`);
  // Titled for people, with no ending of its own: a drawing by its type is no picture, however the type is written.
  for (const name of ["Floor plan", "Site v1.2", "Site.final"])
    for (const type of ["image/vnd.dxf", "image/vnd.dwg", "image/x-dxf", "image/x-dwg", "application/dxf", "Image/Vnd.DXF; charset=utf-8"]) assert.equal(L.kindOf(name, type), "file", `${name}, ${type}`);
  assert.equal(L.ofRecord(rec({ name: "Floor plan", media_type: "image/vnd.dwg" })).kind, "file");
  assert.equal(L.kindOf("Floor plan", "image/vnd.adobe.photoshop"), "media", "another vendor's picture is still one");
  for (const k of L.KINDS) assert.match(L.iconFor(k.kind), /^i-/);
});

test("a file's kind is what the hub says it is: one table for both (`DeliveredKind::of`)", () => {
  const table = JSON.parse(readFileSync(new URL("./fixtures/delivered-kinds.json", import.meta.url), "utf8"));
  assert.ok(table.length > 15);
  for (const row of table) assert.equal(L.kindOf(row.name, row.media_type), row.kind, `${row.name} (${row.media_type})`);
  assert.deepEqual([" HTML ", "markdown", ""].map((kind) => L.ofPage({ id: "pag_1", title: "x", kind, updated_at: 1 }).kind), ["page", "document", "document"]);
});

const item = (id, at) => ({ ...L.ofRecord(rec({ id, name: id })), at });
const listing = (cursor, ...items) => ({ items: items.map(([id, at]) => item(id, at)), cursor });
const said = (l) => [l.items.map((d) => d.id).join(" "), l.cursor];

test("an answer's deliverables and pages stand in the hub's one order: newest first, then by id", () => {
  const got = L.listingOf({ deliverables: [rec({ id: "del_2", updated_at: 5 }), rec({ id: "del_1", updated_at: 5 })], pages: [{ id: "pag_1", title: "Brief", updated_at: 5 }, { id: "pag_2", title: "New", version: 3, updated_at: 9 }], next_cursor: "5:del_1" });
  assert.deepEqual(said(got), ["pag_2 pag_1 del_2 del_1", "5:del_1"]);
  assert.deepEqual([got.items[0].page, got.items[0].revs, got.items[2].page], [true, 3, undefined]);
  assert.equal(L.listingOf({ deliverables: [] }).cursor, null, "no cursor: whole");
});

test("an older page goes under what is held, and what moved up since is not held twice", () => {
  const had = listing("7:c", ["a", 9], ["d", 8], ["c", 7]);
  assert.deepEqual(said(L.joinOlder(had, listing("3:e", ["d", 6], ["e", 3]))), ["a d c e", "3:e"]);
  assert.deepEqual(said(L.joinOlder(had, listing(null, ["e", 3]))), ["a d c e", null]);
});

test("the top read again keeps the depth loaded, takes what is new, and drops what is gone from it", () => {
  const had = listing("2:f", ["a", 9], ["b", 8], ["c", 7], ["e", 3], ["f", 2]);
  assert.deepEqual(said(L.refreshTop(had, listing("7:c", ["n", 10], ["a", 9], ["c", 7]))), ["n a c e f", "2:f"], "b was archived; e and f stay");
  assert.deepEqual(said(L.refreshTop(had, listing("8:b", ["f", 11], ["a", 9], ["b", 8]))), ["f a b c e", "2:f"], "one that moved up stands once");
  assert.deepEqual(said(L.refreshTop(had, listing(null, ["a", 9]))), ["a", null], "a whole answer is the list");
});

test("more new than one read holds: the list starts again from the top, never over a gap", () => {
  const had = listing("7:c", ["a", 9], ["c", 7]);
  assert.deepEqual(said(L.refreshTop(had, listing("11:y", ["x", 12], ["y", 11]))), ["x y", "11:y"]);
  assert.deepEqual(said(L.refreshTop(had, listing("9:a", ["x", 12], ["a", 9]))), ["x a c", "7:c"], "just reaching is no gap");
});

test("a deliverable keeps the thread it came from: its own, else the one that made it", () => {
  assert.equal(L.ofRecord(rec({ thread: "thr_1" })).thread, "thr_1");
  assert.equal(L.ofRecord(rec({ created_by: { kind: "thread", thread: "thr_2" } })).thread, "thr_2");
  assert.equal(L.ofRecord(rec()).thread, null);
});

test("a list cut at the newest says so, and a search that finds nothing in it never says there is none", () => {
  assert.equal(L.partialNote(0), "", "whole: nothing to say");
  assert.equal(L.partialNote(0, true, false), "");
  assert.equal(L.partialNote(500), "Showing the newest 500");
  assert.equal(L.partialNote(500, true, true), "From the newest 500");
  assert.equal(L.partialNote(500, true, false), "No match in the newest 500");
});

test("overlapping reads: an older answer never lands over a newer one, and a slow line's answers still land", () => {
  const sent = L.inOrder();
  const [a, b] = [sent(), sent()];
  assert.equal(b(), true, "the newer answer lands first");
  assert.equal(a(), false, "the older one, late, is dropped");
  const [c, d] = [sent(), sent()];
  assert.equal(c(), true, "in order, though a newer read is already out");
  assert.equal(d(), true);
});

test("newest first, under Today, This week and Earlier, none drawn empty; search and kind narrow it", () => {
  const all = [
    rec({ id: "a", name: "old.md", updated_at: NOW - 30 * 24 * HOUR }),
    rec({ id: "b", name: "morning.csv", updated_at: NOW - 6 * HOUR }),
    rec({ id: "c", name: "now.md", updated_at: NOW - HOUR }),
    rec({ id: "d", name: "sunday.md", updated_at: NOW - 2 * 24 * HOUR }),
  ].map(L.ofRecord);
  const said = (g) => g.map((s) => [s.name, s.items.map((d) => d.name)]);
  assert.deepEqual(said(L.spans(all, NOW)), [["Today", ["now.md", "morning.csv"]], ["This week", ["sunday.md"]], ["Earlier", ["old.md"]]]);
  assert.deepEqual(said(L.spans(all, NOW, "NOW")), [["Today", ["now.md"]]]);
  assert.deepEqual(said(L.spans(all, NOW, " MD sun ")), [["This week", ["sunday.md"]]], "each word, in any order, as the hub reads it");
  assert.deepEqual(said(L.spans(all, NOW, "", "data")), [["Today", ["morning.csv"]]]);
  assert.deepEqual(L.spans([], NOW), []);
});

test("a search finds a file by the thread it came out of, as well as by its name", () => {
  const all = [rec({ id: "a", name: "deck.pptx", thread: "thr_1" }), rec({ id: "b", name: "launch.md", thread: "thr_2" })].map(L.ofRecord);
  const from = (d) => (d.thread === "thr_1" ? "Launch art direction" : "Notes");
  assert.deepEqual(L.spans(all, NOW, "launch", "all", from)[0].items.map((d) => d.id).sort(), ["a", "b"]);
  assert.deepEqual(L.spans(all, NOW, "launch")[0].items.map((d) => d.id), ["b"], "names alone where no thread is known");
  assert.deepEqual(L.spans(all, NOW, "deck launch", "all", from)[0].items.map((d) => d.id), ["a"], "a word of its name and one of its thread's");
  assert.deepEqual(all.map((d) => [L.named(d, "LAUNCH "), L.named(d, "")]), [[false, true], [true, true]], "what a hub finds, by name");
});

test("a file leads with its own kind's icon: a sound is no picture, a deck no page of words", () => {
  const of = Object.fromEntries(["a.mp3", "a.mp4", "a.png", "a.pptx", "a.docx", "a.glb", "a.step", "a.zip"].map((n) => [n, L.glyphFor(n)]));
  assert.equal(new Set([of["a.mp3"], of["a.mp4"], of["a.png"], of["a.pptx"], of["a.docx"], of["a.glb"], of["a.zip"]]).size, 7);
  assert.equal(of["a.step"], of["a.glb"], "a CAD model is a model, though nothing here draws it");
});

test("a file whose ending is a name every object has (`foo.constructor`) is a row like any other", () => {
  for (const name of ["foo.constructor", "foo.__proto__", "foo.toString"]) {
    assert.equal(L.iconFor(L.kindOf(name)), "i-box", name);
    assert.equal(L.glyphFor(name), "i-box", name);
    assert.equal(L.ofRecord(rec({ name, media_type: "" })).glyph, "i-box", name);
  }
});

test("where a file stands: its live revision, never a waiting proposal's number, and nothing said of nothing", () => {
  const said = (st) => L.standingTokens(st).map((t) => t.words);
  assert.deepEqual(said({ rev: 2, proposals: 1, notes: 3 }), ["Proposal", "Rev 2", "3 notes"]);
  assert.deepEqual(said({ rev: 1, proposals: 0, notes: 1 }), ["1 note"]);
  assert.deepEqual(said({ rev: 1, proposals: 0, notes: 0 }), []);
  assert.deepEqual(said(null), []);
});

test("the grid is what a device sees until it picks the list, and what it picks is kept", () => {
  const had = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  const kept = new Map();
  const give = (value) => Object.defineProperty(globalThis, "localStorage", { configurable: true, value });
  try {
    give({ getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) });
    assert.equal(L.readLibraryView(), "grid");
    assert.equal(kept.size, 0, "reading it chooses nothing");
    L.keepLibraryView("list");
    assert.equal(L.readLibraryView(), "list");
    L.keepLibraryView("grid");
    assert.equal(L.readLibraryView(), "grid");
    kept.set("pill.deliverables.view", "mosaic");
    assert.equal(L.readLibraryView(), "grid", "a word it does not know is no choice");
    // A browser that keeps nothing (a private window): the grid, and no error.
    give({ getItem: () => { throw new Error("denied"); }, setItem: () => { throw new Error("denied"); } });
    assert.equal(L.readLibraryView(), "grid");
    L.keepLibraryView("list");
  } finally {
    had ? Object.defineProperty(globalThis, "localStorage", had) : delete globalThis.localStorage;
  }
});

test("a file titled in words is what its type or its path says it is, before it is read", () => {
  const as = (over) => (({ family, glyph, ext }) => [family, glyph, ext])(L.ofRecord(rec(over)));
  assert.deepEqual(as({ name: "Launch brief", media_type: "application/pdf" }), ["folio", "i-book", "pdf"]);
  assert.deepEqual(as({ name: "Drive gear", media_type: "application/octet-stream", source: { kind: "node", node: "nod_1", path: "/w/gear.stl" } }), ["model", "i-mesh", "stl"]);
  assert.deepEqual([as({ name: "Bracket.step", media_type: "application/octet-stream" })[1], as({ name: "carrier.log", media_type: "text/plain" })], ["i-mesh", ["code", "i-code", "log"]]);
});

test("a page an agent wrote is drawn as what it is written in, though its title has no ending", () => {
  const as = (kind) => (({ family, glyph, ext }) => [family, glyph, ext])(L.ofPage({ id: "pag_1", title: "Rollout plan v1.2", kind, updated_at: 1 }));
  assert.deepEqual([as("html"), as("markdown"), as("text")], [["site", "i-globe", "html"], ["prose", "i-doc", "md"], ["prose", "i-doc", "txt"]]);
});

test("what something here draws is told by its name and type alone", () => {
  for (const [name, type] of [["plan.md"], ["Q4.xlsx"], ["deck.pptx"], ["film.mp4"], ["part.glb"], ["shot", "image/png"]]) assert.equal(L.previewable(name, type), true, name);
  for (const [name, type] of [["Bracket.step"], ["kit.zip", "application/zip"], ["build.pillpack"]]) assert.equal(L.previewable(name, type), false, name);
});
