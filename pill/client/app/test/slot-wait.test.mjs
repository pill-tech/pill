// A thread whose turn waits in the queue for a slot (B44): never taken for a running one. The sidebar marks it
// apart, the pal and the Desk rest instead of thinking, and the wait reads in the Queue's own plain words.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { threadMark, runsNow } = await load("shell/grouping");
const { palClip } = await load("board/pillPal/state");
const { deskState, deskStatus } = await load("thread/deskState", { "../shell/refusals": "const plainWords = (r, f) => String(r || f);" });
const { WAITING, entryOf, placeInQueue, slotWords, waitsFor, waitsKey } = await load("queue/waits");
const { steerFallsBack } = await load("thread/pending");
const { takeBackOf, pickOf } = await load("thread/takeBack");

const NONE = new Set();

test("queued is not running: the mark, the pal and the Desk say so", () => {
  const queued = { id: "thr_q", state: "queued", turn: "trn_1", last_seq: 4 };
  const running = { id: "thr_r", state: "running", turn: "trn_2", last_seq: 4 };
  assert.equal(runsNow(queued), false);
  assert.equal(runsNow(running), true);
  assert.equal(runsNow({ id: "thr_w", state: "warm", turn: "trn_3" }), true, "a turn wanted, not queued, still runs as before");
  assert.equal(runsNow({ id: "thr_i", state: "warm" }), false);

  assert.equal(threadMark(queued, NONE), "queued");
  assert.equal(threadMark(running, NONE), "running");
  assert.equal(threadMark(queued, new Set(["thr_q"])), "needs", "needs you still comes first");

  assert.equal(palClip(queued, { now: 0 }), "idle");
  assert.equal(palClip(queued, { now: 0, acting: true }), "idle");
  assert.equal(palClip(running, { now: 0 }), "thinking");

  assert.equal(deskState("idle", false, true), "waiting");
  assert.equal(deskState("approval", false, true), "needs");
  assert.equal(deskState("idle", true, true), "new");
  assert.equal(deskState("idle", false), "rest");
  assert.equal(deskStatus("waiting", null, queued, "At rate limit"), "At rate limit");
  assert.equal(deskStatus("waiting", null, queued), "Waiting for a slot");
  assert.notEqual(deskStatus("waiting", { live: true, blocks: [] }, queued, ""), "Thinking");
});

const place = { id: "plc_mac", name: "Rowan’s MacBook Pro", at_once: 16 };
const role = { id: "rol_w", name: "workhorse", at_once: 2 };
const hive = { id: "rol_h", name: "hive", project_role: "hive", at_once: 1 };
const open = { id: "rol_o", name: "reviewer" };
const facts = (over = {}) => ({
  places: new Map([[place.id, place]]),
  roles: new Map([[role.id, role], [hive.id, hive], [open.id, open]]),
  models: [{ name: "Opus 5.5", state: { state: "limited" } }, { name: "Sonnet 5.5", state: { state: "down" } }],
  resources: [{ id: "res_gpu", name: "GPU box" }],
  compartments: [{ id: "cmp_1", name: "CBP" }],
  accounts: [{ id: "acc_1", name: "Claude Max" }],
  hubState: "running",
  projectState: (id) => (id === "prj_paused" ? "paused" : id === "prj_stopped" ? "stopped" : "active"),
  running: [...Array.from({ length: 16 }, (_, i) => ({ id: `thr_${i}`, state: "running", place: place.id, role: i < 2 ? role.id : null }))],
  projectName: (id) => ({ prj_1: "Cobalt", prj_paused: "Harbor launch", prj_stopped: "Field notes" })[id] ?? "Home",
  ...over,
});
const entry = (waits_for, over = {}) => ({ who: { kind: "thread", thread: "thr_me" }, waits_for, entered_at: 1000, ...over });

