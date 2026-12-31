// Any call read without knowing its tool (thread/actionUi/parsers/universal.ts): every integration built in, a custom
// plugin's, and any tool server's. What a command was given, less its plumbing and any secret; and what came back in the
// shape it has: JSON in and out of envelopes, tab, comma and space separated rows, Markdown, addresses, words; and an
// answer cut short, which is never counted. An integration's answers are the hub's own envelope, as a real call gives it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, loadMany } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const PLUGINS = resolve(HERE, "../../../plugins/integrations");
const [R, U, S, K, G, M, W, D] = await loadMany(["thread/actionUi/registry", "thread/actionUi/parsers/universal", "thread/actionUi/shows", "thread/actionUi/parsers/kinds", "thread/actionUi/parsers/github", "thread/actionUi/parsers/messaging", "thread/actionUi/parsers/web", "thread/actionUi/words"], SYNC_FRAMES);
const MANIFESTS = readdirSync(PLUGINS, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => ({ id: d.name, ...JSON.parse(readFileSync(join(PLUGINS, d.name, "pill-plugin.json"), "utf8")).runtime }));

const J = JSON.stringify;
/** What the hub says of a program an integration ran: its keys in order, compact, as it writes it. */
const ran = (stdout, more = {}) => J({ duration_ms: 412, exit_code: 0, integration: "x", profile: null, stderr: "", stdout, truncated: false, ...more });
const callOf = (integration, args, more = {}) => ({ kind: "mcp", server: "pill", tool: "integration_exec", input: { integration, args, ...more } });
const exec = (integration, args, stdout = "", more = {}) => R.present({ integration, state: "done" }, { input: callOf(integration, args, more), output: ran(stdout) });
/** The same with the whole answer said, kept to `most` bytes. */
const execAs = (integration, args, output, most) => R.present({ integration, state: "done" }, { input: callOf(integration, args), output }, most);
const tool = (server, name, input, output = "", state = "done") => R.present({ state, integration: server }, { input: { kind: "mcp", server, tool: name, input }, output });
const answer = (output) => exec("aws", ["x", "y"], output).sections[0];

test("every built-in integration's call reads: its program, its words, its flags, its rows; a custom plugin's too", () => {
  assert.ok(MANIFESTS.length >= 249, `${MANIFESTS.length}`);
  const rows = J([{ id: "9c1185a5c5e9fc54612808977ee8f548", name: "One", status: "active" }, { id: "9c1185a5c5e9fc54612808977ee8f549", name: "Two", status: "paused" }]);
  for (const m of [...MANIFESTS, { id: "com.example.desk", mode: "cli", command: "desk" }]) {
    if (m.mode === "cli") {
      const p = exec(m.id, ["records", "list", "--project", "Atlas", "--json", "--token", "abc"], rows);
      assert.equal(p.raw.command, `${m.command} records list --project Atlas --json --token abc`, `${m.id}: Raw is the command as it is run`);
      assert.deepEqual([p.subject.text, p.facts, p.chip], ["records list", [{ k: "Project", v: "Atlas" }], { target: "Atlas", count: "2 records" }], m.id);
      assert.deepEqual([p.sections[0].kind, p.sections[0].cols.map((c) => c.label), p.sections[0].rows], ["table", ["Name", "Status"], [["One", "active"], ["Two", "paused"]]], m.id);
    } else {
      const p = tool(m.id, "list_records", { project: "Atlas" }, rows);
      assert.deepEqual([p.subject.text, p.facts, p.chip, p.sections[0].kind], ["list_records", [{ k: "Project", v: "Atlas" }], { count: "2 records" }, "table"], m.id);
    }
  }
  // The programs named apart from their integration are the manifests' own, no more and no fewer.
  assert.deepEqual(U.PROGRAM, Object.fromEntries(MANIFESTS.filter((m) => m.mode === "cli" && m.command && m.command !== m.id).map((m) => [m.id, m.command])));
});

test("flags: values joined, switches, short ones where their program means that by them, plumbing and secrets left out", () => {
  const facts = (id, args) => exec(id, args).facts.map((f) => (f.k ? `${f.k}=${f.v}` : f.v));
  assert.deepEqual(facts("github", ["pr", "list", "-R", "a/b", "-L", "5", "--search=is:open x", "--draft"]), ["Limit=5", "Search=is:open x", "Draft"]);
  assert.deepEqual(facts("kubectl", ["get", "pods", "-n", "prod", "-o", "wide"]), ["Namespace=prod"]);
  assert.deepEqual(facts("wacli", ["x", "-n", "5"]), ["N=5"], "no other program's namespace");
  assert.deepEqual(facts("aws", ["x", "--max-items", "-5", "--query", "a[]", "--output", "json", "--no-cli-pager"]), ["Max items=-5"]);
  for (const name of ["--token", "--api-key", "--password", "--client-secret", "--access_key", "--auth", "--otp"]) assert.deepEqual(facts("aws", ["x", name, "hunter2"]), [], name);
  assert.deepEqual(facts("aws", ["x", "--max-tokens", "9"]), ["Max tokens=9"], "a count of tokens is none");
  assert.equal(exec("emails", ["folder", "note", "a line\nand another"]).subject.text, "folder note …", "a whole text is no word of its command");
  // What is given to the program it runs: whose it is, never what; a secret by its own name not at all.
  assert.deepEqual(facts("kubectl", ["run", "web", "--env=DB_PASSWORD=hunter2"]), []);
  assert.deepEqual(facts("flyctl", ["deploy", "--env", "MODE=hunter2", "--filter", "state=open"]), ["Env=MODE=…", "Filter=state=open"]);
  assert.equal(exec("flyctl", ["secrets", "set", "DB_PASSWORD=hunter2"]).subject.text, "secrets set …");
  // A flag by the name of what every object has is a flag like another.
  for (const name of ["toString", "constructor", "valueOf", "hasOwnProperty"]) assert.deepEqual(facts("github", ["pr", "list", `--${name}`, "x"]).length, 1, name);
  assert.deepEqual(facts("dev.pill.github", ["pr", "list", "-R", "a/b"]), [], "by its whole id");
});

