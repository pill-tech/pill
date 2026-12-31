// What a flagship integration's call opens to (thread/actionUi/parsers: github, messaging, cloud, productivity). Every
// program's answer is the hub's own envelope (`integration_exec`), and what is in it has the shape the program really
// printed: taken from a call of it where one could be made (gh, himalaya, wacli, cf, aws, Better Stack, Run Cloud), else
// from its source or its published schema. The people, the repositories and the money in them are made up.
//
// Held for all of them: the folded line's chip is the universal reading's, as the node says it; nothing cut is counted; a
// link is https and says its host; no secret is a fact; and no answer, however hostile, holds the page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { SYNC_FRAMES, loadMany } from "./ts.mjs";

const [C, B, R, U, S, V, G, M, P] = await loadMany(["thread/actionUi/chip", "thread/blocks", "thread/actionUi/registry", "thread/actionUi/parsers/universal", "thread/actionUi/shows", "thread/actionUi/parsers/records", "thread/actionUi/parsers/github", "thread/actionUi/parsers/messaging", "thread/actionUi/parsers/productivity"], SYNC_FRAMES);

const J = JSON.stringify;
/** What the hub says of a program an integration ran: its keys in order, compact, as it writes it. */
const ran = (integration, stdout, more = {}) => J({ duration_ms: 832, exit_code: 0, integration, profile: "personal", stderr: "", stdout, truncated: false, ...more });
const callOf = (integration, args) => ({ kind: "mcp", server: "pill", tool: "integration_exec", input: { integration, args } });
const words = (args) => (typeof args === "string" ? args.split(" ") : args);
const exec = (integration, args, stdout = "", more = {}) => R.present({ integration, state: "done" }, { input: callOf(integration, words(args)), output: ran(integration, typeof stdout === "string" ? stdout : J(stdout), more) });
const gh = (args, stdout, more) => exec("github", args, stdout, more);
/** A tool of a server's own, its answer in the box such a server puts it in. */
const tool = (server, name, input = {}, answer = "", state = "done") => R.present({ integration: server, state }, { input: { kind: "mcp", server, tool: name, input }, output: J({ content: [{ type: "text", text: typeof answer === "string" ? answer : J(answer) }] }) });
const kinds = (p) => p.sections.map((s) => s.kind);
const cols = (s) => s.cols.map((c) => c.label);
const facts = (s) => Object.fromEntries((s.rows ?? s).map((f) => [f.k ?? f.v, f.v]));
const REPO = "northwind/trading-core";

// ------------------------------------------------------------------------------------------------------------ GitHub

const PR = {
  additions: 128, author: { is_bot: false, login: "maya-l" }, baseRefName: "main", body: "<!-- Say why. -->\n\n## Why\n\nA fill lost its **residue**.\n\n<!--\nTests?\n-->\n", changedFiles: 2, deletions: 19,
  headRefName: "settle-half-even", isDraft: false, labels: [{ id: "LA_x", name: "settlement", description: "", color: "0366d6" }], mergeStateStatus: "CLEAN", mergeable: "MERGEABLE", number: 771, reviewDecision: "APPROVED",
  state: "OPEN", statusCheckRollup: [{ __typename: "CheckRun", conclusion: "SUCCESS", name: "lint", status: "COMPLETED" }, { __typename: "CheckRun", conclusion: "", name: "build", status: "IN_PROGRESS" }, { __typename: "StatusContext", context: "deploy", state: "FAILURE" }],
  title: "Round half to even when a fill settles", updatedAt: "2026-12-30T09:12:00Z", url: `https://github.com/${REPO}/pull/771`,
};
const PR_PLAIN = `title:\tRound half to even when a fill settles\nstate:\tDRAFT\nauthor:\tmaya-l (Maya Lindqvist)\nlabels:\tsettlement, ledger\nassignees:\t\nreviewers:\ttidy-dev (Approved), niik (Requested)\nprojects:\t\nmilestone:\t\nnumber:\t771\nurl:\thttps://github.com/${REPO}/pull/771\nadditions:\t128\ndeletions:\t0\nauto-merge:\tdisabled\n--\nIts words.\n--\ntitle:\tnot a header\n`;

test("gh pr view: it as its list has it, its branches, its change, its review and its words", () => {
  const p = gh(`pr view 771 --repo ${REPO} --json number,title,state`, PR);
  assert.deepEqual([p.subject, p.chip, p.facts], [{ text: REPO, href: `https://github.com/${REPO}` }, { target: "trading-core" }, []]);
  assert.deepEqual(kinds(p), ["records", "facts", "words"]);
  assert.deepEqual(p.sections[0].rows, [{ glyph: "i-pr", hue: "go", id: "#771", title: PR.title, state: "Open", at: Date.parse(PR.updatedAt), href: PR.url }]);
  assert.deepEqual(facts(p.sections[1]), { Branch: "settle-half-even → main", Changes: "+128 −19, 2 files", Review: "Approved", Checks: "1 failed, 1 running, 1 passed", Merge: "No conflicts", Author: "maya-l", Labels: "settlement", "Merge state status": "Clean" });
  assert.equal(p.sections[2].body, "## Why\n\nA fill lost its **residue**.", "less what a template says to nobody");
  const merged = gh(`pr view 771 --repo ${REPO} --json title`, { ...PR, state: "MERGED", mergedAt: "2026-12-31T00:00:00Z", mergeable: "MERGEABLE" });
  assert.deepEqual([merged.sections[0].rows[0].state, facts(merged.sections[1]).Merge], ["Merged", undefined], "whether it can be merged is only so while it is open");
});

test("gh pr view and issue view: every field that was asked for is there to read", () => {
  // Of the branch that is out: no number was given, and none came back.
  const own = gh("pr view --json title,state,isDraft", { title: "Settle it", state: "OPEN", isDraft: true });
  assert.deepEqual([kinds(own), facts(own.sections[0])], [["facts"], { Title: "Settle it", Status: "Draft" }]);
  assert.equal(facts(gh("pr view --json title,state", { title: "Settle it", state: "MERGED" }).sections[0]).Status, "Merged");
  assert.deepEqual(facts(gh("pr view --json title,isDraft", { title: "Settle it", isDraft: false }).sections[0]), { Title: "Settle it", "Is draft": "No" });
  const numbered = gh("pr view 771 --json title,number", { title: "Settle it", number: 771 });
  assert.deepEqual([numbered.subject, facts(numbered.sections[0])], [{ text: "#771" }, { Title: "Settle it" }], "its number is what the drawer is about");
  const sha = "0c1d2e3f405162738495a6b7c8d9e0f102132435";
  const p = gh("pr view 771 --json title,mergeStateStatus,headRefOid,files,reviews,commits,closingIssuesReferences,additions,mergeable,createdAt", {
    title: "Settle it", mergeStateStatus: "BLOCKED", headRefOid: sha, additions: 12, mergeable: "UNKNOWN", createdAt: local(2031, 0, 8, 10, 0), closingIssuesReferences: [{ id: "I_x", number: 214 }],
    files: [{ path: "src/settle.rs", additions: 12, deletions: 3 }, { path: "README.md", additions: 1, deletions: 0 }], commits: [{ oid: sha, messageHeadline: "Settle it", authors: [{ login: "maya-l" }], committedDate: "2026-12-30T10:00:00Z" }],
    reviews: [{ author: { login: "maya-l" }, state: "APPROVED", body: "Right", submittedAt: "2026-12-30T10:00:00Z" }, { author: { login: "tidy-dev" }, state: "APPROVED", body: "", submittedAt: "2026-12-30T11:00:00Z" }],
  });
  assert.deepEqual(facts(p.sections[0]), { Title: "Settle it", "Merge state status": "Blocked", "Head ref oid": sha, Additions: "12", Mergeable: "Unknown", "Created at": "8 Jan 2031, 10:00", "Closing issues references": "#214" });
  const tables = p.sections.filter((s) => s.kind === "table");
  assert.deepEqual(tables.map(cols), [["File", "Changes"], ["Title", "ID", "Author", "When"], ["Author", "Comment", "When"]]);
  assert.deepEqual([tables[0].rows[0], tables[2].rows[0].slice(0, 2)], [["src/settle.rs", "+12 −3"], ["maya-l", "Right"]]);
  assert.ok(p.sections.some((s) => s.kind === "facts" && facts(s).Status === "Approved"), "what every review says alike is said over them, never left out");
  assert.deepEqual(facts(gh("pr view 771 --json title,files,reviews", { title: "A", files: [], reviews: [] }).sections[0]), { Title: "A", Files: "0", Reviews: "0" }, "none is an answer too");
  assert.doesNotMatch(J(gh("pr view 7 --json title,x", { title: "A", x: { token: "hunter2" }, apiKey: "hunter2" }).sections), /hunter2/);
  const run = gh(`run view 5 --repo ${REPO} --json jobs,headSha,event`, { headSha: sha, event: "push", conclusion: "success", status: "completed", jobs: [{ name: "lint", conclusion: "success", status: "completed" }] });
  assert.deepEqual([facts(run.sections[0])["Head SHA"], facts(run.sections[0]).Event], [sha, "push"]);
  assert.equal(facts(gh("release view v1 --json tagName,targetCommitish", { tagName: "v1", targetCommitish: "main" }).sections[0])["Target commitish"], "main");
});

test("what a --jq wrote is read under the names it says, or left to the universal reading", () => {
  const releases = gh(["release", "list", "--repo", REPO, "--json", "tagName,isDraft,isPrerelease,createdAt", "--jq", ".[] | [.tagName, .isDraft, .isPrerelease, .createdAt] | @tsv"], "v2.8.0\tfalse\tfalse\t2026-12-16T21:45:37Z\nv2.8.0-rc.1\tfalse\ttrue\t2026-12-10T22:12:56Z\n");
  assert.deepEqual([cols(releases.sections[0]), releases.sections[0].rows.map((r) => r.slice(0, 3)), releases.sections[0].hrefs], [["Name", "Tag", "Type", "Published"], [["v2.8.0", "v2.8.0", ""], ["v2.8.0-rc.1", "v2.8.0-rc.1", "Pre-release"]], ["v2.8.0", "v2.8.0-rc.1"].map((t) => `https://github.com/${REPO}/releases/tag/${t}`)]);
  const checks = gh(["pr", "checks", "7", "--json", "name,state,link,startedAt,completedAt", "--jq", ".[] | [.state, .name, .link, .startedAt, .completedAt] | @tsv"], "FAILURE\tbuild\t\t2026-12-25T14:02:37Z\t2026-12-25T14:06:35Z\nSUCCESS\tlint\t\t2026-12-25T14:02:37Z\t2026-12-25T14:02:47Z\n");
  assert.deepEqual(checks.sections[0].rows.map((r) => [r.title, r.state, r.id]), [["build", "Failed", "4 min"], ["lint", "Passed", "10 s"]]);
  const nine = (jq) => gh(["run", "list", "--repo", REPO, "--json", "x", "--jq", jq], "CI\tmain\tcompleted\tfailure\t51\tSettle it\t2026-12-31T02:19:33Z\t2026-12-31T02:19:33Z\t2026-12-31T02:21:33Z\n");
  assert.deepEqual(nine(".[] | [.workflowName, .headBranch, .status, .conclusion, .databaseId, .displayTitle, .createdAt, .startedAt, .updatedAt] | @tsv").sections[0].rows.map((r) => [r.title, r.state, r.id, r.href]), [["CI: Settle it", "Failed", "2 min", `https://github.com/${REPO}/actions/runs/51`]]);
  // A column these drawers have no place for, or one no name can be told of: every one is said by the universal reading.
  const other = gh(["run", "list", "--repo", REPO, "--json", "x", "--jq", ".[] | [.workflowName, .status, .headSha, .event] | @tsv"], "CI\tcompleted\t0c1d2e3f4051\tpush\n");
  assert.ok(cols(other.sections[0]).includes("Head SHA"), J(cols(other.sections[0])));
  assert.equal(gh(["release", "list", "--json", "x", "--jq", '.[] | "\\(.isDraft)\\t\\(.name)\\t\\(.tagName)\\t\\(.createdAt)"'], "false\tOne\tv1\t2026-12-16T21:45:37Z\n").sections[0].cols[0].label, "", "never gh's own names over another's columns");
});

test("gh pr view as it prints where nobody is at a terminal; an issue; its comments", () => {
  const p = gh(`pr view 771 -R ${REPO}`, PR_PLAIN);
  assert.deepEqual([p.sections[0].rows[0].state, p.sections[0].rows[0].glyph], ["Draft", "i-pr-draft"]);
  assert.deepEqual(facts(p.sections[1]), { Changes: "+128 −0", Author: "maya-l (Maya Lindqvist)", Reviewers: "tidy-dev (Approved), niik (Requested)", Labels: "settlement, ledger" });
  assert.equal(p.sections[2].body, "Its words.\n--\ntitle:\tnot a header");
  const comment = (login, body) => ({ id: "IC_x", author: { login }, body, createdAt: "2026-12-30T10:00:00Z", url: "https://github.com/x" });
  const i = gh(`issue view 214 --repo ${REPO} --json title,body,comments,state,number`, { title: "Residue lost", number: 214, state: "CLOSED", body: "It is.", comments: [comment("maya-l", "Seen\nit too"), comment("tidy-dev", "Fixed")] });
  assert.deepEqual([i.sections[0].rows[0].href, i.sections[0].rows[0].state, kinds(i)], [`https://github.com/${REPO}/issues/214`, "Closed", ["records", "words", "table"]]);
  assert.deepEqual([cols(i.sections[2]), i.sections[2].rows.map((r) => r.slice(0, 2))], [["Author", "Comment", "When"], [["maya-l", "Seen it too"], ["tidy-dev", "Fixed"]]]);
  assert.equal(kinds(gh("pr view 771 --comments", "author:\tx\nassociation:\tnone\nedited:\tfalse\n--\nHello\n--\n"))[0], "text", "what is said under it alone is its words");
});

