// One turn of the tools every turn uses, opened to their native drawers (src/thread/actionUi, parsers coding, workspace
// and web): files read, listed and searched here and on another machine, a patch of several files, the board, the Wiki,
// tasks, messages, an ask, Memory, the record, jobs, and pages of the web. What each answers with is shaped as the hub,
// the engine or the service answers (copied from real calls on 2026-12-31, their keys and order kept); who and what is
// in them is made up.

/** The words in the message that ask for this turn. */
export const NATIVE_CORE_ASK = "hand the settlement work over";
/** The turn's last words: it is all told once these are in. */
export const NATIVE_CORE_END = "Handed over. The load test's last run is on the task.";
/** Another machine than the thread's, as the hub's file tools name one: told on the demo, its Home server. */
export const OTHER_NODE = "nod_01MB4ZC7R9XG5T2M0C8V4H7KQW";

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const PROJECT = "prj_01MB4ZC7R9XG5T2M0C8V4H7KPA";
const THREAD = "thr_01MB4ZC7R9XG5T2M0C8V4H7KTA";
const PEER = "thr_01MB4ZC7R9XG5T2M0C8V4H7KTB";
const ITEM = "itm_01MB4ZC7R9XG5T2M0C8V4H7K1A";
const OUTCOME = "out_01MB4ZC7R9XG5T2M0C8V4H7K0A";
const JOB = "job_01MB4ZC7R9XG5T2M0C8V4H7KJA";

export const SOURCE = [
  "use rust_decimal::Decimal;",
  "use rust_decimal::RoundingStrategy::MidpointNearestEven;",
  "",
  "/// An amount in the quote asset's own scale, half to even: what a partial fill leaves over is the ledger's to keep, never this function's to drop.",
  "pub fn settle(amount: Decimal, scale: u32) -> Decimal {",
  "    amount.round_dp_with_strategy(scale, MidpointNearestEven)",
  "}",
  "",
  "impl Entry {",
  "    pub fn from_fill(fill: &Fill) -> Result<Self, SettleError> {",
  "        let gross = fill.price.checked_mul(fill.quantity).ok_or(SettleError::Overflow)?;",
  "        let amount = settle(gross, fill.quote.scale);",
  "        Ok(Self { amount, residue: gross - amount })",
  "    }",
  "}",
];
/** Lines as the hub numbers them, and as `cat -n` does. */
const numbered = (lines, from) => lines.map((l, i) => `${String(from + i).padStart(6)}\t${l}\n`).join("");

/** A change of four files: one changed, one new, one moved, one gone. */
export const PATCH = `diff --git a/crates/ledger/src/entry.rs b/crates/ledger/src/entry.rs
index 41c0d9e..9b27f10 100644
--- a/crates/ledger/src/entry.rs
+++ b/crates/ledger/src/entry.rs
@@ -84,6 +84,7 @@ impl Entry {
     pub fn new(amount: Decimal, residue: Decimal) -> Self {
-        // The residue is dropped here.
-        Self { amount, residue: Decimal::ZERO }
+        // What a partial fill leaves stays on its entry, so the day's entries add up to the day's fills.
+        debug_assert!(residue.abs() < Decimal::ONE);
+        Self { amount, residue }
     }
\x20
     pub fn total(&self) -> Decimal {
diff --git a/crates/ledger/tests/residue.rs b/crates/ledger/tests/residue.rs
new file mode 100644
index 0000000..c1f3a77
--- /dev/null
+++ b/crates/ledger/tests/residue.rs
@@ -0,0 +1,6 @@
+use ledger::Entry;
+
+#[test]
+fn residue_is_kept() {
+    assert_eq!(Entry::new(dec!(1), dec!(0.004)).total(), dec!(1.004));
+}
diff --git a/docs/rounding.md b/docs/settlement/rounding.md
similarity index 100%
rename from docs/rounding.md
rename to docs/settlement/rounding.md
diff --git a/crates/ledger/src/legacy.rs b/crates/ledger/src/legacy.rs
deleted file mode 100644
index 7d1e0aa..0000000
--- a/crates/ledger/src/legacy.rs
+++ /dev/null
@@ -1,3 +0,0 @@
-pub fn cut_to_cents(amount: Decimal) -> Decimal {
-    amount.trunc_with_scale(2)
-}
`;