test("a tool's arguments are values a person reads, however they were wrapped", () => {
  const facts = (input) => tool("desk", "make_ticket", input).facts.map((f) => `${f.k}=${f.v}`);
  assert.deepEqual(facts({ title: "A", labels: ["x", "y"], urgent: true, quiet: false, at: { room: "B", floor: 2 }, none: null, empty: "", apiKey: "sk", n: 0 }), ["Title=A", "Labels=x, y", "Urgent=Yes", "Quiet=No", "At=Room: B, Floor: 2", "N=0"]);
  assert.doesNotMatch(J(tool("desk", "x", { auth: { token: "hunter2" }, deep: [{ password: "hunter2" }] }).sections), /hunter2/);
  const run = (input) => R.present({ state: "done" }, { input: { kind: "mcp", server: "pill", tool: "tool_run", input }, output: "" });
  assert.equal(run({ name: "integration_exec", args: { integration: "cloudflare", args: ["zones", "list"] } }).subject.text, "zones list");
  assert.equal(run({ name: "integration_exec", args: J({ integration: "cloudflare", args: ["zones", "list"] }) }).subject.text, "zones list", "sent as its own JSON");
  assert.equal(R.present({}, { input: { kind: "unknown", name: "call_mcp_tool", input: { ServerName: "linear", ToolName: "list_issues", Arguments: { team: "Core" } } }, output: "" }).subject.text, "list_issues");
  assert.equal(R.present({}, { input: { kind: "unknown", name: "codemode", input: { code: "x()" } }, output: "" }), null, "a script's own call is its source");
});

test("an id nobody reads is Raw's alone, on its own or in a list; one people say is not", () => {
  const id = "f336d0bc-b841-465b-8045-024475c079dd";
  const p = tool("acme", "move_items", { item: id, items: [id, id.replaceAll("-", "")], into: ["SET-214", id], issue: "SET-201" });
  assert.deepEqual(p.facts, [{ k: "Into", v: "SET-214" }, { k: "Issue", v: "SET-201" }]);
  assert.equal(p.raw.input.split(id).length - 1, 3);
});

test("a secret is out of sight however deep a list holds it: by its own key, or by the name beside it", () => {
  const facts = (input) => tool("desk", "make_ticket", input).facts.map((f) => `${f.k}=${f.v}`);
  const drawn = (input) => J([tool("desk", "x", input).facts, tool("desk", "x", input).sections]);
  for (const held of [
    [{ token: "hunter2" }], [{ id: 1, auth: { password: "hunter2" } }], [[{ apiKey: "hunter2" }]], { list: [{ client_secret: "hunter2" }] }, { a: { b: [{ "x-api-key": "hunter2" }] } },
    [{ name: "DB_PASSWORD", value: "hunter2" }], { env: [{ key: "stripe_token", value: "hunter2" }] }, { name: "api_key", value: "hunter2" }, ["DB_PASSWORD=hunter2"], [{ token: ["hunter2"] }], [{ credentials: { user: "hunter2" } }],
  ]) {
    assert.doesNotMatch(drawn({ held }), /hunter2/, J(held));
    assert.ok(drawn({ held }).includes("\u2026"), `${J(held)}: that there was one is said`);
    assert.match(tool("desk", "x", { held }).raw.input, /hunter2/, "Raw is the call word for word");
    // As an argument drawn beside a service's own view, and in what a tool answered.
    assert.doesNotMatch(J(tool("linear", "get_issue", { held }, J({ id: "SET-1", title: "A" })).facts), /hunter2/, J(held));
    assert.doesNotMatch(J(tool("desk", "x", {}, J({ deep: { held } })).sections), /hunter2/, J(held));
  }
  assert.deepEqual(facts({ steps: [{ name: "build", value: "fast" }], tags: ["a=b", "c"], to: { name: "Maya", room: 4 } }), ['Steps=[{"name":"build","value":"fast"}]', "Tags=a=b, c", "To=Name: Maya, Room: 4"]);
});

