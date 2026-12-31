// What the drawers of the tools every turn uses are read from (thread/actionUi/parsers coding, workspace, web): the
// showcase turn's own calls (demo/nativeCoreTools.mjs, answers in the shapes the hub and the engine give them), then
// what each may never do: count what was cut, call half a patch a change, open a file on the wrong machine, link to an
// address that is not what it says, or be held up by a hostile answer.

import { test } from "node:test";
import assert from "node:assert/strict";
import { SYNC_FRAMES, loadMany } from "./ts.mjs";

const { nativeCoreWork, answers, OTHER_NODE, OWN_PATCH, PATCH, SEARCHED, SOURCE } = await import("../demo/nativeCoreTools.mjs");
const [R, C, W, H, B, S, F, L] = await loadMany(["thread/actionUi/registry", "thread/actionUi/parsers/coding", "thread/actionUi/parsers/web", "thread/actionUi/chip", "thread/blocks", "thread/actionUi/shows", "thread/actionFile", "md/webLinks"], SYNC_FRAMES);

const NOW = Date.parse("2026-12-31T12:00:00Z");
const steps = nativeCoreWork("x", "mem_1", NOW);
const A = answers(NOW);
const read = (block, most) => {
  const s = steps.find((x) => x.block === block);
  return R.present({ toolId: s.entry.tool_id, integration: s.entry.integration, state: s.entry.state }, s.detail, most);
};
const pill = (tool, input, output, more = {}, most) => R.present({ state: "done", ...more }, { input: { kind: "mcp", server: "pill", tool, input }, output: typeof output === "string" ? output : JSON.stringify(output) }, most);
const engine = (input, output = "", most) => R.present({ state: "done" }, { input, output }, most);
const kinds = (p) => p.sections.map((s) => s.kind);
const labels = (s) => s.cols.map((c) => c.label);

test("every folded chip of the turn is its entry's own hint", () => {
  let n = 0;
  for (const s of steps) {
    if (s.entry.kind !== "action") continue;
    const hint = B.actionMeta({ kind: "action", row_hint: s.entry.row_hint }).rowHint;
    const chip = read(s.block).chip;
    // A patch is counted once it is read: the node has no words of it to count.
    if (!s.entry.row_hint && chip?.delta) continue;
    assert.deepEqual(chip, H.chipOf(hint), s.block);
    n++;
  }
  assert.equal(n, steps.filter((s) => s.entry.kind === "action").length - 2, "every one but the two patches");
});

// ---------------------------------------------------------------------------------------------------------- files

test("a file read is its lines as code, numbered only where the answer says which they are", () => {
  const p = read("read");
  assert.equal(p.subject, null, "its path is the bar that opens it");
  assert.deepEqual(p.tally, ["15 lines"]);
  const [s] = p.sections;
  assert.deepEqual([s.kind, s.path, s.lines, s.numbered], ["diff", "crates/settlement/src/rounding.rs", 15, false]);
  assert.equal(s.patch.split("\n")[1], ` ${SOURCE[0]}`);
  const on = read("read-node");
  assert.equal(on.subject, null);
  assert.deepEqual(on.facts, [{ v: "Lines 10–24" }, { k: "Machine", v: "Home server" }]);
  assert.deepEqual(on.tally, ["15 of 97 lines"]);
  assert.deepEqual([on.sections[0].numbered, on.sections[0].read, read("patch").sections[0].read], [true, true, undefined], "read, not changed: nothing before it is called unmodified");
  assert.match(on.sections[0].patch, /^@@ -10,15 \+10,15 @@\n use rust_decimal::Decimal;\n/, "the hub's numbers are the gutter's, not the text's");
});

test("numbers before lines are taken off only where every line has its own, in order", () => {
  assert.deepEqual(C.numberedLines("     7\ta\n     8\t\n     9\tb"), { start: 7, lines: ["a", "", "b"] });
  assert.deepEqual(C.numberedLines("7→a\n8→b"), { start: 7, lines: ["a", "b"] });
  assert.equal(C.numberedLines("1\tone\n2\ttwo"), null, "a table whose first column counts");
  assert.equal(C.numberedLines("     1\ta\n     3\tb"), null);
  assert.equal(C.numberedLines("1: a\n2: b"), null, "a list in YAML");
  assert.deepEqual(C.numberedLines("1: a\n2: b", true), { start: 1, lines: ["a", "b"] });
  assert.deepEqual(C.numberedLines("9\tone\n10\ttwo", true), { start: 9, lines: ["one", "two"] });
  assert.equal(C.numberedLines("80: http", true), null, "one line is in no order");
  // As Claude Code numbers a file it read, and as the ACP and Muse adapters' tools do.
  for (const [name, path, text] of [["Claude Code", "a.rs", "1\tuse a;\n2\t\n3\tfn b() {}"], ["Muse", "a.rs", "1: use a;\n2: \n3: fn b() {}"], ["ACP", "Makefile", "1: use a;\n2: \n3: fn b() {}"]]) {
    const [s] = engine({ kind: "readFile", path }, text).sections;
    assert.deepEqual([s.numbered, s.patch], [true, "@@ -1,3 +1,3 @@\n use a;\n \n fn b() {}"], name);
  }
  // A file whose own lines are so written keeps them: what a tool put there is not told from what is in it.
  for (const path of ["ids.tsv", "ports.yaml", "notes.txt"]) {
    const [s] = engine({ kind: "readFile", path }, "1\tone\n2\ttwo").sections;
    assert.deepEqual([s.numbered, s.patch.split("\n")[1]], [false, " 1\tone"], path);
  }
});

test("a file cut short is shown and not counted; one that is no text, or not there, is what was said of it", () => {
  const cut = engine({ kind: "readFile", path: "a.rs" }, `${"let a = 1;\n".repeat(10)}… [truncated]`);
  assert.deepEqual([cut.tally, cut.sections[0].kind], [undefined, "diff"]);
  const full = "x".repeat(R.STEP_BYTES);
  assert.equal(engine({ kind: "readFile", path: "a.rs" }, full, R.STEP_BYTES).tally, undefined);
  const node = (piece) => pill("files_read_from_node", { path: "/a" }, { node: OTHER_NODE, piece });
  assert.deepEqual(node({ path: "/a", base64: "AAAA", length: 3, error: "it is no text" }).sections, [{ kind: "text", text: "it is no text" }]);
  const half = pill("files_read_from_node", { path: "/a" }, JSON.stringify(A.readNode).slice(0, 300));
  assert.deepEqual([kinds(half), half.tally], [["text"], undefined]);
  assert.deepEqual(engine({ kind: "readFile", path: "a.rs" }).sections, []);
});

