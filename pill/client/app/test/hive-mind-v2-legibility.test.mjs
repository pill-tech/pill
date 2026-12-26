// Hive Mind v2 legibility in the web client: cross-discussion provenance chips (HM-5 decisions and HM-6 context lines),
// the hub's HM-7 matcher mirrored for them, and pre-warming a Discussion on a resting pointer (never on a fast sweep).
// The decisions feed (its screen and the project page's strip) and Discussions grouped by Outcome are gone (owner,
// 18 Dec 2026), and so are the sidebar's Discussion overlap cue (owner, 19 Dec 2026) and the "Similar ask" cues on the
// Inbox and an ask (owner, 23 Dec 2026): the ledger and the matcher still feed the chips. Pure modules
// first, then the wiring each screen carries, read from its source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { cmd as hubCmd, rows as hubRows } from "./deliverables-seed.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const J = JSON.stringify;

const D = await load("hive/decisions");
const C = await load("hive/collisions");
const P = await load("hive/provenance");
const W = await load("hive/warm");

const dec = (id, more = {}) => ({ id, project: "prj_a", title: `Title ${id}`, statement: `Statement ${id}`, decided_by: "agent", status: "active", at: 1_000, created_rev: 1, ...more });

// ------------------------------------------------------------------ pillar 1: the ledger, read without a screen

