// Long-thread ergonomics (Wave N13, waves/active #38323), with no page: the Turn Scrubber's landmarks, its active
// landmark and its ⌘↑ / ⌘↓ hop (turnScrubberModel.ts), the thread's Deliverables and files (threadAssetsModel.ts), and
// the one side region's rules (sidePanel.ts). The wiring that needs a page is read from its source: the drawer in the
// one side region, the rail's measure, More's Turn outline, and the craft rules (no mid-dot, no raw id, tokens only,
// logical properties, a finger's 44px). The same in a real browser is thread-ergonomics-e2e.test.mjs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { inEnglish } from "./said.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));

// The rules (comments stripped) that fade the Turn Scrubber's capsule at rest: one whose subject is the capsule itself
// (its opacity multiplies into all it holds), or one that reaches any of its parts. A selector's state is read outside
// its :not(), so `.te-trg:not(.on)` rests; an opacity is read in every declaration (spaced or not, a number, a
// percentage, a variable: what it comes to cannot be read here, so it is a fade). A step with nowhere to go is dimmed as
// every control that cannot be pressed is (#44531 M1), and with it the mark's line past the thread's first or last turn:
// that line alone, never the mark it is part of.
function restingFades(rules) {
  const out = [];
  const flat = (sel) => { let s = sel, t; while ((t = s.replace(/\([^()]*\)/g, "")) !== s) s = t; return s; };
  const topLevel = (sel) => { const parts = []; let depth = 0, at = 0; for (let i = 0; i < sel.length; i++) { const c = sel[i]; if (c === "(") depth++; else if (c === ")") depth--; else if (c === "," && !depth) { parts.push(sel.slice(at, i)); at = i + 1; } } parts.push(sel.slice(at)); return parts.map((p) => p.trim()).filter(Boolean); };
  const state = (sel) => /:hover|:focus|:active|\.on\b|\[data-(?:open|scrub)\]|\[aria-disabled="true"\]|\[data-first\]::before|\[data-last\]::after/.test(sel.replace(/:not\((?:[^()]|\([^()]*\))*\)/g, ""));
  for (const [, prelude, body] of rules.matchAll(/([^{}]*)\{([^{}]*)\}/g)) {
    const values = [...body.matchAll(/(?:^|;)\s*opacity\s*:\s*(?:([\d.]+)(%?)|var\()/g)].map(([, n, pct]) => (n === undefined ? 0 : Number(n) / (pct ? 100 : 1)));
    if (!values.length || Math.min(...values) >= 1) continue;
    for (const sel of topLevel(prelude)) {
      if (state(sel)) continue;
      const subject = flat(sel).split(/\s*[\s>+~]\s*/).pop();
      if (/\.te-(?:trg|step|rows|now)(?![\w-])/.test(sel) || /\.te-rail(?![\w-])/.test(subject)) out.push(`${sel} fades the capsule to ${Math.min(...values)}`);
    }
  }
  return out;
}
const SRC = resolve(here, "../src");
const said = await inEnglish("thread");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

const S = await load("thread/turnScrubberModel");
const A = await load("thread/threadAssetsModel");
const P = await load("thread/sidePanel");

const ID = (p, n = 0) => `${p}_01MAAEFXZT42CSWQW13V7MKC${String(n).padStart(2, "0").replace(/[ILOU]/g, "0")}`;
const me = (key, text, files = 0) => ({ kind: "me", key, text, files });
const ag = (key, asks = [], deliverables = []) => ({ kind: "ag", key, asks, deliverables });
const del = (id, name, revision_count = 1) => ({ id, name, revision_count });
const asks = { [ID("ask", 1)]: { title: "Which venue?", state: "open" }, [ID("ask", 2)]: { title: "Approve the budget", state: "answered" }, [ID("ask", 3)]: { title: "", state: "dismissed" } };
const askOf = (id) => asks[id] ?? null;

describe("the Turn Scrubber's landmarks", () => {
  const turns = [
    me("m1", "# Plan the launch\n\nWe ship Friday."),
    ag("a1", [ID("ask", 1)], [del(ID("del", 1), "Launch note.md")]),
    me("m2", ""),
    me("m3", "", 2),
    ag("a2", [], [del(ID("del", 2), "Budget plan.md", 3)]),
    { kind: "sys", key: "s1" },
    me("m4", `   \n- Check ${ID("thr", 4)} and the ${ID("del", 9)} file please`),
  ];
  const all = S.buildLandmarks({ turns, attachedAsk: ID("ask", 2), looseAsks: [ID("ask", 3)], looseDeliverables: [del(ID("del", 3), "Loose.pdf")], ask: askOf });

  test("in the thread's order: the top's ask, then turn by turn, then what stands after the last turn", () => {
    assert.deepEqual(
      all.map((l) => [l.kind, l.place, l.turnIndex]),
      [
        ["ask", "top", null],
        ["prompt", "turn", 0],
        ["ask", "turn", 1],
        ["deliverable", "turn", 1],
        ["prompt", "turn", 3],
        ["deliverable", "turn", 4],
        ["prompt", "turn", 6],
        ["deliverable", "bottom", null],
        ["ask", "bottom", null],
      ],
    );
    assert.equal(new Set(all.map((l) => l.id)).size, all.length, "each once");
  });

  test("labels: a prompt's first words without Markdown, Sent files for files alone, an ask's title, a file's name", () => {
    assert.equal(all[1].label, "Plan the launch");
    assert.equal(all[4].label, "Sent files");
    assert.equal(all[2].label, "Which venue?");
    assert.equal(all[3].label, "Launch note.md");
    assert.equal(all[8].label, "Question", "an ask with no title");
  });

  test("tokens, never sentences: an ask's state word, a file's revision", () => {
    assert.equal(all[0].meta, "Answered");
    assert.equal(all[2].meta, "Waiting");
    assert.equal(all[8].meta, "Dismissed");
    assert.equal(all[3].meta, "Deliverable");
    assert.equal(all[5].meta, "Rev 3");
    assert.equal(S.deliverableToken({ revision_count: 1, proposed: true }), "Proposed");
  });

  test("no raw entity id ever reaches a label", () => {
    for (const l of all) assert.doesNotMatch(l.label, /\b(del|ask|att|thr|itm)_[0-9A-Z]{26}\b/, l.label);
    assert.equal(all[6].label, "Check and the file please");
    assert.equal(S.withoutIds(`${ID("att", 1)}`), "");
  });

  test("a long first line is cut with an ellipsis at 72 characters", () => {
    const long = S.firstWords("x".repeat(200));
    assert.equal([...long].length, 72);
    assert.ok(long.endsWith("…"));
    assert.equal(S.firstWords("```js\nconst a = 1\n```"), "const a = 1", "a fence's own line is no label");
  });

  test("the labels kept are bounded: so many, so many characters in all, one very long never kept, each the same as read afresh", () => {
    const read = (text) => S.firstWords(text, S.LABEL_MOST + 1).slice(0, 40);
    const same = (text) => assert.equal(S.firstWords(text).slice(0, 40), read(text));
    let most = 0;
    let chars = 0;
    const seen = () => ((most = Math.max(most, S.labelsState().labels)), (chars = Math.max(chars, S.labelsState().chars)));
    for (let i = 0; i < S.LABELS_KEPT + 50; i++) (same(`message ${i}`), seen());
    assert.equal(most, S.LABELS_KEPT, "many short ones: started again at the count");
    for (let i = 0; i < 60; i++) (same(`long ${i} ${"x".repeat(S.LABEL_EACH - 200)}`), seen());
    assert.ok(chars > S.LABELS_CHARS / 2 && chars <= S.LABELS_CHARS, `long ones: started again at the characters: ${chars}`);
    const had = S.labelsState();
    same(`huge ${"y".repeat(S.LABEL_EACH)}`);
    assert.deepEqual(S.labelsState(), had, "one very long is not kept");
  });

  test("an empty message and one with nothing are no landmark", () => {
    assert.ok(!all.some((l) => l.id === "p:m2"));
  });

  test("filters and their pills: All, then only the kinds the thread has", () => {
    assert.deepEqual(S.outlineFilters(all).map((p) => [p.id, p.label, p.count]), [["all", "All", 9], ["prompt", "Prompts", 3], ["ask", "Asks", 3], ["deliverable", "Deliverables", 3]]);
    const onlyPrompts = S.buildLandmarks({ turns: [me("m1", "a"), me("m2", "b")], ask: askOf });
    assert.deepEqual(S.outlineFilters(onlyPrompts).map((p) => p.id), ["all", "prompt"]);
    assert.deepEqual(S.filterLandmarks(all, "deliverable").map((l) => l.label), ["Launch note.md", "Budget plan.md", "Loose.pdf"]);
  });

  test("the same landmarks compare the same, a changed label does not", () => {
    const again = S.buildLandmarks({ turns, attachedAsk: ID("ask", 2), looseAsks: [ID("ask", 3)], looseDeliverables: [del(ID("del", 3), "Loose.pdf")], ask: askOf });
    assert.equal(S.sameLandmarks(all, again), true);
    const renamed = again.map((l, i) => (i === 3 ? { ...l, label: "Other.md" } : l));
    assert.equal(S.sameLandmarks(all, renamed), false);
  });
});

describe("⌘↑ / ⌘↓", () => {
  const all = S.buildLandmarks({ turns: [me("m1", "one"), ag("a1", [ID("ask", 1)]), me("m2", "two"), ag("a2", [], [del(ID("del", 1), "Note.md")]), me("m3", "three")], ask: askOf });
  const ids = all.map((l) => l.id);

  test("the keys: ⌘ on a Mac or an iPad, Ctrl elsewhere; nothing else held, nothing composing", () => {
    const k = (key, more = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, isComposing: false, defaultPrevented: false, ...more });
    assert.equal(S.scrubberHopDirection(k("ArrowUp", { metaKey: true }), true), -1);
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { metaKey: true }), true), 1);
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { ctrlKey: true }), true), 0, "Ctrl on a Mac is the system's");
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { ctrlKey: true }), false), 1);
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { metaKey: true }), false), 0);
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { metaKey: true, shiftKey: true }), true), 0, "⇧⌘↓ selects");
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { metaKey: true, altKey: true }), true), 0);
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { metaKey: true, isComposing: true }), true), 0);
    assert.equal(S.scrubberHopDirection(k("ArrowDown", { metaKey: true, defaultPrevented: true }), true), 0);
    assert.equal(S.scrubberHopDirection(k("ArrowLeft", { metaKey: true }), true), 0);
  });

  test("never in a field, a list, a menu or the title being renamed; an empty composer and the pane hop", () => {
    assert.equal(S.hopBlockedAt({ tag: "input", editable: false, empty: true }), true);
    assert.equal(S.hopBlockedAt({ tag: "TEXTAREA", editable: false, empty: true }), true);
    assert.equal(S.hopBlockedAt({ tag: "SELECT", editable: false, empty: true }), true);
    assert.equal(S.hopBlockedAt({ tag: "DIV", editable: true, empty: false }), true, "a composer with words");
    assert.equal(S.hopBlockedAt({ tag: "DIV", editable: true, empty: true }), false, "an empty composer");
    assert.equal(S.hopBlockedAt({ tag: "BUTTON", editable: false, empty: true, role: "menuitem" }), true);
    assert.equal(S.hopBlockedAt({ tag: "LI", editable: false, empty: true, role: "option" }), true);
    assert.equal(S.hopBlockedAt({ tag: "SPAN", editable: false, empty: true, renaming: true }), true);
    assert.equal(S.hopBlockedAt({ tag: "BODY", editable: false, empty: true }), false);
    assert.equal(S.hopBlockedAt({ tag: "BUTTON", editable: false, empty: true, role: null }), false);
  });

  test("steps one landmark in the filter, clamped at either end (no wrap)", () => {
    assert.equal(S.hopTarget(all, "all", ids[0], 1)?.id, ids[1]);
    assert.equal(S.hopTarget(all, "all", ids[2], -1)?.id, ids[1]);
    assert.equal(S.hopTarget(all, "all", ids[ids.length - 1], 1), null, "at the end it stays");
    assert.equal(S.hopTarget(all, "all", ids[0], -1), null, "at the start it stays");
    assert.equal(S.hopTarget(all, "prompt", ids[1], 1)?.id, "p:m2", "from an ask to the next prompt");
    assert.equal(S.hopTarget(all, "deliverable", ids[0], 1)?.id, ids[3]);
    assert.equal(S.hopTarget(all, "ask", null, -1)?.id, ids[1], "nowhere yet: ⌘↑ to the last in the filter");
    assert.equal(S.hopTarget(all, "all", null, 1)?.id, ids[0]);
  });

  test("read below a landmark's top, ⌘↑ goes to its own top first", () => {
    assert.equal(S.hopTarget(all, "all", ids[2], -1, false)?.id, ids[2]);
    assert.equal(S.hopTarget(all, "all", ids[2], -1, true)?.id, ids[1]);
  });

  test("the active landmark: the last at or above the band; one above the screen not drawn; by the first turn drawn", () => {
    const tops = new Map([[ids[2], -40], [ids[3], 90], [ids[4], 400]]);
    assert.equal(S.pickActive(all, tops, 120, 2), ids[3]);
    assert.equal(S.pickActive(all, new Map([[ids[3], 300], [ids[4], 600]]), 120, 3), ids[2], "the one before the first drawn");
    assert.equal(S.pickActive(all, new Map(), 120, 2), ids[2], "nothing drawn: by the turn index");
    assert.equal(S.pickActive([], new Map(), 120, 0), null);
  });

  test("P2-1: what stands after the last turn, drawn below the band, never stands for where the reader is", () => {
    const far = S.buildLandmarks({ turns: Array.from({ length: 31 }, (_, i) => (i % 10 === 0 ? me(`m${i}`, `prompt ${i}`) : { kind: "sys", key: `s${i}` })), looseAsks: [ID("ask", 1)], ask: askOf });
    assert.deepEqual(far.map((l) => l.id), ["p:m0", "p:m10", "p:m20", "p:m30", `a:${ID("ask", 1)}`]);
    // Mid-thread (turn 12 the first drawn), no prompt drawn, the loose ask drawn far below the band: by the turn index.
    assert.equal(S.pickActive(far, new Map([[`a:${ID("ask", 1)}`, 2400]]), 120, 12), "p:m10");
    // The same ask in the band is where the reader is.
    assert.equal(S.pickActive(far, new Map([[`a:${ID("ask", 1)}`, 60]]), 120, 30), `a:${ID("ask", 1)}`);
    // A drawn turn landmark below the band: the turn landmark before it, never the loose ask.
    assert.equal(S.pickActive(far, new Map([["p:m20", 500], [`a:${ID("ask", 1)}`, 2400]]), 120, 15), "p:m10");
  });

  test("M-a: a discussion's ask above the first turn, not drawn (the list starts past turn 0), is where the reader is", () => {
    const disc = S.buildLandmarks({ turns: Array.from({ length: 12 }, (_, i) => (i === 8 ? me("m8", "first prompt") : { kind: "sys", key: `s${i}` })), attachedAsk: ID("ask", 1), ask: askOf });
    assert.deepEqual(disc.map((l) => [l.id, l.place]), [[`a:${ID("ask", 1)}`, "top"], ["p:m8", "turn"]]);
    // The window from turn 3; the first prompt drawn below the band: the ask above, so ⌘↓ goes on to that prompt.
    assert.equal(S.pickActive(disc, new Map([["p:m8", 600]]), 120, 3), `a:${ID("ask", 1)}`);
    assert.equal(S.hopTarget(disc, "all", S.pickActive(disc, new Map([["p:m8", 600]]), 120, 3), 1, false)?.id, "p:m8");
  });
});

