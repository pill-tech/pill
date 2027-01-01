// NI-W2, the Native PR Deliverable Card's pure rules and wiring: the snapshot read fail-closed (any shape violation, a
// word it does not know, a list past its bound, a number of 0, a link that is not `https://` on the snapshot's own host:
// no card), the card's words (state, check rollup, reviews, diff), Compare's fields (State, Commit, Changes, Checks,
// Reviews, Merge), the actions (none once merged or closed, Merge never for a draft, GitLab never rebases, a
// merge names its head), Inbox's pull request pre-flight (its pin, its settled chip, backward compatible without one),
// the styles' gate (no box line, ring or rest shadow, full pills, logical properties, no mid-dot, no orange) and Solid's
// attribute hygiene. No page: the browser test (pr-deliverable-browser.test.mjs) and the real app's pictures
// (pr-deliverable-shots.mjs) draw it; what it draws is worked out in pr-deliverable-visual.test.mjs.

import { test, describe } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { FORGEJO_MERGED, GITHUB_R1, GITHUB_R2, GITLAB_DRAFT, nameOf } from "./fixtures/pr-deliverable-lab/snapshots.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), { tr: "" });
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
/** A stylesheet without its comments. */
const css = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "");

const T = await load("deliverables/pullRequest/prTypes");
const S = await load("deliverables/pullRequest/prStore", {
  "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = typeof n === 'function' ? n(x) : n)]; };",
});
const Q = await load("asks/prPreflight");
const P = await load("asks/preflightApproval");
const F = await load("deliverables/fileTypes");
const H = await load("deliverables/hubSnapshot");
const G = await load("deliverables/pullRequest/prFeature", {
  "@pill/sync": 'import { INTEGRATION_PR_CARD } from "../../../../sync/src/frames";',
  "../../sync": "const status = () => globalThis.__prFeatureLine;",
  "./sync": "const status = () => globalThis.__prFeatureLine;",
});
const PL = await load("thread/deliverablePlacement");

const PR_MIME = "application/vnd.pill.pull-request+json";
const clone = (v) => JSON.parse(JSON.stringify(v));
const without = (v, k) => {
  const c = clone(v);
  delete c[k];
  return c;
};

describe("the snapshot, read fail-closed", () => {
  test("each fixture reads as itself, from an object, its text or its bytes", () => {
    for (const s of [GITHUB_R1, GITHUB_R2, GITLAB_DRAFT, FORGEJO_MERGED]) {
      const r = T.parsePullRequestSnapshot(s);
      assert.ok(r, `${s.repo}${s.number}`);
      assert.equal(r.forge, s.forge);
      assert.equal(r.number, s.number);
      assert.equal(r.url, s.url);
      assert.equal(r.files.length, s.files.length);
      assert.equal(r.checks.length, s.checks.length);
      assert.equal(r.reviews.length, s.reviews.length);
      assert.deepEqual(T.parsePullRequestSnapshot(JSON.stringify(s)), r);
      assert.deepEqual(T.parsePullRequestSnapshot(new TextEncoder().encode(JSON.stringify(s))), r);
    }
    assert.equal(T.parsePullRequestSnapshot(GITLAB_DRAFT).repo, "platform/infra/deploy-tools", "a nested GitLab group");
  });

  test("a repository path within the hub's bounds: twenty parts and 512 characters at most", () => {
    const at = (repo) => T.parsePullRequestSnapshot({ ...clone(GITLAB_DRAFT), repo });
    const parts = (n) => Array.from({ length: n }, (_, i) => `g${i}`).join("/");
    assert.equal(at(parts(20))?.repo, parts(20), "twenty parts: a deeply nested GitLab group");
    assert.equal(at(parts(11))?.repo, parts(11), "past the old ten");
    assert.equal(at(parts(21)), null, "twenty-one parts");
    const long = `${"a".repeat(255)}/${"b".repeat(256)}`;
    assert.equal(long.length, 512);
    assert.equal(at(long)?.repo, long, "512 characters");
    assert.equal(at(`${long}c`), null, "513 characters");
    assert.equal(T.REPO_MOST, 512);
  });

  test("every key is there: one missing, even a null one, is no card", () => {
    for (const k of Object.keys(GITHUB_R1)) assert.equal(T.parsePullRequestSnapshot(without(GITHUB_R1, k)), null, k);
    const check = clone(GITHUB_R1);
    delete check.checks[0].url;
    assert.equal(T.parsePullRequestSnapshot(check), null, "a check with no url key");
    const review = clone(GITHUB_R1);
    delete review.reviews[0].at;
    assert.equal(T.parsePullRequestSnapshot(review), null, "a review with no at key");
  });

  test("only schema 1, a pull request, a forge it knows under its own name", () => {
    for (const [k, v] of [
      ["schema", 2],
      ["schema", "1"],
      ["kind", "merge_request"],
      ["forge", "bitbucket"],
      ["forge", "GitHub"],
      ["forge_name", "Gitea"],
      ["forge_name", "GitLab"],
    ])
      assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, [k]: v }), null, `${k}=${v}`);
  });

  test("the address is https on the snapshot's own host: no other scheme, host, credentials or look-alike", () => {
    for (const url of [
      "http://github.com/acme/atlas/pull/4182",
      "javascript:alert(1)",
      "data:text/html,hi",
      "https://evil.example/acme/atlas/pull/4182",
      "https://github.com.evil.example/acme/atlas/pull/4182",
      "https://api.github.com/acme/atlas/pull/4182",
      "https://user:pw@github.com/acme/atlas/pull/4182",
      "https://github.com:8443/acme/atlas/pull/4182",
      "//github.com/acme/atlas/pull/4182",
      "https://github.com/acme/atlas/pull/4182 ",
      "",
      null,
      42,
    ])
      assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, url }), null, String(url));
    for (const host of ["GitHub.com", "github com", "github.com/x", "", "-github.com", null])
      assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, host }), null, `host ${host}`);
    // A self-hosted forge on its own port reads, as long as the address says the same host and port.
    const own = { ...FORGEJO_MERGED, host: "git.northwind.example:8443", url: "https://git.northwind.example:8443/tools/pillbox/pulls/88" };
    assert.ok(T.parsePullRequestSnapshot(own));
  });

  test("words it does not know, wrong types and bad figures are no card", () => {
    const bad = [
      ["number", 0],
      ["number", -1],
      ["number", 1.5],
      ["number", "4182"],
      ["number", Number.MAX_SAFE_INTEGER + 2],
      ["title", ""],
      ["title", "   "],
      ["title", "x".repeat(241)],
      ["repo", "atlas"],
      ["repo", "acme/../atlas"],
      ["repo", "acme//atlas"],
      ["repo", "acme/atlas/"],
      ["repo", "acme/at las"],
      ["state", "reopened"],
      ["state", "Open"],
      ["author", 7],
      ["head_branch", ""],
      ["base_branch", null],
      ["head_sha", "not-a-sha"],
      ["head_sha", "abc12"],
      ["head_sha", 12345678],
      ["is_fork", "no"],
      ["mergeable", "yes"],
      ["mergeable_label", "Mergeable"],
      ["mergeable_label", "clean"],
      ["additions", -1],
      ["deletions", 1.5],
      ["changed_files", "9"],
      ["commits", "4"],
      ["files_truncated", "false"],
      ["profile_id", 5],
      ["profile_name", "x".repeat(121)],
      ["revision", 0],
      ["revision", "2"],
      ["fetched_at", -1],
      ["fetched_at", null],
    ];
    for (const [k, v] of bad) assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, [k]: v }), null, `${k}=${JSON.stringify(v)}`);
    assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, title: "x".repeat(240) })?.title.length, 240, "240 characters is the bound");
    assert.ok(T.parsePullRequestSnapshot({ ...GITHUB_R1, head_sha: null, commits: null, mergeable: null, mergeable_label: null, profile_id: null, profile_name: null }), "the nullable keys take null");
  });

  test("its lists hold their bounds and each item its shape: one bad item is no card", () => {
    const file = GITHUB_R1.files[0];
    const check = GITHUB_R1.checks[0];
    const review = GITHUB_R1.reviews[0];
    assert.ok(T.parsePullRequestSnapshot({ ...GITHUB_R1, files: Array(100).fill(file) }), "100 files");
    assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, files: Array(101).fill(file) }), null, "101 files");
    assert.ok(T.parsePullRequestSnapshot({ ...GITHUB_R1, checks: Array(60).fill(check) }), "60 checks");
    assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, checks: Array(61).fill(check) }), null, "61 checks");
    assert.ok(T.parsePullRequestSnapshot({ ...GITHUB_R1, reviews: Array(30).fill(review) }), "30 reviews");
    assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, reviews: Array(31).fill(review) }), null, "31 reviews");
    for (const f of [{ ...file, status: "copied" }, { ...file, path: "" }, { ...file, additions: -1 }, { ...file, deletions: "2" }, null, "a.rs"])
      assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, files: [f] }), null, `file ${JSON.stringify(f)}`);
    for (const c of [{ ...check, state: "success" }, { ...check, name: "" }, { ...check, url: "http://ci.example/1" }, { ...check, url: "javascript:x" }, { ...check, summary: 3 }])
      assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, checks: [c] }), null, `check ${JSON.stringify(c)}`);
    assert.ok(T.parsePullRequestSnapshot({ ...GITHUB_R1, checks: [{ ...check, url: "https://ci.other.example/run/1" }] }), "a check's link may be another host's, if https");
    for (const r of [{ ...review, verdict: "lgtm" }, { ...review, author: "" }, { ...review, at: "yesterday" }, { ...review, at: -5 }])
      assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, reviews: [r] }), null, `review ${JSON.stringify(r)}`);
    for (const k of ["files", "checks", "reviews"]) assert.equal(T.parsePullRequestSnapshot({ ...GITHUB_R1, [k]: {} }), null, `${k} not a list`);
  });

  test("anything that is not a snapshot's JSON is no card", () => {
    for (const raw of ["not json", "[]", "null", "{}", 7, null, undefined, [], new Uint8Array([0xff, 0xfe])]) assert.equal(T.parsePullRequestSnapshot(raw), null, String(raw));
  });

  test("text is drawn clean: control characters never reach the page", () => {
    const r = T.parsePullRequestSnapshot({ ...GITHUB_R1, title: "Ledger:\u0007 stream\nbatches", author: "dana\u0000" });
    assert.equal(r.title, "Ledger: stream batches");
    assert.equal(r.author, "dana");
  });

  test("the media type, a deliverable or pin carrying it, and the hub's own snapshots", () => {
    assert.ok(T.isPullRequestMediaType(PR_MIME));
    assert.ok(T.isPullRequestMediaType("Application/Vnd.Pill.Pull-Request+JSON; charset=utf-8"));
    assert.ok(!T.isPullRequestMediaType("application/json"));
    assert.ok(T.isPullRequestDeliverable({ media_type: PR_MIME }));
    assert.ok(!T.isPullRequestDeliverable(null));
    assert.ok(H.isHubSnapshotDeliverable({ media_type: PR_MIME }));
    assert.ok(H.isHubSnapshotDeliverable({ media_type: "application/vnd.pill.release+json" }));
    assert.ok(!H.isHubSnapshotDeliverable({ media_type: "application/pdf" }));
  });
});

