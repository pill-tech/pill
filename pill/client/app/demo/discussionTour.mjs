// One long discussion with a project's Hive, told as real work reads: questions and answers in several turns, runs of
// actions in the action language, helpers, a sub-agent, a second opinion, a question to another thread, changed files,
// tables, a compaction and a turn that is still at work. For looking at the reading surface with production density
// (test/discussions-ux-browser.test.mjs). All of it made up; names follow the rich seed's (demo/rich.mjs).

/** The discussion's title, and what the member says in it, oldest first. */
export const TOUR_TITLE = "Same-day payouts go-live";
export const TOUR = [
  "Batch 4471 failed at the bank last night. Find out why, get it fixed, and tell me what it means for Friday's go-live.",
  "Did any merchant get paid twice?",
  "Before we ship the retry, get a second opinion on it. I don't want a double payout on launch day.",
  "Good. Put it behind a flag and write the incident note.",
  "What's still open before Friday, owner by owner?",
  "Replay all of March through the patched encoder and keep me posted.",
];

/** What keeps a helper of the tour at work: sent to its thread, its turn is held on its last step. */
export const TOUR_HELPERS = {
  "Patch the bank file encoder": "Address the review and push the fix.",
  "Replay March bank files": "Carry on with the rest of March.",
};

/** The one that has finished, as the first answer says: asked for its finding, it says it and rests. */
export const TOUR_FOUND = ["Trace failed batch 4471", "Say what broke the file, in a line."];

const done = (label, category, tool_id, more = {}) => ({ kind: "action", label, state: "done", category, tool_id, ...more });
const say = (block, text) => ({ block, wait_ms: 40, entry: { kind: "text", text } });
const think = (block, text) => ({ block, wait_ms: 40, entry: { kind: "thinking", text } });
const read = (block, path, lines = 180) => ({ block, wait_ms: 30, entry: done(`Read ${path.split("/").pop()}`, "read", "read_file"), detail: { tool: "readFile", input: { kind: "readFile", path }, output: `${path}: ${lines} lines` } });
const edit = (block, path, was, now) => ({ block, wait_ms: 30, entry: done(`Edited ${path.split("/").pop()}`, "edit", "edit_file"), detail: { tool: "editFile", input: { kind: "editFile", path, old_string: was, new_string: now }, output: "Edited 1 place" } });
const ran = (block, label, command, output, exit_code = 0) => ({ block, wait_ms: 30, entry: { ...done(label, "run", "exec"), state: exit_code ? "failed" : "done" }, detail: { tool: "exec", input: { kind: "exec", command }, output, exit_code } });
const searched = (block, label, pattern, output) => ({ block, wait_ms: 30, entry: done(label, "search", "search"), detail: { tool: "search", input: { kind: "search", pattern }, output } });
const plumbing = (block, label, tool_id) => ({ block, wait_ms: 20, entry: done(label, "other", tool_id, { visibility: "internal" }), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: tool_id, input: {} }, output: "ok" } });
const table = (head, rows) => `| ${head.join(" | ")} |\n|${head.map(() => "---").join("|")}|\n${rows.map((r) => `| ${r.join(" | ")} |`).join("\n")}`;

const agentCall = (block, id, task, prompt, state, steps, last, trace, output) => ({
  block,
  wait_ms: 40,
  entry: { kind: "action", label: `Agent: ${task}`, state: state === "running" ? "running" : "done", category: "agent", tool_id: "Agent", subagent: { id, task, steps, failed: 0, last, state } },
  detail: { tool: "unknown", input: { kind: "unknown", name: "Agent", input: { description: task, prompt, subagent_type: "Explore" } }, ...(output ? { output } : {}), ...(trace ? { subagent_trace: trace } : {}) },
});

const LEDGER_TRACE = [
  { kind: "prompt", text: "Check every payout in batch 4471 against the ledger and list any reference paid more than once." },
  { kind: "tool_call", callId: "s1", label: "Read ledger schema", tool: "read_file", category: "read", input: { kind: "readFile", path: "payouts/ledger/schema.sql" } },
  { kind: "tool_result", callId: "s1", text: "142 lines" },
  { kind: "tool_call", callId: "s2", label: "Queried duplicate references", tool: "exec", category: "run", input: { kind: "exec", command: "psql -f checks/duplicate_references.sql" } },
  { kind: "tool_result", callId: "s2", text: "0 rows" },
  { kind: "reply", text: "No reference in batch 4471 appears twice. 312 payouts, 312 unique references." },
  { kind: "done", status: "completed", text: "" },
];

