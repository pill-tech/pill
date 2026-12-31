// Views and pinned Deliverables on the sidebar (Sidebar Pages S4), their rules with no page: which rows a sidebar draws
// and in what order, every pinned one with no cap, `All views (N)`, a
// reorder's one command, the actions waiting for their machine's owner, the words a row and an Inbox ask say, and the
// addresses (`#/view/<slug>`, `#/views`, each in a project too). Also the dock stepping aside on a View and the phone's
// Home column drawing its list once anything is pinned there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const M = await load("views/model");
const A = await load("views/approvals");

const row = (id, extra = {}) => ({ id, slug: id.replace(/^spg_/, "").toLowerCase(), title: id, icon: "table", rank: "000010", status: "pinned", version: 1, created_at: 1, updated_at: 1, ...extra });
const ids = (rows) => rows.map((v) => v.id);

test("a synced row read as a View; anything else dropped", () => {
  const v = M.viewOf({ id: "spg_a", project: "prj_1", slug: "habits", title: "Habits", icon: "check-square", layout: "reading", rank: "00000A", status: "archived", version: 3, ever_pinned: false, last_good_version: 2, actions: [{ name: "pull", target_node: "nod_1", dataset: "rows", closure_sha256: "sha256:x", schedule_ms: 60000 }], versions: [{ version: 1, at: 5, note: "first" }], approved: [{ closure_sha256: "sha256:x", node: "nod_1", policy_version: 1, approved_schedule_ms: 60000 }], rev: 9 });
  assert.equal(v.id, "spg_a");
  assert.equal(v.project, "prj_1");
  assert.equal(v.deliverable, null);
  assert.equal(v.layout, "reading");
  assert.equal(v.status, "archived");
  assert.equal(v.ever_pinned, false);
  assert.equal(v.last_good_version, 2);
  assert.equal(v.actions[0].interpreter, "sh", "an action's interpreter defaults to sh");
  assert.equal(v.actions[0].dataset, "rows");
  assert.equal(v.versions[0].note, "first");
  assert.equal(v.versions[0].by_thread, null);
  assert.equal(M.viewOf({ id: "spg_b", status: "weird", layout: "huge" }).status, "pinned", "an unknown status reads as on the sidebar");
  assert.equal(M.viewOf({ id: "spg_b", layout: "huge" }).layout, "wide");
  assert.equal(M.viewOf({ id: "spg_b" }).ever_pinned, true, "a row from before ever_pinned reads true, as the record's default");
  assert.equal(M.viewOf(null), null);
  assert.equal(M.viewOf({ slug: "no-id" }), null);
  assert.deepEqual(ids(M.viewsOf([{ id: "spg_1" }, null, { title: "x" }, { id: "spg_2" }])), ["spg_1", "spg_2"]);
  assert.equal(M.isPin({ deliverable: "del_1" }), true);
  assert.equal(M.isPin({ deliverable: null }), false);
});

test("the kit a version is drawn with: its own, else the live row's, else kit 2", () => {
  const v = M.viewOf(row("spg_k", { version: 3, kit_version: 3, versions: [{ version: 1, at: 1 }, { version: 2, at: 2, kit_version: 2 }, { version: 3, at: 3, kit_version: 3 }] }));
  assert.deepEqual([1, 2, 3].map((n) => M.kitAt(v, n)), [2, 2, 3]);
  // From before versions said theirs: the live one's is the row's, an earlier one's kit 2; none kept at all, the same.
  const old = M.viewOf(row("spg_o", { version: 2, kit_version: 1, versions: [{ version: 1, at: 1 }, { version: 2, at: 2 }] }));
  assert.deepEqual([1, 2].map((n) => M.kitAt(old, n)), [2, 1]);
  assert.equal(M.kitAt(M.viewOf(row("spg_n")), 1), 2);
});

test("a sidebar's own rows: pinned, its scope only, Views and Deliverables interleaved by rank", () => {
  const rows = M.viewsOf([
    row("spg_c", { rank: "000030" }),
    row("spg_a", { rank: "000010", deliverable: "del_1" }),
    row("spg_b", { rank: "000020" }),
    row("spg_h", { rank: "000005", status: "archived" }),
    row("spg_d", { rank: "000001", status: "draft" }),
    row("spg_p", { rank: "000002", project: "prj_1" }),
    row("spg_t2", { rank: "000040", created_at: 9 }),
    row("spg_t1", { rank: "000040", created_at: 3 }),
  ]);
  assert.deepEqual(ids(M.pinnedIn(rows, null)), ["spg_a", "spg_b", "spg_c", "spg_t1", "spg_t2"], "by rank, then by when made");
  assert.deepEqual(ids(M.pinnedIn(rows, "prj_1")), ["spg_p"]);
  assert.deepEqual(ids(M.allIn(rows, null)), ["spg_a", "spg_b", "spg_c", "spg_t1", "spg_t2", "spg_h", "spg_d"], "pinned, then hidden, then suggested");
  assert.equal(M.hasPinned(rows, null), true);
  assert.equal(M.hasPinned(rows, "prj_2"), false);
  assert.equal(M.hasPinned(M.viewsOf([row("spg_x", { status: "draft" })]), null), false, "a suggestion pins nothing");
  assert.equal(M.inScope({ project: undefined }, null), true, "no project is Home's");
  assert.equal(M.scopeOf({ project: null }), null);
});

