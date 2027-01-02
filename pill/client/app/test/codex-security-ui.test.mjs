// Codex Security in the app (the owner's anti-ban rule, its third layer): registered as its own harness on Codex's
// ChatGPT sign-in, held to OpenAI's family though kept out of `VENDOR_FAMILIES`, and never offered (picker, @ list,
// a harness's pages, Dictation, Memory, Naming) a model that may be Antigravity's, Google's or Gemini's, nor put on an
// Antigravity or Google provider. Each rule mirrors the hub's (`crates/proto/src/api.rs`), held to the same cases.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const API_RS = readFileSync(resolve(here, "../../../crates/proto/src/api.rs"), "utf8");
const F = await load("thread/modelFamily");
const M = await load("thread/modelHarnesses");
const H = await load("settings/harnessAuth");
const T = await load("thread/mentions", {
  "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v)); const cap = (n) => (n ? n.charAt(0).toUpperCase() + n.slice(1) : n);',
});
const I = await load("board/pillPal/icons");

const CS = "codex-security";
const api = (name, wire, harnesses, models, extra = {}) => ({
  name,
  kind: "key",
  state: "ok",
  api: { preset: "custom", label: name, wire, harnesses, tested: null, ...(extra.api ?? {}) },
  models: Object.fromEntries(models.map((m) => (Array.isArray(m) ? m : [m, ""]))),
  ...(extra.row ?? {}),
});
const signIn = (name, provider, models) => ({ name, kind: "sign_in", provider, state: "ok", models: Object.fromEntries(models.map((m) => [m, ""])) });
const model = (name, harnesses = [], providers = []) => ({ name, names: { harnesses: harnesses.map((h) => ({ harness: h, name })), providers: providers.map((p) => ({ name: p })) }, accounts: [] });

