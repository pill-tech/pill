// What an action's drawer is read from (thread/actionUi): the showcase turn's own calls (demo/nativeActions.mjs), each
// read into the shape it is drawn in, and the ways an answer can be cut short, odd or hostile without the drawer saying
// what is not so.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

// Its own repository, whatever a picture of it was asked to list.
delete process.env.PILL_DEMO_NATIVE_REPO;
const { nativeActionsWork, ran } = await import("../demo/nativeActions.mjs");
const { present } = await load("thread/actionUi/registry");
const U = await load("thread/actionUi/parsers/universal");
const C = await load("thread/actionUi/parsers/coding");
const M = await load("thread/actionUi/parsers/messaging");
const P = await load("thread/actionUi/reason");

const steps = nativeActionsWork("x", "mem_1", Date.parse("2026-12-30T12:00:00Z"));
const read = (block) => {
  const s = steps.find((x) => x.block === block);
  return present({ toolId: s.entry.tool_id, integration: s.entry.integration, state: s.entry.state }, s.detail);
};
/** Called through Pill's tool, whose answer holds what the program printed (`ran`). */
const exec = (integration, args, stdout, more = {}) => present({ integration, state: "done", ...more }, { input: { kind: "mcp", server: "pill", tool: "integration_exec", input: { integration, args } }, output: ran(integration, stdout) });

test("a pull request list is read by the columns its own --jq names", () => {
  const p = read("pr");
  assert.deepEqual(p.chip, { target: "trading-core", count: "14 PRs" });
  assert.deepEqual(p.facts, [{ k: "State", v: "all" }, { k: "Limit", v: "14" }], "the plumbing (--json, --jq) is Raw's");
  const [s] = p.sections;
  assert.equal(s.kind, "records");
  assert.deepEqual(p.tally, ["2 open", "1 draft", "10 merged", "1 closed"]);
  assert.equal(s.rows[0].id, "#772");
  assert.equal(s.rows[0].state, "Draft");
  assert.equal(s.rows[0].code, "4f2a91c");
  assert.equal(s.rows[0].href, "https://github.com/northwind/trading-core/pull/772");
  assert.match(p.raw.command, /^gh pr list --repo northwind\/trading-core .*--jq '.*@tsv'$/);
});

test("the same list as JSON, as gh's own columns, empty, and as words it cannot read", () => {
  const json = exec("github", ["pr", "list", "-R", "a/b", "--json", "number,title,state"], JSON.stringify([{ number: 7, title: "Seven", state: "MERGED", url: "javascript:alert(1)" }]));
  assert.equal(json.sections[0].rows[0].state, "Merged");
  assert.equal(json.sections[0].rows[0].href, "https://github.com/a/b/pull/7", "an address that is not https is never a link");
  const plain = exec("github", ["pr", "list"], "12\tFix the thing\tfix-thing\tOPEN\t2026-12-01T10:00:00Z");
  assert.deepEqual([plain.sections[0].rows[0].id, plain.sections[0].rows[0].title, plain.sections[0].rows[0].href], ["#12", "Fix the thing", undefined]);
  assert.deepEqual(exec("github", ["pr", "list", "--json", "number"], "[]").sections, []);
  assert.equal(exec("github", ["pr", "list"], "no pull requests match").sections[0].kind, "text");
});

test("gh run in a shell reads as the integration does; a pipeline stays a command", () => {
  const sh = (command) => present({ state: "done", integration: "github" }, { input: { kind: "exec", command }, output: "" });
  assert.deepEqual(sh("gh pr list --repo a/b").subject.text, "a/b");
  assert.equal(sh("gh pr list | head").sections[0].kind, "console");
});

test("a change is counted from its patch, and numbered only where the patch says where it is", () => {
  const p = read("edit");
  assert.deepEqual(p.chip.delta, { added: 42, removed: 8 });
  assert.equal(p.sections[0].numbered, true);
  const e = present({ state: "done" }, { input: { kind: "editFile", path: "a.ts", old_string: "one\ntwo\nthree", new_string: "one\n2\nthree" }, output: "" });
  assert.deepEqual(e.chip.delta, { added: 1, removed: 1 });
  assert.equal(e.sections[0].numbered, false, "old and new words alone say no line of the file");
  assert.match(C.clipPatch(p.sections[0].patch, 5), /^@@ -1,3 \+1,4 @@\n/);
});

test("code found is gathered by file, a web search by page", () => {
  const g = read("grep");
  assert.deepEqual([g.chip.count, g.tally, g.facts], ["6 matches", ["6 matches", "4 files"], [{ k: "In", v: "crates/", mono: true }]], "what it was given is a chip, what came back a tally");
  const w = read("web");
  assert.equal(w.sections[0].rows.length, 6);
  assert.equal(w.sections[0].rows[0].host, "docs.rs");
});

