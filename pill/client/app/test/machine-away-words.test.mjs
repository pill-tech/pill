// Why a machine is away, said one way everywhere (itm_01MAWH3T6NQQ6AF4Q73R99KF5R): "Updating" and "Reconnecting" are
// calm, only "Offline" is a fault, by its row in Health; and a project's Places, whose rows are places (`plc_…`), read by
// the machine each runs on (`nod_…`). Pure, no page; places-machine-states.test.mjs reads the pages themselves.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const W = await load("settings/placesWords");
const P = await load("settings/projectPlaces");

const node = (id, name, more = {}) => ({ kind: "node", id, name, up: false, ...more });
const UP = node("nod_up", "Studio", { up: true });
const UPDATING = node("nod_upd", "Laptop", { updating: true, away_since: 5 });
const RECONNECTING = node("nod_rec", "Desk", { reconnecting: true });
const OFFLINE = node("nod_off", "Home server", { away_since: 5 });
const health = { places: [{ kind: "hub", name: "Laptop", up: true }, UP, UPDATING, RECONNECTING, OFFLINE] };

test("why a machine is away, in one word; an older hub, or none, says Offline", () => {
  assert.deepEqual([UPDATING, RECONNECTING, OFFLINE, node("nod_x", "Old"), undefined].map(W.awayWord), ["Updating", "Reconnecting", "Offline", "Offline", "Offline"]);
});

test("a machine's row in Health: by its id, by its name where the hub gives none, never the hub's own row", () => {
  assert.equal(W.machineHealth(health, { id: "nod_upd", name: "Renamed" }), UPDATING);
  assert.equal(W.machineHealth(health, { id: "nod_gone", name: "Laptop" }), undefined, "another machine of that name is not it");
  const old = { places: [{ kind: "hub", name: "Laptop", up: true }, { kind: "node", name: "Laptop", up: false }] };
  assert.equal(W.machineHealth(old, { id: "nod_upd", name: "Laptop" }), old.places[1]);
  for (const none of [null, undefined, {}]) assert.equal(W.machineHealth(none, { id: "nod_upd" }), undefined);
});

test("what a page asks again on: the machines said away and up since, the same string while they are the same", () => {
  const said = [{ id: "nod_up", name: "Studio" }, { id: "nod_upd", name: "Laptop" }];
  assert.equal(W.backUp(health, said), "nod_up");
  assert.equal(W.backUp(health, [...said].reverse()), "nod_up");
  assert.equal(W.backUp(health, said.slice(1)), "", "one still away is waited for");
  assert.equal(W.backUp(null, said), "");
});

test("a project's Places: a machine's line is Up, calm while it updates or reconnects, a fault only offline", () => {
  assert.deepEqual(P.machineLineState(UP), { word: "Up", bad: false });
  assert.deepEqual(P.machineLineState(UPDATING), { word: "Updating", bad: false });
  assert.deepEqual(P.machineLineState(RECONNECTING), { word: "Reconnecting", bad: false });
  assert.deepEqual(P.machineLineState(OFFLINE), { word: "Offline", bad: true });
  assert.deepEqual(P.machineLineState(undefined), { word: "Up", bad: false }, "one Health says nothing of is not known to be away");
});

test("a target's line: Not ready is a fault, but never of a machine that updates or reconnects", () => {
  assert.deepEqual(P.targetLineState(true, OFFLINE), { word: "Up", bad: false });
  assert.deepEqual(P.targetLineState(false, UPDATING), { word: "Updating", bad: false });
  assert.deepEqual(P.targetLineState(false, RECONNECTING), { word: "Reconnecting", bad: false });
  for (const h of [UP, OFFLINE, undefined]) assert.deepEqual(P.targetLineState(false, h), { word: "Not ready", bad: true });
});

test("a project's place is read in Health by its machine, never by the place's own id", () => {
  const parts = source("settings/ProjectParts.tsx");
  assert.match(parts, /state: machineLineState\(healthOf\(str\(row\?\.node\), str\(row\?\.name\)\)\)/);
  assert.doesNotMatch(parts, /str\(x\.id\) === place\b/);
});

test("a row that is not the machine's own names it: Machine updating, never Updating, which there is the harness's or the folder's", () => {
  assert.match(source("settings/Harnesses.tsx"), /away=\{machineAwayWord\(awayWord\(machineHealth\(/);
  const memory = source("settings/Memory.tsx");
  assert.match(memory, /word: k === "offline" \? machineAwayWord\(away\) :/, "a folder of past sessions, wherever it stands");
  assert.match(memory, /value=\{progress\(s\(\), away\(s\(\)\.node\)\)\}/, "in the list");
  assert.match(memory, /value=\{progress\(src\(\), machineAway\(\)\)\}/, "and on its page");
  assert.match(memory, /value=\{m\.connected === false \? awaySaid\(away\(m\.node, m\.name\)\) : t\("memory\.memory\.notChecked"\)\}/, "a machine's own row says the short word");
});

test("a project's place that is switched off is never drawn as a fault", () => {
  assert.match(source("settings/ProjectParts.tsx"), /l\(\)\.state\.bad && l\(\)\.on \? "ppst bad" : undefined/);
});

test("no page of Settings says a machine is Offline off its connection alone", () => {
  for (const f of ["AgentManagedSandboxes", "Harnesses", "IsolatedVms", "Memory", "NodeSignIn", "ProjectParts", "Skills", "VaultSources"]) {
    const s = source(`settings/${f}.tsx`);
    // Only `awaySaid` and `machineAwayWord` say it: no word for Offline of the page's own, written out or by its key.
    assert.doesNotMatch(s, /[?:] "Offline"|t\("[\w.]*\.offline"\)/, f);
    assert.match(s, /from "\.\/placesWords"/, f);
  }
});