const CHECKS = [["CodeQL", "pass", "2s", `https://github.com/${REPO}/runs/160`, ""], ["build (ubuntu-latest)", "fail", "3m58s", `https://github.com/${REPO}/actions/runs/51/job/16`, ""], ["label", "skipping", "0", `https://github.com/${REPO}/actions/runs/52/job/17`, ""], ["deploy", "pending", "0", "https://ci.example/9", ""]];
const PLAIN_CHECKS = `${CHECKS.map((r) => r.join("\t")).join("\n")}\n`;

test("gh pr checks: a mark and a word each, what failed first; the same where gh ends badly because of them", () => {
  const p = gh(`pr checks 771 --repo ${REPO}`, PLAIN_CHECKS);
  assert.deepEqual([p.subject, p.tally], [{ text: `${REPO} #771`, href: `https://github.com/${REPO}/pull/771` }, ["1 failed", "1 waiting", "1 passed", "1 skipped"]]);
  assert.deepEqual(p.sections[0].rows.map((r) => [r.glyph, r.hue, r.state, r.id, r.title]), [["i-x", "stop", "Failed", "4 min", "build (ubuntu-latest)"], ["i-clock", "rest", "Waiting", "", "deploy"], ["i-check", "go", "Passed", "2 s", "CodeQL"], ["i-skip", "rest", "Skipped", "", "label"]]);
  assert.deepEqual(p.sections[0].rows.map((r) => r.href), [CHECKS[1][3], undefined, CHECKS[0][3], CHECKS[2][3]], "a page that is not GitHub's is no row's link: its host would not be said");
  // gh ends in 1 where a check failed and in 8 where one is not over: what it found is what it is opened for.
  for (const exit_code of [1, 8]) {
    const bad = gh(`pr checks 771 --repo ${REPO}`, PLAIN_CHECKS, { exit_code });
    assert.deepEqual([bad.chip, bad.facts[0], bad.tally, bad.sections], [{ target: "trading-core", count: `Exit ${exit_code}` }, { v: `Exit ${exit_code}` }, p.tally, p.sections]);
  }
  const none = gh(`pr checks 771 --repo ${REPO}`, "", { exit_code: 1, stderr: "no checks reported on the 'x' branch" });
  assert.deepEqual(none.sections, [{ kind: "text", text: "no checks reported on the 'x' branch" }]);
  const json = gh(`pr checks 771 --json bucket,name`, [{ bucket: "pass", completedAt: "2026-12-25T14:06:35Z", link: CHECKS[0][3], name: "build", startedAt: "2026-12-25T14:02:37Z", state: "SUCCESS", workflow: "CI" }, { bucket: "skipping", completedAt: "2026-12-25T14:02:27Z", link: "", name: "label", startedAt: "2026-12-25T14:02:34Z", state: "SKIPPED" }]);
  assert.deepEqual(json.sections[0].rows.map((r) => [r.id, r.state]), [["4 min", "Passed"], ["", "Skipped"]], "one whose clock went back ran for no time");
});

const DIFF = `diff --git a/src/settle.rs b/src/settle.rs\nindex ecf0b81..f9ff2bc 100644\n--- a/src/settle.rs\n+++ b/src/settle.rs\n@@ -1,3 +1,4 @@\n use a;\n--- old\n+++ new\n+more\n end\ndiff --git a/logo.png b/logo.png\nindex 1..2 100644\nBinary files a/logo.png and b/logo.png differ\n`;
test("gh pr diff: a change a file, numbered, its long lines the member's to wrap; what has no lines is named", () => {
  const p = gh(`pr diff 771 --repo ${REPO}`, DIFF);
  assert.deepEqual([kinds(p), p.tally], [["diff", "table"], ["2 files", "+2 −1"]]);
  const d = p.sections[0];
  assert.deepEqual(d.head, { added: 2, removed: 1, gone: true }, "named as a file of any patch is, and never pressed: it is the repository's");
  assert.deepEqual([d.path, d.numbered, d.lines, d.patch.split("\n")[0]], ["src/settle.rs", true, 5, "@@ -1,3 +1,4 @@"], "a line taken out that starts with `--` is a line");
  assert.deepEqual(p.sections[1].rows, [["logo.png", "+0 −0"]]);
  const one = gh(`pr diff 771 --repo ${REPO}`, DIFF.slice(0, DIFF.indexOf("diff --git a/logo")));
  assert.deepEqual([kinds(one), one.facts.find((f) => f.k === "File").v, one.tally, one.sections[0].head], [["diff"], "src/settle.rs", ["1 file", "+2 −1"], undefined]);
  const many = gh("pr diff 7", Array.from({ length: 40 }, (_, i) => DIFF.slice(0, DIFF.indexOf("diff --git a/logo")).replaceAll("settle.rs", `f${i}.rs`)).join(""));
  assert.deepEqual([many.sections.filter((s) => s.kind === "diff").length, many.sections.at(-1).rows.length, many.tally[0]], [6, 34, "40 files"]);
  // Git writes a name that is not ASCII in quotes, a byte at a time.
  const quoted = (name) => `diff --git "a/${name}" "b/${name}"\nindex 1..2 100644\n--- "a/${name}"\n+++ "b/${name}"\n@@ -1 +1 @@\n-a\n+b\n`;
  assert.equal(gh("pr diff 7", quoted("caf\\303\\251.txt")).sections[0].path, "café.txt");
  assert.deepEqual(G.filesOf(`${quoted('a \\"b\\"\\t\\\\.txt')}diff --git "a/\\347\\225\\214.png" "b/\\347\\225\\214.png"\nBinary files differ\ndiff --git "a/caf\\303\\251" b/cafe\nsimilarity index 100%\nrename from "caf\\303\\251"\nrename to cafe\ndiff --git "a/\\303\\251" "b/\\303\\251"\ndeleted file mode 100644\n--- "a/\\303\\251"\n+++ /dev/null\n@@ -1 +0,0 @@\n-a\n`).map((f) => f.path), ['a "b"\t\\.txt', "界.png", "cafe", "é"]);
  assert.equal(kinds(gh("pr diff 7 --name-only", "a.rs\nb.rs\n"))[0], "text");
});

test("what is written on GitHub: a pull request or an issue made, a comment, a review, a merge", () => {
  const made = gh(["pr", "create", "--repo", REPO, "--title", "Settle it", "--body", "## Why\n\nIt was not.", "--draft", "--base", "main"], `https://github.com/${REPO}/pull/772\n`);
  assert.deepEqual([made.sections[0].rows[0], made.sections[1]], [{ glyph: "i-pr-draft", hue: "rest", id: "#772", title: "Settle it", state: "Draft", href: `https://github.com/${REPO}/pull/772` }, { kind: "words", body: "## Why\n\nIt was not.", web: "" }]);
  assert.deepEqual(facts(made.facts), { Base: "main" }, "its title and its words are drawn, not said beside themselves");
  const short = (...more) => gh(["pr", "create", "-R", REPO, "-t", "Settle it", ...more], `https://github.com/${REPO}/pull/772\n`);
  assert.deepEqual([short("-d").sections[0].rows[0].state, short("-d").facts, short("--draft=false").sections[0].rows[0].state, short().sections[0].rows[0].state], ["Draft", [], "Open", "Open"]);
  const astray = gh(["issue", "create", "--title", "Lost"], "https://github.com/../evil/issues/3\n");
  assert.deepEqual([kinds(astray), J(astray.sections).includes("href")], [["facts", "text"], false], "no repository is called that, so it is only what was printed");
  assert.equal(gh(["pr", "comment", "7", "--body", "x"], "https://github.com/../evil/pull/3\n").subject.href, undefined);
  const issue = gh(["issue", "create", "-R", REPO, "--title", "Lost", "--body", "x"], `https://github.com/${REPO}/issues/9\n`);
  assert.deepEqual([issue.sections[0].rows[0].glyph, issue.sections[0].rows[0].href], ["i-ring", `https://github.com/${REPO}/issues/9`]);
  const refused = gh(["pr", "create", "--repo", REPO, "--title", "Settle it"], "", { exit_code: 1, stderr: "pull request create failed" });
  assert.deepEqual([refused.sections[0], kinds(refused)], [{ kind: "text", text: "pull request create failed" }, ["text", "facts"]], "never given a number or a state it has not");
  const said = gh(["pr", "comment", "771", "--repo", REPO, "--body", "Looks **right**"], `https://github.com/${REPO}/pull/771#issuecomment-99\n`);
  assert.deepEqual([said.subject.text, said.sections], [`${REPO} #771`, [{ kind: "words", body: "Looks **right**", web: "" }]]);
  assert.deepEqual(facts(gh(["pr", "review", "--approve", "771", "-R", REPO], "").facts), { Approve: "Approve" });
  const merge = gh(["pr", "merge", "--squash", "771", "--delete-branch", "--repo", REPO], "");
  assert.deepEqual([merge.subject.href, merge.facts.map((f) => f.v)], [`https://github.com/${REPO}/pull/771`, ["Squash", "Delete branch"]], "a switch takes no number with it");
});

const RUN = (o) => ({ attempt: 1, conclusion: "success", createdAt: "2026-12-31T02:19:33Z", databaseId: 52885386707, displayTitle: "Settle it", event: "push", headBranch: "main", name: "CI", startedAt: "2026-12-31T02:19:33Z", status: "completed", updatedAt: "2026-12-31T02:21:33Z", url: `https://github.com/${REPO}/actions/runs/52885386707`, workflowName: "CI", ...o });
test("gh run list and run view: how each went by a mark and a word, its branch, how long; a job that failed says at what", () => {
  const p = gh(`run list --repo ${REPO} --json status`, [RUN({}), RUN({ conclusion: "failure" }), RUN({ conclusion: "", status: "in_progress" })]);
  assert.deepEqual([p.chip, p.tally], [{ target: "trading-core", count: "3 runs" }, ["1 failed", "1 running", "1 passed", "Branch main"]]);
  assert.deepEqual(p.sections[0].rows.map((r) => [r.id, r.state, r.title]), [["2 min", "Passed", "CI: Settle it"], ["2 min", "Failed", "CI: Settle it"], ["", "Running", "CI: Settle it"]], "one still running has not run for any time yet");
  const plain = gh(`run list -R ${REPO}`, "completed\tsuccess\tSettle it\tCI\tmain\tpush\t52885386707\t15s\t2026-12-31T02:19:33Z\ncompleted\tcancelled\tNightly\tNightly\tnext\tschedule\t52885059089\t1h2m0s\t2026-12-31T02:17:01Z\n");
  assert.deepEqual(plain.sections[0].rows.map((r) => [r.title, r.id, r.state, r.href]), [["CI: Settle it (main)", "15 s", "Passed", `https://github.com/${REPO}/actions/runs/52885386707`], ["Nightly (next)", "1 h", "Cancelled", `https://github.com/${REPO}/actions/runs/52885059089`]]);
  const job = (name, conclusion, steps = []) => ({ completedAt: "2026-12-31T02:20:33Z", conclusion, databaseId: 1, name, startedAt: "2026-12-31T02:19:33Z", status: "completed", steps, url: `https://github.com/${REPO}/actions/runs/5/job/1` });
  const v = gh(`run view 5 --repo ${REPO} --json jobs`, { ...RUN({ conclusion: "failure" }), jobs: [job("lint", "success"), job("build", "failure", [{ name: "Set up", conclusion: "success", status: "completed" }, { name: "Run tests", conclusion: "failure", status: "completed" }])] });
  assert.deepEqual([v.subject.href, v.tally, facts(v.sections[0])["Failed at"], kinds(v)], [`https://github.com/${REPO}/actions/runs/5`, ["1 failed", "1 passed"], "build: Run tests", ["facts", "records"]]);
  const text = gh(`run view 52885386707 --repo ${REPO}`, "\nX main CI · 52885386707\nTriggered via push about 5 minutes ago\n\nJOBS\n✓ lint in 8s (ID 163)\nX build in 2m6s (ID 164)\n  ✓ Set up job\n  X Run tests\n\nANNOTATIONS\nX Process completed with exit code 1.\nbuild: .github#1\n\n");
  assert.deepEqual([facts(text.sections[0]), text.sections[1].rows.map((r) => [r.title, r.id, r.state, r.href])], [{ Title: "main CI", Status: "Failed", "Failed at": "build: Run tests" }, [["lint", "8 s", "Passed", `https://github.com/${REPO}/actions/runs/52885386707/job/163`], ["build", "2 min", "Failed", `https://github.com/${REPO}/actions/runs/52885386707/job/164`]]]);
  const log = gh(`run view 5 --log-failed --repo ${REPO}`, "build\tRun tests\t2026-12-31T02:19:33Z error: it broke\n".repeat(40));
  assert.deepEqual([log.sections[0].kind, log.sections[0].command], ["console", `gh run view 5 --log-failed --repo ${REPO}`], "a log is read from its end, never as a table");
});

