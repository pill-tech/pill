// Wave C's fix round (Proposals 8a, 8c, 8d and 12, Review 1): Search's Start offers and where their words go, the
// Routines list's columns on a narrow pane, which state words a Lineage row says, one
// clock for a notice's phone row and its sheet, and Queue's phone bar with two things at its end. The rules are run
// (`search/starts`, `thread/lineage`); the sheets and screens are read for their wiring.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
/** Code without its comments, so a rule is matched on what runs. */
const code = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

const DRAFTS_STUB = {
  "../drafts":
    'const __drafts = (globalThis.__waveCDrafts ??= new Map()); const draftOf = (k) => __drafts.get(k) ?? ""; const keepDraft = (k, w) => void (w.trim() ? __drafts.set(k, w) : __drafts.delete(k)); const newDraftKey = (p) => `new:${p ?? "home"}`; const keepDictated = () => {};',
};
const [starts, handoff] = await loadMany(["search/starts", "platform/shareHandoff", "deliverables/threadBrief"], DRAFTS_STUB);
const drafts = globalThis.__waveCDrafts;

// ── ⌘K Start ────────────────────────────────────────────────────────────────────────────────────────────────────────

const names = { prj_a: "Alpha", prj_b: "Beta" };
const offers = (choice, here, words = "ship it") =>
  starts.startOffers({ words, choice, here, projectName: (id) => names[id] ?? "", assistant: "Robin" }).map((o) => [o.name, o.to]);

test("Start: the Hive of the project searched in, else the one on screen, then the assistant; Home offers no Hive", () => {
  assert.deepEqual(offers({ kind: "project", id: "prj_b" }, "prj_a"), [["Message Hive in Beta", "prj_b"], ["Message Robin", null]], "the project searched in wins");
  assert.deepEqual(offers({ kind: "all" }, "prj_a"), [["Message Hive in Alpha", "prj_a"], ["Message Robin", null]], "every project: the one on screen");
  assert.deepEqual(offers({ kind: "all" }, null), [["Message Robin", null]], "at Home on screen: the assistant alone");
  assert.deepEqual(offers({ kind: "home" }, "prj_a"), [["Message Robin", null]], "searching Home never offers the project on screen");
  assert.deepEqual(offers({ kind: "project", id: "prj_gone" }, null), [["Message Robin", null]], "a project with no name has no row");
  assert.deepEqual(offers({ kind: "all" }, "prj_a", "   "), [], "no words, no offers");
});

test("Start: the words go to the new thread's field when it is drawn, else into its draft once, as a paragraph", () => {
  drafts.clear();
  starts.seedStart("prj_a", "ship it");
  assert.equal(drafts.get("new:prj_a"), "ship it", "not on its screen: its draft");
  starts.seedStart("prj_a", "ship it");
  assert.equal(drafts.get("new:prj_a"), "ship it", "a second press never doubles them");
  drafts.set("new:prj_b", "Earlier words");
  starts.seedStart("prj_b", "ship it");
  assert.equal(drafts.get("new:prj_b"), "Earlier words\n\nship it", "after what the draft holds, a blank line between");

  // Already on that project's New thread: its field takes them (it would write over a draft at its next change).
  const taken = [];
  const release = handoff.takeSharedWordsHere(() => ({ kind: "new", project: "prj_a" }), (w) => taken.push(w));
  try {
    drafts.delete("new:prj_a");
    starts.seedStart("prj_a", "  ship it  ");
    assert.deepEqual(taken, ["ship it"], "given to the drawn field");
    assert.equal(drafts.get("new:prj_a"), undefined, "and never into a draft it would drop");
    starts.seedStart(null, "to the assistant");
    assert.deepEqual(taken, ["ship it"], "another place's field never takes them");
    assert.equal(drafts.get("new:home"), "to the assistant");
  } finally {
    release();
  }
  starts.seedStart("prj_c", "   ");
  assert.equal(drafts.get("new:prj_c"), undefined, "no words: nothing");
});

