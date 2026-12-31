// One turn whose actions show the native drawers (src/thread/actionUi): a pull request list, code found, changed and
// tested, the web searched, records read from an integration nothing here knows (Cloudflare, AWS), one that failed, an
// email and a text sent, a post and a job; tests that failed, a subagent's run, and a script of three calls. All of it
// made up; the pages the search found are public ones. Told by the demo's node as a harness's would tell it: each
// action's line with its hint (`row_hint`), and beside it what it was given and what came back, in the shapes the hub
// answers with (`ran`, `integration_exec`'s; `posted`, a board post's).
//
// PILL_DEMO_NATIVE_REPO: the repository the pull requests are listed from (`owner/name`), for a picture of a member's own.

/** The words in the message that ask for this turn. */
export const NATIVE_ACTIONS_ASK = "ready for the settlement release";
/** The turn's last words: it is all told once these are in. */
export const NATIVE_ACTIONS_END = "Ready to merge once **#771** is reviewed. The load test is running in its sandbox.";
/** Its subagent's run, as its address names it (`/in/<run>`). */
export const NATIVE_ACTIONS_RUN = "run_na1";

const REPO = /^[\w.-]+\/[\w.-]+$/.test(process.env.PILL_DEMO_NATIVE_REPO ?? "") ? process.env.PILL_DEMO_NATIVE_REPO : "northwind/trading-core";
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/** [number, state, draft, head, how long ago, title] */
const PULLS = [
  [772, "OPEN", true, "4f2a91c", 38 * MIN, "Settle partial fills in the quote asset's own scale"],
  [771, "OPEN", false, "b81d03e", 2 * HOUR, "Round half to even when a fill settles"],
  [769, "OPEN", false, "0c97e4a", 5 * HOUR, "Reject a cancel that arrives after the match"],
  [768, "MERGED", false, "e6135bd", 9 * HOUR, "Keep the risk engine's margin cache per account"],
  [766, "MERGED", false, "7a40f2c", 21 * HOUR, "Order book snapshot: write the depth it was asked for"],
  [765, "CLOSED", false, "93be1d7", 1.2 * DAY, "Try a lock-free price ladder"],
  [763, "MERGED", false, "2d8c6a0", 1.6 * DAY, "Post-only orders never cross on a replace"],
  [760, "MERGED", false, "f05e739", 2.3 * DAY, "Fee tiers read from the ledger, not the config"],
  [758, "MERGED", false, "a1c4870", 3.1 * DAY, "Name the instrument in every reject"],
  [757, "MERGED", false, "68df2b5", 3.4 * DAY, "Replay: skip a sequence it has already applied"],
  [754, "MERGED", false, "c3907ea", 4.2 * DAY, "Bound the WebSocket send queue per session"],
  [751, "MERGED", false, "5be82f4", 5.5 * DAY, "Time in force: expire at the venue's midnight"],
  [749, "MERGED", false, "d7164c9", 6.1 * DAY, "Matching engine benchmarks on the CI runner"],
  [746, "MERGED", false, "1e93a6b", 7.8 * DAY, "Drop the v1 settlement path"],
];

