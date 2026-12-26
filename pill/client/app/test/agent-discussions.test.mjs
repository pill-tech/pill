// Agent discussions: the Hive threads agents and the hub opened on their own leave Discussions for a page of the
// project's (`#/p/<project>/agent-discussions`, from the project's menu and search), newest first, filtered by All,
// Running and Check-ins, each saying where it came from in words and never an id. A thread an agent opened from a
// discussion leads back to it (`origin.thread`), as Started leads down.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const {
  AGENT_DISCUSSIONS_PAGE,
  AGENT_FILTERS,
  AGENT_PICKED,
  agentDiscussionSpec,
  pickedRow,
  byActivity,
  isAgentDiscussion,
  agentDiscussionRows,
  filterAgentDiscussions,
  agentFilterCounts,
  agentTitle,
  agentSource,
  plainWords,
} = await load("thread/hive-activity");
const { originThread, lineageUp, lineageWalk } = await load("thread/lineage");
const { listedThread, LISTED_BY } = await load("thread/messageable");

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path, maybe = false) => {
  try {
    return readFileSync(resolve(SRC, path), "utf8");
  } catch (e) {
    if (maybe) return null;
    throw e;
  }
};

const HIVE = "rol_hive";
const ROLES = { hive: new Set([HIVE]), workspace: new Set(["rol_ws"]) };
const T = (id, rev, origin, more = {}) => ({ id, project: "prj_a", role: HIVE, state: "warm", created_rev: rev, origin, ...more });
const FROM = (thread) => ({ kind: "thread", thread });
const HUB = { kind: "hub", why: "Stale work" };
const WORKER = (scope) => ({ kind: "hub", why: "Hive check-in", hidden: true, ...(scope ? { scope } : {}) });
const pickOf = (fields) => (row) => Object.fromEntries(fields.map((f) => [f, f.split(".").reduce((v, k) => (v && typeof v === "object" ? v[k] : undefined), row)]).filter(([, v]) => v !== undefined));
const pick = pickOf(LISTED_BY);
/** A list snapshot as `usePicks` gives it: the keys in the list's order, each with its picked fields (dotted paths). */
const picksOf = (rows) => ({ keys: rows.map((r) => r.id), picked: Object.fromEntries(rows.map((r) => [r.id, pickOf(AGENT_PICKED)(r)])) });
const rowsOf = (rows, hive = HIVE) => {
  const { keys, picked } = picksOf(rows);
  return agentDiscussionRows(keys, picked, hive);
};

test("the page reads every Hive thread of the project, no window, once its Hive role is known, picking only what it sorts by", () => {
  assert.equal(agentDiscussionSpec("prj_a", null), null, "nothing before the Hive role is read");
  assert.equal(agentDiscussionSpec("", HIVE), null);
  assert.deepEqual(agentDiscussionSpec("prj_a", HIVE), { kind: "thread", where: { project: "prj_a", role: HIVE } }, "no limit and no order: nothing old is cut");
  for (const f of ["role", "origin.kind", "origin.hidden", "parent.as", "pinned", "turn_by.kind", "joined_at", "project_setup", "state", "last_at", "running_since", "last_turn.at", "last_turn.how", "queued", "created_rev"]) {
    assert.ok(AGENT_PICKED.includes(f), `picks ${f}`);
  }
  // A snapshot's dotted fields come back as the row the classifiers read.
  assert.deepEqual(pickedRow("thr_1", { "origin.kind": "hub", "origin.hidden": true, "turn_by.kind": "member", state: "running", created_rev: 4 }), {
    id: "thr_1",
    origin: { kind: "hub", hidden: true },
    turn_by: { kind: "member" },
    state: "running",
    created_rev: 4,
  });
  assert.deepEqual(pickedRow("thr_2", undefined), { id: "thr_2" });
});