test("Start in Search: its rule, seeded and opened as a jump, never 'Nothing found' under it, its project said once", () => {
  const search = code(source("search/Search.tsx"));
  assert.match(search, /import \{ seedStart, startOffers \} from "\.\/starts";/);
  assert.doesNotMatch(search, /keepDraft|draftOf|newDraftKey/, "Search writes no draft of its own");
  assert.match(search, /asJump\(\(\) => \{\s*seedStart\(to, words\);\s*go\(\{ project: to, screen: \{ kind: "new" \} \}\);\s*\}\);/);
  assert.match(search, /return startOffers\(\{\s*words,\s*choice: choice\(\),\s*here: place\(\)\.project,/);
  assert.match(search, /<Show when=\{nothing\(\) && \(starts\(\)\.length === 0 \|\| widerText\(\) \|\| widerProjects\(\)\)\}>/, "no empty box under the offers");
  assert.match(search, /<div class="nil snil" role=\{starts\(\)\.length === 0 \? "status" : undefined\}>\s*<Show when=\{starts\(\)\.length === 0\}>\s*<span>Nothing found<\/span>/);
  assert.match(search, /<Show when=\{h\(\)\.project && !h\(\)\.screen && h\(\)\.kind !== "start"\}>\s*<span class="sr">, in /);
  assert.doesNotMatch(search, /outside\?: boolean|outside: hit\.outside/, "no field nothing reads");
});

// ── Routines: the list's columns on a narrow pane ────────────────────────────────────────────────────────────────────

test("Routines: a narrower pane drops a column at a time, and no column is there for some rows alone", () => {
  const css = code(source("runs/runs2.css"));
  // Every row holds the same cells (a watcher's health is what its next run says), so none has columns of its own.
  assert.doesNotMatch(css, /data-watch/);
  assert.match(css, /@container rt \(max-width: 959\.98px\) \{[\s\S]*?\.rt-row \{\s*grid-template-columns: 18px minmax\(0, 5fr\) minmax\(0, 3fr\) minmax\(0, 3fr\);/);
  assert.match(css, /@container rt \(max-width: 679\.98px\) \{[\s\S]*?\.rt-row \{\s*grid-template-columns: 18px minmax\(0, 1fr\) minmax\(0, auto\);/);
});

// ── Lineage: which state words a row says ────────────────────────────────────────────────────────────────────────────

test("Lineage: only Idle goes unsaid; every finished state is said, quiet; faults in the fault colour; live in the text's", async () => {
  const L = await load("thread/lineage");
  assert.equal(L.rowStateShown("idle"), null);
  for (const s of ["done", "stopped", "paused", "answered", "sent", "ended", "settled"]) assert.deepEqual(L.rowStateShown(s), { word: L.ROW_STATE[s], tone: "quiet" }, s);
  for (const s of ["failed", "stuck", "timed_out"]) assert.equal(L.rowStateShown(s).tone, "bad", s);
  for (const s of ["running", "queued", "starting", "stopping", "waiting"]) assert.equal(L.rowStateShown(s).tone, "live", s);
  for (const s of Object.keys(L.ROW_STATE)) if (s !== "idle") assert.ok(L.rowStateShown(s)?.word, `${s} is said`);
  assert.deepEqual(L.rowStateShown("something new"), { word: "Done", tone: "quiet" }, "an unknown state reads as Done");
  const row = code(source("thread/LineageRow.tsx"));
  assert.match(row, /<Show when=\{rowStateShown\(n\(\)\.state\)\}>/);
  assert.match(row, /s\(\)\.tone === "bad" \? "lnr-s bad" : s\(\)\.tone === "quiet" \? "lnr-s q" : "lnr-s"/);
  assert.match(source("thread/thread-lineage.css"), /^\.lnr-s\.q\{color:var\(--u-text-2,var\(--text-2\)\)\}$/m, "the quiet word's colour");
});

// ── One clock: a phone's rows, and the moment in a notice's sheet ────────────────────────────────────────────────────────────────────

test("a phone's Inbox rows read the app's one short clock, and a notice's sheet says the moment itself", async () => {
  const from = (file) => code(source(file)).match(/import \{[^}]*\bshortAgo\b[^}]*\} from "([^"]+)";/)?.[1];
  assert.equal(from("asks/MobileInbox.tsx"), "../shell/threadOrder");
  // The row says how long ago ("1w"); the sheet it opens says when ("15 Dec, 14:03"), never the row's words again.
  assert.match(source("asks/NoticeDetailSheet.tsx"), /<bdi>\{\(finger\(\) \? dayClock : ago\)\(at\(\)\)\}<\/bdi>/);
  // An iPad too (#56711): a primary coarse pointer at any width, as no finger has the tooltip a mouse asks.
  assert.match(source("asks/NoticeDetailSheet.tsx"), /import \{ finger, [^}]*\} from "\.\/NoticeView";/);
  assert.match(code(source("asks/NoticeView.tsx")), /export const finger = \(\): boolean => phone\(\) \|\| \(typeof matchMedia === "function" && matchMedia\("\(pointer: coarse\)"\)\.matches\);/);
  assert.doesNotMatch(source("asks/NoticeDetailSheet.tsx"), /shortAgo/);
  // The Inbox's history too, and no second short clock beside it: the widgets' vectors hold this one.
  assert.equal(from("asks/InboxHistory.tsx"), "../shell/threadOrder");
  assert.doesNotMatch(source("asks/mobileInbox.ts"), /shortAgo/);
  const T = await load("shell/threadOrder");
  const now = Date.UTC(2026, 11, 22, 12, 0, 0);
  // Floor-rounded (Proposal 8a): 59 minutes is never "1h", 47 hours never "2d".
  assert.equal(T.shortAgo(now - 59 * 60_000 - 59_000, now), "59m");
  assert.equal(T.shortAgo(now - 47 * 3_600_000, now), "1d");
});

// ── Queue's phone bar ────────────────────────────────────────────────────────────────────────────────────────────────

test("Queue's phone bar: the sync word and All projects share one end, side by side", () => {
  const queue = code(source("queue/Queue.tsx"));
  assert.match(queue, /<span class="pgh-end">\s*<SyncChromeStatus \/>\s*\{everyProject\(\)\}\s*<\/span>\s*<\/header>/);
  const bar = source("design/mobile-bar-line.css");
  assert.match(bar, /\.pgh:not\(\.wrh\)>:not\(\.ib:first-child,\.who\)\{grid-column:3;grid-row:1;justify-self:end\}/, "the end cell takes it");
  assert.match(bar, /\.pgh:not\(\.wrh\)>\.pgh-end\{display:flex;align-items:center;gap:8px;min-width:0;margin-inline-end:10px\}/, "on the 16px gutter (6px bar padding, then 10)");
  assert.match(bar, /\.pgh:not\(\.wrh\)>\.pgh-end>:is\(\.sy-st,\.mhs\)\{margin:0\}/, "neither keeps the margins it takes as the bar's own child");
  // Those direct-child rules are what the box stands in for: still there for a bar with one thing at its end.
  assert.match(source("design/screens.css"), /:where\(\.s10h\) \.pgh>\.mhs,[^{]*\{margin-right:12px\}/);
  assert.match(source("shell/sync.css"), /\.phn :is\(\.thh,\.pgh\)>\.sy-st:last-child\{margin-inline-end:10px\}/);
  // Only a phone's bar is a `.pgh`: a desktop's and an iPad's Queue head is `.mh`, untouched.
  assert.match(queue, /<header class="mh">\s*<h1>Queue<\/h1>\s*<SyncChromeStatus \/>\s*\{everyProject\(\)\}\s*<\/header>/);
});