test("a wait in plain words, by what it waits for", () => {
  assert.deepEqual(slotWords(entry({ kind: "place", place: place.id }), facts()), { reason: "Waiting for a slot", what: "Rowan’s MacBook Pro (16 of 16)", runNext: true });
  assert.deepEqual(slotWords(entry({ kind: "role", role: role.id }), facts()), { reason: "Waiting for a slot", what: "Workhorse (2 of 2)", runNext: true });
  assert.deepEqual(slotWords(entry({ kind: "model", model: "Opus 5.5" }), facts()), { reason: "At rate limit", what: "Opus 5.5", runNext: true });
  assert.deepEqual(slotWords(entry({ kind: "model", model: "Sonnet 5.5" }), facts()), { reason: "Model down", what: "Sonnet 5.5", runNext: true });
  assert.deepEqual(slotWords(entry({ kind: "reach", needs: "place", compartment: "cmp_1" }), facts()), { reason: "No place reaches CBP", what: "", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "reach", needs: "account", project: "prj_1" }), facts()), { reason: "No account reaches Cobalt", what: "", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "account", account: "acc_1" }), facts()), { reason: "Waiting for an account", what: "Claude Max", runNext: true });
  assert.deepEqual(slotWords(entry({ kind: "resource", resource: "res_gpu" }), facts()), { reason: "Waiting for a resource", what: "GPU box", runNext: true });
  // Plain words only: no mid-dots, no ids.
  for (const w of [{ kind: "place", place: place.id }, { kind: "role", role: role.id }, { kind: "model", model: "Opus 5.5" }, { kind: "reach", needs: "place" }, { kind: "account", account: "acc_1" }, { kind: "resource", resource: "res_gpu" }]) {
    const said = slotWords(entry(w), facts());
    assert.doesNotMatch(`${said.reason} ${said.what}`, /[·]|plc_|rol_|res_|acc_|cmp_/, JSON.stringify(said));
  }
  // The Queue's group heading reads the same facts; an account by its name.
  assert.deepEqual(waitsFor(entry({ kind: "place", place: place.id }), facts()), [place.name, "16 of 16", false]);
  assert.deepEqual(waitsFor(entry({ kind: "model", model: "Opus 5.5" }), facts()), ["Opus 5.5", "At rate limit", true]);
  assert.deepEqual(waitsFor(entry({ kind: "account", account: "acc_1" }), facts()), ["Claude Max", "", false]);
});