/** The cases a Rust test of `api.rs` lists after `for <name> in [`, inside the test `fn`. */
function rustCases(fn, name) {
  const at = API_RS.indexOf(`fn ${fn}()`);
  assert.ok(at > 0, `${fn} in api.rs`);
  const open = API_RS.indexOf(`for ${name} in [`, at);
  const close = API_RS.indexOf("] {", open);
  assert.ok(open > 0 && close > open, `${name} cases in ${fn}`);
  return [...API_RS.slice(open, close).matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

test("Codex Security is its own harness on Codex's ChatGPT sign-in, speaking OpenAI's Responses API alone", () => {
  for (const given of ["codex-security", "codex_security", "codexsecurity", "Codex Security", " CODEX-SECURITY ", "codex-security@0.13.0"]) {
    assert.equal(H.harnessId(given), CS, given);
    assert.ok(H.isCodexSecurity(given), given);
  }
  for (const other of ["codex", "Codex", "codex-cli", "security"]) assert.ok(!H.isCodexSecurity(other), other);
  assert.equal(H.ACCOUNT_HARNESSES[CS], "codex");
  assert.equal(H.accountProviderOf("Codex Security"), "codex");
  assert.deepEqual([...H.WIRES_FOR[CS]], ["openai_compatible"]);
  assert.ok(H.hasToggle(CS) && H.accountCapable(CS));
  assert.ok(H.speaks(CS, "openai_compatible") && !H.speaks(CS, "gemini") && !H.speaks(CS, "anthropic"));
  // An OpenAI sign-in stays Codex's own; Codex Security shares it.
  const codexIn = signIn("codex", "codex", ["gpt-6-sol"]);
  assert.equal(H.harnessOfAccount(codexIn), "codex");
  assert.equal(H.signInOf(CS, [codexIn])?.name, "codex");
  assert.equal(M.harnessLabel("codex_security"), "Codex Security");
  // On pill-router now the hub ships it there (the record's `PILL_ROUTER_SHIPPED`), held to OpenAI's own models alone.
  assert.ok(H.pillRouterCapable(CS) && H.pillRouterCapable("Codex Security") && H.pillRouterCapable("codex_security"));
  assert.ok(H.PILL_ROUTER_HARNESSES.includes(CS));
});

test("held to OpenAI's family like Codex, yet kept out of VENDOR_FAMILIES so a GPT job never lands in it", () => {
  assert.ok(!F.VENDOR_FAMILIES.some((v) => v.harnesses.includes(CS)));
  assert.deepEqual(F.VENDOR_FAMILIES.find((v) => v.family === "codex").harnesses, ["codex"]);
  assert.ok(F.runsFamily(CS, "codex") && F.runsFamily("Codex Security", "codex"));
  for (const family of ["claude", "gemini", "muse"]) assert.ok(!F.runsFamily("codex_security", family), family);
  assert.ok(F.runsFamily(CS, null), "a model of no maker's runs on an API provider; pill-router is stricter");
});

test("the anti-ban rule is the hub's, case for case (`blocked_for_codex_security`)", () => {
  const blocked = rustCases("codex_security_never_runs_an_antigravity_google_or_gemini_model", "blocked");
  const allowed = rustCases("codex_security_never_runs_an_antigravity_google_or_gemini_model", "allowed");
  assert.ok(blocked.length >= 25 && allowed.length >= 10, "read the hub's cases");
  for (const id of blocked) {
    assert.ok(F.blockedForCodexSecurity(id), id);
    assert.match(F.codexSecurityRefusal(id), /OpenAI models only/, id);
  }
  for (const id of allowed) {
    assert.ok(!F.blockedForCodexSecurity(id), id);
    assert.equal(F.codexSecurityRefusal(id), null, id);
  }
  // The spec's own list besides.
  for (const id of ["gemini-4-neon", "gemini4", "gemma-4", "antigravity/x", "agy:gpt-6-sol", "agy_gpt-6-sol", "google/gemini-3.1-pro", "google:gemma-4"]) assert.ok(F.blockedForCodexSecurity(id), id);
});

// pill-router's models as the workspace row keeps them.
const routed = (id, wires, harnesses = [], aliases = []) => ({ id, wires, harnesses, aliases, enabled: true });
const PR_MODELS = {
  "gpt-6-sol": routed("gpt-6-sol", ["openai_responses", "openai_chat"]),
  "gpt-6-luna": routed("gpt-6-luna", ["openai_chat"]),
  "gpt-house": routed("gpt-house", ["openai_responses", "antigravity_grant"], [CS]),
  "house-large": routed("house-large", ["openai_responses"], [CS], ["google/gemini-3.1-pro"]),
  "gemini-4-neon": routed("gemini-4-neon", ["openai_responses"], [CS, "opencode"]),
  "claude-opus-5-5": routed("claude-opus-5-5", ["anthropic", "openai_responses"]),
  "gpt-6-sol-agy-pool": routed("gpt-6-sol-agy-pool", ["openai_responses"], ["agy", CS]),
  "gpt-oss-120b": routed("gpt-oss-120b", ["openai_responses"]),
};
const PR = { url: "http://127.0.0.1:8317", enabled: true, models: PR_MODELS };

test("on pill-router: OpenAI's own over Responses alone, never a leased, aliased, Antigravity-listed or open-weight model", () => {
  const gpt = PR_MODELS["gpt-6-sol"];
  assert.ok(M.speaksWith(CS, gpt) && M.pillRouterRunsIn("Codex Security", gpt) && M.pillRouterServes(PR, "gpt-6-sol", CS));
  assert.ok(!M.pillRouterModelBlockedForCodexSecurity(gpt));
  assert.ok(!M.speaksWith(CS, PR_MODELS["gpt-6-luna"]), "the Responses API alone");
  for (const id of ["gpt-house", "house-large", "gemini-4-neon", "claude-opus-5-5", "gpt-6-sol-agy-pool", "gpt-oss-120b"]) {
    const m = PR_MODELS[id];
    assert.ok(M.pillRouterModelBlockedForCodexSecurity(m), id);
    assert.ok(!M.pillRouterRunsIn(CS, m), id);
    assert.ok(!M.speaksWith(CS, m), id);
    assert.ok(!M.pillRouterServes(PR, id, "codex_security"), id);
    assert.ok(!M.pillRouterOffers(PR, id, CS), id);
  }
  // Codex keeps what it ran before: the rule is Codex Security's alone.
  assert.ok(M.pillRouterServes(PR, "gpt-6-sol", "codex") && M.pillRouterServes(PR, "gpt-oss-120b", "opencode"));
  // A harness put on pill-router is offered nothing it blocks, even where pill-router names Codex Security for it.
  const onRouter = () => ({ mode: "pill_router", explicit: true });
  const runs = (name) => M.couldRun(model(name), [CS], [], onRouter, PR);
  assert.deepEqual(runs("gemini-4-neon"), []);
  assert.deepEqual(runs("house-large"), []);
});

// Codex Security on Codex's sign-in, and Codex Security on an OpenAI-wire API provider that serves every maker's.
const codexIn = signIn("codex", "codex", ["gpt-6-sol"]);
const mixed = api("mixed", "openai_compatible", ["codex", CS, "opencode"], ["gpt-6-sol", "gpt-6-luna", "gemini-4-neon", "claude-opus-5-5", "gpt-oss-120b", ["house-large", "google/gemini-3.1-pro"], ["house-small", "openai/gpt-6-luna"]]);
const googleApi = api("vertex", "openai_compatible", [CS], ["gpt-6-sol"], { api: { base_url: "https://aiplatform.googleapis.com/v1" } });
const agIn = signIn("google-antigravity", "google-antigravity", ["gemini-signed-in", "gpt-6-agy"]);
const accounts = [codexIn, mixed, googleApi, agIn];
const added = ["codex", CS, "opencode", "antigravity"];
const route = (routing) => (h) => H.effectiveAuth(h, accounts, { harnesses: routing });
const MODELS = [
  "gpt-6-sol",
  "gpt-6-luna",
  "gemini-4-neon",
  "claude-opus-5-5",
  "gpt-oss-120b",
  "house-large",
  "house-small",
  "gemini-signed-in",
  "gpt-6-agy",
].map((n) => model(n));
// Named for Codex Security by a member: the name never lifts the rule.
const namedGemini = model("gemini-4-hydrogen", [CS]);
const providerGemini = model("house-xl", [], ["google/gemini-4-neon"]);
const ALL = [...MODELS, namedGemini, providerGemini];
const ON_API = { [CS]: { mode: "api", provider: "mixed" }, codex: { mode: "api", provider: "mixed" }, opencode: { mode: "api", provider: "mixed" } };
const under = (routing, harness) =>
  M.pickerRows(ALL, added, accounts, route(routing))
    .filter((r) => r.harness === harness)
    .map((r) => r.model.name)
    .sort();

test("the picker never lists a blocked model under Codex Security, by any name it goes by", () => {
  assert.deepEqual(under(ON_API, CS), ["gpt-6-luna", "gpt-6-sol", "gpt-oss-120b", "house-small"]);
  // Codex is as it was: held to its family alone.
  assert.ok(under(ON_API, "codex").includes("house-large") === false && under(ON_API, "codex").includes("gpt-6-sol"));
  assert.ok(under(ON_API, "opencode").includes("gemini-4-neon"), "OpenCode still runs Gemini");
  for (const name of ["gemini-4-neon", "claude-opus-5-5", "house-large", "gemini-signed-in", "gpt-6-agy", "gemini-4-hydrogen", "house-xl"]) {
    assert.ok(!M.couldRun(ALL.find((m) => m.name === name), added, accounts, route(ON_API)).includes(CS), name);
  }
  // On Codex's sign-in: its plan's models, never Antigravity's sign-in's, whatever they are called.
  assert.deepEqual(under({}, CS), under({}, "codex").filter((n) => !F.blockedForCodexSecurity(n)));
  assert.ok(!under({}, CS).includes("gpt-6-agy"), "served by an Antigravity sign-in alone");
  assert.ok(!under({}, CS).includes("gemini-signed-in"));
  assert.ok(under({}, "antigravity").includes("gemini-signed-in"), "Antigravity keeps its own");
});

test("the @ list agrees with the picker: no blocked model is ever tagged under Codex Security", () => {
  const harnesses = added.map((name) => ({ name, state: "added" }));
  const tags = T.modelCandidates(ALL, harnesses, accounts, route(ON_API))
    .filter((c) => c.harness === CS)
    .map((c) => c.mention.model)
    .sort();
  assert.deepEqual(tags, under(ON_API, CS));
});

const str = (v) => (typeof v === "string" ? v : "");

test("never put on an Antigravity or Google account: such an API provider is not offered, and one chosen runs nothing", () => {
  assert.ok(H.isAntigravityAccount(googleApi) && H.isAntigravityAccount(agIn));
  for (const a of [
    { provider: "google" },
    { provider: "gemini" },
    { provider: "Google Antigravity" },
    { name: "pill-router:antigravity" },
    { format: "gemini" },
    { address: "https://generativelanguage.googleapis.com" },
    { kind: "key", api: { wire: "gemini" } },
    // Read as the hub's account_blocked_for_codex_security reads them (Review 1 m2).
    { provider: "my-gemini-proxy" },
    { address: "https://generativelanguage.example/v1" },
    { kind: "key", leased: true },
  ]) assert.ok(H.isAntigravityAccount(a), JSON.stringify(a));
  for (const a of [codexIn, mixed, { provider: "openai", address: "https://api.openai.com" }]) assert.ok(!H.isAntigravityAccount(a), str(a.name));
  assert.deepEqual(H.apiProvidersFor(CS, accounts).map((a) => a.name), ["mixed"]);
  assert.deepEqual(H.apiProvidersFor("codex", accounts).map((a) => a.name), ["mixed", "vertex"], "Codex is as it was");
  // Chosen for it anyway (an older route): no provider, so nothing runs, never a fallback.
  const auth = H.effectiveAuth(CS, accounts, { harnesses: { [CS]: { mode: "api", provider: "vertex" } } });
  assert.equal(auth.mode, "api");
  assert.equal(auth.provider, null);
  assert.deepEqual(M.couldRun(model("gpt-6-sol"), [CS], accounts, () => auth), []);
});

test("Dictation, Memory and Naming never run on Codex Security: system jobs go to a harness that runs them bare", () => {
  for (const h of ["claude-code", "Codex", "opencode", "pi", "antigravity"]) assert.ok(H.runsBare(h), h);
  for (const h of [CS, "Codex Security", "codex_security", "muse", "cursor"]) assert.ok(!H.runsBare(h), h);
  const csOnly = model("gpt-6-sec", [CS]);
  const csAccounts = [signIn("codex", "codex", ["gpt-6-sec"])];
  const auth = (h) => H.effectiveAuth(h, csAccounts, {});
  assert.deepEqual(M.couldRun(csOnly, [CS, "codex"], csAccounts, auth), [CS], "a thread may run it");
  assert.deepEqual(M.cleanupModels([csOnly], [CS, "codex"], csAccounts, auth), [], "Dictation may not");
  assert.deepEqual(
    M.cleanupModels([model("gpt-6-sol")], [CS, "codex"], csAccounts, auth).map((m) => m.name),
    ["gpt-6-sol"],
  );
  // The hub's own word on it.
  assert.match(API_RS, /matches!\(harness_id\(harness\)\.as_str\(\), "claude-code" \| "codex" \| "opencode" \| "pi" \| "antigravity" \| "mock"\)/);
});

test("Pill Pal wears the owner's Crown Halo for Codex Security (Variant A, solid teal), never Codex's", () => {
  for (const n of ["codex-security", "codex_security", "codexsecurity", "Codex Security", "codex-security@0.13.0", "CODEX-SECURITY"]) assert.equal(I.harnessMark(n), CS, n);
  for (const n of ["codex", "Codex", "codex-cu", "openai", "gpt-6.1-terra"]) assert.equal(I.harnessMark(n), "codex", n);
  const icon = I.ICONS[CS];
  assert.equal(icon.name, "Codex Security");
  assert.deepEqual(icon.viewBox, [-45, -52, 701, 781]);
  assert.deepEqual(icon.halo, { dark: "#14B8A6", light: "#0D9488" });
  assert.equal(I.haloHex("codex_security", "dark"), "#14B8A6");
  assert.equal(I.haloHex("Codex Security", "light"), "#0D9488");
  assert.deepEqual(icon.layers[0].grad.stops, [[0, "#14B8A6"], [0.5, "#0D9488"], [1, "#0F5E59"]]);
  // OpenAI's knot, the same path as Codex's, in white on the shield in both themes.
  assert.equal(icon.layers[1].d, I.ICONS.codex.layers[0].d);
  assert.equal(icon.layers[1].fill, "#F5F7FA");
  assert.equal(icon.layers[1].rule, "evenodd");
});

// Step 4 (Review 1 fix round).
const P = await load("thread/pickRows");

test("P2-1: signing out of a sign-in Codex and Codex Security share names the account and says both lose it", () => {
  assert.deepEqual(H.harnessesSharing("codex"), ["codex", CS]);
  assert.deepEqual(H.harnessesSharing("claude"), ["claude-code"]);
  for (const label of ["ChatGPT", "Codex Security", "OpenAI"]) {
    const w = H.signOutWords(label, "codex", 0);
    assert.equal(w.title, "Sign out of OpenAI?", label);
    assert.equal(w.lead, "ChatGPT and Codex Security both use this sign-in. Signing out removes it and its models from both.", label);
  }
  assert.equal(H.signOutWords("ChatGPT", "codex", 1).lead, "ChatGPT and Codex Security both use this sign-in. Signing out removes it and its models from both. 1 banked reset goes with it.");
  assert.match(H.signOutWords("Codex Security", "codex", 3).lead, / 3 banked resets go with it\.$/);
  assert.equal(H.signOutWords("Codex Security", "codex", 0).name, "Sign out of OpenAI", "the button says what the confirm asks");
  // A sign-in one harness has alone reads as before.
  assert.deepEqual(H.signOutWords("Claude", "claude", 0), { title: "Sign out of Claude?", lead: H.signOutLead(0), name: "Sign out of Claude" });
  assert.deepEqual(H.signOutWords("Muse", "muse", 2), { title: "Sign out of Muse?", lead: H.signOutLead(2), name: "Sign out of Muse" });
  for (const n of [0, 1, 3]) assert.ok(!/[·—–]/.test(H.signOutWords("ChatGPT", "codex", n).lead));
});

test("P2-2: a custom API provider at the workspace's pill-router is held to pill-router's rule under Codex Security", () => {
  const router = { url: "http://127.0.0.1:8317", enabled: true, models: { "gpt-6-sol": routed("gpt-6-sol", ["openai_responses"]), "gpt-oss-120b": routed("gpt-oss-120b", ["openai_responses"]), "gpt-house": routed("gpt-house", ["openai_responses", "antigravity_grant"]) } };
  const mine = api("my-router", "openai_compatible", [CS, "opencode"], ["gpt-6-sol", "gpt-oss-120b", "glm-5", ["house-large", "gpt-house"], "gpt-6-luna"], { api: { base_url: "http://localhost:8317/v1" } });
  const rows = [mine];
  const auth = (h) => H.effectiveAuth(h, rows, { harnesses: { [CS]: { mode: "api", provider: "my-router" }, opencode: { mode: "api", provider: "my-router" } } });
  const runs = (name, pr = router) => M.couldRun(model(name), [CS, "opencode"], rows, auth, pr);
  assert.ok(M.pointsAtPillRouter(mine, router), "localhost and 127.0.0.1 on one port are one place");
  assert.deepEqual(runs("gpt-6-sol"), [CS, "opencode"]);
  assert.deepEqual(runs("gpt-oss-120b"), ["opencode"], "open weights pill-router serves: never Codex Security's");
  assert.deepEqual(runs("house-large"), ["opencode"], "served as an id pill-router leases from Antigravity");
  assert.deepEqual(runs("glm-5"), ["opencode"], "not listed by pill-router: OpenAI's family alone");
  assert.deepEqual(runs("gpt-6-luna"), ["opencode"], "not listed by pill-router: fails closed though OpenAI's own (CS-4 Layer 3)");
  // The same provider elsewhere, or no pill-router connected: an ordinary OpenAI-wire provider, as before.
  for (const other of [null, { ...router, url: "http://127.0.0.1:9999" }, { ...router, url: "https://router.example.com" }]) {
    assert.ok(!M.pointsAtPillRouter(mine, other), JSON.stringify(other?.url ?? null));
    assert.deepEqual(runs("gpt-oss-120b", other), [CS, "opencode"]);
  }
  assert.ok(M.pointsAtPillRouter({ address: "https://router.example.com/api" }, { url: "https://router.example.com" }), "the scheme's own port");
  assert.ok(!M.pointsAtPillRouter({ api: { base_url: "not a url" } }, router));
});

test("M2 and M6(a): the hub's answer never puts Codex Security on an Antigravity or Google provider, and nothing runs", () => {
  const hub = { [CS]: { mode: "api", provider: "vertex" }, codex: { mode: "api", provider: "vertex" } };
  const auth = H.authFromHub(CS, accounts, { harnesses: { [CS]: { mode: "api", provider: "vertex" } } }, hub);
  assert.equal(auth.mode, "api");
  assert.equal(auth.provider, null, "as effectiveAuth has it");
  assert.equal(auth.name, "vertex", "named as the hub has it");
  assert.equal(H.authFromHub("codex", accounts, {}, hub).provider?.name, "vertex", "Codex is as it was");
  assert.deepEqual(M.couldRun(model("gpt-6-sol"), [CS], accounts, () => auth), []);
  assert.deepEqual(M.couldRun(model("gpt-6-sol"), [CS], accounts, (h) => H.authOf(h, accounts, {}, hub)), []);
});

test("M6(b): a model with an allowed name, named for Codex Security but served by Antigravity accounts alone, runs nowhere there", () => {
  const house = { ...model("house-1", [CS]), accounts: ["google-antigravity"] };
  const rows = [signIn("codex", "codex", ["gpt-6-sol"]), signIn("google-antigravity", "google-antigravity", ["house-1"])];
  assert.ok(!F.blockedForCodexSecurity("house-1"), "nothing in its name");
  assert.deepEqual(M.couldRun(house, [CS], rows, (h) => H.effectiveAuth(h, rows, {})), []);
});

test("M6(c): a picker for a system job offers only harnesses that run it bare (rowsFor's harness filter)", () => {
  const base = [CS, "codex", "muse", "opencode"].flatMap((harness) => ["gpt-6-sol", "gpt-6-luna"].map((m) => ({ harness, harnessName: harness, model: m, name: m })));
  const models = [model("gpt-6-sol"), model("gpt-6-luna")];
  const all = P.rowsFor(base, models, () => true);
  assert.equal(all.length, base.length, "no harness filter: every row");
  const bare = P.rowsFor(base, models, () => true, H.runsBare);
  assert.deepEqual([...new Set(bare.map((r) => r.harness))], ["codex", "opencode"]);
  assert.deepEqual(P.rowsFor(base, models, (m) => m.name === "gpt-6-sol", H.runsBare).map((r) => `${r.harness}/${r.model}`), ["codex/gpt-6-sol", "opencode/gpt-6-sol"]);
});

test("M1 and M4: provider sheets never scope Codex Security to a Google provider; its Models list hides a blocked model", () => {
  const scope = [CS, "codex", "opencode"];
  assert.deepEqual(H.scopedHarnesses(googleApi, scope), ["codex", "opencode"]);
  assert.deepEqual(H.scopedHarnesses({ name: "Antigravity proxy", api: { wire: "openai_compatible", base_url: "https://proxy.example.com" } }, scope), ["codex", "opencode"], "by its name too");
  assert.deepEqual(H.scopedHarnesses(mixed, scope), scope);
  const none = { mode: "none" };
  for (const name of ["gemini-4-neon", "agy:gpt-6-sol", "claude-opus-5-5"]) {
    assert.ok(M.hiddenFromHarness(CS, model(name), [], none), name);
    assert.ok(M.hiddenFromHarness("Codex Security", model(name), [], none), name);
    assert.ok(!M.hiddenFromHarness("opencode", model(name), [], none), name);
  }
  assert.ok(!M.hiddenFromHarness(CS, model("gpt-6-sol"), [], none));
});

// Step 4b (Review 2 fix round).

test("P2-B: the shared sign-out words name both harnesses only where the workspace has added both", () => {
  // Only Codex added: Codex Security shares nothing yet, so Codex's own words.
  assert.deepEqual(H.signOutWords("ChatGPT", "codex", 0, ["codex", "claude-code"]), { title: "Sign out of ChatGPT?", lead: H.signOutLead(0), name: "Sign out of ChatGPT" });
  assert.deepEqual(H.signOutWords("ChatGPT", "codex", 2, ["ChatGPT"]), { title: "Sign out of ChatGPT?", lead: H.signOutLead(2), name: "Sign out of ChatGPT" });
  // Both added (by any name they go by): the account's name, and both lose it.
  for (const added of [["codex", CS], ["Codex", "Codex Security", "opencode"], ["codex@0.97", "codex_security"]]) {
    const w = H.signOutWords("ChatGPT", "codex", 1, added);
    assert.equal(w.title, "Sign out of OpenAI?", JSON.stringify(added));
    assert.equal(w.name, "Sign out of OpenAI", JSON.stringify(added));
    assert.equal(w.lead, "ChatGPT and Codex Security both use this sign-in. Signing out removes it and its models from both. 1 banked reset goes with it.", JSON.stringify(added));
  }
  // None of them added yet (the account's own page): as any single sign-in.
  assert.equal(H.signOutWords("OpenAI", "codex", 0, []).title, "Sign out of OpenAI?");
  assert.equal(H.signOutWords("OpenAI", "codex", 0, []).lead, H.signOutLead(0));
});

test("P2-A: through a custom provider at pill-router, an alias pill-router keeps for a blocked model is blocked too", () => {
  const router = {
    url: "http://127.0.0.1:8317",
    enabled: true,
    models: {
      "gemini-4-neon": routed("gemini-4-neon", ["openai_responses", "antigravity_grant"], [], ["gpt-best"]),
      "gpt-oss-120b": routed("gpt-oss-120b", ["openai_responses"], [], ["gpt-fast"]),
      "gpt-6-sol": routed("gpt-6-sol", ["openai_responses"], [], ["gpt-house-sol"]),
    },
  };
  // The provider lists the aliases as its models, by their own names or served as another id.
  const mine = api("my-router", "openai_compatible", [CS, "opencode"], ["gpt-best", "gpt-fast", ["router-default", "GPT-Best"], "gpt-house-sol"], { api: { base_url: "http://127.0.0.1:8317/v1" } });
  const rows = [mine];
  const auth = (h) => H.effectiveAuth(h, rows, { harnesses: { [CS]: { mode: "api", provider: "my-router" }, opencode: { mode: "api", provider: "my-router" } } });
  const runs = (m) => M.couldRun(typeof m === "string" ? model(m) : m, [CS, "opencode"], rows, auth, router);
  assert.ok(!F.blockedForCodexSecurity("gpt-best") && !F.blockedForCodexSecurity("gpt-fast"), "nothing in either name");
  assert.deepEqual(runs("gpt-best"), ["opencode"], "an alias of the Antigravity-leased gemini-4-neon");
  assert.deepEqual(runs("gpt-fast"), ["opencode"], "an alias of open weights pill-router serves");
  assert.deepEqual(runs("router-default"), ["opencode"], "served as an alias, matched case aside");
  assert.deepEqual(runs("gpt-house-sol"), [CS, "opencode"], "an alias of OpenAI's own stays Codex Security's");
  // An id the provider's catalog lists it as counts too.
  const listed = { ...mine, models: { "house-pick": "" }, catalog: { models: { "house-pick": { id: "gpt-best" } } } };
  const rows2 = [listed];
  const auth2 = (h) => H.effectiveAuth(h, rows2, { harnesses: { [CS]: { mode: "api", provider: "my-router" }, opencode: { mode: "api", provider: "my-router" } } });
  assert.deepEqual(M.couldRun(model("house-pick"), [CS, "opencode"], rows2, auth2, router), ["opencode"]);
});

test("N2: Codex Security's Models list hides a model blocked by the id an account serves it as, saved setting or not", () => {
  const houseLarge = model("house-large");
  const csAuth = H.effectiveAuth(CS, accounts, { harnesses: ON_API });
  assert.ok(!F.blockedForCodexSecurity("house-large"), "nothing in its name");
  assert.ok(M.hiddenFromHarness(CS, houseLarge, accounts, csAuth), "served as google/gemini-3.1-pro");
  assert.ok(!M.hiddenFromHarness("opencode", houseLarge, accounts, H.effectiveAuth("opencode", accounts, { harnesses: ON_API })));
  assert.ok(!M.hiddenFromHarness(CS, model("house-small"), accounts, csAuth), "served as openai/gpt-6-luna");
  assert.ok(!M.hiddenFromHarness(CS, model("gpt-6-sol"), accounts, csAuth));
});

// Pre-CS-5 (CS-4 Layer 3 and Minor residuals).

test("Layer 3 fails closed at pill-router as the hub's pill_router_provider_refusal: off, unlisted, switched off or not served", () => {
  const router = {
    url: "http://127.0.0.1:8317",
    enabled: true,
    models: {
      "gpt-6-sol": routed("gpt-6-sol", ["openai_responses"], [], ["gpt-house-sol"]),
      "gpt-6-luna": routed("gpt-6-luna", ["openai_chat"]),
      "gpt-6-terra": { ...routed("gpt-6-terra", ["openai_responses"]), enabled: false },
      "gemini-4-neon": routed("gemini-4-neon", ["openai_responses", "antigravity_grant"], [], ["gpt-best"]),
    },
  };
  const mine = api("my-router", "openai_compatible", [CS, "opencode"], ["gpt-6-sol", "gpt-house-sol", "gpt-6-luna", "gpt-6-terra", "gpt-6-mars", "GPT-6-SOL", ["my-sol", "gpt-6-sol"], ["my-best", "GPT-BEST"]], { api: { base_url: "http://localhost:8317/v1" } });
  const rows = [mine];
  const auth = (h) => H.effectiveAuth(h, rows, { harnesses: { [CS]: { mode: "api", provider: "my-router" }, opencode: { mode: "api", provider: "my-router" } } });
  const runs = (name, pr = router) => M.couldRun(model(name), [CS, "opencode"], rows, auth, pr).includes(CS);
  assert.ok(runs("gpt-6-sol"), "listed, on, over Responses, OpenAI's own");
  assert.ok(runs("gpt-house-sol"), "an alias pill-router lists exactly for an allowed model");
  assert.ok(!runs("gpt-6-mars"), "an id pill-router does not list");
  assert.ok(!runs("GPT-6-SOL"), "listed in another case only: pill-router resolves ids exactly");
  assert.ok(!runs("gpt-6-luna"), "listed, but not over the Responses API");
  assert.ok(!runs("gpt-6-terra"), "listed, but switched off on pill-router");
  assert.ok(!runs("my-best"), "sent as an alias of a leased Gemini, in any case");
  // Sent as an id pill-router lists, yet its own name is not listed there: every id it may be sent as must be.
  assert.ok(!runs("my-sol"), "its own name is not one pill-router lists");
  // pill-router switched off, or with nothing listed: nothing runs on a provider pointing at it.
  assert.ok(!runs("gpt-6-sol", { ...router, enabled: false }), "pill-router switched off");
  assert.ok(!runs("gpt-6-sol", { ...router, models: {} }), "pill-router lists nothing");
  // OpenCode on the same provider is as it was.
  assert.ok(M.couldRun(model("gpt-6-mars"), [CS, "opencode"], rows, auth, router).includes("opencode"));
});

test("an OpenAI sign-in's own page speaks for Codex Security where the workspace added it but not Codex", () => {
  const openai = signIn("codex", "codex", ["gpt-6-sol"]);
  assert.equal(H.accountPageHarness(openai, [CS, "claude-code"]), CS);
  assert.equal(H.accountPageHarness(openai, ["Codex Security"]), CS, "by any name it goes by");
  assert.equal(H.accountPageHarness(openai, ["codex", CS]), "codex", "both added: Codex's own, as before");
  assert.equal(H.accountPageHarness(openai, ["codex"]), "codex");
  assert.equal(H.accountPageHarness(openai, []), "codex", "neither added: the sign-in's own harness");
  assert.equal(H.accountPageHarness(signIn("claude", "claude", []), [CS]), "claude-code", "a sign-in no other harness shares");
  assert.equal(H.accountPageHarness({ name: "x", kind: "sign_in", provider: "nobody" }, [CS]), null);
  // The page passes it the harnesses added, never Codex's own where Codex is not.
  const src = asEnglish(readFileSync(resolve(here, "../src/settings/Harnesses.tsx"), "utf8"));
  const page = src.slice(src.indexOf("export function AccountPage("), src.indexOf("const [arrivingOf"));
  assert.match(page, /accountPageHarness\(a\(\)!, added\(\)\)/);
  assert.doesNotMatch(page, /harnessOfAccount\(/);
});

test("the OpenAI preset the app falls back on serves Codex Security, as the hub's does", async () => {
  const A = await load("settings/authModel");
  const openai = A.API_PRESETS.find((p) => p.preset === "openai");
  assert.deepEqual(openai.harnesses, ["codex", "opencode", "codex-security", "pi"]);
});

// ------------------------------------------------------------------ CS-5 Visual QA: its name, its words, its mark

// `markOf` and `codexSecurityMark` (ui.tsx), `harnessItems` (Settings.tsx) and `modelsIndex` (Harnesses.tsx) sit in
// `.tsx` modules the unit loader can't import: their few lines are taken out of the source and compiled alone, with
// what they read (`str`, `ICONS`, the harness and provider lists) handed in as `head` code or `scope` values.
const SRC = resolve(here, "../src");
const tsc = (await import("typescript")).default;
const pure = (rel, from, to, names, head = "", scope = {}) => {
  const src = asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
  const a = src.indexOf(from);
  const b = src.indexOf("\n}\n", src.indexOf(to, a)) + 3;
  assert.ok(a >= 0 && b > a, `${names} found in ${rel}`);
  const js = tsc.transpileModule(src.slice(a, b), { compilerOptions: { target: tsc.ScriptTarget.ES2022 } }).outputText.replace(/^export /gm, "");
  return new Function(...Object.keys(scope), `${head}\n${js}\nreturn { ${names} };`)(...Object.values(scope));
};
const { markOf } = pure("ui.tsx", "export function markOf", "export function markOf", "markOf");
const { harnessItems } = pure(
  "settings/Settings.tsx",
  "const HARNESS_WORDS",
  "export function harnessItems",
  "harnessItems",
  'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));',
  { harnessId: H.harnessId },
);

test("CS-5: every name Codex Security goes by wears its own mark, never Codex's, and Codex keeps its own", () => {
  for (const n of ["codex-security", "codex_security", "Codex Security", "codex-security@0.13.0", "codexsecurity", "CODEX-SECURITY"]) assert.equal(markOf(n), CS, n);
  for (const n of ["codex", "Codex", "ChatGPT", "chatgpt", "codex@0.42.0", "codex-cu"]) assert.equal(markOf(n), "pg-codex", n);
  assert.equal(markOf("claude-code"), "pg-claude");
  assert.equal(markOf(""), null);
});

test("CS-5: Settings → Harnesses names Codex Security and says what it is, listed right after Codex", () => {
  const [item] = harnessItems([{ name: CS, state: "available" }]);
  assert.equal(item.name, CS);
  assert.equal(item.label, "Codex Security");
  assert.ok(item.desc.length > 0, "a description");
  assert.notEqual(item.desc, harnessItems([{ name: "codex" }])[0].desc, "its own words, not Codex's");
  for (const n of ["codex_security", "Codex Security"]) assert.equal(harnessItems([{ name: n }])[0].label, "Codex Security", n);
  // Not yet added: listed all the same, once, after Codex.
  const listed = harnessItems([]).map((i) => i.label);
  assert.equal(listed.filter((l) => l === "Codex Security").length, 1);
  assert.equal(listed.indexOf("Codex Security"), listed.indexOf("ChatGPT") + 1);
  assert.equal(harnessItems([{ name: "codex-security" }]).filter((i) => i.label === "Codex Security").length, 1, "never twice once added");
});

const { codexSecurityMark } = pure("ui.tsx", "let shieldSeq", "export function codexSecurityMark", "codexSecurityMark", "", { ICONS: I.ICONS });
const { modelsIndex } = pure("settings/Harnesses.tsx", "export function modelsIndex", "export function modelsIndex", "modelsIndex", "", {
  harnessLabels: () => [],
  providerNamesRead: () => [],
});

test("a harness goes by its name now, and a row or a machine that still says the one before reads as the same harness", () => {
  for (const [id, label, before] of [["claude-code", "Claude", "Claude Code"], ["codex", "ChatGPT", "Codex"], ["muse", "Muse", "Muse Code"]]) {
    for (const n of [id, label, before]) {
      const items = harnessItems([{ name: n }]);
      assert.equal(items[0].label, label, n);
      assert.equal(items.filter((i) => i.label === label).length, 1, `${n}: listed once`);
      assert.equal(M.harnessLabel(n), label, n);
    }
  }
  const muse = harnessItems([{ name: "muse" }])[0];
  assert.equal(muse.desc, "Meta's coding agent.");
  assert.equal(harnessItems([{ name: "My Harness" }])[0].label, "My Harness", "one a member added keeps its own");
  assert.equal(markOf("My ChatGPT helper"), "i-server", "a member's harness is never drawn as another's");
});

test("CS-5: <Pg> draws the owner's Variant A shield from Pill Pal's own data, each with its own gradient id", () => {
  const icon = I.ICONS[CS];
  // Its shape: a teal shield (a gradient, no fill) round OpenAI's knot (one white fill, even-odd).
  assert.equal(icon.layers.length, 2);
  assert.equal(icon.layers[0].d, I.CODEX_SECURITY_SHIELD_D);
  assert.ok(icon.layers[0].grad && icon.layers[0].fill === undefined, "the shield is its gradient");
  assert.equal(icon.layers[1].d, I.OPENAI_D);
  assert.equal(typeof icon.layers[1].fill, "string", "the knot is one colour in either theme");
  assert.equal(icon.layers[1].rule, "evenodd");

  // What the mark draws is Pill Pal's, read not copied: the very gradient, the frame, both paths, the knot's fill.
  const m = codexSecurityMark();
  assert.equal(m.viewBox, icon.viewBox.join(" "));
  assert.equal(m.shield.grad, icon.layers[0].grad);
  assert.deepEqual(m.shield, { d: icon.layers[0].d, grad: icon.layers[0].grad });
  assert.deepEqual(m.knot, { d: icon.layers[1].d, fill: icon.layers[1].fill, rule: icon.layers[1].rule });

  // A new id per drawing, never a fixed one two marks on a page would share.
  const ids = [m, codexSecurityMark(), codexSecurityMark()].map((x) => x.id);
  for (const id of ids) assert.match(id, /^pg-cs-\d+$/);
  assert.equal(new Set(ids).size, ids.length, "each drawing its own gradient id");

  // And <Pg> draws it, for Codex Security.
  const ui = asEnglish(readFileSync(resolve(SRC, "ui.tsx"), "utf8"));
  assert.match(ui, /id\(\) === "codex-security" \? \(\s*<CodexSecurityMark \/>/, "Pg draws it for Codex Security");
  assert.match(ui, /=\s*codexSecurityMark\(\)/, "CodexSecurityMark draws from codexSecurityMark()");
});

test("CS-5: Settings search finds the Harnesses page by `codex security`", () => {
  const row = modelsIndex().find((r) => r.name === "Harnesses");
  assert.ok(row, "the Harnesses page is in the index");
  assert.deepEqual(row.path, []);
  assert.match(row.words, /\bcodex security\b/);
});