describe("the card's words", () => {
  test("its number as each forge names it, its state, its diff and its commits", () => {
    assert.equal(T.prRef(GITHUB_R1), "#4182");
    assert.equal(T.prRef(GITLAB_DRAFT), "!57");
    assert.equal(T.prRef(FORGEJO_MERGED), "#88");
    assert.deepEqual(["open", "draft", "merged", "closed"].map(T.prStateLabel), ["Open", "Draft", "Merged", "Closed"]);
    assert.deepEqual(T.diffTokens(GITHUB_R1), ["+312", "\u221247", "9 files"]);
    assert.deepEqual(T.diffTokens({ additions: 12045, deletions: 1, changed_files: 1 }), ["+12,045", "\u22121", "1 file"]);
    assert.equal(T.commitsToken(4), "4 commits");
    assert.equal(T.commitsToken(1), "1 commit");
    assert.equal(T.commitsToken(null), "");
    assert.equal(T.shortSha(GITHUB_R1.head_sha), "8f3c2a1");
    assert.equal(T.openOnLabel(GITLAB_DRAFT), "Open on GitLab");
    assert.equal(T.prCardWord({ source: { kind: "provider", provider: "gitlab" } }), "Merge request");
    assert.equal(T.prCardWord({ name: nameOf(GITLAB_DRAFT) }), "Merge request");
    assert.equal(T.prCardWord({ name: nameOf(GITHUB_R1) }), "Pull request");
  });

  test("a side with no line says nothing, never +0 or \u22120; a diff none of which could be read is its files alone", () => {
    const unread = { additions: 0, deletions: 0, changed_files: 103, files: [], files_truncated: true };
    assert.equal(T.diffUnread(unread), true);
    assert.deepEqual(T.diffTokens(unread), ["103 files"]);
    assert.deepEqual(T.diffTokens({ ...unread, changed_files: 0 }), ["Diff truncated"], "nor how many files");
    // Read, whatever it says: a short list with counts, an empty diff, a rename that changes no line.
    assert.deepEqual(T.diffTokens({ ...unread, additions: 12 }), ["+12", "103 files"], "a pure addition");
    assert.deepEqual(T.diffTokens({ ...unread, deletions: 8 }), ["\u22128", "103 files"], "a pure deletion");
    assert.deepEqual(T.diffTokens({ ...unread, changed_files: 0, files_truncated: false }), ["0 files"]);
    assert.deepEqual(T.diffTokens({ ...unread, files: [{ path: "a", status: "renamed", additions: 0, deletions: 0 }] }), ["103 files"]);
    assert.deepEqual([T.addedToken(1204), T.addedToken(0), T.removedToken(14), T.removedToken(0)], ["+1,204", "", "\u221214", ""]);
    assert.equal(T.filesToken(unread), "103 files");
    assert.equal(T.filesToken({ ...unread, changed_files: 0 }), "Diff truncated");
    const before = { ...clone(GITLAB_DRAFT), additions: 0, deletions: 0, files: [], files_truncated: true };
    assert.deepEqual(T.prDeltas(before, GITLAB_DRAFT).find((d) => d.key === "diff").before, [`${GITLAB_DRAFT.changed_files} files`], "Compare's too");
    const parts = code("deliverables/pullRequest/prParts.tsx");
    assert.match(parts, /<Show when=\{addedToken\(props\.s\.additions\)\}>\s*<span data-hue="go">/);
    assert.match(parts, /<Show when=\{removedToken\(props\.s\.deletions\)\}>\s*<span data-hue="stop">/);
    assert.match(parts, /<Show when=\{!props\.s\.additions && !props\.s\.deletions\}>\s*<span class="fpr-2">\{filesToken\(props\.s\)\}<\/span>/, "its files alone");
    assert.match(code("deliverables/pullRequest/PullRequestCard.tsx"), /<Show when=\{fileWeight\(props\.f\) > 0\}>\s*<span class="fpr-file-b"/, "a file with no line changed has no bar");
  });

  test("mergeability is one token, a fault only where it will not merge", () => {
    assert.equal(T.mergeableToken(GITHUB_R1), "Clean");
    assert.equal(T.mergeableToken(GITHUB_R2), "Blocked");
    assert.equal(T.mergeableToken({ mergeable: true, mergeable_label: null }), "Mergeable");
    assert.equal(T.mergeableToken({ mergeable: false, mergeable_label: null }), "Not mergeable");
    assert.equal(T.mergeableToken({ mergeable: null, mergeable_label: null }), "Unknown");
    // Said only while it may still merge, and where the forge said how it stands: never Unknown.
    assert.ok(T.mergeableSaid(GITHUB_R1) && T.mergeableSaid(GITHUB_R2));
    for (const mergeable_label of ["Clean", "Blocked", "Conflicts", "Behind"]) assert.ok(T.mergeableSaid({ state: "open", mergeable: null, mergeable_label }), mergeable_label);
    assert.ok(!T.mergeableSaid(GITLAB_DRAFT) && !T.mergeableSaid({ state: "open", mergeable: null, mergeable_label: null }), "not known");
    for (const state of ["merged", "closed"]) assert.ok(!T.mergeableSaid({ state, mergeable: true, mergeable_label: "Clean" }), state);
    // Notable only for what stands in its way: what the capsule's gate says (pr-deliverable-visual.test.mjs).
    const at = (mergeable_label, mergeable = null, state = "open") => T.mergeableNotable({ state, mergeable, mergeable_label });
    assert.deepEqual([at("Blocked"), at("Conflicts"), at("Behind"), at(null, false)], [true, true, true, true]);
    assert.deepEqual([at("Clean"), at(null, true), at(null), at("Blocked", null, "merged"), at("Conflicts", null, "closed")], [false, false, false, false, false]);
    assert.ok(T.mergeableFault(GITHUB_R2) && !T.mergeableFault(GITHUB_R1) && !T.mergeableFault({ mergeable: null, mergeable_label: "Behind" }));
  });

  test("the checks' rollup: failures first, then what runs and waits; one word and its counts", () => {
    assert.deepEqual(T.checkRollup(GITHUB_R1.checks), { tone: "wait", word: "Running", tokens: ["1 running", "3 queued", "2 passed"], counts: { passed: 2, failed: 0, running: 1, queued: 3, skipped: 0, cancelled: 0 } });
    const r2 = T.checkRollup(GITHUB_R2.checks);
    assert.equal(r2.tone, "fault");
    assert.equal(r2.word, "Failing");
    assert.deepEqual(r2.tokens, ["1 failed", "1 running", "4 passed"]);
    assert.equal(T.checkRollup(FORGEJO_MERGED.checks).word, "Passing");
    assert.equal(T.checkRollup([{ state: "passed" }, { state: "skipped" }]).tone, "ok");
    assert.equal(T.checkRollup([]).word, "No checks");
  });

  test("reviews as tokens, approvals first", () => {
    assert.deepEqual(T.reviewTokens(GITHUB_R2.reviews), ["2 approved", "1 commented"]);
    assert.deepEqual(T.reviewTokens([]), []);
    assert.deepEqual(["approved", "changes_requested", "commented"].map(T.verdictLabel), ["Approved", "Changes requested", "Commented"]);
  });

  test("a refusal is said as the hub said it; one that never reached it says Not sent", () => {
    assert.equal(T.refusalWords("Pull request has new commits \u2014 refresh first"), "Pull request has new commits \u2014 refresh first");
    assert.equal(T.refusalWords("GitLab merges with squash or merge, not rebase"), "GitLab merges with squash or merge, not rebase");
    assert.equal(T.refusalWords(""), "Not sent");
    assert.equal(T.refusalWords(undefined), "Not sent");
  });
});