test("the slot: every pinned row in the member's order, however many, and All views (N) for what is hidden or suggested", () => {
  for (const gone of ["VIEW_CAP_DESK", "VIEW_CAP_PHONE", "viewCap"]) assert.equal(M[gone], undefined, `no cap: ${gone}`);
  // Past the five a desktop once kept and the three a phone did, up to the most a sidebar's record holds (200).
  for (const n of [1, 3, 4, 5, 6, 12, 200]) {
    const many = M.viewsOf(Array.from({ length: n }, (_, i) => row(`spg_${i}`, { rank: String(i).padStart(6, "0") })).reverse());
    const want = Array.from({ length: n }, (_, i) => `spg_${i}`);
    assert.deepEqual(ids(M.slotOf(many, null).rows), want, `${n} pinned: a phone's Home draws them all`);
    assert.equal(M.slotOf(many, null).all, null, `${n} pinned, nothing left out: no All views on a phone's Home`);
    assert.deepEqual(ids(M.slotOf(many, null, true).rows), want, `${n} pinned: a desktop's Home`);
    assert.equal(M.slotOf(many, null, true).all, n, "a desktop's or an iPad's Home always keeps it");
    const mine = many.map((v) => ({ ...v, project: "prj_1" }));
    assert.deepEqual(M.slotOf(mine, "prj_1", false, true), { rows: M.pinnedIn(mine, "prj_1"), all: null }, `${n} pinned in a project: the rows alone`);
  }
  // Views, Deliverables and Wiki docs interleaved by rank, none left out for its kind.
  const kinds = M.viewsOf(Array.from({ length: 9 }, (_, i) => row(`spg_${i}`, { project: "prj_1", rank: `00000${i}`, ...(i % 3 === 1 ? { deliverable: `del_${i}` } : i % 3 === 2 ? { wiki_page: `wk_${i}` } : {}) })));
  assert.deepEqual(ids(M.slotOf(kinds, "prj_1", false, true).rows), Array.from({ length: 9 }, (_, i) => `spg_${i}`));
  // The slot is never told which View is open, so opening one adds, drops and swaps no row (#23868).
  assert.equal(M.slotOf.length, 2, "rows and project, then the two ways to keep All views");
  // Nothing hidden: no All views row.
  const two = M.viewsOf([row("spg_a"), row("spg_b", { rank: "000011" })]);
  assert.deepEqual(M.slotOf(two, null), { rows: M.pinnedIn(two, null), all: null });
  // A hidden View and a suggestion: All views counts them too, after every pinned row.
  const some = M.viewsOf([row("spg_a"), row("spg_h", { status: "archived" }), row("spg_d", { status: "draft" })]);
  assert.equal(M.slotOf(some, null).all, 3);
  const sevenHidden = M.viewsOf([...Array.from({ length: 7 }, (_, i) => row(`spg_${i}`, { rank: `00000${i}` })), row("spg_h", { status: "archived" })]);
  assert.equal(M.slotOf(sevenHidden, null).rows.length, 7);
  assert.equal(M.slotOf(sevenHidden, null).all, 8);
  // Nothing pinned: nothing at all, not even All views for a hidden one.
  assert.deepEqual(M.slotOf(M.viewsOf([row("spg_h", { status: "archived" })]), null), { rows: [], all: null });
  // Hive #22269 (P2-4): Home on a desktop or an iPad keeps All views alone for hidden or suggested rows; never empty.
  assert.deepEqual(M.slotOf(M.viewsOf([row("spg_h", { status: "archived" }), row("spg_d", { status: "draft" })]), null, true), { rows: [], all: 2 });
  assert.deepEqual(M.slotOf([], null, true), { rows: [], all: null });
  // Another scope's rows never count.
  const mixed = M.viewsOf([row("spg_a"), row("spg_p", { project: "prj_1" }), row("spg_q", { project: "prj_1", status: "archived" })]);
  assert.equal(M.slotOf(mixed, null).all, null);
  assert.equal(M.slotOf(mixed, "prj_1").all, 2);
  // A project's slot (`hiddenAll`, owner 19 Dec 2026: Views left the project's `…` menu): its only way to All views.
  assert.deepEqual(M.slotOf([], "prj_1", false, true), { rows: [], all: null }, "no rows: nothing drawn");
  assert.deepEqual(M.slotOf(M.viewsOf([row("spg_p")]), "prj_1", false, true), { rows: [], all: null }, "another scope's rows: nothing drawn");
  const hidden = M.viewsOf([row("spg_h", { project: "prj_1", status: "archived" }), row("spg_d", { project: "prj_1", status: "draft" })]);
  assert.deepEqual(M.slotOf(hidden, "prj_1", false, true), { rows: [], all: 2 }, "hidden or suggested alone: All views (N) alone, never orphaned");
  assert.deepEqual(M.slotOf(hidden, "prj_1"), { rows: [], all: null }, "without hiddenAll, as before");
  const pinnedHidden = M.viewsOf([row("spg_a", { project: "prj_1" }), row("spg_h", { project: "prj_1", status: "archived" })]);
  assert.deepEqual(ids(M.slotOf(pinnedHidden, "prj_1", false, true).rows), ["spg_a"]);
  assert.equal(M.slotOf(pinnedHidden, "prj_1", false, true).all, 2, "pinned and hidden: All views (N)");
});

test("a View by its address, a Deliverable's one pin, the addresses", () => {
  const rows = M.viewsOf([row("spg_a", { slug: "habits" }), row("spg_b", { slug: "habits", project: "prj_1" }), row("spg_c", { slug: "q4", deliverable: "del_9", project: "prj_1" })]);
  assert.equal(M.viewAt(rows, null, "habits").id, "spg_a");
  assert.equal(M.viewAt(rows, "prj_1", "habits").id, "spg_b", "a slug is unique on its own sidebar only");
  assert.equal(M.viewAt(rows, "prj_2", "habits"), null);
  assert.equal(M.pinOf(rows, "del_9", "prj_1").id, "spg_c");
  assert.equal(M.pinOf(rows, "del_9", null), null);
  assert.equal(M.viewHash(null, "habits"), "#/view/habits");
  assert.equal(M.viewHash("prj_1", "release board"), "#/p/prj_1/view/release%20board");
  assert.equal(M.viewsHash(null), "#/views");
  assert.equal(M.viewsHash("prj_1"), "#/p/prj_1/views");
});

test("a row's icon is one of the strokes, else its kind's; its title never empty", () => {
  const known = ["table", "file-text", "layout-dashboard"];
  assert.equal(M.iconOf({ icon: "table", deliverable: null }, known), "table");
  assert.equal(M.iconOf({ icon: "rocket", deliverable: null }, known), M.VIEW_ICON_DEFAULT);
  assert.equal(M.iconOf({ icon: "", deliverable: "del_1" }, known), M.PIN_ICON_DEFAULT);
  assert.equal(M.titleOf({ title: "  ", deliverable: null }), "Untitled view");
  assert.equal(M.titleOf({ title: "", deliverable: "del_1" }), "Deliverable");
  assert.equal(M.titleOf({ title: " Habits ", deliverable: null }), "Habits");
});