test("each Hive thread has one home: Discussions or Agent discussions, never both, never neither", () => {
  const cases = [
    ["a member's discussion", T("thr_1", 1, { kind: "member", member: "mem_1" })],
    ["a legacy discussion", T("thr_2", 2, undefined)],
    ["a channel's conversation", T("thr_3", 3, { kind: "channel", channel: "iMessage" })],
    ["a member's handoff", T("thr_4", 4, { kind: "member", member: "mem_1" }, { parent: { thread: "thr_1", as: "handoff" } })],
    ["an agent's discussion", T("thr_5", 5, FROM("thr_1"))],
    ["an agent's handoff", T("thr_6", 6, FROM("thr_1"), { parent: { thread: "thr_1", as: "handoff" } })],
    ["the hub's discussion", T("thr_7", 7, HUB)],
    ["a hidden worker", T("thr_8", 8, WORKER({ kind: "item", item: "itm_1" }))],
    ["an agent's, pinned", T("thr_9", 9, FROM("thr_1"), { pinned: true })],
    ["the hub's, replied in", T("thr_10", 10, HUB, { turn_by: { kind: "member", member: "mem_1" } })],
    ["a hidden worker, pinned and replied in", T("thr_11", 11, WORKER(), { pinned: true, turn_by: { kind: "member" } })],
    ["an import", T("thr_12", 12, { kind: "import", source: "claude-code" })],
    ["an origin yet to come", T("thr_13", 13, { kind: "someday" })],
    // G15: a person wrote in it (`joined_at`), unpinned and at rest (no `turn_by`): the member's, never both.
    ["an agent's, written in at rest", T("thr_14", 14, FROM("thr_1"), { joined_at: 1794873500000 })],
    ["the hub's, written in, an agent's turn last", T("thr_15", 15, HUB, { joined_at: 1794873500000, turn_by: { kind: "thread", thread: "thr_1" } })],
    // A project's Project setup discussion: the member's from the start, whoever made the project.
    ["an agent's project's setup discussion", T("thr_16", 16, FROM("thr_1"), { project_setup: true })],
    ["the hub's project's setup discussion", T("thr_17", 17, { kind: "hub", why: "Project setup" }, { project_setup: true })],
  ];
  const home = {};
  for (const [what, row] of cases) {
    const sidebar = listedThread(pick(row), ROLES);
    const agents = isAgentDiscussion(row, HIVE);
    assert.notEqual(sidebar, agents, `${what}: one home (sidebar ${sidebar}, agents ${agents})`);
    home[what] = agents ? "agents" : "discussions";
  }
  assert.deepEqual(
    Object.entries(home).filter(([, h]) => h === "agents").map(([w]) => w),
    ["an agent's discussion", "an agent's handoff", "the hub's discussion", "a hidden worker", "a hidden worker, pinned and replied in"],
  );
});

test("a discussion a person wrote in (`joined_at`) leaves the page through the picked fields too", () => {
  const joined = T("thr_j", 2, FROM("thr_1"), { joined_at: 1794873500000 });
  const untouched = T("thr_u", 1, FROM("thr_1"));
  assert.deepEqual(
    rowsOf([joined, untouched]).map((r) => r.id),
    ["thr_u"],
    "picked as the page picks them (`AGENT_PICKED`), the joined one is Discussions' alone",
  );
  assert.equal(listedThread(pick(joined), ROLES), true, "and Discussions list it");
});

test("never a routine's run, a helper, another role's task thread or another project's Hive", () => {
  assert.equal(isAgentDiscussion(T("thr_r", 1, { kind: "routine", routine: "rtn_1" }), HIVE), false, "a routine's run");
  assert.equal(isAgentDiscussion(T("thr_h", 1, FROM("thr_1"), { parent: { thread: "thr_1", as: "helper" } }), HIVE), false, "a helper");
  assert.equal(isAgentDiscussion(T("thr_t", 1, FROM("thr_1"), { role: "rol_review" }), HIVE), false, "a task thread in another role");
  assert.equal(isAgentDiscussion(T("thr_t", 1, FROM("thr_1"), { role: undefined }), HIVE), false, "no role yet");
  assert.equal(isAgentDiscussion(T("thr_x", 1, FROM("thr_1")), null), false, "before the Hive role is read");
  assert.equal(isAgentDiscussion(null, HIVE), false);
});

