// A place's load as the record counts it against `at_once` (`running_on_place`): a top-level assistant main thread
// (`is_assistant_main_thread`) never takes a slot, so no page reads "Full" or "76 of 75" while the record still admits
// regular threads, and a cloud sandbox's run, at no place, never fills a machine. Pure: `queue/placeLoad.ts` and
// `queue/waits.ts` read with no page; the place page and the picker read as text for the shared count (drawn, they are
// `place-load-render.test.mjs`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// Compiled together: one copy of placeLoad, which waits re-exports.
const [{ isAssistantMainThread, takesPlaceRoom, runningOnPlace, waitingOnPlace }, waits] = await loadMany(["queue/placeLoad", "queue/waits"]);

const OWN = "thr_own_assistant";
const MAC = "plc_mac";
const channel = { kind: "channel", channel: "imessage", contact: "con_1" };
const tag = (contact_tier) => ({ session_context: "message_assistant", contact_id: "con_1", contact_name: "Sam", contact_tier, line: "iMessage" });
let n = 0;
const run = (more = {}) => ({ id: `thr_${++n}`, state: "running", place: MAC, origin: { kind: "member" }, ...more });

test("the record's assistant main thread rule, case by case", () => {
  // The owner's assistant thread, as the workspace names it now: with or without its first message's tag.
  assert.equal(isAssistantMainThread(run({ id: OWN }), OWN), true, "the owner's assistant thread before its first message");
  assert.equal(isAssistantMainThread(run({ id: OWN, origin: channel, assistant: tag("owner") }), OWN), true, "the owner's assistant thread on a channel");
  assert.equal(isAssistantMainThread(run({ id: OWN }), null), false, "retired or not named: it counts again");
  assert.equal(isAssistantMainThread(run({ id: OWN }), "thr_other"), false, "an earlier owner's assistant thread counts");
  // A contact's own conversation on a channel, outside any project, with no parent.
  for (const tier of ["trusted", "read_only", "custom"]) assert.equal(isAssistantMainThread(run({ origin: channel, assistant: tag(tier) }), OWN), true, tier);
  assert.equal(isAssistantMainThread(run({ origin: channel, assistant: tag("blocked") }), OWN), false, "a blocked contact's");
  assert.equal(isAssistantMainThread(run({ origin: channel, assistant: tag("owner") }), OWN), false, "an owner-tier conversation that is not the named one");
  assert.equal(isAssistantMainThread(run({ origin: channel }), OWN), false, "a channel thread with no assistant tag");
  assert.equal(isAssistantMainThread(run({ assistant: tag("trusted") }), OWN), false, "tagged, but no channel opened it");
  assert.equal(isAssistantMainThread(run({ origin: channel, assistant: tag("trusted"), parent: { thread: "thr_p", as: "handoff" } }), OWN), false, "a contact's thread handed off from another");
  // Never exempt, whatever else it is.
  assert.equal(isAssistantMainThread(run({ id: OWN, project: "prj_a" }), OWN), false, "a project's thread");
  assert.equal(isAssistantMainThread(run({ id: OWN, origin: { kind: "hub", hidden: true } }), OWN), false, "a hidden hub thread");
  assert.equal(isAssistantMainThread(run({ id: OWN, origin: { kind: "routine", routine: "rtn_1" } }), OWN), false, "a routine's run");
  assert.equal(isAssistantMainThread(run({ id: OWN, parent: { thread: "thr_p", as: "helper" } }), OWN), false, "a helper, even one named so");
  assert.equal(isAssistantMainThread(run({ origin: channel, assistant: tag("trusted"), parent: { thread: OWN, as: "helper" } }), OWN), false, "a contact conversation's helper");
  assert.equal(isAssistantMainThread(run(), OWN), false, "an ordinary Home thread");
  assert.equal(takesPlaceRoom(run({ id: OWN }), OWN), false);
  assert.equal(takesPlaceRoom(run(), OWN), true);
});

test("a place's load leaves exempt assistant main threads out, as running_on_place does", () => {
  const regular = [run(), run({ project: "prj_a" })];
  const exempt = [run({ id: OWN }), run({ origin: channel, assistant: tag("trusted") })];
  const elsewhere = [run({ place: "plc_vm" })];
  const all = [...regular, ...exempt, ...elsewhere];
  assert.equal(runningOnPlace(all, MAC, OWN), 2, "the two regular ones only");
  assert.equal(runningOnPlace(all, MAC, null), 3, "with no owner's assistant named, only the contact's conversation is left out");
  assert.equal(runningOnPlace(all, MAC), 3, "the owner's assistant unknown: counted, as a retired one is");
  assert.equal(waits.runningOnPlace, runningOnPlace, "the Queue reads the same count");
});