test("a reorder is one command: before its new next row, else after its new previous one", () => {
  const order = ["a", "b", "c", "d"];
  assert.deepEqual(M.reorderOf(order, "d", 0), { page: "d", before: "a" });
  assert.deepEqual(M.reorderOf(order, "a", 3), { page: "a", after: "d" }, "to the end");
  assert.deepEqual(M.reorderOf(order, "a", 1), { page: "a", before: "c" }, "an index into the list without it");
  assert.equal(M.reorderOf(order, "b", 1), null, "where it was");
  assert.equal(M.reorderOf(order, "x", 0), null, "not in the list");
  assert.deepEqual(M.reorderOf(order, "b", 99), { page: "b", after: "d" }, "past the end lands at the end");
  assert.deepEqual(M.stepOf(order, "c", -1), { page: "c", before: "b" });
  assert.deepEqual(M.stepOf(order, "b", 1), { page: "b", before: "d" });
  assert.deepEqual(M.stepOf(order, "c", 1), { page: "c", after: "d" });
  assert.equal(M.stepOf(order, "a", -1), null, "nowhere above the first");
  assert.equal(M.stepOf(order, "d", 1), null, "nowhere below the last");
  assert.equal(M.reorderOf(["a"], "a", 0), null);
});

/** What is read on a hub whose approvals say their rules (`true`: it said `sidebar_page_approval_policy`), or one from before. */
const onHub = (rules, read) => {
  M.approvalRulesSaidBy(() => rules);
  try {
    return read();
  } finally {
    M.approvalRulesSaidBy(() => false);
  }
};

test("actions waiting for their machine's owner, and the ones Refresh runs", () => {
  const v = M.viewOf({
    id: "spg_a",
    actions: [
      { name: "pull", target_node: "nod_1", closure_sha256: "sha256:1", dataset: "rows" },
      { name: "push", target_node: "nod_1", closure_sha256: "sha256:2" },
      { name: "moved", target_node: "nod_2", closure_sha256: "sha256:1" },
      { name: "local", closure_sha256: "sha256:3" },
    ],
    approved: [{ closure_sha256: "sha256:1", node: "nod_1", policy_version: 1 }],
  });
  for (const rules of [true, false]) assert.deepEqual(onHub(rules, () => M.pendingActions(v)).map((a) => a.name), ["push", "moved"], "approved per closure and per node");
  assert.deepEqual(M.refreshable(v).map((a) => a.name), ["pull"]);
});

test("a yes to a script run by hand is none to its schedule, and one from before the rules were kept is none at all", () => {
  const waiting = (schedule_ms, ...approved) =>
    onHub(true, () => M.pendingActions(M.viewOf({ id: "spg_a", actions: [{ name: "pull", target_node: "nod_1", closure_sha256: "sha256:1", ...(schedule_ms ? { schedule_ms } : {}) }], approved: approved.map((a) => ({ closure_sha256: "sha256:1", node: "nod_1", ...a })) }))).length === 1;
  const plain = { policy_version: 1 };
  const hourly = { policy_version: 1, approved_schedule_ms: 3_600_000 };
  assert.equal(waiting(null, plain), false);
  assert.equal(waiting(3_600_000, plain), true, "a plain yes covers no schedule");
  assert.equal(waiting(3_600_000, hourly), false);
  assert.equal(waiting(7_200_000, hourly), false, "less often than approved");
  assert.equal(waiting(60_000, hourly), true, "more often than approved is asked again");
  assert.equal(waiting(null, hourly), false, "a yes to a schedule is one to running it by hand");
  // As a hub before the rules wrote it (nothing said), and as this one writes it (0).
  assert.equal(waiting(null, {}), true);
  assert.equal(waiting(null, { policy_version: 0 }), true);
  assert.equal(waiting(60_000, { policy_version: 0, approved_schedule_ms: 60_000 }), true);
  assert.equal(waiting(null, { policy_version: 0 }, plain), false, "approved again");
  // Published with no closure: approved by nothing.
  const bare = M.viewOf({ id: "spg_a", actions: [{ name: "pull", target_node: "nod_1" }], approved: [{ node: "nod_1", policy_version: 1 }] });
  assert.equal(onHub(true, () => M.pendingActions(bare)).length, 1);
});

test("an app newer than its hub: an approval that says no rules is one there, and none on a hub that says them", () => {
  const action = (more) => ({ name: "prs", target_node: "nod_1", closure_sha256: "sha256:1", ...more });
  // As a hub from before the rules sends an approved action, by hand and on a schedule.
  const older = (more) => M.viewOf({ id: "spg_a", actions: [action(more)], approved: [{ closure_sha256: "sha256:1", node: "nod_1", by: "mem_ana", at: 1 }] });
  for (const more of [{}, { schedule_ms: 60_000 }]) {
    assert.equal(M.pendingActions(older(more)).length, 0, "nothing said yet: as an older hub");
    assert.equal(onHub(false, () => M.pendingActions(older(more))).length, 0, "it runs there: nothing waits");
    assert.equal(onHub(true, () => M.pendingActions(older(more))).length, 1, "it runs nothing here until approved again");
  }
  // Its own rule is kept there: the same script, on the same machine.
  const moved = M.viewOf({ id: "spg_a", actions: [action({ target_node: "nod_2" }), action({ closure_sha256: "sha256:2" })], approved: [{ closure_sha256: "sha256:1", node: "nod_1" }] });
  assert.equal(onHub(false, () => M.pendingActions(moved)).length, 2);
  // One word on both sides, said in the hello and the welcome, and asked of the hub this screen is on.
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  assert.ok(read("../../sync/src/frames.ts").includes(`PAGE_APPROVAL_POLICY = "${M.APPROVAL_POLICY_FEATURE}"`));
  assert.match(read("../../sync/src/frames.ts"), /export const FEATURES[^\n]*\bPAGE_APPROVAL_POLICY\b/, "said in the hello: a hub welcomes with what both sides say");
  assert.ok(read("../../../crates/proto/src/client.rs").includes(`PAGE_APPROVAL_POLICY_FEATURE: &str = "${M.APPROVAL_POLICY_FEATURE}"`));
  assert.match(read("../src/features.ts"), /approvalRulesSaidBy\(\(\) => status\(\)\?\.features\?\.includes\(APPROVAL_POLICY_FEATURE\) === true\);/);
});

