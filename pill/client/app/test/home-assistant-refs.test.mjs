// The owner's call on Home threads and the assistant's conversations (`allow_home_owner`): the reference picker offers a
// Home thread the assistant's conversations, named by whose they are, and a project's thread none of them; nothing is
// offered across a sealed compartment. A refused reference is said in plain words, never by an id. A new thread's
// refusal is kept by its draft until the draft's composer says it, once. And one paste makes no more chips than one
// message may carry.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "./ts.mjs";

const F = await load("attach/format");
const S = await load("attach/refScope");
const E = await load("attach/entityIds");
const [Err] = await loadMany(["thread/sendError"]);

const RAW_ID = /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\b/;
const OWN = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA0";
const MAYA = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const WORK = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA2";
const SEALED_WORK = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA3";
const SEALED_HELPER = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA4";
const HOME = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA5";
const ME = "thr_01ARZ3NDEKTSV4RRFFQ69G5FA6";
const LAUNCH = "prj_01ARZ3NDEKTSV4RRFFQ69G5FA7";
const VAULT = "prj_01ARZ3NDEKTSV4RRFFQ69G5FA8";
const CMP = "cmp_01ARZ3NDEKTSV4RRFFQ69G5FA9";

const notFound = (kind, id) => ({ ok: false, reason: `${kind} ${id} does not exist`, rejected: { why: "not_found", row: { kind, id } } });

test("a refused reference is said as what could not be reached, never by its id", () => {
  const assistant = (id) => id === MAYA;
  const cases = [
    [notFound("thread", MAYA), { inProject: true, isAssistant: assistant }, "Project threads can’t reference assistant conversations"],
    [notFound("thread", MAYA), { inProject: false, isAssistant: assistant }, "This thread can’t access that conversation"],
    [notFound("thread", WORK), { inProject: true, isAssistant: assistant }, "This thread can’t access that conversation"],
    [notFound("board_post", "bpo_01ARZ3NDEKTSV4RRFFQ69G5FAV"), {}, "This thread can’t access that board post"],
    [notFound("page", "pag_01ARZ3NDEKTSV4RRFFQ69G5FAV"), {}, "This thread can’t access one of the attached references"],
    [notFound("item", "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV"), undefined, "This thread can’t access one of the attached references"],
    [notFound("node", "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV"), {}, "That machine is no longer available"],
    // The thread written to is gone: no reference of it was refused.
    [notFound("thread", HOME), { receiver: HOME }, "Not sent"],
    // Anything else: the hub's words when plain, else "Not sent".
    [{ ok: false, reason: "a comment is at most 4000 characters", rejected: { why: "invalid" } }, {}, "A comment is at most 4000 characters"],
    [{ ok: false, reason: `thread ${MAYA} does not exist`, rejected: { why: "invalid" } }, {}, "Not sent"],
    [null, {}, "Not sent"],
  ];
  for (const [answer, opts, said] of cases) {
    const got = F.attachReason(answer, opts);
    assert.equal(got, said, JSON.stringify(answer));
    assert.ok(!RAW_ID.test(got), got);
  }
  // `plainReason` stays strict on ids.
  assert.equal(F.plainReason(`thread ${MAYA} does not exist`, "Not sent"), "Not sent");
});

test("the assistant's threads are told from work by their rows", () => {
  assert.equal(F.isAssistantThread({ id: MAYA, assistant: { contact_name: "Maya" } }), true);
  assert.equal(F.isAssistantThread({ id: "x", origin: { kind: "channel" } }), true);
  assert.equal(F.isAssistantThread({ id: "x", follows_assistant: false }), true);
  assert.equal(F.isAssistantThread({ id: OWN }, OWN), true);
  assert.equal(F.isAssistantThread({ id: WORK, origin: { kind: "member" } }, OWN), false);
  assert.equal(F.isAssistantThread(null, OWN), false);
  // The owner's assistant thread is told by its id when its row is not on the device.
  assert.equal(F.isAssistantThread(null, OWN, OWN), true);
  assert.equal(F.isAssistantThread(undefined, OWN, MAYA), false);
  const ownNotHere = F.attachReason(notFound("thread", OWN), { inProject: true, isAssistant: (id) => F.isAssistantThread(null, OWN, id) });
  assert.equal(ownNotHere, "Project threads can’t reference assistant conversations");
});

const rows = {
  projects: [
    { id: LAUNCH, name: "Spring launch" },
    { id: VAULT, name: "Vault", compartment: CMP },
  ],
  compartments: [{ id: CMP, name: "Clients", sealed: true }],
  threads: [
    { id: OWN, title: "Assistant", follows_assistant: true },
    { id: MAYA, title: "Maya", assistant: { contact_name: "Maya" }, origin: { kind: "channel" } },
    { id: WORK, title: "Banners", project: LAUNCH },
    { id: SEALED_WORK, title: "Audit", project: VAULT },
    { id: SEALED_HELPER, title: "Audit helper", parent: { thread: SEALED_WORK } },
    { id: HOME, title: "Tidying up" },
  ],
  ownAssistant: OWN,
};
const offered = (scope) => rows.threads.filter((t) => scope.thread(t)).map((t) => t.id);
const names = new Map(rows.projects.map((p) => [p.id, p.name]));

