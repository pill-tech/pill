// One turn whose actions open to what flagship integrations are drawn as (src/thread/actionUi/parsers: github, messaging,
// cloud, productivity): a pull request, its checks (one failed, so gh ended badly), its change, runs, one still going, a
// release; an inbox, a letter, a chat; instances, deployments, monitors, containers; a day's events, reminders, issues,
// pages made with their properties, payments. All of it
// made up, in the shapes the programs and servers answer with, each line with the hint the node would send with it.

import { ran } from "./nativeActions.mjs";

/** The words in the message that ask for this turn. */
export const NATIVE_INTEGRATIONS_ASK = "ready for the integrations release";
/** The turn's last words: it is all told once these are in. */
export const NATIVE_INTEGRATIONS_END = "Everything is lined up but the **ubuntu** build.";

const REPO = "northwind/trading-core";
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

const BODY = `<!-- Say why, for who reviews it. -->

## Why

A fill that settles on half a cent was always rounded up. Over a day that adds up, and always the same way.

## What changed

- \`settle()\` rounds half to **even**, in the quote asset's own scale
- A partial fill keeps its residue on its ledger entry

## Tests

Six cases round the half, and a day's fills replayed.`;

const DIFF = `diff --git a/crates/settlement/src/rounding.rs b/crates/settlement/src/rounding.rs
index ecf0b81beea..f9ff2bcc78b 100644
--- a/crates/settlement/src/rounding.rs
+++ b/crates/settlement/src/rounding.rs
@@ -1,8 +1,9 @@
 use rust_decimal::Decimal;
-use rust_decimal::RoundingStrategy::MidpointAwayFromZero;
+use rust_decimal::RoundingStrategy::MidpointNearestEven;
\x20
-/// Rounds a settled amount to two places.
-pub fn settle(amount: Decimal) -> Decimal {
-    amount.round_dp_with_strategy(2, MidpointAwayFromZero)
+/// Rounds a settled amount to the quote asset's own scale, half to even, as the venues we settle with do it.
+pub fn settle(amount: Decimal, scale: u32) -> Decimal {
+    amount.round_dp_with_strategy(scale, MidpointNearestEven)
 }
+
diff --git a/crates/ledger/src/entry.rs b/crates/ledger/src/entry.rs
index 1c2d3e4..5f6a7b8 100644
--- a/crates/ledger/src/entry.rs
+++ b/crates/ledger/src/entry.rs
@@ -86,4 +86,5 @@ impl Entry {
     pub fn from_fill(fill: &Fill) -> Self {
-        Self { amount: settle(fill.exact()), residue: Decimal::ZERO }
+        let amount = settle(fill.exact(), fill.quote.scale);
+        Self { amount, residue: fill.exact() - amount }
     }
 }
`;