/** The steps of the turn that answers `text`, or null when it is none of the tour's. `thread(title)` gives an id. */
export function tourWork(text, member, lookup) {
  const t = String(text ?? "").trim();
  const n = TOUR.indexOf(t);
  const held = Object.entries(TOUR_HELPERS).find(([, words]) => words === t)?.[0];
  const found = t === TOUR_FOUND[1];
  if (n < 0 && !held && !found) return null;
  const me = { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: t } };
  const helper = (block, title, state) => {
    const id = lookup.thread(title);
    return id ? [{ block, wait_ms: 40, entry: { kind: "helper", thread: id, state } }] : [];
  };
  if (found) return [me, say("w1", 'Line 88 is "Harbourline Trading & General Contracting LLC", 45 characters. The encoder pads to 35 but never truncates.')];
  if (held)
    return held.startsWith("Patch")
      ? [me, say("w1", "Both review comments are in. Names are cut on a rune boundary, and the width sits in one constant."), { block: "x1", open: true, wait_ms: 40, entry: { kind: "action", label: "Running the payout tests", state: "running", category: "run", tool_id: "exec" }, detail: { tool: "exec", input: { kind: "exec", command: "go test ./payouts/..." } } }]
      : [me, say("w1", "18 of 31 replayed, all byte-identical but the two with long names, which now pass the bank's validator."), { block: "x1", open: true, wait_ms: 40, entry: { kind: "action", label: "Replaying 19 March", state: "running", category: "run", tool_id: "exec" }, detail: { tool: "exec", input: { kind: "exec", command: "bankfile replay --from 2026-03-19" } } }];
  const now = Date.now();
  if (n === 0)
    return [
      me,
      think("t1", "**Splitting the question**\n\nWhy the bank rejected the file, whether money moved, and what that does to Friday. The trace and the fix can run side by side."),
      plumbing("p1", "Loaded the Pill tools", "tool_find"),
      read("r1", "payouts/bankfile/encode.go", 214),
      read("r2", "payouts/bankfile/encode_test.go", 131),
      read("r3", "payouts/batch/batch.go", 388),
      searched("s1", "Searched for field width", "nameWidth|width int", "encode.go:42\nencode.go:88\nencode.go:91"),
      ran("x1", "Ran the bank validator", "bankfile validate out/4471.txt", "line 88: field 7 starts at col 36, expected col 35", 1),
      ...helper("h1", "Trace failed batch 4471", "done"),
      ...helper("h2", "Patch the bank file encoder", "running"),
      ...helper("h3", "Replay March bank files", "running"),
      say(
        "w1",
        "Found it. A merchant name over 35 characters pushed the amount one column right, so the bank read **AED 1,240.00** as **12,400.0** and rejected the whole file.\n\n" +
          table(["Question", "Answer"], [["Did money move?", "No, the bank rejected all 312 payouts"], ["Is it fixed?", "Yes, names are cut at 35 characters"], ["Could March repeat it?", "Being replayed now, 31 files"], ["Is Friday at risk?", "Not if the replay is clean by Thursday"]]) +
          "\n\nTwo helpers are still at work: the encoder patch is in review, and the March replay starts from it.",
      ),
      { block: "c1", wait_ms: 40, entry: { kind: "changes", summary: "Changed 3 files", restore_point: "before-turn", files: [{ path: "payouts/bankfile/encode.go", status: "M", added: 9, removed: 3 }, { path: "payouts/bankfile/encode_test.go", status: "M", added: 28, removed: 0 }, { path: "payouts/bankfile/width.go", status: "A", added: 14, removed: 0 }] } },
    ];
  if (n === 1)
    return [
      me,
      agentCall("a1", "run_tour1", "Check the ledger for repeats", "Check every payout in batch 4471 against the ledger and list any reference paid more than once.", "done", 2, "Queried duplicate references", LEDGER_TRACE, "No reference in batch 4471 appears twice."),
      say("w1", "No. All 312 payouts carry a unique reference, and batch 4471 never left our side. The bank's receipt says the same."),
    ];
  if (n === 2)
    return [
      me,
      read("r1", "payouts/batch/retry.go", 162),
      { block: "k1", wait_ms: 40, entry: { kind: "consult", consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJ9", model: "gpt-6.1-sol", harness: "codex", effort: "xhigh", role_name: "Reviewer", question: "A rejected payout batch is retried with the same batch ID after 10, 20 and 30 minutes. Can any path pay a merchant twice?", read_only: true, blocking: true, state: "done", started_at: now - 74_000, duration_ms: 72_000, answer: "Safe on one condition. The bank dedupes on batch ID, so a retry of the **same** file cannot pay twice. A retry after the batch is edited can: the ID stays, the contents change.\n\nFreeze the batch once it is first sent, and reject any edit after that." } },
      ...(lookup.thread("Patch the bank file encoder")
        ? [{ block: "q1", wait_ms: 40, entry: { kind: "peer_ask", ask_id: "pask_tour1", direction: "outgoing", peer_thread: lookup.thread("Patch the bank file encoder"), peer_label: "Patch the bank file encoder", peer_role: "Workhorse", question: "Does anything edit a batch after its first send?", blocking: true, asked_at: now - 40_000, wait_ms: 300_000, woke: true, state: "answered", answer: "One place: support can remove a payout from a queued batch. I can lock that once `sent_at` is set.", answered_at: now - 6_000 } }]
        : []),
      say("w1", "One gap, now closed. A retry of the same file is safe because the bank dedupes on batch ID, but support could edit a queued batch between tries.\n\n1. A batch is frozen the moment it is first sent.\n2. Removing a payout after that opens a new batch with a new ID.\n3. The retry worker refuses a batch whose contents changed.\n\nThe test that edits a batch between two sends now fails on the old code and passes on the new."),
      ran("x1", "Ran the payout tests", "go test ./payouts/...", "ok  payouts/batch  2.114s\nok  payouts/bankfile  0.482s\n217 passed"),
    ];
  if (n === 3)
    return [
      me,
      edit("e1", "payouts/flags/flags.go", "", 'Retry = flag.New("payouts.retry", false)'),
      edit("e2", "payouts/batch/retry.go", "func (w *Worker) Retry(b Batch) error {", "func (w *Worker) Retry(b Batch) error {\n\tif !flags.Retry.On(b.Merchant) {\n\t\treturn nil\n\t}"),
      ran("x1", "Ran the payout tests", "go test ./payouts/...", "219 passed"),
      { block: "b1", wait_ms: 30, entry: done("Posted to payments/launch", "board", "board_post"), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "board_post", input: { channel: "payments/launch", body: "Retry is behind payouts.retry, off." } }, output: "Posted" } },
      { block: "f1", wait_ms: 30, entry: done("Committed the retry flag", "run", "exec"), detail: { tool: "exec", input: { kind: "exec", command: "git commit -am 'payouts: retry behind a flag'" }, output: "[retry-flag 4c1d9e2] payouts: retry behind a flag", exit_code: 0 } },
      say("w1", "The retry sits behind `payouts.retry`, off for everyone. The incident note is ready to read: what happened, who saw it, and the two changes that stop it.\n\n> No merchant was paid late or twice. 312 payouts moved to the next morning's file."),
      { block: "c1", wait_ms: 40, entry: { kind: "changes", summary: "Changed 2 files", restore_point: "before-turn", files: [{ path: "payouts/flags/flags.go", status: "M", added: 6, removed: 0 }, { path: "payouts/batch/retry.go", status: "M", added: 21, removed: 4 }] } },
    ];
  if (n === 4)
    return [
      me,
      { block: "o1", wait_ms: 30, entry: done("Read the outcome's open tasks", "task", "items_list"), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "items_list", input: {} }, output: "5 open" } },
      say(
        "w1",
        "Five things, two of them yours.\n\n" +
          table(["Open", "Owner", "Due", "State"], [["Approve the encoder deploy", "You", "Wed", "Waiting"], ["Pick the retry window", "You", "Wed", "Waiting"], ["March replay, 31 files", "Workhorse", "Thu", "18 done"], ["Freeze sent batches", "Workhorse", "Thu", "In review"], ["Page on a missed cut-off", "Ops", "Fri", "Not started"]]) +
          "\n\nFriday holds if the replay is clean by Thursday noon. If it isn't, we launch with AED and SAR only, which is 82% of volume.",
      ),
    ];
  // Still at work: what it has said so far, a sub-agent and a command running, and nothing more for a long while.
  return [
    me,
    think("t1", "**Replaying in order**\n\nOldest first, so a failure shows where the width bug began."),
    read("r1", "payouts/bankfile/testdata/march/index.json", 31),
    ran("x1", "Built the patched encoder", "go build ./cmd/bankfile", "", 0),
    ran("x2", "Replayed 1 to 9 March", "bankfile replay --from 2026-03-01 --to 2026-03-09", "9 of 9 identical"),
    say("w1", "The first nine files are byte-identical. The two with long names come up on the 14th and the 22nd."),
    { ...agentCall("a1", "run_tour2", "Compare the long-name files", "Diff 14 and 22 March against the bank's spec, field by field.", "running", 3, "Read spec/iso-row.md"), open: true },
    { block: "x3", open: true, wait_ms: 200, entry: { kind: "action", label: "Replaying 10 to 31 March", state: "running", category: "run", tool_id: "exec" }, detail: { tool: "exec", input: { kind: "exec", command: "bankfile replay --from 2026-03-10 --to 2026-03-31" } } },
  ];
}