test("a slot only when it is full: a held turn says what holds it, one with room only waits to start", () => {
  const onPlace = entry({ kind: "place", place: place.id }, { project: "prj_1" });
  // The hub paused or off holds every turn, whatever it is queued behind (`try_start`'s fallback capacity).
  assert.deepEqual(slotWords(onPlace, facts({ hubState: "paused" })), { reason: "Hub paused", what: "", runNext: false });
  assert.deepEqual(slotWords(onPlace, facts({ hubState: "off" })), { reason: "Hub off", what: "", runNext: false });
  // As its entry says it: the hub weighed it held, before the workspace row is on the device.
  assert.deepEqual(slotWords(entry({ kind: "place", place: place.id }, { held: { by: "hub", state: "off" } }), facts()), { reason: "Hub off", what: "", runNext: false });
  // So does its project, paused or stopped, when the hub says it holds this turn.
  const heldBy = (project, state) => ({ project, held: { by: "project", project, state } });
  assert.deepEqual(slotWords(entry({ kind: "place", place: place.id }, heldBy("prj_paused", "paused")), facts()), { reason: "Project paused", what: "Harbor launch", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "model", model: "Haiku 5.5" }, heldBy("prj_stopped", "stopped")), facts()), { reason: "Project stopped", what: "Field notes", runNext: false });
  // A thread its paused project keeps is not held: the hub weighed it (`why`, no `held`), so it waits for its slot
  // like any other, and may run next.
  const kept = entry({ kind: "place", place: place.id }, { project: "prj_paused", why: "Rowan’s MacBook Pro runs 16 at once, and that many are running" });
  assert.deepEqual(slotWords(kept, facts()), { reason: "Waiting for a slot", what: "Rowan’s MacBook Pro (16 of 16)", runNext: true });
  // The hub paused wins over its project, whatever the entry was weighed with.
  assert.deepEqual(slotWords(entry({ kind: "place", place: place.id }, heldBy("prj_paused", "paused")), facts({ hubState: "paused" })), { reason: "Hub paused", what: "", runNext: false });
  // An entry no hub has weighed yet (no `why`: written before entries said, or by an older hub) reads its project's
  // state, as before, so it never reads as a slot it is not waiting for.
  assert.deepEqual(slotWords(entry({ kind: "place", place: place.id }, { project: "prj_paused" }), facts()), { reason: "Project paused", what: "Harbor launch", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "model", model: "Haiku 5.5" }, { project: "prj_stopped" }), facts()), { reason: "Project stopped", what: "Field notes", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "place", place: place.id }, { project: "prj_1" }), facts()).reason, "Waiting for a slot", "an active project holds nothing");
  // A place with room, a role with no limit, a model that is up: not a slot it waits for.
  const roomy = facts({ running: Array.from({ length: 3 }, (_, i) => ({ id: `thr_${i}`, state: "running", place: place.id })) });
  assert.deepEqual(slotWords(onPlace, roomy), { reason: WAITING, what: "", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "role", role: open.id }), facts()), { reason: WAITING, what: "", runNext: false });
  assert.deepEqual(slotWords(entry({ kind: "model", model: "Haiku 5.5" }), facts()), { reason: WAITING, what: "", runNext: false });
  // A project's Hive: a turn the member talks in takes none of Hive's room, as the hub counts it.
  const talking = facts({ running: [{ id: "thr_a", state: "running", role: hive.id, turn_by: { kind: "member", member: "mem_1" } }, { id: "thr_b", state: "running", role: hive.id, turn_by: { kind: "member", member: "mem_1" } }] });
  assert.deepEqual(slotWords(entry({ kind: "role", role: hive.id }), talking), { reason: WAITING, what: "", runNext: false });
  const working = facts({ running: [{ id: "thr_a", state: "running", role: hive.id, turn_by: { kind: "member", member: "mem_1" } }, { id: "thr_c", state: "running", role: hive.id, turn_by: { kind: "hub" } }] });
  assert.deepEqual(slotWords(entry({ kind: "role", role: hive.id }), working), { reason: "Waiting for a slot", what: "Hive (1 of 1)", runNext: true });
});

test("a role's wait counts what the Roles page counts: one source for a role's room", async () => {
  const { roleLoads } = await load("roles/capacity");
  // Every way a running thread can stand against a role's room: Hive's own work, a member talking with Hive, a
  // member's own turn in another role (which counts there), and another role's threads.
  const running = [
    { id: "thr_a", state: "running", role: hive.id, turn_by: { kind: "member", member: "mem_1" } },
    { id: "thr_b", state: "running", role: hive.id, turn_by: { kind: "thread", thread: "thr_x" } },
    { id: "thr_c", state: "running", role: role.id, turn_by: { kind: "member", member: "mem_1" } },
    { id: "thr_d", state: "running", role: role.id },
    { id: "thr_e", state: "running", role: open.id },
  ];
  const f = facts({ running });
  const loads = roleLoads([...f.roles.values()], running, []);
  for (const r of [role, hive]) {
    const l = loads.get(r.id);
    const name = r.name[0].toUpperCase() + r.name.slice(1);
    assert.deepEqual(slotWords(entry({ kind: "role", role: r.id }), f), { reason: "Waiting for a slot", what: `${name} (${l.used} of ${l.atOnce})`, runNext: true });
  }
  // A limit under one is no limit on the Roles page, so the wait is never said to be for a full role either.
  const zero = { id: "rol_z", name: "odd", at_once: 0 };
  const withZero = facts({ roles: new Map([[zero.id, zero]]), running: [{ id: "thr_z", state: "running", role: zero.id }] });
  assert.equal(roleLoads([zero], withZero.running, []).get(zero.id).atOnce, null);
  assert.deepEqual(slotWords(entry({ kind: "role", role: zero.id }), withZero), { reason: WAITING, what: "", runNext: false });
  // A role the device has no row for: nothing to say it is full of.
  assert.deepEqual(slotWords(entry({ kind: "role", role: "rol_gone" }), facts()), { reason: WAITING, what: "", runNext: false });
});