test("who may approve: a machine's owner on it, a workspace owner in a cloud sandbox, nobody on one revoked", () => {
  const nodes = [{ id: "nod_ana", paired_by: "mem_ana" }, { id: "nod_bea", paired_by: "mem_bea" }, { id: "nod_old" }, { id: "nod_gone", paired_by: "mem_ana", revoked: true }];
  const members = [{ id: "mem_ana", role: "owner" }, { id: "mem_bea", role: "member" }];
  const may = (node, me) => onHub(true, () => M.approvesOn(node, me, nodes, members));
  assert.deepEqual(["nod_ana", "nod_bea", "nod_old", "nod_gone", "nod_sandbox"].map((node) => may(node, "mem_ana")), [true, false, true, false, true]);
  assert.deepEqual(["nod_ana", "nod_bea", "nod_old", "nod_gone", "nod_sandbox"].map((node) => may(node, "mem_bea")), [false, true, false, false, false]);
  assert.equal(may(null, "mem_ana"), false, "an action that names no machine");
  assert.equal(may("nod_sandbox", undefined), false, "nobody signed in");
  assert.deepEqual(["nod_ana", "nod_sandbox"].map((node) => onHub(false, () => M.approvesOn(node, "mem_ana", nodes, members))), [true, false], "an older hub takes nobody's yes for a sandbox");
  // The machines not all in yet: an id with none may still be another member's, so nobody is offered it.
  assert.deepEqual([true, false].map((loaded) => onHub(true, () => M.approverOf("nod_ben", "mem_ana", [], members, loaded))), ["you", "unread"]);
  assert.equal(onHub(true, () => M.approvesOn("nod_ben", "mem_ana", [], members, false)), false);
});

test("who an approval waits for, and where nobody can give it, that nobody is named", () => {
  const people = [{ id: "mem_ana", role: "owner" }, { id: "mem_ben", role: "member" }, { id: "mem_cat", role: "member", revoked: true }];
  const machines = [{ id: "nod_ben", paired_by: "mem_ben" }, { id: "nod_old" }, { id: "nod_gone", paired_by: "mem_ana", revoked: true }, { id: "nod_cat", paired_by: "mem_cat" }, { id: "nod_linked", sandbox: "sbx_1" }];
  const who = (node, me = "mem_ben") => onHub(true, () => M.approverOf(node, me, machines, people));
  assert.deepEqual(["nod_ben", "nod_old", "nod_none", "nod_linked", "nod_gone", "nod_cat", null].map((n) => who(n)), ["you", "owners", "owners", "owners", "removed", "left", "unread"]);
  assert.deepEqual(["nod_ben", "nod_old", "nod_none", "nod_linked", "nod_gone", "nod_cat"].map((n) => who(n, "mem_ana")), ["member", "you", "you", "you", "removed", "left"]);
  assert.equal(onHub(false, () => M.approverOf("nod_none", "mem_ana", machines, people)), "old", "an owner cannot approve a sandbox's there either");
  assert.deepEqual(["you", "member", "owners", "unread", "removed", "left", "old"].map(A.blockedBy), [null, null, null, null, "Machine removed", "Machine's owner left", "Hub needs an update"]);
});

/** A View as the hub syncs it: its live actions, each version's, and what was approved. */
const asking = (actions, { versions = [], approved = [] } = {}) =>
  M.viewOf({ id: "spg_a", title: "Growth", actions, versions: [...versions, actions].map((a, i) => ({ version: i + 1, at: i, actions: a })), approved: approved.map((x) => ({ node: "nod_1", policy_version: 1, ...x })) });
const act = (name, more) => ({ name, interpreter: "sh", target_node: "nod_1", closure_sha256: `sha256:${name}`, ...more });
const [H, D] = [3_600_000, 86_400_000];
const MACHINES = [{ id: "nod_1", name: "Studio server" }, { id: "nod_2" }, { id: "nod_box", name: "sbx-7f3a", sandbox: "sbx_1" }, { id: "nod_rtl", name: "Studio\u202e server" }];

test("an approval names its action as a person reads it, never by its address", () => {
  assert.deepEqual(["refresh-growth-metrics", "publish_weekly-summary", "sync-prs", "github-api", "pull", ""].map(A.plainName), ["Refresh growth metrics", "Publish weekly summary", "Sync PRs", "GitHub API", "Pull", ""]);
  assert.deepEqual(["constructor", "to-string", "__proto__"].map(A.plainName), ["Constructor", "To string", "Proto"], "a word every object has is a word");
});

test("two actions that read alike are told apart by their own names", () => {
  const say = A.namesOf(["sync-prs", "sync_prs", "pull", "pull", "__"]);
  assert.deepEqual(["sync-prs", "sync_prs", "pull", "__"].map(say), ["Sync PRs (sync-prs)", "Sync PRs (sync_prs)", "Pull", "__"]);
  const v = asking([act("sync-prs"), act("sync_prs", { target_node: "nod_gone" })]);
  assert.deepEqual(A.approvalLine(v, [v.actions[1]], () => "Cloud sandbox", () => "you").title, "Sync PRs (sync_prs)", "though the other one is approved, and not in the bar");
});

test("where an action runs: its machine by name, a cloud sandbox for an id no machine has, and nothing it cannot know yet", () => {
  assert.equal(A.whereRuns("nod_1", MACHINES, true), "Studio server");
  assert.equal(A.whereRuns("nod_2", MACHINES, true), "A machine", "one with no name");
  assert.equal(A.whereRuns("nod_gone", MACHINES, true), "Cloud sandbox");
  assert.equal(A.whereRuns("nod_box", MACHINES, true), "Cloud sandbox", "a provider's sandbox linked as a machine is: never its own name");
  assert.equal(A.whereRuns("nod_rtl", MACHINES, true), "Studio server", "nothing hidden in a machine's name");
  assert.equal(A.whereRuns("nod_gone", [], false), "", "the machines are still being read: none is called a sandbox");
  assert.equal(A.whereRuns(null, MACHINES, true), "", "it names no machine, so it runs nowhere: no sandbox either");
});

test("how often an action runs", () => {
  assert.deepEqual([null, 60_000, 15 * 60_000, H, 6 * H, D, 7 * D, H + 30 * 60_000].map(A.whenRuns), ["Only when asked", "Every minute", "Every 15 minutes", "Every hour", "Every 6 hours", "Every day", "Every 7 days", "Every 1 hour and 30 minutes"]);
});