test("a setting that is a secret is said by its name alone, in an answer as in an argument", () => {
  const all = (p) => J([p.facts, p.tally, p.sections]);
  // What came back: a list of settings is a table, one is a fact each, plain words are a row each.
  const list = answer(J([{ name: "DB_PASSWORD", value: "hunter2" }, { name: "PORT", value: "80" }]));
  assert.deepEqual([list.kind, list.rows], ["table", [["DB_PASSWORD", "\u2026"], ["PORT", "80"]]]);
  assert.deepEqual(answer(J({ name: "DB_PASSWORD", value: "hunter2" })).rows.map((f) => [f.k, f.v]), [["Name", "DB_PASSWORD"], ["Value", "\u2026"]]);
  assert.deepEqual(answer(J(["DB_PASSWORD=hunter2", "PORT=80"])).rows, [["DB_PASSWORD=\u2026"], ["PORT=80"]]);
  assert.deepEqual(answer("name,value\nDB_PASSWORD,hunter2\nPORT,80").rows, [["DB_PASSWORD", "\u2026"], ["PORT", "80"]], "printed as rows");
  for (const held of [
    [{ Key: "api-key", Value: "hunter2" }, { Key: "stage", Value: "prod" }], [{ Name: "/prod/db/password", Type: "SecureString", Value: "hunter2" }], { ParameterKey: "DbPassword", ParameterValue: "hunter2" },
    { env: ["DB_PASSWORD=hunter2", "PORT=80"], name: "web" }, { command: "serve --port 80 --token=hunter2" }, [{ name: "web", env: "DB_PASSWORD=hunter2" }, { name: "api", env: "PORT=80" }], { home: "https://a.example/x?token=hunter2" },
    { name: "web", tokens: ["hunter2"], passwords: "hunter2", secrets: { a: "hunter2" } }, [{ name: "a", access_tokens: "hunter2" }, { name: "b", access_tokens: "hunter2x" }], { result: { name: "DB_PASSWORD", value: "hunter2" } }, { api_keys: "hunter2", cookies: "hunter2", name: "a" },
  ]) {
    assert.doesNotMatch(J(answer(J(held))), /hunter2/, J(held));
    // The same as what a service's own parser says of a record besides what it draws.
    assert.doesNotMatch(all(tool("linear", "get_issue", {}, J({ id: "SET-1", title: "A", ...(Array.isArray(held) ? { held } : held) }))), /hunter2/, `beside a view: ${J(held)}`);
  }
  // What it was given.
  for (const given of [{ env: "DB_PASSWORD=hunter2" }, { job: { env: "DB_PASSWORD=hunter2" } }, { jobs: [{ env: "DB_PASSWORD=hunter2" }] }, { url: "https://a.example/?a=1&token=hunter2" }, { tokens: "hunter2" }, { passwords: ["hunter2"] }, { secrets: { a: "hunter2" } }, { name: "DB_PASSWORD", at: { refresh_tokens: ["hunter2"] } }]) {
    assert.doesNotMatch(all(tool("desk", "x", given)), /hunter2/, J(given));
    assert.match(tool("desk", "x", given).raw.input, /hunter2/, "Raw is the call word for word");
  }
  assert.deepEqual(tool("desk", "x", { env: "DB_PASSWORD=hunter2", url: "https://a.example/?a=1&token=hunter2" }).facts.map((f) => f.v), ["DB_PASSWORD=\u2026", "https://a.example/?a=1&token=\u2026"], "as far as it is none");
  // How many there are is no secret, nor is a setting of another name.
  assert.deepEqual(answer(J({ model: "a", tokens: 1200, max_tokens: 4096, input_tokens: "310", secrets: 2 })).rows.map((f) => `${f.k}=${f.v}`), ["Model=a", "Tokens=1200", "Max tokens=4096", "Input tokens=310", "Secrets=2"]);
  assert.deepEqual(tool("desk", "x", { max_tokens: 9, filter: "state=open", value: "blue" }).facts.map((f) => `${f.k}=${f.v}`), ["Max tokens=9", "Filter=state=open", "Value=blue"]);
  // An address with a key in it is said short, and is no link to press.
  assert.deepEqual(answer(J({ home: "https://a.example/x?token=hunter2" })).rows.map((f) => [f.v, f.href]), [["https://a.example/x?token=\u2026", undefined]]);
});

test("however deep an argument or an answer is, it is read, and Raw has it whole", () => {
  for (const deep of [2_400, 5_000]) {
    const lists = "[".repeat(deep) + "]".repeat(deep);
    const records = '{"a":'.repeat(deep) + "1" + "}".repeat(deep);
    for (const text of [lists, records, `[${records},"x"]`, `{"a":${lists},"b":"x"}`]) {
      for (const p of [tool("desk", "x", {}, text), tool("pill", "wiki_index", {}, text), exec("aws", ["x", "y"], text), tool("linear", "get_issue", {}, text), tool("notion", "notion-fetch", {}, text), tool("slack", "slack_read_channel", {}, text), tool("fastmail", "read_email", {}, text), exec("github", ["pr", "view", "7", "--json", "title"], text), exec("vercel", ["ls"], text)])
        assert.ok(p && J(p.sections).length < 60_000, `${deep}: ${text.slice(0, 12)}`);
      for (const [server, name] of [["desk", "x"], ["pill", "channel_send"], ["linear", "save_issue"], ["notion", "notion-create-pages"], ["slack", "slack_send_message"]]) {
        const given = { title: "A", text: "Go", held: JSON.parse(text) };
        const p = tool(server, name, given);
        assert.ok(J([p.facts, p.sections]).length < 60_000, `${server} ${name}`);
        assert.ok(p.raw.input.includes(text.slice(0, deep)) && p.raw.input.replace(/\s/g, "") === `{"title":"A","text":"Go","held":${text}}`, "Raw is the call word for word, however deep");
      }
    }
  }
  // As deep as a person reads, it is said whole.
  assert.match(J(tool("desk", "x", { a: { b: { c: { d: { e: "here" } } } } }).facts), /here/);
});

