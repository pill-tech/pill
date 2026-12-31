// Adding an API provider for a harness, with no page and no hub: which providers and formats each harness is offered, by
// what it speaks and whose models it runs; the name one is given; what a refusal says, and on which field; what a
// custom provider is called; and, in the Add models sheet, a provider's models held to what the harness runs, a model
// found at models.dev or named by its ID, and what applying them sends.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const [P, A, H, M, S] = await loadMany(["settings/addProvider", "settings/authModel", "settings/harnessAuth", "thread/modelHarnesses", "settings/addModels"]);
const source = (path) => asEnglish(readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8"));
const preset = (id) => A.API_PRESETS.find((p) => p.preset === id);

test("each harness is offered the providers it can run on, whatever a preset's own list says", () => {
  // As an older hub sends them: Pi in none.
  const older = A.API_PRESETS.map((p) => ({ ...p, harnesses: p.harnesses.filter((h) => h !== "pi") }));
  const offered = (h) => P.presetsFor(older, h).map((p) => p.preset);
  const all = ["anthropic", "openai", "openrouter", "opencode", "meta", "custom"];
  assert.deepEqual(offered("pi"), all);
  assert.deepEqual(offered("opencode"), all);
  assert.deepEqual(offered("claude-code"), ["anthropic", "openrouter", "opencode", "custom"]);
  assert.deepEqual(offered("codex"), ["openai", "openrouter", "opencode", "custom"]);
  assert.deepEqual(offered("muse"), ["openai", "openrouter", "opencode", "meta", "custom"]);
  assert.deepEqual(P.presetsFor(older).map((p) => p.preset), all, "added for none in particular");
});

test("a format is offered only where the harness speaks it: Pi is never offered Gemini's", () => {
  assert.deepEqual(P.wiresOf(preset("custom"), "pi"), ["openai_compatible", "anthropic"]);
  assert.deepEqual(P.wiresOf(preset("custom"), "claude-code"), ["anthropic"]);
  assert.deepEqual(P.wiresOf(preset("custom"), "antigravity"), ["openai_compatible", "gemini"]);
  assert.deepEqual(P.wiresOf(preset("openrouter"), "codex"), ["openai_compatible"]);
  assert.deepEqual(P.wiresOf(preset("custom"), "muse"), ["openai_compatible"], "nor Muse Code Anthropic's");
  assert.deepEqual(P.wiresOf(preset("custom")), ["openai_compatible", "anthropic", "gemini"]);
  assert.deepEqual(["openai_compatible", "anthropic", "gemini"].map(P.wirePath), ["/v1/responses", "/v1/messages", "/v1beta/models"]);
});

test("OpenCode is offered every provider, format and first model Pi is, and is as open to be a provider's default", () => {
  for (const p of A.API_PRESETS) {
    const of = (h) => [p.harnesses.includes(h), P.wiresOf(p, h), P.wiresOf(p, h).map((w) => P.startsWith(p, w, h))];
    assert.deepEqual(of("opencode"), of("pi"), p.preset);
  }
  assert.ok(["opencode", "pi"].every((h) => A.SCOPE_HARNESSES.includes(h) && H.isMultiSource(h)));
});

test("a preset starts with its own few models, less another maker's", () => {
  assert.deepEqual(P.startsWith(preset("openrouter"), "openai_compatible", "pi"), ["openai/gpt-6-sol"]);
  assert.deepEqual(P.startsWith(preset("openrouter"), "openai_compatible", "muse"), ["openai/gpt-6-sol"], "Muse Code runs any maker's there");
  assert.deepEqual(P.startsWith(preset("openrouter"), "openai_compatible", "antigravity"), []);
  assert.deepEqual(P.startsWith(preset("custom"), "anthropic", "pi"), []);
});

test("a name taken is numbered, case aside", () => {
  assert.equal(P.freeName("OpenRouter", []), "OpenRouter");
  assert.equal(P.freeName("OpenRouter", [{ name: "openrouter" }, { name: "OpenRouter 2" }]), "OpenRouter 3");
  assert.equal(P.bareAddress("https://openrouter.ai/api/"), "openrouter.ai/api");
  assert.equal(P.hostOf("http://127.0.0.1:8080/v1"), "127.0.0.1:8080");
});

test("a provider that lists no models asks for one, from this hub or an older one, and blames neither key nor address", () => {
  const why = (field, reason, retry_later = false) => A.providerRefusal({ rejected: { why: "key_refused", field, retry_later }, reason });
  const wants = { field: "models", words: A.wantsModel() };
  assert.deepEqual(why("models", "the key was not taken: the address lists no models, and the account names no model to try one request with"), wants);
  assert.deepEqual(why("address", "the key was not taken: the address lists no models, and the account names no model to try one request with"), wants);
  assert.deepEqual(why("address", "the key was not taken: refused"), { field: "address", words: "Nothing answered at that address" });
  assert.deepEqual(why("address", "it did not answer", true), { field: "address", words: "Couldn't reach it. Try again in a moment." });
  assert.equal(why("key", "x").field, "key");
  // Named, and turned down by a provider that answered: said of the model. An address with nothing there is not.
  assert.deepEqual(why("models", "the key was not taken: the address refused the request (404): no such model"), { field: "models", words: A.refusedModel() });
  assert.deepEqual(why("address", "the key was not taken: the address refused the request (404)"), { field: "address", words: "Nothing answered at that address" });
});

test("a model named to check the key goes by the workspace's name for it, and by the ID typed at the provider", () => {
  assert.deepEqual(A.modelsMapOf(["anthropic/claude-opus-5.6"]), { "claude-opus-5-6": "anthropic/claude-opus-5.6" });
  assert.deepEqual(A.modelsMapOf(["llama-4-70b"]), { "llama-4-70b": "" });
  assert.match(source("settings/Auth.tsx"), /models: modelsMapOf\(named \? \[named\] : /);
  // Connected so, Claude Code has it on: its own list knows the name, never a router's.
  const p = { ...provider("Lab", []), models: { "claude-opus-5-6": "anthropic/claude-opus-5.6" }, catalog: { models: { "claude-opus-5-6": { id: "anthropic/claude-opus-5.6", source: "custom", enabled: true } }, discovery: null } };
  const own = [{ name: "claude-opus-5-6", names: { harnesses: [] }, from_harness: "claude-code" }];
  const rows = S.harnessEntries({ harness: "claude-code", auths: on(p), models: own, accounts: [p], pillRouter: null, routing: null });
  assert.deepEqual(rows.map((e) => [e.model, e.on]), [["claude-opus-5-6", true]]);
});

test("a name longer than a label may be is cut to one, never refused", () => {
  assert.equal(A.labelFrom("  Acme  "), "Acme");
  assert.equal(A.labelFrom("a".repeat(81)).length, 80);
  assert.equal([...A.labelFrom("🟠".repeat(90))].length, 80, "by characters, as the hub counts");
  assert.equal(A.labelFrom(`${"a".repeat(79)} b`), "a".repeat(79));
});

test("another address or format is asked for its own list first; a refusal keeps the form's buttons in sight", () => {
  const auth = source("settings/Auth.tsx");
  assert.match(auth, /const elsewhere = \(\) => \(setAsked\(false\), setModel\(""\), setErr\(null\)\);/);
  assert.match(auth, /setAddress\(v\), elsewhere\(\)/);
  assert.match(auth, /setHarnesses\(\(hs\) => hs\.filter\(\(h\) => speaks\(h, w\)\)\);\s*elsewhere\(\);/);
  assert.match(auth, /querySelector\("\.stfa"\)\?\.scrollIntoView\(\{ block: "nearest" \}\)/);
  const rotate = auth.slice(auth.indexOf("function RotateKeySheet"), auth.indexOf("// ---", auth.indexOf("function RotateKeySheet")));
  assert.match(rotate, /Add one under Models first\./, "Change key has no field to name one in");
});

test("a harness that did not switch is told apart from one moved since, by hand", () => {
  const api = (name) => ({ mode: "api", provider: { name }, name, explicit: true });
  const src = (providers, more = {}) => ({ account: false, pill_router: false, providers, ...more });
  assert.equal(H.waysKey(api("Lab"), undefined), H.waysKey(api("Lab"), undefined));
  assert.notEqual(H.waysKey(api("Lab"), undefined), H.waysKey(api("Acme"), undefined));
  assert.notEqual(H.waysKey({ mode: "none" }, undefined), H.waysKey({ mode: "account" }, undefined));
  assert.notEqual(H.waysKey(api("Lab"), src(["Lab"])), H.waysKey(api("Lab"), src(["Lab", "Acme"])));
});

test("a custom provider goes by its own name, with no label or an older hub's", () => {
  const custom = (label, name = "Acme") => ({ name, kind: "key", api: { preset: "custom", wire: "anthropic", label } });
  for (const label of [undefined, "", "Custom provider"]) assert.equal(H.providerLabel(custom(label)), "Acme", String(label));
  assert.equal(H.providerLabel(custom("Work router")), "Work router");
  assert.equal(H.providerLabel({ name: "x", kind: "key", api: { preset: "openrouter", label: "Custom provider" } }), "Custom provider", "a preset's label is what was typed");
  const two = [custom("Custom provider", "One"), custom("Custom provider", "Two")];
  assert.deepEqual([...H.providerNames(two).values()], ["One", "Two"], "never two rows alike");
  assert.equal(M.providerWords(two[0]), "One");
});

test("a custom provider says where it is and what it speaks; a preset's name says both", () => {
  const at = (preset, address) => ({ name: "x", kind: "key", address, api: { preset, wire: "openai_compatible" } });
  assert.deepEqual(P.customWhere(at("custom", "https://api.acme.dev:8443/v1")), ["api.acme.dev:8443", "OpenAI Responses"]);
  assert.deepEqual(P.customWhere(at("openrouter", "https://openrouter.ai/api")), []);
  assert.deepEqual(P.customWhere({ name: "claude", kind: "sign_in" }), []);
});

test("Pi may be the default for a provider, and Codex Security never for Google's", () => {
  assert.ok(A.SCOPE_HARNESSES.includes("pi"));
  for (const p of ["anthropic", "openai", "openrouter", "opencode", "meta"]) assert.ok(preset(p).harnesses.includes("pi"), p);
  assert.deepEqual(H.scopedHarnesses({ name: "g", provider: "custom", api: { wire: "gemini" } }, ["codex-security", "pi"]), ["pi"]);
});

test("the form sends no capabilities, and a harness's alone; the hub's words for its list are kept", () => {
  const auth = source("settings/Auth.tsx");
  const form = auth.slice(auth.indexOf("function ApiProviderSheet"), auth.indexOf("function DefaultFor"));
  assert.doesNotMatch(form, /caps|CapsFields|setTimeout/);
  assert.match(form, /props\.harness \? \[props\.harness\.id\] : harnesses\(\)/);
  assert.doesNotMatch(auth, /None picked: any harness/);
  assert.equal(auth.match(/<DefaultFor /g).length, 2, "added for none in particular, and edited");
});

// ------------------------------------------------------------ the sheet

const listed = (ids, more = {}) => ({ models: Object.fromEntries(ids.map((id) => [id, { id, source: "discovered", enabled: false }])), discovery: { ok: true, found: ids.length, at: 1 }, ...more });
const provider = (name, ids, more) => ({ name, kind: "key", api: { preset: "custom", wire: "openai_compatible", harnesses: [] }, models: {}, catalog: listed(ids, more) });
const on = (p) => [{ mode: "api", provider: p, name: p.name, explicit: true }];
const named = (harness, p, models = []) => S.namedOn({ harness, auths: on(p), models, accounts: [p] });

test("an AI lab's harness is listed only what its own list has: one it refuses fails the whole batch", () => {
  const p = provider("Lab", ["gpt-6-sol", "gpt-6-old", "kimi-k3"]);
  const models = [{ name: "gpt-6-sol", names: { harnesses: [] }, from_harness: "codex" }];
  const entries = (h, rows) => S.harnessEntries({ harness: h, auths: on(p), models: rows, accounts: [p], pillRouter: null, routing: null }).map((e) => e.model);
  assert.deepEqual(entries("codex", models), ["gpt-6-sol"]);
  assert.deepEqual(entries("codex", []), ["gpt-6-old", "gpt-6-sol", "kimi-k3"], "its list not in yet: nothing is bound by it");
  assert.deepEqual(entries("pi", models).length, 3);
  assert.deepEqual(named("codex", p, models), [], "nor is a model named for it");
  assert.equal(named("codex", p).length, 1);
});

test("Muse Code on an API provider is listed, finds and names any maker's model, its own list aside", () => {
  const p = provider("Lab", ["gpt-6-sol", "claude-opus-5-6", "muse-spark-1.3", "for-pi"]);
  const models = [{ name: "muse-spark-1.3", names: { harnesses: [] }, from_harness: "muse" }, { name: "for-pi", names: { harnesses: [{ harness: "pi", name: "for-pi" }] } }];
  const entries = (auths) => S.harnessEntries({ harness: "muse", auths, models, accounts: [p], pillRouter: null, routing: null }).map((e) => e.model);
  assert.deepEqual(entries(on(p)), ["claude-opus-5-6", "gpt-6-sol", "muse-spark-1.3"], "one named for another harness aside");
  const [n] = named("muse", p, models);
  assert.equal(n.source, "api:Lab");
  assert.deepEqual(S.knownEntries([{ id: "gpt-6-luna" }, { id: "claude-sonnet-5-6" }, { id: "gpt-6-sol" }], n, "muse").map((e) => e.model), ["gpt-6-luna", "claude-sonnet-5-6"]);
  assert.equal(S.typedEntry("anthropic/claude-haiku-5.5", n, "Muse Code")?.model, "anthropic/claude-haiku-5.5");
  // Its own account lists Meta's alone, and names none by hand.
  const own = { ...p, name: "Muse", kind: "sign_in", provider: "muse", api: undefined };
  const account = [{ mode: "account", account: own, explicit: true }];
  assert.deepEqual(entries(account), ["muse-spark-1.3"]);
  assert.deepEqual(S.namedOn({ harness: "muse", auths: account, models, accounts: [own] }), []);
});

test("Muse Code on pill-router picks among what it is named for, its API-only models off until ticked", () => {
  const wires = ["openai_responses"];
  const pillRouter = { enabled: true, models: Object.fromEntries([["gpt-sub", ["muse"], ["subscription"]], ["gpt-api", ["muse"], ["api"]], ["glm", ["opencode"], ["subscription"]]].map(([id, harnesses, tier_kinds]) => [id, { id, wires, harnesses, tier_kinds, enabled: true }])) };
  const rows = (harness, routing = null) => S.harnessEntries({ harness, auths: [{ mode: "pill_router", explicit: true }], models: [], accounts: [], pillRouter, routing });
  assert.deepEqual(rows("muse").map((e) => [e.model, e.on, e.origins]), [["gpt-sub", true, ["Subscription"]], ["gpt-api", false, ["API"]]]);
  assert.deepEqual(rows("muse", { harness_models: { muse: { pill_router: { "gpt-api": true } } } }).map((e) => e.on), [true, true]);
  assert.deepEqual(rows("opencode").map((e) => [e.model, e.on]), [["glm", true]]);
  const draft = S.withTicks(rows("muse"), new Map(), rows("muse").map((e) => [e.key, true]));
  assert.deepEqual(S.applyCommands(rows("muse"), draft, "muse"), [{ name: "harness.set_models", args: { harness: "muse", source: "pill_router", models: { "gpt-api": true } } }]);
});

test("a model named by its ID is a row of its own, unless the provider has it or the harness may not run it", () => {
  const [n] = named("pi", provider("Lab", ["kimi-k3"]));
  assert.deepEqual([n.source, n.from, n.lists], ["api:Lab", "Lab", true]);
  const row = S.typedEntry(" llama-4-70b ", n, "pi");
  assert.deepEqual([row.model, row.on, row.fresh, row.source], ["llama-4-70b", false, true, "api:Lab"]);
  for (const none of ["", "k", "two words", "kimi-k3"]) assert.equal(S.typedEntry(none, n, "pi"), null, none);
  assert.equal(S.typedEntry("claude-opus-5-6", named("codex", provider("Lab", []))[0], "codex"), null);
  // Served under a workspace's own name: its ID there is the same model.
  const renamed = { ...provider("Lab", []), models: { "claude-opus-5-6": "anthropic/claude-opus-5.6" } };
  assert.equal(S.typedEntry("anthropic/claude-opus-5.6", named("pi", renamed)[0], "pi"), null);
  const known = S.knownEntries([{ id: "kimi-k3" }, { id: "glm-6", name: "GLM 6", context_window: 200000, supports_tools: true }, { id: "" }], n, "pi");
  assert.deepEqual(known.map((e) => [e.model, e.label, e.context, e.caps]), [["glm-6", "GLM 6", "200K", ["Tools"]]]);
  assert.equal(named("pi", provider("Blind", [], { discovery: { ok: false, found: 0, at: 1 } }))[0].lists, false);
});

test("applying adds each named model to its provider first, off and with nothing models.dev said, then turns all on at once", () => {
  const p = provider("Lab", ["kimi-k3"]);
  const [n] = named("pi", p);
  const rows = [...S.harnessEntries({ harness: "pi", auths: on(p), models: [], accounts: [p], pillRouter: null, routing: null }), ...S.knownEntries([{ id: "glm-6", context_window: 1000, supports_tools: true }], n, "pi")];
  const draft = S.withTicks(rows, new Map(), rows.map((e) => [e.key, true]));
  assert.deepEqual(S.applyCommands(rows, draft, "pi"), [
    { name: "account.set_model", args: { account: "Lab", model: "glm-6", enabled: false } },
    { name: "harness.set_models", args: { harness: "pi", source: "api:Lab", models: { "kimi-k3": true, "glm-6": true } } },
  ]);
  assert.deepEqual(S.applyCommands(rows, S.withTicks(rows, draft, [[rows[1].key, false]]), "pi").map((c) => c.name), ["harness.set_models"], "unticked again: never added");
});

test("a provider serves 200 models at most: past it the sheet says how many", () => {
  const many = provider("Lab", Array.from({ length: 212 }, (_, i) => `m${i}`));
  const rows = S.harnessEntries({ harness: "pi", auths: on(many), models: [], accounts: [many], pillRouter: null, routing: null });
  const ticks = (n) => S.withTicks(rows, new Map(), rows.slice(0, n).map((e) => [e.key, true]));
  assert.equal(S.overMost(rows, ticks(200)), 0);
  assert.equal(S.overMost(rows, ticks(212)), 212);
  const own = rows.map((e) => ({ ...e, source: "account" }));
  assert.equal(S.overMost(own, new Map(own.map((e) => [e.key, true]))), 0, "a sign-in has no such limit");
});

test("one source's filters say All, and pill-router's say All API", () => {
  const rows = [{ key: "a", source: "api:Lab", from: "Lab", model: "a", label: "a", origins: ["API"], caps: ["Tools"], context: "", available: true, on: false }];
  assert.deepEqual(S.filtersOf(rows, "ability", false).map((f) => f.name), ["All", "Tools"]);
  assert.deepEqual(S.filtersOf(rows, "ability").map((f) => f.name), ["All API", "Available", "Tools"]);
});

test("a source just added has its filter before it has a model, so the sheet waits on its own list", () => {
  const rows = [{ key: "a", source: "api:Lab", from: "Lab", model: "a", label: "a", origins: ["API"], caps: [], context: "", available: true, on: false }];
  const names = (keep) => S.filtersOf(rows, "source", false, keep).map((f) => `${f.id} ${f.name} ${f.n}`);
  assert.deepEqual(names({ source: "api:Acme", from: "Acme" }), ["all All 1", "source:api:Lab Lab 1", "source:api:Acme Acme 0"]);
  assert.deepEqual(names({ source: "api:Lab", from: "Lab" }), ["all All 1", "source:api:Lab Lab 1"], "the others have none: kept as its own list comes in");
  assert.deepEqual(S.filtersOf([], "source", false, { source: "api:Acme", from: "Acme" }).map((f) => `${f.name} ${f.n}`), ["All 0", "Acme 0"], "none has one yet");
  assert.deepEqual(S.filtersOf([], "source", false).map((f) => f.name), ["All"], "and in Settings, no source is kept");
  assert.deepEqual(names({ source: "", from: "" }), ["all All 1"]);
  // On that filter, models.dev is searched for it alone, though another source lists plenty.
  const both = [...named("pi", provider("Lab", ["a"])), ...named("pi", provider("Acme", [], { discovery: null }))];
  assert.equal(S.asksFor("llama", both, 0), "", "over both, there is no one to name it on");
  assert.equal(S.asksFor("llama", both.filter((n) => n.source === "api:Acme"), 0), "llama");
});

test("models.dev is asked where no row answers; on a provider with no list, whatever does", () => {
  const lists = named("pi", provider("Lab", ["kimi-k3"]));
  const blind = named("pi", provider("Blind", ["llama-4-70b"], { discovery: { ok: false, found: 0, at: 1 } }));
  assert.deepEqual([lists[0].lists, blind[0].lists], [true, false]);
  assert.equal(S.asksFor("kimi", lists, 1), "", "its own list answers");
  assert.equal(S.asksFor(" glm ", lists, 0), "glm");
  assert.equal(S.asksFor("llama", blind, 1), "llama", "the one it was added with is no list");
  assert.equal(S.asksFor("l", blind, 0), "", "two characters at least");
  assert.equal(S.asksFor("llama", [], 0), "");
});

/** The sheet over one provider: what is typed, found at models.dev and ticked, as its parts draw. */
function sheet(ids, more) {
  const p = provider("Lab", ids, more);
  const naming = named("pi", p);
  const listed = S.harnessEntries({ harness: "pi", auths: on(p), models: [], accounts: [p], pillRouter: null, routing: null });
  let [fresh, draft] = [new Map(), new Map()];
  const parts = (typed, found = []) => S.sheetRows({ typed, filter: "all", harness: "pi", listed, fresh: [...fresh.values()], naming, found, draft });
  return {
    parts,
    said: (typed, found) => Object.fromEntries(Object.entries(parts(typed, found)).map(([k, rows]) => [k, rows.map((e) => e.model)])),
    tick(typed, found, model, want = true) {
      const e = Object.values(parts(typed, found)).flat().find((x) => x.model === model);
      if (e.fresh && want) fresh = new Map(fresh).set(e.key, e);
      draft = S.withTicks([...listed, ...fresh.values(), e], draft, [[e.key, want]]);
    },
  };
}

test("what answers a search is drawn first, and what is ticked and does not, last", () => {
  const s = sheet(["atlas-1", "birch-1", "cobalt-1", "delta-1"]);
  for (const m of ["atlas-1", "birch-1", "cobalt-1"]) s.tick("", [], m);
  assert.deepEqual(s.said(""), { matches: ["atlas-1", "birch-1", "cobalt-1", "delta-1"], known: [], typed: [], selected: [] }, "nothing typed: one list");
  const found = [{ id: "glm-6", name: "GLM 6" }, { id: "glm-6-air" }];
  assert.deepEqual(s.said("glm", found), { matches: [], known: ["glm-6", "glm-6-air"], typed: ["glm"], selected: ["atlas-1", "birch-1", "cobalt-1"] });
  assert.deepEqual(s.said("birch"), { matches: ["birch-1"], known: [], typed: ["birch"], selected: ["atlas-1", "cobalt-1"] }, "one that answers is said once, where it answers");
  assert.deepEqual(s.said("zz z"), { matches: [], known: [], typed: [], selected: ["atlas-1", "birch-1", "cobalt-1"] }, "nothing answers: the sheet can still say so");
});

test("a row found at models.dev or typed stays where it was ticked, until something else is typed", () => {
  const s = sheet(["atlas-1"]);
  const found = [{ id: "glm-6", name: "GLM 6" }, { id: "glm-6-air" }];
  const before = s.said("glm-6", found);
  s.tick("glm-6", found, "glm-6-air");
  assert.deepEqual(s.said("glm-6", found), before, "found, ticked");
  const typed = s.said("my-own-9b");
  s.tick("my-own-9b", [], "my-own-9b");
  assert.deepEqual(s.said("my-own-9b"), typed, "typed, ticked");
  s.tick("my-own-9b", [], "my-own-9b", false);
  assert.deepEqual(s.said("my-own-9b"), typed, "and unticked");
  s.tick("my-own-9b", [], "my-own-9b");
  assert.deepEqual(s.said("atlas"), { matches: ["atlas-1"], known: [], typed: ["atlas"], selected: ["glm-6-air", "my-own-9b"] });
  assert.deepEqual(s.said("own").matches, ["my-own-9b"], "looked for again, it answers as any row does");
  assert.deepEqual(s.said("").matches, ["atlas-1", "glm-6-air", "my-own-9b"], "nothing typed: with the rest");
});

test("the sheet draws those parts in order, under their heads, and says what it found nothing for over the ticked ones", () => {
  const src = source("settings/AddModelsModal.tsx");
  assert.match(src, /\[\.\.\.parts\(\)\.matches, \.\.\.parts\(\)\.known, \.\.\.parts\(\)\.typed\]/);
  assert.match(src, /\[\.\.\.answers\(\), \.\.\.parts\(\)\.selected\]/);
  assert.ok(src.indexOf("<Show when={!answers().length}>") < src.indexOf("<Listbox\n"), "over the list");
  assert.match(src, /<span class="am-sec-n">Selected<\/span>/);
});

test("how several providers' lists stand is one word: not in until each is, come where any did", async () => {
  const P2 = source("settings/PickModels.tsx");
  assert.match(P2, /if \(all\.some\(\(l\) => !l\)\) return null;/);
  for (const f of ["onboarding/ApiSources.tsx", "onboarding/HarnessesStep.tsx"]) for (const [, args] of source(f).matchAll(/s\.api\.pick\(\{([^}]*)\}\)/g)) assert.match(args, /setup: true/, `${f}: the guide's sheet is the same one each time`);
});

test("nothing asks for models.search but where the hub says it", () => {
  const sheet = source("settings/AddModelsModal.tsx");
  assert.equal(sheet.match(/models\.search/g).filter(Boolean).length >= 1, true);
  assert.match(source("settings/PickModels.tsx"), /named=\{picksModels\(\) \? namedOn\(input\(\)\) : undefined\}/);
  assert.match(sheet, /const asks = createMemo\(\(\) => \(isOpen\(\) \? asksFor\(q\(\), naming\(\), found\(\)\.length\) : ""\)\);/);
});