test("why one approved before waits again: it changed, it runs more often, or the approval is from older rules", () => {
  const why = (action, over) => A.lapsedOf(asking([action], over), M.viewOf({ id: "spg_b", actions: [action] }).actions[0]);
  assert.equal(why(act("pull")), null, "never approved");
  const changed = why(act("pull", { closure_sha256: "sha256:2" }), { versions: [[act("pull")]], approved: [{ closure_sha256: "sha256:pull" }] });
  assert.deepEqual(changed, { kind: "changed", words: "Changed since approved" });
  assert.equal(why(act("push"), { versions: [[act("pull")]], approved: [{ closure_sha256: "sha256:pull" }] }), null, "another action's approval is none of its own");
  assert.equal(why(act("pull", { closure_sha256: "sha256:2" }), { approved: [{ closure_sha256: "sha256:pull" }] }), null, "of a version no longer kept: nothing is made up");
  assert.equal(why(act("pull", { schedule_ms: H }), { approved: [{ closure_sha256: "sha256:pull" }] }).words, "Now on a schedule");
  assert.equal(why(act("pull", { schedule_ms: H }), { approved: [{ closure_sha256: "sha256:pull", approved_schedule_ms: D }] }).words, "More often than approved");
  assert.equal(why(act("pull"), { approved: [{ closure_sha256: "sha256:pull", policy_version: 0 }] }).kind, "rules");
});

test("the approval bar: one action by its name, more by their number, what was just tried first", () => {
  const where = (a) => A.whereRuns(a.target_node, MACHINES, true);
  const line = (v, who = "you", asked = null) => A.approvalLine(v, A.askedFirst(v.actions, asked), where, () => who);
  assert.deepEqual(line(asking([act("sync-signups", { schedule_ms: H })])), { title: "Sync signups", detail: ["Needs approval", "Studio server", "Every hour"], short: ["Needs approval", "Studio server"] });
  const first = (who) => line(asking([act("sync-signups")]), who).short[0];
  assert.deepEqual(["you", "unread", "member", "owners"].map(first), ["Needs approval", "Needs approval", "Owner approves", "Owner approves"]);
  assert.deepEqual(["removed", "left", "old"].map(first), ["Machine removed", "Machine's owner left", "Hub needs an update"], "where nobody can, no owner is said to");
  assert.equal(line(asking([act("pull", { closure_sha256: "sha256:2" })], { versions: [[act("pull")]], approved: [{ closure_sha256: "sha256:pull" }] })).detail[0], "Needs approval again");
  const two = asking([act("refresh-metrics"), act("publish-summary", { target_node: "nod_gone" })]);
  assert.deepEqual(line(two), { title: "2 actions need approval", detail: ["Refresh metrics, Publish summary"], short: ["Refresh metrics +1 more"] });
  assert.deepEqual(line(two, "you", "publish-summary").short, ["Publish summary +1 more"]);
  assert.deepEqual(line(asking(["a", "b", "c", "d"].map((n) => act(n)))).detail, ["A, B +2 more"]);
  assert.equal(line(asking([])).title, "", "nothing waits");
});

/** A View's facts as they are read, a secret or a sign-in a line. */
const factsOf = (v, a, ...rest) => A.approvalFacts(v, a, ...rest).map((f) => [f.k, typeof f.v === "string" ? f.v : f.v.map((g) => `${g.name} · ${g.from}`)]);

test("an action's facts: what it changes, where and when it runs, and a fact it does not have is left out", () => {
  const v = asking([act("sync-signups", { interpreter: "py", schedule_ms: H, dataset: "signups-by-channel" }), act("pull")]);
  assert.deepEqual(factsOf(v, v.actions[0], "Studio server"), [["Updates", "Signups by channel"], ["Runs on", "Studio server · Python script"], ["Schedule", "Every hour"]]);
  assert.deepEqual(factsOf(v, v.actions[1], ""), [["Schedule", "Only when asked"]], "nowhere it cannot know yet");
  const again = asking([act("pull", { closure_sha256: "sha256:2" })], { versions: [[act("pull")]], approved: [{ closure_sha256: "sha256:pull" }] });
  assert.deepEqual(A.approvalFacts(again, again.actions[0], "")[0], { k: "Reason", v: "Changed since approved" }, "why it waits again is read first");
});

test("an action's secrets and sign-ins: each by its name and who keeps it, two of one name in two places both said", () => {
  const given = (secret_refs, auth_refs) => Object.fromEntries(factsOf(...((v) => [v, v.actions[0]])(asking([act("pull", { secret_refs, auth_refs })])), "Studio server"));
  const both = given({ A: "github", B: "hub:github", C: "node:github", D: "hub:node:x", E: "aws:prod" }, { A: "google", B: "page:google", C: "workspace:google", D: "workspace:github" });
  assert.deepEqual(both.Secrets, ["github · Hub", "github · Machine keychain", "node:x · Hub", "aws:prod · Hub"], "a bare name is the hub's, and a colon of no keeper's is the name's own");
  assert.deepEqual(both["Sign-ins"], ["Google · This view", "Google · All your views", "GitHub · All your views"]);
  assert.deepEqual(given({ A: "node:git\u202ehub", B: "\u200b" }).Secrets, ["github · Machine keychain", "Unnamed · Hub"], "nothing hidden in a name");
  assert.equal("Secrets" in given({}, {}), false);
  assert.equal(JSON.stringify(given({ A: "hub:github" })) === JSON.stringify(given({ A: "node:github" })), false, "one moved from the hub to a keychain never reads the same");
});

test("an open sheet holds still: what is tried, published or approved meanwhile moves nothing in it", () => {
  const names = (sheet) => sheet.all.map((x) => x.a.name);
  const was = asking([act("pull"), act("push"), act("sync-prs")]);
  const opened = A.sheetOf(null, was, A.askedFirst(was.actions, "push"), []);
  assert.deepEqual(names(opened), ["push", "pull", "sync-prs"], "what was tried is first as it opens");
  // The View tries another, an agent publishes a fourth over a changed one, and one is approved.
  const now = asking([act("pull"), act("sync_prs"), act("push", { closure_sha256: "sha256:2", dataset: "pushes" }), act("sync-prs")]);
  const waiting = A.askedFirst(now.actions.filter((a) => a.name !== "pull"), "sync_prs");
  const later = A.sheetOf(opened, now, waiting, []);
  assert.deepEqual(names(later), names(opened));
  assert.equal(later.all[0].a.closure_sha256, "sha256:push", "the facts are those a yes would be to");
  assert.equal(later.say("sync-prs"), "Sync PRs", "nor does a name change under the reader");
  assert.deepEqual(later.all.map((x) => A.standsOf(now, waiting, x.a)), ["changed", "approved", "waits"]);
  assert.equal(A.standsOf(asking([]), [], opened.all[0].a), "gone");
  const again = A.sheetOf(later, now, waiting, ["push"]);
  assert.deepEqual([names(again), again.all[0].a.dataset, A.standsOf(now, waiting, again.all[0].a)], [names(opened), "pushes", "waits"], "a press on the changed one shows it as it is, in its place");
  assert.equal(again.all[1], opened.all[1], "and leaves the rest as they were");
});

