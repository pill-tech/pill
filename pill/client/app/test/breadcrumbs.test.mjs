// The trail's rules (wiki ux/structured-breadcrumbs, "resolver"; `shell/breadcrumbs.ts`), run over rows handed to them:
// every kind of screen's trail, every pair that may be "opened under" another (holding, not holding, no longer known),
// loops, the cap, parents not on the device or gone, parents in another project, names that repeat, when a trail is drawn
// in each frame, and what folds in each room. No page: `route.ts` reads an address and a window stood in for.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

globalThis.location = { hash: "#/" };
globalThis.history = { state: null, length: 1, pushState() {}, replaceState() {}, go() {} };
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
const STUBS = {
  "./sync": "const the = () => ({ view() {} }), warm = () => {};",
  "../sync": "const the = () => ({ row: () => undefined, list: () => [] });",
};
const [B, R, H] = await loadMany(["shell/breadcrumbs", "route", "asks/historyOffered"], STUBS);
H.historyOfferedBy(() => true);

const P = (project, screen) => ({ project, screen });
const X = "prj_x";
const list = (project) => P(project, { kind: "none" });
const thr = (id, project = X, more = {}) => P(project, { kind: "thread", id, ...more });
const ask = (id, project = X) => P(project, { kind: "needs", ask: id });
const notice = (id, project = X) => P(project, { kind: "needs", notice: id });
const file = (id, project = X, more = {}) => P(project, { kind: "deliverable", id, ...more });
const task = (item, outcome = "out_1", project = X) => P(project, { kind: "outcome", id: outcome, item });
const wiki = (more, project = X) => P(project, { kind: "wiki", ...more });

/** Rows as a device holds them: `{ "thread a": {…} }`; a key left out is not held (null). */
function rowsOf(all = {}, more = {}) {
  const name = (kind, field) => (id) => all[`${kind} ${id}`]?.[field] ?? "";
  return {
    row: (kind, id) => (`${kind} ${id}` in all ? all[`${kind} ${id}`] : null),
    names: {
      project: name("project", "name"), thread: name("thread", "title"), outcome: name("outcome", "title"), item: name("item", "title"), ask: name("ask", "title"), notice: name("notice", "title"),
      routine: name("routine", "name"), contact: name("contact", "name"), view: (slug) => all[`view ${slug}`]?.title ?? "", run: (t, r) => all[`run ${t} ${r}`]?.task ?? "", deliverable: name("deliverable", "name"), ...more.names,
    },
    ...more,
    ...(more.names ? { names: { ...more.names } } : {}),
  };
}
const NAMES = { "project prj_x": { name: "Pill" }, "project prj_y": { name: "Router" } };
const labels = (trail) => trail.map((c) => c.label);
const trail = (p, rows = {}, under = null, more = {}) => B.trailOf(p, under, rowsOf({ ...NAMES, ...rows }, more));
const says = (p, rows, under, more) => labels(trail(p, rows, under, more));
/** A chain of threads `ids`, the first the top: each the next one's parent. */
const chain = (ids, project = X) => Object.fromEntries(ids.map((id, i) => [`thread ${id}`, { id, title: id.toUpperCase(), project, ...(i ? { parent: { thread: ids[i - 1] } } : {}) }]));

// ------------------------------------------------------------------ every kind of screen

