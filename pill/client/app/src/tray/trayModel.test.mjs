// The Menu Bar popover's decisions (`tray/trayModel.ts`) and the Inbox press guard it uses (`asks/focusQueue.ts`):
// one press only where the Inbox row would tick and nothing goes outside or is deleted, rows that moved held for a
// moment, and Quick-Capture's destinations (the Personal Assistant on its In-app line, Home, each project).
//
//   node --test src/tray/trayModel.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "../../test/ts.mjs";

const M = await load("tray/trayModel");
const Q = await load("asks/focusQueue");
const quick = await load("asks/quick");
const R = await load("asks/rowAnswer");

const ask = (parts, extra = {}) => ({ id: "ask_1", state: "open", parts: parts.map((spec, i) => ({ id: `p${i}`, spec })), ...extra });

test("one press: only where the Inbox row would tick, and never for what goes outside or deletes", () => {
  const ok = { ok: true, label: "Approve" };
  assert.equal(M.oneTap(ok, false), true);
  assert.equal(M.oneTap(ok, true), false, "outside or deleting: Open only");
  assert.equal(M.oneTap({ ok: false, why: "Secret" }, false), false);
});

test("outsideOrDeleting (the gate the popover uses): drafts, computer use, deleting approvals and outside gates", () => {
  const od = (a) => quick.outsideOrDeleting(a);
  assert.equal(od(ask([{ kind: "approve", action: "Ship the release notes" }])), false);
  assert.equal(od(ask([{ kind: "approve", action: "Delete the old builds" }])), true, "a deleting approval");
  assert.equal(od(ask([{ kind: "draft", to: "jordan@example.com" }])), true, "a draft goes outside");
  assert.equal(od(ask([{ kind: "computer_use" }])), true);
  assert.equal(od(ask([{ kind: "choice", options: [] }], { gate: "outside" })), true);
  assert.equal(od(ask([{ kind: "choice", options: [] }], { gate: "irreversible" })), true);
  assert.equal(od(ask([{ kind: "choice", options: [] }])), false);
});

test("spends are Open only: a spend part or the spends gate never answers in one press (no Undo here)", () => {
  const spend = { kind: "spend", vendor: "Northlight Images", item: "Six press photos", amount: 18400, currency: "AED", how_often: "once" };
  const paying = ask([spend]);
  const row = R.rowAnswer(paying, () => ({}));
  assert.equal(row.ok, true, "the Inbox row would tick this spend (not Link's)");
  assert.equal(quick.outsideOrDeleting(paying), false, "and it neither goes outside nor deletes");
  assert.equal(M.noUndo(paying), true, "but it spends");
  assert.equal(M.oneTap({ ok: true, label: row.label }, M.noUndo(paying)), false, "a spend part: Open only");

  const gated = ask([{ kind: "approve", action: "Renew the domain" }], { gate: "spends" });
  const g = R.rowAnswer(gated, () => ({}));
  assert.equal(g.ok, true, "the Inbox row would tick this approval");
  assert.equal(M.noUndo(gated), true, "the spends gate");
  assert.equal(M.oneTap({ ok: true, label: g.label }, M.noUndo(gated)), false, "the spends gate: Open only");

  // For several gates, every one counts, wherever it stands: `gate` names only the first.
  const several = (...gates) => ask([{ kind: "approve", action: "Renew the domain" }], { gate: gates[0], gates });
  for (const gates of [["spends", "irreversible"], ["irreversible", "spends"], ["outside", "spends"], ["spends", "outside"], ["rules", "spends"], ["spends", "rules"], ["rules", "outside"]])
    assert.equal(M.noUndo(several(...gates)), true, gates.join());
  assert.equal(M.noUndo(ask([{ kind: "choice", options: [] }], { gates: ["rules", "spends"] })), true, "`gates` alone");
  assert.equal(quick.outsideOrDeleting(several("rules", "spends")), false, "held back by the spends gate itself");
  assert.equal(M.noUndo(several("rules", "launch")), false, "several gates, none of them one of these");

  const plain = ask([{ kind: "approve", action: "Ship the release notes" }]);
  assert.equal(M.noUndo(plain), false, "an approval that neither spends, goes outside nor deletes");
  assert.equal(M.noUndo(ask([{ kind: "draft", to: "jordan@example.com" }])), true, "outsideOrDeleting still counts");
  assert.equal(M.noUndo(ask([{ kind: "choice", options: [] }], { gate: "outside" })), true);
  assert.equal(M.noUndo({ id: "ask_x", state: "open" }), false, "no parts");
});