/** A patch's hunks, each at its line in the file before, their headers counted from their lines. */
const hunks = (list) => {
  let moved = 0;
  return list.map(([at, lines]) => {
    const was = lines.filter((l) => l[0] !== "+").length;
    const is = lines.filter((l) => l[0] !== "-").length;
    const head = `@@ -${at},${was} +${at + moved},${is} @@`;
    moved += is - was;
    return [head, ...lines].join("\n");
  });
};
const PATH = "crates/settlement/src/rounding.rs";
const PATCH = [
  `--- a/${PATH}`,
  `+++ b/${PATH}`,
  ...hunks([[1, [
    " use rust_decimal::Decimal;",
    "-use rust_decimal::RoundingStrategy::MidpointAwayFromZero;",
    "+use rust_decimal::RoundingStrategy::MidpointNearestEven;",
    " ",
    "+use crate::fill::{Fill, SettleError};",
    " use crate::ledger::Entry;",
    " ",
    "-/// Rounds a settled amount to two places.",
    "-pub fn settle(amount: Decimal) -> Decimal {",
    "-    amount.round_dp_with_strategy(2, MidpointAwayFromZero)",
    "+/// Rounds a settled amount to the quote asset's own scale, half to even.",
    "+pub fn settle(amount: Decimal, scale: u32) -> Decimal {",
    "+    amount.round_dp_with_strategy(scale, MidpointNearestEven)",
    " }",
  ]],
  [24, [
    " impl Entry {",
    "-    pub fn from_fill(price: Decimal, quantity: Decimal) -> Self {",
    "-        let amount = settle(price * quantity);",
    "-        Self { amount, residue: Decimal::ZERO }",
    "+    pub fn from_fill(fill: &Fill) -> Result<Self, SettleError> {",
    "+        let exact = fill",
    "+            .price",
    "+            .checked_mul(fill.quantity)",
    "+            .ok_or(SettleError::Overflow(fill.id))?;",
    "+        let amount = settle(exact, fill.quote.scale);",
    "+        Ok(Self { amount, residue: exact - amount })",
    "     }",
    " }",
  ]],
  [58, [
    " #[cfg(test)]",
    " mod tests {",
    "     use super::*;",
    "     use rust_decimal_macros::dec;",
    " ",
    "     #[test]",
    "     fn a_half_cent_is_rounded() {",
    "-        assert_eq!(settle(dec!(1.005)), dec!(1.01));",
    "+        assert_eq!(settle(dec!(1.005), 2), dec!(1.00));",
    "     }",
    "+",
    "+    #[test]",
    "+    fn a_half_goes_to_the_even_neighbour() {",
    "+        assert_eq!(settle(dec!(0.125), 2), dec!(0.12));",
    "+        assert_eq!(settle(dec!(0.135), 2), dec!(0.14));",
    "+    }",
    "+",
    "+    #[test]",
    "+    fn the_quote_asset_says_the_scale() {",
    "+        assert_eq!(settle(dec!(1.00000005), 7), dec!(1.0000000));",
    "+        assert_eq!(settle(dec!(1.23456789), 8), dec!(1.23456789));",
    "+    }",
    "+",
    "+    #[test]",
    "+    fn partial_fills_lose_nothing() {",
    "+        let fills = Fill::split(dec!(10), 3);",
    "+        let settled: Decimal = fills",
    "+            .iter()",
    "+            .map(|f| Entry::from_fill(f).unwrap())",
    "+            .map(|e| e.amount + e.residue)",
    "+            .sum();",
    "+        assert_eq!(settled, dec!(10));",
    "+    }",
    "+",
    "+    #[test]",
    "+    fn an_overflow_is_an_error() {",
    "+        let fill = Fill::at(Decimal::MAX, dec!(2));",
    "+        assert!(Entry::from_fill(&fill).is_err());",
    "+    }",
    " }",
  ]]]),
].join("\n");

const FOUND = `crates/settlement/src/rounding.rs:7:pub fn settle(amount: Decimal) -> Decimal {
crates/settlement/src/rounding.rs:26:        let amount = settle(price * quantity);
crates/settlement/src/batch.rs:41:    let net = settle(gross - fees);
crates/settlement/src/batch.rs:88:        total += settle(leg.amount);
crates/ledger/src/fees.rs:117:    settle(notional * tier.rate)
crates/api/src/statement.rs:63:            amount: settle(row.amount),`;

const TESTS = `running 5 tests
test tests::a_half_cent_is_rounded ... ok
test tests::a_half_goes_to_the_even_neighbour ... ok
test tests::an_overflow_is_an_error ... ok
test tests::partial_fills_lose_nothing ... ok
test tests::the_quote_asset_says_the_scale ... ok

test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s`;

