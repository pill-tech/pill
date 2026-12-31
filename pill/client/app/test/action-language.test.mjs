// The thread's action language (thread/actionLanguage.ts, Wave AN-3): each kind of action has one outline icon that
// the sprite holds; a folded run of work says what it did by kind, never a failure, never a mid-dot, never "Ran N
// actions"; the harness's own plumbing is never the live end, never counted, and folds into "N internal steps"; an
// older transcript's labels are cleaned for their line; a background command is titled by what it does; a creating
// call is matched by its tool id first, so a narrated line keeps its chips; an action's drawer drops a harness's own
// boilerplate.

// No code here drives a browser, starts a hub or runs the layout lint, so CI's browser-free list
// (tools/list-unit-tests.mjs) runs it: naming them in a string or a comment does not drop it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, load } from "./ts.mjs";

const A = await load("thread/actionLanguage");
const B = await load("thread/blocks", SYNC_FRAMES);
const E = await load("attach/entityIds");
const C = await load("thread/cua");

const SPRITE = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/design/sprite.svg"), "utf8");

const start = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "started", harness: "claude-code", model: "opus" } });
const end = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "ended", outcome: "completed" } });
const act = (seq, block, label, state, more = {}) => ({ seq, at: seq, block, ...(state === "running" ? { open: true } : {}), entry: { kind: "action", label, state, ...more } });
const think = (seq, block, text) => ({ seq, at: seq, block, entry: { kind: "thinking", text } });
const lastTurn = (pieces) => B.read(pieces).filter((t) => t.kind === "ag").at(-1);
const item = (text, more = {}) => ({ kind: "action", text, state: "done", key: text, at: 0, end: 0, ...more });

test("every kind of action has an icon the sprite holds, never one it does not", () => {
  assert.deepEqual(A.ACTION_CATEGORIES.length, 16);
  for (const c of A.ACTION_CATEGORIES) {
    const icon = A.categoryIcon(c);
    assert.ok(SPRITE.includes(`id="${icon}"`), `${c} → ${icon} is a symbol in sprite.svg`);
  }
  assert.equal(A.categoryIcon("read"), "i-doc");
  assert.equal(A.categoryIcon("edit"), "i-edit");
  assert.equal(A.categoryIcon("run"), "i-term");
  assert.equal(A.categoryIcon("search"), "i-search");
  assert.equal(A.categoryIcon("web"), "i-link");
  assert.equal(A.categoryIcon("browser"), "i-laptop");
  assert.equal(A.categoryIcon("board"), "i-bubble");
  assert.equal(A.categoryIcon("message"), "i-bubble");
  assert.equal(A.categoryIcon("wiki"), "i-book");
  assert.equal(A.categoryIcon("task"), "i-check");
  assert.equal(A.categoryIcon("thread"), "i-users");
  assert.equal(A.categoryIcon("agent"), "i-fork");
  assert.equal(A.categoryIcon("memory"), "i-memory");
  assert.equal(A.categoryIcon("media"), "i-image");
  assert.equal(A.categoryIcon("integration"), "i-plug");
  assert.equal(A.categoryIcon("other"), "i-wrench");
  assert.equal(A.categoryIcon(undefined), "i-wrench");
  for (const never of ["i-person", "i-spark"]) assert.ok(!Object.values(A.CATEGORY_ICON).includes(never), `${never} is never used`);
});

test("the wire's kind, tool and visibility are read defensively", () => {
  assert.equal(A.readCategory("read"), "read");
  assert.equal(A.readCategory("teleport"), "other", "a kind this client does not know reads as other");
  assert.equal(A.readCategory(undefined), undefined);
  assert.equal(A.readCategory(7), undefined);
  assert.equal(A.readVisibility("internal"), "internal");
  assert.equal(A.readVisibility("loud"), "normal");
  assert.equal(A.readVisibility(null), undefined);
  assert.equal(A.readToolId("  item_file "), "item_file");
  assert.equal(A.readToolId(""), undefined);
});

test("read() keeps an action's kind, tool and visibility, on its first piece and when it is said again", () => {
  const t = lastTurn([
    start(1),
    act(2, 2, "Reading blocks.ts", "running", { category: "read", tool_id: "read_file" }),
    act(3, 2, "Read blocks.ts", "done", { category: "read", tool_id: "read_file" }),
    act(4, 4, "Checked tools", "done", { category: "nonsense", tool_id: "tool_find", visibility: "internal" }),
    act(5, 5, "ls", "done"),
  ]);
  const items = t.blocks[0].items;
  assert.deepEqual(items.map((i) => [i.text, i.category, i.toolId, i.visibility]), [
    ["Read blocks.ts", "read", "read_file", undefined],
    ["Checked tools", "other", "tool_find", "internal"],
    ["ls", undefined, undefined, undefined],
  ]);
  // A piece said again without them drops them: what the node says now stands alone.
  const again = lastTurn([start(1), act(2, 2, "x", "running", { category: "run", visibility: "internal" }), act(3, 2, "x", "done")]);
  assert.deepEqual([again.blocks[0].items[0].category, again.blocks[0].items[0].visibility], [undefined, undefined]);
});

test("a folded run says what it did by kind, in the order it came, past tense, commas, never a failure", () => {
  const items = [
    { kind: "thought", text: "Plan", key: "t", at: 0, end: 0 },
    item("Read a.ts", { category: "read" }),
    item("Read b.ts", { category: "read" }),
    item("Read c.ts", { category: "read" }),
    item("Read d.ts", { category: "read" }),
    item("Edited a.ts", { category: "edit" }),
    item("Edited b.ts", { category: "edit", state: "failed" }),
    item("Ran node tests", { category: "run" }),
  ];
  const s = B.summary(items);
  assert.deepEqual(s, { line: "Read 4 files, edited 2 files, ran tests", failed: 1 });
  assert.ok(!/fail|error|·|Thought and|action/i.test(s.line), s.line);
});

test("every kind's phrase, one and many", () => {
  // A message is one sent only where its line says so.
  const said = (category) => (category === "message" ? "Sent a message" : "x");
  const one = (category, text = said(category)) => A.summarizeActions([{ text, category }]);
  const two = (category, text = said(category)) => A.summarizeActions([{ text, category }, { text, category }]);
  assert.deepEqual(
    A.ACTION_CATEGORIES.map((c) => [c, one(c), two(c)]),
    [
      ["read", "Read a file", "Read 2 files"],
      ["edit", "Edited a file", "Edited 2 files"],
      ["run", "Ran a command", "Ran 2 commands"],
      ["search", "Searched", "Ran 2 searches"],
      ["web", "Checked a URL", "Checked 2 URLs"],
      ["browser", "Used the browser", "Took 2 browser steps"],
      ["board", "Updated the board", "Made 2 board updates"],
      ["message", "Sent a message", "Sent 2 messages"],
      ["wiki", "Checked a wiki doc", "Checked 2 wiki docs"],
      ["task", "Updated a task", "Updated 2 tasks"],
      ["thread", "Checked a thread", "Checked 2 threads"],
      ["agent", "Used a sub-agent", "Used 2 sub-agents"],
      ["memory", "Checked Memory", "Checked Memory"],
      ["media", "Generated media", "Generated 2 media files"],
      ["integration", "Used an integration", "Used 2 integrations"],
      ["other", "Ran a step", "Ran 2 steps"],
    ],
  );
  assert.equal(one("run", "cargo test -p hub"), "Ran tests");
  // Retired words never: a URL is never a "page", a task never an "item".
  for (const c of A.ACTION_CATEGORIES) for (const line of [one(c), two(c)]) assert.ok(!/\b(page|item|node)s?\b/i.test(line), line);
});

