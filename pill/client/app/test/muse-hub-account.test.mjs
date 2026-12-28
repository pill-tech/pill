// Muse Code signed in once at the hub: the client's hand-copied harness tables agree with the hub's
// (`crates/proto/src/api.rs`), Muse is an account harness that also speaks OpenAI's Responses API to the gateway (an
// OpenAI-compatible provider or pill-router), with no account at the hub it is not set up (no screen offers a node's
// own sign-in, though the hub still honours Muse's from before), and a node's own sign-in is told apart from the key the
// hub granted it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const H = await load("settings/harnessAuth");
const M = await load("thread/modelHarnesses");
const N = await load("settings/nodeSignIn");

const here = dirname(fileURLToPath(import.meta.url));
const API_RS = readFileSync(resolve(here, "../../../crates/proto/src/api.rs"), "utf8");

/** The string list a Rust `&[&str]` constant names. */
function rustList(name) {
  const m = API_RS.match(new RegExp(`pub const ${name}: &\\[&str\\] = &\\[([^\\]]*)\\];`));
  assert.ok(m, `${name} in api.rs`);
  return [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
}

/** The account harnesses in api.rs: harness, its account's provider and its wires. */
function rustAccountHarnesses() {
  const block = API_RS.match(/pub const ACCOUNT_HARNESSES: &\[HarnessKind\] = &\[([\s\S]*?)\n\];/);
  assert.ok(block, "ACCOUNT_HARNESSES in api.rs");
  const wire = { Anthropic: "anthropic", OpenaiCompatible: "openai_compatible", Gemini: "gemini" };
  // A harness's wires as a list (`&[ApiWire::Anthropic]`) or a named one (`BOTH`), read from its own constant.
  const named = Object.fromEntries([...API_RS.matchAll(/const (\w+): &\[ApiWire\] = &\[([^\]]*)\];/g)].map((m) => [m[1], m[2]]));
  // A harness by its id (`"codex"`) or a named one (`CODEX_SECURITY`), read from its own constant.
  const ids = Object.fromEntries([...API_RS.matchAll(/pub const (\w+): &str = "([^"]+)";/g)].map((m) => [m[1], m[2]]));
  return [...block[1].matchAll(/HarnessKind \{ harness: (?:"([^"]+)"|(\w+)), account: Some\("([^"]+)"\), wires: (?:&\[([^\]]*)\]|(\w+)) \}/g)].map((m) => ({
    harness: m[1] ?? ids[m[2]],
    provider: m[3],
    wires: [...(m[4] ?? named[m[5]] ?? "").matchAll(/ApiWire::(\w+)/g)].map((w) => wire[w[1]]),
  }));
}

test("the client's harness tables are the hub's", () => {
  const rust = rustAccountHarnesses();
  assert.deepEqual(Object.fromEntries(rust.map((k) => [k.harness, k.provider])), { ...H.ACCOUNT_HARNESSES });
  for (const k of rust) assert.deepEqual([...(H.WIRES_FOR[k.harness] ?? [])], k.wires, k.harness);
  assert.deepEqual([...H.PILL_ROUTER_UNREACHABLE], rustList("PILL_ROUTER_UNREACHABLE"));
  assert.deepEqual([...H.PILL_ROUTER_UNREACHABLE], [], "every harness pill ships reaches the gateway");
  // pill-router's harnesses are the record's `PILL_ROUTER_SHIPPED`.
  const accountRs = readFileSync(resolve(here, "../../../crates/record/src/reduce/account.rs"), "utf8");
  const shipped = accountRs.match(/const PILL_ROUTER_SHIPPED: &\[&str\] = &\[([^\]]*)\];/);
  assert.ok(shipped, "PILL_ROUTER_SHIPPED in account.rs");
  assert.deepEqual([...H.PILL_ROUTER_HARNESSES].sort(), [...shipped[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]).sort());
  // Node sign-in and model discovery stand apart from whether a harness reaches the gateway.
  assert.deepEqual(rustList("NODE_MODEL_DISCOVERY_HARNESSES"), ["muse", "codex", "claude-code"]);
  assert.deepEqual([...M.API_ONLY], rustList("API_ONLY_HARNESSES"));
  // The screens offer no sign-in on each node (every account harness signs in once, at the hub); the hub may still
  // honour one a node kept from before, so its own list is the wider one.
  const hubFiles = readFileSync(resolve(here, "../../../crates/hub/src/files.rs"), "utf8");
  const nodes = hubFiles.match(/const SIGNS_IN_ON_NODES: &\[&str\] = &\[([^\]]*)\];/);
  assert.ok(nodes, "SIGNS_IN_ON_NODES in files.rs");
  assert.deepEqual([...H.SIGNS_IN_ON_NODES], []);
  const hubNodes = [...nodes[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
  // The hub's own list, pinned: Muse's node sign-in from before, kept by the hub and offered by no screen. One more there
  // (OpenCode, say) is a node sign-in the screens would have to say something about.
  assert.deepEqual(hubNodes, ["muse"]);
});