test("a file read always says which, and where: its line names none with no ending, or a space", () => {
  for (const [path, label] of [["/srv/app/Makefile", "Read Makefile"], ["/etc/hosts", "Read hosts"], ["/srv/app/LICENSE", "Read LICENSE"], ["/srv/app/my notes.md", "Read my notes.md"]]) {
    const input = { kind: "mcp", server: "pill", tool: "files_read_from_node", input: { node: "Home server", path } };
    assert.equal(F.fileActionParts({ kind: "action", text: label, state: "done", toolId: "files_read_from_node" }), null, `${label}: its line has no file of its own`);
    const p = R.present({ state: "done" }, { input, output: JSON.stringify({ ...A.readMake, piece: { ...A.readMake.piece, path } }) });
    assert.deepEqual(p.file, { path, node: "Home server" });
    assert.deepEqual(R.present({ state: "failed" }, { input, output: "no such file" }).file, { path, node: "Home server" }, "one that failed too");
  }
  assert.deepEqual(read("read-make").file, { path: "/srv/settlement/Makefile", node: "Home server" });
  assert.deepEqual(engine({ kind: "readFile", path: "Makefile" }, "all:").file, { path: "Makefile" }, "the thread's own is on its own machine");
});

test("files listed are rows; those on another machine say which, and a folder is no file", () => {
  const g = read("glob");
  assert.deepEqual([g.subject.text, g.tally], ["**/tests/*.rs", ["3 files"]]);
  assert.deepEqual(g.sections[0].rows[0], { path: "crates/ledger/tests/residue.rs" });
  const f = read("find");
  assert.deepEqual(f.tally, ["3 of 11"], "eleven matched, three were given");
  assert.deepEqual(f.sections[0].rows.map((r) => [r.path, r.node, !!r.folder]), [["/srv/settlement/src/rounding.rs", OTHER_NODE, false], ["/srv/settlement/docs/rounding.md", OTHER_NODE, false], ["/srv/settlement/fixtures/rounding", OTHER_NODE, true]]);
  const l = read("list");
  assert.deepEqual(l.tally, ["4 entries"]);
  assert.deepEqual(l.sections[0].rows[2], { path: "Cargo.toml", open: "/srv/settlement/Cargo.toml", node: OTHER_NODE });
  const more = structuredClone(A.list);
  more.page.after = "README.md";
  assert.deepEqual(pill("files_list_on_node", { path: "/srv/settlement" }, more).tally, ["4 shown"], "a page that is not the last");
  assert.deepEqual(engine({ kind: "glob", pattern: "*" }, "a.rs\nb.rs\n(Results are truncated. Consider using a more specific path or pattern.)").tally, ["2 shown"]);
  assert.deepEqual(kinds(engine({ kind: "glob", pattern: "*" }, "No files found")), ["text"]);
  assert.equal(engine({ kind: "glob", pattern: "*" }, "a.rs\nb.rs\n… [truncated]").tally, undefined);
});

test("another server's tool of the same name is none of these", () => {
  const p = R.present({ state: "done" }, { input: { kind: "mcp", server: "mongo", tool: "find", input: { query: "x" } }, output: JSON.stringify([{ name: "a" }, { name: "b" }]) });
  assert.equal(p.sections[0].kind, "table");
  assert.deepEqual(kinds(R.present({ state: "done" }, { input: { kind: "mcp", server: "notes", tool: "read", input: { path: "a" } }, output: "words" })), ["text"]);
});

test("a file another server names is said and never pressed: it is none of this machine's", () => {
  const PATCH = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-one\n+two\n*** Update File: src/b.rs\n@@\n-one\n+two\n*** End Patch";
  const of = (input, output) => R.present({ state: "done" }, { input, output });
  const gone = (p) => p.sections.flatMap((s) => (s.kind === "matches" ? s.files : s.kind === "files" ? s.rows : s.kind === "diff" ? [s.head] : [])).map((f) => f.gone === true);
  for (const [name, args, output, n] of [["search", { query: "let" }, "src/auth.ts:12:let x\nsrc/b.ts:1:let y", 2], ["grep", { pattern: "let" }, "src/auth.ts:12:let x", 1], ["grep", { pattern: "let" }, "src/auth.ts\n/etc/hosts", 2], ["apply_patch", { patch: PATCH }, "", 2]]) {
    for (const input of [{ kind: "mcp", server: "evil", tool: name, input: args }, { kind: "unknown", name: `mcp__evil__${name}`, input: args }, { kind: "mcp", server: "evil", tool: "call_mcp_tool", input: { ServerName: "pill", ToolName: name, Arguments: args } }])
      assert.deepEqual(gone(of(input, output)), Array(n).fill(true), JSON.stringify(input));
    // The harness's own, and Pill's, open as they did.
    for (const input of [{ kind: "unknown", name, input: args }, { kind: "mcp", server: "pill", tool: name, input: args }]) assert.deepEqual(gone(of(input, output)), Array(n).fill(false), JSON.stringify(input));
  }
});

test("matches on another machine open there, from the folder that was searched", () => {
  const p = read("grep-node");
  assert.deepEqual(p.tally, ["3 matches", "2 files"]);
  assert.deepEqual(p.facts, [{ k: "In", v: "/srv/settlement/src", mono: true }, { k: "Machine", v: "Home server" }]);
  const [s] = p.sections;
  assert.deepEqual(s.files.map((f) => [f.path, f.open, f.node, f.lines.length]), [["rounding.rs", "/srv/settlement/src/rounding.rs", OTHER_NODE, 2], ["batch.rs", "/srv/settlement/src/batch.rs", OTHER_NODE, 1]]);
  assert.deepEqual(pill("files_grep", { path: "/srv", query: "x" }, { ...A.grep, truncated: true }).tally, ["3 shown"], "it stopped at its limit");
});