test("the Queue never says a place is fuller than the record counts it", () => {
  const places = new Map([[MAC, { id: MAC, name: "This Mac", kind: "node", where: "here", at_once: 2 }]]);
  const one = run();
  const all = [one, run({ id: OWN }), run({ origin: channel, assistant: tag("trusted") })];
  const facts = { places, roles: new Map(), models: [], resources: [], compartments: [], accounts: [], hubState: "running", projectState: () => "active", running: all, ownAssistant: OWN, projectName: () => "Home" };
  const entry = { id: "qe_1", who: { kind: "thread", thread: "thr_q" }, waits_for: { kind: "place", place: MAC } };
  assert.deepEqual(waits.waitsFor(entry, facts), ["This Mac", "1 of 2", false], "Queued's heading: 1 of 2, never 3 of 2");
  assert.deepEqual(waits.slotWords(entry, facts), { reason: waits.WAITING(), what: "", runNext: false }, "room left: not said to wait for a slot");
  const unaware = { ...facts, ownAssistant: undefined };
  assert.deepEqual(waits.waitsFor(entry, unaware), ["This Mac", "2 of 2", false], "with the owner's assistant unknown it still counts");

  const ctx = { places, nodes: new Map(), projects: new Map(), workspace: { hub_state: "running", assistant_thread: OWN }, sandboxOf: () => null };
  const [g] = waits.groupRunning(all, all, ctx, false);
  assert.equal(g.used, 1, "Running's place group: 1 of 2 slots");
  assert.equal(g.slots, 2);
  assert.equal(g.threads.length, 3, "every thread running there is still listed");
});

test("one machine: cloud sandbox runs, at no place, take none of its room", () => {
  const own = run({ place: null, target: "sandbox:auto" });
  const pool = run({ place: null, target: "sandbox:sbx_boat", sandbox_provider: "sbx_boat" });
  const onNode = run({ place: null, node: "nod_sandbox" });
  const { place: _, ...unset } = run({ target: "sandbox:auto" });
  const sandboxes = [own, pool, onNode, unset];
  assert.equal(runningOnPlace(sandboxes, MAC, OWN), 0, "none of them is on the only machine");
  assert.equal(runningOnPlace([run(), ...sandboxes], MAC, OWN), 1, "its own run alone");

  const mac = { id: MAC, name: "This Mac", kind: "node", where: "here", at_once: 2 };
  assert.ok(runningOnPlace([run(), ...sandboxes], MAC, OWN) < mac.at_once, "1 of 2 with four sandboxes awake: not Full, 1 free");
  assert.equal(runningOnPlace([run(), run(), ...sandboxes], MAC, OWN), mac.at_once, "Full by its own two runs");
});

test("what waits for a place is what the queue says waits for it", () => {
  const entry = (waits_for) => ({ id: `qe_${++n}`, who: { kind: "thread", thread: `thr_${n}` }, waits_for });
  const entries = [
    entry({ kind: "place", place: MAC }),
    entry({ kind: "place", place: MAC }),
    entry({ kind: "place", place: "plc_vm" }),
    entry({ kind: "sandbox", provider: "sbx_boat" }),
    entry({ kind: "sandbox" }),
    entry({ kind: "role", role: "rol_1" }),
    { id: "qe_none", who: { kind: "thread", thread: "thr_none" } },
  ];
  assert.equal(waitingOnPlace(entries, MAC), 2, "never a wait for a cloud sandbox, a role or another machine");
  assert.equal(waitingOnPlace([], MAC), 0);
});

test("a place's page and the picker's room read the shared count", () => {
  const places = asEnglish(readFileSync(resolve(SRC, "settings/Places.tsx"), "utf8"));
  assert.match(places, /import \{ runningOnPlace, waitingOnPlace \} from "\.\.\/queue\/placeLoad";/);
  assert.match(places, /return pl \? runningOnPlace\(running\(\), str\(pl\.id\), str\(ws\(\)\?\.assistant_thread\) \|\| null\) : busyOn\(n\(\)\);/, "a machine's row: its place's N of M reads the record's count");
  assert.doesNotMatch(places, /running\(\)\.filter\(\(t\) => t\.place === pl\.id\)\.length/, "no raw count of a place's running threads");
  assert.match(places, /const runningOn = \(p: Row\) => runningOnPlace\(running\(\), str\(p\.id\), str\(m\.workspace\(\)\?\.assistant_thread\) \|\| null\);/, "Full and N of M on a place read the record's count");
  assert.match(places, /const queuedOn = \(p: Row\) => waitingOnPlace\(waiting\(\), str\(p\.id\)\);/, "N queued on a place reads the queue's waits for it");
  const picker = asEnglish(readFileSync(resolve(SRC, "thread/Picker.tsx"), "utf8"));
  assert.match(picker, /import \{ runningOnPlace \} from "\.\.\/queue\/placeLoad";/);
  assert.match(picker, /const busy = runningOnPlace\(running\(\), str\(p\.id\), str\(m\.workspace\(\)\?\.assistant_thread\) \|\| null\);/, "N free reads the record's count");
  for (const [name, src] of [["Places.tsx", places], ["Picker.tsx", picker]]) assert.doesNotMatch(src, /!t\.place\b/, `${name} charges no run at no place to a machine`);
});