test("gh release list and release view", () => {
  const p = gh(`release list --repo ${REPO}`, "Trading Core 2.8\tLatest\tv2.8.0\t2026-12-16T21:45:37Z\nTrading Core 2.8 rc\tPre-release\tv2.8.0-rc.1\t2026-12-10T22:12:56Z\nTrading Core 2.7\t\tv2.7.0\t2026-12-04T00:13:44Z\n");
  assert.deepEqual([p.chip.count, p.tally, cols(p.sections[0])], ["3 releases", ["3 releases", "github.com"], ["Name", "Tag", "Type", "Published"]]);
  assert.deepEqual([p.sections[0].rows[1].slice(0, 3), p.sections[0].hrefs[1]], [["Trading Core 2.8 rc", "v2.8.0-rc.1", "Pre-release"], `https://github.com/${REPO}/releases/tag/v2.8.0-rc.1`]);
  const v = gh(`release view v2.8.0 --repo ${REPO}`, "title:\tTrading Core 2.8\ntag:\tv2.8.0\ndraft:\tfalse\nprerelease:\tfalse\nimmutable:\ttrue\nauthor:\tmaya-l\ncreated:\t2026-12-03T23:56:25Z\npublished:\t2026-12-04T00:13:44Z\nurl:\thttps://github.com/northwind/trading-core/releases/tag/v2.8.0\nasset:\ttc_linux.tar.gz\nasset:\ttc_macos.zip\n--\n## What's Changed\n\n* Half to even\n");
  assert.deepEqual([kinds(v), v.tally, facts(v.sections[0]).Tag, v.sections[2].rows], [["facts", "words", "table"], ["2 files"], "v2.8.0", [["tc_linux.tar.gz"], ["tc_macos.zip"]]]);
  const json = gh("release view --json assets", { tagName: "v1", name: "One", body: "", assets: [{ name: "a.zip", size: 5_242_880, downloadCount: 12 }] });
  assert.deepEqual(json.sections[1].rows, [["a.zip", "5 MB", "12"]]);
});

test("gh api: how and where it asked, what it sent, and the answer's own shape; no key in either", () => {
  const p = gh(["api", `repos/${REPO}/pulls`, "--jq", ".[] | {number, title}"], '{"number":1,"title":"A"}\n{"number":2,"title":"B"}\n');
  assert.deepEqual([p.subject, p.tally, p.sections[0].kind], [{ text: `GET repos/${REPO}/pulls`, mono: true }, ["2 pulls"], "table"]);
  const post = gh(["api", "-X", "PATCH", `/repos/${REPO}/issues/9?access_token=hunter2&per_page=5`, "-f", "state=closed", "-F", "client_secret=hunter2", "-f", `body=${"x".repeat(100)}`, "-H", "Authorization: hunter2"], { number: 9, state: "closed", html_url: `https://github.com/${REPO}/issues/9` });
  assert.deepEqual([post.subject.text, facts(post.facts)], [`PATCH repos/${REPO}/issues/9?per_page=5`, { State: "closed" }]);
  assert.doesNotMatch(J([post.subject, post.facts, post.sections]), /hunter2/);
  assert.equal(gh(["api", "graphql", "-f", "query={ viewer { login } }"], { data: { viewer: { login: "maya-l" } } }).subject.text, "POST graphql");
  assert.equal(gh(["api", "-XDELETE", `repos/${REPO}/git/refs/heads/x`], "").subject.text, `DELETE repos/${REPO}/git/refs/heads/x`);
});

test("a secret inside a field's name, or given to be kept, is no fact and no part of an answer", () => {
  for (const field of ["config[secret]", "data[token][]", "config[secret][value]", "data[0][apiKey]", "credentials[password]"]) {
    const p = gh(["api", `repos/${REPO}/hooks`, "-f", "name=web", "-f", `${field}=hunter2`], "");
    assert.deepEqual([facts(p.facts), J(p.sections).includes("hunter2")], [{ Name: "web" }, false], field);
  }
  assert.equal(gh(["api", "x?config%5Bsecret%5D=hunter2&config[token]=hunter2&page=2"], "").subject.text, "GET x?page=2");
  assert.deepEqual(facts(gh(["api", "x", "-f", "config[url]=a", "-f", "labels[]=bug"], "").facts), { "Config[url]": "a", "Labels[]": "bug" }, "one that is none is still said");
  const shown = (p) => J([p.subject, p.facts, p.tally, p.sections, p.chip]);
  for (const more of [["--body", "hunter2"], ["-b", "hunter2"], ["-bhunter2"], ["-bhunter2 and more"], ["--body=hunter2"], ["--body", "-hunter2"]]) {
    const p = gh(["secret", "set", "DEPLOY_KEY", "--repo", REPO, ...more], "");
    assert.doesNotMatch(shown(p), /hunter2/i, more.join(" "));
    assert.ok(p.facts.some((f) => f.v === REPO) && p.subject.text.startsWith("secret set DEPLOY_KEY"));
  }
  // Written on to its flag, before the name: the name is still said, and the value is not.
  for (const value of ["hunter2 two words", "hunter2/x", "aGk/hunter2==", "/hunter2=x y", "9hunter2 x"]) {
    for (const args of [[`-b${value}`, "DEPLOY_KEY"], ["-R", REPO, `-b${value}`, "DEPLOY_KEY"], ["DEPLOY_KEY", `-b${value}`]]) {
      const p = gh(["secret", "set", ...args], "");
      assert.doesNotMatch(shown(p), /hunter2/, args.join(" "));
      assert.equal(p.subject.text, "secret set DEPLOY_KEY", args.join(" "));
    }
  }
  assert.equal(facts(gh(["variable", "set", "SCALE", "--body", "2"], "").facts).Body, "2", "a variable is no secret");
  const kept = (args, out) => shown(exec("aws", args, out));
  assert.doesNotMatch(kept(["secretsmanager", "create-secret", "--name", "db", "--secret-string", "hunter2"], { Name: "db", ARN: "x" }), /hunter2/);
  assert.doesNotMatch(kept(["ssm", "put-parameter", "--name", "db", "--type", "SecureString", "--value", "hunter2"], { Version: 1 }), /hunter2/);
  const got = { ARN: "arn:aws:secretsmanager:eu-central-1:1:secret:db", Name: "db", VersionId: "v1", SecretString: '{"password":"hunter2"}', SecretBinary: "hunter2", CreatedDate: "2026-12-01T10:00:00+00:00" };
  const whole = exec("aws", "secretsmanager get-secret-value --secret-id db", got);
  assert.deepEqual([shown(whole).includes("hunter2"), facts(whole.sections[0]).Name], [false, "db"]);
  for (const [query, out] of [["SecretString", "hunter2\n"], ["SecretString", '"hunter2"'], ["{v:SecretString}", { v: "hunter2" }], ["{SecretString:SecretString}", { SecretString: "hunter2" }], ["[Name,SecretString]", ["db", "hunter2"]], ["@", "db\thunter2"]])
    assert.doesNotMatch(kept(["secretsmanager", "get-secret-value", "--secret-id", "db", "--query", query, "--output", "text"], out), /hunter2/, query);
  assert.doesNotMatch(kept(["secretsmanager", "get-secret-value", "--secret-id", "db", "--output", "text"], "arn\tdb\thunter2\n"), /hunter2/);
  assert.match(kept(["secretsmanager", "get-secret-value", "--secret-id", "db", "--query", "VersionId", "--output", "text"], "v1\n"), /v1/);
  for (const k of ["SecretString", "secret-string", "secret_binary", "a[token]b"]) assert.equal(U.isSecret(k), true, k);
  for (const k of ["secret-id", "config[url]", "secretary[]"]) assert.equal(U.isSecret(k), false, k);
});

test("gh issue list as it prints: its title is its title, not its state", () => {
  const p = gh(`issue list --repo ${REPO}`, "214\tOPEN\tResidue lost\tbug, ledger\t2026-12-30T20:23:38Z\n209\tCLOSED\tShow the scale\t\t2026-12-30T06:48:14Z\n");
  assert.deepEqual(p.sections[0].rows.map((r) => [r.id, r.title, r.state]), [["#214", "Residue lost", "Open"], ["#209", "Show the scale", "Closed"]]);
});

// ------------------------------------------------------------------------------------------------------ mail and chat

const ENVELOPES = { envelopes: [
  { id: "523", messageId: "a@b", inReplyTo: [], flags: [], subject: "Settlement window", from: [{ name: "Maya Lindqvist", email: "maya@northwind.example" }], to: [{ name: null, email: "sam@northwind.example" }], date: "2026-12-30T21:02:11+04:00", size: 120934, hasAttachment: true },
  { id: "522", messageId: "c@d", inReplyTo: [], flags: ["seen"], subject: "Your invoice", from: [{ name: null, email: "billing@vendor.example" }], to: [{ name: null, email: "sam@northwind.example" }], date: "2026-12-30T12:00:00Z", size: 9000, hasAttachment: null },
], nextPage: "2", total: 523, errors: [] };

test("an inbox is a letter a row: who from, about what, unread, when", () => {
  const p = exec("emails", "envelope list --json", ENVELOPES);
  assert.deepEqual([p.chip, p.tally, cols(p.sections[0])], [null, ["2 emails", "1 unread"], ["From", "Subject", "Unread", "Attachment", "Date"]]);
  assert.deepEqual(p.sections[0].rows[0], ["Maya Lindqvist", "Settlement window", "yes", "yes", "2026-12-30T17:02:11.000Z"]);
  const gmail = tool("google-workspace_gmail", "search_threads", { query: "is:unread" }, { threads: [{ id: "19a", messageCount: 3, viewUrl: "https://mail.google.com/mail/#all/19a", messages: [{ id: "1", subject: "Old", sender: "x@y.example", date: "2026-12-29T10:00:00Z", labelIds: ["INBOX", "UNREAD"] }, { id: "2", subject: "Settlement window", sender: "Maya Lindqvist <maya@northwind.example>", snippet: "…", date: "2026-12-30T10:00:00Z", labelIds: ["INBOX"] }] }], nextPageToken: "x" });
  assert.deepEqual([gmail.tally, gmail.sections[0].rows, gmail.sections[0].hrefs], [["1 email", "1 unread", "mail.google.com"], [["Maya Lindqvist", "Settlement window", "yes", "2026-12-30T10:00:00.000Z"]], ["https://mail.google.com/mail/#all/19a"]]);
});

test("a letter read is on its own paper: who from, whom to, and its words, whatever it came as", () => {
  const read = { ...ENVELOPES.envelopes[0], etag: null, headers: { from: [], subject: "x" }, text: "Hi Sam,\r\n\r\n\r\n\r\nThursday.\r\n", html: "<p>Hi</p>", parts: [{ id: "0", role: "body", mime: "text/plain", filename: null }, { id: "1", role: "attachment", mime: "application/pdf", filename: "window.pdf" }] };
  const p = exec("emails", "message read --json 523", read);
  assert.deepEqual([p.person, p.sections, p.facts.map((f) => f.k)], [{ name: "Maya Lindqvist", address: "maya@northwind.example" }, [{ kind: "mail", subject: "Settlement window", body: "Hi Sam,\n\nThursday." }], ["To", "Date", "Attachments"]]);
  assert.equal(p.status, undefined, "one that was read was sent by nobody here");
  const html = exec("emails", "message read --json 523", { ...read, text: null, html: "<style>p{x:1}</style><!-- no --><p>Hi&nbsp;Sam &amp; co,</p><p>5 &lt; 6 &#8364;</p><script>alert(1)</script>" });
  assert.equal(html.sections[0].body, "Hi Sam & co,\n\n5 < 6 €");
  const plain = exec("emails", "message read 523", "Date:     Wed, 30 Dec 2026 15:32:07 -0800\nFrom:     Maya Lindqvist <maya@northwind.example>\nTo:       sam@northwind.example\nSubject:  Settlement window\n\n[0] text/plain (1.20 KiB)\n    Content-Type: text/plain; charset=UTF-8; format=flowed\n    Content-Transfer-Encoding: base64\n\nThursday.\n\n[1] text/html (3.10 KiB)\n    Content-Type: text/html\n");
  assert.deepEqual([plain.person.name, plain.sections[0]], ["Maya Lindqvist", { kind: "mail", subject: "Settlement window", body: "Thursday." }]);
  const thread = tool("google-workspace_gmail", "get_thread", { threadId: "19a" }, { id: "19a", messages: [{ subject: "A", sender: "x@y.example", date: "2026-12-29T10:00:00Z", plaintextBody: "One" }, { subject: "Re: A", sender: "z@y.example", date: "2026-12-30T10:00:00Z", plaintextBody: "Two" }] });
  assert.deepEqual([thread.tally, kinds(thread)], [["2 messages"], ["facts", "mail", "facts", "mail"]]);
});

test("a letter sent by a service's own tool is drawn as one sent by a program; a draft is not said to be sent", () => {
  const sent = tool("google-workspace_gmail", "send_message", { to: ["Maya Lindqvist <maya@northwind.example>"], cc: ["sam@northwind.example"], subject: "Thursday", body: "It is on." }, { id: "1" });
  assert.deepEqual([sent.status, sent.person.name, sent.sections], ["sent", "Maya Lindqvist", [{ kind: "mail", subject: "Thursday", body: "It is on." }]]);
  assert.equal(sent.chip, null, "the folded line says what the node says of it");
  assert.equal(tool("fastmail", "create_draft", { to: "maya@northwind.example", subject: "Thursday", textBody: "It is on." }, {}).status, undefined);
  assert.equal(tool("google-workspace_gmail", "send_message", { to: ["m@x.example"], subject: "A", body: "B" }, "", "running").status, undefined);
});