test("a message says who it went to, and Delivered only where the answer did", () => {
  const m = read("mail");
  assert.deepEqual([m.chip.target, m.person.address, m.status, m.sections[0].subject], ["Maya Lindqvist", "maya@northwind.example", "sent", "Settlement rounding changes on Thursday"]);
  assert.equal(read("text").sections[0].said, "delivered");
  assert.equal(read("text").chip, null, "a bare number is never on the folded line");
  assert.equal(read("text").person.address, "+14155550132");
  assert.deepEqual(M.person("maya@northwind.example"), { name: "maya@northwind.example", address: "maya@northwind.example" });
});

test("a channel message is never Sent under its bubble where it was held, left out or its answer cannot be read", () => {
  const input = { to: "Dana", messages: ["The banners are late."] };
  const direct = { kind: "mcp", server: "pill", tool: "channel_send", input };
  const throughRun = { kind: "mcp", server: "pill", tool: "tool_run", input: { name: "channel_send", args: input } };
  const answer = (output) => JSON.stringify({ output, revision: 7 });
  const ask = { id: "ask_01JD0000000000000000000001", title: "Send to Dana?", state: "open", parts: [{ does: "Send to Dana: ".padEnd(3_000, "x") }] };
  const raised = answer({ ask, kind: "raised" });
  const boxed = (text, more = {}) => JSON.stringify({ content: [{ type: "text", text }], ...more });
  const sent = answer({ kind: "channel_sent", channel: "Example line", messages: input.messages });
  const skipped = answer({ kind: "skipped", reason: "nothing was sent: it waits for the answer to ask" });
  for (const call of [direct, throughRun]) {
    const bubble = (output, state = "done", most) => {
      const v = present({ toolId: "channel_send", state }, { input: call, output }, most);
      assert.equal(v.status, undefined, "said under the bubble alone");
      const s = v.sections.find((x) => x.kind === "bubble");
      assert.equal(s.body, "The banners are late.");
      return s.said;
    };
    assert.equal(bubble(sent), "sent");
    assert.equal(bubble(boxed(sent)), "sent");
    for (const [what, output] of Object.entries({
      raised,
      "raised, in an envelope": boxed(raised),
      "raised, its ask settled": answer({ ask: { ...ask, state: "withdrawn" }, kind: "raised" }),
      skipped,
      "skipped, in an envelope": boxed(skipped),
      error: JSON.stringify({ error: "the member said no to exactly this" }),
      "an error in its envelope": boxed("1 of 3 went out", { isError: true }),
    })) assert.equal(bubble(output), undefined, what);
    // A script's step keeps 2 KB of its answer: the ask alone may be longer, and what is left is no JSON.
    assert.equal(bubble(raised.slice(0, 2_048), "done", 2_048), undefined, "raised, cut");
    assert.equal(bubble(sent, "running"), undefined);
  }
});

test("a post says its number, a job where it runs and never how it ended", () => {
  const b = read("post");
  assert.deepEqual([b.chip.count, b.subject.text], ["#4182", "#4182"]);
  assert.deepEqual(b.facts.find((f) => f.once), { k: "Channel", v: "releases/settlement", once: true }, "left out where the line says it");
  const j = read("job");
  assert.deepEqual([j.chip.target, j.status], ["large sandbox", "started"]);
});

test("an integration nothing here knows: its records as a table, ids and what every row says alike left out of it", () => {
  const p = read("dns");
  assert.equal(p.subject.text, "dns records list");
  const [s] = p.sections;
  assert.deepEqual(s.cols.map((c) => c.label), ["Name", "Type", "Content", "Proxiable", "Proxied", "Modified"]);
  assert.deepEqual(p.facts, [{ k: "Zone", v: "northwind.example" }]);
  assert.deepEqual(p.tally, ["6 records", "TTL 300"], "the zone the command asked for is not said again for every row repeating it");
  assert.deepEqual(p.chip, { target: "northwind.example", count: "6 records" });
  assert.deepEqual(read("aws").chip, { target: "staging" });
  assert.deepEqual(read("aws").sections[0].rows.map((f) => [f.k, f.mono]), [["User ID", true], ["Account", true], ["ARN", true]], "ids side by side are set alike");
  const facts = (o) => exec("aws", ["x", "get-y"], JSON.stringify(o)).sections[0].rows.map((f) => f.mono);
  assert.deepEqual(facts({ Name: "Staging 2 West", Plan: "Enterprise", Region: "eu-central-1" }), [false, false, false], "words and plain names are not");
});

test("a list is counted in its command's own word, and a folded line never says a person's address or an id", () => {
  const of = (words, n) => U.countOf({ kind: "cli", program: "x", words: words.split(" ") }, n);
  assert.deepEqual([of("dns records list", 1), of("zone list", 3), of("ec2 describe-instances", 2), of("get pods", 4), of("iam list-policies", 1), of("s3 ls", 5), of("addresses list", 1)], ["1 record", "3 zones", "2 instances", "4 pods", "1 policy", "5 rows", "1 address"]);
  const chip = (args) => exec("aws", args, "").chip;
  assert.equal(chip(["x", "y", "--profile", "maya@northwind.example"]), null);
  assert.equal(chip(["x", "y", "--project", "9c1185a5c5e9fc54612808977ee8f548"]), null);
  assert.equal(chip(["x", "y", "--to", "someone"]), null, "only a flag that names a place of the member's own");
});