/** The turn, as steps the stand-in node plays (`play`). */
export function nativeIntegrationsWork(text, member, now = Date.now()) {
  const iso = (ago) => new Date(now - ago).toISOString();
  const page = (path) => `https://github.com/${REPO}/${path}`;
  const said = (block, words) => ({ block, wait_ms: 60, entry: { kind: "text", text: words } });
  const act = (block, label, tool_id, integration, detail, row_hint) => ({ block, wait_ms: 60, entry: { kind: "action", label, state: "done", category: "integration", tool_id, integration, ...(row_hint ? { row_hint } : {}) }, detail });
  const exec = (block, label, integration, args, stdout, row_hint, ended) =>
    act(block, label, "integration_exec", integration, { tool: "pill: integration_exec", input: { kind: "mcp", server: "pill", tool: "integration_exec", input: { integration, args } }, output: ran(integration, typeof stdout === "string" ? stdout : JSON.stringify(stdout), ended) }, row_hint);
  const tool = (block, label, server, name, input, answer, row_hint) =>
    act(block, label, `mcp:${server}:${name}`, server, { tool: `${server}: ${name}`, input: { kind: "mcp", server, tool: name, input }, output: typeof answer === "string" ? answer : JSON.stringify(answer) }, row_hint);
  const inRepo = { target: "trading-core" };
  const run = (title, conclusion, branch, ago, took, event = "push") => ({ conclusion: conclusion === "in_progress" ? "" : conclusion, createdAt: iso(ago), databaseId: 52885386707 - Math.round(ago / MIN), displayTitle: title, event, headBranch: branch, startedAt: iso(ago), status: conclusion === "in_progress" ? "in_progress" : "completed", updatedAt: iso(ago - took), url: page(`actions/runs/${52885386707 - Math.round(ago / MIN)}`), workflowName: "CI" });
  const letter = (id, name, email, subject, ago, flags = ["seen"], hasAttachment = false) => ({ id, messageId: `${id}@x`, inReplyTo: [], flags, subject, from: [{ name, email }], to: [{ name: null, email: "sam@northwind.example" }], date: iso(ago), size: 9000, hasAttachment });
  const message = (sender, text, ago, me = false) => ({ ChatJID: "1203@g.us", ChatName: "Release crew", MsgID: `3A${ago}`, SenderJID: "1@s.whatsapp.net", SenderName: sender, Timestamp: iso(ago), FromMe: me, Text: text, DisplayText: text, MediaType: "" });
  const instance = (name, state, type, ip, zone, ago) => ({ InstanceId: `i-0${name.padEnd(16, "0").slice(0, 16)}`, InstanceType: type, State: { Name: state }, PrivateIpAddress: ip, Placement: { AvailabilityZone: zone }, LaunchTime: iso(ago), Tags: [{ Key: "Name", Value: name }] });
  const midnight = new Date(now).setHours(0, 0, 0, 0);
  const dayAt = (day) => new Date(midnight + day * DAY + 12 * HOUR).toISOString().slice(0, 10);
  const event = (title, day, from, to, calendar, location = "") => ({ id: title, title, start_date: new Date(midnight + day * DAY + from * MIN).toISOString(), end_date: new Date(midnight + day * DAY + to * MIN).toISOString(), all_day: to - from >= 1440, calendar, location, status: "confirmed", recurring: false });
  const todo = (title, isCompleted, priority, day, listName) => ({ id: title, title, isCompleted, priority, dueDate: new Date(midnight + day * DAY).toISOString(), dueDateIsAllDay: true, listID: "x", listName });
  const issue = (id, title, status, value, name, assignee, ago) => ({ id, title, status, priority: { value, name }, assignee, url: `https://linear.app/northwind/issue/${id}`, updatedAt: iso(ago) });
  const charge = (name, amount, currency, status, ago, failure_message = null) => ({ id: `ch_${amount}`, object: "charge", amount, currency, status, billing_details: { name }, failure_message, refunded: false, livemode: true, created: Math.round((now - ago) / 1000) });
  const events = [event("Settlement review", 1, 600, 630, "Work", "Room 4"), event("Release window", 1, 840, 960, "Work"), event("Dentist", 2, 555, 600, "Personal", "Clinic, 2nd floor"), event("Offsite", 5, 0, 2 * 1440, "Work", "Harbour house")];
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    said("t1", "Looking at the pull request and its checks first."),
    exec("pr", "Checked a pull request", "github", ["pr", "view", "771", "--repo", REPO, "--json", "number,title,state,body,headRefName,baseRefName,additions,deletions,changedFiles,reviewDecision,mergeable,author,labels,statusCheckRollup,url,updatedAt"], {
      additions: 128, author: { is_bot: false, login: "maya-l" }, baseRefName: "main", body: BODY, changedFiles: 6, deletions: 19, headRefName: "settle-half-even", isDraft: false, labels: [{ name: "settlement" }, { name: "ledger" }], mergeable: "MERGEABLE", number: 771,
      reviewDecision: "APPROVED", state: "OPEN", statusCheckRollup: [...Array.from({ length: 5 }, () => ({ conclusion: "SUCCESS", status: "COMPLETED" })), { conclusion: "FAILURE", status: "COMPLETED" }], title: "Round half to even when a fill settles", updatedAt: iso(2 * HOUR), url: page("pull/771"),
    }, inRepo),
    exec("checks", "Checked a pull request's checks", "github", ["pr", "checks", "771", "--repo", REPO],
      [["CodeQL", "pass", "2m6s", "runs/160"], ["build (macos-latest)", "pass", "5m39s", "actions/runs/51/job/14"], ["build (ubuntu-latest)", "fail", "3m58s", "actions/runs/51/job/16"], ["integration-tests (postgres 17, replay of a whole day's fills)", "pending", "0", "actions/runs/51/job/19"], ["lint", "pass", "44s", "actions/runs/51/job/17"], ["label-external", "skipping", "0", "actions/runs/52/job/18"]].map(([name, how, took, path]) => [name, how, took, page(path), ""].join("\t")).join("\n") + "\n",
      { ...inRepo, count: 1, unit: "exit" }, { exit_code: 1 }),
    exec("change", "Read a pull request's changes", "github", ["pr", "diff", "771", "--repo", REPO], DIFF, inRepo),
    exec("runs", "Listed workflow runs", "github", ["run", "list", "--repo", REPO, "--limit", "5", "--json", "status,conclusion,displayTitle,headBranch,workflowName,url,createdAt,startedAt,updatedAt,databaseId"],
      [run("Round half to even when a fill settles", "failure", "settle-half-even", 2 * HOUR, 6 * MIN), run("Reject a cancel that arrives after the match", "in_progress", "late-cancel", 3 * MIN, 0), run("Keep the margin cache per account", "success", "main", 9 * HOUR, 8 * MIN), run("Order book snapshot depth", "cancelled", "main", 21 * HOUR, 40_000), run("Nightly replay", "success", "main", 26 * HOUR, 62 * MIN, "schedule")], { ...inRepo, count: 5, unit: "run" }),
    exec("run", "Checked a workflow run", "github", ["run", "view", "52885386704", "--repo", REPO], "\n* late-cancel CI · 52885386704\nTriggered via push about 6 minutes ago\n\nJOBS\n✓ lint in 44s (ID 157301)\n✓ build (macos-latest) in 5m36s (ID 157302)\n* build (ubuntu-latest) (ID 157303)\n* integration-tests (postgres 17) (ID 157304)\n\nFor more information about a job, try: gh run view --job=<job-id>\nView this run on GitHub: https://github.com/northwind/trading-core/actions/runs/52885386704\n", inRepo),
    exec("release", "Checked a release", "github", ["release", "view", "v2.7.0", "--repo", REPO], `title:\tTrading Core 2.7\ntag:\tv2.7.0\ndraft:\tfalse\nprerelease:\tfalse\nimmutable:\ttrue\nauthor:\tmaya-l\ncreated:\t${iso(9 * DAY)}\npublished:\t${iso(9 * DAY)}\nurl:\t${page("releases/tag/v2.7.0")}\nasset:\ttrading-core_linux_amd64.tar.gz\nasset:\ttrading-core_macos_universal.zip\n--\n## What's changed\n\n- Post-only orders never cross on a replace\n- Fee tiers read from the ledger\n`, inRepo),
    said("t2", "One build is red. Seeing what people said about the window."),
    exec("inbox", "Listed emails", "emails", ["envelope", "list", "--json"], { envelopes: [letter("523", "Maya Lindqvist", "maya@northwind.example", "Settlement window on Thursday", 40 * MIN, [], true), letter("522", null, "billing@vendor.example", "Your invoice for December", 3 * HOUR, []), letter("521", "Tomás Rey", "tomas@northwind.example", "Re: Replay of the 29th", 7 * HOUR), letter("520", "Northwind Ops", "ops@northwind.example", "Rota for the first week of January", 1.2 * DAY)], nextPage: "2", total: 523, errors: [] }),
    exec("letter", "Read an email", "emails", ["message", "read", "--json", "523"], { ...letter("523", "Maya Lindqvist", "maya@northwind.example", "Settlement window on Thursday", 40 * MIN, [], true), text: "Hi Sam,\r\n\r\nThe venue confirmed Thursday, 14:00 to 16:00.\r\n\r\nCould you hold the release until their snapshot is in? I attached what they sent.\r\n\r\nMaya\r\n", html: null, parts: [{ role: "body", filename: null }, { role: "attachment", filename: "venue-window.pdf" }] }),
    exec("chat", "Read WhatsApp messages", "wacli", ["--json", "messages", "list", "--chat", "1203@g.us", "--limit", "4"], { success: true, data: { messages: [message("Maya Lindqvist", "Snapshot is in. We can go any time after two.", 12 * MIN), message("Sam", "Waiting on one build, then I'll merge.", 15 * MIN, true), message("Tomás Rey", "Replay of the 29th matches to the last place, with the residue kept. Nothing left over on any account.", 32 * MIN), message("Maya Lindqvist", "👍", 33 * MIN)], fts: true, page: { has_more: true } }, error: null }),
    said("t3", "Then where it will run."),
    exec("ec2", "Listed AWS instances", "aws", ["ec2", "describe-instances", "--region", "eu-central-1", "--output", "json"], { Reservations: [{ Instances: [instance("settlement-a", "running", "m8g.large", "10.0.12.4", "eu-central-1a", 12 * DAY)] }, { Instances: [instance("settlement-b", "running", "m8g.large", "10.0.13.9", "eu-central-1b", 12 * DAY)] }, { Instances: [instance("replay", "stopped", "c8g.4xlarge", "10.0.12.77", "eu-central-1a", 2 * DAY)] }] }, { target: "eu-central-1", count: 3, unit: "instance" }),
    exec("deploys", "Listed Vercel deployments", "vercel", ["list", "--all", "--json"], { deployments: [["READY", "production", "main", 2 * HOUR], ["ERROR", null, "settle-half-even", 5 * HOUR], ["READY", null, "late-cancel", 9 * HOUR]].map(([state, target, branch, ago], i) => ({ id: `dpl_${i}`, url: `desk-${["k2m9", "x7q1", "p4d8"][i]}.vercel.app`, name: "desk", state, target, createdAt: now - ago, creator: { username: "maya-l" }, meta: { githubCommitRef: branch } })), contextName: "northwind" }, { count: 3, unit: "row" }),
    tool("monitors", "Listed monitors on Better Stack", "better-stack", "monitors", { per_page: 3 }, "GET /api/v6/monitors?per_page=3 → HTTP 200\n\n1–3 of 9 results\n\n| id | pronounceable_name | url | monitor_type | status |\n|---|---|---|---|---|\n| 1 | Settlement API | https://api.northwind.example/healthz | expected_status_code | up |\n| 2 | Order gateway | https://ws.northwind.example/ | status | down |\n| 3 | Docs | https://docs.northwind.example/ | status | up |\n\nMore results: call again with page=2."),
    exec("boxes", "Listed Docker containers", "docker", ["ps", "--all", "--format", "json"], [["ledger-db", "postgres:17", "running", "Up 3 days (healthy)", "0.0.0.0:5432->5432/tcp, [::]:5432->5432/tcp"], ["replay", "ghcr.io/northwind/replay:2.8.0-rc.1", "exited", "Exited (1) 12 minutes ago", ""]].map(([Names, Image, State, Status, Ports]) => JSON.stringify({ Names, Image, State, Status, Ports })).join("\n"), { count: 2, unit: "row" }),
    said("t4", "And the days round it."),
    exec("events", "Listed calendar events", "apple-calendar", ["upcoming", "--days", "7", "-o", "json"], events, { count: 4, unit: "row" }),
    exec("todos", "Listed reminders", "apple-reminders", ["show", "all", "--json"], [todo("Hold the release for the snapshot", true, "high", 0, "Release"), todo("Tell the venue it is out", false, "high", 1, "Release"), todo("Renew the desk's certificate", false, "none", 6, "Work")], { count: 3, unit: "row" }),
    tool("issues", "Listed issues on Linear", "linear", "list_issues", { team: "Settlement", limit: 4 }, { issues: [issue("SET-214", "Partial fills lose their residue", "In Progress", 2, "High", "Maya Lindqvist", 2 * HOUR), issue("SET-209", "Show the scale beside every settled amount", "Todo", 3, "Medium", null, DAY), issue("SET-201", "Statements before the change keep two places", "Done", 4, "Low", "Tomás Rey", 3 * DAY)], hasNextPage: false }, { count: 3, unit: "issue" }),
    tool("pages", "Created pages on Notion", "notion", "notion-create-pages", { parent: { type: "data_source_id", data_source_id: "f336d0bc-b841-465b-8045-024475c079dd" }, pages: [{ properties: { "Task name": "Settlement release: Thursday's window", Status: "In progress", Owner: "Maya Lindqvist", "date:Due:start": dayAt(1), "date:Due:is_datetime": 0, Areas: '["Settlement","Ledger"]', "Needs sign-off": "__YES__", Estimate: 3 }, content: "## Order of the day\n\n1. The venue's snapshot is in\n2. Merge once **ubuntu** is green\n3. Release at 14:00, and watch the first hour's fills" }] }, { pages: [{ id: "2f1", url: "https://www.notion.so/northwind/Settlement-release-2f1", properties: {} }] }, { count: 1, unit: "row" }),
    tool("tasks", "Created pages on Notion", "notion", "notion-create-pages", { pages: [["Tell the venue it is out", "Not started", "Tomás Rey"], ["Compare Friday's reconciliation", "Not started", "Maya Lindqvist"], ["Close the old rounding ticket", "In progress", "Sam Okafor"]].map(([title, Status, Owner], i) => ({ properties: { title, Status, Owner, "date:Due:start": dayAt(i + 1) } })) }, { pages: [1, 2, 3].map((n) => ({ id: `2f${n + 1}`, url: `https://www.notion.so/northwind/2f${n + 1}`, properties: {} })) }, { count: 3, unit: "row" }),
    tool("money", "Listed charges on Stripe", "stripe", "list_charges", { limit: 3 }, { object: "list", data: [charge("Harbour Capital", 1299000, "usd", "succeeded", 3 * HOUR), charge("Kaito Trading", 480000, "jpy", "failed", 8 * HOUR, "Your card was declined."), charge("Lindgren AB", 89950, "eur", "succeeded", 2 * DAY)], has_more: false }, { count: 3, unit: "charge" }),
    said("end", NATIVE_INTEGRATIONS_END),
  ];
}