describe("the Turn Scrubber", () => {
  const all = S.buildLandmarks({ turns: [me("m1", "a"), ag("a1", [ID("ask", 1)], [del(ID("del", 1), "N.md")]), me("m2", "b"), me("m3", "c")], ask: askOf });

  test("says where the reader is, counted from 1, of how many; 0 before it is known", () => {
    assert.deepEqual(S.placeOf(all, all[0].id), { at: 1, of: 5 });
    assert.deepEqual(S.placeOf(all, all[4].id), { at: 5, of: 5 });
    assert.deepEqual(S.placeOf(all, null), { at: 0, of: 5 });
    assert.deepEqual(S.placeOf(all, "p:gone"), { at: 0, of: 5 });
  });

  test("a drag goes row by row, clamped at either end: 18px each in a short thread, a long one within 240px", () => {
    assert.equal(S.scrubStep(3), 18);
    assert.equal(S.scrubStep(41), 6);
    assert.equal(S.scrubStep(1000), 3, "never finer than 3px");
    assert.equal(S.scrubTo(2, 0, 12), 2);
    assert.equal(S.scrubTo(2, 17, 12), 3);
    assert.equal(S.scrubTo(2, -18, 12), 1);
    assert.equal(S.scrubTo(2, -400, 12), 0, "never past the first");
    assert.equal(S.scrubTo(2, 4000, 12), 11, "nor the last");
    assert.equal(S.scrubTo(0, 240, 41), 40, "the whole of a 41 landmark thread in 240px");
    assert.equal(S.scrubTo(0, 10, 0), -1);
  });

  test("P2-2: a finger wanders further than a mouse before its press is a drag, as far as the kit's own tap", async () => {
    const { TAP_SLOP } = await load("kit/sheetDrag");
    assert.equal(S.scrubSlop("mouse"), 5);
    assert.equal(S.scrubSlop("touch"), TAP_SLOP);
    assert.equal(S.scrubSlop("pen"), TAP_SLOP);
    // The drag is counted from where it became one, so past either slop it is still on the row it set out from.
    const scrub = said(read("thread/TurnScrubber.tsx"));
    assert.match(scrub, /const dy = e\.clientY - d\.y;\s*if \(!d\.moved\) \{\s*if \(Math\.abs\(dy\) < d\.slop\) return;\s*d\.moved = true;/);
    assert.match(scrub, /const pull = scrubPull\(dy, d\.slop\);\s*const at = scrubTo\(d\.from, pull, d\.rows\.length\);/);
    assert.doesNotMatch(scrub, /d\.y [-+]?=/, "where it was pressed never moves");
  });

  test("a finger that turns back to where it pressed is on its own row again, however long the thread", () => {
    assert.equal(S.scrubPull(28, 10), 18);
    assert.equal(S.scrubPull(-28, 10), -18);
    for (const count of [3, 12, 41, 200]) {
      const from = Math.floor(count / 2);
      for (const slop of [S.SCRUB_SLOP.mouse, S.SCRUB_SLOP.touch]) {
        for (let dy = -slop; dy <= slop; dy++) assert.equal(S.scrubTo(from, S.scrubPull(dy, slop), count), from, `${dy}px of ${count}`);
        // On from the slop it goes as it did, the same each way.
        const row = Math.ceil(S.scrubStep(count) / 2) + slop + 1;
        assert.equal(S.scrubTo(from, S.scrubPull(row, slop), count), from + 1);
        assert.equal(S.scrubTo(from, S.scrubPull(-row, slop), count), from - 1);
      }
    }
  });

  // itm_01MAHZ1J: at 41 landmarks a row is 6px, so 14px out and back (4px past a finger's slop) had left its row, and the
  // tap was given up with the Outline it opened.
  test("a tap that wanders out and back is a tap however long the thread; a drag pulled on purpose and brought back is given up", () => {
    /** What a press does that moves through `dys` and is let go at the last: the capsule's own `slide` and `letGo`. */
    const ends = (count, slop, dys, from = Math.floor(count / 2)) => {
      const d = { from, at: -1, strayed: false };
      for (const dy of dys) {
        const pull = S.scrubPull(dy, slop);
        const at = S.scrubTo(d.from, pull, count);
        if (S.scrubStrayed(d.from, at, pull)) d.strayed = true;
        d.at = at;
      }
      return S.dragEnd(d, true);
    };
    const { mouse, touch } = S.SCRUB_SLOP;
    assert.equal(S.SCRUB_STRAY, 6);
    assert.notEqual(S.scrubTo(20, S.scrubPull(14, touch), 41), 20, "14px does come to another row at 41");
    assert.deepEqual([30, 31].map((n) => S.scrubTo(15, S.scrubPull(14, touch), n)), [15, 16], "and first at 31, whose rows are 8px");
    for (const count of [30, 31, 41, 80, 200, 500]) {
      for (const way of [1, -1]) {
        const say = (...dys) => dys.map((dy) => dy * way);
        assert.equal(ends(count, touch, say(6, 14, 0)), "press", `14px out and back of ${count}`);
        assert.equal(ends(count, touch, say(6, 15, 0)), "press", `15px of ${count}`);
        assert.equal(ends(count, mouse, say(4, 10, 0)), "press", `a mouse's 10px of ${count}`);
        assert.equal(ends(count, touch, say(12, 24, 0)), "stay", `24px out and back of ${count}: given up`);
        assert.equal(ends(count, mouse, say(8, 19, 0)), "stay", `a mouse's 19px of ${count}: given up`);
        assert.equal(ends(count, touch, say(12, 24)), "jump", `let go on another row of ${count}`);
      }
    }
    // Wherever a row is as fine as the pull: from 16px of a finger's, from 11 of a mouse's.
    for (const count of [41, 80, 200, 500]) {
      assert.equal(ends(count, touch, [16, 0]), "stay", `16px of ${count}`);
      assert.equal(ends(count, mouse, [11, 0]), "stay", `a mouse's 11px of ${count}`);
    }
    // Let go on the row a wander came to, it goes there, as ever.
    assert.equal(ends(41, touch, [14]), "jump");
    // The two steps on one row: 4px past the slop comes to it, 7px is on it still, and tells the drag.
    assert.equal(S.scrubTo(20, 4, 41), S.scrubTo(20, 7, 41));
    assert.equal(ends(41, touch, [14, 17, 10]), "stay", "pulled 4, 7, 0");
    assert.equal(S.scrubStrayed(20, 21, 4), false);
    assert.equal(S.scrubStrayed(20, 21, 7), true);
    assert.equal(S.scrubStrayed(20, 21, -6), true, "either way");
    assert.equal(S.scrubStrayed(20, 20, 40), false, "held at an end, it never left its row");
    // So `slide` tells it before it lets a move on the same row go by.
    const src = code(read("thread/TurnScrubber.tsx"));
    const slide = src.slice(src.indexOf("const slide = "), src.indexOf("const letGo = "));
    assert.match(slide, /if \(scrubStrayed\(d\.from, at, pull\)\) d\.strayed = true;\s*if \(at === d\.at\) return;/);
    assert.equal(src.split("strayed = true").length, 2, "told in one place");
  });

  test("the click a drag ends in is spent however late it comes, once; the keys' own never", () => {
    const src = code(read("thread/TurnScrubber.tsx"));
    assert.match(src, /const clicked = \(e: MouseEvent\) => \{\s*if \(e\.detail === 0\) return toggle\(\);\s*const spent = dropped;\s*dropped = false;\s*if \(!spent\) toggle\(\);\s*\};/);
    assert.match(src, /onClick=\{clicked\}/);
    assert.doesNotMatch(src, /setTimeout\(\(\) => \(?dropped/, "no window of time to miss");
    assert.match(src, /const press = \(e: PointerEvent\) => \{\s*dropped = false;/, "the next press is its own");
  });

  test("Up, Down, Home and End walk Show earlier with the rows", () => {
    assert.match(read("thread/TurnScrubber.tsx"), /const rows = \[\.\.\.outline\.querySelectorAll<HTMLElement>\("\.te-earlier, \.te-row"\)\];/);
  });

  test("P2-2: let go, a drag goes to another row; on its own it is the press it was meant as, or given up", () => {
    assert.equal(S.dragEnd({ from: 4, at: 2, strayed: true }, true), "jump");
    assert.equal(S.dragEnd({ from: 4, at: 4, strayed: false }, true), "press", "a tap whose finger wandered");
    assert.equal(S.dragEnd({ from: 4, at: 4, strayed: true }, true), "stay", "come back to where it set out: given up");
    for (const d of [{ from: 4, at: 2, strayed: true }, { from: 4, at: 4, strayed: false }]) assert.equal(S.dragEnd(d, false), "stay", "taken away by the system (pointercancel): never a jump, never a press");
    assert.equal(S.dragEnd({ from: 4, at: -1, strayed: false }, true), "stay");
  });

  test("the mark rolls the way the thread went, and never as earlier turns only count it anew", () => {
    const at = (list, id) => ({ id, at: S.placeOf(list, id).at });
    const [a, b, , d] = all.map((l) => l.id);
    assert.equal(S.rollOf(all, at(all, b), at(all, d)), 1);
    assert.equal(S.rollOf(all, at(all, d), at(all, a)), -1);
    assert.equal(S.rollOf(all, undefined, at(all, a)), 0, "as it is first drawn");
    assert.equal(S.rollOf(all, { id: null, at: 0 }, at(all, a)), 0, "from nowhere");
    // Two earlier turns read in: the same landmark two higher, and one read on to in the same moment.
    const grown = S.buildLandmarks({ turns: [me("e1", "x"), me("e2", "y"), me("m1", "a"), ag("a1", [ID("ask", 1)], [del(ID("del", 1), "N.md")]), me("m2", "b"), me("m3", "c")], ask: askOf });
    assert.equal(S.placeOf(grown, b).at, S.placeOf(all, b).at + 2);
    assert.equal(S.rollOf(grown, at(all, b), at(grown, b)), 0, "the same landmark, counted anew");
    assert.equal(S.rollOf(grown, at(all, b), at(grown, a)), 0, "read back by one as they came in: 2 to 3 is no way on");
    // A prompt sent at the end numbers nothing before it anew: a step on to it rolls.
    const sent = [...all, ...S.buildLandmarks({ turns: [me("m4", "d")], ask: askOf })];
    assert.equal(S.rollOf(sent, at(all, all[4].id), at(sent, "p:m4")), 1);
  });

  test("a drag starts from the reader's row; in a filter that leaves it out, from the last one before it", () => {
    assert.equal(S.scrubFrom(all, all, all[3].id), 3);
    const prompts = S.filterLandmarks(all, "prompt");
    assert.equal(S.scrubFrom(all, prompts, all[2].id), 0, "from a deliverable: the prompt it came of");
    assert.equal(S.scrubFrom(all, prompts, all[4].id), 2);
    assert.equal(S.scrubFrom(all, S.filterLandmarks(all, "ask"), all[0].id), 0, "none before it: the first");
    assert.equal(S.scrubFrom(all, all, null), 4, "nowhere yet: the end, where a thread opens");
  });

  // itm_01MAVMZ3: what stands in the middle of a kind the reader's own landmark is not of.
  test("the row nearest the reader in a kind that leaves theirs out: by the thread's order, of two as near the one before", () => {
    const long = S.buildLandmarks({ turns: [me("m1", "a"), me("m2", "b"), ag("a1", [ID("ask", 1)]), me("m3", "c"), ag("a2", [ID("ask", 2)], [del(ID("del", 1), "N.md")]), me("m4", "d"), ag("a3", [], [del(ID("del", 2), "O.md")])], ask: askOf });
    const [m1, , ask1, , ask2, del1, , del2] = long.map((l) => l.id);
    const near = (kind, active) => { const list = S.filterLandmarks(long, kind); return list[S.nearestRow(long, list, active)]?.id; };
    assert.equal(near("prompt", ask1), "p:m2", "a prompt either side: the one before");
    assert.equal(near("prompt", ask2), "p:m3", "the one before, right by it");
    assert.equal(near("prompt", del1), "p:m4", "the one after, nearer than the one before");
    assert.equal(near("prompt", del2), "p:m4", "at the thread's end: the last");
    assert.equal(near("ask", m1), ask1, "at its start: the first");
    assert.equal(near("deliverable", ask1), del1, "none before it");
    for (const l of long) assert.equal(near("all", l.id), l.id, "their own where the kind keeps it");
    // Not known yet, or gone from the thread: the list's top.
    for (const nowhere of [null, "a:gone"]) assert.equal(near("prompt", nowhere), "p:m1");
    assert.equal(S.nearestRow(long, [], ask1), -1);
    assert.equal(S.nearestRow([], [], null), -1);
  });

  // itm_01MAWYMK: a kind whose last landmark went listed nothing, and with one other kind left no filter was drawn to leave it by.
  test("the kind chosen is listed while the thread has any of it, then every kind", () => {
    const turns = [me("m1", "a"), ag("a1", [], [del(ID("del", 1), "N.md")]), me("m2", "b")];
    const had = S.buildLandmarks({ turns, ask: askOf });
    const gone = S.buildLandmarks({ turns: turns.map((t) => (t.kind === "ag" ? { ...t, deliverables: [] } : t)), ask: askOf });
    assert.equal(S.listedFilter(had, "deliverable"), "deliverable");
    assert.equal(S.outlineFilters(gone).length, 2, "no filter drawn: All and one kind");
    assert.equal(S.listedFilter(gone, "deliverable"), "all");
    assert.equal(S.filterLandmarks(gone, S.listedFilter(gone, "deliverable")).length, 2);
    assert.equal(S.hopTarget(gone, S.listedFilter(gone, "deliverable"), "p:m2", -1)?.id, "p:m1", "the keys go on");
    for (const f of ["all", "prompt"]) assert.equal(S.listedFilter(gone, f), f);
    assert.equal(S.listedFilter([], "ask"), "all");
  });

  test("by the pane's end edge: 16px in, the gutter's middle where it is narrow, 8px clear of the column at least", () => {
    const [mouse, finger] = [S.RAIL_SIZE.fine.w, S.RAIL_SIZE.coarse.w];
    assert.equal(S.railEnd(1440, mouse), 16);
    assert.equal(S.railEnd(S.RAIL_LEAST, mouse), 14);
    assert.equal(S.railEnd(S.RAIL_LEAST_COARSE, finger), 10);
    for (const [w, size] of [[S.RAIL_LEAST, mouse], [S.RAIL_LEAST_COARSE, finger], [1100, mouse], [1194, finger]]) {
      const end = S.railEnd(w, size);
      assert.ok(end >= 8 && S.gutterOf(w) - size - end >= 8, `${w}: ${end}px from the edge, ${S.gutterOf(w) - size - end}px from the column`);
    }
  });

  // dec_01MAN2HKA8RV27ZAKDEA0XT70J (ask_01MAN22CGHVJMABMD7E1DGW7WK): the owner chose "Switch to No numbers".
  test("the capsule draws no number: which of how many is its name, however long the thread", () => {
    const scrub = said(read("thread/TurnScrubber.tsx"));
    const rules = read("thread/thread-ergonomics.css").replace(/\/\*[\s\S]*?\*\//g, "");
    assert.match(scrub, /aria-label=\{place\(\)\.at \? t\("thread\.scrub\.outlineAt", \{ at: String\(place\(\)\.at\), of: String\(place\(\)\.of\) \}\) : "Turn outline"\}/, "read aloud in full");
    // Forty turns, a hundred, a thousand: the place is counted whole, and nothing of the capsule is set by how many.
    for (const n of [2, 40, 150, 1240]) {
      const many = Array.from({ length: n }, (_, i) => ({ id: `p:${i}` }));
      assert.deepEqual([S.placeOf(many, "p:0"), S.placeOf(many, `p:${n - 1}`), S.placeOf(many, null)], [{ at: 1, of: n }, { at: n, of: n }, { at: 0, of: n }]);
    }
    // The numbers' look, its sizes and the draft's switch are gone, not left beside it.
    assert.doesNotMatch(scrub + rules, /te-(?:at|of|bar|plus|roll)(?![\w-])|te-roll|data-two|data-long|data-look|pill[.:]te/);
    for (const gone of ["shortCount", "LONG_COUNT", "RAIL_LOOK", "railLook"]) assert.equal(S[gone], undefined, gone);
  });

  test("the capsule stands still as Jump to latest's band comes and goes", () => {
    const desk = read("design/r5d-pals-desk.css");
    const [plain, up] = [/\n\.desk-band\{[^}]*min-height:(\d+)px/, /\n\.desk-band\.up\{min-height:(\d+)px/].map((re) => Number(desk.match(re)?.[1]));
    assert.equal(S.JUMP_BAND, Math.max(plain, up), "the band at its tallest");
    // The band takes its height from the messages: the same height with none, with it, and with it taller for an ask that
    // waits, so the same middle.
    for (const band of [0, plain, up]) assert.equal(S.steadyHeight(713 - band, band), 713 - S.JUMP_BAND, `a ${band}px band`);
    assert.equal(S.steadyHeight(30, 0), 0);
  });

  test("never where the messages are too short to hold it whole", () => {
    const at = (o) => S.railShown({ phone: false, covered: false, width: 1100, coarse: false, landmarks: 4, ...o });
    assert.equal(at({ height: 120 }), true);
    assert.equal(at({ height: 119 }), false, "the Outline at its least, with its filter, is 120px");
    assert.equal(S.outlineMost(0, false, true), 120);
    assert.equal(at({ height: 163, coarse: true }), false);
    assert.equal(at({ height: 164, coarse: true }), true);
    assert.equal(at({ height: 0 }), false, "not before it is measured");
  });

  test("shown in a pane of 880px and up (896 under a finger: the 768 column and its gutters), never on a phone, a covered pane, or with one landmark", () => {
    const at = (o) => S.railShown({ phone: false, covered: false, width: 1100, coarse: false, landmarks: 4, ...o });
    assert.equal(at({}), true);
    assert.equal(S.THREAD_COL, 768);
    assert.equal(S.RAIL_LEAST, 880);
    assert.equal(S.RAIL_LEAST_COARSE, 896);
    assert.equal(at({ width: 879 }), false);
    assert.equal(at({ width: 880 }), true);
    assert.equal(at({ width: 888, coarse: true }), false);
    assert.equal(at({ width: 896, coarse: true }), true);
    assert.equal(at({ phone: true }), false);
    assert.equal(at({ covered: true }), false);
    assert.equal(at({ landmarks: 1 }), false);
    assert.equal(at({ tile: true }), false, "P1-1: a preview's Tile holds the gutter");
    assert.equal(at({ tile: false }), true);
    assert.equal(S.gutterOf(880), 56);
    assert.equal(S.gutterOf(1100), 166);
    assert.equal(S.gutterOf(780), 16);
    assert.deepEqual([S.outlineMode({ phone: false, rail: true }), S.outlineMode({ phone: false, rail: false }), S.outlineMode({ phone: true, rail: false })], ["pop", "over", "sheet"]);
  });
});

describe("the thread's Deliverables and files", () => {
  const chart = (title, kind) => "```chart\n" + JSON.stringify({ kind, title, labels: ["a"], series: [{ name: "s", values: [1] }] }) + "\n```";
  const table = (title, rows) => "```table\n" + JSON.stringify({ title, columns: [{ key: "a", label: "A" }], rows: Array.from({ length: rows }, (_, i) => ({ a: i })) }) + "\n```";
  const view = (title) => "```html-view\n" + JSON.stringify({ id: "v", title, html: "<p>hi</p>" }) + "\n```";
  const attached = (block) => `Here you go\n\n\`\`\`pill-attached\n${JSON.stringify(block)}\n\`\`\``;
  const T0 = 1_800_000_000_000;
  const turns = [
    { kind: "me", key: "m1", at: T0, text: "Make the deck", files: [{ id: ID("att", 1), name: "brief.pdf", mime: "application/pdf" }] },
    { kind: "ag", key: "a1", at: T0 + 10, texts: [`Here.\n\n${chart("Orders by day", "bar")}\n\n${table("Slowest routes", 3)}\n\n![Mock](/work/mock.png)\n\n[The report](/work/report.pdf) and [a page](https://example.com/x.pdf)`] },
    { kind: "me", key: "m2", at: T0 + 20, text: "And this photo", files: [{ id: ID("att", 2), name: "IMG_1.jpg", mime: "image/jpeg" }, { id: ID("att", 3), name: "notes.txt", mime: "text/plain" }] },
    { kind: "ag", key: "a2", at: T0 + 30, texts: [view("Pick a tier"), chart("Latency", "line")] },
    { kind: "me", key: "m3", at: T0 + 40, text: "Sending the deck again", files: [{ id: ID("att", 9), name: "deck.pdf", mime: "application/pdf" }] },
  ];
  const deliverables = [{ id: ID("del", 1), name: "Deck.pdf", media_type: "application/pdf", revision_count: 2, updated_at: T0 + 35, attachment: ID("att", 9), turnKey: "a2", beside: true }, { id: ID("del", 2), name: "Launch build", media_type: "application/vnd.pill.app-build", revision_count: 1, updated_at: T0 + 5, release: true, turnKey: "a1" }];
  const list = A.buildAssets({ deliverables, turns });

  test("every kind, newest first, each once (a deliverable's own file sent again is not listed twice)", () => {
    assert.deepEqual(
      list.map((a) => [a.category, a.name]),
      [
        ["deliverable", "Deck.pdf"],
        ["chart", "Latency"],
        ["chart", "Pick a tier"],
        ["image", "IMG_1.jpg"],
        ["file", "notes.txt"],
        ["pdf", "The report"],
        ["image", "mock.png"],
        ["chart", "Slowest routes"],
        ["chart", "Orders by day"],
        ["deliverable", "Launch build"],
        ["pdf", "brief.pdf"],
      ],
    );
    assert.ok(!list.some((a) => a.name === "deck.pdf"), "the deliverable's attachment is the deliverable");
    assert.ok(!list.some((a) => /example\.com|x\.pdf/.test(a.name)), "a page on the web is no file of the thread");
  });

  test("tokens: what it is, Beside, its revision, a chart's kind, a table's rows; never a sentence or an id", () => {
    const by = (n) => list.find((a) => a.name === n);
    assert.equal(by("Deck.pdf").type, "PDF");
    assert.deepEqual(by("Deck.pdf").tokens, ["Beside", "Rev 2"]);
    assert.equal(by("Launch build").type, "App build");
    assert.deepEqual(by("Orders by day").tokens, ["Bar"]);
    assert.deepEqual(by("Slowest routes").tokens, ["3 rows"]);
    assert.equal(by("Pick a tier").type, "View");
    assert.equal(by("IMG_1.jpg").type, "Image");
    for (const a of list) {
      for (const w of [a.name, a.type, ...a.tokens]) {
        assert.doesNotMatch(w, /\b(del|ask|att|thr)_[0-9A-Z]{26}\b/);
        assert.doesNotMatch(w, /·/);
      }
    }
  });

  test("how each opens: a deliverable by its id, a kept file, a machine's file, a chart by its place in its turn", () => {
    const by = (n) => list.find((a) => a.name === n).open;
    assert.deepEqual(by("Deck.pdf"), { kind: "deliverable", id: ID("del", 1) });
    assert.deepEqual(by("IMG_1.jpg"), { kind: "kept", id: ID("att", 2), name: "IMG_1.jpg" });
    assert.deepEqual(by("The report"), { kind: "node", path: "/work/report.pdf", node: null });
    assert.deepEqual(by("Latency"), { kind: "viz", viz: "chart", nth: 0, title: "Latency" });
    assert.deepEqual(by("Orders by day"), { kind: "viz", viz: "chart", nth: 0, title: "Orders by day" });
    assert.deepEqual(by("Slowest routes"), { kind: "viz", viz: "table", nth: 0, title: "Slowest routes" });
  });

  test("a message's attached block: its uploads and its files on a machine", () => {
    const block = { v: 1, attachments: [{ id: ID("att", 5), name: "scan.pdf", mime: "application/pdf" }], files: [{ node: "nod_1", path: "/home/me/plan.md" }] };
    const text = `Have a look\n\nAttached:\n- scan.pdf\n- plan.md\n\n\`\`\`pill-attached\n${JSON.stringify(block)}\n\`\`\``;
    const got = A.buildAssets({ deliverables: [], turns: [{ kind: "me", key: "m1", at: T0, text }] });
    assert.deepEqual(got.map((a) => [a.category, a.name, a.open.kind]).sort(), [["file", "plan.md", "node"], ["pdf", "scan.pdf", "kept"]]);
    assert.deepEqual(got.find((a) => a.name === "plan.md").open, { kind: "node", path: "/home/me/plan.md", node: "nod_1" });
  });

  test("M9: the same path on two machines is two files; a deliverable's own file met again on its machine is not", () => {
    const block = (node) => ({ v: 1, attachments: [], files: [{ node, path: "/srv/report.pdf" }] });
    const msg = (key, at, node) => ({ kind: "me", key, at, text: `See\n\nAttached:\n- report.pdf\n\n\`\`\`pill-attached\n${JSON.stringify(block(node))}\n\`\`\`` });
    const two = A.buildAssets({ deliverables: [], turns: [msg("m1", T0, "nod_a"), msg("m2", T0 + 1, "nod_b")] });
    assert.equal(two.length, 2, JSON.stringify(two.map((a) => a.key)));
    const own = A.buildAssets({ deliverables: [{ id: ID("del", 7), name: "Report.pdf", revision_count: 1, updated_at: T0 + 5, node: "nod_a", path: "/srv/report.pdf" }], turns: [msg("m1", T0, "nod_a")] });
    assert.deepEqual(own.map((a) => a.category), ["deliverable"]);
  });

  test("M-b: on the thread's own machine, a file attached from it and the agent's link to its path are one row", () => {
    const block = (node) => ({ v: 1, attachments: [], files: [{ node, path: "/srv/report.pdf" }] });
    const sent = (key, at, node) => ({ kind: "me", key, at, text: `See\n\nAttached:\n- report.pdf\n\n\`\`\`pill-attached\n${JSON.stringify(block(node))}\n\`\`\`` });
    const linked = (key, at) => ({ kind: "ag", key, at, texts: ["[The report](/srv/report.pdf)"] });
    const keys = (l) => JSON.stringify(l.map((a) => a.key));
    // Either order: attached then linked, linked then attached. The newest turn's row stands, as its own.
    const orders = [
      { turns: [sent("m1", T0, "nod_a"), linked("a1", T0 + 1)], key: "n::/srv/report.pdf", turnKey: "a1", node: null },
      { turns: [linked("a1", T0), sent("m1", T0 + 1, "nod_a")], key: "n:nod_a:/srv/report.pdf", turnKey: "m1", node: "nod_a" },
    ];
    for (const { turns, key, turnKey, node } of orders) {
      const one = A.buildAssets({ deliverables: [], turns, node: "nod_a" });
      assert.equal(one.length, 1, keys(one));
      assert.equal(one[0].key, key, keys(one));
      assert.equal(one[0].turnKey, turnKey);
      assert.deepEqual(one[0].open, { kind: "node", path: "/srv/report.pdf", node });
      // With no machine said, nothing is taken for the same (as before).
      assert.equal(A.buildAssets({ deliverables: [], turns }).length, 2);
      assert.equal(A.buildAssets({ deliverables: [], turns, node: null }).length, 2);
    }
    // A file attached from another machine and a link that names none: two files.
    const remote = A.buildAssets({ deliverables: [], turns: [sent("m1", T0, "nod_b"), linked("a1", T0 + 1)], node: "nod_a" });
    assert.equal(remote.length, 2, keys(remote));
    // M9 stands: the same path on two machines is two rows, the thread's machine said or not.
    const two = A.buildAssets({ deliverables: [], turns: [sent("m1", T0, "nod_a"), sent("m2", T0 + 1, "nod_b")], node: "nod_a" });
    assert.equal(two.length, 2, keys(two));
    // A deliverable on another machine never swallows the thread's own file at the same path.
    const d = (node) => ({ id: ID("del", 8), name: "Report.pdf", revision_count: 1, updated_at: T0 + 5, node, path: "/srv/report.pdf" });
    const apart = A.buildAssets({ deliverables: [d("nod_b")], turns: [sent("m1", T0, "nod_a")], node: "nod_a" });
    assert.deepEqual(apart.map((a) => a.category).sort(), ["deliverable", "pdf"]);
    const apartLink = A.buildAssets({ deliverables: [d("nod_b")], turns: [linked("a1", T0)], node: "nod_a" });
    assert.equal(apartLink.length, 2, keys(apartLink));
    // On the thread's machine, or with no machine said, it is the same file met again.
    assert.deepEqual(A.buildAssets({ deliverables: [d("nod_a")], turns: [sent("m1", T0, "nod_a"), linked("a2", T0 + 1)], node: "nod_a" }).map((a) => a.category), ["deliverable"]);
    assert.deepEqual(A.buildAssets({ deliverables: [d(null)], turns: [linked("a1", T0)], node: "nod_a" }).map((a) => a.category), ["deliverable"]);
    assert.deepEqual(A.buildAssets({ deliverables: [d("nod_b")], turns: [linked("a1", T0)] }).map((a) => a.category), ["deliverable"]);
  });

  test("M-b: one AssetCache across the thread's machine said, then not: each turn's read holds no machine", () => {
    const block = { v: 1, attachments: [], files: [{ node: "nod_a", path: "/srv/report.pdf" }] };
    const turns = [
      { kind: "me", key: "m1", at: T0, text: `See\n\nAttached:\n- report.pdf\n\n\`\`\`pill-attached\n${JSON.stringify(block)}\n\`\`\`` },
      { kind: "ag", key: "a1", at: T0 + 1, texts: ["[The report](/srv/report.pdf)"] },
    ];
    const cache = new Map();
    const reads = () => ["m1", "a1"].map((k) => cache.get(k).list);
    const plain = (node) => A.buildAssets({ deliverables: [], turns, node });
    const seq = [null, "nod_a", null];
    let held = null;
    for (const node of seq) {
      const got = A.buildAssets({ deliverables: [], turns, cache, node });
      assert.deepEqual(got, plain(node), `as read afresh, node ${node}`);
      assert.equal(got.length, node ? 1 : 2, JSON.stringify(got.map((a) => a.key)));
      if (held) reads().forEach((l, n) => assert.equal(l, held[n], "the same read: no machine in its signature"));
      held ??= reads();
      // The reads stay as the turns hold them: the link names no machine, the attachment its own.
      assert.deepEqual(reads().map((l) => l.map((a) => [a.key, a.open.node])), [[["n:nod_a:/srv/report.pdf", "nod_a"]], [["n::/srv/report.pdf", null]]]);
    }
  });

  test("filters: All, then only the categories the thread has; the field matches a name or a type", () => {
    assert.deepEqual(A.assetFilters(list).map((p) => [p.id, p.label, p.count]), [["all", "All", 11], ["deliverable", "Deliverables", 2], ["chart", "Charts", 4], ["pdf", "PDFs", 2], ["image", "Images", 2], ["file", "Files", 1]]);
    assert.deepEqual(A.filterAssets(list, "pdf").map((a) => a.name), ["The report", "brief.pdf"]);
    assert.deepEqual(A.filterAssets(list, "all", "TABLE").map((a) => a.name), ["Slowest routes"]);
    assert.equal(A.FILTER_FIELD_FROM, 8);
    assert.equal(A.assetsLabel(4), "Deliverables and files, 4");
  });

  test("each turn read once while its words stay the same; a turn gone from the window is let go", () => {
    const cache = new Map();
    const first = A.buildAssets({ deliverables, turns, cache });
    const held = cache.get("a1").list;
    const again = A.buildAssets({ deliverables, turns, cache });
    assert.equal(cache.get("a1").list, held, "the same read");
    assert.equal(A.sameAssets(first, again), true);
    const grown = turns.map((t) => (t.key === "a2" ? { ...t, texts: [...t.texts, table("More", 1)] } : t));
    const after = A.buildAssets({ deliverables, turns: grown, cache });
    assert.equal(cache.get("a1").list, held, "an untouched turn is not read again");
    assert.equal(A.sameAssets(first, after), false);
    A.buildAssets({ deliverables, turns: turns.slice(2), cache });
    assert.equal(cache.has("a1"), false);
  });

  test("kinds by type or by name", () => {
    assert.equal(A.keptCategory({ name: "x", mime: "application/pdf" }), "pdf");
    assert.equal(A.keptCategory({ name: "x.PNG", mime: "" }), "image");
    assert.equal(A.keptCategory({ name: "logo.svg", mime: "image/svg+xml" }), "image");
    assert.equal(A.keptCategory({ name: "a.zip", mime: "application/zip" }), "file");
    // A DXF or DWG is typed as a picture no browser draws: a file, as the Deliverables list has it, named with its ending or not.
    for (const mime of ["image/vnd.dxf", "image/vnd.dwg", "image/x-dxf", "image/x-dwg", "image/dxf", "image/dwg", "Image/Vnd.DXF; charset=utf-8"])
      for (const name of ["Floor plan", "Floor plan.dxf"]) {
        assert.equal(A.keptCategory({ name, mime }), "file", `${name}, ${mime}`);
        assert.equal(A.typeWord(mime, name), "Deliverable", `${name}, ${mime}`);
      }
    const [cad] = A.turnAssets({ kind: "me", key: "m1", at: 1, text: "", files: [{ id: "att_1", name: "Floor plan", mime: "image/vnd.dwg" }] });
    assert.deepEqual([cad.category, cad.type], ["file", "File"]);
    assert.equal(A.keptCategory({ name: "Scan", mime: "image/tiff" }), "image");
    assert.equal(A.typeWord("image/png", "Scan"), "Image");
    // A release is what its card's head says: an app build, or a web deploy (NI-W1).
    assert.equal(A.typeWord("application/vnd.pill.release+json", "pill-site", "Web deploy"), "Web deploy");
    assert.equal(A.typeWord("application/vnd.pill.release+json", "Launch build", true), "App build");
    assert.equal(A.typeWord("text/markdown", "a.md"), "Doc");
    assert.equal(A.typeWord("", "budget.xlsx"), "Sheet");
    assert.equal(A.typeWord("application/octet-stream", "blob"), "Deliverable");
  });
});

describe("the one side region", () => {
  test("the drawer stands where Find's linked results stand", () => {
    assert.equal(P.assetsMode(1200, false), "beside");
    assert.equal(P.assetsMode(899, false), "over");
    assert.equal(P.assetsMode(1200, true), "sheet");
    // Find's results first, a file before both (the drawer steps the lineage aside in `useThreadLayout`).
    assert.equal(P.sideShows({ fileOpen: true, search: true, lineage: "beside" }), "file");
    assert.equal(P.sideShows({ fileOpen: false, search: true, lineage: "beside" }), "search");
  });

  // Follow-up 3 N1: whether the side region covers the pane (⌘↑ / ⌘↓ not the pane's then), for each of its five
  // occupants (a file, Find's linked results, a session's screenshots, Deliverables and files, the lineage) at each
  // place it stands: beside (1200px of host), over (899px), a phone's sheet (1200px, phone), Expanded, closed.
  test("sideCovers: every occupant at every place; a file before a panel before the lineage", () => {
    const at = { beside: { host: 1200, phone: false }, over: { host: 899, phone: false }, sheet: { host: 1200, phone: true } };
    const none = { lineage: "closed", fileOpen: false, fileExpanded: false, panelOpen: false };
    const want = { beside: false, over: true, sheet: true };
    // A file: beside from 900px of host; over under it and on a phone; Expanded or in Compare covers it anywhere.
    for (const [place, h] of Object.entries(at)) {
      assert.equal(P.sideCovers({ ...h, ...none, fileOpen: true }), want[place], `a file, ${place}`);
      assert.equal(P.sideCovers({ ...h, ...none, fileOpen: true, fileExpanded: true }), true, `a file Expanded, ${place}`);
    }
    // Find's linked results, a session's screenshots, Deliverables and files: one 320px panel, where Find's results stand
    // (the drawer's `assetsMode` and the strip's `stripMode` are `searchMode` itself, asserted below and in the wiring).
    for (const [place, h] of Object.entries(at)) {
      assert.equal(P.sideCovers({ ...h, ...none, panelOpen: true }), want[place], `a panel, ${place}`);
      assert.equal(P.searchMode(h.host, h.phone) !== "beside", want[place], `a panel stands where searchMode says, ${place}`);
    }
    assert.equal(P.assetsMode, P.searchMode, "the drawer stands where Find's results stand");
    assert.match(read("thread/SessionScreenshotStrip.tsx"), /^export const stripMode = searchMode;$/m, "the screenshots stand where Find's results stand");
    // The lineage: over covers, beside and closed do not (on a phone its sheet is its own, not this region's mode).
    for (const h of Object.values(at)) {
      assert.equal(P.sideCovers({ ...h, ...none, lineage: "over" }), true, "the lineage over");
      assert.equal(P.sideCovers({ ...h, ...none, lineage: "beside" }), false, "the lineage beside");
      assert.equal(P.sideCovers({ ...h, ...none }), false, "nothing open");
    }
    // Closed: an Expanded flag without a file open, or nothing at all, covers nothing.
    assert.equal(P.sideCovers({ ...at.over, ...none, fileExpanded: true }), false, "Expanded with no file");
    // Precedence: the file first, then a panel, then the lineage.
    assert.equal(P.sideCovers({ ...at.beside, lineage: "over", fileOpen: true, fileExpanded: false, panelOpen: true }), false, "a file beside wins over a panel and the lineage over");
    assert.equal(P.sideCovers({ ...at.beside, lineage: "over", fileOpen: false, panelOpen: true }), false, "a panel beside wins over the lineage over");
    assert.equal(P.sideCovers({ ...at.over, lineage: "closed", fileOpen: true, panelOpen: false }), true, "a file over covers");
    assert.equal(P.sideCovers({ ...at.over, lineage: "beside", fileOpen: false, panelOpen: true }), true, "a panel over covers though the lineage is beside");
    assert.equal(P.sideCovers({ ...at.sheet, lineage: "closed", fileOpen: true, fileExpanded: false, panelOpen: true }), true, "a phone's file covers");
  });
});

describe("the wiring, read from its source", () => {
  const thread = code(read("thread/Thread.tsx"));
  const layout = code(read("thread/ThreadLayout.tsx"));
  const drawer = said(read("thread/ThreadAssetsDrawer.tsx"));
  const scrub = said(read("thread/TurnScrubber.tsx"));
  const css = read("thread/thread-ergonomics.css");

  test("the drawer holds the one side region: the lineage steps aside, Find's results and screenshots give way, a file steps out first", () => {
    assert.match(thread, /assetsOpen: \(\) => assetsOpen\(\) && !beside\(\),/);
    assert.match(layout, /const mode = \(\): PanelMode => \(i\.assetsOpen\?\.\(\) \? "closed" : sideShows\(/);
    assert.match(thread, /const openAssets = \(\) => \{\s*setFindLinked\(false\);\s*setShotsOf\(null\);/);
    assert.match(thread, /void Promise\.resolve\(leaveBeside\(props\.id\)\)\.then\(\(ok\) => ok !== false && showAssets\(\)\);/);
    assert.match(thread, /onLinked: \(on\) => \{\s*if \(!on\) return setFindLinked\(false\);\s*setAssetsOpen\(false\);/);
    // One side-region measure for the pane, its drawing and the rail (main's `linBeside`/`sideWidth`), the drawer in it.
    assert.match(thread, /const linBeside = \(\) => layout\.mode\(\) === "beside" \|\| \(\(findPanel\(\) \|\| stripPanel\(\) \|\| assetsPanel\(\)\) && searchMode/);
    assert.match(thread, /data-lin=\{linBeside\(\) \? "beside" : undefined\}/);
    assert.match(thread, /const railWidth = \(\) => Math\.max\(0, layout\.host\(\) - sideWidth\(\)\);/);
    assert.match(thread, /onClick=\{\(e\) => pressLineage\(e\)\}/);
    assert.match(layout, /export function AssetsFrame\(/);
    assert.match(layout, /under: rawMode/);
  });

  test("measurePane counts the drawer's 320px beside the pane; the rail stands beside the messages alone", () => {
    assert.match(thread, /const width = Math\.max\(0, sectionEl\.clientWidth - sideWidth\(\)\);/);
    assert.match(thread, /const height = steadyHeight\(scroller\.offsetHeight, sectionEl\.querySelector<HTMLElement>\(":scope > \.desk > \.desk-band"\)\?\.offsetHeight \?\? 0\);/);
    assert.match(thread, /setMsgsBox\(\{ top: scroller\.offsetTop, height \}\)/);
    assert.match(thread, /createEffect\(assetsShown, \(\) => scheduleMeasurePane\(\)\);/);
    // The rail's reads of where each landmark stands are the layout's own: the end is never let go of for them.
    assert.match(thread, /const readMarks = \(\) => \{\s*if \(!scroller\) return null;\s*follow\.noteMeasure\(scroller\.scrollHeight\);/);
  });

  test("Step 4: the rail gives way to a Tile; the end is let go of only once the pane moved; the keys and Lineage respect the side region", () => {
    // P1-1
    // M-c: by the previews' own measures, so the rail and the Tile never disagree.
    assert.match(thread, /const tileShown = \(\) =>\s*\(slotShown\(\) \|\| liveShown\(\)\) && formFor\(\{ pane: paneRoom\(\)\.width, coarse: coarse\(\), phone: phone\(\), gutter: paneRoom\(\)\.gutter \}\) === "tile";/);
    assert.match(thread, /railShown\(\{[^}]*tile: tileShown\(\) \}\)/);
    // P2-2: written first; let go of only when it moved.
    const land = thread.slice(thread.indexOf("const landOn = async"), thread.indexOf("const goTo = async"));
    assert.ok(land.indexOf("scroller.scrollTop = before + off;") < land.indexOf("follow.stuck = false;"), "the scroll is written before the end is let go of");
    // R1: let go of only when it moved up; a move down (a streaming thread's held pane brought to its end) stays held.
    assert.match(land, /if \(Math\.abs\(scroller\.scrollTop - before\) < 1\) break;[\s\S]*?if \(!letGo && scroller\.scrollTop < before - 1\) \{\s*letGo = true;\s*follow\.stuck = false;/);
    // R2-1: any landing that moved the pane, up or down, is held still while the turns around it measure, unless it
    // rests held at the live end (as `toReading`).
    assert.match(land, /if \(Math\.abs\(scroller\.scrollTop - before\) < 1\) break;\s*moved = true;/);
    assert.match(land, /while \(moved && !follow\.stuck && live\(\) && scroller && !own\(\)/);
    assert.doesNotMatch(land, /while \(letGo/);
    // P2-3 + M4 + M3
    const hop = thread.slice(thread.indexOf("const onHopKey = "), thread.indexOf('document.addEventListener("keydown", onHopKey)'));
    // A file Expanded or in Compare: one of the side region's covers (Follow-up 3, `sideCovers`).
    assert.match(hop, /if \(untrack\(sideCovering\)\) return;/);
    assert.equal(P.sideCovers({ host: 1440, phone: false, lineage: "closed", fileOpen: true, fileExpanded: true, panelOpen: false }), true);
    assert.match(hop, /if \(at\?\.closest\("\.dlp, \.dlv, \.lnp"\)\) return;/);
    assert.ok(hop.indexOf("e.preventDefault();") < hop.indexOf("hopTarget("), "the keys are the hop's at either end too");
    assert.match(hop, /const active = pendingMark \?\? r\?\.active \?\? null;/);
    assert.match(thread, /pendingMark = mark;[\s\S]*finally \{\s*if \(gen === jumpGen\) pendingMark = null;/);
    // P2-4
    assert.match(thread, /const pressLineage = \(e: Event\) => \{\s*if \(assetsOpen\(\)\) \{\s*setAssetsOpen\(false\);\s*if \(!beside\(\) && layout\.under\(\) !== "closed"\) return;\s*\}\s*layout\.press\(e\);/);
    // M6
    assert.match(thread, /if \(!on\) return void setOutlineFilter\("all"\);/);
  });

  test("Wave N13 follow-up: a chosen pill keeps its fill focused; the thread's machine reaches the assets; the Outline over the pane has the keys", () => {
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    // Fix 1: the faint fill (hover, keyboard focus) comes before the chosen one, so a chosen pill focused keeps 9%.
    const faint = rules.indexOf('.te-pill:hover,.te-pill:focus-visible{color:var(--u-text,var(--text));background:color-mix(in srgb,var(--u-text,var(--text)) 5%,transparent)}');
    const chosen = rules.indexOf('.te-pill[aria-pressed="true"]{color:var(--u-text,var(--text));background:color-mix(in srgb,var(--u-text,var(--text)) 9%,transparent)}');
    assert.ok(faint >= 0 && chosen >= 0 && faint < chosen, "hover and focus-visible before aria-pressed");
    // High Contrast's own block says its focus again, in the system's colours (its test below).
    const themed = rules.replace(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/, "");
    assert.equal(themed.match(/(?<!\.te-seg>)\.te-pill:focus-visible/g)?.length, 1, "the shared rule's focus-visible said once");
    assert.doesNotMatch(rules, /\.te-pill[^{]*:focus(-visible)?[^{]*\{[^}]*outline/, "no ring on a pill");
    // Fix 2 (M-b): the thread's own machine reaches buildAssets, memoized apart (Follow-up 2 Fix 3): a row's other
    // changes never read every turn again.
    assert.match(thread, /const ownNode = createMemo\(\(\) => threadNode\(props\.id, row\(\)\)\);/);
    assert.match(thread, /buildAssets\(\{ deliverables: ds, turns: ts, cache: assetCache, node: ownNode\(\) \}\)/);
    assert.ok(thread.indexOf("const ownNode = createMemo(") < thread.indexOf("const assets = createMemo<Asset[]>("), "defined before the assets memo");
    // Fix 3 (M-d): the Outline over the pane or as a sheet has the keys; beside the rail (pop) the hop goes on.
    const hop = thread.slice(thread.indexOf("const onHopKey = "), thread.indexOf('document.addEventListener("keydown", onHopKey)'));
    assert.match(hop, /if \(untrack\(outlineOpen\) && untrack\(olMode\) !== "pop"\) return;/);
    assert.ok(hop.indexOf('untrack(olMode) !== "pop"') < hop.indexOf("e.preventDefault();"), "blocked before the keys are taken");
  });

  test("Wave N13 follow-ups 2 and 3: the side region over the pane or as a sheet has the keys, the focus on the page too; an idle split pane never hops", () => {
    const hop = thread.slice(thread.indexOf("const onHopKey = "), thread.indexOf('document.addEventListener("keydown", onHopKey)'));
    // Follow-up 3 N1: one guard for every occupant of the one side region, from the pure `sideCovers`.
    assert.match(thread, /import \{ sideCovers \} from "\.\/sidePanel";/);
    assert.match(
      thread,
      /const sideCovering = \(\) =>\s*sideCovers\(\{\s*host: layout\.host\(\),\s*phone: phone\(\),\s*lineage: layout\.mode\(\),\s*fileOpen: !!beside\(\),\s*fileExpanded: !!beside\(\)\?\.view,\s*panelOpen: !!\(findPanel\(\) \|\| stripPanel\(\) \|\| assetsPanel\(\)\),\s*\}\);/,
    );
    assert.match(hop, /if \(untrack\(sideCovering\)\) return;/);
    // The old per-occupant guards are one now; `assetsOver` stays for the drawer's own rows.
    assert.doesNotMatch(hop, /untrack\(assetsPanel\) && untrack\(assetsOver\)/);
    assert.doesNotMatch(hop, /untrack\(beside\)\?\.view/);
    assert.match(thread, /const assetsOver = \(\) => assetsMode\(layout\.host\(\), phone\(\)\) !== "beside";/);
    assert.match(thread, /if \(assetsOver\(\)\) setAssetsOpen\(false\);/);
    // A session's screenshot enlarged covers the pane though its strip stands beside it (`aria-modal="false"`).
    assert.match(hop, /if \(untrack\(stripPanel\) && sectionEl\?\.querySelector\("\.ssp-big"\)\) return;/);
    // Follow-up 3 N2: of two panes side by side, only the active one hops, the focus on the page too.
    assert.match(hop, /if \(!dir \|\| untrack\(hidden\) \|\| untrack\(paneIdle\) \|\| !scroller\?\.isConnected \|\| untrack\(landmarks\)\.length === 0\) return;/);
    // Ahead of the focus checks, so a focus on <body> (a tap on iPad that focuses nothing) never reaches the hop.
    const at = hop.indexOf("const at = ");
    const keys = hop.indexOf("e.preventDefault();");
    assert.ok(at > 0 && keys > at, "the focus is read before the keys are taken");
    for (const guard of ["untrack(paneIdle)", "if (untrack(sideCovering)) return;", 'sectionEl?.querySelector(".ssp-big")']) {
      const i = hop.indexOf(guard);
      assert.ok(i >= 0, `${guard} is in the hop`);
      assert.ok(i < at, `${guard} before the focus is read`);
      assert.ok(i < keys, `${guard} before the keys are taken`);
    }
  });

  test("More offers Turn outline only where the rail has no room; the walk reuses walkTo and the follow", () => {
    assert.match(thread, /<Show when=\{!railOn\(\) && !covered\(\) && landmarks\(\)\.length >= 2\}>\s*<MenuItem class="mi" value="outline">/);
    assert.match(thread, /if \(v === "outline"\) requestAnimationFrame\(\(\) => setOutlineOpen\(true, true\)\);/);
    assert.match(thread, /i < 0 \|\| !\(await walkTo\(i, key, live, landingUnder\)\)/);
    // The landing's own scroll is the list's to draw for at once, never the reader's fling (`list.scrolled`).
    const land = thread.slice(thread.indexOf("const landOn = async"), thread.indexOf("const goTo = async"));
    assert.equal(land.match(/follow\.noteTop\(scroller\.scrollTop\);\s*list\.landed\(turn\);/g)?.length, 1);
    // Named before anything moves too: a turn drawn already takes the screen over from the last jump's.
    assert.match(land, /if \(!follow\.stuck\) list\.landed\(turn\);/);
    // The reader's hand in the frame waited for is asked after before the landing is held again.
    assert.match(land, /await frame\(\);\s*(?:\/\/[^\n]*\s*)*if \(follow\.stuck \|\| !live\(\) \|\| own\(\)\) break;/);
    assert.match(land, /still = holdAt\(find, landingUnder\) \? still \+ 1 : 0;/);
    assert.doesNotMatch(land, /list\.scrolled\(\)/);
    assert.match(thread, /follow\.stuck = false;\s*follow\.upAt = performance\.now\(\);\s*if \(!away\(\)\) setAway\(true\);\s*follow\.watchEnd\(\);/);
    assert.match(thread, /announce\(said\)/);
    // The sent bubble's brief stays as it was (#38280's lane).
    assert.match(thread, /<Show when=\{t\(\)\.key === briefTurn\(\) && splitBrief\(meText\(\)\)\}/);
  });

  test("Solid 2.0: string attributes, no cleanup in a ref", () => {
    for (const src of [drawer, scrub]) {
      assert.doesNotMatch(src, /spellcheck=\{false\}|draggable=\{false\}/);
      assert.doesNotMatch(src, /ref=\{[^}]*onCleanup/);
    }
    assert.match(drawer, /spellcheck="false" autocorrect="off"/);
  });

  test("craft: no mid-dot, no raw id, tokens only, no hue, logical properties, a finger's sizes", () => {
    for (const [name, src] of [["drawer", drawer], ["scrubber", scrub], ["css", css]]) {
      assert.doesNotMatch(src, /·/, `${name}: a mid-dot`);
      assert.doesNotMatch(src, /:dir\(/, `${name}: :dir()`);
    }
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const hues = rules.replace(/rgba\(0,0,0,\.4\)/g, "").match(/#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(|oklch\(|orange/gi) ?? [];
    assert.deepEqual(hues, [], "only tokens (a scrim's fallback aside)");
    assert.doesNotMatch(rules, /(^|[;{\s])(left|right|margin-left|margin-right|padding-left|padding-right)\s*:/m, "logical properties only");
    assert.match(rules, /@media \(pointer:coarse\)\{[\s\S]*\.te-row\{min-height:44px\}[\s\S]*\.te-pill\{height:38px;/);
    // Owner: "Make this much smaller". What is drawn is a third of what it was (36 by 92, 44 by 116); what is pressed is not: each
    // part 24px at least each way, 44 under a finger. The model's figures and the stylesheet's are the same ones.
    assert.deepEqual(S.RAIL_SIZE, { fine: { w: 28, h: 76, side: 5, cap: 10 }, coarse: { w: 44, h: 132, side: 11, cap: 30 } });
    for (const [size, sel, drawn, was, least] of [[S.RAIL_SIZE.fine, "", [18, 56], 36 * 92, 24], [S.RAIL_SIZE.coarse, "[data-coarse]", [22, 72], 44 * 116, 44]]) {
      const at = rules.indexOf(`\n.th>.te-rail${sel}{`);
      const own = rules.slice(at, rules.indexOf("}", at));
      const v = (name) => Number(own.match(new RegExp(`--_${name}:([\\d.]+)px(?:;|$)`))?.[1]);
      assert.deepEqual([v("side"), v("cap")], [size.side, size.cap], sel);
      assert.deepEqual([size.w - 2 * size.side, size.h - 2 * size.cap], drawn, sel);
      assert.ok(drawn[0] * drawn[1] <= was / 3, `${sel}: ${drawn[0] * drawn[1]} of ${was}px²`);
      const middle = size.h - 2 * v("step");
      assert.ok(size.w >= least && v("step") >= least && middle >= least, `${sel}: ${v("step")} and ${middle}px to press`);
      // A step's disc stands 2px in from the capsule's end, its mark on its middle, and ends where the middle's fill begins.
      assert.ok(size.cap + 2 + v("disc") <= v("step") + v("trgb"), `${sel}: a step's fill over the middle's`);
      assert.equal((v("step") + v("edge")) / 2, size.cap + 2 + v("disc") / 2, `${sel}: the mark on its disc's middle`);
    }
    assert.match(rules, /\n\.te-rail::before\{inset:var\(--_cap\) var\(--_side\);/);
    assert.match(rules, /\n\.te-rail>button::before\{inset:var\(--_trgb\) calc\(var\(--_side\) \+ 2px\);/);
    assert.match(rules, /\n\.te-rail>\.te-step\{flex:none;align-content:center;height:var\(--_step\)\}/);
    // The Outline stands off the capsule as drawn, not a finger's wider box.
    assert.match(scrub, /"inset-inline-end": `\$\{b\.end \+ s\.w - s\.side \+ 8\}px`/);
    assert.match(rules, /@media \(pointer:coarse\)\{\.th \.thh \.te-ab\{min-width:44px;height:44px\}\}/);
    assert.match(rules, /\.th>\.te-ol\[data-mode="sheet"\]\{[^}]*padding-bottom:var\(--u-safe-b,0px\)/);
    assert.match(rules, /@media \(prefers-reduced-motion:reduce\)\{\s*\.th \.msgs \[data-te-landed\]\{animation:none;/);
    assert.match(drawer, /aria-label=\{assetsLabel\(props\.count\)\}/);
    // M1: the capsule's box is the whole control, at its own size: nothing of it stands over the rest of the gutter, so a
    // scroll there reaches the messages.
    assert.match(scrub, /width: `\$\{s\.w\}px`, height: `\$\{s\.h\}px`/);
    // Visual Minor 1: every kind's pill in one row. itm_01MAE6DC: 352px beside the rail and over the pane (384px under a
    // finger) holds two 3-digit counts (All 150, Prompts 120, Asks 15, Deliverables 15), and the drawer's end fade never
    // dims the Outline's last count (its sideways scroll kept as a net).
    assert.match(rules, /\.th>\.te-ol\{[^}]*width:352px;/);
    assert.match(rules, /\.th>\.te-ol\[data-mode="over"\]\{[^}]*width:min\(100%,352px\);/);
    assert.match(rules, /@media \(pointer:coarse\)\{[^@]*\.th>\.te-ol\[data-mode="pop"\]\{width:384px\}\s*\.th>\.te-ol\[data-mode="over"\]\{width:min\(100%,384px\)\}/);
    assert.match(rules, /\n\.th>\.te-ol \.te-fl\{padding:0 8px;mask-image:none\}/, "ahead of the drawer's fade right to left too");
    assert.match(rules, /\n\.te-fl\{[^}]*overflow-x:auto;overflow-y:hidden;[^}]*mask-image:linear-gradient/, "the drawer's strip keeps its scroll and fade");
    assert.doesNotMatch(rules, /\.te-assets[^{]*\.te-fl\{[^}]*mask-image:none/, "never the drawer's fade");
    // #49627: Close is round and at 3:1; the reader's row kept off the list's foot.
    assert.match(rules, /\.th \.te-x\{[^}]*border-radius:var\(--u-r-pill,999px\);opacity:\.72;/);
    assert.match(rules, /\.te-ol-list\{[^}]*scroll-padding-block:min\(25%,var\(--u-tap,32px\) \+ 12px\)/);
    // R2 (owner: "way more minimal and beautiful"): lineless and quiet. No rule under a head or over a foot, no box
    // round the field, no ring round a chosen pill, no count beside Close, no key-cap bar.
    assert.doesNotMatch(rules, /border-(bottom|top):1px/);
    // The owner's choice (dec_01MAN2HKA8RV27ZAKDEA0XT70J, ask_01MAN22CGHVJMABMD7E1DGW7WK), in place of #49480's "figures,
    // never marks": one mark and no number, the reader's own turn a filled pill between two thinner, shorter lines, so
    // never a menu's three lines alike. Still never the rail the owner called "so confusing": no ticks, no track, no thumb.
    assert.match(scrub, /<For each=\{\[mark\(\)\]\}>\s*\{\(m\) => \(\s*<span\s*class="te-rows"\s*aria-hidden="true"[^>]*(?:>=[^>]*)*>\s*<span class="te-now" \/>\s*<\/span>\s*\)\}\s*<\/For>\s*<\/button>/);
    assert.doesNotMatch(rules + scrub, /te-tick|te-track|te-thumb/);
    const markSize = (sel) => { const m = rules.match(new RegExp(`\\n${sel}\\{--_now:(\\d+);--_by:(\\d+);(?:--_tall:(\\d+);)?--_clear:(\\d+)[;}]`)); assert.ok(m, sel); return m.slice(1).map((n) => (n === undefined ? null : Number(n))); };
    assert.deepEqual(markSize("\\.te-rows"), [10, 6, 4, 3], "a mouse's: 10 by 4 between two of 6 by 1, 3px apart");
    assert.deepEqual(markSize("\\.te-rail\\[data-coarse\\] \\.te-rows"), [12, 8, null, 4], "a finger's: 12 by 4 between two of 8 by 1, 4px apart");
    assert.match(rules, /\n\.te-rows::before,\.te-rows::after\{content:"";width:calc\(var\(--_by\)\*1px\);height:1px;border-radius:var\(--u-r-pill,999px\);background:currentColor\}/);
    assert.match(rules, /\n\.te-now\{width:calc\(var\(--_now\)\*1px\);height:calc\(var\(--_tall\)\*1px\);border-radius:var\(--u-r-pill,999px\);background:var\(--u-text,var\(--text\)\)\}/);
    // At the first turn the line before it dims, at the last the one after, as the step that goes nowhere does.
    assert.match(scrub, /data-first=\{place\(\)\.at <= 1 \? "" : undefined\}\s*data-last=\{place\(\)\.at >= place\(\)\.of \? "" : undefined\}/);
    assert.match(rules, /\n\.te-rows\[data-first\]::before,\.te-rows\[data-last\]::after\{opacity:var\(--u-dim,\.45\)\}/);
    // It rolls the way the thread went: all three parts, and the way back is the same roll turned over.
    for (const [way, was, fresh] of [["1", "before", "after"], ["-1", "after", "before"]]) {
      assert.ok(rules.includes(`.te-rows[data-way="${way}"]::${was}`) && rules.includes(`.te-rows[data-way="${way}"]::${fresh}`), way);
    }
    assert.match(rules, /\n\.te-rows\[data-way\]>\.te-now\{animation:te-row-now 200ms/);
    assert.match(rules, /\n\.te-rows\[data-way="1"\]::before,\.te-rows\[data-way="-1"\]::after\{animation:te-row-was 200ms/);
    assert.match(rules, /\n\.te-rows\[data-way="1"\]::after,\.te-rows\[data-way="-1"\]::before\{animation:te-row-new 200ms/);
    // Pill geometry, flat tone: every part of the scrubber and every row a capsule, what floats lifted by its shade
    // alone, no ring round anything.
    const own = rules.slice(rules.indexOf(".th>.te-rail{"), rules.indexOf("\n.te-hd{"));
    assert.doesNotMatch(own, /inset 0 0 0 1px|border:1px/);
    assert.doesNotMatch(own, /border-radius:[4-8]px/);
    for (const sel of ["\\.te-rail::before,\\.te-rail>button::before", "\\.te-seg::before,\\.te-seg>\\.te-pill::before", "\\.te-row,\\.te-earlier", "\\.te-row::before,\\.te-earlier::before", "\\.te-here"]) assert.match(own, new RegExp(`(^|\\n)${sel}\\{[^}]*border-radius:var\\(--u-r-pill,999px\\)`), sel);
    assert.doesNotMatch(own.match(/\.th>\.te-rail\{[^}]*\}/)[0], /box-shadow/, "no shadow at rest");
    // Hover fills only where a pointer hovers: a tap leaves none behind (the row, the capsule's parts).
    const gate = /@media \(hover:hover\) and \(pointer:fine\),\(any-hover:hover\) and \(any-pointer:fine\)\{(?:[^{}]*\{[^}]*\})*\s*\}/g;
    assert.equal(own.match(gate)?.length, 3, "the capsule's hover, the filter's and the rows'");
    assert.doesNotMatch(own.replace(gate, ""), /:hover/, "no hover outside the gate");
    assert.match(rules, /\.te-in \.lnp-hd\.te-hd\{border-bottom:0;/);
    assert.match(rules, /\.te-q\{[^}]*border:0;/);
    assert.doesNotMatch(rules, /\.te-pill\[aria-pressed="true"\]\{[^}]*box-shadow/);
    assert.doesNotMatch(scrub + drawer, /class="te-n[ "]|class="te-keys|<kbd/);
    assert.match(scrub, /<Show when=\{l\(\)\.kind !== "prompt"\}>/, "a prompt row is its words alone");
    // Less motion: nothing rolls, glides or slides in.
    const less = rules.slice(rules.indexOf("@media (prefers-reduced-motion:reduce)"));
    assert.match(less, /\.te-now,\.te-rows::before,\.te-rows::after\{animation:none!important\}/);
    assert.match(less, /\.te-rows,\.te-here,[^{]*\{transition:none\}/);
    for (const drawn of [".te-row::before", ".te-earlier::before", ".te-seg>.te-pill::before", ".te-rail>button::before"]) assert.ok(less.includes(drawn), `${drawn} still under reduced motion`);
    // Jump to turn comes with the row's hover under a fine pointer, drawn all the while (never display:none).
    assert.match(rules, /@media \(hover:hover\) and \(pointer:fine\)\{\s*\.th \.te-rj\{opacity:0;/);
    assert.doesNotMatch(rules, /\.te-rj\{[^}]*display:none/);
    // M7: no drawer-only copies of the side region's shared mode rules. A drawer rule by its mode (itm_01MAES0Y: Dark's
    // lifted tone, the edge it drops) sets only `background` and `border-inline-start`, never place, size or layer.
    // High Contrast's frame (itm_01MAQD3Y) is a line and the box that holds it, and nothing else.
    const BY_MODE = /([^{}]*\.lnp\.te-assets[^{}]*data-mode[^{}]*)\{([^}]*)\}/g;
    const hc = rules.match(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/)[0], usual = rules.replace(hc, "");
    for (const [, sel, body] of hc.matchAll(BY_MODE)) assert.match(body, /^box-sizing:border-box;border(?:-inline-start)?:1px solid CanvasText(?:;border-bottom:0)?$/, sel.trim());
    assert.doesNotMatch(usual, /\.lnp\.te-assets\[data-mode=/);
    const byMode = [...usual.matchAll(BY_MODE)];
    assert.ok(byMode.length >= 2, "the drawer's tone rules by mode stand");
    for (const [, sel, body] of byMode) {
      const props = body.split(";").filter(Boolean).map((d) => d.split(":")[0].trim());
      assert.deepEqual(props.filter((p) => p !== "background" && p !== "border-inline-start"), [], `${sel.trim()} sets ${props.join(", ")}`);
    }
    // M8: no modal claim the Outline does not keep (no trap, nothing inert), as the side region's panels: no
    // `aria-modal` attribute, bound or literal (the `[aria-modal="true"]` in a selector is no attribute).
    for (const src of [scrub, drawer]) assert.doesNotMatch(src, /\saria-modal=/);
    assert.match(scrub, /\[aria-modal="true"\]/, "the selector stands, and passes");
    assert.match(drawer, /data-scroll-x=""/);
  });

  // itm_01MACDS9 (layout-lint on main): what the capsule draws at rest is read in Dark and Light on its own fill: its
  // lines and its steps are the second ink whole, never faded, and the reader's turn the first, so 3:1 and more (WCAG 2.1
  // SC 1.4.3, 1.4.11). A step with nowhere to go is dimmed as every control that cannot be pressed is (K21).
  test("the capsule at rest holds 4.5:1 in Dark and Light, and the Outline's quiet words with it", () => {
    const uni = read("design/unified.css");
    const hex = (name) => {
      const m = uni.match(new RegExp(`--u-${name}:\\s*(#[0-9a-f]{6})\\b`, "i"));
      assert.ok(m, `--u-${name} is a hex in unified.css`);
      return [1, 3, 5].map((i) => parseInt(m[1].slice(i, i + 2), 16));
    };
    const paper = uni.match(/html\[data-mode="paper"\],\s*\.pd\[data-mode="paper"\]\s*\{([^}]*)\}/);
    assert.ok(paper, "Light's roles in unified.css");
    const role = (block, name) => block.match(new RegExp(`--u-${name}:\\s*var\\(--u-([a-z0-9-]+)\\)`))?.[1];
    const modes = { Dark: uni.slice(0, paper.index), Light: paper[1] };
    const lum = (c) => {
      const [r, g, b] = c.map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
    const over = (fg, f, bg) => fg.map((v, i) => v * f + bg[i] * (1 - f));
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    // Its fill is `--control`, as Jump to latest's just under it: Dark's from the boards, Light's from app.css, which sets
    // it a step down from the ground.
    const hexIn = (text, re) => { const m = text.match(re); assert.ok(m, String(re)); return [1, 3, 5].map((i) => parseInt(m[1].slice(i, i + 2), 16)); };
    assert.match(read("design/board9c.css"), /\.pd,\.pd\[data-mode="ink"\]\{\s*[^}]*--control:var\(--pd-ink-3\)/);
    const fills = { Dark: hexIn(read("design/board9c.css"), /--pd-ink-3:(#[0-9a-f]{6})/i), Light: hexIn(read("design/app.css"), /\.bd \.scr\.pd\[data-mode=paper\]\{--control:(#[0-9a-f]{6})\}/i) };
    assert.match(rules, /\n\.te-rail::before\{[^}]*background:var\(--control\)\}/);
    assert.match(read("design/r5d-pals-desk.css"), /\.desk-band>\.desk-dn\{[^}]*background:var\(--control\)/, "Jump to latest's own");
    assert.match(rules, /\.te-rail>button\{[^}]*color:var\(--u-text-2,/);
    for (const [mode, block] of Object.entries(modes)) {
      const quiet = hex(role(block, "text-2"));
      const ink = hex(role(block, "text"));
      const fill = fills[mode];
      assert.ok(ratio(fill, hex(role(block, "ground"))) >= 1.2, `${mode}: the capsule off the ground ${ratio(fill, hex(role(block, "ground"))).toFixed(2)}:1`);
      assert.ok(ratio(quiet, fill) >= 4.5, `${mode}: the capsule's second ink ${ratio(quiet, fill).toFixed(2)}:1`);
      // Hovered (8%) and pressed, open or dragged (12%), the lines' 80% of the first ink.
      for (const f of [0.08, 0.12]) {
        const under = over(ink, f, fill);
        assert.ok(ratio(over(ink, 0.8, under), under) >= 4.5, `${mode}: the lines on the ${f * 100}% fill`);
      }
      // The Outline's floating card, the reader's row (9%) under its number and its token.
      const control = role(block, "control");
      const card = hex(role(block, control) ?? control);
      const row = over(ink, 0.09, card);
      assert.ok(ratio(quiet, card) >= 4.5, `${mode}: the Outline's second ink ${ratio(quiet, card).toFixed(2)}:1`);
      assert.ok(ratio(ink, row) >= 4.5, `${mode}: the reader's row`);
      // The filter's track (5%), a kind not chosen (78% of the first ink) and its count (the second).
      const track = over(ink, 0.05, card);
      assert.ok(ratio(over(ink, 0.78, track), track) >= 4.5, `${mode}: a kind not chosen`);
      assert.ok(ratio(quiet, track) >= 4.5, `${mode}: its count ${ratio(quiet, track).toFixed(2)}:1`);
      // What is said of the reader's row, of the row a step goes to (12%) and of the chosen kind: 72% of the first ink.
      // And of a row the keys are on (12%; the reader's own, 7% over its 9%), of the chosen kind focused (15% on the track), and of a kind not chosen hovered or focused (5% on the track).
      const filled = [["the reader's row", row], ["the row lit", over(ink, 0.12, card)], ["the chosen kind", over(ink, 0.09, track)], ["the chosen kind focused", over(ink, 0.15, track)], ["the reader's row hovered", over(ink, 0.05, row)], ["a focused row", over(ink, 0.12, card)], ["the reader's row focused", over(ink, 0.07, row)], ["a kind hovered or focused", over(ink, 0.05, track)]];
      for (const [what, under] of filled) assert.ok(ratio(over(ink, 0.72, under), under) >= 4.5, `${mode}: a mark or a count on ${what} ${ratio(over(ink, 0.72, under), under).toFixed(2)}:1`);
      assert.ok(ratio(quiet, over(ink, 0.05, card)) >= 4.5, `${mode}: a number or a mark on a hovered row`);
    }
    const more = "\\{color:color-mix\\(in srgb,var\\(--u-text,var\\(--text\\)\\) 72%,transparent\\)\\}";
    const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const said = esc('.te-row:is([data-lit],[aria-current="location"])>.te-mk,.te-row:focus-visible>:is(.te-no,.te-mk),.te-ol .te-seg>.te-pill:is(:focus-visible,[aria-pressed="true"])>.te-pill-n') + more;
    // The reader's own number, and the lit one's, stay the first ink whole with the keys on their row: said after.
    assert.match(rules, new RegExp(said + "\\s*" + esc('.te-earlier:focus-visible,.te-row:is([data-lit],[aria-current="location"])>.te-no{color:var(--u-text,var(--text))}')));
    // The hovered kind's only where a pointer hovers, never what a tap leaves behind.
    const hovers = rules.match(/@media \(hover:hover\) and \(pointer:fine\),\(any-hover:hover\) and \(any-pointer:fine\)\{\s*\.te-seg>[\s\S]*?\n\}/)?.[0] ?? "";
    const kind = new RegExp(esc(".te-ol .te-seg>.te-pill:hover>.te-pill-n") + more);
    assert.match(hovers, kind);
    assert.doesNotMatch(rules.replace(hovers, ""), kind);
    const lifted = "color:color-mix\\(in srgb,var\\(--u-text,var\\(--text\\)\\) 80%,transparent\\)\\}";
    assert.match(rules, new RegExp(`\\.te-rail>\\.te-trg:hover>\\.te-rows\\{${lifted}`));
    assert.match(rules, new RegExp(`\\.te-trg:is\\(:focus-visible,:active,\\.on\\)>\\.te-rows,\\.te-rail\\[data-scrub\\]>\\.te-trg>\\.te-rows\\{${lifted}`));
    // Nothing of the capsule's is faded but a step that goes nowhere and the line beside it, nor the capsule it all stands in.
    assert.deepEqual(restingFades(rules), []);
    assert.match(rules, /\.te-step\[aria-disabled="true"\]>\.ic\{opacity:var\(--u-dim,\.45\)\}/);
  });

  // #44531 M1: the guard above catches what a later edit could fade the capsule with at rest.
  test("the resting guard catches the capsule's own fade, :not() states, spacing, repeats, percentages and variables", () => {
    const fades = [
      ".te-rail{opacity:.5}",
      ".th>.te-rail{opacity:.6}",
      ".th>.te-rail{display:flex;opacity:50%}",
      ".te-rail:not([data-open]){opacity:.6}",
      ".te-rail[data-coarse]{opacity:.9}",
      ".te-rail>.te-trg:not(.on){opacity:.4}",
      ".te-rail>.te-trg:not(:hover){opacity:.4}",
      ".te-rail>.te-step:not([aria-disabled=\"true\"]){opacity:.4}",
      ".te-rail>.te-trg{ opacity : .4 }",
      ".te-trg{color:red;\n  opacity:.4}",
      ".te-rows{opacity:1;opacity:.4}",
      ".te-now{opacity:40%}",
      ".te-now{opacity:var(--u-dim,.45)}",
      ".te-rows::before{opacity:.6}",
      ".te-rows[data-first]::after{opacity:.45}",
      ".te-rows[data-first]{opacity:.45}",
      ".te-rows[data-last]>.te-now{opacity:.45}",
      ".te-step>.ic{opacity:.7}",
      ".te-x,.te-rail .te-now{opacity:.5}",
      "@media (pointer:coarse){\n  .te-rail .te-trg{opacity:.5}\n}",
    ];
    for (const rule of fades) assert.equal(restingFades(rule).length, 1, rule);
    const holds = [
      ".te-rail{opacity:1}",
      ".te-rail .te-trg{opacity:100%}",
      ".te-rail:hover .te-trg{opacity:.5}",
      ".te-trg:focus-visible{opacity:.5}",
      ".te-trg.on>.te-rows{opacity:.5}",
      ".te-rows[data-first]::before{opacity:var(--u-dim,.45)}",
      ".te-rows[data-last]::after{opacity:var(--u-dim,.45)}",
      ".te-rail[data-open]{opacity:.5}",
      ".te-rail[data-scrub]>.te-step{opacity:.5}",
      ".te-step[aria-disabled=\"true\"]>.ic{opacity:var(--u-dim,.45)}",
      ".te-rail+.te-x{opacity:.55}",
      ".te-trg{transition:opacity 140ms ease}",
      "@keyframes te-row-new{from{opacity:0}}",
    ];
    for (const rule of holds) assert.deepEqual(restingFades(rule), [], rule);
  });

  test("Step 4 polish: back and on open nothing; the row a step goes to is the one lit; Show earlier heads the rows", () => {
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const src = code(scrub);
    // Only the mark opens the peek: the capsule round them calls a closing off, and a step ends it.
    const rail = src.slice(src.indexOf('class="te-rail"'), src.indexOf("{step(-1)}"));
    assert.doesNotMatch(rail, /hoverIn/);
    assert.match(rail, /onPointerEnter=\{\(e\) => void \(e\.pointerType !== "touch" && props\.open\(\) && clearPeek\(\)\)\}/);
    assert.match(src.slice(src.indexOf('"te-trg on"'), src.indexOf("{step(1)}")), /onPointerEnter=\{hoverIn\}/);
    const step = src.slice(src.indexOf("const step = "), src.indexOf("return (\n    <>"));
    assert.doesNotMatch(step, /hoverIn/);
    assert.match(step, /props\.onStep\(dir\);\s*if \(!props\.open\(\) \|\| props\.pinned\(\) \|\| props\.filter\(\) !== "all"\) return;\s*clearPeek\(\);\s*props\.setOpen\(false\);/);
    assert.match(step, /<Ic i="i-down" class="ic" \/>/, "a mark as large as Jump to latest's");
    // The lit row and the reader's own are never the same weight.
    assert.match(rules, /\.te-ol:not\(\[data-scrub\]\) \.te-row\[data-lit\]::before\{background-color:color-mix\(in srgb,var\(--u-text,var\(--text\)\) 12%,transparent\)\}/);
    assert.match(rules, /\.te-ol:not\(\[data-scrub\]\) \.te-list:has\(\.te-row\[data-lit\]\) \.te-here\{background:color-mix\(in srgb,var\(--u-text,var\(--text\)\) 4%,transparent\)\}/);
    // Show earlier: the thread's own, first in the list, never one of its rows (their keys and their checks).
    const list = src.slice(src.indexOf("te-ol-list"), src.indexOf("<For each={shown()}"));
    assert.match(list, /<Show when=\{props\.more\(\)\}>\s*<li class="te-li">\s*<button\s*type="button"\s*class="te-earlier"/);
    assert.match(list, /props\.busy\(\) \? "Loading earlier…" : "Show earlier"/);
    assert.match(thread, /more=\{\(\) => !!window\(\)\?\.more\}\s*busy=\{busy\}\s*onEarlier=\{showEarlier\}/);
    assert.match(rules, /\.te-ol \.te-ol-list\{[^}]*overflow-anchor:none/, "kept in place by its own sum, never twice");
    // What is pressed is a part's own box, what is drawn a pill or a disc inside it: no fill squeezed by its padding.
    assert.doesNotMatch(rules.slice(rules.indexOf(".th>.te-rail{"), rules.indexOf(".th>.te-ol{")), /background-clip|border-radius:(?!var\(--u-r-pill)/);
    // Minor 1: beside the capsule a Close a screen reader finds, which Tab never stops on unseen.
    assert.match(src, /fallback=\{\s*<button type="button" class="sr" tabindex="-1" onClick=\{close\}>\s*Close turn outline\s*<\/button>\s*\}/);
  });

  test("the Outline holds fifteen whole rows; an end of its list with more past it fades deeper", () => {
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const src = code(scrub);
    // The head, the filter's track, then the list's 8px at each end and its rows.
    const px = (re) => Number(rules.match(re)?.[1]);
    const head = px(/\n\.te-ol \.te-hd\{min-height:(\d+)px/);
    const filter = px(/\n\.te-ol \.te-seg>\.te-pill\{[^}]*;height:(\d+)px/);
    const row = px(/\n\.te-row,\.te-earlier\{[^}]*min-height:(\d+)px/);
    assert.match(rules, /\n\.te-ol \.te-list\{[^}]*gap:0;padding-block:8px;/);
    assert.deepEqual(S.OUTLINE_PARTS.fine, { head, filter, pad: 16, row });
    assert.equal(S.OUTLINE_MOST, head + filter + 16 + 15 * row);
    assert.match(src, /"max-height": `\$\{outlineMost\(b\.height, props\.coarse\(\), pills\(\)\.length > 2\)\}px`/);
    // Under a finger its rows and its filter are 44px, its list's room 4 over and 8 under.
    const under = rules.slice(rules.indexOf("@media (pointer:coarse){\n"));
    const touch = (re) => Number(under.match(re)?.[1]);
    assert.match(under, /\.te-ol \.te-list\{--_ri:4px;padding-block:4px 8px\}/);
    assert.deepEqual(S.OUTLINE_PARTS.coarse, { head, filter: touch(/\.te-ol \.te-seg>\.te-pill\{height:(\d+)px/), pad: 12, row: touch(/\.te-row\{min-height:(\d+)px\}/) });
    // A whole number of rows in any pane, by a mouse and a finger, with the filter and without; never past the pane.
    for (const coarse of [false, true]) for (const kinds of [false, true]) {
      const p = S.OUTLINE_PARTS[coarse ? "coarse" : "fine"];
      const rest = p.head + (kinds ? p.filter : 0) + p.pad;
      for (let h = rest + p.row; h <= 900; h++) {
        const most = S.outlineMost(h, coarse, kinds);
        assert.equal((most - rest) % p.row, 0, `${h}px`);
        assert.ok(most <= Math.min(h, S.OUTLINE_MOST) && most > Math.min(h, S.OUTLINE_MOST) - p.row, `${most} of ${h}px`);
      }
    }
    assert.equal(S.outlineMost(900, false, true), 568);
    assert.equal(S.outlineMost(900, true, true), 540, "ten rows under a finger");
    assert.equal(S.outlineMost(60, true, true), 144, "one row at the least");
    assert.match(rules, /\.te-ol \.te-ol-list\{[^}]*--_up:8px;--_dn:8px;[^}]*mask-image:linear-gradient\(to bottom,transparent,black var\(--_up\),black calc\(100% - var\(--_dn\)\),transparent\)\}/);
    assert.match(rules, /\.te-ol \.te-ol-list\[data-above\]\{--_up:16px\}\s*\.te-ol \.te-ol-list\[data-below\]\{--_dn:16px\}/);
    // Read on a scroll, and wherever the rows or the list's place change without one.
    assert.match(src, /onScroll=\{edges\}/);
    for (const fn of ["const keepFirst = ", "const reveal = "]) assert.match(src.slice(src.indexOf(fn), src.indexOf("\n  };", src.indexOf(fn))), /edges\(\);$/, fn);
    assert.match(src, /queueMicrotask\(edges\)/);
    // A row kept in sight stands clear of the fade.
    assert.ok(row + 8 > 16);
  });

  // itm_01MAM9CD: the mark, still gliding from a row further down than a filtered list goes, made that list scroll, and it was
  // measured so. What the browser does with it is the browser test's; here, what holds it.
  test("the mark is cut at the rows' own list, inside the box that scrolls, and never glides across a change of filter", () => {
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const src = code(scrub);
    assert.match(src, /<div class="te-ol-list" tabindex="-1" ref=\{\(el: HTMLDivElement\) => \(listEl = el\)\} onScroll=\{edges\}>\s*<ol class="te-list" aria-label="Landmarks"/);
    const list = src.slice(src.indexOf('<ol class="te-list"'), src.indexOf("</ol>"));
    for (const held of ['class="te-earlier"', 'class="te-here"', "<For each={shown()}"]) assert.ok(list.includes(held), held);
    // Positioned and cut there; the box itself neither, nor with a room of its own that `offsetTop` would miss.
    assert.match(rules, /\n\.te-ol \.te-list\{[^}]*position:relative;[^}]*overflow:clip\}/);
    const box = rules.match(/\n\.te-ol \.te-ol-list\{([^}]*)\}/)[1];
    assert.match(box, /overflow-y:auto/);
    assert.doesNotMatch(box, /position:|(?:^|;)padding/);
    const keep = src.slice(src.indexOf("const keepFirst = "), src.indexOf("const reveal = "));
    // Held still before anything is moved; then, on a change of filter, a row brought in as on opening.
    assert.match(keep, /if \(by \|\| turned\) \{\s*holdStill\(box\);\s*if \(by\) box\.scrollTop \+= by;\s*if \(turned\) reveal\(.+, true\);\s*\}/);
    assert.match(src, /if \(fresh\) reveal\(hereRow\(\), true\);/);
    // Closed (no rows), it is let go of at once.
    assert.match(keep, /if \(!box \|\| !filter \|\| !drawn\?\.\[0\]\) \{\s*endStill\(box\);\s*return void \(first = null\);/);
  });

  // itm_01MAVMZ3: `keepFirst` itself, on rows that are only their places.
  test("another kind chosen brings in the reader's row, or the nearest where it has none of theirs; after a kind emptied too, never as the Outline opens", () => {
    const src = code(scrub);
    const body = src.slice(src.indexOf("const keepFirst = "), src.indexOf("createEffect(", src.indexOf("const keepFirst = ")));
    const js = ts.transpileModule(body, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
    const turns = [me("m1", "a"), ag("a1", [ID("ask", 1)]), me("m2", "b"), ag("a2", [], [del(ID("del", 1), "N.md")]), me("m3", "c")];
    const full = S.buildLandmarks({ turns, ask: askOf });
    const none = S.buildLandmarks({ turns: turns.map((t) => (t.kind === "ag" ? { ...t, asks: [] } : t)), ask: askOf });
    const ask = `a:${ID("ask", 1)}`;
    const scrubber = (active) => {
      const at = { all: full, open: true, filter: "all", active };
      let rows = [], moved = [], held = 0;
      const env = {
        listEl: { scrollTop: 0, querySelectorAll: () => rows },
        props: { open: () => at.open, filter: () => at.filter, landmarks: () => at.all, active: () => at.active },
        nearestRow: S.nearestRow,
        hereRow: () => rows.find((r) => r.id === at.active) ?? null,
        holdStill: () => void held++,
        endStill: () => {},
        reveal: (row, middle) => void moved.push([row.id, middle]),
        edges: () => {},
      };
      const keepFirst = new Function(...Object.keys(env), `let first = null, lastFilter = null, placeless = false, earlierFocus = false, earlierBtn; ${js}; return keepFirst;`)(...Object.values(env));
      /** What the list is brought to as the Outline comes to stand so, and how often its mark was held. */
      return (to) => {
        Object.assign(at, to);
        const list = at.open ? S.filterLandmarks(at.all, at.filter) : [];
        rows = list.map((l, i) => ({ id: l.id, offsetTop: 8 + 32 * i, focus: () => {} }));
        moved = [];
        held = 0;
        keepFirst(list);
        return { moved, held };
      };
    };
    const still = { moved: [], held: 0 }, brought = (id) => ({ moved: [[id, true]], held: 1 });

    const look = scrubber(ask);
    assert.deepEqual(look({}), still, "opened: no kind was chosen before");
    assert.deepEqual(look({ filter: "prompt" }), brought("p:m1"), "no row of theirs: the prompt it came of");
    assert.deepEqual(look({ filter: "prompt" }), still, "the same kind listed again");
    assert.deepEqual(look({ filter: "all" }), brought(ask));
    assert.deepEqual(look({ filter: "prompt", active: null }), brought("p:m1"), "the reader nowhere yet: the top, never where the last list stood");

    // The kind chosen empties while it is listed, and another is chosen.
    const emptied = scrubber("p:m2");
    emptied({});
    assert.deepEqual(emptied({ filter: "ask" }), brought(ask));
    assert.deepEqual(emptied({ all: none }), still, "its last row gone");
    assert.deepEqual(emptied({ filter: "all" }), brought("p:m2"), "every kind again: the reader's row");
    // Emptied and filled again, no other kind was chosen.
    emptied({ all: full, filter: "ask" });
    emptied({ all: none });
    assert.deepEqual(emptied({ all: full }), still);
    // Closed (its filter goes with it), then opened: opening brings the row in, not this.
    assert.deepEqual(emptied({ open: false, filter: "all" }), still);
    assert.deepEqual(emptied({ open: true }), still);
  });

  // itm_01MAVMZ3: covered, the Outline went and its filter stayed, and the keys hopped by a filter no longer in sight.
  test("a thread covered closes its Outline as any close does, its filter with it", () => {
    const src = code(thread);
    const set = src.slice(src.indexOf("const setOutlineOpen = "), src.indexOf("\n  };", src.indexOf("const setOutlineOpen = ")));
    assert.match(set, /setOutlineShown\(on\);\s*setOutlinePinned\(on && pinned\);\s*if \(!on\) return void setOutlineFilter\("all"\);/);
    // Covered, or its pane kept out of sight (shell/keptPanes.ts).
    assert.match(src, /const hidden = \(\) => covered\(\) \|\| parked\(\);/);
    assert.match(src, /\(\) => hidden\(\),\s*\(on\) => \{\s*if \(!on\) return;\s*setAssetsOpen\(false\);\s*setOutlineOpen\(false\);\s*\},/);
  });

  test("the Outline and the keys go by one filter, the kind chosen while there is any of it; one emptied is chosen no more", () => {
    const src = code(thread);
    assert.match(src, /const outlineFilter = createMemo\(\(\) => listedFilter\(landmarks\(\), outlineChosen\(\)\)\);/);
    assert.match(src, /createEffect\(\s*\(\) => outlineFilter\(\) !== outlineChosen\(\),\s*\(gone\) => void \(gone && setOutlineFilter\("all"\)\),\s*\);/);
    assert.equal(src.split("outlineChosen").length, 4, "read by those two alone");
    assert.match(src, /filter=\{outlineFilter\}/);
    assert.match(src, /hopTarget\(untrack\(landmarks\), untrack\(outlineFilter\)/);
  });

  // itm_01MAWYMK: every row was a stop for Tab, so the first one after the filter took the list back to its top.
  test("the list is one stop for Tab: where the focus is in it, else the reader's row or the nearest", () => {
    const src = code(scrub);
    const body = src.slice(src.indexOf("const stop = createMemo("), src.indexOf("const leftList = "));
    const js = ts.transpileModule(body, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
    const all = S.buildLandmarks({ turns: [me("m1", "a"), me("m2", "b"), ag("a1", [ID("ask", 1)]), me("m3", "c")], ask: askOf });
    const ask = `a:${ID("ask", 1)}`;
    const stopOf = ({ filter = "all", active = ask, focused = null, more = false, list = all }) => {
      const env = { createMemo: (f) => f, EARLIER: "earlier", shown: () => S.filterLandmarks(list, filter), focused: () => focused, nearestRow: S.nearestRow, props: { landmarks: () => list, active: () => active, more: () => more } };
      return new Function(...Object.keys(env), `${js}; return stop;`)(...Object.values(env))();
    };
    assert.equal(stopOf({}), ask, "the reader's own");
    assert.equal(stopOf({ filter: "prompt" }), "p:m2", "the nearest to it");
    assert.equal(stopOf({ more: true }), ask, "never Show earlier, first though it is");
    assert.equal(stopOf({ active: null }), "p:m1");
    assert.equal(stopOf({ focused: "p:m1" }), "p:m1", "where the focus is, so Tab goes on out of the list");
    assert.equal(stopOf({ focused: "earlier", more: true }), "earlier");
    assert.equal(stopOf({ focused: "earlier" }), ask, "gone, with the last of the earlier turns");
    assert.equal(stopOf({ focused: ask, filter: "prompt" }), "p:m2", "not listed any more");
    assert.equal(stopOf({ list: [] }), null);
  });

  // itm_01MATJXN: two calls within two frames each had a pair of their own, and the first's took the second's hold away.
  test("the mark is held still for two frames from the last call, one pair of frames at a time", () => {
    const src = code(scrub);
    const from = src.indexOf("let stillFrame = 0;"), to = src.indexOf("const keepFirst = ");
    assert.ok(from > 0 && to > from);
    const js = src.slice(from, to).replace(/\(box: HTMLElement(?: \| undefined)?\)/g, "(box)");
    let next = 0, frames = new Map();
    const cleanups = [];
    const env = {
      requestAnimationFrame: (f) => (frames.set(++next, f), next),
      cancelAnimationFrame: (id) => void frames.delete(id),
      onCleanup: (f) => cleanups.push(f),
    };
    const box = { dataset: {} };
    const { holdStill, endStill } = new Function(...Object.keys(env), "listEl", `${js}; return { holdStill, endStill };`)(...Object.values(env), box);
    const frame = () => { const due = [...frames]; for (const [id, f] of due) if (frames.delete(id)) f(); };
    const held = () => "still" in box.dataset;
    holdStill(box);
    assert.ok(held());
    frame();
    assert.ok(held(), "one frame on");
    frame();
    assert.ok(!held() && frames.size === 0, "two frames on, and nothing left to come");
    // Again at any point of the first: two whole frames from then.
    for (const before of [0, 1]) {
      holdStill(box);
      for (let i = 0; i < before; i++) frame();
      holdStill(box);
      assert.equal(frames.size, 1, "one pair alone");
      frame();
      assert.ok(held(), `the first, ${before} frames in, never ends the second`);
      frame();
      assert.ok(!held() && frames.size === 0);
    }
    // Closed, or the scrubber gone, in the middle of either frame.
    for (const end of [() => endStill(box), () => cleanups.forEach((f) => f())]) for (const before of [0, 1]) {
      holdStill(box);
      for (let i = 0; i < before; i++) frame();
      end();
      assert.ok(!held() && frames.size === 0);
    }
    endStill(undefined);
    assert.doesNotMatch(src.slice(0, from) + src.slice(to), /requestAnimationFrame|dataset\.still/, "nowhere else");
  });

  test("round 2: one grid, three sizes, two inks; the mark alone in the capsule, no word stood on end", () => {
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const src = code(scrub);
    const rail = src.slice(src.indexOf('class="te-rail"'), src.indexOf("{step(1)}"));
    assert.doesNotMatch(rail, /<br|>\s*of\s*<|>\s*\{(?:place|mark)\(\)/, "no word and no number drawn");
    assert.match(rail, /class="te-rows"[\s\S]*class="te-now"/);
    // What is read starts 20px in: the head, the filter's track (8), its padding (2) and a kind's (10), a row's 8 and 12.
    assert.match(rules, /\n\.te-ol \.te-hd\{min-height:44px;padding-block:4px 0;padding-inline:20px\}/);
    assert.match(rules, /\n\.te-seg\{[^}]*justify-content:space-between;[^}]*padding-inline:2px\}/);
    assert.match(rules, /\n\.te-ol \.te-seg>\.te-pill\{[^}]*padding:6px 10px;/);
    assert.match(rules, /\n\.te-ol \.te-list\{[^}]*padding-inline:8px var\(--_end\);/);
    const row = rules.match(/\n\.te-row,\.te-earlier\{([^}]*)\}/)[1];
    assert.match(row, /grid-template-columns:max\(16px,calc\(var\(--_dg,2\)\*1ch\)\) minmax\(0,1fr\) auto;column-gap:10px;/, "Show earlier on the rows' own columns");
    assert.match(row, /padding-inline:12px;/);
    // A prompt has no mark: its words run on over that column to the grid's end.
    assert.match(rules, /\n\.te-ol \.te-row\[data-kind="prompt"\]>\.te-rn\{grid-column:2\/-1\}/);
    assert.match(rules, /\n\.te-ol \.te-kh\{padding-block-start:2px;/, "the keys on the title's baseline");
    // Three sizes: a row's 13px, its number's too; the filter's words 12, the shared pill's; a caption's 11, the one size
    // the Outline's own rules set. Two inks.
    assert.match(row, /font:var\(--u-t-ui,500 13px\/20px var\(--u-sans\)\)/);
    assert.match(rules, /\n\.te-pill\{[^}]*font:var\(--u-t-small,500 12px\/16px var\(--u-sans\)\)/);
    assert.doesNotMatch(rules, /\.te-no\{[^}]*font/);
    const list = rules.slice(rules.indexOf("\n.te-ol .te-hd{"), rules.indexOf('.te-assets[data-mode="sheet"] .te-in::before'));
    assert.deepEqual([...new Set([...list.matchAll(/font(?:-size)?:(?:\d+ )?(\d+)px/g)].map((m) => m[1]))], ["11"]);
    // The list's end inset gives back what its scroll bar takes.
    assert.match(rules, /--_end:max\(0px,8px - var\(--_sb,0px\)\);/);
    // Read as it scrolls, written only when it changes: a scroll restyles nothing.
    assert.match(src, /const bar = `\$\{b\.offsetWidth - b\.clientWidth\}px`;\s*if \(b\.style\.getPropertyValue\("--_sb"\) !== bar\) b\.style\.setProperty\("--_sb", bar\);/);
    assert.equal(src.split('setProperty("--_sb"').length, 2);
    // Under a finger 44px to press, 36 of a row and 32 of the filter drawn.
    const finger = rules.slice(rules.indexOf("@media (pointer:coarse){\n"));
    assert.match(finger, /\.te-ol \.te-list\{--_ri:4px;/);
    assert.match(finger, /\.te-seg\{--_tr:6px\}\s*\.te-ol \.te-seg>\.te-pill\{height:44px;/);
    assert.doesNotMatch(rules, /\.phn \.te-row/, "a phone's rows are a finger's");
    // A phone's frame in a narrow window has a mouse and Close's 44px alike: its glyph is on the grid there too.
    assert.match(rules, /\n\.phn \.te-ol\[data-mode="sheet"\] \.te-hd\{padding-inline-end:5px\}/);
  });

  // itm_01MAH273: High Contrast paints every fill one colour and drops every shadow. What it looks like is the browser
  // test's; here, what holds it: one block, the system's colours alone, no outline, and every state said.
  test("Windows High Contrast: every edge and state in the system's colours, in one block, never an outline", () => {
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const blocks = rules.match(/@media \(forced-colors:active\)\{\n[\s\S]*?\n\}/g) ?? [];
    assert.equal(rules.split("forced-colors").length, 2, "one block");
    assert.equal(blocks.length, 1);
    const [hc] = blocks;
    const SYSTEM = /\b(?:Canvas|CanvasText|ButtonFace|ButtonText|ButtonBorder|Highlight|HighlightText|GrayText|Field|FieldText)\b|forced-color-adjust/;
    assert.doesNotMatch(rules.replace(hc, ""), SYSTEM, "none of it outside: Dark and Light are as they were");
    assert.doesNotMatch(hc.replace("animation:none!important", ""), /outline|#[0-9a-f]{3,8}\b|rgba?\(|color-mix|var\(|!important/i);
    const said = [...hc.slice(hc.indexOf("{") + 1).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body]);
    const of = (sel) => said.filter(([s]) => s === sel).map(([, b]) => b).join(";");
    // The frames: the capsule's inside its drawn box; the Outline's by where it stands, a sheet's open at the foot.
    assert.match(of(".th>.te-rail::before"), /forced-color-adjust:none;background:Canvas;box-shadow:inset 0 0 0 1px CanvasText$/);
    assert.match(of('.th>.te-ol[data-mode="pop"]'), /box-sizing:content-box;border:1px solid CanvasText$/, "outside a whole number of rows");
    assert.match(of('.th>.te-ol[data-mode="over"]'), /border-inline-start:1px solid CanvasText$/);
    assert.match(of('.th>.te-ol[data-mode="sheet"]'), /border:1px solid CanvasText;border-bottom:0$/);
    assert.match(of(".th>.te-ol>.u-grab"), /forced-color-adjust:none;background:CanvasText$/, "over the kit's own on a phone (unified.css, under html[data-u-at])");
    // itm_01MAQD3Y: the drawer's and its grip the same; beside the pane it keeps the panel's own line.
    for (const mode of ["over", "sheet"]) assert.equal(of(`.th>.lnp.te-assets[data-mode="${mode}"]`), of(`.th>.te-ol[data-mode="${mode}"]`), `the drawer, ${mode}: framed as the Outline`);
    assert.equal(of('.te-assets[data-mode="sheet"] .te-in::before'), of(".th>.te-ol>.u-grab"));
    // Its list's scroll bar the Outline's, in the 8px the rows leave at the end: nothing moves as it comes and goes.
    const BAR = '.te-assets[data-mode="sheet"] .te-bd';
    assert.match(hc, /\n  @supports selector\(::-webkit-scrollbar\)\{\n    \.te-assets\[data-mode="sheet"\] \.te-bd\{/);
    assert.equal(of(BAR), "scrollbar-gutter:stable;scrollbar-color:auto;padding-inline-end:0;forced-color-adjust:none");
    assert.equal(of(`${BAR}>*`), of(".th>.te-ol .te-ol-list>*"));
    assert.deepEqual(["", "-button", "-track", "-thumb"].map((p) => of(`${BAR}::-webkit-scrollbar${p}`)), ["width:8px", "display:none", "background:none", "border:2px solid transparent;border-radius:999px;background:CanvasText content-box"]);
    assert.match(rules, /\n\.te-bd\{padding-block:2px 16px;padding-inline:8px\}/, "the 8px the bar takes");
    // The capsule: every part of the mark in the ink of the button's own words, and still (a background an animation holds is
    // forced to the page's own there, and the part is gone); a step with nowhere to go in the system's grey, once.
    assert.equal(of(".te-rows::before,.te-rows::after,.te-now,.te-rows[data-none]>.te-now"), "background:ButtonText;animation:none!important");
    assert.equal(of('.th>.te-rail>.te-step[aria-disabled="true"]'), "color:GrayText");
    assert.equal(of('.th>.te-rail>.te-step[aria-disabled="true"]>.ic'), "opacity:1");
    const TRG = [".th>.te-rail>.te-trg.on", ".th>.te-rail[data-scrub]>.te-trg"];
    const both = (after) => TRG.map((s) => s + after).join(",");
    assert.match(of(both("")), /forced-color-adjust:none;color:HighlightText$/);
    for (const part of ["::before", "::after", ">.te-now"]) assert.equal(of(both(`>.te-rows${part}`)), "background:HighlightText", part);
    assert.equal(of(both("::before")), "background-color:Highlight");
    // The filter's kind chosen, the reader's row and the lit one: the system's selection, each part's ink with it.
    const PILL = '.th>.te-ol .te-seg>.te-pill[aria-pressed="true"]';
    const ROW = '.th>.te-ol .te-row:is([data-lit],[aria-current="location"])';
    for (const [sel, part] of [[PILL, ">.te-pill-n"], [ROW, ">:is(.te-no,.te-mk)"]]) {
      assert.match(of(sel), /forced-color-adjust:none;color:HighlightText$/, sel);
      assert.equal(of(sel + part), "color:HighlightText", sel);
      assert.equal(of(`${sel}::before`), "background-color:Highlight", sel);
    }
    assert.match(of(".th>.te-ol .te-seg::before"), /background:Canvas;box-shadow:inset 0 0 0 1px ButtonBorder$/);
    assert.equal(of('.th>.te-ol .te-here,.te-ol:not([data-scrub]) .te-list:has(.te-row[data-lit]) .te-here,.te-ol:not([data-scrub]) .te-list:has(:is(.te-row:not([aria-current="location"]),.te-earlier):focus-visible) .te-here'), "background:transparent", "still laid out");
    // The ring round the mark: 20px wide and a finger's 24, 1px past the capsule as drawn on each side, and said before the
    // filled states, whose colours win.
    const INSET = { fine: 4, coarse: 10 };
    assert.equal(of(".th>.te-rail>.te-trg:focus-visible::before"), `inset:0 ${INSET.fine}px;background-color:Canvas`);
    assert.equal(of(".th>.te-rail[data-coarse]>.te-trg:focus-visible::before"), `inset:4px ${INSET.coarse}px`);
    // And clear of the reader's turn by 2px at the least, two tones and all: on the fill the inner tone may be the turn's
    // own ink, so no look at the screen would tell them touching.
    for (const [at, wide, mark] of [["fine", 20, ".te-rows"], ["coarse", 24, ".te-rail[data-coarse] .te-rows"]]) {
      assert.equal(S.RAIL_SIZE[at].w - 2 * INSET[at], wide, at);
      const now = Number(rules.match(new RegExp(`\\n${mark.replace(/[.[\]]/g, "\\$&")}\\{--_now:(\\d+);`))[1]);
      const clear = (wide - now) / 2;
      assert.ok(clear >= 3 + 2, `${at}: the reader's turn ${clear}px in from the ring's edge, whose two tones are 3`);
    }
    const order = said.map(([s]) => s);
    const own = order.flatMap((s, i) => (s.includes(".te-trg:focus-visible") && !s.includes(".on") ? [i] : []));
    assert.ok(order.indexOf(".th>.te-rail>button:focus-visible::before") < own[0] && own.at(-1) < order.indexOf(both("")), "after the ring every part has, before the filled states");
    // The Outline's scroll thumb, solid; what the list holds is painted by the system as before.
    assert.equal(of(".th>.te-ol .te-ol-list"), "forced-color-adjust:none");
    assert.equal(of(".th>.te-ol .te-ol-list>*"), "forced-color-adjust:auto");
    assert.equal(of(".th>.te-ol .te-ol-list::-webkit-scrollbar-thumb"), "background-color:CanvasText");
    // Close's by the line every icon button has there, which hides a shadow of its own (no-focus-outline-static.test.mjs).
    assert.equal(of(".th>.te-ol .te-x:focus-visible"), "--_bare:Canvas;--_line:CanvasText;--_lw:2px");
    // The focus: a ring in the system's text, inside a fill in the fill's own ink; two tones round the capsule's filled mark,
    // which has no room inside.
    const RING = /box-shadow:inset 0 0 0 2px CanvasText$/;
    const TWO = "box-shadow:inset 0 0 0 2px CanvasText,inset 0 0 0 3px Canvas";
    const INSIDE = "box-shadow:inset 0 0 0 2px Highlight,inset 0 0 0 4px HighlightText";
    for (const sel of [".th>.te-rail>button:focus-visible::before", ".th>.te-ol .te-seg>.te-pill:focus-visible::before", ".th>.te-ol :is(.te-row,.te-earlier):focus-visible::before", ".te-assets .te-pill:focus-visible"]) assert.match(of(sel), RING, sel);
    assert.equal(of(both(":focus-visible::before")), TWO);
    for (const sel of [`${PILL}:focus-visible::before`, `${ROW}:focus-visible::before`, '.te-assets .te-pill[aria-pressed="true"]:focus-visible']) assert.equal(of(sel), INSIDE, sel);
    // The drawer's search field: an edge at rest, a text field's own ring focused; its selection (`.scr ::selection`, in
    // `--text` and `--ground`) and its caret in the system's colours too.
    assert.equal(of(".te-assets .te-q"), "--text:FieldText;--ground:Field;forced-color-adjust:none;background:Field;color:FieldText;caret-color:FieldText;box-shadow:inset 0 0 0 1px ButtonBorder");
    assert.equal(of(".te-assets .te-q::placeholder"), "color:GrayText");
    assert.equal(of(".te-assets .te-q:focus-visible"), "box-shadow:inset 0 0 0 2px Highlight");
    // Its glass and its files' marks whole, in the ink beside them. The glass raised: whole, it no longer paints over the
    // field that follows it, whose fill is its own there.
    assert.equal(of(".te-assets .te-qw>.te-qi"), "z-index:1;forced-color-adjust:none;color:FieldText;opacity:1");
    assert.equal(of(".th>.te-assets .te-rb>.te-ri"), "color:inherit;opacity:1");
    // Another row lit, the reader's own steps back: no fill, a line.
    const BACK = '.th>.te-ol .te-list:has(.te-row[data-lit]) .te-row[aria-current="location"]:not([data-lit])';
    assert.equal(of(BACK), "color:CanvasText");
    assert.equal(of(`${BACK}>:is(.te-no,.te-mk)`), "color:CanvasText");
    assert.equal(of(`${BACK}::before`), "background-color:transparent;box-shadow:inset 0 0 0 1px ButtonBorder");
    assert.match(of(`${BACK}:focus-visible::before`), RING);
  });

  test("P2-1: the capsule gone mid-drag ends the drag, the hover and a peek; at the thread's end the last landmark is the reader's", () => {
    const src = code(scrub);
    const off = src.slice(src.indexOf("const gone = () => {"), src.indexOf("const [here, setHere]"));
    assert.match(off, /drag = null;\s*dropped = false;\s*setScrubbed\(null\);\s*setToward\(0\);\s*clearPeek\(\);\s*if \(untrack\(\(\) => props\.open\(\) && !props\.pinned\(\)\)\) props\.setOpen\(false\);/);
    assert.match(off, /\(\) => props\.rail\(\),\s*\(drawn\) => void \(drawn \|\| gone\(\)\),/, "the capsule gone");
    assert.match(off, /onPark\(useParked\(\), gone\);/, "and its thread out of sight");
    const active = thread.slice(thread.indexOf("const readActive = "), thread.indexOf("const scheduleActive = "));
    assert.match(active, /const atEnd = !untrack\(detached\) && scroller\.scrollHeight - scroller\.clientHeight - scroller\.scrollTop < 8;/);
    assert.ok(active.indexOf("markHold = null;") < active.indexOf("const atEnd = "), "a landmark jumped to is held to first");
  });

  test("#49480: the capsule's presses are the keys' own hop; where it goes is said at once, and held to until it lands", () => {
    assert.match(thread, /onStep=\{stepMark\}/);
    assert.match(thread, /e\.preventDefault\(\);\s*stepMark\(dir\);/);
    assert.match(thread, /more=\{\(\) => !!window\(\)\?\.more\}/);
    assert.match(thread, /if \(pendingMark !== null\) return at\(pendingMark, true\);/);
    assert.match(thread, /pendingMark = mark;\s*if \(mark\) \{\s*setActiveMark\(mark\);/);
    // A drag never moves the thread before it is let go, and the click it ends in opens nothing.
    const slide = scrub.slice(scrub.indexOf("const slide = "), scrub.indexOf("const letGo = "));
    assert.doesNotMatch(slide, /onJump/);
    assert.match(scrub, /if \(!d\.moved\) return;\s*dropped = true;/);
    assert.match(scrub, /if \(!spent\) toggle\(\);/);
    // The phone's sheet is pulled down to close, as every sheet of the kit's.
    assert.match(scrub, /<Show when=\{props\.mode\(\) === "sheet"\}>\s*<SheetGrab onDismiss=\{close\}/);
  });

  // itm_01MAES0Y (Opus 5.6 polish #49627, shared by the Outline and the drawer): small text at 4.5:1 (WCAG 1.4.3) at
  // rest, Dark on the ground and on a panel, Light on its ground (Light lays the Outline and the drawer on the ground in
  // every mode); Dark's `over` and `sheet` one tone off the dimmed page; every control round; the kit's sheet corners.
  test("shared polish: 4.5:1 small text, Dark's lifted over and sheet, round controls, the kit's sheet corners", () => {
    const uni = read("design/unified.css");
    const hex = (name) => {
      const m = uni.match(new RegExp(`--u-${name}:\\s*(#[0-9a-f]{6})\\b`, "i"));
      assert.ok(m, `--u-${name} is a hex in unified.css`);
      return [1, 3, 5].map((i) => parseInt(m[1].slice(i, i + 2), 16));
    };
    const paper = uni.match(/html\[data-mode="paper"\],\s*\.pd\[data-mode="paper"\]\s*\{([^}]*)\}/);
    const role = (block, name) => block.match(new RegExp(`--u-${name}:\\s*var\\(--u-([a-z0-9-]+)\\)`))?.[1];
    const lum = (c) => {
      const [r, g, b] = c.map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
    const over = (fg, f, bg) => fg.map((v, i) => v * f + bg[i] * (1 - f));
    const rules = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const opacityOf = (sel) => {
      const m = rules.match(new RegExp(`(?:^|[}\\s])${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^}]*)\\}`, "m"));
      assert.ok(m, `${sel} has a rule`);
      const o = m[1].match(/(?:^|;)opacity:([\d.]+)/);
      return o ? Number(o[1]) : 1;
    };
    // Each small text at rest: --u-text-2 faded by its own opacity and its parent's.
    const small = {
      "the head's count (.te-ab-n)": opacityOf(".th .thh .te-ab .te-ab-n"),
      "a filter pill's count (.te-pill-n)": opacityOf(".te-pill-n"),
      "the hop's keys (.te-kh)": opacityOf(".te-kh"),
      "an Outline row's state (.te-ol .te-tk)": opacityOf(".te-ol .te-tk"),
      "a drawer row's meta (.te-rm .te-tk)": opacityOf(".te-rm") * opacityOf(".te-tk"),
    };
    const where = { Dark: [uni.slice(0, paper.index), ["ground", "panel"]], Light: [paper[1], ["ground"]] };
    for (const [mode, [block, grounds]] of Object.entries(where)) {
      const ink = hex(role(block, "text-2"));
      for (const g of grounds) {
        const bg = hex(role(block, g));
        for (const [what, f] of Object.entries(small)) {
          const got = ratio(over(ink, f, bg), bg);
          assert.ok(got >= 4.5, `${mode} ${g}: ${what} at ${f} is ${got.toFixed(2)}:1 (needs 4.5:1)`);
        }
      }
    }
    // Dark lifts the Outline and the drawer over the pane and from the foot to --u-panel; Light keeps the ground.
    assert.match(rules, /\.th>\.te-ol:is\(\[data-mode="over"\],\[data-mode="sheet"\]\),\.th>\.lnp\.te-assets:is\(\[data-mode="over"\],\[data-mode="sheet"\]\)\{background:var\(--u-panel,var\(--panel\)\);border-inline-start:0\}/);
    // Opus 5.6 polish (#52092): the drawer's field round, Jump to turn at .72 ink under the row's hover and under a finger.
    assert.match(rules, /\.te-q\{[^}]*border-radius:var\(--u-r-pill,999px\);/);
    assert.doesNotMatch(rules, /\.te-q\{[^}]*border-radius:8px/);
    assert.match(rules, /\.th \.te-r:hover \.te-rj,\.th \.te-r:focus-within \.te-rj\{opacity:\.72\}/);
    assert.match(rules, /@media \(pointer:coarse\)\{[^@]*\.th \.te-rj\{opacity:\.72\}/);
    assert.doesNotMatch(rules, /\.te-rj\{opacity:\.(45|65)\}/);
    assert.match(rules, /html\[data-mode="paper"\] \.th>\.te-ol:is\(\[data-mode="over"\],\[data-mode="sheet"\]\),html\[data-mode="paper"\] \.th>\.lnp\.te-assets:is\(\[data-mode="over"\],\[data-mode="sheet"\]\)\{background:var\(--u-ground,var\(--ground\)\)\}/);
    const dark = uni.slice(0, paper.index);
    assert.ok(ratio(hex(role(dark, "panel")), hex(role(dark, "ground"))) > 1.1, "Dark's panel stands a tone off its ground");
    // Pill geometry: the head's control and Jump to turn are round, never 8px.
    assert.match(rules, /\.th \.thh \.te-ab\{[^}]*border-radius:var\(--u-r-pill,999px\)\}/);
    assert.match(rules, /\.th \.te-rj\{[^}]*border-radius:var\(--u-r-pill,999px\);/);
    assert.doesNotMatch(rules, /\.(te-ab|te-rj)\{[^}]*border-radius:8px/);
    // A sheet from the foot takes the kit's corners: the Outline's here, every side-region panel's in search.css.
    assert.match(rules, /\.th>\.te-ol\[data-mode="sheet"\]\{[^}]*border-radius:var\(--_sheet-r,20px\) var\(--_sheet-r,20px\) 0 0;/);
    assert.match(read("thread/search/search.css"), /\.th>\.lnp\[data-mode="sheet"\]\{[^}]*border-radius:var\(--_sheet-r,20px\) var\(--_sheet-r,20px\) 0 0;/);
    assert.doesNotMatch(rules + read("thread/search/search.css"), /\[data-mode="sheet"\]\{[^}]*border-radius:var\(--u-r-window/);
  });
});