test("a message that did not go out is never counted as sent in a run's line", () => {
  const msg = (text, toolId = "channel_send") => item(text, { category: "message", toolId });
  const read = item("Read a.ts", { category: "read" });
  const [sent, held, tried, skipped] = ["Sent a message", "Drafted a message for approval", "Tried to send a message", "Did not send a message"].map((t) => msg(t));
  const line = (...items) => B.summary(items).line;
  assert.equal(line(read, held), "Read a file, drafted a message for approval");
  assert.equal(line(read, tried), "Read a file, tried to send a message");
  assert.equal(line(read, skipped), "Read a file, did not send a message");
  assert.equal(line(read, sent, held, sent), "Read a file, sent 2 messages, drafted a message for approval");
  assert.equal(line(held, msg("Drafted a reaction for approval", "channel_react")), "Drafted 2 messages for approval");
  assert.equal(line(read, sent, held, skipped, skipped), "Read a file, sent a message, drafted a message for approval, and 2 more");
  // The words alone make no message of another kind of step.
  assert.equal(line(item("Tried to send a message", { category: "run" })), "Ran a command");
  // A sub-agent's steps are summed up the same way.
  const rows = [read, held].map((i) => ({ kind: "call", label: i.text, category: i.category, tool: i.toolId }));
  assert.equal(A.summarizeTraceSteps(rows), "Read a file, drafted a message for approval");
});

test("a send whose call failed is tried, never sent, in a run's line", () => {
  const line = (...items) => B.summary(items).line;
  const send = (state, text = "Sent a message", toolId = "channel_send") => item(text, { category: "message", toolId, state });
  assert.equal(line(send("failed")), "Tried to send a message");
  assert.equal(line(send("done"), send("failed"), send("failed")), "Sent a message, tried to send 2 messages");
  assert.equal(line(send("failed"), send("done", "Tried to send a message")), "Tried to send 2 messages");
  assert.equal(line(send("failed", "Sent an iMessage", "exec")), "Tried to send a message");
  // What says it was held or skipped keeps saying so.
  assert.equal(line(send("failed", "Drafted a message for approval")), "Drafted a message for approval");
  // Another kind's failed call is counted as before.
  assert.equal(line(item("Read a.ts", { category: "read", state: "failed" })), "Read a file");
  // A sub-agent's, by what its call returned.
  const row = (result) => ({ kind: "call", label: "Sent a message", category: "message", tool: "channel_send", result });
  assert.equal(A.summarizeTraceSteps([row({ isError: true }), row({ isError: false }), row(null)]), "Tried to send a message, sent 2 messages");
});

test("what is about messages but sends none is never counted as one sent", () => {
  const msg = (text, toolId = "exec", more = {}) => item(text, { category: "message", toolId, ...more });
  const line = (...items) => B.summary(items).line;
  const [draft, ask, sent] = [msg("Drafted an email"), msg("Raised Inbox ask", "ask_raise"), msg("Sent an email")];
  assert.equal(line(draft), "Drafted an email");
  assert.equal(line(ask), "Raised an Inbox ask");
  assert.equal(line(draft, sent, ask, draft, ask), "Drafted 2 emails, sent a message, raised 2 Inbox asks");
  // Said while it runs, it is the same kind.
  assert.equal(line(msg("Raising Inbox ask", "ask_raise", { state: "running" })), "Raised an Inbox ask");
  // One whose call failed drafted and raised nothing.
  assert.equal(line(msg("Drafted an email", "exec", { state: "failed" }), msg("Raised Inbox ask", "ask_raise", { state: "failed" })), "Ran 2 steps");
  for (const [text, tool] of [["Checked email", "exec"], ["Read an iMessage chat", "exec"], ["Updated an Inbox ask", "ask_update"], ["Posted Inbox notice", "notice_post"], ["Read sent channel messages", "channel_sent"], ["Asked a question", "AskUserQuestion"]])
    assert.equal(line(msg(text, tool)), "Ran a step", text);
  // An older transcript's send, by its tool alone.
  for (const text of ["channel_send", "mcp__pill__channel_send", "pill: channel_send", "pill:channel_send"]) assert.equal(line(item(text)), "Sent a message", text);
  assert.equal(line(item("Said hello to Dana", { toolId: "mcp__pill__channel_send" })), "Sent a message");
});

test("a send in a model's own words is counted as sent; a look or a draft in them is not", () => {
  const line = (text, state = "done") => B.summary([item(text, { category: "message", toolId: "exec", state })]).line;
  for (const text of [
    "Email the invoice to Dana", "Emailed the invoice to Dana", "Emailing the invoice to Dana", "Email Dana about lunch", "Email Dana Reyes the invoice",
    "Forward the receipt to accounting", "Forwarded the receipt to accounting", "Forward Dana's receipt to accounting", "Forward Dana\u2019s receipt to accounting",
    "Text Dana the address", "Texted Dana the address", "Text them the address", "Notified Dana of the delay", "Notifying Dana of the delay",
    "Remind Dana about dinner", "Told Dana the address", "Responded to Dana", "Resent the invoice", "Email the draft to Dana",
    // Whom it is for, however they are written.
    "Email dana@example.com the invoice", "Email dana.reyes+work@mail.example.co.uk about lunch", "Email José the invoice", "Email Jose\u0301 the invoice", "Email Łukasz Żak the invoice",
    "Email Zoë's receipt to accounting", "Text O'Brien the address", "Email Anne-Marie about lunch", "Email 李雷 the invoice", "Text mom the address", "Text dad about dinner", "Text Mom the address",
    "Email Dana with the invoice", "Email dana@example.com with the invoice", "Email Dana and Sam the invoice", "Email Dana and Sam Reyes about lunch", "Email Dana and ask about lunch", "Email Dana to confirm lunch",
    // Mail itself, sent on to someone.
    "Forwarded emails to Dana", "Forwarded emails from accounting to Dana", "Emailed search results to Dana", "Emailed drafts to Dana", "Forwarded the emails from accounting",
    "Forwarding text messages to Dana", "Forwarded email threads to Dana", "Forwarded emails from the landlord to Dana", "Forwarded emails from Dana Reyes to accounting",
    "Forwarded messages about the lease to Dana", "Emailed drafts for review to Dana", "Emailed drafts for review to the team", "Forwarded messages from Dana about the lease to sam@example.com",
    // A second one it is for, or what else is done with it.
    "Email Dana and the team about the delay", "Remind Dana and the kids about dinner", "Email Dana and the client about the delay", "Email Dana and our design team the invoice",
    "Email Dana and attach the invoice", "Text Dana and say dinner is at 8", "Email Dana and send the invoice", "Email Dana and share the notes", "Email Dana and cc Sam", "Email Dana and follow up on Monday",
    // An address, whatever its domain ends in.
    "Email dana@gates.foundation the invoice", "Email dana@clear.vision about lunch", "Email dana@school.education with the invoice",
    "Replied to Dana", "Replied when Dana asked", "Messaged Dana", "Messaged thread 12 about the fix", "Told Dana when lunch is", "Notified the team when the build ended", "Notified support",
  ]) {
    assert.equal(line(text), "Sent a message", text);
    assert.equal(line(text, "failed"), "Tried to send a message", text);
  }
  for (const text of [
    "Email folders", "Email inbox check", "Email search for the invoice", "Email OTP lookup", "Email Search", "Email Triage for Monday", "Email draft to Dana", "Replied draft for Dana", "Messaged search for Dana",
    "Text search in the chat", "Forward rules", "Checked email from Dana", "Searched for texts to Dana", "Drafted a reply to Dana", "Read the forwarded receipt",
    // A title, whose capitals name no one.
    "Email Search and Filter", "Email Inbox and Sent folders", "Email Threads about the lease", "Email Triage and the backlog", "Email Unread Messages about the lease", "Email Billing Threads about the lease",
    "Email Search with the new filters", "Email Search with filters", "Text Extraction and parsing", "Text Extraction with the API", "Email Migration to Gmail", "Email Billing and Invoices", "Email Dana and Inbox about the lease",
    "Email address lookup", "Email dana@example.com inbox check", "Text mom search", "Email support folders",
    // One in the past, and a question looked into.
    "Forwarded emails from accounting", "Emailed search", "Emailed Search and Filter", "Emailed search for flights to Paris", "Texted messages about the lease", "Replied emails from Dana", "Replied draft to Dana", "Messaged text search",
    "Forwarded text messages", "Forwarded email threads from Dana", "Forwarded emails from the landlord", "Forwarded messages about how to pay", "Forwarded messages about changes to the lease", "Forwarded messages about flights to Paris",
    "Emailed email search for flights to Paris", "Emailed drafts search for flights to Paris",
    // Mail's own nouns, with whom it was.
    "Email Correspondence with the landlord", "Email Exchange with the landlord", "Text Exchange with my landlord", "Email Chain with the vendor", "Email Replies about the lease",
    "Email Address and the account about the lease", "Email Accounts and send limits", "Email Contacts with the new filters", "Email Client with the new theme", "Email Dana and the inbox about the lease",
    "Told whether Dana replied", "Told if Dana replied", "Notified when Dana replies", "Notifying when Dana replies", "Reminded when rent is due",
  ]) assert.equal(line(text), "Ran a step", text);
  // The words alone make no message of another kind of step.
  assert.equal(B.summary([item("Email the invoice to Dana", { category: "run" })]).line, "Ran a command");
});