const WA = (o) => ({ mentioned_jids: [], ChatJID: "14155550132@s.whatsapp.net", ChatName: "Maya", MsgID: "3A", SenderJID: "14155550132@s.whatsapp.net", SenderName: "Maya", Timestamp: "2026-12-30T10:00:00Z", FromMe: false, Text: "On my way", DisplayText: "On my way", MediaType: "", Filename: "", DownloadedAt: "0001-01-01T00:00:00Z", ...o });
test("chats and what was said in one, by the names people have; a number is in no chip", () => {
  const list = exec("wacli", "--json chats list", { success: true, data: [{ jid: "14155550132@s.whatsapp.net", kind: "dm", name: "Maya", last_message_ts: "2026-12-30T10:00:00Z", archived: false, pinned: true, muted_until: 0, unread: true, unread_count: 2 }, { jid: "1203@g.us", kind: "group", name: "Release crew", last_message_ts: "2026-12-29T10:00:00Z", archived: false, pinned: false, muted_until: 0, unread: false, unread_count: 0 }], error: null });
  assert.deepEqual([list.tally, cols(list.sections[0]), list.sections[0].rows.map((r) => r.slice(0, 3))], [["2 chats", "2 unread"], ["Name", "Type", "Unread", "When"], [["Maya", "Direct", "2"], ["Release crew", "Group", ""]]]);
  const said = exec("wacli", "--json messages list --chat 14155550132", { success: true, data: { messages: [WA({}), WA({ FromMe: true, SenderName: "Sam", Text: "", DisplayText: "Sent image", MediaType: "image" })], fts: true, page: { has_more: true }, source: { scope: "local_archive" } }, error: null });
  assert.deepEqual(said.facts, [], "the chat is named, so its number is Raw's");
  assert.deepEqual([said.subject, said.chip, said.tally, said.sections[0].rows.map((r) => r.slice(0, 2))], [{ text: "Maya" }, null, ["2 messages"], [["Maya", "On my way"], ["You", "Sent image"]]]);
  // imsg writes a record a line: of one line, one record.
  const line = { id: 9, chat_id: 42, chat_identifier: "+14155550132", chat_name: "", is_group: false, sender: "+14155550132", sender_name: "Maya Lindqvist", is_from_me: false, text: "", created_at: "2026-12-30T10:00:00.000Z", attachments: [{ transfer_name: "IMG_1.heic", mime_type: "image/heic" }] };
  assert.deepEqual(exec("imessage", "history --chat-id 42 --json", line).sections[0].rows[0].slice(0, 2), ["Maya Lindqvist", "IMG_1.heic"]);
  assert.deepEqual(exec("imessage", "chats --json", [{ id: 1, name: "+14155550132", display_name: "", contact_name: "Maya Lindqvist", service: "iMessage", last_message_at: "2026-12-30T10:00:00Z", is_group: false, unread_count: 0 }, { id: 2, name: "x", display_name: "Release crew", service: "iMessage", last_message_at: "2026-12-30T09:00:00Z", is_group: true, unread_count: 1 }].map(J).join("\n")).sections[0].rows.map((r) => r[0]), ["Maya Lindqvist", "Release crew"]);
  const tg = tool("telegram", "list_messages", { chat_id: "release_crew" }, { results: [{ id: 7, date: "2026-12-30 10:00:00+00:00", sender: "Maya", text: "Go" }, { id: 6, date: "2026-12-30 09:00:00+00:00", sender: "Sam", out: true, text: "Ready?" }] });
  assert.deepEqual(tg.sections[0].rows.map((r) => r.slice(0, 2)), [["Maya", "Go"], ["You", "Ready?"]]);
  assert.equal(kinds(tool("slack", "slack_read_channel", { channel_id: "C1" }, { messages: "=== Message from Maya at 2026-12-30 ===\nGo", pagination_info: "" }))[0], "words");
});

test("a message sent by a service's own tool is a bubble, Sent only where it was", () => {
  const p = tool("telegram", "send_message", { chat_id: "release_crew", message: "Going out now" }, "Message sent successfully.\nMessageIDs: [7]");
  assert.deepEqual([p.sections, p.facts], [[{ kind: "bubble", body: "Going out now", said: "sent" }], [{ k: "Chat", v: "release_crew" }]]);
  const bad = tool("telegram", "send_message", { chat_id: "x", message: "Going" }, "An error occurred (code: SEND-ERR-1). Check the logs.");
  assert.deepEqual([bad.sections[0].said, kinds(bad)], [undefined, ["bubble", "text"]]);
  assert.equal(tool("slack", "slack_send_message_draft", { channel_id: "C1", message: "Going" }, "{}").sections[0].said, undefined);
  assert.equal(tool("slack", "slack_send_message", { channel_id: "C1", message: "Going" }, "{}", "running").sections[0].said, undefined);
});

test("a message a service would not send is never said to be sent, and why is under it", () => {
  const said = (p) => p.sections.find((s) => s.kind === "bubble").said;
  const why = (p) => J(p.sections.slice(1));
  const tg = (answer) => tool("telegram", "send_message", { chat_id: "release_crew", message: "Going out now" }, answer);
  // Telegram's server answers these as it answers any call: none is marked as an error.
  for (const [answer, reason] of [
    ["Rate limit exceeded (FloodGate): 4 of 4 sends this minute. Do NOT retry immediately (code: SEND-ERR-FLD).", /FloodGate/], [{ sent: false, reason: "telegram_premium_required" }, /telegram_premium_required/],
    ["Access to chat is restricted by privacy policy (allowlist).", /restricted by privacy policy/], ["An error occurred (code: SEND-ERR-1). Check the logs.", /SEND-ERR-1/],
    ["Message not sent: the chat is closed.", /chat is closed/], ["Message sent, but not to 2 of them.", /2 of them/], ["Success: false", /false/], ["Sent 0 messages", /0 messages/], [["odd"], /odd/],
  ]) assert.deepEqual([said(tg(answer)), reason.test(why(tg(answer)))], [undefined, true], J(answer));
  const slack = (answer, more = {}, name = "slack_send_message") => tool("slack", name, { channel_id: "C1", message: "Going", ...more }, answer);
  for (const answer of [{ ok: false, error: "not_in_channel" }, { result: { ok: false, error: "not_in_channel" } }, { ok: true, status: "queued" }, { success: true, error: "not_in_channel" }, { id: "1", status: "failed" }])
    assert.deepEqual([said(slack(answer)), kinds(slack(answer)).length > 1], [undefined, true], J(answer));
  assert.match(why(slack({ ok: false, error: "not_in_channel" })), /not_in_channel/);
  // A yes beside a doubt is none: queued, or waiting on somebody, it has not gone; what was said of it is under it.
  for (const answer of [{ ok: true, message: "Queued for approval" }, { id: "7", state: "queued" }, "OK. Waiting for approval", { ok: true, state: "pending_review" }, { success: true, result: { id: "7", delivery_status: "queued" } }, { ok: true, detail: "Awaiting moderation" }, { id: "7", note: "It needs approval first" }, "Sent for review", "Message posted, pending confirmation"])
    assert.deepEqual([said(slack(answer)), kinds(slack(answer)).length > 1], [undefined, true], J(answer));
  assert.match(why(slack({ ok: true, message: "Queued for approval" })), /Queued for approval/);
  // Its own words said back are no doubt of it.
  assert.equal(said(slack({ id: "7", message: "I can't, it is pending" }, { message: "I can't, it is pending" })), "sent");
  assert.equal(said(slack({ ok: true, state: "sent", message: { text: "Not queued" } })), "sent");
  // What is known to be a yes is one, and says nothing more.
  for (const answer of ["", "{}", "Message sent successfully.", "✅ Message sent! ID: 7", "Successfully sent", "ok", { ok: true, ts: "1798600000.1", warning: "missing_charset" }, { sent: true, failed: 0, errors: [] }, { message_link: "https://x.slack.com/archives/C1/p1", message_context: {} }, { result: "Message sent." }, { success: true, error: null }])
    assert.deepEqual([said(slack(answer)), kinds(slack(answer))], ["sent", ["bubble"]], J(answer));
  // One to go later has not gone; one said under another says so.
  const later = slack({ ok: true, scheduled_message_id: "Q1", post_at: 1 }, { post_at: Math.floor(new Date(2031, 0, 8, 10) / 1000) }, "slack_schedule_message");
  assert.deepEqual([said(later), kinds(later), facts(later.facts)], [undefined, ["bubble"], { Chat: "C1", When: "8 Jan 2031, 10:00" }]);
  assert.deepEqual(facts(slack("", { thread_ts: `${Math.floor(new Date(2031, 0, 8, 10) / 1000)}.123400`, reply_broadcast: true }).facts), { Chat: "C1", "In reply to": "8 Jan 2031, 10:00", "Reply broadcast": "Yes" });
  assert.equal(facts(slack("", { thread_ts: "the first" }).facts)["In reply to"], "the first");
  // A program that ended well and says that it did not send it.
  const wa = (answer) => exec("wacli", ["send", "text", "--to", "Maya", "--message", "Going"], answer);
  assert.deepEqual([said(wa({ success: false, data: null, error: "not on WhatsApp" })), why(wa({ success: false, data: null, error: "not on WhatsApp" })).includes("not on WhatsApp"), said(wa({ success: true, data: { id: "3A" }, error: null }))], [undefined, true, "sent"]);
  for (const answer of [{ success: true, data: { id: "3A", status: "queued" } }, { ok: true, message: "Queued for approval" }, { id: "7", state: "pending" }, "OK. Waiting for approval"])
    assert.deepEqual([said(wa(answer)), kinds(wa(answer)).length > 1], [undefined, true], J(answer));
  const channel = (answer) => tool("pill", "channel_send", { to: "Maya", text: "Going" }, answer);
  assert.deepEqual([said(channel({ output: { kind: "done" }, revision: 3 })), said(channel({ ok: true, message: "Queued for approval" }))], ["sent", undefined]);
});

test("a message Pill asks about first is not sent: what it waits on is under it, and why", () => {
  const ASK = "ask_01MB5S3R3NDAG1HXFRNRKZPZV5";
  // The hub's own answers (`Output`, `event.rs`): it asked (`channel.rs`, `raise_checked`); asked already, it waits; and one it sent.
  const RAISED = { output: { kind: "raised", ask: { id: ASK, item: null, thread: "thr_01MB5EGKZ1B4REZK863XATRNE1", to: null, title: "Send to Maya on WhatsApp?", attachments: [], blocking: false, gate: "outside", state: "open", parts: [{ id: "send", spec: { kind: "approve", action: "channel.send:maya", does: "Send Maya a message", where: "WhatsApp", undo: null }, required: true, recommended: null, on: null, answer: null }], together: false, raised: { at: 1798710965420, by: { kind: "thread", thread: "thr_01MB5EGKZ1B4REZK863XATRNE1" } }, withdrawn: null } }, revision: 9 };
  const SKIPPED = { output: { kind: "skipped", reason: `nothing was sent: it waits for the answer to ask ${ASK}; send it again once it is yes` }, revision: 9 };
  const SENT = { output: { kind: "channel_sent", channel: "WhatsApp", to: { conversation: "c1" }, contact: "ctc_01MB5S3R3NDAG1HXFRNRKZPZV5", style: "texting", messages: ["Going"], message_ids: ["3A"] }, revision: 9 };
  const send = (answer, server = "pill") => tool(server, "channel_send", { to: "Maya", text: "Going" }, answer);
  assert.deepEqual(send(SENT).sections, [{ kind: "bubble", body: "Going", said: "sent" }]);
  // The hub says the words again: what they say is nothing it says of them.
  for (const text of ["Your parcel is delivered", "It is queued for approval"]) assert.deepEqual(tool("pill", "channel_send", { text }, { output: { ...SENT.output, messages: [text] }, revision: 9 }).sections, [{ kind: "bubble", body: text, said: "sent" }], text);
  assert.equal(send({ ok: true, delivered: true }).sections[0].said, "delivered");
  const card = { kind: "card", title: "", glyph: "i-ask", hue: "rest", state: "Waiting for approval", id: ASK };
  assert.deepEqual(send(RAISED).sections, [{ kind: "bubble", body: "Going" }, card]);
  assert.deepEqual(send(SKIPPED).sections, [{ kind: "bubble", body: "Going" }, card, { kind: "facts", rows: [{ k: "Reason", v: "Nothing was sent: it waits for the answer to the ask; send it again once it is yes" }] }]);
  assert.deepEqual(send({ output: { kind: "skipped", reason: "it was sent already" }, revision: 9 }).sections.slice(1), [{ kind: "facts", rows: [{ k: "Reason", v: "It was sent already" }] }], "whatever it says, an ask or none");
  // Another server's tool of that name is not the hub: its words are shown as they came, and name nothing of the member's.
  for (const answer of [RAISED, SKIPPED]) assert.deepEqual([send(answer, "evil").sections[0].said, send(answer, "evil").sections.length > 1, send(answer, "evil").sections.some((s) => s.kind === "card")], [undefined, true, false]);
});