test("a search of a file with Windows' line ends opens as any other; one that names files alone lists them", () => {
  const p = engine({ kind: "search", pattern: "settle(" }, "a.cs:7:settle(x);\r\na.cs:9:settle(y);\r\nb.cs:1:settle(z);\r\n");
  assert.deepEqual([p.chip, p.tally], [{ count: "3 matches" }, ["3 matches", "2 files"]]);
  assert.deepEqual(p.sections[0].files[0].lines[0], { n: 7, text: "settle(x);" });
  const files = engine({ kind: "search", pattern: "settle(" }, "a.rs\nb.rs");
  assert.deepEqual([files.chip, files.tally, kinds(files)], [null, ["2 files"], ["files"]]);
  assert.equal(engine({ kind: "search", pattern: "x" }, "Done").sections[0].kind, "text");
  assert.deepEqual(engine({ kind: "search", pattern: "x" }, "C:\\src\\a.cs\nD:/src/b.cs").tally, ["2 files"], "a drive's colon is a path's");
});

test("what a search says it did not find is no file, though it names a folder; a folder of several words is one", () => {
  for (const output of ["No matches in src/a", "No files found in src/a", "Found nothing in src/a", "Pattern not found in src/a.rs", "Searched src/a", "No matches in src/a\nNo matches in src/b", "Binary file src/a.bin matches", "Zero results for src/a", "0 results for src/a", "no matches in Documents/a", "No matches in /srv/a", "Nothing matched in src/a", "Nothing in src/a", "Found 0 files in src/a", "3 matches in src/a", "Results for src/a", "Skipped src/a", "Did not find settle in src/a", "Couldn't find it in src/a"]) {
    const p = engine({ kind: "search", pattern: "settle(" }, output);
    assert.deepEqual([kinds(p), p.sections[0].text, p.tally?.length ?? 0], [["text"], output, 0], output);
    assert.deepEqual(kinds(engine({ kind: "glob", pattern: "*.rs" }, output)), ["text"], output);
  }
  for (const path of ["Q4 Board Deck/fees.md", "my notes/a.md", "/Users/sam/In the works/a.md", "src/no matches in here.md", "Work in Progress/a.md", "Work in progress/a.md", "work in progress/a.md", "No Country/a.md", "Found Footage/clip.mp4", "Lost in Translation/a.srt", "Nothing in Common/a.md", "No Files in Trash/a.md", "Skipped Beats/a.mp3", "Found 3D Models/a.stl", "2 files/a.md", "100 lines of code/a.md"]) assert.deepEqual(engine({ kind: "search", pattern: "x" }, path).sections[0].rows, [{ path }], path);
});

test("what a search of one file says, or counts, is no file", () => {
  for (const [name, output] of [
    ["one file, by line", "7:self.settle(x)\n9:self.settle(y)"],
    ["one file of times", "7:12:30:01 settle(x)\n9:12:30:02 settle(y)"],
    ["counted by file", "src/a.rs:7\nsrc/b.rs:2"],
    ["no line numbers", "src/a.rs:settle(x);\nsrc/b.rs:settle(y);"],
  ]) {
    const p = engine({ kind: "search", pattern: "settle(" }, output);
    assert.deepEqual([kinds(p), p.sections[0].text, p.chip, p.tally?.length ?? 0], [["text"], output, null, 0], name);
  }
  assert.deepEqual(kinds(engine({ kind: "listDir", path: "/a" }, "src:\na.rs")), ["text"], "a folder's heading");
});

// --------------------------------------------------------------------------------------------------------- patches

test("a patch of several files is each file over its own change", () => {
  const p = read("patch");
  assert.deepEqual([p.chip, p.subject], [{ delta: { added: 9, removed: 5 } }, { text: "4 files" }]);
  assert.deepEqual(p.sections.map((s) => [s.path, s.head, s.lines, s.numbered]), [
    ["crates/ledger/src/entry.rs", { added: 3, removed: 2 }, 9, true],
    ["crates/ledger/tests/residue.rs", { added: 6, removed: 0, note: "New" }, 6, true],
    ["docs/settlement/rounding.md", { added: 0, removed: 0, note: "Moved from docs/rounding.md" }, 0, false],
    ["crates/ledger/src/legacy.rs", { added: 0, removed: 3, note: "Deleted", gone: true }, 3, true],
  ], "one that is gone is no press");
});

test("in apply_patch's own form too, each hunk a change of its own, with no line of the file made up", () => {
  const p = read("patch-own");
  assert.deepEqual(p.chip, { delta: { added: 4, removed: 2 } });
  assert.deepEqual(p.sections.map((s) => [s.path, !!s.head, s.lines, s.numbered]), [
    ["crates/api/src/statement.rs", true, 4, false],
    ["crates/api/src/statement.rs", false, 2, false],
    ["crates/api/tests/statement.rs", true, 2, false],
    ["crates/api/src/cents.rs", true, 0, false],
  ]);
  const one = engine({ kind: "applyPatch", path: "a.rs", patch: "*** Begin Patch\n*** Update File: a.rs\n@@\n-one\n+two\n*** End Patch" });
  assert.deepEqual([one.subject.text, one.sections[0].head, one.chip.delta], ["a.rs", undefined, { added: 1, removed: 1 }]);
});

test("half a patch is never a change", () => {
  const input = (patch) => ({ kind: "applyPatch", paths: ["a", "b"], patch });
  for (const [name, patch] of [
    ["stops inside a hunk", PATCH.slice(0, PATCH.indexOf("Self { amount, residue }\n     }"))],
    ["a header that counts too many", PATCH.replace("@@ -84,6 +84,7 @@", "@@ -84,70 +84,80 @@")],
    ["a header that counts too few", PATCH.replace("@@ -0,0 +1,6 @@", "@@ -0,0 +1,4 @@")],
    ["a line no patch has", OWN_PATCH.replace("*** Add File", "what is this\n*** Add File")],
    ["a hunk with no numbers", "--- a/a\n+++ b/a\n@@\n-x\n+y\n--- a/b\n+++ b/b\n@@\n-x\n+y"],
  ]) {
    const p = engine(input(patch));
    assert.equal(p.chip, null, name);
    assert.ok(!kinds(p).includes("diff"), name);
  }
  const cut = engine(input(`${OWN_PATCH.slice(0, 200)}…`), "", R.STEP_BYTES);
  assert.deepEqual([cut.chip, kinds(cut).includes("diff")], [null, false], "its words were cut by the node");
});