test("past three kinds, the rest are counted; a thought alone says Thought; plumbing alone says its steps", () => {
  const line = A.summarizeActions([
    { text: "a", category: "read" },
    { text: "b", category: "edit" },
    { text: "c", category: "search" },
    { text: "d", category: "board" },
    { text: "e", category: "wiki" },
  ]);
  assert.equal(line, "Read a file, edited a file, searched, and 2 more");
  assert.equal(B.summary([{ kind: "thought", text: "x", key: "t", at: 0, end: 0 }]).line, "Thought");
  assert.equal(B.summary([item("a", { visibility: "internal" }), item("b", { visibility: "internal" })]).line, "2 internal steps");
  assert.equal(B.summary([item("a", { visibility: "internal" })]).line, "1 internal step");
  assert.equal(B.summary([]).line, "");
  const w = A.summarizeWork([item("Read a", { category: "read" }), item("tool_find", { visibility: "internal" })]);
  assert.deepEqual([w.line, w.visible.length, w.internal.length], ["Read a file", 1, 1], "plumbing is never counted in the line");
});

test("an older transcript's actions are read for their kind by their words", () => {
  const cases = {
    "cargo test -p hub": "run",
    "npm run lint": "run",
    "sleep 6": "run",
    "Read crates/hub/src/transcripts.rs": "read",
    "Read 6 files": "read",
    "Changed 3 files": "edit",
    "Edited blocks.ts": "edit",
    "Searched for TODO": "search",
    "rg TODO src": "search",
    "cat log": "read",
    "Fetched https://pill.dev": "web",
    "Posted to waves/active": "board",
    "Running board_read": "board",
    "wiki_read: rules": "wiki",
    "mcp__pill__item_file": "task",
    "item_file: Ship it": "task",
    "mcp__betterstack__query": "integration",
    "mcp__dia__dia_navigate": "browser",
    "Agent: Scan the repo": "agent",
    "Ran a request through the gateway": "run",
    "Hmm": "other",
  };
  for (const [label, want] of Object.entries(cases)) assert.equal(A.inferLegacyCategory(label), want, label);
  assert.equal(A.inferLegacyCategory("whatever", "read_file"), "read", "a tool id says it first");
  assert.equal(A.inferLegacyCategory("whatever", "mcp__pill__board_post"), "board");
  // The demo's live run: commands then a read.
  assert.equal(
    B.summary([item("cargo test -p hub", { state: "failed" }), item("Read crates/hub/src/transcripts.rs"), item("npm run lint", { state: "failed" }), item("sleep 6")]).line,
    "Ran 3 commands, read a file",
  );
  // A legacy label that counts files is summed.
  assert.equal(B.summary([item("Read 6 files"), item("Ran a request through the gateway"), item("Changed 3 files")]).line, "Read 6 files, ran a command, edited 3 files");
});

test("plumbing is never the live end: the visible line before it is, or none", () => {
  // A thought, then plumbing that runs: the thought stays the live end.
  let t = lastTurn([start(1), think(2, 2, "Looking"), act(3, 3, "Loaded tools", "running", { visibility: "internal" })]);
  assert.deepEqual(B.liveEnd(t), { block: t.blocks[0].key, item: "b2" });
  // A done action, then running plumbing: no live end (the strip says Thinking).
  t = lastTurn([start(1), act(2, 2, "Read a", "done", { category: "read" }), act(3, 3, "Renewed claim", "running", { visibility: "internal" })]);
  assert.equal(B.liveEnd(t), null);
  // A visible running action stays the live end, plumbing done after it aside.
  t = lastTurn([start(1), act(2, 2, "Running tests", "running", { category: "run" })]);
  assert.deepEqual(B.liveEnd(t), { block: t.blocks[0].key, item: "b2" });
  // runningAbove skips plumbing that runs above a steer.
  const steer = { seq: 4, at: 4, block: 4, entry: { kind: "message", text: "also", from: { kind: "member", member: "m" }, mentions: [] } };
  const turns = B.read([start(1), act(2, 2, "Waited", "running", { visibility: "internal" }), steer]);
  const above = turns.filter((x) => x.kind === "ag")[0];
  assert.equal(B.runningAbove(above), null);
  const turns2 = B.read([start(1), act(2, 2, "cargo test", "running"), act(3, 3, "Waited", "running", { visibility: "internal" }), steer]);
  assert.equal(B.runningAbove(turns2.filter((x) => x.kind === "ag")[0])?.item.text, "cargo test");
});

test("an older label is cleaned for its line; a clean one is left as it is", () => {
  const C = A.cleanActionLabel;
  assert.equal(C("Running board_read", "done"), "Board read");
  assert.equal(C("Running cargo test", "running"), "Running cargo test", "a running step keeps its Running");
  assert.equal(C("Read /Users/rowan/.pill/node/threads/thr_01M9WVN27EWK2B1V101HP2ZEEK/tree/pill/client/app/src/thread/blocks.ts"), "Read thread/blocks.ts");
  assert.equal(C("Read ~/.pill/node/threads/thr_01M9WVN27EWK2B1V101HP2ZEEK/notes.md"), "Read notes.md");
  assert.equal(C("Edited /Volumes/External/pill-wt-action-language-an3/pill/client/app/src/design/app.css"), "Edited design/app.css");
  assert.equal(C("Read /Volumes/External/pill/README.md"), "Read README.md");
  assert.equal(C("mcp__pill__item_file"), "Item file");
  assert.equal(C("mcp__betterstack__query_logs"), "Used Betterstack query logs");
  assert.equal(C("betterstack: query_logs"), "Used Betterstack query logs");
  assert.equal(C("board_read"), "Board read");
  assert.equal(C("Ran `cargo test` · hub"), "Ran cargo test, hub");
  for (const clean of ["Read blocks.ts", "Agent: Scan the repo", "Posted to waves/active", "cargo test -p hub", "Read crates/hub/src/transcripts.rs"]) assert.equal(C(clean, "done"), clean);
  assert.equal(C(""), "");
  assert.equal(C(null), "");
  // A narrated action is shown as the node said it; only an older one is cleaned.
  assert.equal(A.shownLabel({ text: "Running board_read", state: "done" }), "Board read");
  assert.equal(A.shownLabel({ text: "Running board_read", state: "done", toolId: "board_read" }), "Running board_read");
});

test("a background command is titled by what it does; an unknown one by its clean first line", () => {
  const H = B.jobLabel;
  const cases = {
    "cargo test -p pill-record --lib": "Run Rust tests for pill-record",
    "CARGO_BUILD_JOBS=1 cargo nextest run --locked": "Run Rust tests",
    "cd pill && cargo clippy --all-targets -- -D warnings": "Check Rust lints",
    "cargo build --release -p pill-record": "Build pill-record",
    "cargo check": "Check Rust code",
    "bun run build": "Build the web app",
    "npm run build": "Build the web app",
    "npm --prefix pill/client/app run typecheck": "Type-check the web app",
    "npm ci": "Install dependencies",
    "node --test --test-concurrency=1 test/a.test.mjs": "Run node tests",
    // Spelled in two parts: CI's browser-free list leaves out any test file that names the lint's script.
    [`node test/layout${"-"}lint.mjs`]: "Run layout lint",
    "npx vitest run": "Run Vitest tests",
    "pytest -q": "Run Python tests",
    "git status --short": "Check git status",
    "git -C pill diff --stat": "Review git changes",
    "git fetch origin": "Fetch from git",
    "git pull": "Pull from git",
    "git push origin main": "Push to git",
    "git merge feat": "Merge branches",
    "docker build -t x .": "Build a container image",
    "docker compose up -d": "Run containers",
    "boat run x": "Work in a cloud Sandbox",
    "bash -lc 'cd /tmp && cargo test'": "Run Rust tests",
    "set -e\ncargo test": "Run Rust tests",
  };
  for (const [cmd, want] of Object.entries(cases)) assert.equal(H(cmd), want, cmd);
  assert.equal(H("./scripts/deploy.sh --dry-run"), "./scripts/deploy.sh --dry-run");
  assert.equal(H("ls /Volumes/External/pill-wt-x/pill/client"), "ls pill/client");
  assert.equal(H(`echo ${"x".repeat(120)}`).length, 80);
  assert.equal(H(""), "");
  assert.equal(A.namedJobTitle("./scripts/x.sh"), null, "an unknown command is drawn as itself");
  // bgJobs titles each job the same way; a job with no command says so.
  assert.deepEqual(B.bgJobs([{ id: "j1", command: "npm run build", state: "running", at: 5 }, { id: "j2", command: "", state: "done", at: 6 }]).map((j) => j.label), ["Build the web app", "A command"]);
});