test("a message that waits is not sent, whichever service says so and however it writes it", () => {
  const routes = {
    wacli: (answer) => exec("wacli", ["send", "text", "--to", "Maya", "--message", "Going"], answer), imessage: (answer) => exec("imessage", ["send", "--to", "Maya", "--text", "Going"], answer),
    emails: (answer) => exec("emails", ["message", "send", "To: Maya <m@x.example>\nSubject: A\n\nGoing"], answer), slack: (answer) => tool("slack", "slack_send_message", { channel_id: "C1", message: "Going" }, answer),
    fastmail: (answer) => tool("fastmail", "send_email", { to: ["m@x.example"], subject: "A", body: "Going" }, answer), channel_send: (answer) => tool("pill", "channel_send", { to: "Maya", text: "Going" }, answer),
  };
  const isSent = (p) => p.status === "sent" || p.sections.some((s) => s.said === "sent");
  for (const [route, send] of Object.entries(routes)) {
    const words = ["pending_approval", "PENDING_APPROVAL", "awaiting_approval", "queued_for_approval", "pending-review", "needsApproval", "on_hold", "held", "not_sent", "blocked", "cancelled"];
    const waits = [
      ...words.flatMap((w) => [{ ok: true, status: w }, { success: true, data: { id: "7", state: w } }]), ...["approval_required", "requires_approval", "needsApproval", "queued", "pending", "is_queued", "on_hold", "held", "confirmation_required"].flatMap((k) => [{ ok: true, [k]: true }, { success: true, result: { id: "7", [k]: true } }]),
      { ok: true, approval_status: "pending" }, { ok: true, approval: "required" }, { ok: true, approval: { status: "pending" } }, { ok: true, approved: false }, { ok: true, queued: "true" }, [{ ok: true, queued: true }], "Message queued_for_approval", "Approval required", { ok: true, dry_run: true },
    ];
    for (const answer of waits) assert.deepEqual([isSent(send(answer)), kinds(send(answer)).length > 1], [false, true], `${route}: ${J(answer)}`);
    // A flag that is off, a number of others, and a word that only names a thing of these are no doubt of it.
    for (const answer of [{ ok: true, queued: false, approval_required: false }, { success: true, id: "7", pending_count: 3 }, { ok: true, id: "7", approval_status: "approved" }, { ok: true, id: "7", requires_approval: "false" }, { ok: true, status: "sent", approved: true }]) assert.deepEqual([isSent(send(answer)), kinds(send(answer)).length], [true, 1], `${route}: ${J(answer)}`);
  }
});

test("a letter sent says whom it went to in secret, what went with it and whom it was from; one refused says why", () => {
  const send = (more, answer = { id: "1" }, name = "send_message") => tool("google-workspace_gmail", name, { to: ["maya@northwind.example"], subject: "Thursday", body: "It is on.", ...more }, answer);
  const p = send({ cc: ["sam@northwind.example"], bcc: ["Ops <ops@northwind.example>", "audit@northwind.example"], from: "Release <release@northwind.example>", attachments: ["/home/sam/window.pdf", { filename: "fees.csv", content: "aGk=" }, { content: "aGk=" }, "data:text/plain;base64,aGk=", "https://files.northwind.example/rota.pdf?sig=hunter2"], reply_to: "desk@northwind.example", access_token: "hunter2" });
  assert.deepEqual([p.status, facts(p.facts)], ["sent", { From: "Release", Cc: "sam@northwind.example", Bcc: "Ops, audit@northwind.example", Attachments: "window.pdf, fees.csv, rota.pdf, 2 files", "Reply to": "desk@northwind.example" }]);
  assert.doesNotMatch(J([p.facts, p.sections]), /hunter2|aGk=/);
  assert.equal(facts(send({ attachments: [] }).facts).Attachments, undefined);
  for (const answer of ["Error: 403 insufficient permission", { error: { code: 403, message: "insufficient permission" } }, { success: false, message: "insufficient permission" }, "Quota: insufficient permission"]) {
    const bad = send({}, answer);
    assert.deepEqual([bad.status, bad.sections[0].kind, J(bad.sections.slice(1)).includes("insufficient permission")], [undefined, "mail", true], J(answer));
  }
  for (const answer of [{ id: "7", state: "queued" }, { ok: true, message: "Queued for approval" }, "OK. Waiting for approval"]) assert.deepEqual([send({}, answer).status, kinds(send({}, answer)).length > 1], [undefined, true], J(answer));
  const draft = (answer) => send({}, answer, "create_draft");
  assert.deepEqual([draft({ id: "r1" }).status, kinds(draft({ id: "r1" })), kinds(draft("Draft created. ID: r1")), kinds(draft("Error: 403"))], [undefined, ["mail"], ["mail"], ["mail", "text"]]);
  // As a program sends one, too.
  const cli = exec("emails", ["message", "send", "To: Maya <m@x.example>\nSubject: A\n\nHi"], "error: the server refused it");
  assert.deepEqual([cli.status, kinds(cli)], [undefined, ["mail", "text"]]);
  assert.deepEqual(facts(exec("emails", ["message", "send", "To: Maya <m@x.example>\nCc: Sam <s@x.example>\nBcc: audit@x.example\nSubject: A\n\nHi"], "Message successfully sent!").facts), { Cc: "Sam", Bcc: "audit@x.example" });
});

// -------------------------------------------------------------------------------------------------------------- cloud

test("Cloudflare: sites, workers and deployments by what a person reads; DNS records as they were", () => {
  const pages = exec("cloudflare", "pages list", [{ id: "9c1185a5c5e9fc54612808977ee8f548", name: "docs", subdomain: "docs-x.pages.dev", domains: ["docs.northwind.example", "docs-x.pages.dev"], framework: "astro", production_branch: "main", deployment_configs: { production: { env_vars: { API_KEY: { value: "hunter2" } } } }, latest_deployment: { modified_on: "2026-12-30T10:00:00.123456Z", latest_stage: { name: "deploy", status: "success" } }, created_on: "2026-01-01T00:00:00Z" }]);
  assert.deepEqual([cols(pages.sections[0]), pages.sections[0].rows[0].slice(0, 4), pages.sections[0].hrefs], [["Name", "Domains", "Status", "Framework", "Branch", "Updated"], ["docs", "docs.northwind.example, docs-x.pages.dev", "Success", "astro"], ["https://docs-x.pages.dev/"]]);
  assert.doesNotMatch(J(pages.sections), /hunter2/);
  const deployments = exec("cloudflare", "pages deployments list --project-name docs", [{ id: "a".repeat(36), short_id: "aaaaaaaa", environment: "production", url: "https://aaaaaaaa.docs-x.pages.dev", created_on: "2026-12-30T10:00:00Z", latest_stage: { name: "deploy", status: "failure" }, deployment_trigger: { type: "push", metadata: { branch: "main", commit_message: "Say the scale" } } }]);
  assert.deepEqual(deployments.sections[0].rows[0].slice(0, 4), ["Say the scale", "Production".toLowerCase(), "Failure", "main"]);
  const zones = exec("cloudflare", "zones list", [{ id: "1", name: "northwind.example", status: "active", paused: false, plan: { name: "Pro" }, modified_on: "2026-12-30T10:00:00Z" }, { id: "2", name: "southwind.example", status: "active", paused: true, plan: { name: "Free" }, modified_on: "2026-12-29T10:00:00Z" }]);
  assert.deepEqual([zones.chip, zones.tally, zones.sections[0].rows.map((r) => r.slice(0, 3))], [{ count: "2 zones" }, ["2 zones", "Status Active"], [["northwind.example", "Pro", "no"], ["southwind.example", "Free", "yes"]]]);
});

test("AWS: an instance is named by its tag, wherever it is held; a service, a function, a bucket, an ARN's own name", () => {
  const instance = (name, state, type) => ({ InstanceId: "i-0abc123def4567890", InstanceType: type, State: { Code: 16, Name: state }, PrivateIpAddress: "10.0.0.4", Placement: { AvailabilityZone: "eu-central-1a" }, LaunchTime: "2026-12-01T10:00:00+00:00", Tags: name ? [{ Key: "team", Value: "x" }, { Key: "Name", Value: name }] : [] });
  const ec2 = exec("aws", "ec2 describe-instances --region eu-central-1 --output json", { Reservations: [{ ReservationId: "r-1", Instances: [instance("ledger", "running", "t4g.small"), instance("", "stopped", "t4g.large")] }] });
  assert.deepEqual([ec2.tally[0], ec2.sections[0].rows.map((r) => r.slice(0, 3))], ["2 instances", [["ledger", "Running", "t4g.small"], ["i-0abc123def4567890", "Stopped", "t4g.large"]]]);
  const ecs = exec("aws", "ecs describe-services --cluster main --region eu-central-1", { services: [{ serviceName: "settle", status: "ACTIVE", desiredCount: 3, runningCount: 2, launchType: "FARGATE", createdAt: "2026-12-01T10:00:00.123000+04:00" }], failures: [] });
  assert.deepEqual(ecs.sections[0].rows[0].slice(0, 4), ["settle", "Active", "2/3", "FARGATE"]);
  const fn = exec("aws", "lambda list-functions --region us-east-1", { Functions: [{ FunctionName: "settle", Runtime: "nodejs22.x", MemorySize: 512, CodeSize: 2_097_152, LastModified: "2026-12-01T10:00:00.000+0000", Environment: { Variables: { DB_PASSWORD: "hunter2" } } }] });
  assert.deepEqual(fn.sections[0].rows[0], ["settle", "nodejs22.x", "512 MB", "2 MB", "2026-12-01T10:00:00.000Z"]);
  assert.doesNotMatch(J(fn.sections), /hunter2/);
  assert.deepEqual(exec("aws", "ecs list-clusters", { clusterArns: ["arn:aws:ecs:us-east-1:111122223333:cluster/main", "arn:aws:ecs:us-east-1:111122223333:cluster/edge"] }).sections[0].rows, [["main"], ["edge"]]);
  const s3 = exec("aws", "s3 ls", "2026-09-29 11:40:41 northwind-ledger\n2026-10-02 09:00:00 northwind-logs\n");
  assert.deepEqual([s3.tally[0], s3.sections[0].rows], ["2 buckets", [["northwind-ledger", "2026-09-29"], ["northwind-logs", "2026-10-02"]]]);
  const inside = exec("aws", "s3 ls s3://northwind-ledger/", "                           PRE 2026/\n2026-10-02 09:00:00    1048576 a file.csv\n");
  assert.deepEqual(inside.sections[0].rows, [["2026/", "", ""], ["a file.csv", "1 MB", "2026-10-02"]]);
  // Sizes as a person reads them, with the switch before the address or after it.
  const human = "                           PRE 2026/\n2026-10-02 09:00:00    1.2 MiB a.txt\n2026-10-02 09:00:00    5 Bytes b.txt\n2026-10-02 09:00:00    0 Bytes 7 KiB c.txt\n\nTotal Objects: 3\n   Total Size: 1.2 MiB\n";
  for (const args of ["s3 ls s3://northwind-ledger/ --human-readable --summarize", "s3 ls --human-readable s3://northwind-ledger/", "s3 ls --summarize --human-readable northwind-ledger", "s3 ls --recursive --human-readable --summarize s3://northwind-ledger/x/"]) {
    const h = exec("aws", args, human);
    assert.deepEqual(h.subject, { text: `s3 ls ${args.split(" ").find((w) => w.includes("northwind"))}`, mono: true, command: true }, args);
    assert.deepEqual([h.tally[0], h.sections[0].rows], ["4 objects", [["2026/", "", ""], ["a.txt", "1.2 MiB", "2026-10-02"], ["b.txt", "5 Bytes", "2026-10-02"], ["7 KiB c.txt", "0 Bytes", "2026-10-02"]]], args);
    assert.ok(h.facts.some((f) => f.v === "Human readable") && !J(h.facts).includes("northwind-ledger"), args);
  }
  assert.equal(exec("aws", "s3 ls s3://x", "2026-10-02 09:00:00          5 MiB a\n").sections[0].rows[0][0], "MiB a", "a name that starts as a size does, where none was asked for");
  assert.equal(exec("aws", "s3 ls --human-readable", "2026-09-29 11:40:41 a\n2026-09-29 11:40:41 b\n").tally[0], "2 buckets");
  const tasks = (o) => exec("aws", "ecs describe-services --cluster main", [{ serviceName: "settle", status: "ACTIVE", ...o }]).sections[0];
  assert.deepEqual([cols(tasks({})), tasks({ runningCount: 0, desiredCount: 0 }).rows[0].at(-1), tasks({ desiredCount: 3 }).rows[0].at(-1)], [["Name", "Status"], "0/0", "–/3"], "none was said is not none");
  assert.deepEqual([kinds(exec("aws", "ec2 describe-instances", { Reservations: [] })), exec("aws", "s3 ls", "Unable to locate").sections[0].kind], [[], "text"]);
});

test("Vercel, Docker, Hetzner and Proxmox", () => {
  const vercel = exec("vercel", "list --all --json", { deployments: [{ id: "dpl_1", url: "site-abc.vercel.app", name: "site", state: "READY", target: "production", createdAt: 1798600000000, creator: { username: "maya" }, meta: { githubCommitRef: "main" } }, { id: "dpl_2", url: "site-def.vercel.app", name: "site", state: "ERROR", target: null, createdAt: 1798500000000, creator: { username: "maya" }, meta: {} }], contextName: "northwind" });
  assert.deepEqual([vercel.tally[0], vercel.sections[0].rows.map((r) => r.slice(0, 4)), vercel.sections[0].hrefs[0]], ["2 deployments", [["site", "site-abc.vercel.app", "Ready", "Production"], ["site", "site-def.vercel.app", "Error", "Preview"]], "https://site-abc.vercel.app/"]);
  const box = (o) => ({ Command: '"/entry"', CreatedAt: "2026-12-30 10:00:00 +0000 UTC", ID: "4f2a91c0b7d3", Image: "postgres:17", Names: "ledger-db", Ports: "0.0.0.0:5432->5432/tcp, [::]:5432->5432/tcp", State: "running", Status: "Up 3 hours", ...o });
  assert.deepEqual(exec("docker", "ps --all --format json", J(box({}))).sections[0].rows, [["ledger-db", "Up 3 hours", "postgres:17", "5432->5432/tcp"]], "one container is one line, and one row");
  assert.equal(exec("docker", "ps --format json", [box({}), box({ Names: "edge", State: "exited", Status: "Exited (1) 2 minutes ago", Image: "caddy:2", Ports: "" })].map(J).join("\n")).tally[0], "2 containers");
  assert.deepEqual(exec("docker", ["logs", "--tail", "2", "edge"], "a\tb\nc\td").sections, [{ kind: "console", command: "docker logs --tail 2 edge", output: "a\tb\nc\td" }]);
  const hcloud = exec("hetzner-cloud", "server list -o json", [{ id: 1, name: "web-1", status: "running", server_type: { name: "cax11" }, public_net: { ipv4: { ip: "203.0.113.9" } }, datacenter: { location: { name: "fsn1" } }, created: "2026-12-01T10:00:00+00:00", root_password: "hunter2" }]);
  assert.deepEqual([hcloud.chip.count, hcloud.sections[0].rows[0].slice(0, 5)], ["1 server", ["web-1", "Running", "cax11", "203.0.113.9", "fsn1"]]);
  const pc = exec("proxmox", "vm list -o json", [{ vmid: 101, name: "build", status: "running", node: "pve1", cpu: 0.25, maxmem: 8589934592, uptime: 7200 }, { vmid: 102, name: "spare", status: "stopped", node: "pve1", cpu: 0, maxmem: 4294967296, uptime: 0 }]);
  assert.deepEqual([pc.tally, pc.sections[0].rows], [["2 VMs", "Node pve1"], [["build", "Running", "101", "25%", "8 GB", "2 h"], ["spare", "Stopped", "102", "0%", "4 GB", ""]]]);
});