/** The same kind of change in `apply_patch`'s own form, whose hunks say no line of the file. */
export const OWN_PATCH = `*** Begin Patch
*** Update File: crates/api/src/statement.rs
@@ impl Statement {
     fn line(&self, row: &Row) -> Line {
-        Line { amount: settle(row.amount) }
+        Line { amount: settle(row.amount, row.quote.scale) }
     }
@@ fn footer
-    total.round_dp(2)
+    total.normalize()
*** Add File: crates/api/tests/statement.rs
+#[test]
+fn a_statement_keeps_the_scale() {}
*** Delete File: crates/api/src/cents.rs
*** End Patch`;

const GLOBBED = ["crates/ledger/tests/residue.rs", "crates/ledger/tests/entry.rs", "crates/settlement/tests/rounding.rs"];

const WIKI = `# Settlement rounding

How an amount is rounded when a fill settles, and who keeps what is left.

## Rules

1. A settled amount has its **quote asset's own scale**, never two places.
2. A half goes to the even neighbour (\`MidpointNearestEven\`).
3. What a partial fill leaves is the ledger entry's \`residue\`.

| Pair | Scale |
|---|---|
| BTC-USD | 2 |
| ETH-BTC | 8 |

The code is in [rounding.rs](crates/settlement/src/rounding.rs).`;

/** A file whose name has no ending: no line of the thread's can name it as a file. */
const MAKEFILE = [".PHONY: loadtest", "loadtest:", "\tcargo run --release -p loadtest -- --scenario settlement"];

const HANDOVER = `## Settlement rounding: handover

- **Done:** \`settle()\` takes the scale, the ledger keeps the residue
- **Left:** the load test's last run, then the merge
- **Ask first:** changing any issued statement`;

const PAGE = `# RoundingStrategy in rust_decimal - Rust
URL: https://docs.rs/rust_decimal/latest/rust_decimal/prelude/enum.RoundingStrategy.html

The strategies for rounding a \`Decimal\`.

## Variants

- **MidpointNearestEven**: when a number is halfway between two others, it is rounded toward the nearest even number. Also known as "Bankers Rounding".
- **MidpointAwayFromZero**: when a number is halfway between two others, it is rounded toward the nearest number that is away from zero.
- **ToZero**: always rounded toward zero.`;

/** A page whose links would each open something of the member's own, were they read as an agent's are. */
export const LINKED = `# Install
URL: https://docs.example.com/guide/start

- [Install](/docs/install), then [the next page](next) and [its options](#options)
- [Release notes](file:///etc/hosts) and [the key](~/.ssh/id_ed25519)
- [The binary](pill-file://${OTHER_NODE}/srv/settlement/README.md) and [its source](#pill-file:%2Fsrv%2Fsettlement%2FREADME.md)
- [Settings](#/files/${OTHER_NODE}//srv/settlement/README.md) and [run](javascript:alert(1))
- [Sign in](https://docs.example.com@evil.example/) or [write to us](mailto:help@docs.example.com)`;

const ANSWER = `Banker's rounding ("round half to even") rounds an exact midpoint to the nearest value whose last digit is even: 2.5 to 2 and 3.5 to 4.[1] It is the default of IEEE 754.[2]

Citations:
[1] https://en.wiktionary.org/wiki/bankers'_rounding
[2] https://en.wikipedia.org/wiki/IEEE_754
[3] https://planetmath.org/Rounding
`;

export const SEARCHED = `Found 2 search results:

1. **Floating-point arithmetic - Wikipedia**
   URL: https://en.wikipedia.org/wiki/Floating-point_arithmetic
   ### Rounding modes
Since the introduction of IEEE 754, the default method (*round to nearest, ties to even*) is more commonly used.
...
   Date: 2001-11-11
   Last updated: 2026-12-25

2. **Round to nearest, ties to even**
   URL: https://algorithm.tamnd.com/round-to-nearest-even/
   # Round to nearest, ties to even
Also called banker's rounding.
   Last updated: 2026-12-06

`;