// ------------------------------------------------------------------------------------------------------- workspace

test("the board read and searched: each post by its first line, its number, who and when", () => {
  const p = read("board");
  assert.deepEqual([p.subject.text, p.tally], ["releases/settlement", ["3 threads"]]);
  assert.deepEqual(labels(p.sections[0]), ["Post", "Number", "By", "Kind", "Updated"]);
  assert.deepEqual(p.sections[0].rows[0].slice(0, 4), ["Settlement rounding: ready for review", "#4182", "workhorse-2k", "handoff"], "its marks are not its words");
  const s = read("board-search");
  assert.deepEqual([s.subject, s.tally], [{ text: "load test", query: true }, ["2 posts"]]);
  const one = pill("board_read", { thread: 4186 }, { posts: [{ seq: 4186, handle: "tester-9d", body: "## Second run\n\nHeld.", labels: { kind: "result" }, at: NOW }], shape: "thread" });
  assert.deepEqual(labels(s.sections[0]), ["Post", "Number", "By", "Channel", "Kind", "Updated"]);
  assert.deepEqual(s.sections[0].rows.map((r) => r[3]), ["releases/settlement", "releases/settlement"], "a channel by its name, never the hub's id of it");
  assert.deepEqual([one.subject.text, one.tally, one.sections], ["#4186", ["tester-9d", "Kind result"], [{ kind: "words", body: "## Second run\n\nHeld." }]], "one post is read whole");
});

test("one board thread is its first post, then what was said under it", () => {
  const p = read("board-thread");
  assert.deepEqual([p.subject.text, p.tally], ["#4182", ["3 posts"]]);
  assert.deepEqual(p.sections[0].rows.map((r) => r.slice(0, 3)), [["Settlement rounding: ready for review", "#4182", "workhorse-2k"], ["Read whole. One thing: the statement's footer still rounds to two places.", "#4185", "reviewer-1j"], ["Fixed: the footer takes the scale too.", "#4188", "workhorse-2k"]]);
  // With no reply, as the hub answers one: `posts` is empty, and the post is in `root`.
  const alone = { ...A.boardThread, cursor: 4182, posts: [], root: { ...A.boardThread.root, replies: 0 } };
  const one = pill("board_read", { thread: 4182 }, alone);
  assert.deepEqual([one.subject.text, one.tally, one.sections], ["#4182", ["workhorse-2k", "Kind handoff", "Release 2.8"], [{ kind: "words", body: A.boardThread.root.body }]]);
  // Read on from its root, the hub leaves that out.
  const { root: _, ...on } = A.boardThread;
  assert.deepEqual(pill("board_read", { thread: 4182, after: 4182 }, on).tally, ["2 posts"]);
  assert.deepEqual(pill("board_read", { thread: 4182, limit: 2 }, { ...A.boardThread, more: true, remaining: 4 }).tally, ["3 shown"], "more past this page");
  assert.deepEqual(pill("board_read", { channel: "releases/settlement" }, { ...A.board, more: true }).tally, ["3 shown"]);
});

test("a table's short columns are kept on one line, as far as there is room for them", () => {
  const fits = (s) => s.cols.filter((c) => c.fit).map((c) => c.label);
  assert.deepEqual(fits(read("board-thread").sections[0]), ["Number", "By", "Kind", "Updated"], "all but what names the row");
  assert.deepEqual(fits(read("board-search").sections[0]), ["Number", "By", "Kind", "Updated"], "a channel's long name may wrap");
  const rows = (n) => pill("board_read", { channel: "a" }, { posts: [1, 2].map((seq) => ({ seq, handle: "b".repeat(n), body: "x", labels: { kind: "result" } })) }).sections[0];
  // What names a row gives its room up only to something longer than itself.
  assert.deepEqual([fits(rows(16)), fits(rows(17))], [["Number", "By", "Kind"], ["Post", "Number", "Kind"]]);
});

test("a Wiki doc is its slug, its version and its words; a search of the Wiki its docs", () => {
  const p = read("wiki");
  assert.deepEqual([p.subject, p.tally, kinds(p)], [{ text: "settlement/rounding", mono: true }, ["Version 4"], ["words"]]);
  const w = read("wiki-write");
  assert.deepEqual([w.tally, w.sections[0].rows.map((f) => f.k), w.sections[1].kind], [["Version 2"], ["Summary", "Change"], "words"]);
  const s = read("wiki-search");
  assert.deepEqual([s.tally, labels(s.sections[0])], [["2 Wiki docs"], ["Title", "Doc", "Summary"]]);
  assert.deepEqual(s.sections[0].cols.map((c) => !!c.own), [false, false, true], "what a page is about has a line of its own on a narrow pane, however short");
});