test("a steer refused as a conflict is sent as a message; any other refusal comes back", () => {
  assert.equal(steerFallsBack({ ok: false, rejected: { why: "conflict", reason: "no turn is running in this thread; send the message instead" } }), true);
  assert.equal(steerFallsBack({ ok: false, rejected: { why: "invalid", reason: "a message tags at most 4 roles or models" } }), false);
  assert.equal(steerFallsBack({ ok: false, rejected: { why: "not_allowed" } }), false);
  assert.equal(steerFallsBack({ ok: true }), false);
});

test("a cancelled wait gives the member's messages back to the draft: words, tags, comments and references", () => {
  const attached = (words, payload) => `${words}\n\nAttached:\n- a comment\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, ...payload })}\n\`\`\``;
  const queued = [
    { id: "m1", by: { kind: "member", member: "mem_1" }, text: "Load test it at twice the peak.", mentions: [{ kind: "role", role: "rol_w" }] },
    { id: "m2", by: { kind: "thread", thread: "thr_other" }, text: "From another thread." },
    { id: "m3", by: { kind: "member", member: "mem_1" }, text: attached("Use staging.", { notes: [{ anchor: { kind: "text", quote: "peak" }, text: "and the soak" }], refs: [{ kind: "discussion", id: "thr_9", title: "Rollback plan" }, { kind: "task", id: "itm_1", title: "Burst profile" }] }), mentions: [{ kind: "role", role: "rol_w" }, { kind: "model", harness: "codex", model: "GPT-6 Sol" }] },
    { id: "m4", by: { kind: "member", member: "mem_1" }, text: attached("I chose B.", { events: [{ kind: "choice", value: "B" }] }) },
    // The member's own, but through a channel: its files would be gone with it, and a draft cannot send it back there.
    { id: "m5", by: { kind: "member", member: "mem_1" }, text: "See the photo.", via: "telegram", attachments: [{ name: "site.jpg", mime: "image/jpeg", size: 2048 }] },
    { id: "m6", by: { kind: "member", member: "mem_1" }, text: "Sent from the phone.", via: "imessage" },
    { id: "m7", by: { kind: "member", member: "mem_1" }, text: "The floor plan.", attachments: [{ name: "plan.pdf", mime: "application/pdf", size: 4096 }] },
  ];
  const { taken, back } = takeBackOf("thr_me", queued);
  assert.deepEqual(taken.map((m) => m.id), ["m1", "m3"], "the member's own, but not one carrying a page's choices, a channel's or files, nor another thread's");
  // An empty list of files or an empty channel takes nothing away.
  assert.deepEqual(takeBackOf("thr_me", [{ ...queued[0], via: "", attachments: [] }]).taken.map((m) => m.id), ["m1"]);
  assert.equal(back.thread, "thr_me");
  assert.equal(back.words, "Load test it at twice the peak.\n\nUse staging.");
  assert.deepEqual(back.picks, ["role:rol_w", "model:codex\u0001GPT-6 Sol"]);
  assert.equal(back.notes.length, 1);
  assert.equal(back.notes[0].text, "and the soak");
  assert.ok(back.notes[0].id, "a draft's comment has an id");
  assert.deepEqual(back.refs, [{ kind: "thread", id: "thr_9", title: "Rollback plan" }, { kind: "item", id: "itm_1", title: "Burst profile" }]);
  assert.equal(pickOf({ kind: "role", role: "rol_h" }), "role:rol_h");
  // A project tagged comes back as the pick the @ list made of it.
  assert.equal(pickOf({ kind: "project", project: "prj_site", name: "Website" }), "project:prj_site");
});