test("a creating call is matched by its tool id first, so a narrated line keeps its chips; an older one by its label", () => {
  assert.equal(E.creatingTool('Filed task "Ship the release"', "item_file"), "item_file");
  assert.equal(E.creatingTool('Filed task "Ship it"', "mcp__pill__item_file"), "item_file");
  assert.equal(E.creatingTool("Started a thread", "mcp:pill:thread_create"), "thread_create");
  assert.equal(E.creatingTool("Raised an ask", "pill:ask_raise"), "ask_raise");
  assert.equal(E.creatingTool("Read the board", "board_read"), null, "a tool that makes nothing");
  assert.equal(E.creatingTool('Filed task "Ship it"'), null, "a narrated line names no tool");
  // Older records: by the label, as before.
  assert.equal(E.creatingTool("mcp__pill__item_file"), "item_file");
  assert.equal(E.creatingTool("outcome_create: Ship it"), "outcome_create");
  assert.equal(E.creatingTool("mcp__pill__item_files_list"), null);
  assert.equal(E.creatingTool("Bash: ls"), null);
});

test("an action's drawer drops a harness's own boilerplate and leads with an Antigravity call's target", () => {
  const ag = B.givenOf({ kind: "unknown", name: "run_command", input: { CommandLine: "cargo test", Cwd: "/Users/rowan/.pill/node/threads/thr_01M9WVN27EWK2B1V101HP2ZEEK/tree", toolSummary: "Run tests", toolAction: "Running", WaitMsBeforeAsync: 500, RunPersistent: true, RequestedTerminalID: "t1", SafeToAutoRun: true } }, false, undefined, "thr_01M9WVN27EWK2B1V101HP2ZEEK");
  assert.deepEqual(ag, { lead: "cargo test", code: true, fields: [] });
  const view = B.givenOf({ kind: "unknown", name: "view_file", input: { AbsolutePath: "/x/y.ts", StartLine: 1 } });
  assert.deepEqual(view, { lead: "/x/y.ts", code: false, fields: [["StartLine", 1]] });
  const mcp = B.givenOf({ kind: "mcp", server: "pill", tool: "board_read", input: { ServerName: "pill", ToolName: "board_read", serverName: "pill", toolName: "board_read", channel: "waves/active", allowMultiple: false } });
  assert.deepEqual(mcp, { lead: "", code: false, fields: [["channel", "waves/active"]] });
  // A description that only says the title again is no field; one that says more stays.
  assert.deepEqual(B.givenOf({ kind: "exec", command: "npm test", description: "Ran web tests" }, false, "Ran web tests"), { lead: "npm test", code: true, fields: [] });
  assert.deepEqual(B.givenOf({ kind: "exec", command: "npm test", description: "Check the build" }, false, "Ran web tests").fields, [["description", "Check the build"]]);
  // A cwd that is a real folder stays.
  assert.deepEqual(B.givenOf({ kind: "exec", command: "ls", cwd: "/srv/app" }).fields, [["cwd", "/srv/app"]]);
  assert.equal(A.isDefaultCwd("/srv/app"), false);
});

test("a subagent's steps carry their kind and visibility, and say what they did in a line", () => {
  const trace = [
    { kind: "tool_call", callId: "c1", label: "Read lib.rs", tool: "read_file", category: "read" },
    { kind: "tool_result", callId: "c1", text: "ok" },
    { kind: "tool_call", callId: "c2", label: "Loaded tools", tool: "ToolSearch", category: "other", visibility: "internal" },
    { kind: "tool_call", callId: "c3", label: "cargo test", tool: "exec" },
    { kind: "thinking", text: "hm" },
  ];
  const rows = B.traceRows(B.readTrace(trace), null);
  const calls = rows.filter((r) => r.kind === "call");
  assert.deepEqual(calls.map((r) => [r.label, r.category, r.visibility]), [
    ["Read lib.rs", "read", undefined],
    ["Loaded tools", "other", "internal"],
    ["cargo test", undefined, undefined],
  ]);
  assert.equal(A.summarizeTraceSteps(rows), "Read a file, ran tests");
  assert.equal(A.summarizeTraceSteps(rows.filter((r) => r.kind === "thinking")), "Thought");
  assert.equal(A.summarizeTraceSteps(calls.filter((r) => r.visibility === "internal")), "1 internal step");
  assert.equal(A.isInternalAction(calls[1]), true);
  assert.equal(A.isInternalAction(calls[0]), false);
});