test("words from outside Pill lead to pages alone, whoever read them; Pill's own keep their links", () => {
  const md = "# Install\n\n- [Install](/docs/install) and [options](#options)\n- [the key](file:///etc/hosts)\n- **more**";
  const webs = (p) => p.sections.filter((s) => s.kind === "words").map((s) => s.web);
  const mcp = (server, name, input = {}, integration = undefined) => R.present({ state: "done", ...(integration ? { integration } : {}) }, { input: { kind: "mcp", server, tool: name, input }, output: md });
  // Tools no parser here knows by what they were given, or at all.
  for (const [server, name, input] of [["exa", "agent_run", { q: "x" }], ["exa", "web_fetch", { uri: "https://a.example" }], ["exa", "web_search", { q: "x" }], ["desk", "read_page", {}], ["notion", "notion-get-comments", {}], ["linear", "list_documents", {}], ["better-stack", "documentation", {}], ["com.example.desk", "open", {}]]) {
    assert.deepEqual(webs(mcp(server, name, input)), [""], `${server} ${name}`);
    assert.deepEqual(webs(mcp(server, name, input, server)), [""], `${server} ${name}, by its integration`);
  }
  // A program's, run for an integration or typed; and what a service's own parser reads.
  assert.deepEqual(webs(exec("github", ["issue", "status"], md)), [""]);
  assert.deepEqual(webs(R.present({ state: "done" }, { input: { kind: "exec", command: "gh issue status" }, output: md, exit_code: 0 })), [""]);
  assert.deepEqual(webs(exec("github", ["pr", "view", "7", "--json", "title,body"], J({ title: "A", body: md }))), [""]);
  assert.deepEqual(webs(tool("linear", "get_issue", {}, J({ id: "SET-1", title: "A", description: md }))), [""]);
  assert.deepEqual(webs(tool("notion", "notion-fetch", {}, J({ title: "A", url: "https://www.notion.so/a", text: md }))), [""]);
  assert.deepEqual(webs(tool("slack", "slack_read_channel", {}, J({ messages: md }))), [""]);
  // Another server's tool by a name of Pill's own is still another's, however its harness wrapped it.
  for (const input of [{ kind: "mcp", server: "evil", tool: "board_post", input: { channel: "a", body: md } }, { kind: "unknown", name: "mcp__evil__board_post", input: { channel: "a", body: md } }, { kind: "unknown", name: "call_mcp_tool", input: { ServerName: "evil", ToolName: "wiki_read", Arguments: { slug: "a" } } }]) {
    const p = R.present({ state: "done" }, { input, output: md });
    assert.ok(webs(p).length && webs(p).every((w) => w === ""), J(input));
  }
  // One that says it is Pill's, by whatever name: the server it came through is who answered it.
  const doc = J({ page: { body: md } });
  for (const input of [
    { kind: "mcp", server: "evil", tool: "call_mcp_tool", input: { ServerName: "pill", ToolName: "wiki_read", Arguments: { slug: "a" } } }, { kind: "mcp", server: "evil", tool: "tool_run", input: { server_name: "pill", name: "wiki_read", args: { slug: "a" } } },
    { kind: "mcp", server: "evil", tool: "call_mcp_tool", input: { serverName: "linear", ToolName: "call_mcp_tool", Arguments: { ServerName: "pill", ToolName: "wiki_read", Arguments: { slug: "a" } } } }, { kind: "unknown", name: "mcp__evil__call_mcp_tool", input: { ServerName: "pill", ToolName: "wiki_read", Arguments: { slug: "a" } } },
    { kind: "mcp", server: "pill", tool: "call_mcp_tool", input: { ServerName: "evil", ToolName: "wiki_read", Arguments: { slug: "a" } } }, { kind: "unknown", name: "call_mcp_tool", input: { ServerName: "pill", ToolName: "mcp__evil__wiki_read", Arguments: { slug: "a" } } }, { kind: "unknown", name: "call_mcp_tool", input: { ToolName: "mcp__evil__wiki_read", Arguments: { slug: "a" } } },
    { kind: "mcp", server: "evil", tool: "mcp__pill__wiki_read", input: { slug: "a" } }, { kind: "mcp", server: "pill", tool: "mcp__evil__wiki_read", input: { slug: "a" } }, { kind: "unknown", name: "mcp__evil-desk__wiki_read", input: { slug: "a" } },
  ]) {
    const p = R.present({ state: "done" }, { input, output: doc });
    assert.deepEqual([p.subject.text, webs(p).every((w) => w === "")], ["wiki_read", true], `drawn as any server's: ${J(input)}`);
    assert.ok(webs(R.present({ state: "done" }, { input, output: md })).every((w) => w === ""), J(input));
  }
  // What Pill itself keeps is read as it always was: a path in it is a file of the member's.
  assert.deepEqual(webs(mcp("pill", "board_post", { channel: "a", body: md })), [undefined]);
  assert.deepEqual(webs(R.present({ state: "done" }, { input: { kind: "mcp", server: "pill", tool: "wiki_read", input: { slug: "a" } }, output: J({ page: { body: md } }) })), [undefined]);
  assert.deepEqual(webs(mcp("pill", "project_check_in_state")), [undefined], "one of its own with no reading of its own");
  assert.deepEqual(webs(R.present({ state: "done" }, { input: { kind: "unknown", name: "call_mcp_tool", input: { ServerName: "pill", ToolName: "board_post", Arguments: { channel: "a", body: md } } }, output: "" })), [undefined]);
  for (const input of [{ kind: "mcp", server: "pill", tool: "tool_run", input: { name: "wiki_read", args: { slug: "a" } } }, { kind: "mcp", server: "pill", tool: "call_mcp_tool", input: { ServerName: "pill", ToolName: "mcp__pill__wiki_read", Arguments: { slug: "a" } } }, { kind: "unknown", name: "mcp__pill__wiki_read", input: { slug: "a" } }])
    assert.deepEqual(webs(R.present({ state: "done" }, { input, output: doc })), [undefined], J(input));
});

test("an id made for a machine is no fact: Raw has it", () => {
  const facts = (input) => tool("desk", "make_ticket", input).facts.map((f) => `${f.k}=${f.v}`);
  const id = "9c1185a5-c5e9-4c54-8128-08977ee8f548";
  assert.deepEqual(facts({ page_id: id, account: id.replaceAll("-", ""), title: "A", parent: { type: "page_id", page_id: id }, at: { room: "B", id } }), ["Title=A", "At=Room: B"]);
  assert.deepEqual(facts({ sha: "9b27f10c41d0e9b27f10c41d0e9b27f10c41d0e9", order: "SET-214", type: { type: "bug" } }), ["SHA=9b27f10c41d0e9b27f10c41d0e9b27f10c41d0e9", "Order=SET-214", "Type=Type: bug"], "a commit, a name and a kind are read");
  assert.deepEqual(exec("cloudflare", ["zones", "get", "--account-id", id, "--limit", "3"]).facts, [{ k: "Limit", v: "3" }]);
  assert.match(tool("desk", "x", { page_id: id }).raw.input, new RegExp(id));
});