/** The answers, each as its own tool gives it. */
export const answers = (now, node = OTHER_NODE) => ({
  readNode: { node, piece: { end_line: 24, error: null, id: "files-1a2c90e9f05.8c44000044656add.1-29226", length: 611, offset: 271, path: "/srv/settlement/src/rounding.rs", size: 4180, start_line: 10, text: numbered(SOURCE, 10), total_lines: 97, truncated: false } },
  readMake: { node, piece: { end_line: 3, error: null, id: "files-1a2c90e9f05.8c44000044656add.1-29230", length: 84, offset: 0, path: "/srv/settlement/Makefile", size: 84, start_line: 1, text: numbered(MAKEFILE, 1), total_lines: 3, truncated: false } },
  find: {
    hits: [
      ["rounding.rs", "file", "/srv/settlement/src"], ["rounding.md", "file", "/srv/settlement/docs"], ["rounding", "folder", "/srv/settlement/fixtures"],
    ].map(([name, kind, parent], i) => ({ kind, modified: now - (i + 1) * DAY, name, name_matches: [0, 1, 2], parent, path: `${parent}/${name}`, path_matches: [parent.length + 1], score: 9000 - i * 400, size: 4180, thread_id: null, via: "index", volume_id: "vol:home" })),
    indexed_at: now - HOUR, indexed_files: 29387, indexing: false, ms: 0, node, path_jump: null, query: "rounding", total_matched: 11, truncated: true, volumes_indexed: ["vol:home"],
  },
  list: {
    node,
    page: { after: null, entries: [["fixtures", "folder"], ["src", "folder"], ["Cargo.toml", "file"], ["README.md", "file"]].map(([name, kind]) => ({ hidden: false, kind, modified: now - DAY, name, size: kind === "file" ? 1142 : 0 })), error: null, id: "files-1a2c90e9f05.8c44000044656add.1-29224", path: "/srv/settlement" },
  },
  grep: {
    files_searched: 12,
    matches: [
      { column: 8, line: 14, path: "rounding.rs", text: "pub fn settle(amount: Decimal, scale: u32) -> Decimal {" },
      { column: 22, context_after: ["        Ok(Self { amount, residue: gross - amount })"], context_before: [], line: 21, path: "rounding.rs", text: "        let amount = settle(gross, fill.quote.scale);" },
      { column: 15, line: 41, path: "batch.rs", text: "    let net = settle(gross - fees, scale);" },
    ],
    ms: 15, node, path: "/srv/settlement/src", timed_out: false, total_matches: 3, truncated: false,
  },
  board: {
    channel: { archived: false, at: now - 30 * DAY, by: { kind: "thread", thread: THREAD }, created_rev: 14051, id: "bch_01MB4ZC7R9XG5T2M0C8V4H7KBA", last_at: now - 5 * MIN, last_seq: 4190, messages: 640, name: "settlement", path: "releases/settlement", project: PROJECT, rev: 13626178, threads: 61, topic: "The settlement release." },
    cursor: 4190, head: 4190, more: false, next: [], posts: [], project: PROJECT, rev: 13626456, shape: "threads",
    threads: [
      ["**Settlement rounding: ready for review**\n\n- `settle()` takes the quote asset's scale", "workhorse-2k", "handoff", 4182, 40 * MIN, 2],
      ["## Load test: second run\n\nHeld 2,000,000 fills with no residue lost.", "tester-9d", "result", 4186, 25 * MIN, 0],
      ["Statements issued before Thursday stay as they are", "hive-07", "decision", 4190, 5 * MIN, 1],
    ].map(([body, handle, kind, seq, ago, replies]) => ({ replies, root: { at: now - ago, body, body_bytes: body.length, handle, kind: "post", labels: { kind, release: "2.8" }, path: "releases/settlement", replies, seq } })),
    view: "brief",
  },
  // One thread by its number: its first post in `root`, what was said under it in `posts`.
  boardThread: {
    channel: { archived: false, at: now - 30 * DAY, by: { kind: "thread", thread: THREAD }, created_rev: 14051, id: "bch_01MB4ZC7R9XG5T2M0C8V4H7KBA", last_at: now - 5 * MIN, last_seq: 4190, messages: 640, name: "settlement", path: "releases/settlement", project: PROJECT, rev: 13664427, threads: 61, topic: "The settlement release." },
    cursor: 4188, head: 4190, more: false, next: ["pill board read 4182 --after 4188 --wait 10m"],
    posts: [
      [4185, "reviewer-1j", "Read whole. **One thing:** the statement's footer still rounds to two places.", "review", 32 * MIN],
      [4188, "workhorse-2k", "Fixed: the footer takes the scale too.", "handoff", 12 * MIN],
    ].map(([seq, handle, body, kind, ago]) => ({ at: now - ago, body, handle, id: `bpo_01MB4ZC7R9XG5T2M0C8V4H${seq}`, kind: "post", labels: { kind, release: "2.8" }, parent: "bpo_01MB4ZC7R9XG5T2M0C8V4H4182", path: "releases/settlement", replies: 0, root_seq: 4182, seq })),
    project: PROJECT, rev: 13664938,
    root: { at: now - 40 * MIN, body: "**Settlement rounding: ready for review**\n\n- `settle()` takes the quote asset's scale", handle: "workhorse-2k", id: "bpo_01MB4ZC7R9XG5T2M0C8V4H4182", kind: "post", labels: { kind: "handoff", release: "2.8" }, last_reply_at: now - 12 * MIN, last_reply_seq: 4188, path: "releases/settlement", replies: 2, seq: 4182 },
    shape: "thread", view: "full",
  },
  boardSearch: {
    next: ["pill board read 4182"], note: "a cut body (`body_truncated`) whole: board_read thread=<root_seq or seq> view=\"full\"",
    posts: [[4186, "tester-9d", "## Load test: second run\n\nHeld 2,000,000 fills.", 25 * MIN], [4171, "workhorse-2k", "The load test loses a residue on ETH-BTC", 9 * HOUR]].map(([seq, handle, body, ago]) => ({ at: now - ago, body, channel: "bch_01MB4ZC7R9XG5T2M0C8V4H7KBA", handle, kind: "post", labels: { kind: "result" }, path: "releases/settlement", replies: 0, root_seq: seq, seq })),
    project: PROJECT, query: "load test", rev: 13626560,
  },
  wiki: { body_over_soft_limit: false, freshness: "fresh", page: { archived: false, body: WIKI, body_bytes: WIKI.length, created_at: now - 20 * DAY, created_rev: 13308549, headings: ["# Settlement rounding", "## Rules"], id: "wk_01MB4ZC7R9XG5T2M0C8V4H7KWA", needs_review: false, pinned: false, project: PROJECT, rev: 13624918, slug: "settlement/rounding", source_threads: [THREAD], summary: "How a settled amount is rounded and who keeps the residue.", title: "Settlement rounding", updated_at: now - 2 * DAY, version: 4, watch_paths: ["crates/settlement"] }, project: PROJECT, rev: 13625871 },
  wikiWrite: { output: { kind: "wiki_written", page: "wk_01MB4ZC7R9XG5T2M0C8V4H7KWA", slug: "settlement/handover", version: 2 }, revision: 13627001 },
  wikiSearch: { pages: [["settlement/rounding", "Settlement rounding", "How a settled amount is rounded and who keeps the residue.", 4], ["ledger/entries", "Ledger entries", "What an entry holds, and the day's totals.", 9]].map(([slug, title, summary, version]) => ({ body_bytes: 6611, freshness: "fresh", slug, snippet: `...${summary}...`, summary, title, version, watch_paths: [] })), project: PROJECT, query: "residue", rev: 13626560 },
  filed: { output: { existing: null, how: "new", item: ITEM, kind: "filed", undecided: [] }, revision: 13627010 },
  done: { output: { kind: "done" }, revision: 13625829 },
  queued: { output: { kind: "message_queued", message: "msg_01MB4ZC7R9XG5T2M0C8V4H7KMA", thread_state: "working", waiting: 2 }, revision: 13627020 },
  asked: { op: "pa_01MB4ZC7R9XG5T2M0C8V4H7KQA", output: { kind: "peer_asked", question: "01MB4ZC7R9XG5T2M0C8V4H7KQA" }, revision: 13626387 },
  // Waited on: how it ended beside what the record said of the question (`peer_wait_answer`).
  answered: { answer: "Only the statement's footer did. It reads `settle()` since this morning.", by: PEER, op: "pa_01MB4ZC7R9XG5T2M0C8V4H7KQB", output: { kind: "peer_asked", question: "01MB4ZC7R9XG5T2M0C8V4H7KQB" }, question: "01MB4ZC7R9XG5T2M0C8V4H7KQB", revision: 13626391, status: "answered" },
  raised: { output: { ask: { attachments: [], blocking: false, created_rev: 13626364, id: "ask_01MB4ZC7R9XG5T2M0C8V4H7KAA", item: ITEM, parts: [], project: PROJECT, state: "open", thread: THREAD, title: "Merge before the last load test?" }, kind: "raised" }, revision: 13626364 },
  recall: {
    asks: [{ answered_by: "owner", at: now - 3 * DAY, id: "ask_01MB4ZC7R9XG5T2M0C8V4H7KAB", snippet: "[Answered ask | Project: trading-core] Round half to even from Thursday?", title: "Round half to even from Thursday?" }],
    board: [{ at: now - 40 * MIN, channel: "releases/settlement", project: PROJECT, seq: 4182, snippet: "[Board: releases/settlement #4182 | Project: trading-core] **Settlement rounding: ready for review**", thread_seq: 4182 }],
    memories: [], note: "Cut to fit: the best hits of each kind, shortened; `omitted` counts the rest.", omitted: {},
    outcomes: [], outward: [], pages: [], roles: [], rules: [],
    threads: [{ at: now - 6 * HOUR, snippet: "[Project: trading-core] Keep a partial fill's [residue] on its entry", thread: PEER, title: "Ledger: keep the residue" }],
    transcripts: [{ at: now - 7 * HOUR, relevance: -5.45, seq: 12, snippet: "[Project: trading-core] …the [residue] is lost when a fill settles twice…", thread: PEER, who: "Another thread" }],
    truncated: true,
    wiki: [{ project: PROJECT, slug: "settlement/rounding", snippet: "[Wiki: settlement/rounding | Project: trading-core] How a settled amount is rounded", title: "Settlement rounding", updated_at: now - 2 * DAY }],
  },
  jobs: {
    collection: "jobs", next_cursor: `rev:13626422:${JOB}`, note: "38 more; pass cursor", remaining: 38, rev: 13626569,
    rows: [["cargo run --release -p loadtest -- --scenario settlement", "running", 4 * MIN, null], ["cargo test -p ledger", "done", 50 * MIN, 0], ["cargo test -p settlement --features strict", "failed", 2 * HOUR, 101]].map(([command, state, ago, exit_code], i) => ({ at: now - ago, by: { kind: "thread", thread: THREAD }, command, created_rev: 13609755, ...(exit_code === null ? {} : { ended: now - ago + MIN, exit_code }), id: `job_01MB4ZC7R9XG5T2M0C8V4H7KJ${"ABC"[i]}`, notify_on_end: true, placement: { provider: "sbx_01MB4ZC7R9XG5T2M0C8V4H7KSA", reason: "overflow" }, rev: 13626534, sandbox: { size: "large" }, started: now - ago, state, thread: THREAD })),
    total: 41, truncated: true, view: "brief",
  },
  jobRan: {
    already_delivered: false, error: null, exit_code: 3, job_id: JOB, kind: "job", op: JOB, output: { kind: "created", row: { id: JOB, kind: "job" } }, output_bytes: 381,
    output_tail: "sandbox: on Proxmox Heavy 1 (primary)\nsandbox: Proxmox Heavy 1 unavailable (capacity_exhausted); failing over to Proxmox Heavy 2\nsandbox: on Proxmox Heavy 2 (overflow)\nsandbox: made sbx_a520ca08f940d291 on Proxmox Heavy 2\nsettled 2000000 fills\none residue lost: ETH-BTC 0.00000001\nsandbox: destroyed sbx_a520ca08f940d291\n",
    revision: 13627911, state: "failed", status: "failed",
  },
  jobOutput: {
    chunks: [{ stream: "stdout", text: "scenario settlement: 1200000 of 2000000 fills\n" }, { stream: "stdout", text: "scenario settlement: 1400000 of 2000000 fills, no residue lost\n" }],
    command: "cargo run --release -p loadtest -- --scenario settlement", dropped: false, end: 7396, exit_code: null, git_dirty: false, git_head: "46f45a57b08a225dbe73e867c2d5702f0d2af7de", job: JOB, more_earlier: true, next: 7396, note: "The newest 1200 of 7396 bytes.", reason: null, start: 6196, state: "running", thread: THREAD, truncated: true,
  },
});