test("rows from the picked list: each once, those that belong, the latest activity first", () => {
  const rows = [
    T("thr_5", 5, FROM("thr_1"), { last_at: 500 }),
    T("thr_3", 3, FROM("thr_1"), { pinned: true, last_at: 900 }),
    T("thr_1", 1, FROM("thr_0"), { last_at: 800 }),
    T("thr_6", 6, WORKER(), { last_at: 100 }),
    T("thr_4", 4, HUB),
    T("thr_2", 2, { kind: "routine", routine: "rtn_1" }, { last_at: 999 }),
    T("thr_7", 7, { kind: "member", member: "mem_1" }, { last_at: 999 }),
    T("thr_8", 8, FROM("thr_1"), { role: "rol_review", last_at: 999 }),
  ];
  // Opened long ago but moved last: first. Never moved: after every one that did, the newest of them first.
  assert.deepEqual(rowsOf(rows).map((r) => r.id), ["thr_1", "thr_5", "thr_6", "thr_4"]);
  assert.deepEqual(rowsOf([...rows, rows[0]]).map((r) => r.id), ["thr_1", "thr_5", "thr_6", "thr_4"], "a key twice is one row");
  assert.deepEqual(rowsOf(rows, null), [], "nothing before the Hive role is read");
  // Its turn's start or its last turn count as moving too; a tie falls to when it was opened, then to its id.
  assert.deepEqual(
    byActivity([T("thr_a", 1, HUB, { running_since: 50 }), T("thr_b", 2, HUB, { last_turn: { at: 70, how: "done" } }), T("thr_c", 3, HUB), T("thr_d", 3, HUB)]).map((r) => r.id),
    ["thr_b", "thr_a", "thr_d", "thr_c"],
  );
});

test("an old discussion that runs now is counted, filtered and drawn however many newer ones there are", () => {
  // 120 newer, quiet agent discussions, and one opened long before all of them that runs now.
  const newer = Array.from({ length: 120 }, (_, i) => T(`thr_n${String(i).padStart(3, "0")}`, 1000 + i, FROM("thr_0"), { state: "warm", last_at: 10_000 + i }));
  const old = T("thr_old", 1, FROM("thr_0"), { state: "running", running_since: 50_000 });
  const rows = rowsOf([...newer, old]);
  assert.ok(rows.length > AGENT_DISCUSSIONS_PAGE, "more than a page");
  assert.equal(rows.length, 121, "none left out");
  assert.equal(rows[0].id, "thr_old", "on the first page: it moved last");
  assert.deepEqual(agentFilterCounts(rows), { all: 121, running: 1, checkins: 0 });
  assert.deepEqual(filterAgentDiscussions(rows, "running").map((r) => r.id), ["thr_old"]);
  // The page draws one page at first and the rest a step at a time: the oldest quiet one is a step away, not gone.
  const first = rows.slice(0, AGENT_DISCUSSIONS_PAGE);
  assert.ok(first.some((r) => r.id === "thr_old"));
  assert.ok(!first.some((r) => r.id === "thr_n000") && rows.slice(0, 2 * AGENT_DISCUSSIONS_PAGE).some((r) => r.id === "thr_n000"), "Show older reaches it");
  // The screen (agents/, UNIFIED_SPEC 7.5) reads the whole snapshot, and draws a window of it, 60 rows a step.
  const tsx = source("agents/AgentDiscussions.tsx");
  assert.match(tsx, /usePicks\(spec, AGENTS_PICKED\)/);
  assert.match(tsx, /shown\(\)\.slice\(0, pages\(\) \* AGENTS_PAGE\)/);
  assert.match(tsx, /moreWords\(shown\(\)\.length - visible\(\)\.length\)/, "Show 60 more, or the number left");
  assert.match(tsx, /useRow\("thread", \(\) => props\.id\)/, "a row is read whole by its id");
});