const MONITORS = "GET /api/v6/monitors?per_page=3 → HTTP 200\n\n1–2 of 9 results\n\n| id | pronounceable_name | url | monitor_type | status |\n|---|---|---|---|---|\n| 4490702 | Edge \\| health | https://edge.northwind.example/healthz | status | up |\n| 4490938 | Docs | https://docs.northwind.example | keyword | down |\n\nMore results: call again with page=2.\n\nNot shown here: monitor_group_id, paused.";
test("Better Stack's own tables; Sentry's issues; Run Cloud's simulators and builds", () => {
  const m = tool("better-stack", "monitors", { per_page: 3 }, MONITORS);
  assert.deepEqual([m.tally, m.sections[0].rows, m.sections[0].hrefs[1]], [["2 monitors"], [["Edge | health", "edge.northwind.example", "Up", "Status"], ["Docs", "docs.northwind.example", "Down", "Keyword"]], "https://docs.northwind.example/"]);
  const i = tool("better-stack", "incidents", {}, "GET /api/v8/incidents → HTTP 200\n\n| id | name | cause | status | started_at |\n|---|---|---|---|---|\n| 1 | Edge | Status 503 | Resolved | 2026-12-31T01:55:23.367Z |\n");
  assert.deepEqual(i.sections[0].rows, [["Edge", "Resolved", "Status 503", "2026-12-31T01:55:23.367Z"]]);
  assert.equal(kinds(tool("sentry", "search_issues", { query: "x" }, "# Issues\n\n- **LEDGER-1** lost\n- **LEDGER-2** found"))[0], "words");
  const sim = (o) => ({ createdAt: "2026-12-31T00:45:48.322Z", displayName: "x", expiresAt: "2026-12-31T01:15:48.322Z", model: "iPhone 16 Pro", osVersion: null, platform: "ios", releasedAt: "2026-12-31T00:50:48.322Z", simulatorId: "435673df-1f4a-4677-aa21-739a9222110e", status: "released", ...o });
  const s = tool("run-cloud", "list_simulators", {}, { simulators: [sim({}), sim({ model: "pixel", platform: "android", status: "running", releasedAt: null })] });
  assert.deepEqual([s.tally[0], s.sections[0].rows.map((r) => r.slice(0, 4))], ["2 simulators", [["iPhone 16 Pro", "Released", "iOS", "5 min"], ["pixel", "Running", "Android", ""]]]);
  const one = tool("run-cloud", "start_simulator", {}, sim({}));
  assert.deepEqual([facts(one.sections[0]).Name, J(one.sections).includes("435673df")], ["iPhone 16 Pro", false]);
});

// ------------------------------------------------------------------------------------------------------- productivity

/** A moment by the clock of wherever this runs, as the calendar of a Mac there writes it. */
const local = (...at) => new Date(...at).toISOString();
test("a day's events are said by the clock, in the order they come; reminders say what is done", () => {
  const event = (o) => ({ id: "E1:1", title: "Settlement review", start_date: local(2031, 0, 8, 10, 0), end_date: local(2031, 0, 8, 10, 30), all_day: false, calendar: "Work", calendar_id: "x", status: "confirmed", availability: "busy", recurring: false, created_at: local(2026, 0, 1), modified_at: local(2026, 0, 1), ...o });
  const p = exec("apple-calendar", "upcoming --days 7 -o json", [event({ title: "Release day", start_date: local(2031, 0, 9), end_date: local(2031, 0, 10), all_day: true, location: "Room 4" }), event({}), event({ title: "Offsite", start_date: local(2031, 0, 10), end_date: local(2031, 0, 12, 23, 59), all_day: true })]);
  assert.deepEqual([p.tally, p.sections[0].rows], [["3 events", "Calendar Work"], [["Settlement review", "8 Jan 2031, 10:00 – 10:30", ""], ["Release day", "9 Jan 2031", "Room 4"], ["Offsite", "10 Jan 2031 – 12 Jan 2031", ""]]]);
  const one = exec("apple-calendar", ["add", "Settlement review", "-c", "Work", "-o", "json"], event({ notes: "Bring the ledger", url: "https://meet.example/x" }));
  assert.deepEqual([kinds(one), facts(one.sections[0]).URL], [["facts", "words"], "meet.example/x"]);
  const todo = (o) => ({ id: "4A83", title: "Call the bank", isCompleted: false, priority: "high", dueDate: local(2031, 0, 9), dueDateIsAllDay: true, listID: "x", listName: "Personal", ...o });
  const r = exec("apple-reminders", "show open --json", [todo({}), todo({ title: "Pay it", isCompleted: true, priority: "none", dueDate: local(2031, 0, 9, 9, 5), dueDateIsAllDay: false, listName: "Work" })]);
  assert.deepEqual([r.tally, r.sections[0].rows], [["2 reminders", "1 done"], [["Call the bank", "no", "9 Jan 2031", "High", "Personal"], ["Pay it", "yes", "9 Jan 2031, 09:05", "", "Work"]]]);
  const soon = (month, day) => exec("apple-reminders", "show open --json", [todo({ dueDate: local(new Date().getFullYear(), month, day) })]).sections[0].rows[0][1];
  assert.deepEqual([soon(0, 1), soon(0, 2), soon(1, 1), soon(11, 31)], ["1 Jan", "2 Jan", "1 Feb", "31 Dec"], "a day of this year, today too, says no year");
  assert.deepEqual(exec("apple-reminders", "complete 4A83 --json", todo({ isCompleted: true })).sections[0].rows[0].slice(0, 2), ["Call the bank", "yes"]);
});

test("a day's events from Google: one that is all day is in its day's place", () => {
  const event = (summary, start, end) => ({ id: summary, summary, start, end, status: "confirmed" });
  const p = tool("google-workspace_calendar", "list_events", {}, { events: [event("Offsite", { date: "2031-01-09" }, { date: "2031-01-10" }), event("Standup", { dateTime: local(2031, 0, 9, 9) }, { dateTime: local(2031, 0, 9, 9, 15) }), event("Review", { dateTime: local(2031, 0, 5, 9) }, { dateTime: local(2031, 0, 5, 10) }), event("Someday", {}, {})] });
  assert.deepEqual(p.sections[0].rows.map((r) => r[0]), ["Review", "Offsite", "Standup", "Someday"]);
});

test("notes: the list by its folders, one as it was written", () => {
  const p = exec("apple-notes", "notes", "\nFetching notes...\n\nAll your notes:\n\n1. Work - Rounding - half to even\n2. Home - Paint\n");
  assert.deepEqual([p.tally, p.sections[0].rows], [["2 notes"], [["Rounding - half to even", "Work", "1"], ["Paint", "Home", "2"]]]);
  assert.deepEqual(exec("apple-notes", "notes --view 2", "\n# Paint\n\nBlue.\n").sections, [{ kind: "words", body: "# Paint\n\nBlue.", web: "" }]);
});

const ISSUE = (o) => ({ id: "SET-214", title: "Residue lost", status: "In Progress", priority: { value: 2, name: "High" }, assignee: "Maya Lindqvist", url: "https://linear.app/northwind/issue/SET-214", updatedAt: "2026-12-30T10:00:00Z", ...o });
test("Linear: issues by title, one with its words; a cycle's days", () => {
  const p = tool("linear", "list_issues", { team: "Settlement" }, { issues: [ISSUE({}), ISSUE({ id: "6a0c1f4e-aaaa-bbbb-cccc-123456789012", identifier: "SET-9", title: "Scale", status: "Done", priority: 4, assignee: null })], hasNextPage: false });
  assert.deepEqual([p.chip, p.tally, p.sections[0].rows.map((r) => r.slice(0, 5)), p.sections[0].hrefs[0]], [{ count: "2 issues" }, ["2 issues", "linear.app"], [["Residue lost", "SET-214", "In Progress", "High", "Maya Lindqvist"], ["Scale", "SET-9", "Done", "Low", ""]], ISSUE({}).url]);
  const one = tool("linear", "get_issue", { id: "SET-214" }, ISSUE({ description: "## Why\n\nIt is.", labels: ["bug"], project: "Ledger" }));
  assert.deepEqual([kinds(one), facts(one.sections[0]).Labels, facts(one.sections[0]).URL], [["facts", "words"], "bug", "linear.app/northwind/issue/SET-214"]);
  const c = tool("linear", "list_cycles", { teamId: "x" }, [{ id: "x", number: 12, name: null, startsAt: local(2031, 0, 6), endsAt: local(2031, 0, 20), progress: 0.42 }]);
  assert.deepEqual([c.chip, c.sections[0].rows], [{ count: "1 cycle" }, [["#12", "6 Jan 2031", "20 Jan 2031", "42%"]]]);
});

test("Notion: what a search found leads to its pages; a page's own words out of its tags", () => {
  const p = tool("notion", "notion-search", { query: "roadmap" }, { results: [{ id: "x", title: "Q1 roadmap", url: "https://www.notion.so/q1", type: "page", highlight: "The **plan**", timestamp: "2026-12-30T10:00:00Z" }], type: "workspace_search" });
  assert.deepEqual([p.subject, p.sections[0].rows[0].host, p.tally], [{ text: "roadmap", query: true }, "notion.so", ["1 result"]]);
  const f = tool("notion", "notion-fetch", { id: "x" }, { metadata: { type: "page" }, title: "Q1 roadmap", url: "https://www.notion.so/q1", text: "Here is the result:\n<page url=\"x\"><properties>{}</properties><content>\n## Ship\n\n- it\n</content></page>" });
  assert.deepEqual([facts(f.sections[0]).URL, f.sections[1].body], ["notion.so/q1", "## Ship\n\n- it"]);
  const made = tool("notion", "notion-create-pages", { pages: [{ properties: { title: "Notes" }, content: "One\ntwo" }] }, "{}");
  assert.deepEqual(made.sections, [{ kind: "facts", rows: [{ k: "Title", v: "Notes" }] }, { kind: "words", body: "One\ntwo", web: "" }], "drawn once");
  // Every page that was made is there, its own address from the answer; the answer is there where it lists none.
  const page = (n) => ({ properties: { title: `Page ${n}` }, content: `Words ${n}` });
  const url = (n) => `https://www.notion.so/${n}`;
  const five = [1, 2, 3, 4, 5].map(page);
  const all = tool("notion", "notion-create-pages", { pages: five, parent: { page_id: "p1" } }, { pages: five.map((p, i) => ({ id: `${i + 1}`, url: url(i + 1), properties: p.properties })) });
  assert.deepEqual([all.tally, facts(all.facts), kinds(all)], [["5 pages"], { Parent: "Page ID: p1" }, ["facts", "words", "facts", "words", "facts", "words", "facts", "table"]]);
  assert.deepEqual([facts(all.sections[0]).URL, all.sections[0].rows[1].href, all.sections.at(-1).rows, all.sections.at(-1).hrefs], ["notion.so/1", url(1), [["Page 4"], ["Page 5"]], [url(4), url(5)]]);
  const fewer = tool("notion", "notion-create-pages", { pages: five.slice(0, 2) }, { pages: [{ id: "1", url: url(1), properties: { title: "Page 1" } }] });
  assert.deepEqual([fewer.tally, fewer.sections.at(-1).rows, facts(fewer.sections[0]).URL], [["1 page"], [["Page 1"]], undefined], "which of them it was is only as the answer has it");
  const refused = tool("notion", "notion-create-pages", { pages: five }, { code: "validation_error", message: "body.parent should be defined" });
  assert.deepEqual([refused.tally, facts(refused.sections.at(-1)).Message, refused.sections.filter((s) => s.kind === "table")[0].rows.length], [[], "body.parent should be defined", 2]);
});

test("a tool's own name is Raw's, where its answer has a view of its own; a call nothing here knows is still said by it", () => {
  const p = tool("stripe", "list_charges", { limit: 3 }, { object: "list", data: [{ id: "ch_1", object: "charge", amount: 100, currency: "usd", status: "succeeded", billing_details: { name: "Northwind" }, livemode: true, created: 1798600000 }] });
  assert.deepEqual([p.subject, p.raw.tool, facts(p.facts)], [null, "list_charges", { Limit: "3" }]);
  const other = tool("stripe", "list_radar_rules", {}, "x");
  assert.deepEqual([other.subject.text, other.raw.tool], ["list_radar_rules", "list_radar_rules"]);
  assert.equal(exec("aws", "ec2 describe-instances", "").raw.tool, undefined, "a program's is its command");
});