test("rows that moved: every row the first time, then those at another place or saying another answer", () => {
  const sig = (rows) => new Map(rows.map(([id, i, label]) => [id, M.rowSignature(i, label)]));
  const a = sig([["a", 0, "Approve"], ["b", 1, "Send"]]);
  assert.deepEqual(M.shiftedRows(null, a), ["row:a", "row:b"], "a list just drawn takes no press yet");
  assert.deepEqual(M.shiftedRows(a, a), []);
  // `a` answered and gone: `b` slides up under the pointer.
  const b = sig([["b", 0, "Send"]]);
  assert.deepEqual(M.shiftedRows(a, b), ["row:b"]);
  // A new ask lands on top: both shift; a changed answer in place counts as moved too.
  assert.deepEqual(M.shiftedRows(b, sig([["c", 0, "Approve"], ["b", 1, "Send"]])), ["row:c", "row:b"]);
  assert.deepEqual(M.shiftedRows(b, sig([["b", 0, "Approve"]])), ["row:b"]);
});

test("the press guard: a row that just moved takes no press for HOLD ms, then does", () => {
  Q.moved(["row:tray-x"], () => 10_000);
  assert.equal(Q.pressCounts("row:tray-x", 10_000 + 50), false, "a press right after it moved");
  assert.equal(Q.pressCounts("row:tray-x", 10_000 + Q.HOLD - 1), false);
  assert.equal(Q.pressCounts("row:tray-x", 10_000 + Q.HOLD), true);
  assert.equal(Q.pressCounts("row:tray-never-moved", 0), true);
});

test("Quick-Capture: the Personal Assistant first only while its In-app line is on; Home is Home", () => {
  const projects = [{ id: "prj_1", name: "Cobalt" }, { id: "prj_2", name: "" }];
  const on = M.captureTargets(true, "Pill-E", projects);
  assert.deepEqual(on.map((t) => [t.value, t.name, t.kind]), [[M.ASSISTANT_VALUE, "Pill-E", "in-app"], ["", "Home", "thread"], ["prj_1", "Cobalt", "thread"], ["prj_2", "Project", "thread"]]);
  assert.equal(M.targetOf(on, "").project, null, "Home makes a Home thread");
  assert.equal(M.targetOf(on, "nope").kind, "in-app", "an unknown value is the default");
  const off = M.captureTargets(false, "Pill-E", projects);
  assert.deepEqual(off.map((t) => t.name), ["Home", "Cobalt", "Project"], "no In-app line: no Assistant, Home first");
  assert.equal(M.targetOf(off, "").name, "Home");
  assert.equal(M.targetOf(off, "prj_1").project, "prj_1");
});

test("Quick-Capture: a destination gone since it was chosen falls back to the default", () => {
  const projects = [{ id: "prj_1", name: "Cobalt" }, { id: "prj_2", name: "Delta" }];
  const on = M.captureTargets(true, "Pill-E", projects);
  assert.equal(M.resolveDest(on, null), M.ASSISTANT_VALUE, "nothing chosen: the default");
  assert.equal(M.resolveDest(on, "prj_2"), "prj_2", "still offered: kept");
  assert.equal(M.resolveDest(on, ""), "", "Home chosen is Home, not the default");
  // The project archived: no longer offered, back to the first.
  const archived = M.captureTargets(true, "Pill-E", [projects[0]]);
  assert.equal(M.resolveDest(archived, "prj_2"), M.ASSISTANT_VALUE);
  // The In-app line turned off with the Assistant chosen: Home, the first left.
  const off = M.captureTargets(false, "Pill-E", projects);
  assert.equal(M.resolveDest(off, M.ASSISTANT_VALUE), "");
  assert.equal(M.resolveDest([], "prj_1"), "", "nothing offered");
  assert.equal(M.resolveDest([], null), "");
});