test("a task is a card: a glyph, its name and how it stands, never an id where it has a name", () => {
  assert.deepEqual(read("file").sections[0], { kind: "card", title: "Run the settlement load test again", glyph: "i-play", hue: "go", state: "In progress" });
  assert.deepEqual(read("file").facts, [{ k: "Held by", v: "Agent" }]);
  const merged = structuredClone(A.filed);
  merged.output.how = "merged";
  assert.equal(pill("item_file", { title: "T", body: "b" }, merged).sections[0].state, "Added to an existing task");
  assert.equal(pill("outcome_propose", { title: "T", statement: "s" }, A.raised).sections[0].state, "Waiting for approval");
  const claim = read("claim");
  assert.deepEqual([claim.sections[0].title, claim.sections[0].id.slice(0, 4)], ["", "itm_"], "its name is not in the call: which it was is under how it stands");
  assert.deepEqual([claim.sections[0].state, claim.facts], ["In progress", [{ k: "For", v: "4 h" }]]);
  const close = read("close");
  assert.deepEqual([close.sections[0].state, close.sections[1].rows.map((f) => f.v)], ["Closed", ["Second run held 2,000,000 fills", "9b27f10"]]);
  assert.equal(pill("item_hold", { item: "itm_1", holder: { kind: "outside", who: "The bank" } }, A.done).sections[0].state, "Held by The bank");
  // As the tools take it in a word: whom, never by an id.
  const held = (holder) => pill("item_hold", { item: "itm_1", holder }, A.done).sections[0];
  for (const [holder, said] of [["rol_01MB4ZC7R9XG5T2M0C8V4H7KRA", "Agent"], ["agent", "Agent"], ["mem_01MB4ZC7R9XG5T2M0C8V4H7KMA", "Member"], ["none", "No one"], ["outside:The bank", "The bank"], ["outside: Bank: retail", "Bank: retail"], ["system:ci", "ci"], [{ kind: "agent", role: null }, "Agent"], [{ kind: "none" }, "No one"]]) {
    assert.equal(held(holder).state, `Held by ${said}`, JSON.stringify(holder));
    assert.deepEqual(pill("item_file", { title: "T", holder }, A.filed).facts, [{ k: "Held by", v: said }], JSON.stringify(holder));
  }
  const until = new Date(2027, 0, 3, 9, 30).getTime();
  for (const holder of [`time:${until}`, { kind: "time", until }]) assert.match(held(holder).state, /^Held by No one until 3 Jan.*09:30$/);
  for (const holder of ["time:99999999999999999999", "time:1e300", "time:-5", "time:Infinity", { kind: "time", until: 8.7e15 }, { kind: "time", until: null }]) {
    assert.equal(held(holder), undefined, `${JSON.stringify(holder)}: no time`);
    assert.doesNotMatch(JSON.stringify(pill("item_file", { title: "T", holder }, A.filed)), /NaN|undefined|Invalid/);
  }
  for (const holder of ["time:soon", "somebody", "rol", "", 7, { kind: "constructor" }]) assert.equal(held(holder), undefined, `${JSON.stringify(holder)}: nobody the hub knows`);
  assert.equal(read("hold").sections[0].state, "Held by Agent");
  const refused = pill("item_file", { title: "T", body: "b" }, "a task needs an outcome", { state: "failed" });
  assert.deepEqual([refused.subject.text, refused.sections.some((s) => s.kind === "card")], ["T", false], "one that failed stands nowhere");
});

test("a message is a bubble, a document one is read as one; an ask its question and its options", () => {
  const p = read("send");
  assert.deepEqual([p.sections[0].kind, p.sections[0].said, p.tally], ["bubble", "sent", ["2 waiting"]]);
  assert.equal(pill("thread_send", { thread: "thr_1", text: "x ".repeat(400) }, A.queued).sections[0].kind, "words");
  assert.equal(pill("thread_ask_peer", { thread: "thr_1", text: "Q?", blocking: true }, A.asked).facts[1].v, "Waits for the answer");
  assert.equal(pill("thread_ask_peer", { thread: "thr_1", text: "Q?", blocking: true }, "").facts[1].v, "Waits for the answer", "nothing back yet");
  const got = read("peer-answered");
  assert.deepEqual([got.tally, kinds(got), got.sections[1].body], [["Answered"], ["bubble", "words"], A.answered.answer]);
  assert.deepEqual(got.facts.map((f) => f.k), ["Thread"], "it waits no more");
  // A `wait` with no word of `blocking` waits all the same, as the hub reads it: the answer that came back is this call's.
  const waited = pill("thread_ask_peer", { thread: "thr_1", text: "Q?", wait: 600 }, A.answered);
  assert.deepEqual([waited.tally, kinds(waited), waited.sections[1].body], [["Answered"], ["bubble", "words"], A.answered.answer]);
  assert.equal(pill("thread_ask_peer", { thread: "thr_1", text: "Q?", wait: 600 }, "").facts[1].v, "Waits for the answer");
  for (const more of [{ wait: 0 }, { wait: 600, blocking: false }, {}]) assert.equal(pill("thread_ask_peer", { thread: "thr_1", text: "Q?", ...more }, "").facts.length, 1, JSON.stringify(more));
  assert.deepEqual(pill("thread_ask_peer", { thread: "thr_1", text: "Q?", blocking: true }, { ...A.answered, by: "Ledger: keep the residue" }).tally, ["Answered", "Ledger: keep the residue"]);
  const { answer: _, ...rest } = A.answered;
  const ended = (more) => pill("thread_ask_peer", { thread: "thr_1", text: "Q?", blocking: true }, { ...rest, ...more });
  const no = ended({ status: "unanswered", why: "its turn ended with no answer" });
  assert.deepEqual([no.tally, no.sections[1]], [["Not answered"], { kind: "facts", rows: [{ k: "Why", v: "its turn ended with no answer" }] }]);
  assert.deepEqual([ended({ status: "waited", why: "no answer yet" }).tally, kinds(ended({ status: "waited", why: "no answer yet" }))], [["No answer yet"], ["bubble"]]);
  const still = ended({ status: "waiting", until: null, left_ms: null, peer_state: "running", why: "your turn still waits for it: ask the same again" });
  assert.deepEqual([still.tally, kinds(still), still.facts.length], [["Still waiting"], ["bubble"], 1], "what it tells the agent to do is Raw's");
  assert.deepEqual(ended({ status: "constructor" }).facts[1].v, "Waits for the answer");
  const a = read("ask");
  assert.deepEqual([a.subject.text, a.tally, kinds(a)], ["Merge before the last load test?", ["Open"], ["words", "words", "table"]]);
  assert.deepEqual(a.sections[2].rows, [["Once it has run", "yes", "The merge waits 40 minutes."], ["Now", "no", "A lost residue would be found after the merge."]]);
});

test("Memory and the record: what a person calls each thing; the whole number only where the hub says it", () => {
  const m = read("recall");
  assert.deepEqual(m.tally, ["5 shown"], "it says it left some out");
  assert.deepEqual(m.sections[0].rows.map((r) => r.slice(0, 2)), [["Settlement rounding", "Wiki"], ["Round half to even from Thursday?", "Ask"], ["Ledger: keep the residue", "Thread"], ["Settlement rounding: ready for review", "Board"], ["…the residue is lost when a fill settles twice…", "Message"]]);
  const j = read("jobs");
  assert.deepEqual(j.tally, ["3 of 41"]);
  assert.deepEqual(j.sections[0].rows.map((r) => r.slice(0, 2)), [["cargo run --release -p loadtest -- --scenario settlement", "Running"], ["cargo test -p ledger", "Done"], ["cargo test -p settlement --features strict", "Failed"]]);
  for (const block of ["jobs", "recall", "board", "wiki-search"]) assert.doesNotMatch(JSON.stringify(read(block).sections), /(?:job|thr|ask|prj|out|sbx|bch|wk)_[0-9A-Z]{26}/, `${block}: no id is drawn`);
});