/** What the ledger's tests print where one fails: longer than its console shows at first, how it went at its end. */
const FAILED = `running 14 tests
${Array.from({ length: 13 }, (_, i) => `test ledger::entry_${String(i + 1).padStart(2, "0")} ... ok`).join("\n")}
test ledger::residue_is_kept ... FAILED

failures:

---- ledger::residue_is_kept stdout ----
thread 'ledger::residue_is_kept' panicked at crates/ledger/src/entry.rs:88:9:
assertion \`left == right\` failed: the residue is lost on a partial fill
  left: 0
 right: 0.00000003

test result: FAILED. 13 passed; 1 failed; 0 ignored; 0 measured; finished in 0.04s
error: test failed, to rerun pass \`-p ledger --lib\``;

/** Kubernetes' own table, as it prints one. */
const PODS = `NAME                         READY   STATUS             RESTARTS   AGE
settlement-6f7c9b5d4-x2x9q   1/1     Running            0          3d
settlement-6f7c9b5d4-k8wzt   1/1     Running            0          3d
ledger-0                     1/1     Running            1          12d
reconcile-28911840-p5v7m     0/1     CrashLoopBackOff   6          9m`;

/** Issues as another service's tool answers with them: each has a page of its own. */
const TICKETS = [
  ["SET-214", "Partial fills lose their residue", "In progress", "High"],
  ["SET-209", "Show the scale beside every settled amount", "Todo", "Medium"],
  ["SET-201", "Statements before the change keep two places", "Done", "Low"],
];

const PAGES = [
  ["rust_decimal::RoundingStrategy", "https://docs.rs/rust_decimal/latest/rust_decimal/enum.RoundingStrategy.html", "", "The strategies for rounding a decimal, among them MidpointNearestEven, also known as banker's rounding."],
  ["Rounding", "https://en.wikipedia.org/wiki/Rounding", "", "Rounding half to even has no bias towards or away from zero, so it is the default in IEEE 754."],
  ["decimal: Decimal fixed-point and floating-point arithmetic", "https://docs.python.org/3/library/decimal.html", "", "ROUND_HALF_EVEN rounds to nearest with ties going to the nearest even integer."],
  ["RoundingMode (Java Platform)", "https://docs.oracle.com/javase/8/docs/api/java/math/RoundingMode.html", "", "HALF_EVEN statistically minimizes cumulative error when applied repeatedly over a sequence of calculations."],
  ["PostgreSQL: Numeric types", "https://www.postgresql.org/docs/current/datatype-numeric.html", "", "The numeric type stores numbers with a very large number of digits and is recommended for monetary amounts."],
  ["Floats don't work for storing cents", "https://www.moderntreasury.com/journal/floats-dont-work-for-storing-cents", "", "Why money is kept as integers, and what goes wrong when it is not."],
];

const MAIL = `From: Sam Okafor <sam@northwind.example>
To: Maya Lindqvist <maya@northwind.example>
Subject: Settlement rounding changes on Thursday

Hi Maya,

From Thursday's release a settled fill is rounded half to even, in the quote asset's own scale. Until now every amount was cut to two places, half away from zero.

What changes for your team:

- BTC pairs settle to 8 places, not 2
- The residue of a partial fill is kept on its ledger entry
- Statements before Thursday stay as they were issued

The daily reconciliation should show smaller differences from Friday. If it does not, reply here and I will look the same day.

Sam`;

const TEXT = "Settlement release is on for Thursday 10:00 UTC. I need your review on #771 before then.";

const POST = `**Settlement rounding: ready for review**

- \`settle()\` takes the quote asset's scale and rounds half to even
- A partial fill's residue is kept on its ledger entry
- Six callers moved; no public API changes

Waiting on #771. The load test runs before the merge.`;

