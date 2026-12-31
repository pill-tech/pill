// A shared router serving every maker's models to several harnesses, as the hub scopes it (`could_run`,
// `api::runs_family`): where no harness names a model, a maker's model (Claude, GPT, Gemini, Muse) runs in its maker's
// harness and in a harness of no maker's (OpenCode, Pi, one a member added), never in another maker's; a model of no
// maker's runs anywhere its provider serves; a harness's own name for a model always wins.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const F = await load("thread/modelFamily");
const M = await load("thread/modelHarnesses");
const H = await load("settings/harnessAuth");

const api = (name, wire, harnesses, models) => ({
  name,
  kind: "key",
  state: "ok",
  api: { preset: "custom", label: name, wire, harnesses, tested: null },
  models: Object.fromEntries(models.map((m) => (Array.isArray(m) ? m : [m, ""]))),
});
const model = (name, harnesses = []) => ({ name, names: { harnesses: harnesses.map((h) => ({ harness: h, name })), providers: [] }, accounts: [] });

// Codex and Muse Code are the makers' harnesses on the router (both send OpenAI's Responses API to it).
const shared = api("shared-router", "openai_compatible", ["opencode", "pi", "codex", "muse"], [
  "claude-opus-5-5",
  "gpt-6-sol",
  "gemini-4-neon",
  "muse-spark-1.3",
  "glm-5.3",
  ["house-large", "anthropic/claude-opus-5.5"],
]);
const added = ["claude-code", "codex", "antigravity", "opencode", "pi", "muse"];
const routing = { harnesses: { opencode: { mode: "api", provider: "shared-router" }, pi: { mode: "api", provider: "shared-router" }, codex: { mode: "api", provider: "shared-router" } } };
const authOf = (rows) => (h) => H.effectiveAuth(h, rows, routing);
const runsIn = (m, rows = [shared], harnesses = added) => M.couldRun(typeof m === "string" ? model(m) : m, harnesses, rows, authOf(rows)).sort();

test("a model's maker is read from its id and a router's prefix, held to the hub's own case table", () => {
  const table = JSON.parse(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/proto/src/model_families.json"), "utf8"));
  assert.ok(table.cases.length >= 40, String(table.cases.length));
  for (const [id, family] of table.cases) assert.equal(F.modelFamily(id), family, id);
});

test("Muse Code by any spelling is Muse's harness, and a model named for a harness runs there alone", () => {
  for (const name of ["muse", "Muse", "Muse Code", "muse-code", "muse_code", "musecode", "muse@1.2"]) {
    assert.equal(H.harnessId(name), "muse", name);
    assert.equal(F.runsFamily(name, "claude"), false, name);
  }
});

test("a family is read from the id an account serves, else lists, never one kept for a member's own turns", () => {
  const plain = model("house-large");
  const served = (models, catalog = {}, own = false) => ({ name: "r", kind: "key", models, catalog: { models: catalog }, ...(own ? { serves: { kind: "own_turns" } } : {}) });
  assert.equal(F.familyOf(plain, [served({ "house-large": "anthropic/claude-opus-5.5" })]), "claude");
  assert.equal(F.familyOf(plain, [served({ "house-large": "" }, { "house-large": { id: "gpt-6-sol" } })]), "codex");
  assert.equal(F.familyOf(plain, [served({ "house-large": "anthropic/claude-opus-5.5" }, {}, true)]), null);
});

test("a maker's harness runs its own family alone; OpenCode, Pi and a member's harness run every family", () => {
  for (const [harness, family] of [["claude-code", "claude"], ["codex", "codex"], ["antigravity", "gemini"], ["muse", "muse"]]) {
    for (const other of ["claude", "codex", "gemini", "muse"]) assert.equal(F.runsFamily(harness, other), other === family, `${harness} ${other}`);
    assert.ok(F.runsFamily(harness, null), harness);
  }
  for (const harness of ["opencode", "pi", "hermes"]) for (const f of ["claude", "codex", "gemini", "muse", null]) assert.ok(F.runsFamily(harness, f), `${harness} ${f}`);
});

test("a shared router never offers another maker's model under Codex; Muse Code on it, OpenCode and Pi keep them all", () => {
  for (const name of ["claude-opus-5-5", "gemini-4-neon", "house-large"]) assert.deepEqual(runsIn(name), ["muse", "opencode", "pi"], name);
  assert.deepEqual(runsIn("gpt-6-sol"), ["codex", "muse", "opencode", "pi"]);
  assert.deepEqual(runsIn("muse-spark-1.3"), ["muse", "opencode", "pi"]);
  assert.deepEqual(runsIn("glm-5.3"), ["codex", "muse", "opencode", "pi"]);
  const rows = M.pickerRows(["claude-opus-5-5", "glm-5.3", "gpt-6-sol", "muse-spark-1.3"].map((n) => model(n)), added, [shared], authOf([shared]));
  assert.deepEqual(rows.filter((r) => r.harness === "codex").map((r) => r.model.name).sort(), ["glm-5.3", "gpt-6-sol"]);
  assert.deepEqual(rows.filter((r) => r.harness === "muse").map((r) => r.model.name).sort(), ["claude-opus-5-5", "glm-5.3", "gpt-6-sol", "muse-spark-1.3"], "all the router lists");
  assert.deepEqual(M.cleanupModels([model("claude-opus-5-5")], ["codex"], [shared], authOf([shared])), []);
});

test("a maker's harness on a router serving several families runs its own family alone", () => {
  const codexRouter = api("codex-router", "openai_compatible", ["codex"], ["gpt-6-sol", "gemini-4-neon", "kimi-k3"]);
  const rows = [codexRouter];
  const auth = (h) => H.effectiveAuth(h, rows, { harnesses: { codex: { mode: "api", provider: "codex-router" } } });
  const run = (n) => M.couldRun(model(n), ["codex"], rows, auth);
  assert.deepEqual(run("gpt-6-sol"), ["codex"]);
  assert.deepEqual(run("gemini-4-neon"), []);
  assert.deepEqual(run("kimi-k3"), ["codex"]);
});

test("a harness's own name for a model wins, and a model no account serves still goes to no other maker's harness", () => {
  // Named in Muse Code: Muse Code runs it once it is signed in at the hub (never on a node's own sign-in).
  assert.deepEqual(M.couldRun(model("claude-for-muse", ["muse"]), ["muse"], [], (h) => H.effectiveAuth(h, [], {})), []);
  const hubMuse = { name: "muse", kind: "sign_in", provider: "muse", state: "ok" };
  assert.deepEqual(M.couldRun(model("claude-for-muse", ["muse"]), ["muse"], [hubMuse], (h) => H.effectiveAuth(h, [hubMuse], {})), ["muse"]);
  // No names, no account: any harness with a way in but another maker's.
  const none = (h) => H.effectiveAuth(h, [], {});
  assert.deepEqual(M.couldRun(model("claude-by-hand"), ["muse", "hermes"], [], none).sort(), ["hermes"]);
});