test("an action published anew is not the one shown, whatever of it changed", () => {
  const shown = asking([act("pull", { secret_refs: { A: "github" } })]).actions[0];
  for (const more of [{ closure_sha256: "sha256:2" }, { schedule_ms: H }, { dataset: "x" }, { target_node: "nod_2" }, { secret_refs: { A: "node:github" } }]) {
    const now = asking([act("pull", { secret_refs: { A: "github" }, ...more })]);
    assert.equal(A.standsOf(now, now.actions, shown), "changed", JSON.stringify(more));
  }
});

test("a press approves what is shown as it is shown, and says Approved of nothing else", async () => {
  const shown = (...names) => names.map((name) => ({ a: act(name), of: null }));
  const press = async (these, stands, refused = {}) => {
    const sent = [];
    const got = await A.approveShown(these, { stands: (x) => stands[x.a.name] ?? "waits", say: A.plainName, approve: async (a) => (sent.push(a.closure_sha256), refused[a.name] ? { ok: false, why: refused[a.name] } : { ok: true }) });
    return { ...got, sent };
  };
  assert.deepEqual(await press(shown("pull", "push"), {}), { yes: ["pull", "push"], anew: [], why: "", sent: ["sha256:pull", "sha256:push"] });
  assert.deepEqual(await press(shown("pull"), { pull: "gone" }), { yes: [], anew: [], why: "Pull is no longer in this view.", sent: [] }, "one gone from the View was not approved");
  assert.deepEqual(await press(shown("pull"), { pull: "changed" }), { yes: [], anew: ["pull"], why: "Pull was just published. Review it again.", sent: [] });
  assert.deepEqual(await press(shown("pull"), { pull: "approved" }), { yes: ["pull"], anew: [], why: "", sent: [] }, "approved on another device meanwhile: once is enough");
  assert.deepEqual(await press(shown("pull", "push", "sync"), { push: "gone" }, { pull: "Not yours" }), { yes: ["sync"], anew: [], why: "Not yours", sent: ["sha256:pull", "sha256:sync"] }, "the first that was not is what is said, and the rest go on");
});

test("what the View's screen does with a press: Refresh opens the sheet before it runs anything, and an approval lets go of its own name alone", () => {
  const src = readFileSync(new URL("../src/views/ViewScreen.tsx", import.meta.url), "utf8");
  const refresh = src.slice(src.indexOf("const refresh = async"), src.indexOf("const copyLink"));
  const [opens, runs] = ['setSheet("approve")', "await runRefresh("].map((s) => refresh.indexOf(s));
  assert.ok(opens > 0 && opens < runs, "never in the middle of another press, minutes later");
  assert.equal(refresh.indexOf("setSheet(", runs), -1);
  assert.match(src, /onApproved=\{\(names\) => setAsked\(\(was\) => \(was !== null && names\.includes\(was\) \? null : was\)\)\}/);
});

test("an action's facts for whoever may not approve it: who does, first, or what is in the way", () => {
  const v = asking([act("pull")]);
  const first = (who, name) => factsOf(v, v.actions[0], "Field laptop", who, name)[0];
  assert.deepEqual(first("member"), ["Approver", "Field laptop's owner"]);
  assert.deepEqual(first("member", "Dana\u202e"), ["Approver", "Dana"]);
  assert.deepEqual(first("owners"), ["Approver", "A workspace owner"]);
  for (const [who, why] of [["removed", "Machine removed"], ["left", "Machine's owner left"], ["old", "Hub needs an update"]]) {
    const facts = factsOf(v, v.actions[0], "Field laptop", who, "Dana");
    assert.deepEqual([facts[0], facts.some(([k]) => k === "Approver")], [["Blocked", why], false], "and nobody is named");
  }
  for (const who of ["you", "unread"]) assert.equal(first(who)[0], "Runs on");
});

test("the words: freshness, a row's state and kind, a rename, a View's route, an ask a View raised", () => {
  const now = 10 * 86_400_000;
  assert.equal(M.freshnessOf(0, now), "");
  assert.equal(M.freshnessOf(now - 10_000, now), "Updated just now");
  assert.equal(M.freshnessOf(now - 5 * 60_000, now), "Updated 5 min ago");
  assert.equal(M.freshnessOf(now - 3 * 3_600_000, now), "Updated 3 h ago");
  assert.equal(M.freshnessOf(now - 86_400_000, now), "Updated yesterday");
  assert.equal(M.freshnessOf(now - 4 * 86_400_000, now), "Updated 4 days ago");
  assert.equal(M.stateWord({ status: "pinned" }), "");
  assert.equal(M.stateWord({ status: "archived" }), "Hidden");
  assert.equal(M.stateWord({ status: "draft" }), "Suggested");
  assert.equal(M.kindWord({ deliverable: null }), "View");
  assert.equal(M.kindWord({ deliverable: "del_1" }), "Deliverable");
  assert.equal(M.renamedTitle("  Cash   flow ", "Money"), "Cash flow");
  assert.equal(M.renamedTitle("Money", "Money"), null);
  assert.equal(M.renamedTitle("   ", "Money"), null);
  assert.equal(M.renamedTitle("x".repeat(80), "Money").length, M.VIEW_TITLE_MOST);
  assert.deepEqual(M.routeParams(new URLSearchParams("week=12&tab=open")), { week: "12", tab: "open" });
  assert.deepEqual(M.routeParams({ "bad key": "1", ok: "yes", nl: "a\nb", long: "x".repeat(600) }), { ok: "yes" });
  assert.equal(Object.keys(M.routeParams(Object.fromEntries(Array.from({ length: 40 }, (_, i) => [`k${i}`, "v"])))).length, 32);
  assert.deepEqual(M.routeParams(null), {});
  const rows = M.viewsOf([row("spg_a", { title: "Habits" })]);
  const at = M.pageAttribution({ by: { kind: "page", page: "spg_a", member: "mem_1" }, at: 1 }, rows);
  assert.equal(at.title, "Habits");
  assert.equal(at.view.id, "spg_a");
  assert.equal(at.member, "mem_1");
  const gone = M.pageAttribution({ by: { kind: "page", page: "spg_gone", member: "mem_1" } }, rows);
  assert.equal(gone.title, "", "a View gone or hidden from this member is named by no title");
  assert.equal(gone.view, null);
  assert.equal(M.pageAttribution({ by: { kind: "thread", thread: "thr_1" } }, rows), null);
  assert.equal(M.pageAttribution(null, rows), null);
  assert.equal(M.viaWords("Habits"), "via view “Habits”");
  assert.equal(M.viaWords(""), "via a view");
});