test("the project's decisions are still read, newest first, for the chips", () => {
  assert.equal(D.decisionSpec(""), null);
  assert.equal(D.decisionSpec(null), null);
  assert.deepEqual(D.decisionSpec("prj_a"), { kind: "decision", where: { project: "prj_a" }, order: [{ field: "at", desc: true }, { field: "created_rev", desc: true }] });
  assert.deepEqual(Object.keys(D), ["decisionSpec"], "the feed's helpers left with the feed");
  assert.match(source("hive/ProvenanceChips.tsx"), /useRows\("decision", \(\) => \(discussion\(\) \? decisionSpec\(props\.project\) : null\)\)/);
  assert.doesNotMatch(source("shell/Sidebar.tsx"), /decisionSpec|useRows\("decision"/, "the sidebar reads no decisions: its overlap cue is gone");
  assert.match(source("views/viewHost.ts"), /"decisions"/, "a View may still read the collection");
});

test("the Decisions screen and the project page's strip are gone: no file, route, menu item, search entry or style", () => {
  for (const f of ["hive/DecisionsView.tsx", "hive/DecisionsStrip.tsx", "hive/DecisionRow.tsx", "hive/decisions.css"]) assert.equal(existsSync(resolve(SRC, f)), false, f);
  const route = source("route.ts");
  assert.doesNotMatch(route, /kind: "decisions"/);
  assert.doesNotMatch(route, /k === "decisions"/);
  assert.doesNotMatch(route, /h \+= "decisions"/);
  const app = source("App.tsx");
  assert.doesNotMatch(app, /DecisionsView/);
  assert.doesNotMatch(app, /kind === "decisions"/);
  const side = source("shell/Sidebar.tsx");
  const head = side.slice(side.indexOf("function ProjectHead("), side.indexOf("export function Column("));
  assert.doesNotMatch(head, /value="decisions"|value === "decisions"|>\s*Decisions\s*</);
  const project = source("project/Project.tsx");
  assert.doesNotMatch(project, /DecisionsStrip|hv-strip/);
  const search = source("search/Search.tsx");
  assert.doesNotMatch(search, /\["Decisions"|kind === "decisions"|kind: "decisions"/, "never offered as a screen");
  const css = source("hive/legibility.css");
  assert.doesNotMatch(css, /\.hv-strip|\.hv-all\b/, "the strip's styles left with it");
  assert.doesNotMatch(css, /\.hv-ovl\b/, "no look-alike cue of its own");
});

// ------------------------------------------------------------------ pillar 3: HM-7's matcher, mirrored

test("words are the hub's: lower case, three letters or a digit, no stopword", () => {
  assert.deepEqual([...C.tokens("The, a; to is-it Runner.rs")], ["runner"]);
  const a = C.tokens("HM-4a Step 2 Review 1");
  assert.ok(a.has("4a") && a.has("2") && !a.has("hm"));
  assert.equal(C.STOPWORDS.size, 130, "the hub's 130");
});

test("among many wave steps their boilerplate never makes two alike, and a real duplicate still does", () => {
  const titles = ["HM-4a Step 2 Review 1", "HM-7 Step 2 Review 1", "HM-3 Step 2 Review 1", "HM-5 Step 1 Implement", "HM-6 Step 5 Review 2", "Wire the gateway retry budget", "Gateway retry budget wiring"];
  const w = titles.map((t) => C.wordsOf(t));
  const corpus = new C.Corpus(w);
  assert.ok(corpus.weighed());
  assert.equal(C.like(w[1], w[0], corpus), null, "HM-7 is not HM-4a");
  assert.equal(C.like(w[1], w[2], corpus), null, "nor HM-3");
  assert.deepEqual(C.like(w[6], w[5], corpus).shared, ["budget", "gateway", "retry"]);
  assert.equal(C.like(C.wordsOf("HM-7 Step 2 Review 1"), w[1], corpus).score, 1);
  assert.ok(corpus.weight("step") < corpus.weight("review"));
  assert.ok(corpus.weight("2") < corpus.weight("review"));
});

test("a duplicate differing only by a number is still told among a few rows", () => {
  for (const [a, b, word] of [
    ["Upgrade tokio to 1.40", "Upgrade tokio to 1.41", "tokio"],
    ["Port 8080 conflict in dev server", "Dev server port conflict on 3000", "conflict"],
  ]) {
    const w = [a, b, "Rename the landing page hero"].map((t) => C.wordsOf(t));
    const hit = C.like(w[0], w[1], new C.Corpus(w));
    assert.ok(hit && hit.shared.includes(word), `${a} / ${b}: ${JSON.stringify(hit)}`);
  }
});

test("the Similar ask cues are gone from the Inbox, the phone's Inbox and an ask: no component, matcher, mark or style", () => {
  assert.equal(existsSync(resolve(SRC, "hive/AskOverlap.tsx")), false, "the ask's advisory line");
  for (const k of ["ASK_COLLISIONS_MOST", "askText", "askCollisions", "askCollisionsOf", "SIMILAR_ASK", "similarAskTip"]) assert.equal(k in C, false, `${k} left with the cues`);
  assert.match(source("hive/provenance.ts"), /import \{ Corpus, like, wordsOf \} from "\.\/collisions";/, "the matcher itself stays, for the chips");
  for (const f of ["asks/NeedsYou.tsx", "asks/MobileInbox.tsx", "asks/AskView.tsx"])
    assert.doesNotMatch(source(f), /hv-sim|mbi-sim|mbi-s-|hv-adv|AskOverlap|askCollisions|similarAskTip|SIMILAR_ASK|Similar ask|hive\/collisions/, `${f}: no cue`);
  assert.match(source("asks/MobileInbox.tsx"), /data-ask=\{id\(\)\} aria-describedby=\{`mbi-w-\$\{id\(\)\} mbi-a-\$\{id\(\)\}`\}/, "a row is described by who asked and when alone");
  assert.doesNotMatch(source("hive/legibility.css"), /\.hv-adv|\.hv-sim|\.mbi-sim/, "no style");
});

test("the sidebar's Discussion overlap cue is gone: no matcher, prop, mark, style or swipe rule", () => {
  for (const k of ["discussionOverlaps", "overlapTip", "decisionCollisions", "DECISION_COLLISIONS_MOST"]) assert.equal(k in C, false, `${k} left with the cue`);
  for (const k of ["Corpus", "like", "wordsOf"]) assert.equal(typeof C[k], "function", `${k} stays for the chips`);
  const side = source("shell/Sidebar.tsx");
  assert.doesNotMatch(side, /hive\/collisions|hive\/decisions/, "no matcher imported");
  assert.doesNotMatch(side, /\boverlap\??[:=]|overlapOf|overlaps\(\)|openOutcomes|linkPicks|decisionRows|decisionPairs/, "no prop or join");
  assert.doesNotMatch(side, /class="ovl"|\.ovl\b/, "no mark");
  const css = source("design/sidebar-ux.css");
  assert.doesNotMatch(css, /\.ovl\b|Overlap \(Hive Mind v2\)/, "no style");
  const touch = source("design/settle-touch.css");
  assert.doesNotMatch(touch, /\.ovl\b/, "no swipe rule");
  assert.match(touch, /li\.trw\[data-sw\]>\.row\.row>\.mk\{display:none\}/, "a swiped row still gives its mark's column up");
});

test("the chips are quiet: a word and an icon in muted ink, never orange, a status dot or a blocking control", () => {
  for (const f of ["hive/collisions.ts", "hive/decisions.ts", "hive/provenance.ts", "hive/ProvenanceChips.tsx"])
    assert.doesNotMatch(source(f), /\u00b7/, `${f}: no mid-dot (layout-lint's copy floor)`);
  const css = source("hive/legibility.css");
  assert.doesNotMatch(css, /orange|#f[0-9a-f]{2}[0-9a-f]{0,3}\b|--u-fault|--u-warn|--u-accent/i);
  assert.doesNotMatch(css, /border-radius:\s*50%/, "no dots");
});

// ------------------------------------------------------------------ pillar 2: provenance

test("a decision settled here that replaced another Discussion's is said as from that Discussion", () => {
  const rows = [dec("d_old", { thread: "thr_b", status: "superseded", superseded_by: "d_new", title: "Rollback", at: 50 }), dec("d_new", { thread: "thr_a", supersedes: "d_old" })];
  const chips = P.supersedingChips("thr_a", rows);
  assert.deepEqual(chips, [{ key: "sup:d_new", kind: "supersedes", thread: "thr_b", what: "Replaces 'Rollback'", at: 50, decision: "d_new" }]);
  assert.deepEqual(P.supersedingChips("thr_a", [dec("d_old", { thread: "thr_a" }), dec("d_new", { thread: "thr_a", supersedes: "d_old" })]), [], "its own replaced decision is no provenance");
});

test("sibling decisions bear on a Discussion by a shared Outcome or alike words; at most three, never its own", () => {
  const me = { id: "thr_a", title: "Job queue worker permissions", outcomes: ["out_1"] };
  const threads = new Map([
    ["thr_b", { id: "thr_b", outcomes: ["out_1"] }],
    ["thr_c", { id: "thr_c" }],
    ["thr_d", { id: "thr_d" }],
  ]);
  const rows = [
    dec("d_out", { thread: "thr_b", title: "Unrelated wording entirely", statement: "Nothing alike" }),
    dec("d_word", { thread: "thr_c", title: "Job queue worker role", statement: "Workers get the queue-writer role." }),
    dec("d_none", { thread: "thr_d", title: "Press photos licence", statement: "Twelve months." }),
    dec("d_own", { thread: "thr_a", title: "Job queue worker permissions" }),
    dec("d_old", { thread: "thr_c", title: "Job queue worker role old", status: "superseded" }),
  ];
  const chips = P.relevantSiblingChips(me, rows, threads);
  assert.deepEqual(chips.map((c) => c.decision).sort(), ["d_out", "d_word"]);
  assert.ok(chips.every((c) => c.thread !== "thr_a"));
  const many = Array.from({ length: 6 }, (_, i) => dec(`d${i}`, { thread: "thr_b" }));
  assert.equal(P.relevantSiblingChips(me, many, threads).length, 3);
});

test("a sibling's decision alike one settled here bears on it, though the titles share a word at most", () => {
  const me = { id: "thr_q", title: "Queue permissions" };
  const rows = [
    dec("d_mine", { thread: "thr_q", title: "Job queue worker role", statement: "New job queue workers get the queue-writer role when they are created." }),
    dec("d_load", { thread: "thr_l", title: "Load test job queue worker role", statement: "Load test job queue workers get the queue-writer role when they are created too." }),
    dec("d_other", { thread: "thr_c", title: "Client address header", statement: "Read X-Forwarded-For at the gateway." }),
  ];
  assert.deepEqual(P.relevantSiblingChips(me, rows, new Map()).map((c) => c.decision), ["d_load"]);
});

test("HM-6's context lines are read from their block, their source matched to a Discussion by title", () => {
  const text = [
    "Some reply.",
    "[Relevant project context]",
    "- Decision: Restore the artifact store from snapshots (from 'Dev rebuild runbook', 2m)",
    "- Rule: Never push to main (from 'Workspace rules', 3 hours ago)",
    "- A line saying no source",
    "",
    "Not in the block (from 'Elsewhere', 1m)",
  ].join("\n");
  const lines = P.parseContextLines(text);
  assert.deepEqual(lines, [
    { source: "Dev rebuild runbook", age: "2m", what: "Decision: Restore the artifact store from snapshots" },
    { source: "Workspace rules", age: "3 hours ago", what: "Rule: Never push to main" },
  ]);
  assert.deepEqual(P.parseContextLines("nothing here"), []);
  const threads = [{ id: "thr_rb", title: "Dev rebuild runbook" }, { id: "thr_me", title: "Me" }];
  const chips = P.contextChips(lines, threads, "thr_me");
  assert.equal(chips[0].thread, "thr_rb");
  assert.equal(chips[1].thread, null);
  assert.equal(chips[1].source, "Workspace rules");
  assert.equal(P.contextChips([{ source: "Me", what: "x" }], threads, "thr_me").length, 0, "never itself");
  assert.equal(P.ageWords("2m"), "2m ago");
  assert.equal(P.ageWords("3 hours ago"), "3 hours ago");
  // The quoted name isolated (FSI…PDI), as the chip's own <bdi> is: a tooltip never scrambles a right-to-left name
  // with the time's number.
  assert.equal(P.chipWords("DB choice", "2m ago"), "from '\u2068DB choice\u2069', 2m ago", "the quotes the sentence's, outside the isolate");
  assert.equal(P.chipWords("", ""), "from '\u2068another discussion\u2069'");
  assert.equal(P.chipWords("  خطة الإصدار 2 ", "3m ago"), "from '\u2068خطة الإصدار 2\u2069', 3m ago");
  assert.equal(P.isolate("x"), "\u2068x\u2069");
  // A name's own direction, by its first letter (never left to Chrome's `dir="auto"`, which keeps its first reading
  // when a drawn chip's name changes in place).
  assert.equal(P.nameDir("إعادة بناء"), "rtl");
  assert.equal(P.nameDir("'בדיקת עומס CI 2'"), "rtl");
  assert.equal(P.nameDir("2 'CI בדיקת'"), "ltr", "the first letter, not the first character");
  assert.equal(P.nameDir("Release v2 — إصدار"), "ltr");
  assert.equal(P.nameDir("123 ..."), "ltr", "no letter at all: left to right");
  assert.equal(P.isolate(""), "");
  assert.equal(P.chipTitle("Decision: מסד נתונים 2", "DB choice", "2m ago"), "\u2068Decision: מסד נתונים 2\u2069 \u2014 from '\u2068DB choice\u2069', 2m ago");
  assert.equal(P.chipTitle("", "DB choice", ""), "from '\u2068DB choice\u2069'");
  // A name's own direction controls are dropped, so none closes the isolate early or takes its PDI.
  assert.equal(P.isolate("a\u2069b\u2067c\u2068d\u2066e\u202Ef\u202Ag\u202C"), "\u2068abcdefg\u2069");
  assert.equal(P.chipWords("خطة\u2069 2", "3m ago"), "from '\u2068خطة 2\u2069', 3m ago");
  assert.equal(P.isolate("\u2068\u2069"), "", "nothing but controls is nothing");
  assert.equal(P.chipTitle("\u202E", "DB choice", ""), "from '\u2068DB choice\u2069'", "nor does it leave a dash behind");
  // A padded or blank name reads the same on the chip, for its direction and in its tooltip.
  assert.equal(P.sourceName("  DB choice "), "DB choice");
  for (const blank of ["", "   ", null, undefined]) assert.equal(P.sourceName(blank), "another discussion");
  // So does one of nothing but controls or marks, a space between them or not: in the words, their way and the tooltip.
  for (const none of ["\u2068 \u2069", "\u202E", " \u2067\u2069 ", "\u200F", "\u2068\u200E \u2069"]) {
    assert.equal(P.sourceName(none), "another discussion", J(none));
    assert.equal(P.nameDir(P.sourceName(none)), "ltr", J(none));
    assert.equal(P.chipWords(none, "2m ago"), "from '\u2068another discussion\u2069', 2m ago", J(none));
    assert.equal(P.chipTitle(none, none, ""), "from '\u2068another discussion\u2069'", J(none));
  }
  assert.equal(P.sourceName("\u2068 DB choice \u2069"), "DB choice", "the space its controls hid is trimmed");
  assert.equal(P.sourceName("\u200F123"), "\u200F123", "a mark beside words of its own stays: it says their way");
  // The tatweel is a letter several scripts share, and a mark says the way before any letter does.
  assert.equal(P.nameDir("\u0640إعادة"), "rtl", "tatweel first");
  assert.equal(P.nameDir("\u200F123"), "rtl", "RLM");
  assert.equal(P.nameDir("\u061C123"), "rtl", "ALM");
  assert.equal(P.nameDir("\u200Eإعادة"), "ltr", "LRM");
  assert.equal(P.nameDir("\u200FRelease"), "rtl", "a mark before a Latin letter");
  assert.equal(P.nameDir("Release \u200F"), "ltr", "a letter before a mark");
  for (const [script, word] of [["Syriac", "ܫܠܡܐ"], ["Thaana", "ދިވެހި"], ["N'Ko", "ߒߞߏ"], ["Samaritan", "ࠀࠁ"], ["Mandaic", "ࡀࡁ"], ["Adlam", "𞤀𞤣"]]) assert.equal(P.nameDir(word), "rtl", script);
  for (const word of ["Ω release", "релиз", "发布", "リリース"]) assert.equal(P.nameDir(word), "ltr", word);
  const pieces = [{ entry: { text: "hi" } }, { entry: { content: [{ text: text }] } }];
  assert.equal(P.contextInPieces(pieces).length, 2);
  assert.deepEqual(P.contextInPieces(null), []);
});

test("the strip takes the best three, one per decision, and draws nothing when there is nothing", () => {
  const thread = { id: "thr_a", title: "Artifact store", outcomes: [] };
  const rows = [dec("d_old", { thread: "thr_b", status: "superseded", title: "Artifact store rollback" }), dec("d_new", { thread: "thr_a", supersedes: "d_old" }), dec("d_sib", { thread: "thr_c", title: "Artifact store snapshots" })];
  const chips = P.provenanceChips({ thread, decisions: rows, threads: [], context: [] });
  assert.equal(chips[0].kind, "supersedes");
  assert.ok(chips.length <= 3);
  assert.deepEqual(P.provenanceChips({ thread: { id: "thr_z", title: "Nothing alike" }, decisions: [], threads: [] }), []);
  const ui = source("hive/ProvenanceChips.tsx");
  assert.match(ui, /<Show when=\{chips\(\)\.length > 0\}>/, "zero DOM when empty");
  assert.match(ui, /i-from/);
  assert.match(ui, /openThread\(props\.thread, project\(\)\)/);
  assert.match(source("thread/Thread.tsx"), /<ProvenanceChips thread=\{row\(\)\} project=\{p\(\)\} \/>/, "no HM-6 lines from the transcript");
  assert.doesNotMatch(source("thread/Thread.tsx"), /contextInPieces|hiveContext/);
  assert.doesNotMatch(ui, /context=|props\.context|parseContextLines\(|contextChips\(/, "the strip reads no context lines");
  assert.match(ui, /data-scroll-x=""/, "one line, scrolling sideways");
  assert.match(ui, /const threadKey = /, "keyed on the fields it reads, not the whole row");
});

// ------------------------------------------------------------------ pillar 4: one flat list of Discussions

test("Discussions are never grouped by Outcome: no module, toggle, menu checkbox, kept choice or style", () => {
  assert.equal(existsSync(resolve(SRC, "hive/outcomeGroups.ts")), false);
  const side = source("shell/Sidebar.tsx");
  assert.doesNotMatch(side, /outcomeGroups|groupOn|toggleGroup|grouped\(\)|foldedGroups|visualOrder|groupByOutcome|GroupByOutcome/);
  assert.doesNotMatch(side, /Group discussions by outcome|Group by outcome|group-by-outcome/);
  assert.doesNotMatch(side, /MenuCheckboxItem/);
  assert.doesNotMatch(side, /class="add grp"/);
  assert.doesNotMatch(side, /pill\.sidebar\.groupByOutcome/, "no choice kept on the device");
  const css = source("design/sidebar-ux.css");
  assert.doesNotMatch(css, /\.add\.grp|\.sb-ogs|\.sb-og-h|\.sb-og-b|container:dh/);
  assert.doesNotMatch(css, /\.ovl\b/, "nor the overlap cue (owner, 19 Dec 2026)");
});

test("the Discussions head holds New discussion alone; every row is put in order, the list drawn flat with All N", () => {
  const side = source("shell/Sidebar.tsx");
  const head = side.slice(side.indexOf('half="discussions"'), side.indexOf("<NewDraftRow", side.indexOf('half="discussions"')));
  assert.equal((head.match(/<button\b/g) ?? []).length, 1, "one tool");
  assert.match(head, /aria-label=\{props\.project \? "New discussion" : "New thread"\}/);
  assert.match(side, /^\s*orderable$/m, "drag and Alt+Up/Down for every row");
  assert.match(side, /if \(!id \|\| !keys\(\)\.includes\(id\)\) return;/, "Alt+Up/Down");
  assert.match(side, /<Windowed id=\{listId\} keys=\{shown\(\)\} rowHeight=\{rowTall\(\)\} pin=\{current\(\)\}>/);
  // All N folds once more rows are held than drawn: past SHOWN unpinned while open, or any row folded away while shut.
  assert.match(side, /const canFold = \(\) => \(all\(\) \? unpinnedCount\(\) > SHOWN : keys\(\)\.length > shown\(\)\.length\);/, "All N");
  assert.match(side, /<Show when=\{canFold\(\)\}>/, "All N");
});

test("a sweep, a range and a selection run over the drawn rows, in their order", () => {
  const side = source("shell/Sidebar.tsx");
  const range = side.slice(side.indexOf("const rangeBetween"), side.indexOf("const snoozedKeys"));
  assert.match(range, /const order = shown\(\);/);
  assert.match(range, /if \(!a\) return \[b\];/);
  assert.match(range, /if \(ia === -1 \|\| ib === -1\) return \[b\];/, "a row not drawn is its own end, alone");
  assert.match(range, /order\.slice\(Math\.min\(ia, ib\), Math\.max\(ia, ib\) \+ 1\)/);
  // A selection's bulk actions: the drawn rows, and the Working, Waiting and Snoozed folds' (#20442: a fold row is
  // selected too), never Snoozed rows hidden by the member's Sidebar sections.
  assert.match(side, /const pickable = createMemo\(\(\) => new Set\(\[\.\.\.shown\(\), \.\.\.working\(\), \.\.\.waiting\(\), \.\.\.\(sections\(\)\.hideSnoozed \? \[\] : snoozedKeys\(\)\)\]\)\);/, "a selection's bulk actions");
  // The list's sweep (sweep.ts, #20442) runs on the drawn rows: its pointer and its release reach only them.
  assert.match(side, /const sweep = sweepOf\("main", shown, /, "the sweep's order");
  const sweep = source("shell/sweep.ts");
  assert.match(sweep, /return id && opts\.order\(\)\.includes\(id\) \? id : null;/, "the sweep's pointer");
  assert.match(sweep, /const rangeOf = \(v: SweepState\) => rangeIn\(opts\.order\(\), v\.start, v\.current\)/, "the sweep's release");
  assert.match(sweep, /if \(ia === -1 \|\| ib === -1\) return \[b\];/, "a row not drawn is its own end, alone");
});

// ------------------------------------------------------------------ pillar 5: pre-warm

function clock() {
  let t = 0;
  let next = 1;
  const timers = new Map();
  return {
    setTimeout: (fn, ms) => {
      const id = next++;
      timers.set(id, { at: t + ms, fn });
      return id;
    },
    clearTimeout: (id) => void timers.delete(id),
    tick(ms) {
      const end = t + ms;
      for (;;) {
        const due = [...timers.entries()].filter(([, v]) => v.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        timers.delete(due[0]);
        t = due[1].at;
        due[1].fn();
      }
      t = end;
    },
  };
}

function rig() {
  const c = clock();
  const opened = [];
  const stopped = [];
  const w = W.createWarmer({ watch: (t) => (opened.push(t), { stop: () => stopped.push(t) }), setTimeout: c.setTimeout, clearTimeout: c.clearTimeout });
  return { c, w, opened, stopped };
}

test("a fast sweep across twenty Discussions opens none; a pointer resting 65ms warms one", () => {
  const { c, w, opened } = rig();
  for (let i = 0; i < 20; i++) {
    w.warmIntent(`thr_${i}`);
    c.tick(20);
    w.cancelWarmIntent(`thr_${i}`);
  }
  c.tick(1000);
  assert.deepEqual(opened, [], "zero wasted opens");
  w.warmIntent("thr_rest");
  c.tick(64);
  assert.deepEqual(opened, []);
  c.tick(1);
  assert.deepEqual(opened, ["thr_rest"]);
  assert.equal(W.WARM_INTENT_MS, 65);
});

test("focus and a press warm at once, cancelling a pending intent; a thread warm already is renewed, not opened again", () => {
  const { c, w, opened } = rig();
  w.warmIntent("thr_a");
  w.warm("thr_a");
  assert.deepEqual(opened, ["thr_a"]);
  assert.deepEqual(w.pending(), []);
  c.tick(500);
  w.warm("thr_a");
  w.warmIntent("thr_a");
  c.tick(500);
  assert.deepEqual(opened, ["thr_a"], "one watch");
});

test("at most six are held, the oldest let go first; each is let go 20s after it was last warmed", () => {
  const { c, w, opened, stopped } = rig();
  for (let i = 1; i <= 6; i++) w.warm(`t${i}`);
  w.warm("t1");
  w.warm("t7");
  assert.equal(W.WARM_CAP, 6);
  assert.deepEqual(stopped, ["t2"], "the least recently warmed goes");
  assert.deepEqual(w.held(), ["t3", "t4", "t5", "t6", "t1", "t7"]);
  c.tick(W.WARM_TTL_MS - 1);
  assert.deepEqual(stopped, ["t2"]);
  c.tick(1);
  assert.equal(w.held().length, 0);
  assert.equal(W.WARM_TTL_MS, 20_000);
  w.clear();
  assert.equal(opened.length, 7);
});

test("no hub yet is nothing to warm; the app's warm goes through the bounded warmer and rows rest before warming", () => {
  const w = W.createWarmer({ watch: () => null });
  w.warm("thr_a");
  assert.deepEqual(w.held(), []);
  const sync = source("sync.ts");
  assert.match(sync, /const warmer = createWarmer\(/);
  assert.match(sync, /export function warmIntent\(/);
  assert.match(sync, /export function cancelWarmIntent\(/);
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /onPointerEnter=\{\(\) => \(props\.onIntent \? props\.onIntent\(\) : props\.onHover\?\.\(\)\)\}/);
  assert.match(side, /onPointerLeave=\{\(\) => props\.onIntentEnd\?\.\(\)\}/);
  assert.match(side, /onFocus=\{\(\) => props\.onHover\?\.\(\)\}/);
  assert.match(side, /onIntent=\{\(\) => warmIntent\(props\.id\)\}/);
  const chips = source("hive/ProvenanceChips.tsx");
  assert.match(chips, /onPointerEnter: \(\) => \{[\s\S]*?warmIntent\(t\)/);
  assert.match(chips, /onFocus: \(\) => \{[\s\S]*?warm\(t\)/);
});

test("the demo seeds decisions with a cross-discussion chain, alike asks and Outcome-linked discussions", () => {
  const seed = readFileSync(resolve(SRC, "../demo/seed.mjs"), "utf8");
  assert.match(seed, /export function hiveLegibility\(/);
  assert.match(seed, /"decision\.record"/);
  assert.match(seed, /supersedes: first/);
  assert.match(seed, /"decision\.retract", \{ id: gone \}/);
  assert.match(seed, /"thread\.link"/);
  assert.match(seed, /Hero headline for the launch page/);
  assert.match(seed, /hiveLegibility\(\{ cmd, rows, cobalt, harbor \}\)/);
  assert.match(seed, /if \(decided_by === "agent"\) cmd\("decision\.record", \{ title, statement, \.\.\.more \}, true, at\)/, "an agent's from its own seat");
});

// ------------------------------------------------------------------ Step 4 (Review 1 and Step 3)

test("tokens as the hub's: letters with their combining marks stay one word (Rust is_alphanumeric)", () => {
  // Vowel signs and the anusvara are Alphabetic and stay in the word; the virama (U+094D) is not, in Rust as here, so
  // "समीक्षा" parts at it the same way on both sides.
  assert.deepEqual([...C.tokens("हिंदी समीक्षा")], ["हिंदी", "समीक"]);
  assert.deepEqual([...C.tokens("café naïve")], ["café", "naïve"]);
});

test("the strip: a project Discussion's alone, one chip per source Discussion, none from transcript text", () => {
  assert.equal(P.isProjectDiscussion({ id: "t", project: "p" }), true);
  assert.equal(P.isProjectDiscussion({ id: "t", project: "p", parent: { thread: "h", as: "helper" } }), false, "a helper");
  assert.equal(P.isProjectDiscussion({ id: "t", project: "p", origin: { kind: "hub", hidden: true } }), false, "a check-in");
  assert.equal(P.isProjectDiscussion({ id: "t", project: "p", origin: { kind: "routine" } }), false, "a routine's run");
  assert.equal(P.isProjectDiscussion({ id: "t" }), false, "outside a project");
  const me = { id: "thr_a", title: "Artifact store rollback snapshots", outcomes: [] };
  const rows = [
    dec("d1", { thread: "thr_b", title: "Artifact store rollback", statement: "Restore snapshots", at: 3 }),
    dec("d2", { thread: "thr_b", title: "Artifact store snapshots kept", statement: "Keep snapshots", at: 2 }),
    dec("d3", { thread: "thr_c", title: "Artifact store rollback window", statement: "Snapshots for a week", at: 1 }),
  ];
  const chips = P.provenanceChips({ thread: me, decisions: rows, threads: [] });
  assert.deepEqual(chips.map((c) => c.thread), ["thr_b", "thr_c"], "one per source Discussion");
  assert.equal(P.SIBLINGS_SCANNED, 200);
});

test("the chips read at the page's size, the source's name in the page's ink", () => {
  const css = source("hive/legibility.css");
  assert.match(css, /\.hv-src \{[^}]*font: var\(--u-t-ui\);/);
  assert.match(css, /\.hv-src-n \{\s*color: var\(--u-text\);/);
  assert.doesNotMatch(css, /opacity:\s*0?\.\d/, "never faded");
});

// ------------------------------------------------------------------ the sibling strip in a page (Step 5 visual P2)

for (const [view, width, height] of [["phone", 390, 844], ["tablet", 834, 1194]]) {
  test(`the sibling strip on a ${view} (${width}x${height}, by touch): inset from the edge, a fade where there is more, the 3rd chip reached by focus and opened`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const J = JSON.stringify;
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const projects = hubRows(app.hub, "project");
      const cobalt = projects.find((p) => p.name === "Cobalt")?.id;
      const thread = hubRows(app.hub, "thread").find((x) => x.project === cobalt && x.title === "Queue permissions")?.id;
      assert.ok(cobalt && thread, "the seed's Cobalt and Queue permissions");
      await app.run(`window.__pill.go({ project: ${J(cobalt)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      const STRIP = `document.querySelector('.th .hv-chips')`;
      await app.until(`${STRIP}?.querySelectorAll('.hv-chip a.hv-src').length === 3`, 20_000);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
      const at = await app.run(`(() => {
        const s = ${STRIP}; const r = s.getBoundingClientRect();
        return { left: r.left, right: innerWidth - r.right, overflow: s.scrollWidth > s.clientWidth + 1, moreEnd: s.hasAttribute('data-more-end'), moreStart: s.hasAttribute('data-more-start') };
      })()`);
      assert.ok(at.right >= 8 && at.left >= 8, `the strip clears the window's edges by 8px: ${J(at)}`);
      assert.equal(at.moreEnd, at.overflow, `a fade at the right end exactly while there is more: ${J(at)}`);
      assert.equal(at.moreStart, false, "nothing to the left at rest");
      assert.equal(at.overflow, true, `three chips run past a ${view}'s pane: ${J(at)}`);
      // The 3rd chip, by keyboard focus: the strip scrolls it in, wholly inside the strip.
      const target = await app.run(`(() => { const a = ${STRIP}.querySelectorAll('.hv-chip a.hv-src')[2]; a.focus(); return (a.getAttribute('href') || '').split('/t/')[1] || ''; })()`);
      await app.until(`${STRIP}.scrollLeft > 0`, 5_000);
      await app.run(`new Promise((r) => setTimeout(r, 400))`);
      const seen = await app.run(`(() => {
        const s = ${STRIP}; const a = s.querySelectorAll('.hv-chip a.hv-src')[2];
        const sr = s.getBoundingClientRect(); const ar = a.getBoundingClientRect();
        return { inside: ar.left >= sr.left - 0.5 && ar.right <= sr.right + 0.5, focused: document.activeElement === a, scrollLeft: s.scrollLeft, moreStart: s.hasAttribute('data-more-start'), moreEnd: s.hasAttribute('data-more-end'), atEnd: s.scrollLeft + s.clientWidth >= s.scrollWidth - 1 };
      })()`);
      assert.ok(seen.focused && seen.inside && seen.scrollLeft > 0, `the 3rd chip focused and wholly in view: ${J(seen)}`);
      assert.equal(seen.moreStart, true, "scrolled on: a fade at the left end");
      if (seen.atEnd) assert.equal(seen.moreEnd, false, "at the end: no fade at the right");
      // Opened by a press: its source Discussion.
      assert.ok(target, "the chip names its Discussion");
      await app.run(`${STRIP}.querySelectorAll('.hv-chip a.hv-src')[2].click()`);
      await app.until(`location.hash.includes(${J(target)})`, 10_000);
    } finally {
      await app.close();
    }
  });
}

// Right to left (`itm_01MADQ4AVB4013JYNZD083XEPW`): the strip starts at its right edge and scrolls to a negative
// `scrollLeft`; its marks are its ends (`data-more-start`, `data-more-end`) and each one-ended fade is mirrored, so the
// fade is drawn at the side there is more past.
test("the sibling strip right to left on a phone (390x844, by touch): the fade at the left at rest, at the right once scrolled on; its arrows point at their words, a long name cut at its end", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const J = JSON.stringify;
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const cobalt = hubRows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
    const thread = hubRows(app.hub, "thread").find((x) => x.project === cobalt && x.title === "Queue permissions")?.id;
    assert.ok(cobalt && thread, "the seed's Cobalt and Queue permissions");
    // A name longer than a chip, so one is cut short.
    const long = "Rework the release signing pipeline so every artifact ships with a checksum";
    const source = hubRows(app.hub, "thread").find((x) => x.project === cobalt && x.title === "Build queue load test")?.id;
    assert.ok(source, "the seed's Build queue load test");
    hubCmd(app.hub, "thread.rename", { thread: source, title: long });
    await app.run(`window.__pill.go({ project: ${J(cobalt)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    const STRIP = `document.querySelector('.th .hv-chips')`;
    await app.until(`${STRIP}?.querySelectorAll('.hv-chip a.hv-src').length === 3 && ${STRIP}.textContent.includes(${J(long)})`, 20_000);
    // Each chip: how its icon is turned, and whether its words are cut and still start inside their box.
    const chips = `[...${STRIP}.querySelectorAll('.hv-chip a.hv-src')].map((a) => { const t = a.querySelector('.hv-src-t'); const r = document.createRange(); r.setStart(t.firstChild, 0); r.setEnd(t.firstChild, 1); const b = t.getBoundingClientRect(); const n = t.querySelector('.hv-src-n'); return { icon: getComputedStyle(a.querySelector('svg')).transform, cut: n.scrollWidth > n.clientWidth + 1, starts: r.getBoundingClientRect().left >= b.left - 1, words: t.textContent }; })`;
    const ltr = await app.run(chips);
    assert.ok(ltr.every((c) => c.icon === "none" && c.starts), `left to right: the arrow as drawn, the words from their start (${J(ltr)})`);
    await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const rtl = await app.run(chips);
    assert.ok(rtl.every((c) => c.icon === "matrix(-1, 0, 0, 1, 0, 0)"), `right to left the arrow points at its words, to its left (${J(rtl)})`);
    assert.ok(rtl.some((c) => c.cut && c.words.includes(long)), `the long name is cut short (${J(rtl)})`);
    assert.ok(rtl.every((c) => c.starts), `cut at its end: every chip still starts with "from" (${J(rtl)})`);
    // Chrome says a gradient's side as its angle (`to left` is 270deg, `to right` 90deg).
    const read = `(() => { const s = ${STRIP}; const cs = getComputedStyle(s); return { start: s.hasAttribute('data-more-start'), end: s.hasAttribute('data-more-end'), at: s.scrollLeft, run: s.scrollWidth - s.clientWidth, mask: cs.webkitMaskImage || cs.maskImage }; })()`;
    const rest = await app.run(read);
    assert.ok(rest.run > 1, `three chips run past a phone's pane: ${J(rest)}`);
    assert.equal(rest.end, true, `more past its far end at rest: ${J(rest)}`);
    assert.equal(rest.start, false, `nothing back at its start at rest: ${J(rest)}`);
    assert.match(rest.mask, /^linear-gradient\((?:to left|270deg), /, `its far end is the left: the fade drawn there (${rest.mask})`);
    // The 3rd chip, by keyboard focus: the strip scrolls left (negative), and the start's fade (at the right) comes.
    await app.run(`${STRIP}.querySelectorAll('.hv-chip a.hv-src')[2].focus()`);
    await app.until(`${STRIP}.scrollLeft < 0`, 5_000);
    await app.run(`new Promise((r) => setTimeout(r, 400))`);
    const on = await app.run(read);
    assert.equal(on.start, true, `scrolled on: more back at its start (${J(on)})`);
    if (on.at <= -on.run + 1) {
      assert.equal(on.end, false, `at its far end: nothing past it (${J(on)})`);
      assert.match(on.mask, /^linear-gradient\((?:to right|90deg), /, `only the start's fade, at the right (${on.mask})`);
    } else assert.match(on.mask, /^linear-gradient\((?:to right|90deg), rgba\(0, 0, 0, 0\), rgb\(0, 0, 0\) 40px, /, `both ends' fades (${on.mask})`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ the strip's residuals (`itm_01MAF2R86PJ4FM09H0FE1HN61M`)

const FC = await load("hive/focusClear");

/** A strip and a chip with only what `clearShift` reads: boxes in the window, its run and its direction. */
function fcStrip({ left = 0, width = 374, scrollWidth = 900, scrollLeft = 0, rtl = false } = {}) {
  return {
    scrollLeft,
    scrollWidth,
    clientWidth: width,
    getBoundingClientRect: () => ({ left, right: left + width, width }),
    matches: (sel) => sel === ":is([dir=rtl],[dir=rtl] *)" && rtl,
  };
}
const fcChip = (left, width) => ({ getBoundingClientRect: () => ({ left, right: left + width, width }) });

test("focusClear: a keyed chip is shifted clear of the 40px fades, either way of writing, held to the strip's run", () => {
  assert.equal(FC.FADE_PX, 40);
  // Left to right, a chip half under the far (right) fade: the strip scrolls on by its overlap.
  assert.equal(FC.clearShift(fcStrip(), fcChip(300, 150)), 300 + 150 - (374 - 40));
  // Under the start's (left) fade once scrolled on: back by its overlap.
  assert.equal(FC.clearShift(fcStrip({ scrollLeft: 200 }), fcChip(10, 150)), 10 - 40);
  // Already clear: nothing.
  assert.equal(FC.clearShift(fcStrip({ scrollLeft: 200 }), fcChip(40, 150)), 0);
  // The first chip at rest: back past the start is no scroll at all (there is no fade there).
  assert.equal(FC.clearShift(fcStrip(), fcChip(4, 150)), 0);
  // Near the strip's end the shift stops at its run (no fade past its end either).
  assert.equal(FC.clearShift(fcStrip({ scrollWidth: 500, scrollLeft: 100 }), fcChip(300, 150)), 26);
  // Too wide for both fades: its start (left) set clear; its end runs on under the far fade.
  assert.equal(FC.clearShift(fcStrip({ scrollLeft: 300 }), fcChip(-100, 360)), -100 - 40);
  // Right to left: 0 at rest down to minus its run. A chip half under the far (left) fade: scrolled on, negative.
  assert.equal(FC.clearShift(fcStrip({ rtl: true }), fcChip(-60, 150)), -60 - 40);
  // Under the start's (right) fade once scrolled on: back toward 0, never past it.
  assert.equal(FC.clearShift(fcStrip({ rtl: true, scrollLeft: -200 }), fcChip(300, 150)), 300 + 150 - (374 - 40));
  assert.equal(FC.clearShift(fcStrip({ rtl: true, scrollLeft: -20 }), fcChip(300, 150)), 20);
  // Too wide, right to left: its start is its right, set clear of the right fade.
  assert.equal(FC.clearShift(fcStrip({ rtl: true, scrollLeft: -300 }), fcChip(100, 360)), 100 + 360 - (374 - 40));
  // Its watch: focusin only, let go by the disposer; a chip a press focused (not :focus-visible) scrolls nothing.
  const listeners = new Map();
  let scrolled = null;
  const strip = { ...fcStrip(), addEventListener: (t, f) => listeners.set(t, f), removeEventListener: (t, f) => listeners.get(t) === f && listeners.delete(t), scrollBy: (o) => (scrolled = o) };
  const stop = FC.focusClear(strip);
  assert.deepEqual([...listeners.keys()], ["focusin"]);
  listeners.get("focusin")({ target: { ...fcChip(300, 150), matches: () => false } });
  assert.equal(scrolled, null, "a pressed chip is left where it is");
  listeners.get("focusin")({ target: { ...fcChip(300, 150), matches: (q) => q === ":focus-visible" } });
  assert.deepEqual(scrolled, { left: 116, behavior: "smooth" }, "a keyed one is scrolled clear");
  // Under reduced motion at once, whatever a sheet's `scroll-behavior` says (`auto` would follow it).
  const media = globalThis.matchMedia;
  globalThis.matchMedia = (q) => ({ matches: q === "(prefers-reduced-motion: reduce)" });
  try {
    listeners.get("focusin")({ target: { ...fcChip(300, 150), matches: (q) => q === ":focus-visible" } });
    assert.deepEqual(scrolled, { left: 116, behavior: "instant" }, "at once under reduced motion");
  } finally {
    if (media) globalThis.matchMedia = media;
    else delete globalThis.matchMedia;
  }
  stop();
  assert.equal(listeners.size, 0);
});

test("bringClear: to the middle where asked, only from under a fade as wide as told, and at once where asked", () => {
  const went = (strip, chip, how) => {
    let by = null;
    FC.bringClear({ ...strip, scrollBy: (o) => (by = o) }, chip, how);
    return by;
  };
  const centre = { fade: 24, to: "centre", behavior: "instant" };
  // Under the far fade, then the near one: its middle (375, then 85) to the strip's (187).
  assert.deepEqual(went(fcStrip(), fcChip(300, 150), centre), { left: 188, behavior: "instant" });
  assert.deepEqual(went(fcStrip({ scrollLeft: 200 }), fcChip(10, 150), centre), { left: -102, behavior: "instant" });
  // Right to left the same physical way.
  assert.deepEqual(went(fcStrip({ rtl: true, scrollLeft: -200 }), fcChip(10, 150), centre), { left: -102, behavior: "instant" });
  // Just clear of a 24px fade, off the middle: left there. Under a 40px one: moved.
  assert.equal(went(fcStrip({ scrollLeft: 200 }), fcChip(24, 150), centre), null);
  assert.equal(went(fcStrip({ scrollLeft: 200 }), fcChip(24, 150), { ...centre, fade: 40 }).left, -88);
  // Nothing said: just clear of the 40px fades, smoothly.
  assert.deepEqual(went(fcStrip(), fcChip(300, 150)), { left: 116, behavior: "smooth" });
  assert.equal(went(fcStrip({ scrollLeft: 200 }), fcChip(40, 150)), null);
});

/** Each chip as Chrome draws it: its name's direction, whether it is cut, whether its first and last letters show. */
const CHIP_PROBE = (sel) => `[...document.querySelectorAll(${JSON.stringify(sel)})].map((a) => {
  const t = a.querySelector('.hv-src-t'); const n = t.querySelector('.hv-src-n'); const w = [...t.querySelectorAll('.hv-src-w')];
  const text = n.firstChild; const len = text.length; const nb = n.getBoundingClientRect();
  const at = (node, i) => { const r = document.createRange(); r.setStart(node, i); r.setEnd(node, i + 1); return r.getBoundingClientRect(); };
  const inside = (r) => r.left >= nb.left - 1 && r.right <= nb.right + 1;
  const digit = text.data.search(/[0-9]/);
  const age = w[1]?.firstChild; const ageDigit = age ? age.data.search(/[0-9]/) : -1;
  return {
    words: n.textContent, dir: getComputedStyle(n).direction, cut: n.scrollWidth > n.clientWidth + 1,
    first: inside(at(text, 0)), last: inside(at(text, len - 1)),
    quotes: [w[0]?.textContent, w[1]?.textContent.slice(0, 1)].join('…'),
    from: Math.round(w[0].getBoundingClientRect().right), nameL: Math.round(nb.left), nameR: Math.round(nb.right),
    when: w[1] ? Math.round(w[1].getBoundingClientRect().left) : null,
    digitIn: digit < 0 ? null : inside(at(text, digit)), ageAfter: ageDigit < 0 ? null : at(age, ageDigit).left >= nb.right - 0.5,
    nameH: Math.round(nb.height), chipW: Math.round(a.closest('.hv-chip').getBoundingClientRect().width), chipH: Math.round(a.getBoundingClientRect().height),
    title: a.getAttribute('title') ?? '', off: a.classList.contains('hv-src-off'),
  };
})`;

const LONG_LATIN = "Rework the release signing pipeline so every artifact ships with a checksum";
const LONG_ARABIC = "إعادة بناء خط توقيع الإصدارات بحيث يشحن كل ملف مع مجموع اختباري وسجل تدقيق كامل";
const MIXED_HEBREW = "בדיקת עומס CI 2";

test("long names in either script are cut at their own end, keeping their first words, on either page; a mixed-script name and its age stay in order, linked or not (390x844, by touch)", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const J = JSON.stringify;
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const cobalt = hubRows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
    const thread = hubRows(app.hub, "thread").find((x) => x.project === cobalt && x.title === "Queue permissions")?.id;
    assert.ok(cobalt && thread, "the seed's Cobalt and Queue permissions");
    await app.run(`window.__pill.go({ project: ${J(cobalt)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    const STRIP = `document.querySelector('.th .hv-chips')`;
    await app.until(`${STRIP}?.querySelectorAll('.hv-chip a.hv-src').length === 3`, 20_000);
    // Each chip's source Discussion renamed: a mixed-script Hebrew name, a long Arabic one and a long Latin one.
    const ids = await app.run(`[...${STRIP}.querySelectorAll('.hv-chip a.hv-src')].map((a) => decodeURIComponent((a.getAttribute('href') || '').split('/t/')[1] || ''))`);
    const names = [MIXED_HEBREW, LONG_ARABIC, LONG_LATIN];
    ids.forEach((id, i) => hubCmd(app.hub, "thread.rename", { thread: id, title: names[i] }));
    await app.until(`${J(names)}.every((n) => ${STRIP}.textContent.includes(n))`, 20_000);
    // An unlinked chip (HM-6's source no Discussion goes by): the strip draws none today (it is given no context
    // lines), so the Hebrew chip's body is set in the unlinked chip's shell beside it, in the live strip and styles.
    await app.run(`(() => {
      const li = ${STRIP}.querySelector('.hv-chip').cloneNode(true);
      const a = li.querySelector('a.hv-src'); const off = document.createElement('span');
      off.className = 'hv-src hv-src-off'; off.setAttribute('title', a.getAttribute('title')); off.append(...a.childNodes);
      a.replaceWith(off); li.dataset.probe = ''; ${STRIP}.append(li); return true;
    })()`);
    await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
    for (const dir of ["ltr", "rtl"]) {
      await app.run(`(() => { document.documentElement.dir = ${J(dir)}; return true; })()`);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
      const chips = await app.run(CHIP_PROBE(".th .hv-chips .hv-chip .hv-src"));
      const by = (n) => chips.filter((c) => c.words === n);
      const [hebrew, off] = by(MIXED_HEBREW);
      const [arabic] = by(LONG_ARABIC);
      const [latin] = by(LONG_LATIN);
      assert.ok(hebrew && off && arabic && latin, `${dir}: every chip found (${J(chips)})`);
      assert.equal(off.off, true, "the unlinked shell");
      for (const c of chips) {
        assert.ok(c.from <= c.nameL + 1 && (c.when === null || c.nameR <= c.when + 1), `${dir}: "from", the name, then its age, left to right (${J(c)})`);
        assert.ok(c.nameH <= 24 && c.chipH <= 44 && c.chipW <= 361, `${dir}: one line, within the chip's 360px (${J(c)})`);
        assert.ok(c.first, `${dir}: the name's first letter shows (${J(c)})`);
        // The quotes stand outside the box that is cut, flush against it: one long name reads as evenly as a short one.
        assert.equal(c.quotes, "from '…'", `${dir}: its quotes are the sentence's, open and closed however it is cut (${J(c)})`);
        assert.ok(Math.abs(c.nameL - c.from) <= 1 && Math.abs(c.when - c.nameR) <= 1, `${dir}: no space of their own beside the quotes (${J(c)})`);
      }
      assert.deepEqual([arabic.dir, arabic.cut, arabic.last], ["rtl", true, false], `${dir}: the long Arabic name runs right to left and is cut at its end, its left (${J(arabic)})`);
      assert.deepEqual([latin.dir, latin.cut, latin.last], ["ltr", true, false], `${dir}: the long Latin name is cut at its end, its right (${J(latin)})`);
      for (const c of [hebrew, off]) {
        assert.deepEqual([c.dir, c.cut, c.last, c.digitIn], ["rtl", false, true, true], `${dir}: the mixed-script name whole, its number inside it (${J(c)})`);
        if (c.ageAfter !== null) assert.equal(c.ageAfter, true, `${dir}: the age's number after the name, never pulled into it (${J(c)})`);
        assert.ok(c.title.includes(`'\u2068${MIXED_HEBREW}\u2069'`), `${dir}: the tooltip isolates the name (${J(c.title)})`);
      }
    }
    await app.run(`(() => { ${STRIP}.querySelector('[data-probe]')?.remove(); document.documentElement.removeAttribute('dir'); return true; })()`);
  } finally {
    await app.close();
  }
});

/** What marks a chip the pointer or the keys are on: the line under its whole row of words, and its ring. */
const CUE = (a) => `(() => { const s = getComputedStyle(${a}.querySelector('.hv-src-t')); return (s.borderBottomStyle === 'none' ? 'no line' : 'line ' + s.borderBottomWidth + (s.borderBottomColor === s.color ? '' : ' ' + s.borderBottomColor)) + ', ring ' + getComputedStyle(${a}).outlineStyle; })()`;

for (const [view, width, height] of [["phone", 390, 844], ["tablet", 834, 1194]]) {
  test(`a half-seen chip reached by Tab scrolls clear of the 40px fades, left to right and right to left (${view}, ${width}x${height})`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const J = JSON.stringify;
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      const cobalt = hubRows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
      const thread = hubRows(app.hub, "thread").find((x) => x.project === cobalt && x.title === "Queue permissions")?.id;
      assert.ok(cobalt && thread);
      await app.run(`window.__pill.go({ project: ${J(cobalt)}, screen: { kind: "thread", id: ${J(thread)} } })`);
      const STRIP = `document.querySelector('.th .hv-chips')`;
      await app.until(`${STRIP}?.querySelectorAll('.hv-chip a.hv-src').length === 3 && ${STRIP}.scrollWidth > ${STRIP}.clientWidth + 1`, 20_000);
      const frames = (n) => app.run(`new Promise((r) => { let k = ${n}; const f = () => (--k ? requestAnimationFrame(f) : r(true)); requestAnimationFrame(f); })`);
      const tab = async () => {
        for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9 });
      };
      const settle = async () => {
        let last = null;
        for (let i = 0; i < 40; i++) {
          await frames(3);
          const at = await app.run(`${STRIP}.scrollLeft`);
          if (at === last) return;
          last = at;
        }
      };
      // Where the focused chip stands against the fades now drawn (`data-more-*`): clear of each one present.
      const where = `(() => {
        const s = ${STRIP}; const a = document.activeElement; const sr = s.getBoundingClientRect(); const r = a.getBoundingClientRect();
        const rtl = s.matches(':is([dir=rtl],[dir=rtl] *)'); const start = s.hasAttribute('data-more-start'); const end = s.hasAttribute('data-more-end');
        const fadeL = rtl ? end : start; const fadeR = rtl ? start : end;
        return { chip: [...s.querySelectorAll('.hv-chip a.hv-src')].indexOf(a), left: Math.round(r.left - sr.left), right: Math.round(sr.right - r.right), width: Math.round(r.width), room: Math.round(sr.width - 80), fadeL, fadeR, at: s.scrollLeft, down: s.scrollHeight - s.clientHeight, line: Math.round((sr.bottom - a.querySelector('.hv-src-t').getBoundingClientRect().bottom) * 10) / 10, keyed: a.matches(':focus-visible'), cue: ${CUE("a")}, others: [...s.querySelectorAll('.hv-chip a.hv-src')].filter((x) => x !== a).map((x) => ${CUE("x")}) };
      })()`;
      for (const dir of ["ltr", "rtl"]) {
        if (dir === "rtl") {
          // Right to left, and the reduced motion setting: the shift lands at once.
          await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
        }
        await app.run(`(() => { document.activeElement?.blur?.(); ${STRIP}.scrollLeft = 0; return true; })()`);
        await frames(2);
        // The first chip half seen at rest, under the far end's fade: the one before it by the keys, then Tab to it.
        const k = await app.run(`(() => { const s = ${STRIP}; const sr = s.getBoundingClientRect(); const rtl = s.matches(':is([dir=rtl],[dir=rtl] *)'); return [...s.querySelectorAll('.hv-chip a.hv-src')].findIndex((a, i) => { const r = a.getBoundingClientRect(); return i > 0 && (rtl ? r.left < sr.left + 40 && r.right > sr.left : r.right > sr.right - 40 && r.left < sr.right); }); })()`);
        assert.ok(k > 0, `${view} ${dir}: a chip half seen under the far fade at rest (${k})`);
        await app.run(`(() => { ${STRIP}.querySelectorAll('.hv-chip a.hv-src')[${k - 1}].focus(); return true; })()`);
        await settle();
        await tab();
        await app.until(`document.activeElement === ${STRIP}.querySelectorAll('.hv-chip a.hv-src')[${k}]`, 5_000);
        if (dir === "rtl") await frames(3);
        else await settle();
        const w = await app.run(where);
        assert.equal(w.chip, k, `${view} ${dir}: Tab reached the half-seen chip (${J(w)})`);
        assert.equal(w.keyed, true, `${view} ${dir}: by the keys (${J(w)})`);
        // The app draws no focus ring: one 2px line under all the keyed chip's words, and under no other chip's.
        assert.equal(w.cue, "line 2px, ring none", `${view} ${dir}: the keyed chip says so by its line (${J(w)})`);
        assert.ok(w.others.every((c) => c === "no line, ring none"), `${view} ${dir}: it alone (${J(w)})`);
        assert.ok(w.down <= 0 && w.line >= 0, `${view} ${dir}: the 2px line whole inside the strip, which never scrolls down for it (${J(w)})`);
        const fits = w.width <= w.room;
        const startClear = dir === "rtl" ? w.right >= (w.fadeR ? 39 : 0) : w.left >= (w.fadeL ? 39 : 0);
        const endClear = dir === "rtl" ? w.left >= (w.fadeL ? 39 : 0) : w.right >= (w.fadeR ? 39 : 0);
        assert.ok(startClear && (!fits || endClear), `${view} ${dir}: the focused chip clear of every fade drawn (${J(w)})`);
        assert.ok(dir === "rtl" ? w.at < 0 : w.at > 0, `${view} ${dir}: the strip scrolled on (${J(w)})`);
      }
    } finally {
      await app.close();
    }
  });
}

test("on the desktop: a chip's words underlined under the pointer; Asked by's from arrow mirrored right to left (1440x900)", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const J = JSON.stringify;
  try {
    const cobalt = hubRows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
    const thread = hubRows(app.hub, "thread").find((x) => x.project === cobalt && x.title === "Queue permissions")?.id;
    await app.run(`window.__pill.go({ project: ${J(cobalt)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`document.querySelectorAll('.th .hv-chips .hv-chip a.hv-src').length === 3`, 20_000);
    const box = await app.run(`(() => { const r = document.querySelector('.th .hv-chips .hv-src-n').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    const place = `(() => { const n = document.querySelector('.th .hv-chips .hv-src-n').getBoundingClientRect(); const s = document.querySelector('.th .hv-chips'); return { top: n.top, left: n.left, strip: s.getBoundingClientRect().height, runs: s.scrollHeight > s.clientHeight }; })()`;
    const rest = await app.run(place);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: box.x, y: box.y });
    await app.until(`document.querySelector('.th .hv-chips a.hv-src').matches(':hover')`, 5_000);
    assert.deepEqual(await app.run(place), { ...rest, runs: false }, "the line moves no word, and the strip never scrolls down for it");
    const cues = await app.run(`[...document.querySelectorAll('.th .hv-chips a.hv-src')].map((a) => ${CUE("a")})`);
    assert.deepEqual(cues, ["line 1px, ring none", "no line, ring none", "no line, ring none"], "one line under all its words, and it alone");
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 890 });
    // The keys' 2px line, on the chips' shortest row (a mouse's: no 44px box around it): whole inside the strip.
    await app.run(`(() => { document.querySelector('.th .hv-chips a.hv-src').focus(); return true; })()`);
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9 });
    await app.until(`document.activeElement === document.querySelectorAll('.th .hv-chips a.hv-src')[1]`, 5_000);
    const keyed = await app.run(`(() => { const s = document.querySelector('.th .hv-chips'); const a = document.activeElement; return { cue: ${CUE("a")}, down: s.scrollHeight - s.clientHeight, line: s.getBoundingClientRect().bottom - a.querySelector('.hv-src-t').getBoundingClientRect().bottom }; })()`);
    assert.equal(keyed.cue, "line 2px, ring none", J(keyed));
    assert.ok(keyed.down <= 0 && keyed.line >= 0, `the 2px line whole inside the strip, which never scrolls down for it (${J(keyed)})`);
    await app.run(`(() => { document.activeElement?.blur?.(); return true; })()`);

    // A Home thread with a sub-agent's run (the demo's action language turn), opened as its own screen.
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Asked by arrow", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const id = made.output.row.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.until(`document.querySelector('#th-title')?.textContent.includes('Asked by arrow')`, 20_000);
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(id)}, text: "Show me the action language" }).answer`);
    assert.equal(sent.ok, true, J(sent));
    await app.until(`(__pill.the().thread(${J(id)})?.pieces ?? []).some((p) => p.entry?.text === 'All set.')`, 60_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)}, run: "run_al1" } })`);
    const ICON = `document.querySelector('.th-run-flow .run-asked .act-i')`;
    await app.until(`!!${ICON}`, 20_000);
    const read = `(() => { const i = ${ICON}; return { transform: getComputedStyle(i).transform, use: i.querySelector('use')?.getAttribute('href') ?? '' }; })()`;
    const ltr = await app.run(read);
    assert.deepEqual(ltr, { transform: "none", use: "#i-from" }, `left to right as the sprite draws it (${J(ltr)})`);
    await app.run(`(() => { document.documentElement.dir = 'rtl'; return true; })()`);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const rtl = await app.run(read);
    assert.equal(rtl.transform, "matrix(-1, 0, 0, 1, 0, 0)", `right to left it points at its words (${J(rtl)})`);
  } finally {
    await app.close();
  }
});

test("the strip's fades and room, in its styles and its component", () => {
  const css = source("hive/legibility.css");
  assert.match(css, /\.th > \.hv-chips \{[^}]*margin-inline: 8px;/, "inset from the pane's edges");
  assert.match(css, /\.hv-chips\[data-more-end\] \{[^}]*mask-image: linear-gradient\(to right/);
  assert.match(css, /\.hv-chips\[data-more-start\] \{[^}]*mask-image: linear-gradient\(to left/);
  // Right to left, each one-ended fade mirrored; both ends drawn last, the same either way.
  const rtlEnd = css.indexOf(".hv-chips[data-more-end]:is([dir=rtl], [dir=rtl] *) {");
  const rtlStart = css.indexOf(".hv-chips[data-more-start]:is([dir=rtl], [dir=rtl] *) {");
  const both = css.indexOf(".hv-chips[data-more-start][data-more-end] {");
  assert.ok(rtlEnd > 0 && rtlStart > 0, "the mirrored fades");
  assert.match(css.slice(rtlEnd), /^[^}]*mask-image: linear-gradient\(to left/);
  assert.match(css.slice(rtlStart), /^[^}]*mask-image: linear-gradient\(to right/);
  assert.ok(both > rtlEnd && both > rtlStart, "both ends after the mirrored ones: equal weight, so the later wins");
  // A sideways scroller clips downward too: the keyed chip's 2px line is drawn in its bottom padding.
  const pads = [...css.matchAll(/(?:^|\n)([^\n{}]*\.hv-chips) \{([^}]*)\}/g)].flatMap(([, sel, body]) => [...body.matchAll(/(?:^|[;\s])(padding(?:-bottom|-block|-block-end)?):\s*([^;]+);/g)].map(([, prop, v]) => ({ sel, prop, v: v.trim().split(/\s+/) })));
  assert.ok(pads.some((p) => p.sel === ".hv-chips" && p.prop === "padding"), "the strip says its padding");
  for (const { sel, prop, v } of pads) {
    const bottom = prop === "padding" ? (v[2] ?? v[0]) : prop === "padding-block" ? (v[1] ?? v[0]) : v[0];
    assert.ok(/^[\d.]+px$/.test(bottom) && parseFloat(bottom) >= 2, `${sel} { ${prop} }: ${bottom} at the bottom, 2px at least`);
  }
  assert.match(css, /scroll-padding-inline: 40px;/, "a focused chip scrolls in clear of the fades");
  assert.match(css, /\.hv-chips::after \{[^}]*width: 16px;/, "the last chip scrolls out from under the fade");
  // The app draws no focus ring (no-focus-outline.css): the keyed chip's cue is a line under its whole row of words,
  // never broken at a cut name's ellipsis, thicker than a pointer's and after it, so it wins on a chip under both.
  const hover = css.indexOf("a.hv-src:hover > .hv-src-t {");
  const keys = css.indexOf("a.hv-src:focus-visible > .hv-src-t {");
  assert.ok(hover > 0 && keys > hover, "the keys' cue after the pointer's");
  assert.match(css.slice(hover), /^[^}]*margin-block-end: -1px;\s*border-block-end: 1px solid;/, "its height taken back: the words never move");
  assert.match(css.slice(keys), /^[^}]*margin-block-end: -2px;\s*border-block-end: 2px solid;/);
  assert.doesNotMatch(css, /\.hv-src:focus-visible[^{]*\{[^}]*(outline|border-radius)/, "no ring written that is never drawn");
  assert.match(css, /\.hv-src > \.hv-ic:is\(\[dir=rtl\], \[dir=rtl\] \*\) \{\s*transform: scaleX\(-1\);/, "right to left the arrow points at its words");
  const ui = source("hive/ProvenanceChips.tsx");
  assert.match(ui, /ref=\{setStrip\}/);
  assert.equal(ui.match(/class="hv-src-t" dir="auto"/g)?.length, 1, "one body for every chip's words");
  assert.equal(ui.match(/<SourceWords /g)?.length, 2, "linked or not, a chip's words are the same body");
  assert.match(ui, /<bdi class="hv-src-n" dir=\{nameDir\(props\.name\)\}>/, "a right-to-left name never pulls the time's number across it, and is cut by its own direction");
  assert.equal(ui.match(/sourceName\(/g)?.length, 2, "linked or not, a chip's name is cleaned once, by the one rule its tooltip uses");
  assert.match(ui, /\{"from '"\}<\/span>/, "the opening quote is the sentence's");
  assert.match(ui, /\{props\.when \? `', \$\{props\.when\}` : "'"\}<\/span>/, "and the closing one, with a time or without");
  assert.doesNotMatch(ui, /chipWords\(/, "every tooltip says its words through chipTitle (isolated)");
  assert.equal(ui.match(/title=\{chipTitle\(/g)?.length, 2, "the linked chip's tooltip and the unlinked one's");
  assert.match(ui, /class="hv-src hv-src-off" title=\{chipTitle\(props\.chip\.what, /);
  assert.match(ui, /const clear = focusClear\(el\);/, "a keyed chip scrolled clear of the fades, let go with the strip");
  // Cut by the name's own direction: the words' row never cuts, the name between "from" and the time does.
  assert.match(css, /\.hv-src-t \{[^}]*display: inline-flex;/);
  assert.match(css, /\.hv-src-w \{[^}]*flex: none;[^}]*white-space: pre;/);
  assert.match(css, /\.hv-src-n \{[^}]*min-width: 0;[^}]*overflow: hidden;[^}]*text-overflow: ellipsis;/);
  // "Asked by": its from arrow mirrored right to left, as the chips' is.
  const lineage = source("thread/thread-lineage.css");
  assert.match(lineage, /\.th \.run-asked \.act-i:is\(\[dir=rtl\],\[dir=rtl\] \*\)\{transform:scaleX\(-1\)\}/);
  const ends = source("hive/moreEnds.ts");
  assert.match(ends, /addEventListener\("scroll", mark/);
  assert.match(ends, /watchStripBoxes\(el, mark, later\)/, "its size and each chip's box marked at once, its mutations a frame later");
});

// ------------------------------------------------------------------ the sidebar's names, either way of writing

const LONG_ARABIC_ROW = `${LONG_ARABIC} قبل أن يصل إلى أي جهاز، ثم مراجعة السجلات القديمة وحذف المفاتيح المنتهية وإبلاغ الفريق بالنتيجة النهائية`;
const LONG_LATIN_ROW = `${LONG_LATIN} before it reaches any machine, then review the old logs, retire the expired keys and tell the whole team how it went`;

/** Two frames, so a change of direction or words is laid out and drawn. */
const drawn = (app) => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
/**
 * Past the second the column holds the place it kept for a project just opened (`RESTORE_FOR_MS`, sidebarScroll.ts):
 * until then a row scrolled into view is put back out of it before its picture is taken.
 */
const columnAtRest = () => new Promise((r) => setTimeout(r, 1_300));
const turn = async (app, dir) => {
  await app.run(`(() => { document.documentElement.dir = ${J(dir)}; return true; })()`);
  await drawn(app);
};

/**
 * A name as drawn: its way, its lines, its first and last letters, and where its first line's words stand (`from` to
 * `to`, by a Range: a name running against the page has a box 12px wider than its words, room for its hanging "…").
 */
const NAME_PROBE = (sel) => `(() => {
  const n = document.querySelector(${J(sel)}); n.scrollIntoView({ block: 'center' });
  const t = [...n.childNodes].find((c) => c.nodeType === 3 && c.data.trim()); const b = n.getBoundingClientRect(); const s = getComputedStyle(n);
  const at = (i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return r.getBoundingClientRect(); };
  const inside = (r) => r.width > 0 && r.left >= b.left - 1 && r.right <= b.right + 1 && r.top >= b.top - 2 && r.bottom <= b.bottom + 2;
  const all = document.createRange(); all.selectNodeContents(t);
  const top = [...all.getClientRects()].filter((r) => r.width > 0 && r.top < b.top + 18);
  return { words: n.textContent, attr: n.getAttribute('dir'), direction: s.direction, lines: Math.round(n.clientHeight / 20), cut: n.scrollHeight > n.clientHeight + 1 || n.scrollWidth > n.clientWidth + 1,
    first: inside(at(0)), last: inside(at(t.length - 1)), from: Math.min(...top.map((r) => r.left)), to: Math.max(...top.map((r) => r.right)),
    box: { x: b.left, y: b.top, w: b.width, h: b.height }, held: n.__held === true };
})()`;

/**
 * Which end of a cut name's last line its "…" is drawn at, read off the picture: the letters' boxes say the same however
 * it is cut. All three of its dots, or it is a "…" cut short: the two outermost marks at that end are dots, alike and on
 * one height, and the third, as far in again, begins with one more (a dot alone, or one touching the letter beside it).
 * ELLIPSIS_SHOTS=<folder> keeps each picture whose "…" is not at one end alone.
 */
async function ellipsisAt(app, { x, y, w, h }) {
  const clip = { x: Math.max(0, x - 1), y: y + h - 20, width: w + 2, height: 20, scale: 1 };
  const { data } = await app.send("Page.captureScreenshot", { format: "png", clip });
  const end = await app.run(`(async () => {
    const i = new Image(); i.src = 'data:image/png;base64,${data}'; await i.decode();
    const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight; const x = c.getContext('2d'); x.drawImage(i, 0, 0);
    const d = x.getImageData(0, 0, c.width, c.height).data; const k = c.height / 20;
    const lum = (p) => (d[p * 4] * 3 + d[p * 4 + 1] * 6 + d[p * 4 + 2]) / 10; const ground = lum(0);
    const ink = Array.from({ length: c.width }, (_, cx) => { const ys = []; for (let cy = 0; cy < c.height; cy++) if (Math.abs(lum(cy * c.width + cx) - ground) > 40) ys.push(cy / k); return ys; });
    const marks = [];
    ink.forEach((ys, cx) => { if (!ys.length) return; const m = marks.at(-1); if (m && m.to === cx - 1) { m.to = cx; m.ys.push(...ys); } else marks.push({ from: cx, to: cx, ys: [...ys] }); });
    if (!marks.length) return 'nothing drawn';
    const dot = (m) => m && (m.to - m.from + 1) / k <= 3.5 && Math.max(...m.ys) - Math.min(...m.ys) <= 3;
    const near = (a, b) => Math.abs(a - b) / k <= 0.5;
    /** The marks from one end inwards; "step" is how far the second of two stands in from the first, "edge" a mark's columns from that end. */
    const dots = ([a, b, c], step, edge) => {
      if (!c || !dot(a) || !dot(b) || Math.abs(Math.min(...a.ys) - Math.min(...b.ys)) > 0.5 || !near(a.to - a.from, b.to - b.from) || !near(step(b, c), step(a, b))) return false;
      const [top, bottom] = [Math.min(...b.ys) - 0.5, Math.max(...b.ys) + 0.5];
      return edge(c).slice(0, b.to - b.from + 1).every((cx) => ink[cx].every((y) => y >= top && y <= bottom));
    };
    const columns = (m) => Array.from({ length: m.to - m.from + 1 }, (_, i) => m.from + i);
    const left = dots(marks.slice(0, 3), (a, b) => b.from - a.from, columns);
    const right = dots(marks.slice(-3).reverse(), (a, b) => a.to - b.to, (m) => columns(m).reverse());
    return left && right ? 'both' : left ? 'left' : right ? 'right' : 'neither';
  })()`);
  if (process.env.ELLIPSIS_SHOTS && end !== "left" && end !== "right") writeFileSync(join(process.env.ELLIPSIS_SHOTS, `${end.replace(" ", "-")}-${Math.round(x)}-${Math.round(y)}-${Math.round(w)}.png`), Buffer.from(data, "base64"));
  return end;
}

/**
 * A name in sight, as it stands (`NAME_PROBE`), and which end its "…" is at. The seed's own threads work on as this runs, and
 * a row above may grow or go between the measure and the picture, which is then of another line, or of none: taken again
 * until the name stands where it was measured. Read then without scrolling: `NAME_PROBE` brings a name that moved back to
 * where it was, and it would seem never to have left.
 */
async function pictured(app, sel) {
  await app.run(NAME_PROBE(sel));
  for (let i = 0; i < 20; i++) {
    await drawn(app);
    const c = await app.run(NAME_PROBE(sel));
    const ends = await ellipsisAt(app, c.box);
    const after = await app.run(`(() => { const b = document.querySelector(${J(sel)})?.getBoundingClientRect(); return b ? { x: b.left, y: b.top, w: b.width, h: b.height } : null; })()`);
    if (J(after) === J(c.box)) return { ...c, ends };
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`never at rest: ${sel}`);
}

/** A name two lines long or cut short, on a page of either direction: at the page's start, cut at its own end. */
async function cutAtItsEnd(app, sel, { words, way, page, lines, where }) {
  const c = await pictured(app, sel);
  const at = `${where}, ${page} page: ${J(c)}`;
  assert.equal(c.words, words, at);
  assert.deepEqual([c.attr, c.direction, c.lines, c.cut], [way, way, lines, true], `runs its own way, cut to its lines: ${at}`);
  assert.deepEqual([c.first, c.last], [true, false], `its first letter shows and its last does not: ${at}`);
  assert.equal(c.ends, way === "rtl" ? "left" : "right", `its "…" at its own end: ${at}`);
  return c;
}

for (const [view, width, height] of [["desktop", 1440, 900], ["tablet", 834, 1194], ["phone", 390, 844]]) {
  test(`the sidebar's long names in either script are cut at their own end and stand on the column's start edge, long or short, on either page, renamed in place too (${view}, ${width}x${height})`, async (t) => {
    const finger = view !== "desktop";
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const cobalt = hubRows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
      await app.run(`window.__pill.go({ project: ${J(cobalt)}, screen: { kind: "none" } })`);
      const ROWS = `[...document.querySelectorAll('.col section[aria-label=Discussions] li.trw[data-row-id]')]`;
      // Discussions of its own, idle and pinned first: one of the seed's leaves the list as its turn begins.
      const [a, b, plain, hebrew] = ["Row name one", "Row name two", "Row name three", "Row name four"].map((title) => {
        const id = hubCmd(app.hub, "thread.create", { project: cobalt, title, harness: "claude-code" })?.result?.output?.row?.id;
        assert.ok(id, `${title} made`);
        hubCmd(app.hub, "thread.pin", { thread: id, on: true });
        return id;
      });
      await app.until(`${J([a, b, plain, hebrew])}.every((id) => ${ROWS}.some((li) => li.dataset.rowId === id))`, 20_000);
      await columnAtRest();
      const one = (id) => `.col section[aria-label=Discussions] li.trw[data-row-id="${id}"] > .row > .one`;
      const rename = async (names) => {
        for (const [id, title] of names) hubCmd(app.hub, "thread.rename", { thread: id, title });
        await app.until(names.map(([id, title]) => `document.querySelector(${J(one(id))})?.textContent === ${J(title)}`).join(" && "), 20_000);
        await drawn(app);
      };
      await rename([[plain, "Release notes"], [hebrew, MIXED_HEBREW], [a, LONG_LATIN_ROW], [b, LONG_ARABIC_ROW]]);
      // Held, to know a rename changes the words of the same element (what Chrome's `dir="auto"` never reads again).
      await app.run(`(() => { for (const s of ${J([one(a), one(b)])}) document.querySelector(s).__held = true; return true; })()`);
      const both = async (latin, arabic, when) => {
        for (const page of ["ltr", "rtl"]) {
          await turn(app, page);
          const la = await cutAtItsEnd(app, one(latin), { words: LONG_LATIN_ROW, way: "ltr", page, lines: 2, where: `${view}, ${when}, Latin` });
          const ar = await cutAtItsEnd(app, one(arabic), { words: LONG_ARABIC_ROW, way: "rtl", page, lines: 2, where: `${view}, ${when}, Arabic` });
          const shorts = [];
          for (const id of [plain, hebrew]) shorts.push(await app.run(NAME_PROBE(one(id))));
          assert.deepEqual(shorts.map((c) => [c.direction, c.lines, c.cut]), [["ltr", 1, false], ["rtl", 1, false]], `${view}, ${when}: a short name each way, whole (${J(shorts)})`);
          assert.ok(la.held && ar.held, `${view}, ${when}: the same elements`);
          // Every name's words begin their first line on one edge, the column's start: long or short, whichever way they run.
          const edges = [la, ar, ...shorts].map((c) => (page === "ltr" ? c.from : c.to));
          assert.ok(Math.max(...edges) - Math.min(...edges) <= 1, `${view}, ${when}, ${page} page: one start edge (${J({ edges, la, ar, shorts })})`);
        }
        await turn(app, "ltr");
      };
      await both(a, b, "as drawn");
      await rename([[a, LONG_ARABIC_ROW], [b, LONG_LATIN_ROW]]);
      await both(b, a, "renamed in place");
      // Where a line breaks sets the room left for its "…": a range of widths, each way (one width alone may hide a lost one).
      if (view !== "desktop") return;
      const sweep = async (step) => {
        const wrong = [];
        for (const page of ["ltr", "rtl"]) {
          await turn(app, page);
          for (let w = 150; w <= 270; w += step) {
            await app.run(`(() => { for (const s of ${J([one(a), one(b)])}) document.querySelector(s).style.maxWidth = '${w}px'; return true; })()`);
            await drawn(app);
            for (const [id, end] of [[a, "left"], [b, "right"]]) {
              const c = await pictured(app, one(id));
              const got = c.ends;
              if (got !== end || !c.first || c.last) wrong.push({ page, w, want: end, got, first: c.first, last: c.last });
            }
          }
        }
        return wrong;
      };
      const wrong = await sweep(8);
      assert.deepEqual(wrong, [], `the "…" at each name's own end at every width: ${J(wrong)}`);
      // And the check sees one that is lost: without its 12px of room (the alignment kept), a name running against the page
      // loses its "…" at some width, and one running with it never does.
      await app.run(`(() => { const s = document.createElement('style'); s.id = 'no-room'; s.textContent = '.col li>.row>.one[dir][dir]{padding-inline-end:0!important;margin-inline-end:0!important}'; document.head.append(s); return true; })()`);
      const lost = await sweep(24);
      await app.run(`(() => { document.getElementById('no-room').remove(); return true; })()`);
      const against = (x) => (x.page === "ltr" ? "left" : "right") === x.want;
      for (const page of ["ltr", "rtl"]) assert.ok(lost.some((x) => x.page === page && against(x)), `${page} page: a lost "…" is seen: ${J(lost)}`);
      assert.deepEqual(lost.filter((x) => !against(x)), [], "a name running with the page needs no room");
    } finally {
      await app.close();
    }
  });
}

test("a draft's files stand at the column's start beside its words, whichever way they run, Draft 8px or more past them and gone under Discard; Home's names and last words are cut at their own end (1440x900)", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const [one, two] = ["Home name one", "Home name two"].map((title) => {
      const made = hubCmd(app.hub, "thread.create", { title, harness: "claude-code" });
      const id = hubRows(app.hub, "thread").find((t) => t.title === title && !t.project)?.id;
      assert.ok(id, J(made));
      hubCmd(app.hub, "thread.pin", { thread: id, on: true });
      return id;
    });
    const DRAFT = `document.querySelector('.col li.ndr > .row')`;
    for (const [words, way] of [[LONG_ARABIC_ROW, "rtl"], [LONG_LATIN_ROW, "ltr"]]) {
      await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
      await app.until(`document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('#msg')`, 20_000);
      const text = `[[pill:att:att_01ARZ3NDEKTSV4RRFFQ69G5FAY:Shot.png]]\n${words}`;
      await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(one)} } })`);
      await app.until(`${DRAFT}?.querySelector('.one')?.textContent.startsWith(${J(words.slice(0, 20))}) && !!${DRAFT}.querySelector('.nda') && !!document.querySelector('.col li.trw > .tr-at')`, 20_000);
      await columnAtRest();
      for (const page of ["ltr", "rtl"]) {
        await turn(app, page);
        const c = await app.run(`(() => { const row = ${DRAFT}; const box = (s) => { const r = row.querySelector(s).getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom }; }; const s = getComputedStyle(row); const r = row.getBoundingClientRect();
          // The words by a Range, never their box: against the page it runs 12px on, under the icon's column.
          const g = document.createRange(); g.selectNodeContents(row.querySelector('.one')); const n = box('.one'); const lines = [...g.getClientRects()].filter((q) => q.width > 0 && q.bottom <= n.b + 1); const first = lines.filter((q) => q.top < n.t + 18);
          return { way: getComputedStyle(row.querySelector('.one')).direction, icon: box('.nda'), words: { l: Math.min(...first.map((q) => q.left)), r: Math.max(...first.map((q) => q.right)), t: n.t, b: n.b }, name: n, draft: box('.dft'), time: (({ left, right }) => ({ l: left, r: right }))(document.querySelector('.col li.trw > .tr-at').getBoundingClientRect()), start: s.direction === 'rtl' ? r.right - parseFloat(s.paddingRight) : r.left + parseFloat(s.paddingLeft) }; })()`);
        const at = `${way} words, ${page} page: ${J(c)}`;
        assert.equal(c.way, way, at);
        // Icon, words, Draft: in the page's order, clear of one another, the icon on the words' first line.
        const [from, mid] = page === "ltr" ? [c.icon.l, c.words] : [c.icon.r, c.words];
        assert.ok(Math.abs(from - c.start) <= 1, `the icon at the row's start: ${at}`);
        assert.ok(page === "ltr" ? c.icon.r <= mid.l : c.icon.l >= mid.r, `the words after it: ${at}`);
        assert.ok((page === "ltr" ? c.draft.l - c.name.r : c.name.l - c.draft.r) >= 7.5, `Draft 8px or more past the name's box: ${at}`);
        assert.ok(Math.abs(page === "ltr" ? c.draft.r - c.time.r : c.draft.l - c.time.l) <= 1, `Draft ends on the times' edge: ${at}`);
        assert.ok(Math.abs(c.icon.t - c.words.t) <= 1 && Math.abs(c.icon.b - c.icon.t - 20) <= 1, `on their first line: ${at}`);
        assert.ok(Math.abs((page === "ltr" ? c.words.l - c.icon.r : c.icon.l - c.words.r) - 6) <= 1, `6px from it: ${at}`);
        const n = await pictured(app, ".col li.ndr > .row > .one");
        assert.deepEqual([n.first, n.lines, n.cut], [true, 2, true], J(n));
        assert.equal(n.ends, way === "rtl" ? "left" : "right", `cut at its own end: ${J(n)}`);
        // Against the page the "…" hangs toward the icon's column: the icon is on the first line alone, so on the second
        // nothing is there for it to touch.
        assert.ok(c.icon.b <= c.words.b - 19, `the icon ends above the line the "…" is on: ${at}`);
        // Hovered, Discard stands in Draft's place, and none of Draft is left beside it.
        const on = `(() => { const li = ${DRAFT}.closest('li'); const x = li.querySelector(':scope > .ndx'); const d = getComputedStyle(${DRAFT}.querySelector('.dft')); return { discard: getComputedStyle(x).display, draft: d.opacity }; })()`;
        const mouse = (x, y) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
        await mouse((n.box.x + n.box.w / 2), n.box.y + 10);
        await app.until(`${DRAFT}.closest('li').matches(':hover')`, 5_000);
        assert.deepEqual(await app.run(on), { discard: "flex", draft: "0" }, `hovered: ${at}`);
        await mouse(720, 890);
        await app.until(`!${DRAFT}.closest('li').matches(':hover')`, 5_000);
        assert.deepEqual(await app.run(on), { discard: "none", draft: "1" }, `at rest: ${at}`);
      }
      await turn(app, "ltr");
    }

    // Home's list: one line each, run and cut the same way.
    const wide = (w) => Array(4).fill(w).join(" ");
    hubCmd(app.hub, "thread.rename", { thread: one, title: wide(LONG_ARABIC) });
    hubCmd(app.hub, "thread.rename", { thread: two, title: wide(LONG_LATIN) });
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const name = (id) => `.htl li[data-row-id="${id}"] .ht-name`;
    await app.until(`document.querySelector(${J(name(one))})?.textContent === ${J(wide(LONG_ARABIC))} && document.querySelector(${J(name(two))})?.textContent === ${J(wide(LONG_LATIN))}`, 20_000);
    for (const page of ["ltr", "rtl"]) {
      await turn(app, page);
      await cutAtItsEnd(app, name(one), { words: wide(LONG_ARABIC), way: "rtl", page, lines: 1, where: "Home, Arabic" });
      await cutAtItsEnd(app, name(two), { words: wide(LONG_LATIN), way: "ltr", page, lines: 1, where: "Home, Latin" });
      // Its last words are cut by the same rule, where a thread has any.
      const words = await app.run(`[...document.querySelectorAll('.htl .htr .one')].map((e) => ({ dir: e.getAttribute('dir'), align: getComputedStyle(e).textAlign }))`);
      assert.ok(words.length >= 2 && words.every((l) => l.dir && l.align === (page === "ltr" ? "left" : "right")), `Home's words at the page's start: ${J(words)}`);
    }
  } finally {
    await app.close();
  }
});