test("a thread's entry and where it stands among those waiting for the same thing", () => {
  const w = { kind: "place", place: place.id };
  const mine = entry(w, { entered_at: 3000 });
  const older = { who: { kind: "thread", thread: "thr_a" }, waits_for: w, entered_at: 1000 };
  const newer = { who: { kind: "thread", thread: "thr_b" }, waits_for: w, entered_at: 5000 };
  const elsewhere = { who: { kind: "thread", thread: "thr_c" }, waits_for: { kind: "model", model: "Opus 5.5" }, entered_at: 10 };
  const all = [newer, elsewhere, mine, older];
  assert.equal(entryOf(all, "thr_me"), mine);
  assert.equal(entryOf(all, "thr_none"), undefined);
  assert.equal(placeInQueue(all, mine), 2, "behind the older one, not counting another wait");
  assert.equal(placeInQueue(all, elsewhere), 1);
  assert.equal(placeInQueue([newer, older, { ...mine, run_next: 9000 }], { ...mine, run_next: 9000 }), 1, "said to run next goes first");
  assert.equal(waitsKey(mine), waitsKey(older));
  assert.notEqual(waitsKey(mine), waitsKey(elsewhere));
});

test("a queued thread keeps its wait through a moment its entry is missing, never past the queue or another thread", async () => {
  // The hook itself, its rows set by hand. The page no longer drops the list when the thread row changes (`queued` is
  // read through a memo), but a reconnect or a resync can still leave the thread's entry out for a moment.
  const rowsOf = {};
  const { useSlotWait } = await load("thread/useSlotWait", {
    // A memo that runs again on every read, handed the value it gave last time, as Solid's is.
    "solid-js": "const createMemo = (f) => { let v; return () => (v = f(v)); };",
    "../sync": "const useRows = (kind, spec) => () => (spec() ? (globalThis.__slotRows[kind] ?? []) : []);",
    "../queue/sandboxNow": "const useSandboxNow = () => () => null;",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
  });
  globalThis.__slotRows = rowsOf;
  try {
    const f = facts();
    Object.assign(rowsOf, { place: [...f.places.values()], role: [...f.roles.values()], model: f.models, thread: f.running, workspace: [{ hub_state: "running" }], project: [] });
    const unknown = { entry: undefined, reason: WAITING, what: "", runNext: false, place: 0 };
    let id = "thr_me";
    let queued = true;
    const wait = useSlotWait(() => id, () => queued);
    const mine = entry({ kind: "place", place: place.id }, { project: "prj_1" });
    const other = { who: { kind: "thread", thread: "thr_a" }, waits_for: { kind: "place", place: place.id }, entered_at: 500 };

    rowsOf.queue_entry = [other, mine];
    const first = wait();
    assert.equal(first.entry, mine);
    assert.deepEqual([first.reason, first.runNext, first.place], ["Waiting for a slot", true, 2]);

    // Its entry missing for a moment: the very same words (nothing that reads them runs again), so the button and
    // its focus stay.
    rowsOf.queue_entry = [other];
    assert.equal(wait(), first, "kept while it is still queued");
    rowsOf.queue_entry = [];
    assert.equal(wait(), first, "kept through an empty list too");

    // Back, said to run next: the new entry, first in the queue.
    const said = { ...mine, run_next: 9000 };
    rowsOf.queue_entry = [other, said];
    const next = wait();
    assert.equal(next.entry, said);
    assert.equal(next.place, 1);
    rowsOf.queue_entry = [other];
    assert.equal(wait(), next, "the newest one is what is kept");

    // Out of the queue: forgotten, and not brought back once it is queued again with no entry yet.
    queued = false;
    assert.deepEqual(wait(), unknown);
    queued = true;
    rowsOf.queue_entry = [other];
    assert.equal(wait().entry, undefined, "nothing claimed before its new entry is on the device");

    // Another thread: never shown the last one's wait.
    rowsOf.queue_entry = [other, mine];
    assert.equal(wait().entry, mine);
    id = "thr_none";
    rowsOf.queue_entry = [other];
    assert.deepEqual(wait(), unknown);
    id = "thr_me";
    assert.equal(wait().entry, undefined, "nor its own again once it was left");
  } finally {
    delete globalThis.__slotRows;
  }
});