/** `nativeCoreTurn`, of a thread and a task the demo has (`peer`, `item`), so each is there by its name; a made-up one is by none. */
export const nativeCoreWork = (text, member, now, node, { peer = PEER, item = ITEM } = {}) => JSON.parse(JSON.stringify(nativeCoreTurn(text, member, now, node)).replaceAll(PEER, peer).replaceAll(ITEM, item));

/** The turn, as steps the stand-in node plays (`play`). */
function nativeCoreTurn(text, member, now = Date.now(), node = OTHER_NODE) {
  const said = (block, words) => ({ block, wait_ms: 60, entry: { kind: "text", text: words } });
  const act = (block, label, category, tool_id, detail, more = {}) => ({ block, wait_ms: 60, entry: { kind: "action", label, state: "done", category, tool_id, ...more }, detail });
  const pill = (block, label, category, tool, input, output, more = {}) => act(block, label, category, tool, { tool: `pill: ${tool}`, input: { kind: "mcp", server: "pill", tool, input }, output: JSON.stringify(output) }, more);
  const web = (block, label, server, tool, input, output, more = {}) => act(block, label, "integration", `mcp:${server}:${tool}`, { tool: `${server}: ${tool}`, input: { kind: "mcp", server, tool, input }, output }, { integration: server, ...more });
  const a = answers(now, node);
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    said("t1", "Reading where the work stands."),
    act("read", "Read rounding.rs", "read", "read_file", { tool: "readFile", input: { kind: "readFile", path: "crates/settlement/src/rounding.rs" }, output: SOURCE.join("\n") }),
    pill("read-node", "Read rounding.rs", "read", "files_read_from_node", { node: "Home server", path: "/srv/settlement/src/rounding.rs", start_line: 10, end_line: 24 }, a.readNode),
    pill("read-make", "Read Makefile", "read", "files_read_from_node", { node: "Home server", path: "/srv/settlement/Makefile" }, a.readMake),
    act("glob", "Found files matching **/tests/*.rs", "search", "glob", { tool: "glob", input: { kind: "glob", pattern: "**/tests/*.rs" }, output: GLOBBED.join("\n") }),
    pill("find", "Found files matching rounding", "search", "files_find", { node: "Home server", query: "rounding", limit: 3 }, a.find),
    pill("list", "Listed settlement", "read", "files_list_on_node", { node: "Home server", path: "/srv/settlement" }, a.list),
    pill("grep-node", "Searched for settle(", "search", "files_grep", { node: "Home server", path: "/srv/settlement/src", query: "settle(" }, a.grep, { row_hint: { count: 3, unit: "row" } }),
    act("patch", "Edited 4 files", "edit", "apply_patch", { tool: "applyPatch", input: { kind: "applyPatch", paths: ["crates/ledger/src/entry.rs", "crates/ledger/tests/residue.rs", "docs/settlement/rounding.md", "crates/ledger/src/legacy.rs"], patch: PATCH }, output: "Done" }),
    act("patch-own", "Edited 3 files", "edit", "apply_patch", { tool: "unknown", input: { kind: "unknown", name: "apply_patch", input: { patch: OWN_PATCH } }, output: "Done" }),
    said("t2", "The change is in. What the board and the Wiki say of it:"),
    pill("board", "Read #releases/settlement", "board", "board_read", { channel: "releases/settlement", limit: 3 }, a.board),
    pill("board-thread", "Read agent board", "board", "board_read", { thread: 4182 }, a.boardThread),
    pill("board-search", "Searched board for load test", "board", "board_search", { query: "load test" }, a.boardSearch),
    pill("wiki", "Read wiki settlement/rounding", "wiki", "wiki_read", { slug: "settlement/rounding", view: "full" }, a.wiki),
    pill("wiki-search", "Searched wiki for residue", "wiki", "wiki_search", { query: "residue" }, a.wikiSearch, { row_hint: { count: 2, unit: "wiki" } }),
    pill("wiki-write", "Updated wiki settlement/handover", "wiki", "wiki_write", { slug: "settlement/handover", title: "Settlement handover", summary: "What is done, what is left, and what to ask first.", body: HANDOVER, change_summary: "The ledger keeps the residue", expected_version: 1 }, a.wikiWrite),
    pill("recall", "Searched Memory for residue", "memory", "recall_search", { query: "residue", limit: 5 }, a.recall),
    said("t3", "Filing what is left, and telling who takes it."),
    pill("file", "Filed task Run the settlement load test again", "task", "item_file", { title: "Run the settlement load test again", outcome: OUTCOME, holder: { kind: "agent", role: "rol_01MB4ZC7R9XG5T2M0C8V4H7KRA" }, body: "Two million fills, **ETH-BTC** among them. It is done when no residue is lost.", claim: {} }, a.filed),
    pill("claim", "Claimed a task", "task", "item_claim", { item: ITEM, lease: 4 * HOUR }, a.done),
    pill("close", "Closed a task", "task", "item_close", { item: ITEM, proof: { kind: "manual", note: "Second run held 2,000,000 fills" }, version: "9b27f10" }, a.done),
    pill("hold", "Changed who holds a task", "task", "item_hold", { item: ITEM, holder: "rol_01MB4ZC7R9XG5T2M0C8V4H7KRA", note: "The second run held. Ready for the merge." }, a.done),
    pill("send", "Messaged a thread", "thread", "thread_send", { thread: PEER, text: "The ledger keeps the residue now. The load test runs once more before the merge." }, a.queued),
    pill("peer", "Asked a peer thread", "thread", "thread_ask_peer", { thread: PEER, text: "Does anything of yours still call `cut_to_cents`?", blocking: false }, a.asked),
    pill("peer-answered", "Asked a peer thread", "thread", "thread_ask_peer", { thread: PEER, text: "And the statements?", blocking: true }, a.answered),
    pill("ask", "Raised Inbox ask", "message", "ask_raise", { title: "Merge before the last load test?", context: "The fix is reviewed. The last load test takes **40 minutes**.", parts: [{ kind: "choice", question: "Merge now, or once it has run?", recommended: "wait", options: [{ id: "wait", label: "Once it has run", consequence: "The merge waits 40 minutes." }, { id: "now", label: "Now", consequence: "A lost residue would be found after the merge." }] }] }, a.raised),
    said("t4", "The jobs behind it."),
    pill("jobs", "Checked jobs", "search", "record_rows", { collection: "jobs", limit: 3 }, a.jobs, { row_hint: { count: 3, unit: "row" } }),
    pill("job-ran", "Ran the settlement load test", "run", "job_start", { command: "cargo run --release -p loadtest -- --scenario settlement", sandbox: { size: "large", folder: "/workspace/trading-core" }, wait_ms: 90_000 }, a.jobRan, { row_hint: { target: "large", unit: "sandbox" } }),
    pill("job-output", "Checked job output", "run", "job_output", { job: JOB, from: "tail" }, a.jobOutput, { row_hint: { count: 2, unit: "row" } }),
    said("t5", "And how others round."),
    web("fetch", "Read a page with Exa", "exa", "web_fetch_exa", { urls: ["https://docs.rs/rust_decimal/latest/rust_decimal/prelude/enum.RoundingStrategy.html"], maxCharacters: 3000 }, PAGE),
    web("fetch-links", "Read an install page with Exa", "exa", "web_fetch_exa", { urls: ["https://docs.example.com/guide/start"] }, LINKED),
    web("ask-web", "Asked Perplexity", "perplexity", "perplexity_ask", { messages: [{ role: "user", content: "What is banker's rounding?" }] }, ANSWER),
    web("search-web", "Searched the web with Perplexity", "perplexity", "perplexity_search", { query: "banker's rounding IEEE 754", max_results: 2 }, SEARCHED),
    said("end", NATIVE_CORE_END),
  ];
}