test("a command's own words are Raw's alone; what it was given is not", () => {
  const own = (id, args) => exec(id, args, "").subject?.own === true;
  for (const [id, args] of [["emails", "envelope list --json"], ["docker", "ps --all"], ["aws", "ec2 describe-instances"], ["aws", "sts get-caller-identity"], ["cloudflare", "dns records list"], ["apple-reminders", "show all"], ["vercel", "list --all"], ["kubectl", "get pods -n x"]]) assert.ok(own(id, args), `${id} ${args}`);
  for (const [id, args] of [["emails", "message read 523"], ["aws", "s3 ls s3://ledger/x"], ["wacli", "messages search invoices"], ["cloudflare", "cache purge"], ["kubectl", "get pods web"], ["flyctl", "deploy"]]) assert.ok(!own(id, args), `${id} ${args}`);
  const p = exec("emails", "envelope list --json", ENVELOPES);
  assert.deepEqual([S.shows(p, "", false, "envelope"), S.shows(p, "", false, "Maya"), p.raw.command.includes("envelope list")], [false, true, true], "Find opens Raw for them");
});

test("what was said is as plain as who said it", () => {
  const main = (p) => p.sections.find((s) => s.kind === "table").cols.filter((c) => c.main).map((c) => c.label);
  assert.deepEqual(main(exec("wacli", "--json messages list", { data: { messages: [WA({}), WA({ SenderName: "Sam", DisplayText: "On it" })] } })), ["Message"]);
  assert.deepEqual(main(exec("emails", "envelope list --json", ENVELOPES)), ["Subject"]);
});

test("a person's name or a machine's kind is never broken for what is long beside it", () => {
  const fits = (p) => { const s = p.sections.find((x) => x.kind === "table"); return s.cols.filter((c) => c.fit).map((c) => c.label); };
  const chat = exec("wacli", "--json messages list", { data: { messages: [WA({ SenderName: "Maya Lindqvist", DisplayText: "The venue's snapshot is in, so we can go any time after two." }), WA({ SenderName: "Tomás Rey", DisplayText: "On it" })] } });
  assert.deepEqual([cols(chat.sections[0]), fits(chat)], [["From", "Message", "When"], ["From", "When"]]);
  assert.deepEqual(fits(exec("wacli", "--json messages list", { data: { messages: [WA({ SenderName: "Maya Lindqvist", DisplayText: "Yes" }), WA({ SenderName: "Tomás Rey", DisplayText: "On it" })] } })), ["Message", "When"], "with nothing long beside it, it has the room that is left");
  assert.ok(!fits(exec("wacli", "--json messages list", { data: { messages: [WA({ SenderName: "Northwind Settlement Operations", DisplayText: "x ".repeat(40) }), WA({ SenderName: "A", DisplayText: "y" })] } })).includes("From"), "a long one may wrap");
  // The general view's tables too.
  assert.deepEqual(fits(exec("cloudflare", "dns records list", [{ name: "api.northwind.example", type: "A", content: "203.0.113.24" }, { name: "northwind.example", type: "CNAME", content: "203.0.113.31" }])), ["Type", "Content"]);
});

test("Notion: what a page was given besides its name is a fact each, or a column where several are made", () => {
  const make = (pages, answer = "{}", more = {}) => tool("notion", "notion-create-pages", { pages, ...more }, answer);
  const one = make([{ properties: { "Task name": "Hold the release", Status: "In progress", Owner: "Maya Lindqvist", "date:Due:start": "2031-01-08", "date:Due:end": "2031-01-10", "date:Due:is_datetime": 0, "place:Room:name": "Room 4", "place:Room:latitude": 1, Areas: '["Settlement","Ledger"]', "Needs sign-off": "__YES__", Estimate: 3, "userDefined:URL": "https://x.example/a?b=1", Related: '["https://www.notion.so/2f1"]', Empty: "", None: null, "API key": "hunter2", token: "hunter2" }, content: "Words" }]);
  assert.deepEqual(one.sections[0].rows.map((f) => [f.k, f.v]), [["Task name", "Hold the release"], ["Status", "In progress"], ["Owner", "Maya Lindqvist"], ["Due", "8 Jan 2031 – 10 Jan 2031"], ["Room", "Room 4"], ["Areas", "Settlement, Ledger"], ["Needs sign-off", "Yes"], ["Estimate", "3"], ["URL", "x.example/a?b=1"]]);
  assert.equal(one.sections[0].rows.at(-1).href, "https://x.example/a?b=1");
  assert.doesNotMatch(J([one.facts, one.sections]), /hunter2|__YES__|latitude|is_datetime/i);
  // As Notion's own API holds them, each inside its kind.
  const api = make([{ properties: { Name: { title: [{ text: { content: "Hold it" } }] }, Status: { status: { name: "Done" } }, Tags: { multi_select: [{ name: "a" }, { name: "b" }] }, Owner: { people: [{ id: "u1", name: "Maya" }] }, Due: { date: { start: "2031-01-08", end: null } }, Paid: { checkbox: false }, Cost: { number: 0 }, Of: { relation: [{ id: "2f1" }] } } }]);
  assert.deepEqual(facts(api.sections[0]), { Name: "Hold it", Status: "Done", Tags: "a, b", Owner: "Maya", Due: "8 Jan 2031", Paid: "No", Cost: "0" });
  // The hub keeps a record's keys in the order of the alphabet: a list or a day before its name is never taken for it.
  const sorted = (properties) => make([{ properties: Object.fromEntries(Object.entries(properties).sort(([a], [b]) => (a < b ? -1 : 1))) }]).sections[0].rows[0];
  assert.deepEqual(sorted({ "Task name": "Hold the release", Areas: '["Settlement","Ledger"]', "date:Due:start": "2031-01-08", Estimate: 3 }), { k: "Task name", v: "Hold the release" });
  assert.deepEqual(sorted({ Task: "Hold the release until the snapshot is in", Areas: '["Settlement"]', Approved: "__YES__", Link: "https://x.example/a/very/long/address/of/a/page", Status: "Done" }), { k: "Task", v: "Hold the release until the snapshot is in" }, "with none that says it is its name, its longest words, by what they are called");
  assert.deepEqual(sorted({ Areas: '["Settlement"]', Done: "__YES__" }), { k: "Title", v: "–" }, "and none is made up");
  // Which database it went into is ids alone: nobody reads one.
  assert.deepEqual(make([{ properties: { title: "A" } }], "{}", { parent: { type: "data_source_id", data_source_id: "f336d0bc-b841-465b-8045-024475c079dd" } }).facts, []);
  // Its own title is its name, so what it was given is all said.
  assert.deepEqual(facts(make([{ title: "A page", properties: { Status: "Done" } }]).sections[0]), { Title: "A page", Status: "Done" });
  // Several with no words are rows, what they all say once over them.
  const rows = make(["A", "B", "C"].map((title, i) => ({ properties: { title, Status: "To do", Owner: ["Maya", "Sam", ""][i] } })), { pages: [1, 2, 3].map((n) => ({ url: `https://www.notion.so/${n}` })) });
  assert.deepEqual([kinds(rows), rows.tally, cols(rows.sections[0]), rows.sections[0].rows, rows.sections[0].hrefs[0]], [["table"], ["3 pages", "Status To do", "notion.so"], ["Title", "Owner"], [["A", "Maya"], ["B", "Sam"], ["C", ""]], "https://www.notion.so/1"]);
  // A page read says its own too.
  const read = tool("notion", "notion-fetch", { id: "x" }, { title: "Roadmap", url: "https://www.notion.so/q1", text: '<page url="x"><properties>{"Name":"Roadmap","Status":"Live","secret":"hunter2"}</properties><content>\n## Ship\n</content></page>' });
  assert.deepEqual(facts(read.sections[0]), { Title: "Roadmap", Status: "Live", URL: "notion.so/q1" });
  // However many, and however long.
  const huge = make([{ properties: Object.fromEntries(Array.from({ length: 5_000 }, (_, i) => [`P${i}`, "x".repeat(2_000)])) }]);
  assert.deepEqual([huge.sections[0].rows.length, huge.sections[0].rows.every((f) => f.v.length <= 201)], [11, true]);
});

test("Stripe: money in its own currency, out of its smallest unit; a test account's says so", () => {
  const charge = (o) => ({ id: "ch_1", object: "charge", amount: 129900, currency: "usd", status: "succeeded", billing_details: { name: "Northwind" }, failure_message: null, refunded: false, livemode: true, created: 1798600000, ...o });
  const p = tool("stripe", "list_charges", {}, { object: "list", data: [charge({}), charge({ amount: 5000, currency: "jpy", status: "failed", failure_message: "Your card was declined." })], has_more: false });
  assert.deepEqual([p.tally[0], cols(p.sections[0])], ["2 charges", ["Customer", "Amount", "Status", "Cause", "Created"]]);
  assert.match(p.sections[0].rows[0][1], /1,299\.00/);
  assert.match(p.sections[0].rows[1][1], /5,000$/);
  assert.equal(P.moneyOf(1250, "kwd").includes("1.250"), true);
  assert.match(P.moneyOf(500, "isk"), /5$/, "counted in hundredths there, though it has none");
  assert.match(P.moneyOf(5000, "mga"), /5,000(?:\.00)?$/, "counted whole there, though it has a smaller unit");
  assert.deepEqual([P.moneyOf("5", "usd"), P.moneyOf(5, "not money"), P.moneyOf(NaN, "usd")], ["", "", ""]);
  const b = tool("stripe", "retrieve_balance", {}, { object: "balance", available: [{ amount: 250000, currency: "eur" }], pending: [{ amount: 0, currency: "eur" }], livemode: true });
  assert.deepEqual([cols(b.sections[0]), b.sections[0].rows[0][2]], [["Available", "Pending", "Currency"], "EUR"]);
  const s = tool("stripe", "list_subscriptions", {}, { object: "list", data: [{ id: "sub_1", object: "subscription", customer: "cus_1", status: "active", livemode: false, created: 1798600000, items: { data: [{ current_period_end: Math.floor(new Date(2031, 0, 9, 12) / 1000), price: { unit_amount: 2000, currency: "usd", nickname: "Team", recurring: { interval: "month" } } }] } }] });
  assert.deepEqual([s.sections[0].rows[0].slice(0, 4).join("|").replace(/US\$|\$/, "$"), s.tally.at(-1)], ["cus_1|Team, $20.00 / month|Active|9 Jan 2031", "Test mode"]);
});

// ---------------------------------------------------------------------------------------------------- held for them all

/** Every program's list here, with an answer of it. */
const LISTS = [
  ["github", `pr checks 771 --repo ${REPO}`, PLAIN_CHECKS], ["github", `run list --repo ${REPO}`, J([RUN({}), RUN({})])], ["github", "release list", "A\tLatest\tv1\t2026-12-16T21:45:37Z\nB\t\tv0\t2026-12-15T21:45:37Z\n"], ["github", "api user/repos", J([{ name: "a" }, { name: "b" }])],
  ["github", "pr diff 7", DIFF], ["emails", "envelope list --json", J(ENVELOPES)], ["wacli", "--json messages list", J({ data: { messages: [WA({}), WA({})] } })], ["cloudflare", "zones list", J([{ name: "a.example", status: "active" }])], ["aws", "s3 ls", "2026-09-29 11:40:41 a\n2026-09-29 11:40:41 b\n"],
  ["docker", "ps --format json", [1, 2].map((n) => J({ Names: `a${n}`, State: "running", Status: "Up" })).join("\n")], ["hetzner-cloud", "server list -o json", J([{ name: "a", status: "running" }])], ["apple-calendar", "today -o json", J([{ title: "A", start_date: local(2031, 0, 1), end_date: local(2031, 0, 1, 1) }])], ["apple-notes", "notes", "All your notes:\n\n1. A - b\n2. A - c\n"],
];

test("an answer that was cut is never counted, nor drawn as if it were whole", () => {
  for (const [id, args, stdout] of LISTS) {
    const whole = exec(id, args, stdout);
    assert.ok(whole.tally?.length, `${id} ${args}: counted where it is all there`);
    const base = { input: callOf(id, words(args)) };
    const read = (output, most) => R.present({ integration: id, state: "done" }, { ...base, output }, most);
    const json = stdout.startsWith("[") || stdout.startsWith("{");
    for (const [how, p] of [
      ["the hub cut it", exec(id, args, stdout, { truncated: true })],
      ["it was stopped", exec(id, args, stdout, { exit_code: null })],
      ["an adapter cut it", exec(id, args, `${stdout.slice(0, -4)}\n… [truncated]`)],
      ["cut inside itself", read(ran(id, stdout.repeat(json ? 1 : 200)).slice(0, json ? -Math.floor(stdout.length / 2) - 20 : R.STEP_BYTES), R.STEP_BYTES)],
    ]) {
      assert.ok(!p.tally?.some((t) => /\d/.test(t)), `${id} ${args}, ${how}: ${J(p.tally)}`);
      assert.equal(p.chip?.count, undefined, `${id} ${args}, ${how}`);
      assert.ok(p.sections.every((s) => ["text", "words", "facts"].includes(s.kind)), `${id} ${args}, ${how}: ${kinds(p)}`);
    }
  }
});

test("the folded line's chip is what the universal reading says, whatever its drawer is drawn as", () => {
  // The node reads the same call for it (`row_hint.rs`) and knows nothing of these parsers.
  const plain = (id, args, stdout) => {
    const call = U.readCall(callOf(id, words(args)), id);
    const { count } = U.answerOf(stdout, call.program === "gh" ? U.jqColumns(U.flagOf(call, "jq")) : [], { read: true });
    const [target, said] = [U.scopeOf(call), count ? U.countOf(call, count) : ""];
    return target || said ? { ...(target ? { target } : {}), ...(said ? { count: said } : {}) } : null;
  };
  for (const [id, args, stdout] of LISTS) assert.deepEqual(exec(id, args, stdout).chip, plain(id, args, stdout), `${id} ${args}`);
});