test("a sidebar name says its own way from its words, never by `dir=\"auto\"`, its icons beside it", () => {
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /<span class=\{props\.more \? "one num" : "one"\} dir=\{nameDir\(props\.name\)\} title=\{props\.starved \|\| undefined\}>\s*\{props\.name\}\s*<\/span>/, "words alone in it");
  assert.match(source("views/SidebarSlot.tsx"), /<span class="one" dir=\{nameDir\(titleOf\(v\(\)\)\)\}>\{titleOf\(v\(\)\)\}<\/span>/);
  assert.match(source("App.tsx"), /<span class="ht-name one" dir=\{nameDir\(/);
  assert.match(source("App.tsx"), /<span class="ht-line one" dir=\{nameDir\(line\(\)\)\}>/);
  const css = source("design/sidebar-ux.css");
  assert.match(css, /:is\(\.col,\.srl\) li>\.row>\.one\[dir\]\{text-align:-webkit-match-parent;text-align:match-parent\}/, "on the column's start edge");
  assert.match(css, /:is\(\.col,\.srl\) li>\.row:not\(\[dir=rtl\] \*\)>\.one\[dir=rtl\],\n:is\(\.col,\.srl\) li>\.row:is\(\[dir=rtl\] \*\)>\.one\[dir=ltr\]\{padding-inline-end:12px;margin-inline-end:-12px\}/, "room for the \"…\" of a name running against the page");
  assert.match(source("design/app.css"), /\.htr \.one\[dir\]\{text-align:-webkit-match-parent;text-align:match-parent\}/);
});