test("every kind of screen: its trail, root first, never the screen itself", () => {
  const rows = {
    ...chain(["a", "b", "c"]),
    "thread r": { id: "r", title: "Digest run", project: null, origin: { kind: "routine", routine: "rtn_1" } },
    "thread m": { id: "m", title: "Chat", project: null, origin: { kind: "channel", channel: "ch", contact: "ctc_1" } },
    "thread w": { id: "w", title: "Assistant's", project: null, assistant: { contact_id: "ctc_1" } },
    "routine rtn_1": { name: "Nightly digest" },
    "contact ctc_1": { name: "Mara" },
    "outcome out_1": { title: "Breadcrumbs", project: X },
    "outcome out_2": { title: "Wave 1", project: X, parent: "out_1" },
    "node nod_1": { name: "Studio" },
  };
  const cases = [
    ["Home", list(null), []],
    ["a project", list(X), []],
    ["a discussion", thr("a"), ["Pill"]],
    ["a sub-agent", thr("c"), ["Pill", "A", "B"]],
    ["a run", thr("a", X, { run: "r1" }), ["Pill", "A"]],
    ["the phone's lineage", thr("b", X, { lineage: true }), ["Pill", "A", "B"]],
    ["a new discussion", P(X, { kind: "new" }), ["Pill"]],
    ["a routine's thread", thr("r", null), ["Routines", "Nightly digest"]],
    ["a channel's thread", thr("m", null), ["Assistant", "Mara"]],
    ["a contact's thread", thr("w", null), ["Assistant", "Mara"]],
    ["Home's Inbox", P(null, { kind: "needs" }), []],
    ["a project's Inbox", P(X, { kind: "needs" }), ["Pill"]],
    ["Inbox history", P(null, { kind: "needs", history: true }), ["Inbox"]],
    ["an ask", ask("ask_1", null), ["Inbox"]],
    ["a notice", notice("ntc_1", null), ["Inbox"]],
    ["an outcome", P(X, { kind: "outcome", id: "out_1" }), ["Pill"]],
    ["a sub-outcome", P(X, { kind: "outcome", id: "out_2" }), ["Pill", "Breadcrumbs"]],
    ["Other", P(X, { kind: "outcome", id: "other" }), ["Pill"]],
    ["a task", task("itm_1"), ["Pill", "Breadcrumbs"]],
    ["a sub-outcome's task", task("itm_1", "out_2"), ["Pill", "Breadcrumbs", "Wave 1"]],
    ["a task of Other", task("itm_1", "other"), ["Pill", "Other"]],
    ["a deliverable", file("del_1"), ["Pill"]],
    ["a wiki", wiki({}), ["Pill"]],
    ["a wiki doc", wiki({ slug: "architecture/deliverable-layer/hub-primitives" }), ["Pill", "Wiki", "Architecture", "Deliverable layer"]],
    ["a wiki folder", wiki({ folder: "architecture/sync" }), ["Pill", "Wiki", "Architecture"]],
    ["a contact's wiki doc", wiki({ contact: "ctc_1", slug: "diet" }, null), ["Assistant", "Mara", "Wiki"]],
    ["Files", P(null, { kind: "files" }), []],
    ["a folder", P(null, { kind: "files", node: "nod_1", path: "/Users/me" }), ["Files", "Studio", "/", "Users"]],
    ["routines at Home", P(null, { kind: "runs" }), []],
    ["a routine", P(null, { kind: "runs", id: "rtn_1" }), ["Routines"]],
    ["a project's routine", P(X, { kind: "runs", id: "rtn_1" }), ["Pill", "Routines"]],
    ["the board", P(X, { kind: "board" }), ["Pill"]],
    ["a channel", P(X, { kind: "board", channel: "waves" }), ["Pill", "Board"]],
    ["a post", P(X, { kind: "board", channel: "waves", post: "7" }), ["Pill", "Board", "waves"]],
    ["the views", P(X, { kind: "views" }), ["Pill"]],
    ["Home's views", P(null, { kind: "views" }), ["Home"]],
    ["a view", P(X, { kind: "view", slug: "burn" }), ["Pill", "Views"]],
    ["the Assistant", P(null, { kind: "assistant" }), []],
    ["a contact", P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" }), ["Assistant"]],
    ["a channel's setup", P(null, { kind: "assistant", tab: "lines", add: true }), ["Assistant"]],
    ["Settings", P(null, { kind: "settings-page" }), []],
    ["an area", P(null, { kind: "settings-page", area: "models" }), ["Settings"]],
    ["a page of an area", P(null, { kind: "settings-page", area: "models", path: ["claude-code"] }), ["Settings", "Models"]],
    ["a project's settings", P(null, { kind: "settings-page", area: "projects", path: [X] }), ["Settings"]],
    ["the In-app chat", P(null, { kind: "in-app" }), ["Home"]],
    ["the Terminal", P(null, { kind: "terminal" }), ["Home"]],
    ["Usage", P(null, { kind: "usage" }), []],
    ...["roles", "queue", "overview", "agent-discussions", "deliverables"].map((kind) => [kind, P(X, { kind }), ["Pill"]]),
    ["Home's roles", P(null, { kind: "roles" }), ["Home"]],
    ["a role's page", P(X, { kind: "roles", role: "rol_1" }), ["Pill", "Roles"]],
  ];
  for (const [what, p, want] of cases) {
    const got = trail(p, rows);
    assert.deepEqual(labels(got), want, what);
    assert.ok(!got.some((c) => c.key === R.hashOf(p)), `${what}: never itself`);
    assert.equal(new Set(got.map((c) => c.key)).size, got.length, `${what}: no address twice`);
  }
});

test("a pinned View stands under its project, any other under Views; a chat under its contact, which says its kind when the names repeat", () => {
  const view = P(X, { kind: "view", slug: "burn" });
  assert.deepEqual(says(view, {}, null, { pinned: (slug, project) => slug === "burn" && project === X }), ["Pill"]);
  assert.deepEqual(says(view, {}, null, { pinned: () => false }), ["Pill", "Views"]);
  assert.deepEqual(says(P(null, { kind: "chat", channel: "ch", contact: "ctc_1" }), { "contact ctc_1": { name: "Mara" } }), ["Assistant", "Contact"]);
});

test("a deliverable's thread, a run's way up: what its own screen says, each step with its name, then the rows go on", () => {
  const rows = chain(["a", "b"]);
  const said = (p) => (p.screen.kind === "deliverable" ? [{ to: thr("b") }] : p.screen.run === "r3" ? [{ to: thr("b", X, { run: "r2" }), label: "Audit" }, { to: thr("b", X, { run: "r1" }), label: "Survey" }, { to: thr("b") }] : null);
  assert.deepEqual(says(file("del_1"), rows, null, { said }), ["Pill", "A", "B"]);
  assert.deepEqual(says(thr("b", X, { run: "r3" }), rows, null, { said }), ["Pill", "A", "B", "Survey", "Audit"]);
  // A local step: no address, what it does kept.
  const run = () => {};
  const local = trail(P(null, { kind: "runs", id: "rtn_1" }), {}, null, { said: (p) => (p.screen.id ? [{ to: null, key: "form", label: "Nightly digest", run }, { to: P(null, { kind: "runs" }) }] : null) });
  assert.deepEqual(local.map((c) => [c.label, c.to && R.hashOf(c.to), c.run]), [["Routines", "#/runs", undefined], ["Nightly digest", null, run]]);
});

test("a thread's `/lineage` says its project's list off the phone: its row's parent still stands above it", () => {
  const said = (p) => (p.screen.lineage ? [{ to: list(X) }] : null);
  assert.deepEqual(says(thr("b", X, { lineage: true }), chain(["a", "b"]), null, { said }), ["Pill", "A", "B"]);
});

// ------------------------------------------------------------------ threads: loops, the cap, missing, gone, other projects

test("a link that loops is cut where it loops, and the chain joins the project", () => {
  const loop = { "thread a": { id: "a", title: "A", project: X, parent: { thread: "b" } }, "thread b": { id: "b", title: "B", project: X, parent: { thread: "a" } }, "thread c": { id: "c", title: "C", project: X, parent: { thread: "b" } } };
  assert.deepEqual(says(thr("c"), loop), ["Pill", "A", "B"]);
  assert.deepEqual(says(thr("a"), loop), ["Pill", "B"]);
  const self = { "thread s": { id: "s", title: "S", project: X, parent: { thread: "s" } } };
  assert.deepEqual(says(thr("s"), self), ["Pill"], "its own parent");
  const outs = { "outcome out_1": { title: "One", project: X, parent: "out_2" }, "outcome out_2": { title: "Two", project: X, parent: "out_1" } };
  assert.deepEqual(says(P(X, { kind: "outcome", id: "out_1" }), outs), ["Pill", "Two"]);
});

test("16 screens above at most: the nearest", () => {
  const ids = Array.from({ length: 30 }, (_, i) => `t${i}`);
  const got = trail(thr("t29"), chain(ids));
  assert.equal(got.length, 16);
  assert.equal(got.at(-1).label, "T28");
  assert.equal(got[0].label, "T13");
  assert.equal(trail(thr("t15"), chain(ids)).length, 16, "15 threads and the project");
});

test("a parent not on the device: its crumb and link at once, by its kind, then its name in place; one the hub has no more is left out", () => {
  const rows = { "thread c": { id: "c", title: "C", project: X, parent: { thread: "b" } } };
  const got = trail(thr("c"), rows);
  assert.deepEqual(got.map((c) => [c.label, c.pending, c.key]), [["Pill", false, "#/p/prj_x"].map((v, i) => (i === 2 ? R.hashOf(list(X)) : v)), ["Thread", true, "#/p/prj_x/t/b"]]);
  assert.deepEqual(says(thr("c"), rows, null, { saidName: (p) => (p.screen.id === "b" ? "Step 1" : "") }), ["Pill", "Step 1"]);
  assert.deepEqual(says(thr("c"), rows, null, { gone: (id) => id === "b" }), ["Pill"]);
  assert.deepEqual(says(thr("zz"), {}), ["Pill"], "its own row not here: what its address says");
});

test("a parent in another project, or at Home: the trail starts at the topmost one's own scope", () => {
  const rows = { "thread home": { id: "home", title: "Weekend plans", project: null }, "thread c": { id: "c", title: "C", project: X, parent: { thread: "home" } } };
  const got = trail(thr("c"), rows);
  assert.deepEqual(labels(got), ["Home", "Weekend plans"]);
  assert.equal(R.hashOf(got[1].to), "#/t/home", "the parent's address is Home's, never the child's project");
  // A discussion opened from another project's thread is a root of its own there; one from its own project's stands under it.
  const from = (project) => ({ "thread o": { id: "o", title: "O", project }, "thread d": { id: "d", title: "D", project: X, origin: { kind: "thread", thread: "o" } } });
  assert.deepEqual(says(thr("d"), from("prj_y")), ["Pill"]);
  assert.deepEqual(says(thr("d"), from(X)), ["Pill", "O"]);
});

test("never an id: a name not known is its kind's word, and says it is pending", () => {
  const cases = [[thr("thr_01MAPVAQ3RS3BT14N8TRW98S6B", X, { run: "run_01MAPV" }), "Thread"], [file("del_1", X, { view: "compare" }), "Project"], [ask("ask_01MAPV"), "Inbox"], [task("itm_1", "out_01MAPV"), "Outcome"], [P(null, { kind: "runs", id: "rtn_1" }), "Routines"], [P(null, { kind: "chat", channel: "x", contact: "ctc_01MAPV" }), "Contact"], [P(null, { kind: "files", node: "nod_01MAPV", path: "/" }), "Machine"]];
  for (const [p, last] of cases) {
    const got = B.trailOf(p, null, rowsOf());
    assert.equal(got.at(-1).label, last, R.hashOf(p));
    for (const c of got) assert.doesNotMatch(c.label, /_[0-9A-Z]{4,}/, c.label);
  }
  assert.equal(B.trailOf(task("itm_1", "out_9"), null, rowsOf()).at(-1).pending, true);
});

test("the same words twice: the crumb before says its kind", () => {
  const rows = { "outcome out_1": { title: "Launch", project: X }, "outcome out_2": { title: "Launch", project: X, parent: "out_1" }, "item itm_1": { title: "Launch" } };
  assert.deepEqual(says(task("itm_1", "out_1"), rows), ["Pill", "Outcome"], "against the title");
  assert.deepEqual(says(P(X, { kind: "outcome", id: "out_2" }), rows), ["Pill", "Outcome"]);
  const same = { "thread a": { title: "Fix", project: X }, "thread b": { title: "Fix", project: X, parent: { thread: "a" } }, "thread c": { title: "Ship", project: X, parent: { thread: "b" } } };
  assert.deepEqual(says(thr("c"), same), ["Pill", "Thread", "Fix"], "against the next crumb");
});

test("a comparison or an open file is a way to see it, never a level", () => {
  assert.deepEqual(says(file("del_1", X, { view: "compare", compare: "rev_1" })), ["Pill"]);
  assert.deepEqual(says(P(null, { kind: "files", node: "n", path: "/a/b.md", view: "expanded" }), { "node n": { name: "Studio" } }), ["Files", "Studio", "/", "a"]);
  // Back with nothing behind it goes from a comparison to the file first, as it does today.
  assert.deepEqual(B.aboveOf(file("del_1", X, { view: "compare" }), null, rowsOf(NAMES)).map(R.hashOf), ["#/p/prj_x/deliverable/del_1", R.hashOf(list(X))]);
});

test("icons: the project's own, a fork for a thread another started, the sprite's for the rest; the root alone is a root", () => {
  const got = trail(thr("c"), chain(["a", "b", "c"]));
  assert.deepEqual(got.map((c) => c.icon), [{ kind: "project", id: X }, { kind: "sprite", i: "i-bubble" }, { kind: "sprite", i: "i-fork" }]);
  assert.deepEqual(got.map(B.isRootCrumb), [true, false, false]);
  const art = source("design/sprite.svg");
  for (const [, i] of source("shell/breadcrumbs.ts").matchAll(/"(i-[a-z-]+)"/g)) assert.ok(art.includes(`id="${i}"`), `${i} is drawn`);
});

// ------------------------------------------------------------------ opened under

const history = P(null, { kind: "needs", history: true });
const NEST = {
  ...chain(["a", "b"]),
  "ask ask_b": { title: "Sign-off", thread: "b", via: "h", for_hive: "k" },
  "ask ask_far": { title: "Far", thread: "z" },
  "thread z": { title: "Z", project: X },
  "thread h": { title: "Hive", project: X },
  "notice ntc_b": { title: "Done", thread: "b" },
  "notice ntc_from": { title: "Posted", from: { kind: "thread", thread: "b" } },
  "item itm_1": { title: "Step 1 task", claim: { thread: "b" }, past_claims: [{ thread: "old" }] },
  "thread old": { title: "Old", project: X },
  "outcome out_1": { title: "Crumbs", project: X },
  "thread d": { title: "Talk", project: X, ask: "ask_b" },
  "thread e": { title: "Else", project: X, ask: null },
};

test("opened under, every pair while it holds: the trail goes through what it was opened from", () => {
  const cases = [
    ["an ask from the thread that raised it", ask("ask_b"), thr("b"), ["Pill", "A", "B"]],
    ["from a thread above that one: through the one that raised it", ask("ask_b"), thr("a"), ["Pill", "A", "B"]],
    ["from the Hive thread that passed it on", ask("ask_b"), thr("h"), ["Pill", "A", "B"]],
    ["a notice from its thread", notice("ntc_b"), thr("b"), ["Pill", "A", "B"]],
    ["a notice a thread posted, about none", notice("ntc_from"), thr("b"), ["Pill", "A", "B"]],
    ["an ask from Inbox history", ask("ask_b", null), history, ["Inbox", "Inbox history"]],
    ["a notice from Inbox history", notice("ntc_b", null), history, ["Inbox", "Inbox history"]],
    ["a file from its ask", file("del_1"), ask("ask_b"), ["Pill", "Inbox", "Sign-off"]],
    ["a file from its notice", file("del_1"), notice("ntc_b"), ["Pill", "Inbox", "Done"]],
    ["the discussion of an ask", thr("d"), ask("ask_b"), ["Pill", "Inbox", "Sign-off"]],
    ["a new discussion of an ask", P(X, { kind: "new" }), ask("ask_b"), ["Pill", "Inbox", "Sign-off"]],
    ["a worker from its task", thr("b"), task("itm_1"), ["Pill", "Crumbs", "Step 1 task"]],
    ["a worker that had the task", thr("old"), task("itm_1"), ["Pill", "Crumbs", "Step 1 task"]],
    ["a thread from Agent Activity", thr("a"), P(X, { kind: "agent-discussions" }), ["Pill", "Agent Activity"]],
    ["a deliverable from their index", file("del_1"), P(X, { kind: "deliverables" }), ["Pill", "Deliverables"]],
  ];
  for (const [what, p, at, want] of cases) {
    assert.deepEqual(says(p, NEST, { at }), want, what);
    // The index and the lists are said by their openers, or by the pair itself; a row that says yes is recorded.
    if (p.screen.kind === "new") continue;
    assert.ok(B.underFor(p, { from: at, under: null, replace: false }, rowsOf(NEST)), `${what}: recorded`);
  }
});

test("opened under, while it does not hold: the default parent, and nothing is recorded", () => {
  const cases = [
    ["an ask of another thread", ask("ask_far"), thr("b"), ["Pill", "Inbox"]],
    ["a notice of another thread", notice("ntc_b"), thr("a"), ["Pill", "Inbox"]],
    ["a thread about no ask", thr("e"), ask("ask_b"), ["Pill"]],
    ["a thread that never had the task", thr("z"), task("itm_1"), ["Pill"]],
    ["a pair with one home", P(X, { kind: "board" }), thr("a"), ["Pill"]],
  ];
  for (const [what, p, at, want] of cases) {
    assert.deepEqual(says(p, NEST, { at }), want, what);
    assert.equal(B.underFor(p, { from: at, under: null, replace: false }, rowsOf(NEST)), null, `${what}: not recorded`);
  }
});

test("a row the device no longer holds is trusted as recorded; an ask's page never files a thread it only links to", () => {
  const rows = chain(["a", "b"]);
  assert.deepEqual(says(ask("ask_gone"), rows, { at: thr("b") }), ["Pill", "A", "B"], "an answered ask");
  assert.deepEqual(says(thr("w"), {}, { at: task("itm_gone") }), ["Pill", "Outcome", "Task"], "a closed task");
  assert.deepEqual(B.underFor(ask("ask_gone"), { from: thr("b", X, { run: "r1" }), under: null, replace: false }, rowsOf(rows)), { at: thr("b") }, "the thread, not the run beside it");
  // The raising thread's row as a list holds it says nothing of an ask: not known, so not under it.
  assert.equal(B.underFor(thr("b"), { from: ask("ask_1"), under: null, replace: false }, rowsOf(rows)), null);
  // Pressing New while an ask is read is no discussion of it: its opener says when it is (`GoOpts.under`).
  assert.equal(B.underFor(P(X, { kind: "new" }), { from: ask("ask_b"), under: null, replace: false }, rowsOf(NEST)), null);
});

test("nests four deep: a nested ask, its file; a fifth lets the outermost go", () => {
  const rows = {
    ...NAMES, "ask A": { title: "Ask A", thread: "t0" }, "thread D": { title: "Discussion", project: null, ask: "A" }, "ask B": { title: "Ask B", thread: "D" },
    "thread D2": { title: "Talk 2", project: null, ask: "B" }, "ask C": { title: "Ask C", thread: "D2" },
  };
  const rs = rowsOf(rows);
  const steps = [ask("A", null), thr("D", null), ask("B", null), thr("D2", null), ask("C", null), file("del_1", null)];
  let under = null;
  const seen = [];
  for (let i = 1; i < steps.length; i++) {
    under = B.underFor(steps[i], { from: steps[i - 1], under, replace: false }, rs);
    seen.push(labels(B.trailOf(steps[i], under, rs)));
  }
  assert.deepEqual(seen, [
    ["Inbox", "Ask A"],
    ["Inbox", "Ask A", "Discussion"],
    ["Inbox", "Ask A", "Discussion", "Ask B"],
    ["Inbox", "Ask A", "Discussion", "Ask B", "Talk 2"],
    // Ask A is a fifth: the discussion under it stands in its own scope again.
    ["Home", "Discussion", "Ask B", "Talk 2", "Ask C"],
  ]);
});

test("opening what is already in the trail goes up to it: it keeps what stood above it, and nothing nests", () => {
  const rows = rowsOf({ ...NEST, ...NAMES });
  const inThread = { at: thr("b") };
  const inAsk = { at: ask("ask_b"), under: inThread };
  assert.deepEqual(B.underFor(ask("ask_b"), { from: thr("d"), under: inAsk, replace: false }, rows), inThread);
  assert.equal(B.underFor(thr("b"), { from: thr("d"), under: inAsk, replace: false }, rows), null);
  assert.deepEqual(B.underFor(thr("d"), { from: thr("d"), under: inAsk, replace: false }, rows), inAsk, "the same screen again");
});

test("a helper of a thread that stands under something: the way up still goes through it", () => {
  const rows = { ...NEST, "thread k": { title: "K", project: X, parent: { thread: "d" } }, "thread k2": { title: "K2", project: X, parent: { thread: "k" } } };
  const rs = rowsOf({ ...NAMES, ...rows });
  const inAsk = { at: ask("ask_b") };
  const k = B.underFor(thr("k"), { from: thr("d"), under: inAsk, replace: false }, rs);
  assert.deepEqual(labels(B.trailOf(thr("k"), k, rs)), ["Pill", "Inbox", "Sign-off", "Talk"]);
  const k2 = B.underFor(thr("k2"), { from: thr("k"), under: k, replace: false }, rs);
  assert.deepEqual(k2, k, "carried as it is, never deeper");
  assert.deepEqual(labels(B.trailOf(thr("k2"), k2, rs)), ["Pill", "Inbox", "Sign-off", "Talk", "K"]);
  // A thread it is not above: carried, and it counts for nothing.
  const z = B.underFor(thr("z"), { from: thr("d"), under: inAsk, replace: false }, rs);
  assert.deepEqual(labels(B.trailOf(thr("z"), z, rs)), ["Pill"]);
});

test("written over the same kind of step it is kept (the next ask of a queue, New become its thread); another kind lets it go", () => {
  const rs = rowsOf({ ...NAMES, ...NEST });
  const how = (from, under) => ({ from, under, replace: true });
  assert.deepEqual(B.underFor(ask("ask_far"), how(ask("ask_b"), { at: history }), rs), { at: history });
  assert.equal(B.underFor(ask("ask_far"), how(ask("ask_b"), { at: thr("b") }), rs), null, "an ask of another thread");
  assert.deepEqual(B.underFor(thr("d"), how(P(X, { kind: "new" }), { at: ask("ask_b") }), rs), { at: ask("ask_b") });
  assert.deepEqual(B.underFor(file("del_1"), how(file("del_2"), { at: ask("ask_b") }), rs), { at: ask("ask_b") });
  assert.equal(B.underFor(P(X, { kind: "board" }), how(ask("ask_b"), { at: thr("b") }), rs), null);
  assert.equal(B.underFor(P(X, { kind: "needs" }), how(ask("ask_b"), { at: thr("b") }), rs), null, "the list is no ask");
});

// ------------------------------------------------------------------ when it is drawn, and how much

test("drawn while some screen above is not beside the pane, then whole; a phone always, a root never", () => {
  const rows = { ...chain(["a", "b"]), "contact ctc_1": { name: "Mara" } };
  const at = (p, frame) => B.trailDrawn(trail(p, rows), { phone: false, ...frame });
  const cases = [
    ["a top discussion, the sidebar open", thr("a"), { sidebar: X }, false],
    ["the sidebar folded", thr("a"), {}, true],
    ["the sidebar on another project", thr("a"), { sidebar: "prj_y" }, true],
    ["Home's sidebar beside a Home list", P(null, { kind: "roles" }), { sidebar: null }, false],
    ["a sub-agent, the sidebar open", thr("b"), { sidebar: X }, true],
    ["an ask beside the Inbox", ask("ask_1", null), { sidebar: null, inbox: true }, false],
    ["an ask alone", ask("ask_1", null), { sidebar: null }, true],
    ["an area of Settings", P(null, { kind: "settings-page", area: "models" }), {}, false],
    ["a page of an area", P(null, { kind: "settings-page", area: "models", path: ["x"] }), {}, true],
    ["a contact beside its list", P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" }), { assistant: true }, false],
    ["a contact alone", P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" }), {}, true],
    ["a doc at the wiki's top, its tree beside it", wiki({ slug: "rules" }), { sidebar: X, wiki: true }, false],
    ["a doc in a folder", wiki({ slug: "a/b" }), { sidebar: X, wiki: true }, true],
    ["a phone's discussion", thr("a"), { phone: true, sidebar: X, inbox: true }, true],
    ["a phone's settings area", P(null, { kind: "settings-page", area: "models" }), { phone: true }, true],
    ["a phone's root", P(null, { kind: "needs" }), { phone: true }, false],
  ];
  for (const [what, p, frame, want] of cases) assert.equal(at(p, frame), want, what);
});

test("a split leaves out the project its bar names; a pop-out starts at the screen it was opened on, with no list to go to", () => {
  const rows = { ...chain(["a", "b", "c"]) };
  const c = trail(thr("c"), rows);
  assert.deepEqual(labels(B.trailIn(c, { phone: false, split: true })), ["A", "B"]);
  const pop = (first) => labels(B.trailIn(c, { phone: false, popout: { first } }));
  assert.deepEqual(pop(thr("b")), ["B"]);
  assert.deepEqual(pop(thr("a")), ["A", "B"]);
  assert.deepEqual(pop(thr("elsewhere")), ["A", "B"]);
  const first = trail(ask("ask_1", null));
  assert.deepEqual(B.trailIn(first, { phone: false, popout: { first: ask("ask_1", null) } }), [], "its first screen has none");
});

test("what folds: 0 to 8 screens above in each room; the parent always named but where there is no room at all", () => {
  const of = (n) => Array.from({ length: n }, (_, i) => ({ key: `k${i}`, to: null, label: String.fromCharCode(65 + i), icon: { kind: "sprite", i: "i-doc" }, pending: false }));
  const drawn = (n, room) => {
    const s = B.crumbsShown(of(n), room);
    return [...s.lead.map((c) => c.label), ...(s.folded ? ["…"] : []), ...s.tail.map((c) => c.label)].join(" ");
  };
  const want = {
    wide: ["", "A", "A B", "A B C", "A B C D", "A … D E", "A … E F", "A … F G", "A … G H"],
    mid: ["", "A", "A B", "A … C", "A … D", "A … E", "A … F", "A … G", "A … H"],
    tight: ["", "A", "… B", "… C", "… D", "… E", "… F", "… G", "… H"],
    one: ["", "A", "…", "…", "…", "…", "…", "…", "…"],
  };
  for (const [room, all] of Object.entries(want)) for (let n = 0; n <= 8; n++) assert.equal(drawn(n, room), all[n], `${n} in ${room}`);
  assert.deepEqual([0, 559, 560, 879, 880, 2000].map(B.roomOf), ["tight", "tight", "mid", "mid", "wide", "wide"]);
});

test("a file open in place: its screen's trail, then the screen, which says its kind when the file has its name", () => {
  const rs = rowsOf({ ...NAMES, ...NEST });
  assert.deepEqual(labels(B.trailThrough(ask("ask_b"), { at: thr("b") }, rs, "shots.pdf")), ["Pill", "A", "B", "Sign-off"]);
  assert.deepEqual(labels(B.trailThrough(ask("ask_b"), null, rs, "Sign-off")), ["Pill", "Inbox", "Ask"]);
});

// ------------------------------------------------------------------ the wiring

test("the resolver registers itself with the router, which never imports it; the app loads it", () => {
  assert.match(source("shell/breadcrumbs.ts"), /^registerStructure\(\{/m);
  assert.doesNotMatch(source("route.ts"), /from "\.\/shell\/(?:breadcrumbs|crumbNames|backLabel|useTrail)"/);
  assert.match(source("App.tsx"), /^import "\.\/shell\/breadcrumbs";$/m);
});