test("Muse Code is an account harness that speaks OpenAI's Responses API: on pill-router or an OpenAI-compatible provider too", () => {
  for (const name of ["muse", "Muse Code", "muse-code"]) {
    assert.equal(H.accountProviderOf(name), "muse", name);
    assert.ok(!H.signsInOnNodes(name) && !H.gatewayUnreachable(name) && H.pillRouterCapable(name), name);
    assert.ok(H.speaks(name, "openai_compatible") && !H.speaks(name, "anthropic") && !H.speaks(name, "gemini"), name);
  }
  assert.deepEqual(H.setAuthArgs("muse", "account"), { harness: "muse", mode: "account" });
  assert.deepEqual(H.setAuthArgs("muse", "pill_router"), { harness: "muse", mode: "pill_router" });
  assert.deepEqual(H.setAuthArgs("muse", "api", "Acme"), { harness: "muse", mode: "api", provider: "Acme" });
  // pill-router serves it the models it routes in OpenAI's Responses API alone, as the hub's `speaks_with`.
  assert.ok(M.speaksWith("muse", { wires: ["openai_responses", "openai_chat"] }));
  assert.ok(M.speaksWith("Muse Code", { wires: ["anthropic", "openai_responses"] }));
  assert.ok(!M.speaksWith("muse", { wires: ["anthropic", "openai_chat"] }), "never chat completions or the Messages API alone");
  assert.ok(!M.speaksWith("muse", { wires: ["antigravity_grant"] }));
  // An account of it, by any name its provider goes by, is its sign-in.
  const hub = { name: "muse", kind: "sign_in", provider: "muse", state: "ok" };
  assert.equal(H.harnessOfAccount({ ...hub, provider: "meta" }), "muse");
  assert.equal(H.signInOf("Muse Code", [hub])?.name, "muse");
  assert.equal(H.accountLabel(hub), "Muse Code");
  assert.deepEqual(H.effectiveAuth("muse", [hub], null), { mode: "account", account: hub, explicit: false });
  assert.deepEqual(H.authWords({ mode: "account", account: hub, explicit: false }, null, { words: "Not set up", bad: false }), { words: "Signed in", bad: false });
  // No account at the hub yet: what each node says of its own.
  assert.deepEqual(H.authWords({ mode: "account", account: null, explicit: true }, null, { words: "Signed in", bad: false }), { words: "Signed in", bad: false });
  // The sign-in steps add it under its provider's name.
  const steps = H.signInSteps("muse", [], { id: "muse", format: "responses", address: "https://api.meta.ai" });
  assert.deepEqual(steps.map((s) => s.name), ["account.add", "account.sign_in"]);
  assert.equal(steps[0].args.provider, "muse");
});