test("the copy is the locked glossary's: View and Views, never a Sidebar page, a Page or a Node", async () => {
  const { readFileSync } = await import("node:fs");
  const { resolve, dirname } = await import("node:path");
  const { fileURLToPath } = await import("node:url");
  const src = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/views/model.ts"), "utf8");
  // Only the strings a screen draws: double-quoted and backticked literals.
  const said = [...src.matchAll(/"([^"\n]*)"|`([^`\n]*)`/g)].map((m) => m[1] ?? m[2]).join("\n");
  assert.doesNotMatch(said, /Sidebar page|\bPage\b|\bNode\b/);
});

// ------------------------------------------------------------------------------------------------ the addresses

test("route: All views and a View, at Home and in a project, round trip; a View's own route is its query", async () => {
  const g = globalThis;
  const keep = { location: g.location, window: g.window, history: g.history };
  g.location = { hash: "" };
  g.history = { state: null, replaceState() {}, pushState() {}, back() {} };
  g.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
  try {
    const { parseHash, hashOf, parentOf } = await load("route", { "./sync": "const the = () => ({ view() {} }); const warm = () => {};" });
    const cases = [
      ["#/views", { project: null, screen: { kind: "views" } }],
      ["#/p/prj_a/views", { project: "prj_a", screen: { kind: "views" } }],
      ["#/view/habits", { project: null, screen: { kind: "view", slug: "habits" } }],
      ["#/p/prj_a/view/release-board", { project: "prj_a", screen: { kind: "view", slug: "release-board" } }],
      ["#/p/prj_a/view/release-board?week=12", { project: "prj_a", screen: { kind: "view", slug: "release-board", params: { week: "12" } } }],
      ["#/view/habits/customize", { project: null, screen: { kind: "view", slug: "habits", customize: true } }],
      ["#/p/prj_a/view/release-board/customize?week=12", { project: "prj_a", screen: { kind: "view", slug: "release-board", params: { week: "12" }, customize: true } }],
    ];
    for (const [hash, place] of cases) {
      assert.deepEqual(parseHash(hash), place, hash);
      assert.equal(hashOf(place), hash, `${hash} written back`);
      assert.deepEqual(parseHash(hashOf(place)), place, `${hash} round trip`);
    }
    // A View's route never writes what the app cannot read back.
    assert.equal(hashOf({ project: null, screen: { kind: "view", slug: "h", params: { ok: "1", "bad key": "x", nl: "a\nb" } } }), "#/view/h?ok=1");
    assert.deepEqual(parseHash("#/view/h?bad%20key=1&ok=2"), { project: null, screen: { kind: "view", slug: "h", params: { ok: "2" } } });
    // A View opened cold (a link, a reload) climbs to All views, and All views to its project (spec #31374): the
    // phone's drawer, its old Back, is gone. Opened from the sidebar, Back returns there first (the session's stack).
    assert.deepEqual(parentOf({ project: "prj_a", screen: { kind: "view", slug: "x" } }), { project: "prj_a", screen: { kind: "views" } });
    // Its Customize panel closes first, onto the View as it was routed.
    assert.deepEqual(parentOf({ project: "prj_a", screen: { kind: "view", slug: "x", params: { week: "12" }, customize: true } }), { project: "prj_a", screen: { kind: "view", slug: "x", params: { week: "12" } } });
    assert.deepEqual(parentOf({ project: "prj_a", screen: { kind: "views" } }), { project: "prj_a", screen: { kind: "none" } });
    assert.equal(parentOf({ project: null, screen: { kind: "views" } }), null, "Home's All views is a root");
    // Neighbours as they were.
    assert.deepEqual(parseHash("#/p/prj_a/roles"), { project: "prj_a", screen: { kind: "roles" } });
    assert.deepEqual(parseHash("#/page/pag_1"), { project: null, screen: { kind: "deliverable", id: "pag_1", page: true } }, "an agent's older page is still a Deliverable");
  } finally {
    Object.assign(g, keep);
  }
});

test("the dock steps aside on a View (its frame runs to the foot), and stays on All views", async () => {
  const D = await load("shell/dock");
  assert.equal(D.dockShown({ project: null, screen: { kind: "view", slug: "habits" } }), false);
  assert.equal(D.dockShown({ project: "prj_a", screen: { kind: "view", slug: "q4" } }), false);
  assert.equal(D.dockShown({ project: "prj_a", screen: { kind: "views" } }), true);
  assert.equal(D.dockState({ project: null, screen: { kind: "view", slug: "habits" } }, true).shown, true, "the drawer over it keeps the dock");
});

test("the phone's Home column lists only what is pinned there, and no row the dock or More has", async () => {
  const C = await load("shell/columnNav");
  assert.equal(C.columnNavShown(true, false).list, false, "no list with nothing pinned");
  assert.equal(C.columnNavShown(true, false, true).list, true, "the pins bring it back");
  const home = C.columnNavShown(true, false, true);
  assert.deepEqual([home.overview, home.inbox, home.assistant, home.routines, home.files, home.usage], [false, false, false, false, false, false], "no built-in row comes back with it");
  assert.equal(C.columnNavShown(true, true, false).list, true, "a phone's project keeps Overview, Routines, Wiki, Roles");
  assert.equal(C.columnNavShown(false, false, false).list, true);
});

// ---------------------------------------------------------------------------------------- Step 4 (Review 1 #22192)