test("the picker offers a Home thread the assistant's conversations, named by whose they are, and nothing sealed", () => {
  for (const target of [{ project: null }, { project: null, threadRow: { id: ME } }]) {
    const scope = S.refScope(target, rows);
    assert.equal(scope.inProject, false);
    assert.deepEqual(offered(scope), [OWN, MAYA, WORK, HOME], JSON.stringify(target));
    assert.equal(scope.where(rows.threads[0], names), "Assistant");
    assert.equal(scope.where(rows.threads[1], names), "Maya");
    assert.equal(scope.where(rows.threads[2], names), "Spring launch");
    assert.equal(scope.where(rows.threads[5], names), "Home");
    assert.deepEqual(rows.projects.filter(scope.project).map((p) => p.id), [LAUNCH]);
    assert.equal(scope.outcome({ project: VAULT }), false);
    assert.equal(scope.item({ project: VAULT }), false);
    assert.equal(scope.item({}), true);
  }
});

test("the picker offers a project's thread no assistant conversation, and a sealed one its compartment alone", () => {
  for (const target of [{ project: LAUNCH }, { project: null, threadRow: { id: ME, project: LAUNCH } }]) {
    const scope = S.refScope(target, rows);
    assert.equal(scope.inProject, true);
    assert.deepEqual(offered(scope), [WORK, HOME], JSON.stringify(target));
  }
  for (const target of [{ project: VAULT }, { project: VAULT, threadRow: { id: ME, project: VAULT } }, { project: null, threadRow: { id: ME, parent: { thread: SEALED_WORK } } }]) {
    const scope = S.refScope(target, rows);
    assert.deepEqual(offered(scope), [SEALED_WORK, SEALED_HELPER], JSON.stringify(target));
    assert.deepEqual(rows.projects.filter(scope.project).map((p) => p.id), [VAULT]);
    assert.equal(scope.item({}), false, "a Home task across the wall");
    assert.equal(scope.outcome({ project: VAULT }), true);
  }
});

test("a new thread's refusal waits for its draft's composer, and is said once", () => {
  assert.equal(Err.sendErrorFor("new:home"), "");
  Err.noteSendError("new:home", "This thread can’t access that conversation");
  Err.noteSendError("new:prj_x", "Not sent");
  Err.noteSendError("new:home2", "");
  assert.equal(Err.sendErrorFor("new:home"), "This thread can’t access that conversation");
  assert.equal(Err.sendErrorFor("new:home2"), "", "nothing to say is kept as nothing");
  Err.tookSendError("new:home");
  assert.equal(Err.sendErrorFor("new:home"), "");
  assert.equal(Err.sendErrorFor("new:prj_x"), "Not sent", "another draft's stays");
  Err.tookSendError("new:prj_x");
  Err.tookSendError("never");
  assert.equal(Err.sendErrorFor("new:prj_x"), "");
});

test("the owner's own are labelled Assistant, a contact's by name; a routine's run or a contact's chat is offered none", () => {
  const scope = S.refScope({ project: null }, rows);
  assert.equal(scope.where({ id: "thr_x", assistant: { contact_name: "Sam Owner", contact_tier: "owner" } }, names), "Assistant");
  assert.equal(scope.where({ id: OWN, assistant: { contact_name: "Sam Owner", contact_tier: "owner" } }, names), "Assistant");
  assert.equal(scope.where({ id: MAYA, assistant: { contact_name: "Maya", contact_tier: "trusted" } }, names), "Maya");
  for (const receiver of [{ id: ME, origin: { kind: "routine", routine: "rtn_x" } }, { id: ME, assistant: { contact_name: "Maya", contact_tier: "trusted" } }, { id: ME, origin: { kind: "channel" } }]) {
    const s = S.refScope({ project: null, threadRow: receiver }, rows);
    assert.deepEqual(offered(s), [WORK, HOME], JSON.stringify(receiver));
  }
  // The owner's own assistant thread, written to, is offered his and hers.
  const own = S.refScope({ project: null, threadRow: { id: OWN, follows_assistant: true } }, rows);
  assert.deepEqual(offered(own), [OWN, MAYA, WORK, HOME]);
});

test("one paste makes no more chips than one message carries", () => {
  assert.equal(E.PASTE_CAP, 12);
});

test("an ask's note is offered none of the assistant's conversations, but to the owner's own assistant, which reads them", () => {
  const own = { id: OWN, title: "Assistant" };
  const maya = { id: MAYA, title: "Maya", assistant: { contact_name: "Maya", contact_tier: "friend" } };
  const work = { id: WORK, title: "Pricing", origin: { kind: "member" } };
  const home = { id: HOME, title: "Home thread", origin: { kind: "member" } };
  const all = { ...rows, threads: [own, maya, work, home], ownAssistant: OWN };
  const offered = (target) => [own, maya, work].filter(S.refScope(target, all).thread).map((t) => t.id);
  assert.deepEqual(offered({ threadRow: home }), [OWN, MAYA, WORK], "a message to a Home thread may carry them");
  assert.deepEqual(offered({ threadRow: home, note: true }), [WORK], "a note on its ask never");
  assert.deepEqual(offered({ threadRow: null, note: true }), [WORK], "nor on an ask no thread raised");
  assert.deepEqual(offered({ threadRow: maya, note: true }), [WORK], "nor on a contact's");
  assert.deepEqual(offered({ threadRow: own, note: true }), [OWN, MAYA, WORK]);
  // Dropped rather than picked, the same is said before it is taken.
  assert.equal(S.heldFromNote(maya, home, OWN), true);
  assert.equal(S.heldFromNote(null, home, OWN, OWN), true, "the owner's assistant thread, its row not on the device");
  assert.equal(S.heldFromNote(maya, null, OWN), true);
  assert.equal(S.heldFromNote(maya, own, OWN), false);
  assert.equal(S.heldFromNote(work, home, OWN), false);
});