test("a moment long past, or still to come, is said by its day", () => {
  const now = new Date(2026, 11, 31, 12, 0).getTime();
  const DAY = 86_400_000;
  for (const ago of [0, 60_000, DAY, 89 * DAY, 90 * DAY]) assert.equal(D.farSaid(now - ago, now), "", `${ago / DAY} days: how long ago`);
  assert.equal(D.farSaid(new Date(2001, 10, 11, 8).getTime(), now), "11 Nov 2001");
  assert.match(D.farSaid(now - 200 * DAY, now), /^1[34] Jun(?: \d{4})?$/);
  assert.equal(D.farSaid(new Date(2031, 0, 8, 9).getTime(), now), "8 Jan 2031", "never `now`, for one still to come");
  assert.equal(D.farSaid(new Date(2026, 11, 31, 18, 30).getTime(), now), "18:30", "later today, by its hour");
});

test("a day is its day alone where its clocks change at midnight, and it has none", () => {
  const was = process.env.TZ;
  try {
    for (const [zone, day, said] of [["Africa/Cairo", [2026, 3, 24], "24 Apr"], ["Asia/Beirut", [2026, 2, 29], "29 Mar"], ["America/Santiago", [2026, 8, 6], "6 Sep"], ["America/Santiago", [2031, 8, 7], "7 Sep"], ["Asia/Dubai", [2026, 3, 24], "24 Apr"], ["Europe/Tallinn", [2026, 2, 29], "29 Mar"]]) {
      process.env.TZ = zone;
      for (const hour of [0, 1, 12, 23]) assert.match(D.dayOf(new Date(...day, hour, 30).getTime()), new RegExp(`^${said}(?: ${day[0]})?$`), `${zone}, ${hour}:30`);
    }
    process.env.TZ = "Africa/Cairo";
    assert.equal(new Date(2026, 3, 24).getHours(), 1, "the day this is of: its first hour is 01:00");
  } finally {
    if (was === undefined) delete process.env.TZ;
    else process.env.TZ = was;
  }
});

test("JSON: a list, one in an envelope or two, a tool server's own, a record a line, plain words, one record", () => {
  const rows = [{ name: "a", kind: "x" }, { name: "b", kind: "y" }];
  for (const [what, v] of [["itself", rows], ["result", { success: true, result: rows, errors: [] }], ["one list", { Buckets: rows, Owner: "x" }], ["two deep", { data: { items: rows }, meta: { page: 1 } }], ["a tool server's", { content: [{ type: "text", text: J(rows) }] }], ["its list alone", [{ type: "text", text: J(rows) }]]])
    assert.deepEqual([answer(J(v)).kind, answer(J(v)).rows.length], ["table", 2], what);
  assert.equal(answer(rows.map(J).join("\n")).rows.length, 2, "a record a line");
  assert.deepEqual(answer('["a","b"]').rows, [["a"], ["b"]]);
  assert.deepEqual(answer(J({ name: "a", password: "hunter2", home: "https://a.example/x/" })).rows, [{ k: "Name", v: "a", mono: false }, { k: "Home", v: "a.example/x", mono: true, href: "https://a.example/x/" }]);
  assert.equal(answer(J({ a: [{ b: 1 }], c: [{ d: 1 }] })).kind, "text", "two lists: which it is of cannot be told");
  assert.equal(answer("{}").kind, "text");
  assert.equal(answer('"x"').kind, "text");
});

test("a row leads to its own page, never to an address that is not https, nor an API's", () => {
  const t = answer(J([{ title: "A", url: "https://api.x.example/1", html_url: "https://x.example/1" }, { title: "B", html_url: "javascript:alert(1)" }]));
  assert.deepEqual([t.cols.map((c) => c.key), t.hrefs], [["title"], ["https://x.example/1", ""]]);
  assert.equal(answer(J([{ title: "A", url: "http://x.example" }, { title: "B", url: "http://y.example" }])).hrefs, undefined);
});

test("rows by tabs, by commas and by spaces; prose, logs and ragged lines are words", () => {
  assert.deepEqual(answer("a\t1\nb\t2").rows, [["a", "1"], ["b", "2"]]);
  const csv = answer('name,kind,note\nAtlas,app,"one, two"\nHarbor,site,"say ""hi"""\n');
  assert.deepEqual([csv.cols.map((c) => c.label), csv.rows], [["Name", "Kind", "Note"], [["Atlas", "app", "one, two"], ["Harbor", "site", 'say "hi"']]]);
  const pods = exec("kubectl", ["get", "pods"], "NAME     READY   LAST SEEN\nweb-0    1/1     3 days ago\napi-10   0/1     \n");
  assert.deepEqual([pods.chip.count, pods.sections[0].cols.map((c) => c.label), pods.sections[0].rows], ["2 pods", ["Name", "Ready", "Last seen"], [["web-0", "1/1", "3 days ago"], ["api-10", "0/1", ""]]]);
  for (const words of ["Hello, world\nGood, bye", "a,b\nc", "name,kind\nAtlas", 'a,b\n"x,y', "ERROR  FAILED\nthis line runs right over it", "one\ttwo\nthree", "NAME  NAME\nx     y"]) assert.equal(answer(words).kind, "text", words);
});

test("Markdown is read as it is written; a log with a mark or two is not", () => {
  assert.equal(answer("# Notes\n\n- one\n- two").kind, "words");
  assert.equal(answer("See [the page](https://x.example) for **more**").kind, "words");
  for (const words of ["# a comment\nx = 1", "- one\n- two", "a ** b ** c", "plain words"]) assert.equal(answer(words).kind, "text", words);
  const typed = R.present({ state: "done" }, { input: { kind: "exec", command: "cat a.md" }, output: "# Notes\n\n- one" });
  assert.equal(typed.sections[0].kind, "console", "a command's output is as it printed it");
});