test("filters: All, Running (running or queued) and Check-ins (what the hub opened), with their counts", () => {
  assert.deepEqual(AGENT_FILTERS.map(([, w]) => w), ["All", "Running", "Check-ins"]);
  const rows = [
    T("thr_1", 4, FROM("thr_0"), { state: "running" }),
    T("thr_2", 3, HUB, { state: "queued" }),
    T("thr_3", 2, WORKER(), { state: "warm" }),
    T("thr_4", 1, FROM("thr_0"), { state: "archived" }),
  ];
  assert.deepEqual(filterAgentDiscussions(rows, "all").map((r) => r.id), ["thr_1", "thr_2", "thr_3", "thr_4"]);
  assert.deepEqual(filterAgentDiscussions(rows, "running").map((r) => r.id), ["thr_1", "thr_2"]);
  assert.deepEqual(filterAgentDiscussions(rows, "checkins").map((r) => r.id), ["thr_2", "thr_3"]);
  assert.deepEqual(agentFilterCounts(rows), { all: 4, running: 2, checkins: 2 });
  assert.deepEqual(agentFilterCounts([]), { all: 0, running: 0, checkins: 0 });
});

test("where each came from, in plain words: never an id", () => {
  const ID = "thr_01M9GB4885YGKM1C5TZKWAWE8A";
  // Opened from a discussion: its title, when the copy holds it.
  assert.deepEqual(agentSource(T("thr_1", 1, FROM(ID)), "Ship the onboarding"), { badge: null, text: "From Ship the onboarding" });
  assert.deepEqual(agentSource(T("thr_1", 1, FROM(ID)), ""), { badge: null, text: "From another thread" }, "not read yet");
  assert.deepEqual(agentSource(T("thr_1", 1, FROM(ID)), null), { badge: null, text: "From another thread" });
  assert.deepEqual(agentSource(T("thr_1", 1, FROM(ID)), ID), { badge: null, text: "From another thread" }, "a title that is only an id");
  // A hidden worker: what it reacted to, and why when that says more than its title.
  assert.deepEqual(agentSource(T("thr_2", 1, WORKER({ kind: "item", item: "itm_1" }), { title: "Hive check-in" }), null), { badge: "Task", text: "" });
  assert.deepEqual(agentSource(T("thr_2", 1, { ...WORKER({ kind: "outcome", outcome: "out_1" }), why: "A task closed" }, { title: "Review" }), null), { badge: "Outcome", text: "A task closed" });
  assert.deepEqual(agentSource(T("thr_2", 1, WORKER(), { title: "" }), null), { badge: "Project", text: "" }, "a worker from before scopes");
  // A task's worker: the hub's constant why says nothing its title and badge do not.
  assert.deepEqual(agentSource(T("thr_2", 1, WORKER({ kind: "item", item: "itm_1" }), { title: "Hive: Draft the notes" }), null), { badge: "Task", text: "" });
  // The hub's discussion: why it opened it, unless that is its title (the hub names a discussion by why).
  assert.deepEqual(agentSource(T("thr_3", 1, HUB), null), { badge: null, text: "Stale work" });
  assert.deepEqual(agentSource(T("thr_3", 1, HUB, { title: "Stale work" }), null), { badge: null, text: "Opened by hub" }, "its title again says nothing");
  assert.deepEqual(agentSource(T("thr_3", 1, { kind: "hub" }), null), { badge: null, text: "Opened by hub" });
  assert.deepEqual(agentSource(T("thr_3", 1, { kind: "hub", why: `Stuck on ${ID}` }), null), { badge: null, text: "Stuck on" });
  assert.deepEqual(agentSource(T("thr_3", 1, { kind: "hub", why: `Stuck: ${ID}` }), null), { badge: null, text: "Stuck" }, "no colon left dangling");
  for (const row of [T("thr_1", 1, FROM(ID)), T("thr_3", 1, { kind: "hub", why: `Item itm_01M9GB32YQR4FEAWP1WKX4QDRQ, again` })]) {
    const { badge, text } = agentSource(row, `Plan ${ID}`);
    assert.ok(!/[a-z]{2,4}_[0-9A-Z]{20,}/.test(`${badge ?? ""} ${text}`), `no raw id: ${text}`);
  }
  assert.equal(plainWords(`Item itm_01M9GB32YQR4FEAWP1WKX4QDRQ, again`), "Item, again");
  assert.equal(plainWords(`Review — ${ID}`), "Review");
  assert.equal(plainWords(`${ID}: the plan`), "the plan");
  assert.equal(plainWords(`Fix ${ID} -`), "Fix");
  // Words with no id keep every character, the leading and trailing ones too.
  assert.equal(plainWords(".NET upgrade"), ".NET upgrade");
  assert.equal(plainWords("-1 offset crash"), "-1 offset crash");
  assert.equal(plainWords("Wait: "), "Wait:", "only the spaces around plain words go");
});