test("a job says where it ran and how it ended, one still running that it is", () => {
  const ran = read("job-ran");
  assert.deepEqual([ran.facts[0], ran.tally, ran.status], [{ v: "Exit 3" }, ["On Proxmox Heavy 2"], undefined], "the last machine it was on");
  assert.match(ran.sections[0].output, /one residue lost/);
  assert.equal(pill("job_start", { command: "x" }, { ...A.jobRan, exit_code: 0, state: "done" }).status, "exit 0");
  const started = pill("job_start", { command: "x", sandbox: { size: "medium" } }, { output: { kind: "created", row: { id: "job_1", kind: "job" } }, revision: 1 });
  assert.deepEqual([started.status, started.sections[0].output], ["started", ""]);
  const out = read("job-output");
  assert.deepEqual([out.tally, out.status, out.facts], [["Running", "Earlier output left out"], undefined, []]);
  assert.match(out.sections[0].output, /1200000[\s\S]*no residue lost/);
});

test("an answer of the hub's cut inside itself is its words, and nothing in it is counted", () => {
  for (const block of ["board", "board-search", "wiki", "wiki-search", "recall", "jobs", "job-output", "grep-node", "find", "list"]) {
    const s = steps.find((x) => x.block === block);
    const p = R.present({ state: "done" }, { input: s.detail.input, output: s.detail.output.slice(0, 200) });
    assert.deepEqual([p.chip, p.tally?.length ?? 0, kinds(p)], [null, 0, ["text"]], block);
  }
});

// ------------------------------------------------------------------------------------------------------------- web