/** Six records of a zone, as Cloudflare's API gives them: more in each than a person reads. */
const dns = (now) =>
  [
    ["northwind.example", "A", "203.0.113.10", true, 12],
    ["api.northwind.example", "A", "203.0.113.24", true, 3],
    ["ws.northwind.example", "A", "203.0.113.31", false, 3],
    ["docs.northwind.example", "CNAME", "northwind.pages.example", true, 40],
    ["status.northwind.example", "CNAME", "status.example.net", false, 96],
    ["northwind.example", "MX", "mail.example.net", false, 210],
  ].map(([name, type, content, proxied, days], i) => ({
    id: `${"3f9a1c5e7b2d8046"}${String(i).padStart(16, "0")}`,
    zone_id: "9c1185a5c5e9fc54612808977ee8f548",
    zone_name: "northwind.example",
    name,
    type,
    content,
    proxiable: type !== "MX",
    proxied,
    ttl: 300,
    comment: null,
    tags: [],
    settings: {},
    created_on: new Date(now - (days + 60) * DAY).toISOString(),
    modified_on: new Date(now - days * DAY).toISOString(),
  }));

/** What the hub says of a program an integration ran (`crates/hub/src/integrations.rs`), as it writes it: compact, its keys in order. One that ended badly is an answer too. */
export const ran = (integration, stdout, { exit_code = 0, stderr = "", truncated = false } = {}) => JSON.stringify({ duration_ms: 692, exit_code, integration, profile: "personal", stderr, stdout, truncated });
/** What it says of a post. */
export const posted = (seq) => JSON.stringify({ output: { board: { row: "bpo_01MB4BNEB38XZ45HAX18QT5XB7", seq }, kind: "board" }, revision: 13505337 });