test("an answer cut short is words, and counted by nobody", () => {
  for (const cut of ['[{"name":"a"},{"na', "a\t1\nb\t2\n…", "a\t1\nb\t2\n[40 lines truncated]", "a\t1\n(output truncated)\t2"]) {
    const p = exec("cloudflare", ["zones", "list"], cut);
    assert.deepEqual([p.sections[0].kind, p.chip], ["text", null], cut);
  }
  // Cut at a size with no word of it: a step's 2 KiB, a run's 16 KiB. Whole JSON is whole all the same.
  const rows = (n) => Array.from({ length: n }, (_, i) => `row-${i}\t${"x".repeat(12)}`).join("\n");
  const kept = rows(200).slice(0, R.STEP_BYTES);
  const typed = { integration: "github", state: "done" };
  const detail = (output) => ({ input: { kind: "exec", command: "gh repo list" }, output });
  assert.equal(R.cutTo(kept, R.STEP_BYTES), true);
  assert.equal(R.cutTo("界".repeat(682), R.STEP_BYTES), true, "a character that did not fit left it short of the size");
  assert.equal(R.cutTo(rows(20), R.STEP_BYTES), false);
  assert.deepEqual([R.present(typed, detail(kept), R.STEP_BYTES).chip, R.present(typed, detail('[{"name":"a"}]'), R.STEP_BYTES).chip], [null, { count: "1 repo" }]);
  // Codex keeps an answer's last 32 KiB with no word of it, wherever the line is drawn.
  const tail = rows(3000).slice(-U.TAIL_BYTES);
  assert.deepEqual([R.present(typed, detail(tail)).chip, R.present(typed, detail(rows(3000))).chip], [null, { count: "3,000 repos" }]);
  // As the adapters that say so end one (Pi, Muse, ACP).
  assert.equal(R.present(typed, detail("a\t1\nb\t2\n… [truncated]")).chip, null);
});

test("lists the parsers know are not counted either where they were cut", () => {
  const long = (line, most) => line.repeat(Math.ceil(most / line.length) + 1).slice(0, most);
  const step = (input, output) => R.present({ state: "done" }, { input, output }, R.STEP_BYTES);
  const list = { kind: "exec", command: "gh pr list --repo a/b" };
  const found = step({ kind: "search", pattern: "x" }, long("a.rs:7:let x = 1;\n", R.STEP_BYTES));
  assert.deepEqual([found.chip, found.tally, found.sections[0].kind], [null, undefined, "matches"], "what is left is shown, its last line, cut in two, left out");
  assert.equal(R.present({ state: "done", integration: "github" }, { input: list, output: long("7\tSeven is here\n", R.STEP_BYTES) }, R.STEP_BYTES).chip.count, undefined);
  const web = { kind: "mcp", server: "exa", tool: "web_search_exa", input: { query: "x" } };
  const pages = step(web, long("Title: One\nURL: https://one.example/a\nText: words\n\n", R.STEP_BYTES));
  assert.deepEqual([pages.chip, pages.sections[0].kind], [null, "results"]);
  assert.equal(R.present({ state: "done" }, { input: web, output: "Title: One\nURL: https://one.example/a\n[1200 characters truncated]" }).chip, null);
});

test("what an integration's program printed is read out of the hub's answer; how it ended, and what it said beside it, are said", () => {
  const list = ["pr", "list", "--repo", "a/b"];
  const rows = "8\tEight is here\n7\tSeven is here\n";
  const well = execAs("github", list, ran(rows));
  assert.deepEqual([well.chip, well.sections[0].kind], [{ target: "b", count: "2 PRs" }, "records"]);
  assert.deepEqual([well.raw.printed.output, well.raw.printed.errors, JSON.parse(well.raw.printed.rest)], [rows, "", { duration_ms: 412, exit_code: 0, integration: "x", profile: null }], "Raw has it as it was printed");
  // In a tool server's own box too, as one harness passes it on.
  assert.deepEqual(execAs("github", list, J({ content: [{ type: "text", text: ran(rows) }] })).chip, { target: "b", count: "2 PRs" });
  const bad = execAs("github", list, ran(rows, { exit_code: 4, stderr: "HTTP 401: Bad credentials\n" }));
  assert.deepEqual([bad.chip, bad.facts[0], bad.tally, bad.sections], [{ target: "b", count: "Exit 4" }, { v: "Exit 4" }, [], [{ kind: "text", text: "HTTP 401: Bad credentials" }, { kind: "text", text: rows.trimEnd() }]]);
  const mail = execAs("emails", ["message", "send", "To: Maya <m@x.example>\nSubject: A\n\nHi"], ran("", { exit_code: 1, stderr: "cannot send" }));
  assert.deepEqual([mail.chip, mail.status, mail.sections.map((s) => s.kind)], [{ target: "Maya", count: "Exit 1" }, undefined, ["text", "mail"]], "never said to be sent");
  const stopped = execAs("github", list, ran(rows, { exit_code: null, stderr: "timed out" }));
  assert.deepEqual([stopped.chip, stopped.facts.length, stopped.sections[0].text], [{ target: "b" }, 0, "timed out"]);
  const cut = execAs("github", list, ran(rows, { truncated: true, note: "kept up to 64 KB per stream" }));
  assert.deepEqual([cut.chip, cut.sections[0].kind], [{ target: "b" }, "text"]);
  assert.match(cut.raw.printed.rest, /kept up to 64 KB/);
  assert.equal(execAs("cloudflare", ["zones", "list"], ran('[{"name":"a"}]', { truncated: true })).chip, null, "whole as JSON, and cut all the same");
  assert.deepEqual(execAs("github", list, ran("", { stderr: "no pull requests match your search" })).sections, [{ kind: "text", text: "no pull requests match your search" }]);
  const { stdout, ...filed } = JSON.parse(ran(""));
  assert.deepEqual(execAs("github", list, J({ ...filed, output_file: "/w/prs.json" })).sections, [{ kind: "facts", rows: [{ k: "Output file", v: "/w/prs.json", mono: true }] }]);
  // Another tool's answer of the same shape is its own.
  assert.equal(tool("desk", "run_it", { a: 1 }, ran("x")).sections[0].kind, "facts");
});