test("Raw says an argument of several lines as it was written", () => {
  const { raw } = read("edit");
  assert.equal(raw.input, JSON.stringify({ path: "crates/settlement/src/rounding.rs" }, null, 2));
  assert.deepEqual(raw.written.map((w) => w.k), ["Patch"]);
  assert.match(raw.written[0].v, /^--- a\/crates\/settlement/);
});

test("a command that went well says nothing on its line; one that did not says its exit", () => {
  const p = read("run");
  assert.equal(p.chip, null);
  assert.equal(p.status, "exit 0", "its drawer says how it ended, which its line does not");
  assert.deepEqual([p.sections[0].kind, p.sections[0].command], ["console", "cargo test -p settlement rounding"]);
  assert.match(p.sections[0].output, /5 passed/);
  assert.equal(p.raw.command, "cargo test -p settlement rounding");
  const bad = present({ state: "done" }, { input: { kind: "exec", command: "false" }, output: "", exit_code: 2 });
  assert.deepEqual([bad.chip, bad.facts], [{ count: "Exit 2" }, [{ v: "Exit 2" }]]);
  assert.equal(bad.status, undefined, "said once");
});

test("a failure is what went wrong, then what more was said of it", () => {
  assert.deepEqual(P.reasonOf("Error 10000: Authentication error. The token has no Cache Purge permission on this zone."), { what: "Error 10000: Authentication error.", more: "The token has no Cache Purge permission on this zone." });
  assert.deepEqual(P.reasonOf("error[E0308]: mismatched types"), { what: "error[E0308]: mismatched types", more: "" });
  assert.deepEqual(P.reasonOf("Could not reach api.example.com at v2.1 today"), { what: "Could not reach api.example.com at v2.1 today", more: "" }, "a dot inside a name or a number ends no sentence");
});

test("a failed call of an integration's has no answer and no chip; a failed command keeps its console, its exit beside why", () => {
  const p = read("refused");
  assert.deepEqual([p.chip, p.sections, p.status], [null, [], undefined]);
  const purge = read("purge");
  assert.deepEqual([purge.chip, purge.facts, purge.sections.length], [{ target: "northwind.example", count: "Exit 1" }, [{ v: "Exit 1" }, { k: "Zone", v: "northwind.example" }, { v: "Everything" }], 1], "its program ended badly, its call well");
  assert.match(purge.sections[0].text, /^Error 10000: Authentication error/);
  const b = read("broke");
  assert.equal(b.chip, null, "its line says Failed, and no more");
  assert.deepEqual(b.facts, [{ v: "Exit 101" }]);
  assert.deepEqual([b.sections[0].kind, b.sections[0].command], ["console", "cargo test -p ledger"]);
  assert.match(b.sections[0].output, /residue is lost[\s\S]*13 passed; 1 failed/);
  const sh = (detail, input = { kind: "exec", command: "gh pr merge 7" }) => present({ state: "failed", integration: "github" }, { input, ...detail });
  assert.equal(sh({ output: "not mergeable", exit_code: 1 }).sections[0].kind, "console", "typed in a shell, whatever it ran");
  assert.deepEqual(sh({ output: "", exit_code: 1 }).facts, [], "its exit is the reason then, said once");
  assert.equal(sh({ output: "x", exit_code: 1 }, { kind: "unknown", name: "run_command", input: { CommandLine: "false" } }).sections[0].command, "false", "by a harness's own name for a shell");
  assert.deepEqual(present({ state: "failed" }, { input: { kind: "mcp", server: "pill", tool: "job_start", input: { command: "x" } }, output: "refused" }).sections.map((s) => s.kind).includes("table"), false);
});

test("an answer cut short, a lone word, and nothing kept", () => {
  assert.equal(exec("aws", ["s3", "ls"], '[{"Name":"a"},{"Na').sections[0].kind, "text");
  assert.equal(exec("aws", ["s3", "ls"], "3 buckets").sections[0].kind, "text");
  assert.equal(present({ state: "done" }, null), null);
  assert.equal(present({ state: "done" }, { output: "x" }), null);
});

test("a jq's columns, a command's words", () => {
  assert.deepEqual(U.jqColumns(".[] | [.number, (.title | ascii_downcase), .author.login, (if .isDraft then \"a, b\" else .state end)] | @tsv"), ["number", "title", "author", "isDraft"]);
  assert.deepEqual(U.shellWords("gh pr view 7 --json 'a b'"), ["gh", "pr", "view", "7", "--json", "a b"]);
  for (const more of ["a && b", 'a "$(b)"', 'a "`b`"', 'a "$B"', "a\nb", "a # b", "a $B"]) assert.equal(U.shellWords(more), null, more);
  assert.deepEqual([U.shellWords("a \\\n  b\n"), U.shellWords("a 'x\ny' '$5' \"\\$5\" b#c")], [["a", "b"], ["a", "x\ny", "$5", "$5", "b#c"]]);
  assert.equal(U.shellLine(["gh", "a b", "it's"]), "gh 'a b' 'it'\\''s'");
});