/** The turn, as steps the stand-in node plays (`play`). */
export function nativeActionsWork(text, member, now = Date.now()) {
  const said = (block, words) => ({ block, wait_ms: 60, entry: { kind: "text", text: words } });
  const act = (block, label, category, tool_id, detail, more = {}) => ({ block, wait_ms: 60, entry: { kind: "action", label, state: "done", category, tool_id, ...more }, detail });
  const call = (integration, args) => ({ kind: "mcp", server: "pill", tool: "integration_exec", input: { integration, args } });
  const told = (block, label, integration, args, output, more) => act(block, label, "integration", "integration_exec", { tool: "pill: integration_exec", input: call(integration, args), output }, { integration, ...more });
  const exec = (block, label, integration, args, stdout, more = {}, ended = {}) => told(block, label, integration, args, ran(integration, stdout, ended), more);
  const pill = (block, label, category, tool, input, output, more = {}) => act(block, label, category, tool, { tool: `pill: ${tool}`, input: { kind: "mcp", server: "pill", tool, input }, output }, more);
  const pods = ["get", "pods", "--namespace", "payments"];
  const tickets = JSON.stringify({ issues: TICKETS.map(([identifier, title, status, priority], i) => ({ identifier, title, status, priority, url: `https://linear.app/northwind/issue/${identifier}`, updatedAt: new Date(now - (i + 1) * DAY).toISOString() })) });
  const edit = { kind: "editFile", path: "crates/ledger/src/entry.rs", old_string: "        Self { amount, residue: Decimal::ZERO }", new_string: "        // What a partial fill leaves stays on its entry.\n        Self { amount, residue }" };
  const trace = [
    { kind: "prompt", text: "Find why the ledger loses a partial fill's residue, and fix it." },
    { kind: "tool_call", callId: "a1", label: "Searched for residue", tool: "search", category: "search", input: { kind: "search", pattern: "residue", path: "crates/ledger" } },
    { kind: "tool_result", callId: "a1", text: "crates/ledger/src/entry.rs:31:    pub residue: Decimal,\ncrates/ledger/src/entry.rs:88:        Self { amount, residue: Decimal::ZERO }" },
    { kind: "tool_call", callId: "a2", label: "Listed pods on Kubernetes", tool: "pill: integration_exec", category: "integration", integration: "kubectl", input: call("kubectl", pods) },
    { kind: "tool_result", callId: "a2", text: ran("kubectl", PODS) },
    { kind: "tool_call", callId: "a3", label: "Read entry.rs", tool: "readFile", category: "read", input: { kind: "readFile", path: "crates/ledger/src/entry.rs" } },
    { kind: "tool_result", callId: "a3", text: "impl Entry {\n    pub fn settle(amount: Decimal, residue: Decimal) -> Self {\n        Self { amount, residue: Decimal::ZERO }\n    }\n}" },
    { kind: "tool_call", callId: "a4", label: "Edited entry.rs", tool: "editFile", category: "edit", input: edit },
    { kind: "tool_result", callId: "a4", text: "Edited 1 place" },
    { kind: "tool_call", callId: "a5", label: "Ran ledger tests", tool: "exec", category: "run", input: { kind: "exec", command: "cargo test -p ledger" } },
    { kind: "tool_result", callId: "a5", text: FAILED, isError: true },
    { kind: "reply", text: "The residue is kept now. One test still expects the old amount." },
    { kind: "done", status: "completed", text: "" },
  ].map((t) => ({ ...t, at: now }));
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    said("t1", "Looking at what is open before I change anything."),
    exec(
      "pr",
      "Checked pull requests",
      "github",
      ["pr", "list", "--repo", REPO, "--state", "all", "--limit", "14", "--json", "number,state,isDraft,headRefOid,updatedAt,title", "--jq", ".[] | [.number, .state, .isDraft, .headRefOid[0:7], .updatedAt, .title] | @tsv"],
      PULLS.map(([n, state, draft, sha, ago, title]) => [n, state, draft, sha, new Date(now - ago).toISOString(), title].join("\t")).join("\n"),
      { row_hint: { target: REPO.split("/")[1], count: PULLS.length, unit: "pr" } },
    ),
    act("grep", "Searched for settle(", "search", "search", { tool: "search", input: { kind: "search", pattern: "settle(", path: "crates/" }, output: FOUND }, { row_hint: { count: 6, unit: "match" } }),
    act("edit", "Edited rounding.rs", "edit", "apply_patch", { tool: "applyPatch", input: { kind: "applyPatch", path: PATH, patch: PATCH }, output: "Done" }, { row_hint: { added: 42, removed: 8 } }),
    act("run", "Ran the settlement tests", "run", "exec", { tool: "exec", input: { kind: "exec", command: "cargo test -p settlement rounding" }, output: TESTS, exit_code: 0 }),
    said("t2", "The rounding fix is in. Checking it against how others settle, then the records the release touches."),
    act(
      "web",
      "Searched the web with Exa",
      "integration",
      "mcp:exa:web_search_exa",
      { tool: "exa: web_search_exa", input: { kind: "mcp", server: "exa", tool: "web_search_exa", input: { query: "round half to even for settling partial fills", numResults: 6 } }, output: PAGES.map(([title, url, date, words]) => `Title: ${title}\nURL: ${url}\nPublished Date: ${date}\nText: ${words}\n`).join("\n") },
      { integration: "exa", row_hint: { count: PAGES.length, unit: "result" } },
    ),
    exec("dns", "Listed Cloudflare DNS records", "cloudflare", ["dns", "records", "list", "--zone", "northwind.example", "--json"], JSON.stringify(dns(now)), { row_hint: { target: "northwind.example", count: 6, unit: "record" } }),
    exec("aws", "Checked the AWS account", "aws", ["sts", "get-caller-identity", "--profile", "staging"], JSON.stringify({ UserId: "AIDAEXAMPLE7QX2:release", Account: "111122223333", Arn: "arn:aws:sts::111122223333:assumed-role/release/staging" }, null, 4), { row_hint: { target: "staging" } }),
    exec("purge", "Purged the Cloudflare cache", "cloudflare", ["cache", "purge", "--zone", "northwind.example", "--everything"], "", { row_hint: { target: "northwind.example", count: 1, unit: "exit" } }, { exit_code: 1, stderr: "Error 10000: Authentication error. The token has no Cache Purge permission on this zone.\n" }),
    told("refused", "Checked the balance on Stripe", "stripe", ["balance", "retrieve"], "this thread may not use stripe here: ask the owner (`integration_request_access`)", { state: "failed" }),
    said("t3", "The token can't purge the cache, and the release does not need it to. Telling the people it changes something for."),
    exec("mail", "Sent an email", "emails", ["message", "send", MAIL], "Message successfully sent!", { row_hint: { target: "Maya Lindqvist" } }),
    exec("text", "Sent an iMessage", "imessage", ["send", "--to", "+14155550132", "--text", TEXT], JSON.stringify({ status: "delivered" })),
    pill("post", "Posted to releases/settlement", "board", "board_post", { channel: "releases/settlement", body: POST, labels: { kind: "handoff", release: "2.8" } }, posted(4182), { row_hint: { count: 4182, unit: "post" } }),
    pill("job", "Started the settlement load test", "run", "job_start", { command: "cargo run --release -p loadtest -- --scenario settlement --fills 2000000", sandbox: { size: "large", folder: "/workspace/trading-core" } }, JSON.stringify({ output: { kind: "created", row: { id: "job_01MB47EXTND2V403W668EHHGDS", kind: "job" } }, revision: 13505338 }), { row_hint: { target: "large", unit: "sandbox" } }),
    said("t4", "One more pass over the ledger before I hand it on."),
    act("broke", "Ran the ledger tests", "run", "exec", { tool: "exec", input: { kind: "exec", command: "cargo test -p ledger" }, output: FAILED, exit_code: 101 }, { state: "failed" }),
    act("lint", "Checked the ledger's formatting", "run", "exec", { tool: "exec", input: { kind: "exec", command: "cargo fmt -p ledger -- --check" }, output: "Diff in crates/ledger/src/entry.rs:88:\n-        Self { amount, residue }\n+        Self { amount, residue, }", exit_code: 1 }, { row_hint: { count: 1, unit: "exit" } }),
    act("read", "Read rounding.rs", "read", "read_file", { tool: "readFile", input: { kind: "readFile", path: PATH }, output: "use rust_decimal::Decimal;\nuse rust_decimal::RoundingStrategy::MidpointNearestEven;" }),
    act(
      "agent",
      "Agent: Fix the lost residue",
      "agent",
      "Agent",
      { tool: "unknown", input: { kind: "unknown", name: "Agent", input: { description: "Fix the lost residue", prompt: trace[0].text } }, output: "The residue is kept now. One test still expects the old amount.", subagent_trace: trace },
      { subagent: { id: NATIVE_ACTIONS_RUN, task: "Fix the lost residue", steps: 5, failed: 1, last: "Ran ledger tests", state: "done" } },
    ),
    said("t5", "Checking what is still open against it."),
    act(
      "script",
      "Listed issues on Linear and 1 more",
      "integration",
      "codemode",
      {
        tool: "unknown",
        input: { kind: "unknown", name: "codemode", input: { code: "const issues = await tools.linear.list_issues({ team: 'Settlement' });\nawait tools.pill.integration_exec({ integration: 'kubectl', args });" } },
        output: "done",
        code_mode_calls: [
          { id: "c1", toolId: "mcp:linear:list_issues", label: "Listed issues on Linear", category: "integration", integration: "linear", ok: true, durationMs: 640, input: { kind: "mcp", server: "linear", tool: "list_issues", input: { team: "Settlement" } }, output: tickets },
          { id: "c2", toolId: "integration_exec", label: "Listed pods on Kubernetes", category: "integration", integration: "kubectl", ok: true, durationMs: 410, input: call("kubectl", pods), output: ran("kubectl", PODS) },
        ],
      },
      {
        inner_tools: ["mcp:linear:list_issues", "integration_exec"],
        inner_calls: [
          { id: "c1", toolId: "mcp:linear:list_issues", label: "Listed issues on Linear", category: "integration", integration: "linear", ok: true, durationMs: 640, rowHint: { count: TICKETS.length, unit: "issue" } },
          { id: "c2", toolId: "integration_exec", label: "Listed pods on Kubernetes", category: "integration", integration: "kubectl", ok: true, durationMs: 410, rowHint: { target: "payments", count: 4, unit: "pod" } },
        ],
      },
    ),
    said("end", NATIVE_ACTIONS_END),
  ];
}