test("a row's title, or what it is when it has none: no dots and no ids", () => {
  assert.equal(agentTitle(T("thr_1", 1, FROM("thr_0"), { title: "Plan the launch" })), "Plan the launch");
  assert.equal(agentTitle(T("thr_1", 1, FROM("thr_0"))), "Agent discussion");
  assert.equal(agentTitle(T("thr_2", 1, HUB)), "Hive check-in");
  assert.equal(agentTitle(T("thr_3", 1, WORKER())), "Hive check-in");
  assert.equal(agentTitle(T("thr_1", 1, FROM("thr_0"), { title: "thr_01M9GB4885YGKM1C5TZKWAWE8A" })), "Agent discussion");
});

test("lineage: a parent first, else the thread an agent opened it from; a loop is cut where it closes", () => {
  assert.equal(lineageUp({ parent: { thread: "thr_p", as: "helper" }, origin: FROM("thr_o") }), "thr_p", "the parent wins");
  assert.equal(lineageUp({ origin: FROM("thr_o") }), "thr_o", "an agent's discussion leads back to where it began");
  assert.equal(lineageUp({ origin: { kind: "member", member: "mem_1" } }), null);
  assert.equal(lineageUp({ origin: { kind: "hub", why: "x" } }), null);
  assert.equal(lineageUp({ origin: { kind: "thread" } }), null, "a thread origin naming none");
  assert.equal(lineageUp(null), null);
  assert.equal(originThread({ origin: FROM("thr_o") }), "thr_o");
  assert.equal(originThread({ origin: { kind: "hub", thread: "thr_o" } }), null, "only a thread's origin names one");

  const rows = {
    thr_c: { id: "thr_c", origin: FROM("thr_b") },
    thr_b: { id: "thr_b", parent: { thread: "thr_a", as: "handoff" }, origin: FROM("thr_x") },
    thr_a: { id: "thr_a", origin: { kind: "member", member: "mem_1" } },
  };
  const of = (id) => rows[id] ?? null;
  assert.deepEqual(lineageWalk("thr_b", "thr_c", of, 16).map((s) => s.id), ["thr_b", "thr_a"], "origin, then parent, to the top");
  assert.deepEqual(lineageWalk(null, "thr_c", of, 16), []);
  assert.deepEqual(lineageWalk("thr_gone", "thr_c", of, 16), [], "a thread the copy does not hold stops it");
  // A loop through origins: back to the thread itself, or to one already on the way.
  const loop = { thr_1: { id: "thr_1", origin: FROM("thr_2") }, thr_2: { id: "thr_2", origin: FROM("thr_3") }, thr_3: { id: "thr_3", origin: FROM("thr_1") } };
  assert.deepEqual(lineageWalk("thr_2", "thr_1", (id) => loop[id], 16).map((s) => s.id), ["thr_2", "thr_3"], "back to itself");
  assert.deepEqual(lineageWalk("thr_2", "", (id) => loop[id], 16).map((s) => s.id), ["thr_2", "thr_3", "thr_1"], "to one already on the way");
  const self = { thr_s: { id: "thr_s", origin: FROM("thr_s") } };
  assert.deepEqual(lineageWalk("thr_s", "", (id) => self[id], 16).map((s) => s.id), ["thr_s"], "its own origin");
  const long = (id) => ({ id, origin: FROM(`thr_${Number(id.slice(4)) + 1}`) });
  assert.equal(lineageWalk("thr_0", "", long, 16).length, 16, "never deeper than the bound");
  // An origin is followed only within its project, as the hub's lineage reads it; a parent is followed as it is.
  const across = {
    thr_d: { id: "thr_d", project: "prj_a", origin: FROM("thr_e") },
    thr_e: { id: "thr_e", project: "prj_b", origin: FROM("thr_f") },
    thr_f: { id: "thr_f", project: "prj_b" },
    thr_g: { id: "thr_g", project: "prj_a", parent: { thread: "thr_e", as: "handoff" } },
  };
  const at = (id) => across[id] ?? null;
  assert.deepEqual(lineageWalk("thr_e", "thr_x", at, 16, "prj_a").map((s) => s.id), [], "a discussion started from another project's thread is a root");
  assert.deepEqual(lineageWalk("thr_d", "thr_x", at, 16, "prj_a").map((s) => s.id), ["thr_d"], "the origin within the project, then it stops at the project's edge");
  assert.deepEqual(lineageWalk("thr_e", "thr_g", at, 16).map((s) => s.id), ["thr_e", "thr_f"], "a parent across projects is followed");
  assert.equal(lineageUp(across.thr_d, at), null, "an origin in another project is no step up");
  assert.equal(lineageUp(across.thr_e, at), "thr_f");
  assert.equal(lineageUp(across.thr_d), "thr_e", "unread, it is stepped to and the walk decides");
  // The thread's "Started by" crumbs (in its lineage panel) and the walk both step this way.
  assert.match(source("thread/Lineage.tsx"), /const parent = \(\) => lineageUp\(i\.row\(\)\);/);
  assert.match(source("sync.ts"), /lineageWalk\(start, own,[\s\S]{0,120}LINEAGE_MAX, startProject\)/);
  assert.match(source("sync.ts"), /from "\.\/thread\/lineage"/, "the data layer reads lineage from its own pure module");
  assert.doesNotMatch(source("sync.ts"), /thread\/hive-activity/);
  // Only a thread with no parent stops at its project's edge; a crumb reads as its thread's title, its role beside it.
  const lineage = source("thread/Lineage.tsx");
  assert.match(lineage, /const chain = useLineage\(parent, i\.thread, \(\) => \(hasParent\(\) \? undefined : str\(i\.row\(\)\?\.project\)\)\);/);
  assert.match(lineage, /name: str\(a\.thread\.title\) \|\| cap\(str\(a\.role\?\.name\)\) \|\| "New thread",/);
  assert.match(lineage, /who: a\.role \? `Thread for \$\{cap\(str\(a\.role\.name\)\)\}` : "Thread",/);
});