test("Quick-Capture: the unsent words are kept, let go once sent or empty, and a locked storage keeps nothing", () => {
  const mem = () => {
    const m = new Map();
    return { m, getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => void m.set(k, String(v)), removeItem: (k) => void m.delete(k) };
  };
  const s = mem();
  assert.equal(M.readDraft(s), "", "nothing kept");
  M.writeDraft(s, "half a thought");
  assert.equal(s.m.get(M.DRAFT_KEY), "half a thought");
  assert.equal(M.readDraft(s), "half a thought", "back after the window went");
  M.writeDraft(s, "   ");
  assert.equal(s.m.has(M.DRAFT_KEY), false, "blank: let go");
  M.writeDraft(s, "again");
  M.writeDraft(s, "");
  assert.equal(s.m.has(M.DRAFT_KEY), false, "sent: let go");
  const locked = { getItem: () => { throw new Error("SecurityError"); }, setItem: () => { throw new Error("QuotaExceeded"); }, removeItem: () => { throw new Error("SecurityError"); } };
  assert.equal(M.readDraft(locked), "");
  assert.doesNotThrow(() => M.writeDraft(locked, "x"));
  assert.doesNotThrow(() => M.writeDraft(locked, ""));
  assert.equal(M.readDraft(null), "");
  assert.doesNotThrow(() => M.writeDraft(undefined, "x"));
});

test("Quick-Capture holds a thought back only where nothing would run it", () => {
  const home = { value: "", name: "Home", kind: "thread", project: null };
  const project = { value: "prj_1", name: "Gong", kind: "thread", project: "prj_1" };
  const assistant = { value: M.ASSISTANT_VALUE, name: "Pill-E", kind: "in-app" };
  const some = { runs_on: { model: "a", harness: "claude-code" }, own_harness: false, harnesses_needing_a_model: ["claude-code"], assistant_runs: true, assistant_own_runs: true };
  const none = { ...some, runs_on: null, assistant_runs: false, assistant_own_runs: false };
  const runs = (target, said, { ws = {}, hive = null, thread = null } = {}) => M.captureRuns(target, said, ws, hive, thread);
  assert.deepEqual([runs(home, some), runs(home, none)], [true, false]);
  assert.equal(runs(home, { ...none, own_harness: true }), true, "the hub's own harness");
  assert.equal(runs(home, {}), true, "an older hub: it has the last word");
  assert.equal(runs(home, none, { ws: { default_model: { model: "a" } } }), true, "a default that is down is waited for");
  assert.equal(runs(project, none), true, "its Hive not read yet");
  assert.equal(runs(project, none, { hive: { model: "a" } }), true);
  assert.equal(runs(project, some, { hive: {} }), true, "Hive names nothing: what new work starts on");
  assert.equal(runs(project, some, { hive: { harness: "claude-code" } }), false, "its harness alone runs nothing");
  assert.equal(runs(project, some, { hive: { harness: "antigravity" } }), true);
  const chosen = { ws: { assistant_model: { model: "gone" } } };
  assert.equal(runs(assistant, { ...some, assistant_runs: false }, chosen), false, "another never stands in for the one chosen");
  assert.equal(runs(assistant, some, chosen), true);
  assert.equal(runs(assistant, { ...some, assistant_runs: undefined }, chosen), true, "not said");
  const gone = { ...some, assistant_runs: false, assistant_own_runs: false };
  const row = (follows_assistant) => ({ ...chosen, thread: { model: "gone", harness: "claude-code", follows_assistant } });
  assert.equal(runs(assistant, gone, row(true)), false, "its thread's row keeps a copy of the model that went");
  assert.equal(runs(assistant, some, row(true)), true);
  assert.equal(runs(assistant, gone, row(false)), true, "moved to a model of its own, it follows no more");
  const byDefault = { ...some, assistant_own_runs: false };
  assert.equal(runs(assistant, byDefault, chosen), true, "a default set: a new thread runs on it");
  assert.equal(runs(assistant, byDefault, row(true)), false, "the one there already waits for the model that went");
  assert.equal(runs(assistant, { ...some, assistant_own_runs: undefined }, row(true)), true, "not said: an older hub has the last word");
  assert.equal(runs(assistant, none), false, "none chosen, and nothing runs");
});