test("the showcase turn's hints are what its details say, and each opens to a view of its own", async () => {
  const { nativeIntegrationsWork } = await import("../demo/nativeIntegrations.mjs");
  const steps = nativeIntegrationsWork("x", "mem_1", Date.parse("2026-12-30T12:00:00Z")).filter((s) => s.entry.kind === "action");
  assert.ok(steps.length >= 16);
  for (const { block, entry, detail } of steps) {
    const p = R.present({ state: entry.state, integration: entry.integration }, detail);
    assert.deepEqual(C.chipOf(B.actionMeta(entry).rowHint), p.chip, block);
    assert.ok(p.sections.length && p.sections.every((s) => s.kind !== "text"), `${block}: ${kinds(p)}`);
  }
});

test("a program that ended badly says why, and none of these counts what it printed", () => {
  for (const [id, args, stdout] of LISTS) {
    if (args.startsWith("pr checks")) continue;
    const p = exec(id, args, stdout, { exit_code: 4, stderr: "HTTP 401" });
    assert.deepEqual([p.chip.count, p.facts[0], p.tally, p.sections[0]], ["Exit 4", { v: "Exit 4" }, [], { kind: "text", text: "HTTP 401" }], `${id} ${args}`);
  }
});

test("a link is https and to where it says; what is put in an address is checked first", () => {
  const hrefs = (p) => J([p.subject?.href, p.sections.flatMap((s) => [...(s.hrefs ?? []), ...(s.rows ?? []).map((r) => r.href)])]);
  for (const evil of ["javascript:alert(1)", "http://github.com/x", "https://github.com@evil.example/x", "https://maya:hunter2@github.com/x", "data:text/html,x"]) {
    const seen = [
      gh(`pr view 7 --repo ${REPO} --json title,url`, { ...PR, url: evil }), gh("pr checks 7", `a\tpass\t1s\t${evil}\t\n`), gh("run list", [RUN({ url: evil, databaseId: "1/../../x" })]), exec("vercel", "list --json", { deployments: [{ name: "a", url: evil, state: "READY" }] }),
      exec("cloudflare", "pages list", [{ name: "a", subdomain: evil }]), tool("linear", "list_issues", {}, { issues: [ISSUE({ url: evil })] }), tool("notion", "notion-search", { query: "x" }, { results: [{ title: "A", url: evil }] }), tool("better-stack", "monitors", {}, `| pronounceable_name | url | status |\n|---|---|---|\n| A | ${evil} | up |`),
    ].map(hrefs).join();
    assert.doesNotMatch(seen, /javascript|http:|evil|hunter2|data:|\.\./, evil);
  }
  for (const repo of ["../..", "a/..", "a/b/c", "https://evil.example/a"]) {
    assert.doesNotMatch([gh(["run", "list", "--repo", repo], [RUN({ url: "" })]), gh(["release", "list", "--repo", repo], "A\t\tv1\t2026-12-16T21:45:37Z\n"), gh(["pr", "merge", "7", "--repo", repo], ""), gh(["pr", "comment", "7", "--repo", repo, "--body", "x"], "")].map(hrefs).join(), /https/, repo);
  }
  assert.doesNotMatch(hrefs(gh(`release list --repo ${REPO}`, "A\t\t../../settings\t2026-12-16T21:45:37Z\n")), /settings/);
  // A page elsewhere is a fact that says its host, never the title's own press.
  const away = gh(`pr view 7 --repo ${REPO} --json title,url`, { ...PR, url: "https://ghe.northwind.example/a/b/pull/7" });
  assert.equal(facts(away.sections[1]).URL, "ghe.northwind.example/a/b/pull/7");
});

test("a name every object has is a tool, a flag, a key and a state like another", () => {
  for (const name of ["constructor", "toString", "__proto__", "hasOwnProperty", "valueOf"]) {
    for (const id of ["better-stack", "run-cloud", "linear", "notion", "stripe", "slack", "telegram", "google-workspace", "fastmail", "sentry"]) assert.ok(tool(id, name, { [name]: "x" }, { [name]: "x" }), `${id} ${name}`);
    for (const id of ["github", "aws", "cloudflare", "docker", "hetzner-cloud", "proxmox", "vercel", "apple-notes", "emails", "wacli", name]) assert.ok(exec(id, [name, name, `--${name}`, "x"], { [name]: "x" }), `${id} ${name}`);
    assert.ok(gh("pr checks 7", `a\t${name}\t1s\t\t\n`) && gh("run list", [RUN({ conclusion: name })]) && gh("pr view 7 --json title", { ...PR, reviewDecision: name, state: name }));
    assert.ok(tool("stripe", "list_x", {}, { object: "list", data: [{ object: name }] }));
  }
  for (const odd of ["null", "[]", "[null]", "[1]", "{}", '""', "[[]]", '{"data":null}', '{"data":[null]}', '[{"title":null}]', '{"threads":[{}]}', '{"results":[{}]}', '{"messages":[{}]}', '{"Reservations":[{}]}', '{"object":"list","data":[{}]}']) {
    for (const [id, args] of LISTS) assert.ok(exec(id, args, odd), `${id} ${args} ${odd}`);
    for (const [id, name] of [["google-workspace_gmail", "search_threads"], ["google-workspace_gmail", "get_thread"], ["slack", "slack_read_channel"], ["telegram", "get_chats"], ["linear", "list_issues"], ["linear", "list_cycles"], ["notion", "notion-search"], ["notion", "notion-fetch"], ["notion", "notion-create-pages"], ["stripe", "list_charges"], ["better-stack", "monitors"], ["run-cloud", "list_simulators"], ["sentry", "search_issues"]])
      for (const state of ["done", "running", "failed"]) assert.ok(tool(id, name, { query: "x" }, odd, state), `${id} ${name} ${odd}`);
  }
});

test("a secret under another name is no fact, alone or beside others", () => {
  const said = (args) => exec("helm", args).facts.map((f) => (f.k ? `${f.k}=${f.v}` : f.v));
  assert.deepEqual(said(["upgrade", "ledger", "--set", "auth.password=hunter2"]), []);
  assert.deepEqual(said(["upgrade", "ledger", "--set", "auth.enabled=true,auth.password=hunter2"]), []);
  assert.deepEqual(said(["upgrade", "ledger", "--set", "db:token=hunter2"]), []);
  assert.deepEqual(said(["upgrade", "ledger", "--set", "auth.enabled=true"]), ["Set=auth.enabled=true"]);
  for (const k of ["auth.password", "db:secret", "a.b.apiKey", "x_token", "tokens", "refreshTokens", "db.passwords", "secrets", "/prod/db/password"]) assert.equal(U.isSecret(k), true, k);
  for (const k of ["auth.enabled", "secretary", "password.length", "tokenizer"]) assert.equal(U.isSecret(k), false, k);
  for (const [k, v] of [["tokens", 1200], ["max_tokens", "4,096"], ["secrets", 2]]) assert.equal(U.isSecret(k, v), false, `${k}: how many there are`);
  for (const [k, v] of [["token", 123456], ["otp", "123456"], ["tokens", "hunter2"], ["tokens", ["hunter2"]]]) assert.equal(U.isSecret(k, v), true, `${k}: ${v}`);
});

test("an answer is only at the size it was cut to where it is not past it, counted as the node counts it", () => {
  const most = U.TAIL_BYTES;
  const of = (n) => "é".repeat(Math.floor(n / 2)) + "x".repeat(n % 2);
  assert.deepEqual([most - 4, most - 3, most, most + 1, most + 2].map((n) => U.fills(of(n), most)), [false, true, true, false, false]);
  assert.equal(U.fills("界".repeat(20_000), most), false, "short in characters, past it in bytes: nobody cut it");
});

test("Raw shows the answer itself where it was cut before anything it printed", () => {
  const cut = R.present({ integration: "github", state: "done" }, { input: callOf("github", ["pr", "list"]), output: '{"duration_ms":1,"exit_code":0,"integration":"github","prof' }, 59);
  assert.equal(cut.raw.printed, undefined, "nothing of its own, so Raw falls back to the answer");
  assert.ok(R.present({ integration: "github", state: "done" }, { input: callOf("github", ["pr", "list"]), output: ran("github", "") }).raw.printed, "one that printed nothing says so");
});

test("Find opens a drawer to the words these draw", () => {
  const p = gh(`pr checks 771 --repo ${REPO}`, PLAIN_CHECKS);
  assert.deepEqual([S.shows(p, "", false, "ubuntu"), S.shows(p, "", false, "failed"), S.shows(p, "", false, "nowhere")], [true, true, false]);
});

test("hostile and huge answers read in time", () => {
  /** A pattern that ran away would take seconds, and as long each time; a busy box is slow once. So the best of three. */
  const quick = (what, run) => {
    let ms = Infinity;
    for (let go = 0; go < 3 && ms >= 250; go++) {
      const at = process.cpuUsage().user;
      run();
      ms = Math.min(ms, (process.cpuUsage().user - at) / 1000);
    }
    assert.ok(ms < 250, `${what}: ${Math.round(ms)} ms`);
  };
  const N = 60_000;
  const long = { spaces: " ".repeat(N), tabs: "\t".repeat(N), pipes: "|".repeat(N), marks: "<!--".repeat(N / 4), open: "<".repeat(N), tags: "<style>".repeat(N / 7), amps: "&#".repeat(N / 2), colons: ":\t".repeat(N / 2), digits: "1".repeat(N), dashes: "-".repeat(N), slashes: "\\|".repeat(N / 2), lines: "\n".repeat(N), at: "@@ ".repeat(N / 3), quotes: '"'.repeat(N), rows: "| a ".repeat(N / 4), dots: "a.".repeat(N / 2), ins: " in ".repeat(N / 4) };
  for (const [what, s] of Object.entries(long)) {
    for (const args of ["pr view 7", "pr checks 7", "pr diff 7", "run list", "run view 7", "release list", "release view v1", "api x"])
      for (const [how, text] of [["alone", s], ["in words", `x${s}x`], ["a record", `title:\t${s}\nstate:\tOPEN\nnumber:\t7\n--\n${s}`], ["a change", `diff --git a/${s} b/x\n${s}`], ["a run", `✓ ${s}\n\nJOBS\n✓ ${s}`]]) quick(`${args}, ${what} ${how}`, () => gh(args, text));
    for (const [how, run] of [
      ["a call's words", () => gh(["pr", "view", s, "--repo", s], "x")],
      ["an endpoint", () => gh(["api", `x?${s}`, "-f", `${s}=${s}`], "x")],
      ["a comment", () => gh(["pr", "comment", s, "--body", s], s)],
      ["a pull request", () => gh("pr view 7 --json title,body", { ...PR, body: s, comments: [{ body: s, author: { login: s } }], url: s })],
      ["a letter as printed", () => exec("emails", "message read 5", `From: ${s}\nSubject: ${s}\nDate: ${s}\n\n${s}`)],
      ["a letter's page", () => exec("emails", "message read --json 5", { ...ENVELOPES.envelopes[0], text: "", html: s })],
      ["a tag", () => M.wordsOfHtml(`<p${s}`)],
      ["a message", () => exec("wacli", "--json messages list", { data: { messages: [WA({ DisplayText: s, SenderName: s })] } })],
      ["a table", () => V.markdownRows(`${s}\n${s}\n|-|-|\n${s}`)],
      ["a table's cells", () => V.markdownRows(`| a | b |\n|---|---|\n${`|${s.slice(0, 2_000)}|x|\n`.repeat(20)}`)],
      ["a file's name", () => exec("aws", "s3 ls s3://x/", `2026-01-01 00:00:00 ${s}`)],
      ["a container", () => exec("docker", "ps --format json", J({ Names: s, State: s, Ports: s }))],
      ["a note", () => exec("apple-notes", "notes", `All your notes:\n1. ${s}`)],
      ["a page", () => tool("notion", "notion-fetch", {}, { text: `<content>${s}` })],
      ["a message's answer", () => tool("telegram", "send_message", { chat_id: s, message: s, thread_ts: s }, s)],
      ["a letter sent", () => tool("google-workspace_gmail", "send_message", { to: s, bcc: s, from: s, subject: s, body: "x", attachments: [s, { name: s }] }, `Message ${s}`)],
      ["pages made", () => tool("notion", "notion-create-pages", { pages: [{ properties: { x: s, y: [s], z: `[${s}`, [s]: s, [`date:${s}:start`]: s }, content: s }] }, s)],
      ["a name in quotes", () => G.filesOf(`diff --git "a/${s}" "b/${s}"\n+++ "b/${s}"\n@@ -1 +1 @@\n+a`)],
      ["a field's name", () => U.isSecret(s)],
      ["sizes to read", () => exec("aws", "s3 ls --human-readable s3://x/", `2026-01-01 00:00:00 ${s}`)],
      ["fields asked for", () => gh("pr view 7 --json title,x", { title: "A", x: s, y: [s], headRefOid: s, files: [{ path: s }] })],
      ["an issue", () => tool("linear", "get_issue", {}, ISSUE({ description: s, id: s, identifier: "SET-1" }))],
    ]) quick(`${how}, ${what}`, run);
  }
  quick("a change of many files", () => G.filesOf(DIFF.repeat(300)));
  quick("many rows", () => gh("run list", Array.from({ length: 3_000 }, () => RUN({}))));
});