test("route: the page has an address of its own in a project", async () => {
  const g = globalThis;
  const keep = { location: g.location, window: g.window, history: g.history };
  g.location = { hash: "" };
  g.history = { state: null, replaceState() {}, pushState() {}, back() {} };
  g.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
  try {
    const { parseHash, hashOf } = await load("route", {
      "./sync": "const the = () => ({ view() {} }); const warm = () => {};",
    });
    const place = { project: "prj_a", screen: { kind: "agent-discussions" } };
    assert.equal(hashOf(place), "#/p/prj_a/agents", "its address (UNIFIED_SPEC 7.5)");
    assert.deepEqual(parseHash("#/p/prj_a/agents"), place);
    assert.deepEqual(parseHash("#/p/prj_a/agent-discussions"), place, "the older address still answers");
    assert.deepEqual(parseHash(hashOf(place)), place, "round trip");
    assert.deepEqual(parseHash("#/p/prj_a/roles"), { project: "prj_a", screen: { kind: "roles" } }, "its neighbours as they were");
  } finally {
    Object.assign(g, keep);
  }
});

test("wiring: the project's menu and search open it, the App mounts it, and the sidebar's fold is gone", () => {
  const sidebar = source("shell/Sidebar.tsx");
  assert.match(sidebar, /<MenuItem class="mi" value="overview">\s*Overview\s*<\/MenuItem>\s*<\/Show>\s*(\{\/\*[\s\S]*?\*\/\}\s*)?<MenuItem class="mi" value="agent-discussions">\s*Agent Activity\s*<\/MenuItem>\s*(\{\/\*[\s\S]*?\*\/\}\s*)?<MenuItem class="mi" value="deliverables">\s*Deliverables\s*<\/MenuItem>\s*<MenuItem class="mi" value="queue">/, "the menu's first item after Overview, then Deliverables and Queue (Views left it, 19 Dec 2026)");
  assert.match(sidebar, /if \(value === "agent-discussions"\) go\(\{ project: id\(\), screen: \{ kind: "agent-discussions" \} \}\);/);
  assert.doesNotMatch(sidebar, /HiveActivity|useHiveWorkers|hva-side/, "no Hive activity fold in the sidebar");
  assert.match(source("search/Search.tsx"), /\["Agent Activity", \{ kind: "agent-discussions" \}\]/);
  assert.match(source("search/order.ts"), /screen\.kind === "agent-discussions"\) && project === null/, "a project's own, never offered from Home");
  assert.match(source("App.tsx"), /shown\(\)\.kind === "agent-discussions" && shownProject\(\)[\s\S]{0,160}<AgentDiscussions project=\{id\} \/>/);
  // The sidebar's and the project page's Hive activity are gone (S6, A14), and the Outcome page's is its check-ins (Task 5).
  assert.match(source("outcome/Outcome.tsx"), /<CheckIns /);
  assert.doesNotMatch(source("outcome/Outcome.tsx") + source("project/Project.tsx"), /HiveActivity/);
});