test("no line this module writes holds a mid-dot, a backtick or a retired word", () => {
  const lines = [
    ...A.ACTION_CATEGORIES.flatMap((c) => [A.summarizeActions([{ text: "x", category: c }]), A.summarizeActions([{ text: "x", category: c }, { text: "y", category: c }])]),
    A.internalStepsWords(1),
    A.internalStepsWords(3),
    ...["cargo test", "npm run build", "git status", "docker build .", "boat run"].map(B.jobLabel),
  ];
  for (const l of lines) assert.ok(!/[·`]|\b(Node|Needs You|item|page)\b/.test(l), l);
});

test("a computer-use step is a browser step: its run never reads as files read (P1-1)", () => {
  const step = (id, summary, status = "completed") => ({ id, summary, app: "Finder", status, at: 1, end: 2, thumb: null, error: "", errorKind: "", seq: 1 });
  const one = C.stepItem(step("s1", "Opened Finder"));
  assert.equal(one.category, "browser");
  assert.equal(B.summary([one]).line, "Used the browser");
  const seven = ["Opened Safari", "Looked at the screen", "Read the window", "Pressed Return", "Went to a page", "Chose Save", 'Double-clicked "Report.pdf"'].map((t, i) => C.stepItem(step(`s${i}`, t)));
  assert.equal(B.summary(seven).line, "Took 7 browser steps");
  assert.ok(!/file/i.test(B.summary(seven).line));
});

test("a job in the background group is drawn as code only when its title is its raw command (P1-2)", () => {
  const jobs = B.bgJobs([
    { id: "j1", command: "cargo test -p pill-record", state: "running", at: 1 },
    { id: "j2", command: "./scripts/release.sh --dry-run", state: "running", at: 2 },
  ]);
  const items = B.backgroundOf([], jobs, () => ({ state: "done", name: "", made: false, project: null }), {}, true, false);
  assert.deepEqual(items.map((i) => [i.name, i.code]), [["Run Rust tests for pill-record", false], ["./scripts/release.sh --dry-run", true]]);
});

test("a tool id says alone whether a call created something: a narrated line's words never do (P2-1)", () => {
  assert.equal(E.creatingTool("Searched for item_file", "search"), null);
  assert.equal(E.creatingTool("Read ask_raise.md", "read_file"), null);
  assert.equal(E.creatingTool("mcp__pill__item_file", "board_read"), null, "a tool id that names another tool is never overruled");
  assert.equal(E.creatingTool('Filed task "Ship it"', "mcp:pill:item_file"), "item_file");
  assert.equal(E.creatingTool("mcp__pill__item_file", ""), "item_file", "no tool id: the label, as an older record");
});

test("a description that says the title again in another tense is no field (P2-2)", () => {
  assert.equal(A.sameSaying("Run node tests", "Ran node tests"), true);
  assert.equal(A.sameSaying("Build the web app", "Built the web app"), true);
  assert.equal(A.sameSaying("Update the README", "Updated the README"), true);
  assert.equal(A.sameSaying("Running the suite", "Ran the suite"), true);
  assert.equal(A.sameSaying("Delete the cache", "Created the cache"), false);
  assert.equal(A.sameSaying("Run node tests", "Ran web tests"), false);
  assert.deepEqual(B.givenOf({ kind: "exec", command: "node --test", description: "Run node tests" }, false, "Ran node tests").fields, []);
  assert.deepEqual(B.givenOf({ kind: "exec", command: "node --test", description: "Check the build first" }, false, "Ran node tests").fields, [["description", "Check the build first"]]);
});

test("a scripted job is titled by what its script does, its preamble and wrappers passed over (P2-4)", () => {
  const H = B.jobLabel;
  assert.equal(H("set -euo pipefail\ncargo test -p pill-record"), "Run Rust tests for pill-record");
  assert.equal(H("set -o pipefail\nset -x\nnpm run build"), "Build the web app");
  assert.equal(H("bash -s <<'EOF'\nset -e\ncargo test\nEOF"), "Run Rust tests");
  assert.equal(H("exec bash -s <<'EOS'\ncd pill/client/app\nnpm run typecheck\nEOS"), "Type-check the web app");
  assert.equal(H("cat > /tmp/run.sh <<'EOF'\ncargo clippy\nEOF\nbash /tmp/run.sh"), "Check Rust lints");
  assert.equal(H("export FOO=1 && ./x.sh"), "./x.sh");
  assert.equal(H("export A=1 B=2\n./x.sh --fast"), "./x.sh --fast");
  assert.equal(H("env -i FOO=1 cargo build"), "Build Rust code");
  assert.equal(H("sleep 30 && cargo test"), "Run Rust tests");
  assert.equal(H("sleep 30"), "Wait");
  assert.equal(H("sleep 5 && ./custom.sh"), "./custom.sh", "a wait, then a command it cannot name: the command (AN-4 M-3)");
  assert.ok(!/^(&&|<<|-i\b|set\b)/.test(H("export FOO=1 && ./x.sh")));
});

test("labels from before AN-2 (main's entries.rs::label formats) read as their kind (P2-5)", () => {
  const cases = {
    "Read src/lib.rs": "read",
    "Write src/new.rs": "edit",
    "Edit src/lib.rs": "edit",
    "Change src/lib.rs": "edit",
    "Change": "edit",
    "Search for TODO": "search",
    "Find files *.rs": "search",
    "Fetch https://pill.dev": "web",
    "Search the web for solid 2 effects": "web",
    "Checked https://pill.dev": "web",
    "Opened https://pill.dev/docs": "web",
    "Update the plan": "task",
    "betterstack: query": "integration",
    "dia: navigate": "browser",
    "pill: board_read": "board",
    "cd /home/user/.pill/node/threads/thr_01M9WVN27EWK2B1V101HP2ZEEK/tree && cargo test -p pill-record --lib 2>&1 | tail -50": "run",
    "note: the build is slow": "other",
  };
  for (const [label, want] of Object.entries(cases)) assert.equal(A.inferLegacyCategory(label), want, label);
  assert.equal(B.summary([item("Change a.rs"), item("Change b.rs"), item("Change c.rs")]).line, "Edited 3 files");
  const Cl = A.cleanActionLabel;
  assert.equal(Cl("betterstack: query"), "Used Betterstack query");
  assert.equal(Cl("pill: board_read"), "Board read");
  assert.equal(Cl("note: the build is slow"), "note: the build is slow", "prose is left alone");
  assert.equal(Cl("error: not found"), "error: not found");
  assert.equal(Cl("wiki_read: rules"), "Wiki read: rules");
  assert.equal(Cl("cd /home/user/.pill/node/threads/thr_01M9WVN27EWK2B1V101HP2ZEEK/tree && cargo test -p pill-record --lib 2>&1 | tail -50", "done"), "cargo test -p pill-record --lib 2>&1 | tail -50");
  assert.ok(!Cl("cd /Volumes/External/pill-wt-x && cargo test").includes("folder"));
});

test("a cwd is hidden only when it is none or the action's own thread's folder (P2-6)", () => {
  const own = "thr_01M9WVN27EWK2B1V101HP2ZEEK";
  for (const v of ["", ".", "~", `/Users/rowan/.pill/node/threads/${own}/tree`, `/home/user/.pill/node/threads/${own}`, `/home/user/.pill/node/threads/${own}/tree/`]) assert.equal(A.isDefaultCwd(v, own), true, v);
  for (const v of ["/Users/rowan/.pill/node/threads/thr_01ARZ3NDEKTSV4RRFFQ69G5FAV/tree", "/Volumes/External/pill-wt-action-language-an3", "/Volumes/External/pill", "/srv/app"]) assert.equal(A.isDefaultCwd(v, own), false, v);
  assert.equal(A.isDefaultCwd(`/home/user/.pill/node/threads/${own}/tree`), false, "with no thread named, only none, . and ~");
  assert.deepEqual(B.givenOf({ kind: "exec", command: "ls", cwd: "/Volumes/External/pill" }, false, "ls", own).fields, [["cwd", "/Volumes/External/pill"]]);
  assert.deepEqual(B.givenOf({ kind: "exec", command: "ls", cwd: `/home/user/.pill/node/threads/${own}/tree` }, false, "ls", own).fields, []);
});

test("a command or a label runs tests only when it says so: a folder named test is not a test run", () => {
  for (const yes of ["cargo test -p hub", "npm test", "npm run test:unit", "node --test-concurrency=1 --test a.mjs", "Ran node tests", "Running Rust tests", "pytest -q", "go test ./..."]) assert.equal(A.isTestRun(yes), true, yes);
  for (const no of ["mkdir test", "cd test", "cd tests && ls", "rm -rf test", "Read test/a.mjs", "cat tests/fixture.json"]) assert.equal(A.isTestRun(no), false, no);
  assert.equal(B.summary([item("mkdir test")]).line, "Ran a command");
});

test("an integration tool's card follows its tool id: narrated lines live, other tools never (M2)", () => {
  const cardsOf = (turns) => turns.find((t) => t.kind === "ag").blocks.filter((b) => b.kind === "integration_suggest" || b.kind === "integration_request");
  // (a) A narrated suggestion, running then done: its card comes with its first piece and moves on in place.
  const suggest = { category: "integration", tool_id: "integration_suggest" };
  let turns = B.read([start(1), act(2, 2, "Suggesting integrations", "running", suggest)]);
  assert.deepEqual(cardsOf(turns).map((c) => [c.kind, c.state]), [["integration_suggest", "running"]]);
  turns = B.read([start(1), act(2, 2, "Suggesting integrations", "running", suggest), act(3, 2, "Suggested integrations", "done", suggest), end(4)]);
  assert.deepEqual(cardsOf(turns).map((c) => [c.kind, c.state, c.seq]), [["integration_suggest", "done", 3]]);
  // (b) A narrated request for access, running then done, by its tool id with the Pill server's prefix.
  const request = { category: "integration", tool_id: "mcp__pill__integration_request_access" };
  turns = B.read([start(1), act(2, 2, "Asking for an integration", "running", request), act(3, 2, "Asked for an integration", "done", request), end(4)]);
  assert.deepEqual(cardsOf(turns).map((c) => [c.kind, c.state]), [["integration_request", "done"]]);
  // (c) A tool id decides alone: another tool's line never draws a card, whatever its words.
  assert.equal(B.integrationCardOf("Suggested integrations", "search"), null);
  assert.equal(B.integrationCardOf("Searched for integration_suggest", "search"), null);
  assert.equal(B.integrationCardOf("Suggested integrations", "integration_suggest"), "integration_suggest");
  assert.equal(B.integrationCardOf("Asked for an integration", "pill:integration_request_access"), "integration_request");
  turns = B.read([start(1), act(2, 2, "Searched for integration_suggest", "done", { category: "search", tool_id: "search" }), end(3)]);
  assert.deepEqual(cardsOf(turns), []);
  // (d) A call from before AN-2, no tool id: its label, running or done.
  assert.equal(B.integrationCardOf("Suggesting integrations"), "integration_suggest");
  assert.equal(B.integrationCardOf("Asking for an integration"), "integration_request");
  assert.equal(B.integrationCardOf("Suggested integrations", ""), "integration_suggest");
  assert.equal(B.integrationCardOf("pill: integration_suggest"), "integration_suggest");
});

// ── Wave AN-4: a turn that ended settles what it left running; AN-3's minor residuals (#16042) ─────────────────────────

const endAs = (seq, outcome) => ({ seq, at: seq, block: 0, turn: { mark: "ended", outcome } });
const steer = (seq, text) => ({ seq, at: seq, block: seq, entry: { kind: "message", from: { kind: "member", member: "mem_1" }, text } });
const agentCall = (seq, block, state, subagent) => act(seq, block, "Agent: Map the module", state, { category: "agent", tool_id: "Agent", subagent });
const ags = (pieces) => B.read(pieces).filter((t) => t.kind === "ag");
const actions = (turn) => turn.blocks.filter((b) => b.kind === "work").flatMap((b) => b.items.filter((i) => i.kind === "action"));

test("a line that ended without saying so reads in the settled past tense; a settled one, a thought or no verb, as it was", () => {
  const S = A.settleProgressiveLabel;
  const cases = {
    "Running Rust tests": "Ran Rust tests",
    "Reading blocks.ts": "Read blocks.ts",
    "Editing Thread.tsx": "Edited Thread.tsx",
    "Writing the notes": "Wrote the notes",
    "Rewinding the thread": "Rewound the thread",
    "Searching for TODO": "Searched for TODO",
    "Finding files": "Found files",
    "Building the web app": "Built the web app",
    "Posting to waves/active": "Posted to waves/active",
    "Sending a message": "Sent a message",
    "Taking a screenshot": "Took a screenshot",
    "Making a branch": "Made a branch",
    "Waiting on the build": "Waited on the build",
    "Using the browser": "Used the browser",
    "Agent: Reading src/lib.rs": "Agent: Reading src/lib.rs",
    "Re-running the suite": "Re-ran the suite",
    "Copying files": "Copied files",
    "Stopping the job": "Stopped the job",
    "Freeing memory": "Freed memory",
    "Committing the fix": "Committed the fix",
    "Playing the clip": "Played the clip",
    "String the beads": "String the beads",
    "Pending review": "Pending review",
    "running node tests": "ran node tests",
    "Running": "Ran",
    "Thinking": "Thinking",
    "Ran Rust tests": "Ran Rust tests",
    "Map the module": "Map the module",
    "Agent: Map the module": "Agent: Map the module",
    "Runner logs": "Runner logs",
    "": "",
  };
  for (const [label, want] of Object.entries(cases)) {
    assert.equal(S(label), want, label);
    assert.equal(S(S(label)), want, `settling twice changes nothing: ${label}`);
  }
});

test("the settling tables are the node's own, word for word (crates/node/src/action_label.rs)", () => {
  const rs = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/node/src/action_label.rs"), "utf8");
  const table = (name) => {
    const m = new RegExp(`const ${name}: &\\[[^\\]]*\\] = &\\[([\\s\\S]*?)\\n\\];`).exec(rs);
    assert.ok(m, `${name} is in action_label.rs`);
    return m[1];
  };
  const pairs = [...table("IRREGULAR").matchAll(/\("([a-z]+)",\s*"([a-z]+)"\)/g)].map((m) => [m[1], m[2]]);
  const words = (name) => [...table(name).matchAll(/"([a-z]+)"/g)].map((m) => m[1]);
  assert.ok(pairs.length > 50, `${pairs.length} irregular verbs read`);
  assert.deepEqual(A.SETTLE_IRREGULAR.map(([b, p]) => [b, p]), pairs);
  assert.deepEqual([...A.SETTLE_DOUBLES], words("DOUBLES"));
  assert.deepEqual([...A.NOT_PROGRESSIVE], words("NOT_PROGRESSIVE"));
  // The node's own examples settle the same here.
  assert.ok(rs.includes("`Reading x` → `Read x`"));
  assert.equal(A.settleProgressiveLabel("Reading x"), "Read x");
});

test("a turn that ends settles every action it left running: its line in the past tense, no spinner, no open run (AN-4 P2)", () => {
  // QA 4 (`plumbingAtWork`): a command and the harness's plumbing still running when the turn ends.
  const pieces = [
    start(1),
    think(2, 2, "**Running the tests**"),
    act(3, 3, "Read blocks.ts", "done", { category: "read", tool_id: "read_file" }),
    act(4, 4, "Running Rust tests", "running", { category: "run", tool_id: "exec" }),
    act(5, 5, "Waiting on the build", "running", { category: "other", tool_id: "wait_on_background", visibility: "internal" }),
  ];
  // While it runs, it runs: its spinner, its live end, its open run.
  const live = lastTurn(pieces);
  assert.equal(live.live, true);
  assert.deepEqual(actions(live).map((i) => [i.text, i.state]), [["Read blocks.ts", "done"], ["Running Rust tests", "running"], ["Waiting on the build", "running"]]);
  assert.equal(live.blocks.find((b) => b.kind === "work").open, true);
  assert.deepEqual(B.liveEnd(live), { block: "w2", item: "b4" });

  const ended = lastTurn([...pieces, end(6)]);
  assert.equal(ended.live, false);
  assert.deepEqual(actions(ended).map((i) => [i.text, i.state]), [["Read blocks.ts", "done"], ["Ran Rust tests", "done"], ["Waited on the build", "done"]]);
  assert.equal(ended.blocks.find((b) => b.kind === "work").open, false);
  assert.equal(B.liveEnd(ended), null);
  assert.equal(B.runningAbove(ended), null);
  // Its fold still says what it did, and never a failure.
  assert.equal(B.summary(ended.blocks.find((b) => b.kind === "work").items).line, "Read a file, ran tests");

  // As the node closes them (`entries.rs` `end_turn`): done only when the turn completed, else failed.
  const failed = lastTurn([...pieces, endAs(6, "failed")]);
  assert.deepEqual(actions(failed).map((i) => [i.text, i.state]), [["Read blocks.ts", "done"], ["Ran Rust tests", "failed"], ["Waited on the build", "failed"]]);
  for (const [outcome, want] of [["completed", "done"], ["interrupted", "failed"], ["failed", "failed"]]) assert.equal(actions(lastTurn([...pieces, endAs(6, outcome)]))[1].state, want, outcome);

  // The action's own end, should it still come after the turn's, says how it went.
  const late = lastTurn([...pieces, end(6), act(7, 4, "Ran Rust tests", "failed", { category: "run", tool_id: "exec" })]);
  assert.deepEqual(actions(late).map((i) => i.state), ["done", "failed", "done"]);
});

test("a turn a steer split settles in every part, and a part above a steer still runs until the turn ends (AN-4 P2)", () => {
  const pieces = [start(1), steer(2, "go"), act(3, 3, "Running Rust tests", "running", { category: "run", tool_id: "exec" }), steer(4, "also lint"), think(5, 5, "lint too"), act(6, 6, "Running the linter", "running", { category: "run", tool_id: "exec" })];
  // Before the end: the part above the steer still draws its command as running (what `runningAbove` reads).
  let parts = ags(pieces);
  assert.equal(parts.length, 2);
  assert.equal(parts[0].head, parts[1].head);
  assert.equal(actions(parts[0])[0].state, "running");
  assert.equal(parts[1].live, true);
  assert.deepEqual(B.liveEnd(parts[1]), { block: "w5", item: "b6" });

  parts = ags([...pieces, end(7)]);
  assert.deepEqual(parts.map((p) => actions(p).map((i) => [i.text, i.state])), [[["Ran Rust tests", "done"]], [["Ran the linter", "done"]]]);
  assert.deepEqual(parts.map((p) => p.blocks.find((b) => b.kind === "work").open), [false, false]);
  assert.deepEqual(parts.map((p) => B.runningAbove(p)), [null, null]);

  // A turn that ends right after a steer (its last part is the one above the steer) settles it too.
  const short = ags([start(1), steer(2, "go"), act(3, 3, "Running Rust tests", "running", { category: "run" }), steer(4, "stop"), end(5)]);
  assert.deepEqual(actions(short[0]).map((i) => [i.text, i.state]), [["Ran Rust tests", "done"]]);
  assert.equal(B.runningAbove(short[0]), null);
});

test("a turn that ends never settles a subagent still working past it, nor a helper thread (AN-4 P2, #21208)", () => {
  // The node's own shape (`entries.rs` `end_turn`): a call that never returned is closed before the turn ends, so a
  // call still running (open) at `ended` is a background subagent's whose call returned and that works on. Its run at
  // the top says no state of its own (`SubagentRun.state`): it stands as its call does.
  const run = () => ({ id: "r0", task: "Map the module", steps: 4, failed: 0, last: "Reading src/part4.rs", children: [{ id: "r1", task: "Scan", steps: 1, failed: 0, last: "Running the scan", state: "running", children: [{ id: "r2", task: "Deep", steps: 0, failed: 0, state: "queued" }] }, { id: "r3", task: "Done one", steps: 2, failed: 1, state: "failed" }] });
  const helper = { seq: 3, at: 3, block: 3, entry: { kind: "helper", thread: "thr_01M9QGPYYYV4YKFTQWQTQKZ1AH", state: "running" } };
  const pieces = [start(1), agentCall(2, 2, "running", run()), helper];
  const live = lastTurn(pieces);
  const card = live.blocks.find((b) => b.kind === "agent");
  assert.equal(card.item.state, "running");
  assert.equal(card.background, undefined);
  assert.equal(B.subagentMode(card.item, card.run, true, card.background), "holds", "while its turn runs, a call that runs holds it");

  for (const outcome of ["completed", "interrupted", "failed"]) {
    const ended = lastTurn([start(1), agentCall(2, 2, "running", run()), helper, endAs(4, outcome)]);
    const bg = ended.blocks.find((b) => b.kind === "agent");
    // Still working: its call, its line in the present tense, its nested runs, as the node said them.
    assert.deepEqual([bg.item.text, bg.item.state, bg.background], ["Agent: Map the module", "running", true], outcome);
    assert.equal(bg.run.state, undefined, outcome);
    assert.equal(bg.run.last, "Reading src/part4.rs", outcome);
    assert.deepEqual([bg.run.children[0].state, bg.run.children[0].last, bg.run.children[0].children[0].state, bg.run.children[1].state], ["running", "Running the scan", "queued", "failed"], outcome);
    // In the background, whether or not the thread runs: never the turn's live end, never "Waiting on a sub-agent".
    assert.equal(B.subagentMode(bg.item, bg.run, false, bg.background), "background", outcome);
    assert.equal(B.subagentMode(bg.item, bg.run, true, bg.background), "background", outcome);
    assert.equal(B.runningAbove(ended), null, outcome);
    const tray = B.backgroundOf([ended], [], () => ({ state: "running", title: "", role: "", made: false, project: null }), {}, false, false).filter((i) => i.kind === "subagent");
    assert.deepEqual(tray.map((i) => [i.name, i.state, i.block]), [["Map the module", "running", bg.key]], outcome);
    // A helper thread is its own thread: its row says how it is, never its parent's turn.
    assert.equal(ended.blocks.find((b) => b.kind === "helper").state, "running", outcome);
  }

  // The next turn starts and runs: it is still in the background (no turn of its own to hold), never settled.
  const later = ags([start(1), agentCall(2, 2, "running", run()), endAs(3, "completed"), start(4), act(5, 5, "Reading blocks.ts", "running", { category: "read" })]);
  const kept = later[0].blocks.find((b) => b.kind === "agent");
  assert.deepEqual([kept.item.state, kept.run.last, kept.background], ["running", "Reading src/part4.rs", true]);
  assert.equal(B.subagentMode(kept.item, kept.run, true, kept.background), "background");
  assert.deepEqual(B.backgroundOf(later, [], () => ({}), {}, true, false).map((i) => i.key), [`run:${kept.key}`]);

  // Once it ends, the node says its call again in its place, done: settled, out of the background.
  const over = lastTurn([start(1), agentCall(6, 2, "done", { ...run(), last: "Read src/part4.rs", children: [] }), endAs(3, "completed")]).blocks.find((b) => b.kind === "agent");
  assert.deepEqual([over.item.state, over.background], ["done", undefined]);
  assert.equal(B.subagentMode(over.item, over.run, false, over.background), null);

  // A call the node closed as its turn ended (it never returned): settled as the node said it, the run with it.
  const closed = lastTurn([start(1), agentCall(4, 2, "done", { id: "r0", task: "Map the module", steps: 4, failed: 0, last: "Read src/part4.rs", children: [{ id: "r1", task: "Scan", state: "done", last: "Ran the scan" }] }), helper, endAs(5, "completed")]).blocks.find((b) => b.kind === "agent");
  assert.deepEqual([closed.item.state, closed.background, closed.run.last, closed.run.children[0].state], ["done", undefined, "Read src/part4.rs", "done"]);
  assert.equal(B.subagentMode(closed.item, closed.run, false, closed.background), null);

  // A run from before the node left the top's state out (call done, run running) is in the background too, untouched.
  const older = lastTurn([start(1), agentCall(2, 2, "done", { id: "rb", task: "Scan the repo", steps: 2, failed: 0, last: "Reading src/a.rs", state: "running", children: [{ id: "rc", task: "Deep", state: "running" }] }), end(3)]).blocks.find((b) => b.kind === "agent");
  assert.deepEqual([older.item.state, older.run.state, older.run.last, older.run.children[0].state], ["done", "running", "Reading src/a.rs", "running"]);
  assert.equal(B.subagentMode(older.item, older.run, false, older.background), "background");
});

test("a turn that never said it ended is over once the next one starts: nothing of it left running or live (AN-4 P2)", () => {
  const run = { id: "r0", task: "Map the module", steps: 1, failed: 0, last: "Reading src/part1.rs", children: [{ id: "r1", task: "Scan", steps: 1, failed: 0, last: "Running the scan", state: "running", children: [{ id: "r2", task: "Deep", state: "queued" }] }] };
  const parts = ags([start(1), act(2, 2, "Running Rust tests", "running", { category: "run" }), agentCall(3, 3, "running", run), start(4), act(5, 5, "Reading blocks.ts", "running", { category: "read" })]);
  assert.equal(parts.length, 2);
  assert.equal(parts[0].live, false);
  // Never said to complete: failed, as the node closes a turn it cannot say completed.
  assert.deepEqual(actions(parts[0]).map((i) => [i.text, i.state]), [["Ran Rust tests", "failed"]]);
  // Its subagent's call still said it ran, with no end said for its turn: nothing closed it, so it is settled, its run
  // and theirs too, and it is never in the background (#21208).
  const lost = parts[0].blocks.find((b) => b.kind === "agent");
  assert.deepEqual([lost.item.state, lost.background, lost.run.last], ["failed", undefined, "Read src/part1.rs"]);
  assert.deepEqual([lost.run.children[0].state, lost.run.children[0].last, lost.run.children[0].children[0].state], ["failed", "Ran the scan", "failed"]);
  assert.equal(B.subagentMode(lost.item, lost.run, true, lost.background), null);
  assert.deepEqual(B.backgroundOf(parts, [], () => ({}), {}, true, false), []);
  // The turn that runs now keeps its spinner.
  assert.equal(parts[1].live, true);
  assert.deepEqual(actions(parts[1]).map((i) => [i.text, i.state]), [["Reading blocks.ts", "running"]]);
});

test("an irregular verb whose base ends in -e says the same in every tense (AN-4 M-1)", () => {
  const same = [
    ["Write docs", "Wrote docs"],
    ["Make the build", "Made the build"],
    ["Take a screenshot", "Took a screenshot"],
    ["Give it a name", "Gave it a name"],
    ["Leave a note", "Left a note"],
    ["See the log", "Saw the log"],
    ["Feed the queue", "Fed the queue"],
    ["Feeding the queue", "Fed the queue"],
    ["Writing docs", "Wrote docs"],
    ["Run node tests", "Ran node tests"],
    ["Stop the job", "Stopped the job"],
    ["Press Return", "Pressed Return"],
    ["Pressing Return", "Pressed Return"],
    ["Process the queue", "Processed the queue"],
    ["Processes the queue", "Processed the queue"],
    ["Dismiss the ask", "Dismissed the ask"],
    ["Dismissing the ask", "Dismissed the ask"],
  ];
  for (const [a, b] of same) assert.equal(A.sameSaying(a, b), true, `${a} / ${b}`);
  for (const [a, b] of [["Write docs", "Read docs"], ["Make the build", "Take the build"], ["See the log", "Sent the log"]]) assert.equal(A.sameSaying(a, b), false, `${a} / ${b}`);
  assert.deepEqual(B.givenOf({ kind: "exec", command: "x", description: "Write the notes" }, false, "Wrote the notes").fields, []);
});

test("a file a heredoc writes is never a job's title; only a well-known command in it names one (AN-4 M-2)", () => {
  const H = B.jobLabel;
  assert.equal(H('cat > config.json <<EOF\n{"a": 1}\nEOF'), "cat > config.json");
  assert.equal(H("cat > notes.md <<'EOF'\nRelease notes for 0.1\nEOF\n./publish.sh"), "./publish.sh");
  assert.equal(H("tee notes.md <<EOF\nShip it\nEOF\n./publish.sh --dry-run"), "./publish.sh --dry-run");
  // A script written out and then run is still named by what it does.
  assert.equal(H("cat > /tmp/run.sh <<'EOF'\ncargo clippy\nEOF\nbash /tmp/run.sh"), "Check Rust lints");
  // A shell's own heredoc is script: read as commands.
  assert.equal(H("bash -s <<'EOF'\n./scripts/x.sh --fast\nEOF"), "./scripts/x.sh --fast");
});

test("a wait is a job's title only when nothing else runs (AN-4 M-3)", () => {
  const H = B.jobLabel;
  assert.equal(H("sleep 5 && ./custom.sh"), "./custom.sh");
  assert.equal(A.namedJobTitle("sleep 5 && ./custom.sh"), null, "drawn as the command it runs");
  assert.equal(H("sleep 5\n./custom.sh --go"), "./custom.sh --go");
  assert.equal(H("sleep 30 && cargo test"), "Run Rust tests");
  assert.equal(H("sleep 30"), "Wait");
  assert.equal(H("set -e\nsleep 30"), "Wait");
});

test("a job with no command to show is titled in words, never as code; env's options and their values go (AN-4 M-4)", () => {
  const jobs = B.bgJobs([
    { id: "j1", command: "", state: "running", at: 1 },
    { id: "j2", command: "set -euo pipefail", state: "running", at: 2 },
    { id: "j3", command: "env -u HOME cargo build", state: "running", at: 3 },
    { id: "j4", command: "./scripts/release.sh --dry-run", state: "running", at: 4 },
    { id: "j5", command: "sleep 5 && ./custom.sh", state: "running", at: 5 },
  ]);
  const items = B.backgroundOf([], jobs, () => ({ state: "done", name: "", made: false, project: null }), {}, true, false);
  assert.deepEqual(items.map((i) => [i.name, i.code]), [
    ["A command", false],
    ["A command", false],
    ["Build Rust code", false],
    ["./scripts/release.sh --dry-run", true],
    ["./custom.sh", true],
  ]);
  assert.equal(A.jobTitleIsCode(""), false);
  const H = B.jobLabel;
  assert.equal(H("env -u HOME cargo build"), "Build Rust code");
  assert.equal(H("env -u HOME ./x.sh"), "./x.sh");
  assert.equal(H("env --unset=HOME -i FOO=1 ./x.sh"), "./x.sh");
  assert.equal(H("env -C pill/client/app npm run build"), "Build the web app");
  assert.ok(!/HOME/.test(H("env -u HOME make")), H("env -u HOME make"));
});

test("a kebab-case tool and a server named for its tool read as calls; a status line never does (AN-4 M-5)", () => {
  assert.deepEqual(A.serverTool("context7: resolve-library-id"), { server: "context7", tool: "resolve-library-id" });
  assert.deepEqual(A.serverTool("fetch: fetch"), { server: "fetch", tool: "fetch" });
  for (const prose of ["build: failed", "tests: passed", "lint: ok", "deploy: done", "ci: green", "status: running"]) {
    assert.equal(A.serverTool(prose), null, prose);
    assert.equal(A.cleanActionLabel(prose, "done"), prose, prose);
    assert.notEqual(A.inferLegacyCategory(prose), "integration", prose);
  }
  const Cl = A.cleanActionLabel;
  assert.equal(Cl("context7: resolve-library-id"), "Used Context7 resolve library id");
  assert.equal(Cl("fetch: fetch"), "Used Fetch");
  assert.equal(A.inferLegacyCategory("context7: resolve-library-id"), "integration");
  // A server named for its one tool is that tool's kind.
  assert.equal(A.inferLegacyCategory("fetch: fetch"), "web");
  assert.equal(A.inferLegacyCategory("search: search"), "search");
  // A hyphenated tool reads the same in both forms.
  assert.equal(Cl("mcp__context7__resolve-library-id"), "Used Context7 resolve library id");
  assert.equal(Cl("mcp:context7:resolve-library-id"), "Used Context7 resolve library id");
  // What stood before stands: a tool and what it was given, prose, a browser server.
  assert.equal(A.serverTool("wiki_read: rules"), null);
  assert.equal(Cl("betterstack: query"), "Used Betterstack query");
  assert.equal(A.inferLegacyCategory("dia: navigate"), "browser");
});

test("an Antigravity call to a Pill tool by its prefixed name reads as that tool on every surface", () => {
  // Antigravity names Pill's tools with their server put on (`mcp_pill_thread_create`, `pill_thread_create`,
  // `pill.board_read`): the bare tool id is the tool's own; a tool whose own name starts so keeps it.
  for (const [id, bare] of [
    ["mcp_pill_thread_create", "thread_create"],
    ["pill_thread_create", "thread_create"],
    ["pill.board_read", "board_read"],
    ["mcp__pill__item_file", "item_file"],
    ["pill: item_file", "item_file"],
    ["pill_cua_click", "pill_cua_click"],
    ["pill_cua", "pill_cua"],
    ["pill_router_connect", "pill_router_connect"],
    ["mcp_pill_cua_click", "mcp_pill_cua_click"],
    ["mcp_pill_router_status", "mcp_pill_router_status"],
    ["thread_create", "thread_create"],
  ]) assert.equal(A.bareToolId(id), bare, id);
  // Its kind, by its tool id, even where a node before the fix said `other` for it.
  assert.equal(A.inferLegacyCategory("Used pill thread create", "pill_thread_create"), "thread");
  assert.equal(A.effectiveCategory({ text: "Used pill thread create", category: "other", toolId: "pill_thread_create" }), "thread");
  assert.equal(A.effectiveCategory({ text: "Used mcp pill board read", category: "other", toolId: "mcp_pill_board_read" }), "board");
  assert.equal(A.effectiveCategory({ text: "Clicked Save", category: "other", toolId: "mcp_pill_cua_click" }), "other", "a node's word stands for a tool not Pill's");
  assert.equal(A.effectiveCategory({ text: "Used frob", category: "other", toolId: "frob_widget" }), "other", "an unprefixed tool keeps the node's word");
  assert.equal(A.inferLegacyCategory("whatever", "mcp_pill_cua_click"), "browser");
  assert.equal(A.inferLegacyCategory("whatever", "mcp_dia_dia_navigate"), "browser");
  assert.equal(A.inferLegacyCategory("whatever", "mcp_perplexity_perplexity_search"), "web");
  // A run of them is told by kind, never "ran N steps".
  const run = [
    { text: "Used pill thread create", category: "other", toolId: "pill_thread_create" },
    { text: "Used pill thread create", category: "other", toolId: "mcp_pill_thread_create" },
  ];
  assert.doesNotMatch(A.summarizeActions(run), /ran \d+ steps|ran a step/);
  // A creating call is matched through the prefix, so its chips stay.
  assert.equal(E.creatingTool("Used pill thread create", "pill_thread_create"), "thread_create");
  assert.equal(E.creatingTool("Used pill thread create", "mcp_pill_thread_create"), "thread_create");
});