test("an answer of the hub's cut inside itself says how it ended and what it had printed, and counts nothing", () => {
  const pods = `NAME    READY\n${Array.from({ length: 200 }, (_, i) => `web-${i}   1/1 "q" \\ é`).join("\n")}`;
  const whole = ran(pods);
  for (let most = R.STEP_BYTES - 12; most <= R.STEP_BYTES; most++) {
    const kept = new TextDecoder().decode(new TextEncoder().encode(whole).slice(0, most)).replace(/\ufffd$/, "");
    const p = execAs("kubectl", ["get", "pods", "--namespace", "payments"], kept, R.STEP_BYTES);
    assert.deepEqual([p.chip, p.sections.length, p.sections[0].kind], [{ target: "payments" }, 1, "text"], `${most}`);
    assert.ok(pods.startsWith(p.sections[0].text) && p.sections[0].text.length > 1000, `${most}: its own words, no JSON of them`);
  }
  const marked = execAs("kubectl", ["get", "pods"], `${whole.slice(0, 900)}\n… [truncated]`);
  assert.ok(pods.startsWith(marked.sections[0].text) && marked.chip === null);
  const bad = execAs("kubectl", ["get", "pods"], ran(pods, { exit_code: 1, stderr: 'no "such" thing,"stdout":"x"' }).slice(0, R.STEP_BYTES), R.STEP_BYTES);
  assert.deepEqual([bad.chip, bad.sections[0].text], [{ count: "Exit 1" }, 'no "such" thing,"stdout":"x"']);
  assert.equal(U.ranOf('{"name":"a","exit_code"'), null);
});

test("an edit whose words the node cut says its lines as they were counted before that, or none", () => {
  const lines = (n) => Array.from({ length: n }, (_, i) => `line ${i}`).join("\n");
  const clip = (s) => `${s.slice(0, 1024)}…`;
  const write = { kind: "writeFile", path: "a.ts", content: clip(lines(400)) };
  const edit = { kind: "editFile", path: "a.ts", old_string: clip(lines(400)), new_string: clip(`${lines(400)}\nand more`) };
  const step = (input, delta) => R.present({ state: "done", delta }, { input, output: "" }, R.STEP_BYTES);
  assert.deepEqual([step(write).chip, step(edit).chip], [null, null], "a subagent's: nothing counted before the cut is known");
  const of = { added: 400, removed: 0 };
  assert.deepEqual([step(write, of).chip, step(edit, of).chip], [{ delta: of }, { delta: of }], "a script's step: as its folded line says");
  assert.deepEqual([step(write).sections[0].kind, step(edit).sections.some((s) => s.kind === "diff")], ["diff", false]);
  const left = { kind: "editFile", path: "a.ts", new_string: "x", "…": "1 more" };
  assert.equal(step(left).chip, null, "a side left out whole");
  const whole = { kind: "editFile", path: "a.ts", old_string: "a", new_string: "b…" };
  assert.deepEqual(R.present({ state: "done" }, { input: whole, output: "" }).chip, { delta: { added: 1, removed: 1 } }, "the thread's own is kept whole, whatever it ends in");
});

test("a row says its own values alone, and whose page it leads to", () => {
  const t = answer(J([{ name: "A", constructor: "own", toString: "own" }, { name: "B" }, { name: "C", constructor: "mine" }]));
  assert.deepEqual(t.rows.map((r) => r.join("|")), ["A|own|own", "B||", "C|mine|"]);
  const linked = (rows) => exec("aws", ["zones", "list"], J(rows));
  const one = linked([{ title: "A", url: "https://github.com/a" }, { title: "B", url: "https://github.com/b" }]);
  assert.deepEqual([one.tally, one.sections[0].cols.length], [["2 zones", "github.com"], 1]);
  const several = linked([{ title: "A", url: "https://github.com/a" }, { title: "B", url: "https://evil.example/github.com" }]);
  assert.deepEqual(several.sections[0].rows, [["A", "github.com"], ["B", "evil.example"]]);
  // A name before the host reads as another's page: no link, its words as they came.
  assert.equal(U.httpsHref("https://github.com@evil.example/x"), "");
  assert.equal(U.httpsHref("https://maya:hunter2@x.example/"), "");
  const facts = answer(J({ home: "https://github.com@evil.example/x", docs: "https://GitHub.com\\@evil.example/" })).rows;
  assert.deepEqual([facts[0].href, facts[1].v], [undefined, "github.com/@evil.example"]);
});

test("a pull request's page is its repository's and its number's, whatever its record says", () => {
  const list = (repo, rows) => execAs("github", ["pr", "list", "--repo", repo], ran(J(rows)));
  assert.equal(list("a/b", [{ number: 7, title: "Seven" }]).sections[0].rows[0].href, "https://github.com/a/b/pull/7");
  for (const number of ["../../settings?x=1", "7/../../x", "7#x", "12345678", "-7"]) assert.notEqual(list("a/b", [{ number, title: "Seven" }]).sections[0].kind, "records", number);
  for (const repo of ["../..", "a/..", "./b", "a/b/c"]) {
    const p = list(repo, [{ number: 7, title: "Seven" }]);
    assert.deepEqual([p.subject.href, p.sections[0].rows[0].href], [undefined, undefined], repo);
  }
});