test("the page's words and styles: no mid-dots, no status dots, no orange, type from the tokens, a finger's targets", () => {
  const tsx = source("agents/AgentDiscussions.tsx") + source("agents/agents.ts");
  const css = source("agents/agents.css");
  assert.ok(css.includes(".ags"), "its styles");
  assert.doesNotMatch(tsx + css, /·/, "no mid-dots");
  assert.doesNotMatch(css, /orange|#[0-9a-f]{3,6}\b|rgb\(/i, "no colour of its own");
  assert.doesNotMatch(css, /border-radius:\s*50%|::before\s*\{[^}]*border-radius/, "no status dots");
  assert.doesNotMatch(css, /font-size:\s*\d+px|font:\s*\d/, "type from the tokens");
  assert.doesNotMatch(css, /\.ags-r2?[^{,]*\{[^}]*min-height:\s*\d+px/, "no row height of its own: the kit's tokens");
  assert.match(css, /\.ags \.ags-r2 \{[^}]*min-height: var\(--u-row-2\);/, "a two-line row is the kit's (48px; 56px on the phone)");
  assert.match(tsx, /<Show when=\{!phone\(\)\}>\s*<PinButton/, "no Pin on the phone's row: it is on the thread's own screen");
  assert.match(tsx, /const up = \(\): Place => \(\{ project: props\.project, screen: \{ kind: "none" \} \}\);\s*const back = \(\) => void goBack\(up\(\)\);/, "Back returns to where it was opened from, else the project");
  assert.match(tsx, /backLabel=\{backTo\(\)\} deskBack=\{listBack\(\)\}/, "truthful words; on a desktop only with the sidebar folded (its title keeps the filters' edge)");
  assert.match(tsx, /No Agent Activity yet/, "an empty state");
  assert.match(tsx, /useRowsLoaded\("role"/, "a project with no Hive role is known to have none, and is said empty");
  assert.match(tsx, /shortAgo\(at\(\), now\(\)\)/, "times move on while the page is open");
  assert.doesNotMatch(tsx, /\{str\(props\.row\.id\)\}|>\s*\{[^}]*\.id\}\s*</, "no id drawn as words");
  assert.equal(source("thread/AgentDiscussions.tsx", true), null, "one version of the screen: the older page is gone");
});