describe("Compare", () => {
  test("rev 1 against rev 2: State, Commit, Changes, Checks, Reviews, Merge, as the card names them; what moved marked", () => {
    const a = T.parsePullRequestSnapshot(GITHUB_R1);
    const b = T.parsePullRequestSnapshot(GITHUB_R2);
    const rows = T.prDeltas(a, b);
    assert.deepEqual(
      rows.map((r) => r.label),
      ["State", "Commit", "Changes", "Checks", "Reviews", "Merge"],
    );
    const by = Object.fromEntries(rows.map((r) => [r.key, r]));
    assert.deepEqual(by.state, { key: "state", label: "State", before: ["Open"], after: ["Open"], changed: false });
    assert.deepEqual(by.head, { key: "head", label: "Commit", before: ["8f3c2a1"], after: ["c41d07e"], changed: true });
    assert.deepEqual(by.diff.after, ["+344", "\u221252", "10 files"]);
    assert.ok(by.diff.changed);
    assert.deepEqual(by.checks.before, ["1 running", "3 queued", "2 passed"]);
    assert.deepEqual(by.checks.after, ["1 failed", "1 running", "4 passed"]);
    assert.deepEqual(by.reviews.before, ["1 commented"]);
    assert.deepEqual(by.reviews.after, ["2 approved", "1 commented"]);
    assert.deepEqual([by.mergeable.before, by.mergeable.after], [["Clean"], ["Blocked"]]);
    assert.ok(rows.filter((r) => r.key !== "state").every((r) => r.changed));
    // The same snapshot twice: nothing moved.
    assert.ok(T.prDeltas(a, a).every((r) => !r.changed));
    // None for a missing commit or list.
    const bare = T.parsePullRequestSnapshot({ ...GITLAB_DRAFT, head_sha: null, checks: [], reviews: [] });
    const d = Object.fromEntries(T.prDeltas(bare, bare).map((r) => [r.key, r]));
    assert.deepEqual([d.head.after, d.checks.after, d.reviews.after, d.mergeable.after], [["Unknown"], ["None"], ["None"], ["\u2014"]]);
    // Once merged, how it would merge is no longer a question: a dash, never Unknown.
    const gone = T.parsePullRequestSnapshot({ ...GITHUB_R2, state: "merged", mergeable: null, mergeable_label: null });
    assert.deepEqual(T.prDeltas(b, gone).find((r) => r.key === "mergeable"), { key: "mergeable", label: "Merge", before: ["Blocked"], after: ["\u2014"], changed: true });
  });

  test("Reviews moved where a reviewer or their verdict did, though every count is as it was; never for their order or time", () => {
    const of = (...l) => ({ ...GITHUB_R2, reviews: l.map(([author, verdict, at = null]) => ({ author, verdict, at })) });
    const moved = (b, a) => T.prDeltas(b, a).filter((d) => d.changed).map((d) => d.key);
    const was = of(["ana", "approved"], ["ben", "commented"]);
    assert.deepEqual(moved(was, of(["ana", "commented"], ["ben", "approved"])), ["reviews"], "two swap verdicts");
    assert.deepEqual(moved(was, of(["cy", "approved"], ["ben", "commented"])), ["reviews"], "one in another's place, with the same verdict");
    assert.deepEqual(moved(was, of(["ben", "commented"], ["ana", "approved"])), [], "the same, in another order");
    assert.deepEqual(moved(was, of(["ana", "approved", 5], ["ben", "commented", 9])), [], "the same, left again later");
    assert.deepEqual(moved(was, of(["ana", "approved"])), ["reviews"], "one went");
    assert.deepEqual(moved(of(["ana", "approved"]), was), ["reviews"], "one came");
    assert.deepEqual(moved(of(), of()), []);
    const names = (b, a) => T.reviewsMoved(b.reviews, a.reviews).map((r) => r.author);
    const both = of(["ben", "approved"], ["dee", "approved"], ["ana", "commented"]);
    assert.deepEqual([names(of(["ana", "approved"], ["ben", "commented"], ["dee", "approved"]), both), names(both, both)], [["ana", "ben"], []], "whoever stayed is not among them");
  });

  test("a tile for each field that moved, both sides in words to a reader, wired to Compare's stepper", () => {
    const c = code("deliverables/pullRequest/PrCompare.tsx");
    assert.match(c, /<section class="fpr-delta" data-kind="pull-request" aria-label="What changed">/);
    assert.match(c, /<ul class="fpr-moves">/);
    assert.match(c, /if \(props\.d\.key === "mergeable"\) return \[held\(\), merges\(\)\]\.filter\(Boolean\)\.join\(", "\);\s*if \(props\.d\.key === "reviews"\) return reviewWords\(props\.before, props\.after, props\.d\)\[props\.side\];\s*return props\.d\[props\.side\]\.join\(", "\);/, "each field's words");
    assert.match(c, /<span class="u-sr">\{words\(\)\}<\/span>\s*<span class="fpr-side-g" aria-hidden="true">/, "the drawing's words beside it");
    assert.match(c, /prDeltas\(props\.before, props\.after\)\.filter\(\(d\) => d\.changed\)/, "only what moved");
    const a = code("deliverables/pullRequest/PullRequestAdapter.tsx");
    assert.match(a, /prDeltas\(b, a\)\.filter\(\(d\) => d\.changed\)/);
    assert.match(a, /props\.onCompareChanges\?\.\(changes\)/);
    assert.match(a, /<Show when=\{earlier\(\) && prDeltas\(earlier\(\)!, snap\(\)\)\.some\(\(d\) => d\.changed\)\}>\s*<PullRequestCompare before=\{earlier\(\)!\} after=\{snap\(\)\} \/>/, "none where nothing moved");
  });
});