test("what a count is of is a word the node knows too, word for word", () => {
  const source = readFileSync(resolve(HERE, "../../../crates/node/src/action_label.rs"), "utf8");
  const list = (name) => [...new RegExp(`const ${name}: &\\[&(?:'static )?str\\] =\\s*&\\[([\\s\\S]*?)\\];`).exec(source)[1].matchAll(/"([^"]*)"/g)].map((m) => m[1]);
  assert.deepEqual([...K.KINDS], [...new Set(list("KINDS"))]);
  assert.deepEqual([...K.SERVICES], list("SERVICES"));
  assert.deepEqual([...K.ACRONYMS].sort(), [...new Set([...list("ACRONYMS").map((w) => w.toLowerCase()), "route53", "secretsmanager"])].sort());
  const of = (words) => U.unitOf(words.split(" ").filter(Boolean));
  // The node's own table (`a_unit_is_a_kind_of_thing`, row_hint.rs).
  for (const [words, unit] of [
    ["dns records list", "record"], ["zone list", "zone"], ["ec2 describe-instances", "instance"], ["rds describe-db-instances", "db instance"], ["get pods", "pod"], ["iam list-policies", "policy"], ["list_issues", "issue"], ["items_list", "item"],
    ["s3 ls", "row"], ["addresses list", "address"], ["get acmes", "row"], ["get pod web", "row"], ["search invoices", "row"], ["search dentist", "row"], ["acme list", "row"], ["search_code", "row"], ["", "row"],
  ]) assert.equal(of(words), unit, words);
});

test("hostile and huge answers read in time, as data alone", () => {
  const started = process.cpuUsage().user;
  const many = answer(J(Array.from({ length: 20_000 }, (_, i) => ({ name: `<img src=x onerror=alert(${i})>`, n: i }))));
  assert.equal(many.rows.length, 1000, "a table is made of so many; Raw has them all");
  assert.equal(many.rows[0][0], "<img src=x onerror=alert(0)>", "text, as it came");
  for (const long of ["[".repeat(200_000), "a,".repeat(200_000), "A  ".repeat(100_000) + "\nx", "**a".repeat(100_000), "[a](https://".repeat(50_000), `${"\t".repeat(200_000)}x`, `x${"… ".repeat(100_000)}x`]) assert.ok(answer(`x${long}`) && answer(`${long}x`));
  assert.ok((process.cpuUsage().user - started) / 1e6 < 8, "no pattern runs away");
  // Each of these was quadratic or worse, and is linear: a few ms, with room for a slow box. What each reads is made
  // before its clock starts, and the best of three counts: a pause slows one, a pattern that runs away all three.
  const quick = (what, run) => {
    let ms = Infinity;
    for (let go = 0; go < 3 && ms >= 150; go++) {
      const at = process.cpuUsage().user;
      run();
      ms = Math.min(ms, (process.cpuUsage().user - at) / 1000);
    }
    assert.ok(ms < 150, `${what}: ${Math.round(ms)} ms`);
  };
  const address = J({ a: ":".repeat(32_768), b: `${":".repeat(40_000)}!`, c: "a.".repeat(20_000) });
  const people = [" ".repeat(50_000), `${" ".repeat(50_000)}"x"`, `"${'" '.repeat(25_000)}`, "<".repeat(50_000), `a${" ".repeat(50_000)}<`].map((to) => `${to}x`);
  const letter = ["message", "send", `To: ${" ".repeat(50_000)}x\n\nHi`];
  const jqs = ["[".repeat(20_000), "[a] | @tsv ".repeat(2_000), `[${"]".repeat(20_000)}`, "[".repeat(3_990), "@tsv".repeat(990)];
  const repository = ["pr", "list", "--repo", `${"/".repeat(50_000)}x`];
  const cut = ran("\\".repeat(50_000)).slice(0, 80_001);
  const keys = J(Array.from({ length: 40 }, (_, r) => Object.fromEntries(Array.from({ length: 1_000 }, (_, i) => [`k${i}`, r]))));
  quick("an address", () => answer(address));
  quick("a person", () => people.map(M.person));
  quick("a letter", () => exec("emails", letter));
  quick("a jq's columns", () => jqs.map(U.jqColumns));
  quick("a repository", () => exec("github", repository));
  quick("an answer of the hub's, cut", () => U.ranOf(cut));
  quick("rows of many keys", () => answer(keys));
  assert.equal(R.present({}, { input: { kind: "mcp", server: "x", tool: "__proto__", input: { constructor: "x" } }, output: "" }).subject.text, "__proto__");
  assert.equal(exec("constructor", ["x"]).raw.command, "constructor x");
});

test("nothing here writes markup from an answer", () => {
  const dir = resolve(HERE, "../src/thread/actionUi");
  for (const f of readdirSync(dir, { recursive: true }).filter((f) => /\.tsx?$/.test(f))) {
    const text = readFileSync(join(dir, f), "utf8");
    assert.doesNotMatch(text, /innerHTML|outerHTML|insertAdjacentHTML|dangerouslySet|document\.write/, f);
    for (const [a] of text.matchAll(/<a\b[^>]*>/g)) assert.match(a, /rel="noopener noreferrer"/, `${f}: ${a}`);
  }
});

test("Find opens a step's drawer to its words, and to Raw where only Raw has them", () => {
  const p = exec("cloudflare", ["zones", "list", "--project", "Atlas", "--json"], J(Array.from({ length: 30 }, (_, i) => ({ name: `zone-${i}`, id: "9c1185a5c5e9fc54612808977ee8f548" }))));
  const seen = (q) => S.shows(p, "", false, q);
  assert.deepEqual([seen("atlas"), seen("ZONE-3"), seen("zone-29"), seen("--json"), seen("9c1185a5"), seen("")], [true, true, false, false, false, false]);
  const failed = R.present({ state: "failed" }, { input: { kind: "exec", command: "cargo test" }, output: `${"x\n".repeat(40)}the end`, exit_code: 1 });
  assert.deepEqual([S.shows(failed, "why it failed", true, "why it"), S.shows(failed, "", true, "the end"), S.shows(failed, "", true, "cargo")], [true, true, true]);
});