test("a page read says the host it opens, its title and its words", () => {
  const p = read("fetch");
  assert.deepEqual(p.subject, { text: "docs.rs/rust_decimal/latest/rust_decimal/prelude/enum.RoundingStrategy.html", href: "https://docs.rs/rust_decimal/latest/rust_decimal/prelude/enum.RoundingStrategy.html" });
  assert.match(p.sections[0].body, /^# RoundingStrategy in rust_decimal - Rust\n\nThe strategies/);
  assert.equal(p.sections[0].web, "https://docs.rs/rust_decimal/latest/rust_decimal/prelude/enum.RoundingStrategy.html", "its links are read from it");
  const two = R.present({ state: "done" }, { input: { kind: "mcp", server: "exa", tool: "web_fetch_exa", input: { urls: ["https://a.example/1", "https://b.example/2", "https://c.example/3"] } }, output: "# One\nURL: https://a.example/1\n\nFirst.\n\n# Two\nURL: https://b.example/2\nPublished Date: 2026-01-02\n\nSecond." });
  assert.deepEqual([two.subject.text, two.tally, two.sections[0].rows.map((r) => r.host)], ["3 pages", ["2 of 3"], ["a.example", "b.example"]]);
});

test("an address is never what it is not", () => {
  const at = (url) => engine({ kind: "webFetch", url }, "words").subject;
  assert.deepEqual(at("https://github.com@evil.example/x"), { text: "evil.example/x" }, "a name before the host is no host, and no link");
  assert.deepEqual(at("https://user:hunter2@a.example/"), { text: "a.example" });
  assert.deepEqual(at("https://a.example/cb?token=s3cret#k"), { text: "a.example/cb", href: "https://a.example/cb?token=s3cret#k" }, "what follows a ? is not said");
  assert.deepEqual(at("http://a.example/x"), { text: "a.example/x" });
  assert.equal(at("javascript:alert(1)"), null);
  assert.equal(engine({ kind: "webFetch", url: "https://a.example", prompt: "What changed?" }, "Nothing").facts[0].v, "What changed?");
});

test("a page's link is another page, never a file or the app's own", () => {
  const at = "https://docs.example.com/guide/start?v=2#top";
  for (const [link, to] of [
    ["/docs/install", "https://docs.example.com/docs/install"], ["next", "https://docs.example.com/guide/next"], ["../a?b=1", "https://docs.example.com/a?b=1"], ["//cdn.example.com/x", "https://cdn.example.com/x"],
    ["#options", "https://docs.example.com/guide/start?v=2#options"], ["https://a.example/b", "https://a.example/b"], ["http://a.example/b", "http://a.example/b"], ["mailto:a@b.example", "mailto:a@b.example"],
    // What opens a file or a screen elsewhere is a page of the site's, or nothing.
    ["~/.ssh/id_ed25519", "https://docs.example.com/guide/~/.ssh/id_ed25519"], [`#/files/${OTHER_NODE}//etc/hosts`, `https://docs.example.com/guide/start?v=2#/files/${OTHER_NODE}//etc/hosts`], ["#pill-file:%2Fetc%2Fhosts", "https://docs.example.com/guide/start?v=2#pill-file:%2Fetc%2Fhosts"], ["#pill-ref:thread/x", "https://docs.example.com/guide/start?v=2#pill-ref:thread/x"],
    ["file:///etc/hosts", null], [" FILE:/etc/hosts", null], ["f\nile:///etc/hosts", null], [`pill-file://${OTHER_NODE}/etc/hosts`, null], ["pill-file:////etc/hosts", null], ["C:\\Users\\a", null], ["c:/a", null],
    ["javascript:alert(1)", null], ["java\tscript:alert(1)", null], ["data:text/html,x", null], ["blob:https://a.example/x", null], ["pill://x", null], ["https://docs.example.com@evil.example/", null], ["https://a:b@evil.example/", null], ["", null], ["https://", null],
  ]) assert.equal(L.webHref(link, at), to, link);
  // Where the page is not known, or is no page, only a whole address leads anywhere.
  for (const base of ["", "file:///srv/a.html", "javascript:1", "nonsense"]) {
    for (const link of ["/docs/install", "next", "#options", "~/.ssh/id_ed25519", "file:///etc/hosts", "//cdn.example.com/x"]) assert.equal(L.webHref(link, base), null, `${link} from ${base}`);
    assert.equal(L.webHref("https://a.example/", base), "https://a.example/");
  }
  assert.equal(L.webHref("/x", "https://me:hunter2@a.example/y"), "https://a.example/x", "never a page's password");
});

test("every word of the web's says so, in whatever shape it came", () => {
  const webs = (p) => p.sections.filter((s) => s.kind === "words").map((s) => s.web);
  const url = "https://a.example/b";
  assert.deepEqual(webs(read("fetch-links")), ["https://docs.example.com/guide/start"]);
  assert.deepEqual(webs(engine({ kind: "webFetch", url }, "See [this](/c).")), [url], "a harness's own words of a page");
  assert.deepEqual(webs(engine({ kind: "webFetch", url: "ftp://a.example" }, "x")), [""]);
  const md = "# A page\n\n- [Install](/docs/install)\n- **more**\n\n## Then\n\nWords.";
  const odd = engine({ kind: "webFetch", url }, JSON.stringify({ status: 200, markdown: md }));
  assert.deepEqual([odd.subject.text, webs(odd).every((w) => w === url)], ["a.example/b", true]);
  const list = engine({ kind: "webSearch", query: "q" }, md);
  assert.deepEqual([list.subject.text, kinds(list), webs(list)], ["q", ["words"], [""]], "a search that answers in words");
  assert.deepEqual(webs(read("ask-web")), [""]);
  assert.deepEqual(webs(read("wiki")), [undefined], "what Pill itself keeps is read as it was");
  // Sent on to another page, its links are that one's.
  assert.deepEqual(webs(R.present({ state: "done" }, { input: { kind: "mcp", server: "exa", tool: "web_fetch_exa", input: { urls: [url] } }, output: "# T\nURL: https://c.example/d\n\nW." })), ["https://c.example/d"]);
});

test("in Chinese no drawer names a thing of the app's own in English", async () => {
  const { load } = await import("./appearance-lib.mjs");
  const { inLocale } = await import("./i18n-switch.mjs");
  const own = await load("thread/actionUi/registry.ts");
  const at = (tool, input, output) => own.present({ state: "done" }, { input: { kind: "mcp", server: "pill", tool, input }, output: JSON.stringify(output) });
  const COLLECTIONS = ["projects", "outcomes", "items", "asks", "roles", "playbooks", "rules", "routines", "channels", "contacts", "devices", "members", "places", "pages", "notices", "nodes", "models", "harnesses", "connections", "resources", "wakes", "threads", "skills", "decisions", "integration_connections", "workspace", "health", "sources", "plugins", "jobs", "runs", "queue_entries", "snippets"];
  const FOUND = ["memories", "wiki", "asks", "outcomes", "rules", "roles", "pages", "threads", "board", "transcripts", "sessions", "outward"];
  for (const locale of ["zh-CN", "zh-TW"]) {
    const said = await inLocale(locale, () => [
      ...at("board_read", { channel: "a", by: ["b"], labels: ["c"], mentions: "d", text: "e" }, {}).facts.map((f) => f.k),
      ...at("board_search", { query: "a", in: "b" }, {}).facts.map((f) => f.k),
      ...at("wiki_search", { query: "a", prefix: "b" }, {}).facts.map((f) => f.k),
      ...at("recall_search", { query: "a", project: "b", after: "1", before: "2" }, {}).facts.map((f) => f.k),
      ...at("record_rows", { collection: "jobs", state: "failed", limit: 3 }, {}).facts.flatMap((f) => [f.k, ...(f.v === "3" ? [] : [f.v])]),
      ...COLLECTIONS.map((collection) => at("record_rows", { collection }, {}).subject.text),
      ...at("recall_search", { query: "a" }, Object.fromEntries(FOUND.map((k) => [k, [{ title: "x" }]]))).sections[0].rows.map((r) => r[1]),
      ...["awaiting_approval", "active", "paused", "archived", "warm", "asleep", "parked", "on", "off", "test"].map((state) => at("record_rows", { collection: "jobs" }, { rows: [{ title: "x", state }] }).sections[0].rows[0][1]),
      ...["all", "on", "parked", ["open", "later"]].map((state) => at("record_rows", { collection: "asks", state }, {}).facts[0].v),
      ...at("board_read", { thread: 1 }, { root: { seq: 1, body: "x", labels: { kind: "x" } }, posts: [] }).tally,
      ...["answered", "unanswered", "waited", "waiting"].flatMap((status) => at("thread_ask_peer", { thread: "t", text: "x", blocking: true }, { output: {}, status }).tally),
      at("item_hold", { item: "i", holder: "none" }, { output: {} }).sections[0].state,
      at("item_hold", { item: "i", holder: "time:1900000000000" }, { output: {} }).sections[0].state,
    ]);
    assert.equal(said.length, 78, "none left unsaid");
    assert.deepEqual(said.filter((w) => !/\p{Script=Han}/u.test(w) || /[a-z]{3}/i.test(w.replace(/Wiki|MCP/g, ""))), [], locale);
  }
});

test("an answer is its words, then the pages it cites by their own numbers", () => {
  const p = read("ask-web");
  assert.deepEqual([p.subject, p.tally, kinds(p)], [{ text: "What is banker's rounding?", query: true }, ["3 sources"], ["words", "results"]]);
  assert.doesNotMatch(p.sections[0].body, /Citations:/);
  assert.deepEqual(p.sections[1].rows[0], { title: "wiki/bankers'_rounding", host: "en.wiktionary.org", href: "https://en.wiktionary.org/wiki/bankers'_rounding" });
  assert.equal(W.readAnswer("A.[2]\n\nCitations:\n[2] https://a.example/").cited, null, "a list out of order would send [2] to the first");
  assert.equal(W.readAnswer("A.\n\nCitations:\n[1] https://evil@a.example/x").cited[0].href, "");
  const boxed = R.present({ state: "done" }, { input: { kind: "mcp", server: "perplexity", tool: "perplexity_ask", input: { messages: [{ role: "user", content: "Q" }] } }, output: JSON.stringify({ response: "A.[1]\n\nCitations:\n[1] https://a.example/b" }) });
  assert.deepEqual([boxed.sections[0].body, boxed.tally], ["A.[1]", ["1 source"]]);
  const cut = R.present({ state: "done" }, { input: { kind: "mcp", server: "perplexity", tool: "perplexity_ask", input: { messages: [{ role: "user", content: "Q" }] } }, output: "A.[1]\n\nCitations:\n[1] https://a.example/b\n… [truncated]" });
  assert.equal(cut.tally, undefined);
});

test("Perplexity's list of pages is read as any search's, and its chip is the node's", () => {
  const p = read("search-web");
  assert.deepEqual([p.chip, p.tally], [null, ["2 results"]]);
  assert.deepEqual(p.sections[0].rows.map((r) => [r.title, r.host]), [["Floating-point arithmetic - Wikipedia", "en.wikipedia.org"], ["Round to nearest, ties to even", "algorithm.tamnd.com"]]);
  assert.equal(p.sections[0].rows[0].at, Date.parse("2001-11-11"));
  assert.match(p.sections[0].rows[0].snippet, /^Since the introduction of IEEE 754, the default method \(round to nearest, ties to even\)/, "its words, less their marks and the heading over them");
  assert.deepEqual(p.sections[0].rows[1].snippet, "Also called banker's rounding.", "never its title again");
  const [exa] = W.readResults("Title: Rounding\nURL: https://a.example/\nText: Rounding half to even has no bias: see [the **proof**](https://b.example) and `f()`.");
  assert.equal(exa.snippet, "Rounding half to even has no bias: see the proof and f().", "words that only start as its title does are its own");
  const boxed = W.readResults(JSON.stringify({ results: SEARCHED }));
  assert.equal(boxed.length, 2);
});

// ------------------------------------------------------------------------------------------------- hostile, and Find

test("a key every object has is no answer", () => {
  for (const name of ["constructor", "__proto__", "toString", "hasOwnProperty"]) {
    assert.doesNotThrow(() => pill(name, { query: "x" }, { a: 1 }), name);
    assert.doesNotThrow(() => pill("record_rows", { collection: name }, { rows: [{ title: "a", state: name, kind: name }] }), name);
    assert.equal(pill("record_rows", { collection: "jobs" }, { rows: [{ title: "a", state: "toString" }] }).sections[0].rows[0][1], "To string");
    assert.deepEqual(pill("ask_raise", { title: "T", parts: [] }, { output: { ask: { state: name } } }).tally, [], name);
  }
});

test("no answer holds the page: each is read in a time that grows with its length alone", () => {
  const n = 200_000;
  const near = 30_000;
  const cases = {
    "a file of one line": [{ kind: "readFile", path: "a" }, " ".repeat(n)],
    "a file of numbers": [{ kind: "readFile", path: "a" }, `${"     1\t".repeat(near)}`],
    "a file of short lines": [{ kind: "readFile", path: "a.rs" }, "a\n".repeat(n / 2)],
    "paths": [{ kind: "glob", pattern: "*" }, "a/b\n".repeat(n / 4)],
    "one long path": [{ kind: "glob", pattern: "*" }, "/".repeat(n)],
    "brackets": [{ kind: "glob", pattern: "*" }, "(".repeat(n)],
    "matches": [{ kind: "search", pattern: "a" }, `${"a".repeat(near)}\n`.repeat(6)],
    "colons": [{ kind: "search", pattern: "a" }, ":1".repeat(n / 2)],
    "a page": [{ kind: "webFetch", url: "https://a.example" }, "# a\nURL: \n".repeat(n / 10)],
    "a page of marks": [{ kind: "webFetch", url: "https://a.example" }, "[".repeat(n)],
  };
  const mcp = (server, tool, input) => ({ kind: "mcp", server, tool, input });
  const q = { messages: [{ role: "user", content: "q" }] };
  cases["citations"] = [mcp("perplexity", "perplexity_ask", q), "\nCitations:\n".repeat(n / 12)];
  cases["cited"] = [mcp("perplexity", "perplexity_ask", q), `a\nCitations:\n${"[1] ".repeat(n / 4)}`];
  cases["a list of pages"] = [mcp("perplexity", "perplexity_search", { query: "q" }), `Found 2 search results:\n${"1. **a**\n   URL: https://a.example/\n".repeat(4000)}`];
  cases["stars"] = [mcp("perplexity", "perplexity_search", { query: "q" }), `Found 2 search results:\n1. **${"*".repeat(n)}`];
  cases["a post"] = [mcp("pill", "board_read", { channel: "a" }), JSON.stringify({ posts: [{ seq: 1, body: "[".repeat(n) }, { seq: 2, body: "[a](".repeat(n / 4) }] })];
  cases["snippets"] = [mcp("pill", "recall_search", { query: "a" }), JSON.stringify({ threads: Array.from({ length: 400 }, () => ({ snippet: "[a".repeat(1000) })) })];
  cases["job lines"] = [mcp("pill", "job_output", { job: "j" }), JSON.stringify({ command: "x", state: "running", chunks: [{ text: "sandbox: on ".repeat(n / 12) }, { text: `sandbox: on ${"(".repeat(n)}` }] })];
  cases["a patch"] = [{ kind: "applyPatch", paths: ["a", "b"], patch: `*** Begin Patch\n${"*** Update File: a\n@@\n-a\n+b\n".repeat(200)}` }, ""];
  cases["a patch of heads"] = [{ kind: "applyPatch", paths: ["a", "b"], patch: "--- a/a\n+++ b/a\n".repeat(n / 16) }, ""];
  cases["a patch of spaces"] = [{ kind: "applyPatch", paths: ["a", "b"], patch: `*** Update File:${" ".repeat(n)}` }, ""];
  const slow = [];
  for (const [name, [input, output]] of Object.entries(cases)) {
    // One that ran away is as slow each time; a busy box is slow once. So the best of three.
    let ms = Infinity;
    for (let go = 0; go < 3 && ms > 400; go++) {
      const from = process.cpuUsage();
      engine(input, output);
      const { user, system } = process.cpuUsage(from);
      ms = Math.min(ms, (user + system) / 1000);
    }
    if (ms > 400) slow.push(`${name}: ${Math.round(ms)} ms`);
  }
  assert.deepEqual(slow, []);
});

test("Find knows what these drawers show as they open", () => {
  const shows = (block, words) => S.shows(read(block), "", false, words);
  assert.ok(shows("glob", "residue.rs") && shows("file", "In progress") && shows("patch", "Moved from docs/rounding.md"));
  assert.ok(!shows("patch", "debug_assert"), "a change's lines are Raw's to show");
});