describe("the actions", () => {
  test("none once merged or closed; Merge never for a draft", () => {
    assert.ok(T.prActionsOpen({ state: "open" }) && T.prActionsOpen({ state: "draft" }));
    assert.ok(!T.prActionsOpen({ state: "merged" }) && !T.prActionsOpen({ state: "closed" }));
    assert.ok(T.prMergeable({ state: "open" }));
    assert.ok(!T.prMergeable({ state: "draft" }) && !T.prMergeable({ state: "merged" }) && !T.prMergeable({ state: "closed" }));
    const bar = code("deliverables/pullRequest/PullRequestCard.tsx");
    const fn = bar.slice(bar.indexOf("export function PrActionBar"));
    assert.match(fn, /<Show when=\{prActionsOpen\(s\(\)\)\}>/, "the bar is drawn only while it can be acted on");
    assert.match(fn, /class="u-btn fpr-merge-b"[\s\S]*?disabled=\{!!busy\(\) \|\| !prMergeable\(s\(\)\)\}/, "Merge is pressed for an open one alone");
  });

  test("the bar leads with what is recommended: an ask's own intent and never the other; the card's own, Merge once ready", () => {
    const [ready, blocked, draft] = [{ state: "open", mergeable: true, mergeable_label: "Clean", checks: [{ state: "passed" }] }, GITHUB_R2, GITLAB_DRAFT];
    for (const s of [ready, blocked, draft]) {
      assert.deepEqual(T.prControls(s, "merge", true), ["merge", "changes", "decline"], "a merge ask offers no Approve");
      assert.deepEqual(T.prControls(s, "approve", true), ["approve", "changes", "decline"], "a review ask offers no Merge");
    }
    assert.deepEqual(T.prControls(ready, "merge", false), ["merge", "changes"], "Decline only where No is still an answer");
    assert.deepEqual(T.prControls(ready, null, false), ["merge", "approve", "changes"]);
    assert.deepEqual(T.prControls(blocked, null, false), ["approve", "changes", "merge"]);
    assert.deepEqual(T.prControls(draft, null, false), ["approve", "changes"], "a draft is offered no Merge");
    assert.deepEqual(T.prControls({ ...ready, mergeable: null, mergeable_label: null }, null, false), ["approve", "changes", "merge"], "not said to be ready: not led with");
    assert.ok(T.prReady(ready) && T.prReady({ ...ready, mergeable_label: null }) && T.prReady({ ...ready, checks: [] }));
    assert.ok(!T.prReady(blocked) && !T.prReady({ ...ready, mergeable_label: "Behind" }) && !T.prReady({ ...ready, state: "draft" }));
    // A check that failed: not ready, though the forge does not require it and says Clean.
    const failing = { ...ready, checks: [{ state: "passed" }, { state: "failed" }] };
    assert.equal(T.prReady(failing), false);
    assert.deepEqual(T.prControls(failing, null, false), ["approve", "changes", "merge"]);
    // Checks still out, or one cancelled: Approve leads, though nothing stands in the way; every one passed or skipped, Merge.
    for (const states of [["running"], ["queued"], ["passed", "running"], ["passed", "queued"], ["passed", "cancelled"]]) {
      const waiting = { ...ready, checks: states.map((state) => ({ state })) };
      assert.equal(T.prReady(waiting), false, states.join());
      assert.deepEqual(T.prControls(waiting, null, false), ["approve", "changes", "merge"], states.join());
      assert.deepEqual(T.prControls(waiting, "merge", true), ["merge", "changes", "decline"], "an ask to merge still leads with it");
      assert.deepEqual(T.prControls(waiting, "approve", true), ["approve", "changes", "decline"]);
    }
    assert.deepEqual(T.prControls(GITHUB_R1, null, false), ["approve", "changes", "merge"], "the card that says Checks running");
    assert.deepEqual(T.prControls({ ...ready, checks: [{ state: "passed" }, { state: "skipped" }] }, null, false), ["merge", "approve", "changes"]);
    assert.equal(T.prReady({ ...ready, mergeable: false }), false, "the forge says it does not merge, whatever its label");
    assert.deepEqual(T.prControls({ ...ready, mergeable: false }, null, false), ["approve", "changes", "merge"]);
    // An ask that says neither leads with Approve, however ready it is.
    for (const s of [ready, blocked, failing]) assert.deepEqual(T.prControls(s, "unknown", true), ["approve", "changes", "merge", "decline"]);
    assert.deepEqual(T.prControls(draft, "unknown", true), ["approve", "changes", "decline"]);
  });

  test("what an ask recommends: what its yes records, else its action where that says it whole; never guessed", () => {
    const of = (action, outwardKind = "", approveLabel = "Merge") => Q.prIntent({ action, approveLabel, outwardKind });
    assert.equal(of("Anything", "pr_merge"), "merge");
    assert.equal(of("Merge pull request", "pr_approve"), "approve", "what its yes records wins over its words");
    assert.equal(of("Merge pull request", "pr_request_changes"), "unknown");
    for (const a of [
      ...["Merge pull request", "Merge pull request?", "Merge merge request", "Merge merge request !57", "Merge PR", "Merge MR?", "Merge this pull request", "Merge PR #4182"],
      ...["Merge acme/atlas #4182", "merge acme/atlas#4182?", "Merge platform/infra/deploy-tools !57", "Merge #4182", "Merge !57"],
      ...["Squash and merge", "Squash & merge", "Rebase and merge", "Rebase & merge", "Squash and merge acme/atlas #4182"],
    ]) assert.equal(of(a), "merge", a);
    for (const a of ["Approve pull request", "Review pull request", "Review merge request !57"]) assert.equal(of(a), "approve", a);
    // Its Merge is one press, so nothing looser is one: another branch's merge, a name, another action; nor its button's word (`Merge`, on every one here).
    for (const a of [
      ...["Rebase onto main", "Merge main into feat/x", "Merge feat/x", "Merge conflicts fixed, review again", "Merge pull request conflicts into main", "Squash commits", "Squash", "Merge", "Rebase"],
      ...["Merge request !57", "Merge requests", "Update pull request?", "Close pull request?", "Unblock the merge queue", "Ship it", ""],
    ]) assert.equal(of(a), "unknown", a);
    assert.match(code("asks/PreflightApprovalPart.tsx"), /intent=\{prIntent\(x\(\)\)\}/);
    assert.match(code("deliverables/pullRequest/PullRequestAdapter.tsx"), /<PrActionBar snapshot=\{snap\(\)\} act=\{act\} \/>/, "the card's own bar names none");
  });

  test("GitLab merges with squash or merge, never rebase; the others offer all three", () => {
    assert.deepEqual(T.mergeMethods("gitlab"), ["squash", "merge"]);
    assert.deepEqual(T.mergeMethods("github"), ["squash", "merge", "rebase"]);
    assert.deepEqual(T.mergeMethods("forgejo"), ["squash", "merge", "rebase"]);
    const all = ["squash", "merge", "rebase"];
    assert.deepEqual(all.map(T.mergeMethodLabel), ["Squash", "Merge commit", "Rebase"]);
    assert.deepEqual(all.map(T.mergeActionLabel), ["Squash & merge", "Merge commit", "Rebase & merge"], "the button says what it does: no two controls say Merge");
    assert.deepEqual(all.map(T.mergeConfirmLabel), ["Confirm squash & merge", "Confirm merge commit", "Confirm rebase & merge"]);
    assert.match(code("deliverables/pullRequest/PullRequestCard.tsx"), /const methods = \(\) => mergeMethods\(s\(\)\.forge\);/);
  });

  test("Merge is confirmed in place on the pull request's own card, sent at once from an ask to merge; any change takes the first press back", () => {
    const s = T.parsePullRequestSnapshot(GITHUB_R2);
    const key = T.mergeArmKey(s, "squash");
    assert.equal(T.mergeArmKey({ ...s }, "squash"), key, "the same card, the same press");
    assert.notEqual(T.mergeArmKey(s, "rebase"), key, "another method");
    assert.notEqual(T.mergeArmKey({ ...s, head_sha: "0f1e2d3" }, "squash"), key, "a new commit");
    assert.notEqual(T.mergeArmKey({ ...s, revision: s.revision + 1 }, "squash"), key, "a new snapshot");
    assert.notEqual(T.mergeArmKey({ ...s, fetched_at: s.fetched_at + 1 }, "squash"), key, "read again");
    assert.notEqual(T.mergeArmKey({ ...s, state: "draft" }, "squash"), key, "another state");
    const bar = code("deliverables/pullRequest/PullRequestCard.tsx");
    assert.match(bar, /const confirming = \(\) => armed\(\) !== "" && armed\(\) === armKey\(\) && prMergeable\(s\(\)\);/);
    assert.match(bar, /if \(props\.direct\) return void run\(e, "merge"\);/);
    // A double tap: neither Confirm nor Cancel takes a press that came with the first.
    assert.match(bar, /const ARM_MS = 500;/);
    assert.match(bar, /const tooSoon = \(e: Event\) => e\.timeStamp - armedAt < ARM_MS;/);
    assert.match(bar, /onClick=\{\(e\) => void \(tooSoon\(e\) \|\| run\(e, "merge"\)\)\}/);
    assert.match(bar, /onClick=\{\(e\) => void \(tooSoon\(e\) \|\| disarm\(\)\)\}/);
    // Confirmed unless a place says otherwise: the deliverable's bar says nothing, an ask to merge says `direct`.
    assert.match(code("deliverables/pullRequest/PullRequestAdapter.tsx"), /<PrActionBar snapshot=\{snap\(\)\} act=\{act\} \/>/);
    assert.match(code("asks/PrPreflightActions.tsx"), /<PrActionBar snapshot=\{s\(\)\} act=\{act\} direct=\{props\.intent === "merge"\} intent=\{props\.intent\} beforeSend=/);
  });

  test("every action (Approve, Request changes, Merge) names the head it was read at; the hub's words are shown verbatim", () => {
    const a = code("deliverables/pullRequest/PullRequestAdapter.tsx");
    assert.match(a, /const head = shown\(\)\?\.head_sha;/);
    assert.ok(!/a\.action === "merge" \?/.test(a), "never for a merge alone");
    assert.match(a, /actOnPr\(\{ deliverable: id\(\), \.\.\.a, \.\.\.\(head \? \{ head_sha: head \} : \{\}\) \}\)/);
    assert.match(a, /if \(!a\.ok\) return refusalWords\(a\.reason\);/);
    const inbox = code("asks/PrPreflightActions.tsx");
    assert.match(inbox, /const head = shown\?\.head_sha;/);
    assert.ok(!/a\.action === "merge" \?/.test(inbox), "never for a merge alone");
    assert.match(
      inbox,
      /actOnPr\(\{ ask, part, deliverable, \.\.\.a, \.\.\.\(head \? \{ head_sha: head \} : \{\}\), \.\.\.expectRev\(ask, part\) \}\)/,
      "the ask, its part, the pull request drawn (always named) and the revision drawn",
    );
  });

  test("what goes before an action is worked out from the answer the hub settles it with: a yes only where the part's yes records it", () => {
    // As `git_forge.rs` `settlement` answers, kind for kind.
    const kind = (action, outwardKind) => Q.prAnswer(action, outwardKind).kind;
    assert.deepEqual(["pr_approve", "pr_merge", ""].map((k) => kind("approve", k)), ["yes", "text", "text"], "a review is no go-ahead to merge");
    assert.deepEqual(["pr_merge", "", "pr_approve"].map((k) => kind("merge", k)), ["yes", "yes", "text"]);
    assert.deepEqual(["pr_merge", "pr_approve", ""].map((k) => kind("request_changes", k)), ["text", "text", "text"]);
    assert.deepEqual(Q.prAnswer("request_changes", "pr_merge", " Fix the tests\n"), { kind: "text", text: "Changes requested: Fix the tests" });
    assert.match(code("asks/PrPreflightActions.tsx"), /const value = prAnswer\(a\.action, readPreflight\(props\.part\.spec\)\.outwardKind, a\.comment\);\s*const first = await props\.ensureActive\?\.\(value\);/);
  });

  test("an action the forge took on an ask it did not settle says so: what was done where, the ask still open", () => {
    assert.equal(T.prDoneWord("approve", "GitHub", false), "Approved on GitHub \u2014 ask still open");
    assert.equal(T.prDoneWord("merge", "GitLab", false), "Merged on GitLab \u2014 ask still open");
    assert.equal(T.prDoneWord("request_changes", "Forgejo", false), "Changes requested on Forgejo \u2014 ask still open");
    for (const settled of [true, undefined, null]) assert.equal(T.prDoneWord("merge", "GitHub", settled), "Merged", String(settled));
    assert.deepEqual(T.PR_DONE, { approve: "Approved", request_changes: "Changes requested", merge: "Merged" });
    const inbox = code("asks/PrPreflightActions.tsx");
    assert.match(inbox, /if \(!said && r\.ok && r\.output\?\.settled === false\) \{\s*const done = prDoneWord\(a\.action, shown\?\.forge_name \?\? "the forge", false\);\s*setLeft\(done\);\s*return \{ done \};/);
    assert.match(inbox, /<div class="fpp-wait">\s*<Show when=\{left\(\)\}>\s*<PrDone text=\{left\(\)\} \/>/, "still said once the merged pull request takes the bar off the page");
    const bar = code("deliverables/pullRequest/PullRequestCard.tsx");
    assert.match(bar, /if \(typeof said === "string" && said\) return void setWhy\(said\);\s*setDone\(typeof said === "string" \? prDone\(action\) : said\.done\);/);
    assert.match(code("deliverables/pullRequest/PullRequestAdapter.tsx"), /Promise<Answer<PrActionOutput>>/, "the action's own answer, its `settled` read");
  });

  test("the merge method's radiogroup: one Tab stop, the arrows (right to left aware), Home and End move it; GitLab skips Rebase", () => {
    const all = ["squash", "merge", "rebase"];
    assert.equal(T.nextMergeMethod(all, "squash", "ArrowRight"), "merge");
    assert.equal(T.nextMergeMethod(all, "squash", "ArrowDown"), "merge");
    assert.equal(T.nextMergeMethod(all, "squash", "ArrowLeft"), "rebase", "round at the start");
    assert.equal(T.nextMergeMethod(all, "rebase", "ArrowRight"), "squash", "round at the end");
    assert.equal(T.nextMergeMethod(all, "merge", "ArrowUp"), "squash");
    assert.equal(T.nextMergeMethod(all, "merge", "Home"), "squash");
    assert.equal(T.nextMergeMethod(all, "squash", "End"), "rebase");
    assert.equal(T.nextMergeMethod(all, "squash", "ArrowRight", true), "rebase", "right to left: Right goes back");
    assert.equal(T.nextMergeMethod(all, "squash", "ArrowLeft", true), "merge", "right to left: Left goes on");
    assert.equal(T.nextMergeMethod(all, "squash", "ArrowDown", true), "merge", "Down is on either way");
    assert.equal(T.nextMergeMethod(all, "squash", "Enter"), null);
    assert.equal(T.nextMergeMethod(all, "squash", "a"), null);
    const gitlab = T.mergeMethods("gitlab");
    assert.equal(T.nextMergeMethod(gitlab, "merge", "ArrowRight"), "squash", "never Rebase on GitLab");
    assert.equal(T.nextMergeMethod(gitlab, "squash", "End"), "merge");
    const c = code("deliverables/pullRequest/PullRequestCard.tsx");
    assert.match(c, /<div class="fpr-seg" id=\{segId\} role="radiogroup" aria-label="Merge method" onKeyDown=\{roam\}>/);
    assert.match(c, /aria-checked=\{method\(\) === m \? "true" : "false"\}\s*tabindex=\{method\(\) === m \? 0 : -1\}/, "only the checked one is a Tab stop");
    assert.match(c, /nextMergeMethod\(methods\(\), method\(\), e\.key, getComputedStyle\(group\)\.direction === "rtl"\)/);
    assert.match(c, /e\.preventDefault\(\);\s*setPicked\(next\);\s*group\.querySelector<HTMLButtonElement>\(`\.fpr-seg-b\[data-method="\$\{next\}"\]`\)\?\.focus\(\);/, "the choice and the focus move together");
  });

  test("the commands are the hub's, through Settings > Integrations' own wrappers", () => {
    const api = code("settings/integrations/api.ts");
    assert.match(api, /export const prRefresh = \(a: \{ deliverable: string \} \| \{ ask: string; part: string \}\) => call<PrRefreshOutput>\("integration\.pr_refresh", \{ \.\.\.a \}\);/);
    assert.match(api, /export const prAction = \(a: PrActionArgs\) => call<PrActionOutput>\("integration\.pr_action", \{ \.\.\.a \}\);/);
    assert.match(code("deliverables/pullRequest/PullRequestAdapter.tsx"), /import\("\.\.\/\.\.\/settings\/integrations\/api"\)/);
  });

  test("offered on a hub whose welcome said it takes them and offers the card, and on no other", () => {
    const both = { features: ["app_version", "integration_pr_card", "feat:git_forges_pr_card"] };
    assert.equal(G.hubSupportsPrCardActionsIn(both), true);
    const neither = [{ features: [] }, { features: ["app_version", "threads_page_scopes"] }, { features: ["app_version", "integration_pr_card"] }];
    for (const line of [null, undefined, {}, ...neither, { features: ["feat:git_forges_pr_card"] }]) assert.equal(G.hubSupportsPrCardActionsIn(line), false, JSON.stringify(line));
    assert.deepEqual([null, {}, { features: [] }].map((line) => G.hubFeaturesSaidIn(line)), [false, false, true], "an older hub has said none; one not welcomed has said nothing");
    // The card is hidden only by a hub that has said what it offers, and not this: until then its place waits.
    for (const line of neither) assert.equal(G.prCardHiddenIn(line), true, JSON.stringify(line));
    for (const line of [null, undefined, {}, both, { features: ["feat:git_forges_pr_card"] }]) assert.equal(G.prCardHiddenIn(line), false, JSON.stringify(line));
    globalThis.__prFeatureLine = null;
    assert.equal(G.hubSupportsPrCardActions(), false);
    globalThis.__prFeatureLine = both;
    assert.equal(G.hubSupportsPrCardActions(), true, "read from the line now");
    assert.equal(G.prCardHidden(), false);
    globalThis.__prFeatureLine = neither[2];
    assert.deepEqual([G.hubSupportsPrCardActions(), G.prCardHidden()], [false, true], "a Stable hub that knows the commands offers no card");
    delete globalThis.__prFeatureLine;
    // Every place that sends either command is behind it, and no other file sends one.
    const a = code("deliverables/pullRequest/PullRequestAdapter.tsx");
    assert.match(a, /onRefresh=\{atHead\(\) && hubSupportsPrCardActions\(\) \? refresh : undefined\}/);
    assert.match(a, /!props\.deliverable\.archived && hubSupportsPrCardActions\(\)\}>\s*<PrActionBar /);
    const part = code("asks/PreflightApprovalPart.tsx");
    assert.match(part, /const prActs = \(\) => !!prPin\(\) && hubSupportsPrCardActions\(\);/);
    assert.match(part, /\(!!prPin\(\) && !hubFeaturesSaid\(\)\)/, "no button of its own before the hub is welcomed");
    // Every place that draws the card is behind the part's own gate.
    assert.match(a, /Component: PullRequestGate,/);
    assert.match(a, /<Show when=\{!prCardHidden\(\)\} fallback=\{<FallbackCard \{\.\.\.props\} \/>\}>\s*<Show when=\{hubFeaturesSaid\(\)\} fallback=\{<PrWait \/>\}>\s*<PullRequestView /);
    assert.match(part, /prCardHidden\(\) \? null : prPinOf\(/);
    assert.match(code("thread/DeliverableCard.tsx"), /const pr = \(\) => isPullRequestDeliverable\(props\.deliverable\) && !prCardHidden\(\);/);
    assert.match(code("asks/NoticeView.tsx"), /when=\{!isPullRequestDeliverable\(p\(\)\) \|\| prCardHidden\(\)\}/);
    const senders = readdirSync(SRC, { recursive: true })
      .filter((f) => /\.tsx?$/.test(f) && /\b(actOnPr|refreshPr|prAction|prRefresh)\(/.test(code(f)))
      .map((f) => f.replaceAll("\\", "/"))
      .sort();
    assert.deepEqual(senders, ["asks/PrPreflightActions.tsx", "deliverables/pullRequest/PullRequestAdapter.tsx"]);
    const drawers = readdirSync(SRC, { recursive: true }).filter((f) => /\.tsx$/.test(f) && /<PrPreflightActions\b/.test(code(f)));
    assert.deepEqual(drawers, ["asks/PreflightApprovalPart.tsx"], "Inbox's actions drawn in one gated place");
  });

  test("Request changes opens one borderless composer, its own Cancel and Request changes inside it", () => {
    const c = code("deliverables/pullRequest/PullRequestCard.tsx");
    assert.match(c, /<div class="fpr-compose" role="group" aria-label="Request changes" onKeyDown=\{onEscape\(leaveCompose\)\}>\s*<textarea[\s\S]*?class="fpr-ta"[\s\S]*?spellcheck="true"[\s\S]*?\/>\s*<div class="fpr-compose-acts">[\s\S]*?Cancel[\s\S]*?Request changes/);
    assert.match(c, /disabled=\{!!busy\(\) \|\| !comment\(\)\.trim\(\)\}/, "never sent empty");
  });
});

describe("the store of the newest snapshot", () => {
  test("a later revision, or the same one fetched later, wins; an earlier one never does", () => {
    const a = T.parsePullRequestSnapshot(GITHUB_R1);
    const b = T.parsePullRequestSnapshot(GITHUB_R2);
    assert.ok(S.newerSnapshot(null, a));
    assert.ok(S.newerSnapshot(a, b) && !S.newerSnapshot(b, a));
    assert.ok(S.newerSnapshot(a, { ...a, fetched_at: a.fetched_at + 1 }));
    S.notePrSnapshot("del_x", b);
    S.notePrSnapshot("del_x", a);
    assert.equal(S.prSnapshotOf("del_x").revision, 2);
    assert.equal(S.newestOf("del_x", a).revision, 2, "the head's place shows the newest");
    assert.equal(S.newestOf("del_y", a).revision, 1);
  });
});

describe("Inbox: a pull request's pre-flight", () => {
  const pin = { deliverable: "del_01MAF00000000000000000000P", title: nameOf(GITHUB_R2), revision: "", mediaType: PR_MIME };
  const forgeRow = (provider = "github", media_type = PR_MIME) => ({ media_type, source: { kind: "provider", provider, external_id: "github.com/acme/atlas#4182" } });
  const artifactRow = { media_type: PR_MIME, source: { kind: "artifact", attachment: "att_01MAF000000000000000000ATT" } };
  const rowsOf = (by) => (id) => by[id];

  test("a deliverable's own row is a forge's pull request card: the media type and a GitHub, GitLab or Forgejo provider", () => {
    for (const f of ["github", "gitlab", "forgejo"]) assert.ok(T.isForgePullRequestRow(forgeRow(f)), f);
    assert.ok(T.isForgePullRequestRow(forgeRow("github", `${PR_MIME}; charset=utf-8`)), "parameters aside");
    assert.ok(T.isForgePullRequestRow(forgeRow("github", "Application/Vnd.Pill.Pull-Request+JSON")), "case aside");
    assert.ok(!T.isForgePullRequestRow(artifactRow), "a file kept under the media type");
    assert.ok(!T.isForgePullRequestRow({ media_type: PR_MIME, source: { kind: "node", node: "nod_1", path: "/pr.json" } }), "a machine's file");
    assert.ok(!T.isForgePullRequestRow(forgeRow("bitbucket")), "a forge it does not know");
    assert.ok(!T.isForgePullRequestRow(forgeRow("google_docs")), "another provider");
    assert.ok(!T.isForgePullRequestRow(forgeRow("github", "application/json")), "another media type");
    assert.ok(!T.isForgePullRequestRow({ media_type: PR_MIME }), "no source");
    assert.ok(!T.isForgePullRequestRow(null) && !T.isForgePullRequestRow(undefined));
  });

  test("its pin is the first whose own row is a forge's card (declared ones asked first); none for any other part", () => {
    const real = { ...pin, deliverable: "del_01MAF0000000000000000REAL1", mediaType: "" };
    const fake = { ...pin, deliverable: "del_01MAF0000000000000000FAKE1" };
    const pdf = { ...pin, deliverable: "del_01MAF00000000000000000PDF1", mediaType: "application/pdf" };
    const rows = rowsOf({ [pin.deliverable]: forgeRow(), [real.deliverable]: forgeRow("gitlab"), [fake.deliverable]: artifactRow, [pdf.deliverable]: { media_type: "application/pdf", source: { kind: "artifact", attachment: "att_x" } } });
    assert.deepEqual(Q.prPinOf({ category: "pull_request", deliverables: [pdf, pin] }, rows), pin);
    assert.equal(Q.prPinOf({ category: "deploy", deliverables: [pin] }, rows), null, "a part of another category reads no row");
    assert.equal(Q.prPinOf({ category: "pull_request", deliverables: [] }, rows), null);
    assert.equal(Q.prPinOf({ category: "pull_request", deliverables: [pdf] }, rows), null);
    // A spoofed pin: a file of the thread's that declares the pull request's media type is never acted on.
    assert.equal(Q.prPinOf({ category: "pull_request", deliverables: [fake] }, rows), null, "an Artifact declared as a pull request");
    assert.deepEqual(Q.prPinOf({ category: "pull_request", deliverables: [fake, real] }, rows), real, "the forge's card, not the spoof shown first");
    // A pin that declares no media type, to a forge's card: its card and actions all the same.
    assert.deepEqual(Q.prPinOf({ category: "pull_request", deliverables: [real] }, rows), real, "an untyped pin");
    assert.deepEqual(Q.prPinOf({ category: "pull_request", deliverables: [real, pin] }, rows), pin, "a declared one asked first");
    // While a row is read: nothing yet (neither the pull request's actions nor the part's own).
    assert.equal(Q.prPinOf({ category: "pull_request", deliverables: [pin] }, () => undefined), "wait");
    assert.equal(Q.prPinOf({ category: "pull_request", deliverables: [fake, real] }, rowsOf({ [fake.deliverable]: artifactRow })), "wait", "the next pin still read");
    assert.equal(Q.prPinOf({ category: "pull_request", deliverables: [pin] }, () => null), null, "no row read: no pull request");
    // As the part reads its spec, typed and untyped.
    const spec = (d) => P.readPreflight({ kind: "preflight_approval", category: "pull_request", integration_id: "github", action: "Merge pull request", target: "acme/atlas #4182", undo: "Revert", deliverables: [d] });
    assert.equal(Q.prPinOf(spec({ deliverable: pin.deliverable, title: pin.title, media_type: PR_MIME }), rows)?.deliverable, pin.deliverable);
    assert.equal(Q.prPinOf(spec({ deliverable: real.deliverable, title: pin.title }), rows)?.deliverable, real.deliverable, "untyped");
    assert.equal(Q.prPinOf(spec({ deliverable: fake.deliverable, title: pin.title, media_type: PR_MIME }), rows), null, "spoofed");
  });

  test("what its card says is not said again over it; whatever else the asker says always is", () => {
    const s = T.parsePullRequestSnapshot(GITHUB_R2);
    const f = (label, value, tone = "normal") => Q.prFactSaid(s, { label, value, tone });
    for (const [label, value] of [
      ["Into", "main from feat/settlement-stream"],
      ["Into", "main"],
      ["Base branch", "main"],
      ["From", "feat/settlement-stream"],
      ["Branch", "feat/settlement-stream \u2192 main"],
      ["Repository", "acme/atlas"],
      ["Pull request", "acme/atlas #4182"],
      ["Head commit", "c41d07e"],
    ])
      assert.ok(f(label, value), `${label}: ${value}`);
    // A claim that is not the forge's, to the letter, is always drawn: another base, the branches the wrong way round.
    for (const [label, value] of [
      ["Into", "production from feat/settlement-stream"],
      ["Into", "feat/settlement-stream"],
      ["From", "main"],
      ["Into", "Main"],
      ["Branch", "main \u2192 feat/settlement-stream"],
      ["Repository", "acme/atlas-fork"],
      ["Pull request", "#4183"],
      ["Head commit", "8f3c2a1"],
      ["Release", "main"],
      ["Release", "2027.01 train"],
    ])
      assert.ok(!f(label, value), `${label}: ${value}`);
    assert.ok(!f("Into", "main", "emphasis") && !f("Into", "main", "fault"), "a fact the asker marked");
    assert.ok(!Q.prFactSaid({ ...s, head_sha: null }, { label: "Commit", value: "", tone: "normal" }));
    for (const t of ["acme/atlas #4182", "acme/atlas#4182", "#4182", " acme/atlas "]) assert.ok(Q.prTargetSaid(s, t), t);
    for (const t of ["acme/atlas #4183", "acme/other #4182", "Ledger", ""]) assert.ok(!Q.prTargetSaid(s, t), t);
    assert.ok(Q.prTargetSaid(GITLAB_DRAFT, "platform/infra/deploy-tools !57") && !Q.prTargetSaid(GITLAB_DRAFT, "platform/infra/deploy-tools #57"));
    const part = code("asks/PreflightApprovalPart.tsx");
    assert.match(part, /const prShown = \(\) => prSnapshotOf\(prPin\(\)\?\.deliverable\);/, "against the forge's own snapshot, once read");
    assert.match(part, /return !s \|\| \(!!x\(\)\.target && !prTargetSaid\(s, x\(\)\.target\)\);/);
    assert.match(part, /out\.push\(\.\.\.\(s \? p\.facts\.filter\(\(f\) => !prFactSaid\(s, f\)\) : p\.facts\)\);/);
  });

  test("the part reads each pin by its deliverable's own row, and waits for it", () => {
    const part = code("asks/PreflightApprovalPart.tsx");
    assert.match(part, /import \{ pinRowOf \} from "\.\.\/deliverables\/pullRequest\/prRows";/);
    assert.match(part, /const prRead = createMemo\(\(\) => \(prCardHidden\(\) \? null : prPinOf\(x\(\), pinRowOf\)\)\);/);
    assert.match(part, /return r === "wait" \? null : r;/);
    assert.match(part, /<Show when=\{props\.live && !prWait\(\)\}>/, "no Approve of its own while a row is read");
    const rows = code("deliverables/pullRequest/prRows.ts");
    assert.match(rows, /getDeliverable\(id\)/, "the hub's own row");
    assert.match(rows, /media_type: r\.media_type, source:/);
  });

  test("a pin's row the line never answered stays unread and is asked for again on the next line; only the hub's refusal is none", async (t) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const line = { n: 1, asked: [], answer: () => Promise.reject(new Error("offline")) };
    globalThis.__prRowsLine = line;
    const R = await load("deliverables/pullRequest/prRows", {
      "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => (x = n)]; }, untrack = (f) => f();",
      "../../sync": 'const link = () => globalThis.__prRowsLine.n, lineDown = (e) => ["offline", "the line dropped"].includes(e.message);',
      "../hubBridge": "const getDeliverable = (id) => (globalThis.__prRowsLine.asked.push(id), globalThis.__prRowsLine.answer(id));",
    });
    const settle = async () => {
      for (let i = 0; i < 10; i++) await Promise.resolve();
    };
    // Down: asked once, unread however long, then read on the next line.
    assert.equal(R.pinRowOf("a"), undefined);
    await settle();
    t.mock.timers.tick(60_000);
    await settle();
    assert.deepEqual(line.asked, ["a"]);
    line.answer = () => Promise.resolve({ deliverable: { media_type: PR_MIME, source: { kind: "provider", provider: "github" } } });
    line.n = 2;
    assert.equal(R.pinRowOf("a"), undefined);
    await settle();
    assert.deepEqual(R.pinRowOf("a"), { media_type: PR_MIME, source: { kind: "provider", provider: "github" } });
    assert.deepEqual(line.asked, ["a", "a"], "and never again");
    // Dropped with the next line open already: asked of that one at once.
    const late = line.answer;
    line.answer = () => ((line.answer = late), (line.n = 3), Promise.reject(new Error("the line dropped")));
    assert.equal(R.pinRowOf("b"), undefined);
    await settle();
    assert.ok(R.pinRowOf("b"));
    // The hub's own refusal: asked a few times, then none.
    line.answer = () => Promise.reject(new Error("no such deliverable"));
    assert.equal(R.pinRowOf("c"), undefined);
    for (const ms of [0, 1500, 3000, 6000]) {
      assert.equal(R.pinRowOf("c"), undefined);
      t.mock.timers.tick(ms);
      await settle();
    }
    assert.equal(R.pinRowOf("c"), null);
    assert.equal(line.asked.filter((id) => id === "c").length, 4);
    delete globalThis.__prRowsLine;
  });

  test("its settled chip says how it settled: Approved, Merged, Changes requested, Declined", () => {
    const part = (answer) => ({ answer });
    const pr = { category: "pull_request", approveLabel: "Merge" };
    assert.deepEqual(P.preflightDone(part({ value: { kind: "yes" }, through: "pr_approve" }), pr), { word: "Approved", no: false });
    assert.deepEqual(P.preflightDone(part({ value: { kind: "yes" }, through: "pr_merge", note: "Merged via squash" }), pr), { word: "Merged", no: false });
    assert.deepEqual(P.preflightDone(part({ value: { kind: "text", text: "Changes requested: split the migration" }, through: "pr_request_changes" }), pr), { word: "Changes requested", no: true });
    assert.deepEqual(P.preflightDone(part({ value: { kind: "no" }, through: "web" }), pr), { word: "Declined", no: true });
    assert.equal(Q.prSettled({}), null);
    assert.deepEqual(Q.PR_THROUGH, { approve: "pr_approve", merge: "pr_merge", request_changes: "pr_request_changes" });
  });

  test("backward compatible: every other part, and a pull request part answered on the web, reads as before", () => {
    assert.deepEqual(P.preflightDone({ answer: { value: { kind: "no" } } }, { category: "finance" }), { word: "Declined", no: true });
    assert.deepEqual(P.preflightDone({ answer: { value: { kind: "yes" } } }, { category: "signature" }), { word: "Approved to sign", no: false });
    assert.deepEqual(P.preflightDone({ answer: { value: { kind: "yes" }, through: "pr_merge" } }, { category: "deploy" }), { word: "Approved", no: false }, "a through is read on a pull request part alone");
    assert.deepEqual(P.preflightDone({ answer: { value: { kind: "yes" }, through: "web" } }, { category: "pull_request" }), { word: "Approved", no: false });
    const part = code("asks/PreflightApprovalPart.tsx");
    assert.match(part, /<Show\s+when=\{!prActs\(\)\}\s+fallback=\{<PrPreflightActions /, "the part's own Approve and Decline unless a pull request is pinned, on a hub that takes its actions");
    assert.match(part, /<For each=\{pinned\(\)\}>/);
  });

  test("its actions settle the ask as the member, its Decline is the ask's own No", () => {
    const c = code("asks/PrPreflightActions.tsx");
    assert.match(c, /answering\(\[ask\], \{ answer: sent\.then\(\(r\) => \(\{ ok: r\.ok \}\)\) \}\)/);
    assert.match(c, /if \(r\.ok\) release\(ask, part\);/);
    assert.match(c, /isRewrittenRefusal\(r\.reason\)/);
    assert.match(code("asks/PreflightApprovalPart.tsx"), /const first = await props\.ensureActive\?\.\(\{ kind: "no" \}\);\s*if \(first\) return first;\s*const going = answerOnce\(ask, part, \{ kind: "no" \}\);/);
    assert.match(c, /<PrLiveCard deliverable=\{props\.pin\.deliverable\} rev=\{null\}/, "the pull request live, at its head");
  });
});

describe("the wiring", () => {
  test("registered after the release adapter (asked first); views, annotates whole, compares, never edits", () => {
    const boot = code("deliverables/boot.ts");
    assert.match(boot, /registerDeliverableAdapters\(releaseAdapter\);\s*registerDeliverableAdapters\(pullRequestAdapter\);/);
    const a = code("deliverables/pullRequest/PullRequestAdapter.tsx");
    assert.match(a, /capabilities: \(\) => \(\{ view: true, annotate: true, edit: false, search: false, outline: false, compare: !prCardHidden\(\), selectors: \["whole"\] \}\)/);
    assert.match(a, /canHandle: \(mime\) => isPullRequestMediaType\(mime\)/);
    assert.match(a, /kind: "html"/, "never faded at a crop's foot");
    assert.match(a, /useBytes\(url, PR_MOST\)/);
  });

  test("its held bytes keep their type (HELD_SAFE)", () => {
    assert.equal(F.heldType(PR_MIME), PR_MIME);
    assert.equal(F.heldType("", { type: PR_MIME }), PR_MIME);
  });

  test("the surface and the view read it as the hub's own snapshot: no provider bar, no Download, Upload or drag out", () => {
    for (const rel of ["deliverables/DeliverableView.tsx", "deliverables/DeliverableSurface.tsx"]) assert.match(code(rel), /import \{ isHubSnapshotDeliverable as isReleaseDeliverable \} from "\.\/hubSnapshot";/, rel);
  });

  test("a thread's card is live for it, its head says what it is, never the release's word", () => {
    const card = code("thread/DeliverableCard.tsx");
    assert.match(card, /const pr = \(\) => isPullRequestDeliverable\(props\.deliverable\) && !prCardHidden\(\);\s*const release = \(\) => isReleaseDeliverable\(props\.deliverable\) \|\| pr\(\);/);
    assert.match(card, /data-release=\{release\(\) && !pr\(\) \? "true" : undefined\}\s*data-pr=\{pr\(\) \? "true" : undefined\}/);
    assert.match(card, /<Show when=\{!pr\(\)\} fallback=\{<span class="dlc-name">\{prCardWord\(props\.deliverable\)\}<\/span>\}>/);
    assert.match(card, /aria-label=\{pr\(\) \? prCardWord\(props\.deliverable\) : undefined\}/, "its name to a reader, drawn or not");
    assert.match(code("deliverables/pullRequest/PrLiveCard.tsx"), /<article [^>]*aria-label=\{props\.word\}/);
    assert.match(card, /aria-label=\{pr\(\) \? actionSaid\(\) : undefined\}/, "its one control an icon with its name");
    assert.match(card, /<Show when=\{pr\(\)\} fallback=\{actionSaid\(\)\}>\s*<Ic i=\{action\(\) === "Beside" \? "i-beside" : "i-full"\} class="u-ic" \/>/, "every other card's its word, as before");
  });

  test("a notice's card in Inbox draws it live in its own card; every other file as before", () => {
    const n = code("asks/NoticeView.tsx");
    assert.match(n, /<Show\s+when=\{!isPullRequestDeliverable\(p\(\)\) \|\| prCardHidden\(\)\}\s+fallback=\{<PrLiveCard class="akn-card" deliverable=\{p\(\)\.deliverable\} rev=\{p\(\)\.revision \?\? null\} word=\{prCardWord\(p\(\)\)\} status=\{word\(\)\} onOpen=\{open\} onLoaded=\{setLoaded\} \/>\}\s*>/);
    const live = code("deliverables/pullRequest/PrLiveCard.tsx");
    assert.match(live, /<div class="dlc-crop dlc-live"/);
    assert.ok(!/inert|aria-hidden/.test(live), "pressed where it is");
    assert.match(live, /placement="inline"/);
  });

  test("a forge's snapshot tool anchors its card to the turn; the files drawer calls it a pull request", () => {
    const w = (toolId) => PL.writesDeliverable({ kind: "action", toolId });
    assert.ok(w("integration_pr_snapshot") && w("mcp__pill__integration_pr_snapshot") && w("integration_pr_refresh"));
    assert.ok(!w("integration_pr_action") && !w("integration_pr_list"));
    assert.match(code("thread/threadAssetsModel.ts"), /=== "application\/vnd\.pill\.pull-request\+json"\) return "Pull request";/);
  });

  test("every link opens in the system browser with no opener or referrer, never dragged", () => {
    for (const rel of ["deliverables/pullRequest/PullRequestCard.tsx"]) {
      const c = code(rel);
      const links = [...c.matchAll(/<a\b[^>]*>/g)];
      assert.ok(links.length >= 2, rel);
      for (const m of links) {
        assert.match(m[0], /target="_blank"/);
        assert.match(m[0], /rel="noopener noreferrer"/);
        assert.match(m[0], /draggable="false"/);
      }
    }
  });
});

describe("the gate", () => {
  const FILES = ["deliverables/pullRequest/PullRequestCard.tsx", "deliverables/pullRequest/prParts.tsx", "deliverables/pullRequest/PrCompare.tsx", "deliverables/pullRequest/prVisual.ts", "deliverables/pullRequest/PullRequestAdapter.tsx", "deliverables/pullRequest/PrLiveCard.tsx", "deliverables/pullRequest/forgeMark.tsx", "deliverables/pullRequest/prTypes.ts", "deliverables/pullRequest/prRows.ts", "asks/PrPreflightActions.tsx", "asks/prPreflight.ts"];
  const SHEETS = ["deliverables/pullRequest/pr-card.css", "design/pr-preflight.css"];
  /** A stylesheet without its comments, nor what it says for Windows' High Contrast, where a tone step can't be seen (pr-deliverable-visual.test.mjs). */
  const plain = (rel) => css(rel).replace(/^( *)@media \(forced-colors:active\)\{[\s\S]*?\n\1\}/gm, "");

  test("no box line, no ring, no shadow at rest, no outline: depth is a tone step", () => {
    for (const rel of SHEETS) {
      const c = plain(rel);
      assert.ok(!/1px\s+solid/.test(c), `${rel}: a 1px line`);
      assert.ok(!/border(?:-[a-z-]+)?\s*:\s*[^;}]*\d+px/.test(c), `${rel}: a border with a width`);
      assert.ok(!/inset\s+0\s+0\s+0\s+1px/.test(c), `${rel}: an inset ring`);
      for (const m of c.matchAll(/box-shadow\s*:\s*([^;}]+)/g)) assert.equal(m[1].trim(), "none", `${rel}: a shadow`);
      for (const m of c.matchAll(/outline\s*:\s*([^;}]+)/g)) assert.match(m[1].trim(), /^(none|0)$/, `${rel}: an outline`);
    }
  });

  test("every control, segment and capsule is a full pill; every radius a token", () => {
    const c = css("deliverables/pullRequest/pr-card.css");
    for (const sel of [".fpr-badge", ".fpr-chip", ".fpr-seg", ".fpr-seg-b", ".fpr-ic", ".fpr-split", ".fpr .u-btn"]) {
      const body = new RegExp(`(?:^|\\})${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^}]*)\\}`, "m").exec(c)?.[1] ?? "";
      assert.match(body, /border-radius:var\(--u-r-pill\)/, sel);
    }
    for (const rel of SHEETS) for (const m of css(rel).matchAll(/border-radius\s*:\s*([^;}]+)/g)) assert.match(m[1].trim(), /^(var\(--u-r-(pill|panel|window|hover)\)|var\(--in\)|inherit|0)$/, `${rel}: ${m[0]}`);
    assert.match(c, /\.fpr-compose\{[^}]*border-radius:var\(--u-r-window\)/, "the composer is one 16px surface");
    assert.match(c, /\.fpr-ta\{[^}]*border:0;[^}]*background:transparent/, "its words on no box of their own");
  });

  test("drawn, not listed: the capsule, then the board of three tiles; its lists open only where there is room", () => {
    const t = code("deliverables/pullRequest/PullRequestCard.tsx");
    assert.match(t, /<Capsule s=\{s\(\)\} hues=\{hues\(\)\} \/>[\s{}]*<Board s=\{s\(\)\} whole=\{props\.placement === "fullpage"\}/);
    assert.deepEqual([...t.matchAll(/<TileBox\s+k="([a-z]+)"/g)].map((m) => m[1]), ["changes", "checks", "reviews"]);
    assert.match(t, /whole \? \["checks", "changes"\] : \[\]/);
  });

  test("logical properties only; 44px under a finger; figures in tabular numerals", () => {
    for (const rel of SHEETS) {
      const c = css(rel);
      assert.ok(!/(?:margin|padding|border)-(?:left|right)\b|(?:^|[;{\s])(?:left|right)\s*:|text-align\s*:\s*(?:left|right)|float\s*:\s*(?:left|right)/.test(c), `${rel}: a physical side`);
      assert.match(c, /@media \(pointer:coarse\)\{[^}]*min-height:44px/, `${rel}: a finger's floor`);
    }
    assert.match(css("deliverables/pullRequest/pr-card.css"), /\.fpr \.num,\.fpr-delta \.num\{font-variant-numeric:tabular-nums\}/);
  });

  test("right to left by the dir attribute, never by :dir()", () => {
    assert.doesNotMatch(css("deliverables/pullRequest/pr-card.css"), /:dir\(/, "the build lowers it to a dead list (css-dir-lowering.test.mjs)");
  });

  test("a bold title's word gaps are kept: no tightened tracking, words placed to the fraction of a pixel", () => {
    const c = css("deliverables/pullRequest/pr-card.css");
    assert.match(c, /\.fpr-id>\.fpr-title\{[^}]*letter-spacing:0;/);
    assert.match(c, /\.fpr,\.fpr-delta,\.fpr-bar\{text-rendering:geometricPrecision\}/);
  });

  test("no mid-dot, no status dot, no orange; the card's four hues said once a mode, no other colour of its own", () => {
    for (const rel of [...SHEETS, ...FILES]) {
      const s = rel.endsWith(".css") ? css(rel) : code(rel);
      assert.ok(!source(rel).includes("\u00b7"), `${rel}: a mid-dot, even in a comment`);
      assert.ok(!s.includes("\u00b7"), `${rel}: a mid-dot`);
      assert.ok(!/orange|#f[4-9a-f][0-9a-f][0-9a-f]0[0-9a-f]\b|#fc6d26|#e24329|#fca326|#f46806/i.test(s), `${rel}: orange`);
    }
    for (const rel of SHEETS) {
      const c = css(rel).replace(/--fpr-(?:go|stop|run|done)(?:-i)?:#[0-9a-f]{6}(?=[;}])/g, "");
      assert.ok(!/#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i.test(c), `${rel}: a colour literal (only the kit's roles)`);
      assert.ok(!/dot/.test(c), `${rel}: a dot`);
    }
    const mark = code("deliverables/pullRequest/forgeMark.tsx");
    assert.match(mark, /v === "none" \|\| v === "currentColor" \? v : "currentColor"/, "a brand's colour is the text's");
  });

  test("no raw id is drawn: the profile's id never reaches the page", () => {
    for (const rel of ["deliverables/pullRequest/PullRequestCard.tsx", "asks/PrPreflightActions.tsx", "deliverables/pullRequest/PrLiveCard.tsx"]) {
      const c = code(rel);
      assert.ok(!/profile_id|outward_action/.test(c), rel);
      assert.ok(!/>\s*\{props\.(?:pin\.)?deliverable\}\s*</.test(c), `${rel}: a deliverable's id as words`);
    }
  });

  test("Solid 2's enumerated attributes are strings: draggable and spellcheck", () => {
    for (const rel of FILES.filter((f) => f.endsWith(".tsx"))) {
      const c = code(rel);
      assert.ok(!/(?:draggable|spellcheck)=\{/.test(c), `${rel}: a braced draggable or spellcheck`);
      assert.ok(!/\s(?:draggable|spellcheck)(?=[\s/>])/.test(c), `${rel}: a bare draggable or spellcheck`);
    }
    assert.match(code("deliverables/pullRequest/PullRequestCard.tsx"), /spellcheck="true"/);
  });

  test("no sentence for a state: words in chips and tokens, its roots its own", () => {
    const c = code("deliverables/pullRequest/PullRequestCard.tsx");
    assert.match(c, /<div class="fpr" data-kind="pull-request"/);
    assert.match(code("deliverables/pullRequest/PullRequestAdapter.tsx"), /<div class="fpr-host" data-placement=\{props\.placement\}>/);
    assert.ok(!/console\.(log|info|debug|warn)/.test(c));
    assert.ok(!/<table/.test(c));
  });
});