test("the Meta API preset is the hub's: OpenCode alone by default, so a Meta key never moves Muse Code onto metered API", async () => {
  const A = await load("settings/authModel");
  const meta = A.API_PRESETS.find((p) => p.preset === "meta");
  assert.ok(meta, "a Meta preset");
  const block = API_RS.match(/ApiPreset::Meta => PresetInfo \{([\s\S]*?)\n        \},/);
  assert.ok(block, "ApiPreset::Meta in api.rs");
  assert.equal(meta.label, block[1].match(/label: "([^"]+)"/)[1]);
  assert.deepEqual(meta.wires, [{ wire: "openai_compatible", base_url: block[1].match(/wires: vec!\[\(OpenaiCompatible, "([^"]+)"\)\]/)[1] }]);
  assert.deepEqual(meta.harnesses, [...block[1].match(/harnesses: vec!\[([^\]]*)\]/)[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]));
  assert.deepEqual(meta.harnesses, ["opencode", "pi"], "never Muse Code unless the member links it");
  assert.deepEqual(meta.models.map((m) => m.id), [...block[1].match(/models: vec!\[([\s\S]*?)\],/)[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]));
  assert.equal(meta.keys_at, block[1].match(/keys_at: Some\("([^"]+)"\)/)[1]);
  assert.equal(A.API_PRESETS.at(-1).preset, "custom", "custom last");
  // Any provider that speaks its format may be Muse Code's default (`SCOPE_HARNESSES`), where the member says so.
  assert.ok(A.SCOPE_HARNESSES.includes("muse"));
});

test("Muse Code signs in once at the hub: with no account there it is not set up, as any account harness", () => {
  assert.ok(!M.setUp("muse", { mode: "none" }));
  assert.ok(!M.setUp("muse", { mode: "account", account: null, explicit: true }));
  assert.ok(M.setUp("muse", { mode: "account", account: { name: "muse", kind: "sign_in", provider: "muse", state: "ok" }, explicit: false }));
  assert.ok(!M.setUp("muse", { mode: "account", account: { name: "muse", kind: "sign_in", provider: "muse", state: "off" }, explicit: false }), "switched off");
  // Claude Code and OpenCode with no sign-in at the hub: not offered either.
  for (const h of ["claude-code", "opencode"]) {
    assert.ok(!M.setUp(h, { mode: "none" }), h);
    assert.ok(!M.setUp(h, { mode: "account", account: null, explicit: true }), h);
  }
  assert.ok(M.setUp("opencode", { mode: "account", account: { name: "opencode", kind: "sign_in", provider: "opencode", state: "ok", plan: "Go" }, explicit: false }));
});

test("a node's own Muse sign-in is told apart from the key the hub granted it", () => {
  const row = (state, label) => ({ node: "n", name: "Mac", online: true, supported: true, state, label });
  assert.ok(N.ownSignInOn([row("signed_in", "person@example.com")]));
  assert.ok(!N.ownSignInOn([row("signed_in", "stored key")]));
  assert.ok(!N.ownSignInOn([row("signed_out"), row("offline")]));
  assert.ok(!N.ownSignInOn(null));
});

test("a Muse Code sign-in's models are discovered at the hub, so Settings lists them with a Refresh", () => {
  // The hub lists Muse Code's models (Meta's `/muse-code/models`, asked with the minted key) and reads no limits of it.
  const muse = JSON.parse(readFileSync(resolve(here, "../../../providers/muse.json"), "utf8"));
  assert.equal(muse.quota?.kind, "muse");
  assert.equal(muse.quota?.models, "/muse-code/models");
  assert.ok(!muse.quota?.summary, "no limits read");
  // The hub says so: a Muse sign-in's models, and Muse Code's own, are discovered (never named by hand).
  const CATALOG_RS = readFileSync(resolve(here, "../../../crates/proto/src/catalog.rs"), "utf8");
  const source = (fn) => CATALOG_RS.match(new RegExp(`pub fn ${fn}\\(\\w+: &str\\) -> ModelSource \\{([\\s\\S]*?)\\n\\}`))?.[1] ?? "";
  assert.match(source("provider_model_source"), /"muse" \| "muse-code" \| "meta" => ModelSource::Discovered/);
  assert.match(source("harness_model_source"), /"muse" \| "muse-code" => ModelSource::Discovered/);
  // Settings shows the discovered list and its Refresh wherever the hub says `discovered`, for any provider.
  // The rule is Auth.tsx's `accountDiscovers`; the account's own page lists its models with it (one model list a page,
  // #32222: the harness's page lists them in its own Models section, never in the account panel).
  const AUTH = readFileSync(resolve(here, "../src/settings/Auth.tsx"), "utf8");
  assert.match(AUTH, /export function accountDiscovers\(account: Row\): boolean \{\s*return modelSourceOf\(str\(account\.name\)\) === "discovered" \|\| subFor\(providerOf\(account\)\)\?\.source === "discovered";\s*\}/);
  const HARNESSES = readFileSync(resolve(here, "../src/settings/Harnesses.tsx"), "utf8");
  assert.match(HARNESSES, /<ModelsPanel account=\{acct\(\)\} sub=\{subFor\(providerOf\(acct\(\)\)\)\} discovers=\{accountDiscovers\(acct\(\)\) && !isLeased\(acct\(\)\)\} labelledBy=\{ids\.models\} \/>/);
  assert.match(AUTH, /\.\.\.\(p\.model_source \? \{ source: p\.model_source \} : \{\}\)/);
});