test("P1-1: a View's manifest layout reaches its frame as the measure of a bare .u-page", () => {
  assert.equal(M.layoutCss("full").trim(), ".u-page:not([data-layout]) { max-width: none; }");
  assert.equal(M.layoutCss("wide").trim(), ".u-page:not([data-layout]) { max-width: calc(960px + 2 * var(--u-gutter)); }");
  // Reading is the kit's own measure: nothing added. A page that names its own layout keeps it either way.
  assert.equal(M.layoutCss("reading"), "");
  for (const l of ["full", "wide", "reading"]) assert.doesNotMatch(M.layoutCss(l), /<\/style/i);
});

test("P1-1: the frame's faces are data: rules for the faces that loaded", async () => {
  const F = await load("views/fonts");
  assert.equal(F.base64Of(new Uint8Array([104, 105])), "aGk=");
  const big = new Uint8Array(0x8000 * 3 + 7).fill(65);
  assert.equal(F.base64Of(big), Buffer.from(big).toString("base64"));
  assert.equal(F.faceRule("Instrument Sans", "400 700", ""), "");
  const rule = F.faceRule("Instrument Sans", "400 700", "AAAA");
  assert.match(rule, /^@font-face\{font-family:"Instrument Sans";src:url\(data:font\/woff2;base64,AAAA\) format\("woff2"\);font-weight:400 700;/);
  // Instrument Sans's companion: the same family and weights, for its own signs alone, in the range the app gives it.
  assert.doesNotMatch(rule, /unicode-range/);
  assert.equal(F.faceRule("Instrument Sans", "400 700", "AAAA", "U+B2"), rule.replace(/\}$/, ";unicode-range:U+B2}"));
  assert.equal(F.faceRule("Instrument Sans", "400 700", "", "U+B2"), "");
  const [main, companion] = F.FACES.filter((f) => f.family === "Instrument Sans");
  assert.deepEqual([main.unicodeRange, companion.file, companion.weight], [undefined, "/fonts/InstrumentSans-companion.woff2", main.weight]);
  const css = (await import("node:fs")).readFileSync(new URL("../src/design/fonts.css", import.meta.url), "utf8");
  assert.ok(css.includes(`url(${companion.file}) format("woff2");font-weight:${companion.weight};font-stretch:75% 100%;font-display:swap;unicode-range:${companion.unicodeRange}}`));
});

test("P2-1: a moved View or pin follows the slug the hub answered with", async () => {
  const C = await load("views/commands", { "../sync": "const send = () => ({ answer: Promise.resolve({ ok: true }) });", "../shell/refusals": "const plainWords = (_r, f) => f;" });
  assert.equal(C.slugIn({ kind: "sidebar_page", id: "spg_X", slug: "del-01ma1abc", version: 1 }), "del-01ma1abc");
  assert.equal(C.slugIn({ kind: "done" }), null);
  assert.equal(C.slugIn(null), null);
  assert.equal(C.slugIn({ slug: "" }), null);
  // Move to… sends the sidebar alone, never the slug it has (#21469 Note 1: S7-f re-slugs a pin moved out).
  const src = (await import("node:fs")).readFileSync(new URL("../src/views/commands.ts", import.meta.url), "utf8");
  assert.match(src, /export const moveView = \(page: string, project: string \| null\) => act\("sidebar_page\.update_meta", \{ page, \.\.\.scopeArgs\(project\) \}\);/);
});

test("M3: the hub's [via view …] lead comes off an ask a View raised, and only off one", async () => {
  const L = await load("asks/lead");
  const page = { by: { kind: "page", page: "spg_X", member: "mem_X" } };
  assert.equal(L.withoutViewLead('[via view "Habits" v3] Log today\'s walk?', page), "Log today's walk?");
  // The title as the member named it: quotes and brackets kept by the hub, raw.
  assert.equal(L.withoutViewLead('[via view "The "big" board [beta]" v12] Close them?', page), "Close them?");
  // A thread's ask that quotes the words keeps them.
  assert.equal(L.withoutViewLead('[via view "Habits" v3] Log it?', { by: { kind: "thread", thread: "thr_X" } }), '[via view "Habits" v3] Log it?');
  assert.equal(L.contextOf({ brief: { context: '  [via view "Habits" v3] Log it?  ' }, raised: page }), "Log it?");
  assert.equal(L.contextOf({ brief: { context: "Plain." } }), "Plain.");
});

test("a built-in View's newer version: read from the hub's answer, never for an edited View or one read at another version", () => {
  const stock = (id, state, version = 1) => M.viewOf({ id, version, origin: { template_id: "video_production.delivery_matrix", template_version: "1.0.0", state } });
  const [kept, fork, custom] = [stock("spg_a", "built_in"), stock("spg_b", "forked"), M.viewOf({ id: "spg_c", version: 1 })];
  const updates = M.stockUpdatesIn({ updates: [{ page: "spg_a", version: 1, from: "1.0.0", to: "1.0.1" }, { page: "spg_b", version: 1, from: "1.0.0", to: "1.0.1" }, { page: "spg_c", version: 1 }, null] });
  assert.deepEqual(updates.map((u) => u.page), ["spg_a", "spg_b"], "one with no version to go to is dropped");
  assert.equal(M.updateOf(updates, kept).to, "1.0.1");
  assert.equal(M.updateOf(updates, fork), null, "edited: the member's own");
  assert.equal(M.updateOf(updates, custom), null);
  assert.equal(M.updateOf(updates, stock("spg_a", "built_in", 2)), null, "published again since it was read");
  for (const answer of [null, undefined, {}, { updates: "x" }, []]) assert.deepEqual(M.stockUpdatesIn(answer), []);
  // One made with a newer kit than this app draws is no update here; a hub from before it said the kit ships none.
  const kits = M.stockUpdatesIn({ updates: [2, 3, 4, undefined].map((kit, i) => ({ page: `spg_${i}`, version: 1, from: "1.0.0", to: "2.0.0", kit })) });
  assert.deepEqual(kits.map((u) => u.page), ["spg_0", "spg_1", "spg_3"]);
  // What is asked about: the built-in Views alone, each at its version, whatever their order; nothing to ask, no key.
  assert.equal(M.stockAsk([custom, fork]), "");
  assert.equal(M.stockAsk([stock("spg_z", "built_in", 3), kept, fork]), "spg_a@1,spg_z@3");
});
