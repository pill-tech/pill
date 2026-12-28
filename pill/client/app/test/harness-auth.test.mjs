// Each harness's one way in, with no page and no hub: the nine tabs and
// Accounts opening Harnesses; how a harness runs now, as the hub decides it
// (the member's route, else its sign-in, else the first API provider that
// lists it); the providers a harness's picker offers; what choosing sends
// (`harness.set_auth`); one sign-in a provider, so signing in again never
// adds a second; no removed command anywhere in the app's source; and no
// mid-dot or dash in what these screens say.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const T = await load("settings/tabs");
const H = await load("settings/harnessAuth");

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");

const claudeMax = { name: "claude", kind: "sign_in", provider: "claude", state: "ok", plan: "Max" };
const oldClaude = { name: "Claude Max", kind: "sign_in", provider: "anthropic", state: "sign_in" };
const codexIn = { name: "codex", kind: "sign_in", provider: "codex", state: "ok" };
const ag = { name: "google-antigravity", kind: "sign_in", provider: "google-antigravity", state: "ok" };
const api = (name, wire, harnesses, label = name) => ({ name, kind: "key", api: { preset: "custom", label, wire, harnesses, tested: null } });
const zen = api("Zen", "anthropic", ["claude-code", "opencode"], "OpenCode Zen");
const router = api("Acme Router", "openai_compatible", ["codex", "opencode", "pi"]);
const legacyKey = { name: "Anthropic", kind: "key", format: "anthropic" };

test("System Settings has nine tabs, in order, and Accounts (an old link) opens Harnesses", () => {
  assert.deepEqual([...T.SYSTEM_TABS], ["System", "Memory", "Usage", "Harnesses", "Dictation", "Places", "Integrations", "Assistant", "Devices"]);
  assert.equal(T.tabOf("Accounts"), "Harnesses");
  assert.equal(T.tabOf("Harnesses"), "Harnesses");
  assert.equal(T.tabOf("Read aloud"), "Dictation");
  assert.equal(T.tabOf("Nowhere"), "System");
  assert.ok(!T.SYSTEM_TABS.includes("Accounts"));
});

test("a harness's own name, its account's provider, and which have a toggle", () => {
  assert.equal(H.harnessId("Claude Code"), "claude-code");
  assert.equal(H.harnessId("claude_code"), "claude-code");
  assert.equal(H.harnessId("opencode"), "opencode");
  assert.equal(H.accountProviderOf("claude-code"), "claude");
  assert.equal(H.accountProviderOf("codex"), "codex");
  assert.equal(H.accountProviderOf("antigravity"), "google-antigravity");
  // Muse Code signs in once at the hub too, and may run on an API provider instead: it has the toggle.
  assert.equal(H.accountProviderOf("muse"), "muse");
  // OpenCode signs in at the hub as well (Free or Go), with the toggle to an API provider like the rest.
  assert.equal(H.accountProviderOf("opencode"), "opencode");
  assert.equal(H.accountProviderOf("OpenCode"), "opencode");
  for (const h of ["pi", "acp.gemini"]) assert.equal(H.accountProviderOf(h), null, h);
  assert.deepEqual(["claude-code", "codex", "antigravity", "opencode", "muse", "pi"].map(H.hasToggle), [true, true, true, true, true, false]);
  // An OpenCode account by any name its provider goes by is OpenCode's sign-in.
  for (const provider of ["opencode", "opencode-go", "opencode-zen", "OpenCode"]) assert.equal(H.harnessOfAccount({ kind: "sign_in", provider }), "opencode", provider);
  assert.equal(H.accountLabel({ kind: "sign_in", provider: "opencode-go", name: "opencode" }), "OpenCode");
  // An older row's provider names are the same provider.
  assert.equal(H.providerOf(oldClaude), "claude");
  assert.equal(H.providerOf({ provider: "openai" }), "codex");
  assert.equal(H.harnessOfAccount(oldClaude), "claude-code");
  assert.equal(H.harnessOfAccount(ag), "antigravity");
  assert.equal(H.harnessOfAccount({ kind: "sign_in", provider: "google-gemini-cli" }), null);
});

test("how a harness runs now: the route set wins, then its sign-in, then the first API provider listing it, else not set up", () => {
  const accounts = [claudeMax, zen, router, legacyKey];
  // No route: Claude Code on its sign-in; Codex with none on the first provider that lists it; OpenCode likewise.
  assert.deepEqual(H.effectiveAuth("claude-code", accounts, null), { mode: "account", account: claudeMax, explicit: false });
  assert.deepEqual(H.effectiveAuth("codex", accounts, {}), { mode: "api", provider: router, name: "Acme Router", explicit: false });
  assert.equal(H.effectiveAuth("opencode", accounts, null).name, "Acme Router", "by name: Acme Router before Zen");
  // As the hub's `harness_auth`: one switched off comes after one on, and is named only where every one is.
  const routerOff = { ...router, state: "off" };
  assert.equal(H.effectiveAuth("opencode", [zen, routerOff], null).name, "Zen", "Acme Router is off: Zen, though after it by name");
  assert.equal(H.effectiveAuth("opencode", [{ ...zen, state: "off" }, routerOff], null).name, "Acme Router", "every one off: the first by name");
  assert.equal(H.effectiveAuth("pi", [zen, routerOff], null).name, "Acme Router", "the only one that lists it, off");
  // Antigravity with no sign-in is not set up: an API key without `api` is not a provider.
  assert.deepEqual(H.effectiveAuth("antigravity", accounts, null), { mode: "none" });
  assert.deepEqual(H.effectiveAuth("muse", [legacyKey], null), { mode: "none" });
  // A route set: Claude Code on Zen, though its sign-in is there; Codex on its account, though it has none yet.
  const routing = { harnesses: { "claude-code": { mode: "api", provider: "Zen" }, codex: { mode: "account" } }, quota_aware: true, limits: "combined" };
  assert.deepEqual(H.effectiveAuth("claude-code", accounts, routing), { mode: "api", provider: zen, name: "Zen", explicit: true });
  assert.deepEqual(H.effectiveAuth("codex", accounts, routing), { mode: "account", account: null, explicit: true });
  assert.deepEqual(H.effectiveAuth("codex", [...accounts, codexIn], routing), { mode: "account", account: codexIn, explicit: true });
  // A route naming a provider gone since says so; an account route on an API-only harness is not one.
  assert.deepEqual(H.effectiveAuth("claude-code", [claudeMax], routing), { mode: "api", provider: null, name: "Zen", explicit: true });
  assert.equal(H.effectiveAuth("pi", accounts, { harnesses: { pi: { mode: "account" } } }).mode, "api");
  // OpenCode set to its account with none signed in yet: on its account, not set up, never a provider that lists it.
  assert.deepEqual(H.effectiveAuth("opencode", accounts, { harnesses: { opencode: { mode: "account" } } }), { mode: "account", account: null, explicit: true });
  // An older row's provider name still signs Claude Code in.
  assert.equal(H.effectiveAuth("claude-code", [oldClaude], null).account, oldClaude);
});

test("the hub's rules hold here too: its harness ids, the first sign-in made, and a provider only on a wire the harness speaks", () => {
  assert.equal(H.harnessId("claude@2.1.3"), "claude-code");
  assert.equal(H.harnessId("agy"), "antigravity");
  assert.equal(H.harnessId(" OpenCode "), "opencode");
  // Two sign-ins of one provider on an older record: the first made, not the first by name.
  const older = { ...claudeMax, name: "z-claude", created_rev: 3 };
  assert.equal(H.signInOf("claude-code", [{ ...claudeMax, created_rev: 9 }, older]).name, "z-claude");
  // One kept on a machine (retired) is not the hub's.
  assert.equal(H.signInOf("claude-code", [{ ...claudeMax, serves: { kind: "own_turns", node: "n", harness: "claude-code" } }]), undefined);
  // An Anthropic provider naming Codex can't serve it: Codex is not set up on it.
  assert.deepEqual(H.effectiveAuth("codex", [api("Zen2", "anthropic", ["codex"])], null), { mode: "none" });
  // Antigravity speaks OpenAI-compatible and the Gemini API: the OpenAI-compatible one, never the Anthropic one.
  assert.deepEqual(H.apiProvidersFor("antigravity", [zen, router]), [router], "only the OpenAI-compatible one");
});

test("the hub's answer (harness_auth in accounts.list) wins over working it out, by the rows it names", () => {
  const accounts = [claudeMax, zen, router];
  const routing = { harnesses: { codex: { mode: "account" }, "claude-code": { mode: "api", provider: "Gone" } } };
  const hub = { "claude-code": { mode: "api" }, codex: { mode: "account" }, antigravity: { mode: "not_set_up" }, opencode: { mode: "api", provider: "Zen" } };
  // A chosen provider gone: no provider, named as chosen, and the row says so.
  assert.deepEqual(H.authFromHub("claude-code", accounts, routing, hub), { mode: "api", provider: null, name: "Gone", explicit: true });
  assert.deepEqual(H.authWords(H.authOf("claude-code", accounts, routing, hub)), { words: "Off", bad: true });
  // Set to its account with nothing signed in: Not set up, and the account side shown.
  assert.deepEqual(H.authFromHub("codex", accounts, routing, hub), { mode: "account", account: null, explicit: true });
  assert.equal(H.authWords(H.authOf("codex", accounts, routing, hub)).words, "Not set up");
  assert.deepEqual(H.authOf("antigravity", [ag], null, hub), { mode: "none" });
  // The hub said Zen where the rows alone would say Acme Router: the hub's answer stands.
  assert.equal(H.authOf("opencode", accounts, null, hub).name, "Zen");
  assert.equal(H.authWords(H.authOf("opencode", accounts, null, hub)).words, "API: OpenCode Zen");
  assert.equal(H.authOf("Claude Code", accounts, null, { "claude-code": { mode: "account", account: "claude" } }).account, claudeMax);
  // No entry, an unknown mode, or no answer yet: worked out from the rows.
  assert.equal(H.authFromHub("muse", accounts, null, hub), null);
  assert.equal(H.authFromHub("opencode", accounts, null, { opencode: { mode: "pool" } }), null);
  assert.equal(H.authOf("opencode", accounts, null, null).name, "Acme Router");
});

test("a harness whose API provider was removed stays on API with none: Off, never its account or another provider", () => {
  // `unroute` leaves `{ mode: "api" }` with no provider.
  const routing = { harnesses: { "claude-code": { mode: "api" }, codex: { mode: "api", provider: null } } };
  const accounts = [claudeMax, zen, router];
  const claude = H.effectiveAuth("claude-code", accounts, routing);
  assert.deepEqual(claude, { mode: "api", provider: null, name: "", explicit: true }, "not its signed-in account, not Zen that lists it");
  assert.equal(H.apiOff(claude), true);
  assert.deepEqual(H.authWords(claude), { words: "Off", bad: true });
  assert.equal(H.runnable(claude), false);
  assert.deepEqual(H.effectiveAuth("codex", accounts, routing), { mode: "api", provider: null, name: "", explicit: true });
  // The hub says the same: no provider, none named.
  const fromHub = H.authOf("claude-code", accounts, routing, { "claude-code": { mode: "api" } });
  assert.equal(H.apiOff(fromHub), true);
  assert.equal(fromHub.name, "");
  // On a provider it can use, or on its account: not off.
  assert.equal(H.apiOff(H.effectiveAuth("claude-code", accounts, { harnesses: { "claude-code": { mode: "api", provider: "Zen" } } })), false);
  assert.equal(H.apiOff(H.effectiveAuth("claude-code", accounts, null)), false);
});

test("Antigravity runs on its account, an OpenAI-compatible or a Gemini API provider, and a Gemini provider serves nothing else", () => {
  const gem = api("Acme Gemini", "gemini", ["antigravity"], "Acme Router Gemini");
  const accounts = [zen, router, gem];
  // No sign-in: the Gemini provider that lists it. Its sign-in wins by default; a route wins over both.
  assert.deepEqual(H.effectiveAuth("antigravity", accounts, null), { mode: "api", provider: gem, name: "Acme Gemini", explicit: false });
  assert.deepEqual(H.effectiveAuth("antigravity", [ag, ...accounts], null), { mode: "account", account: ag, explicit: false });
  const onApi = { harnesses: { antigravity: { mode: "api", provider: "Acme Gemini" } } };
  assert.equal(H.effectiveAuth("agy", [ag, ...accounts], onApi).provider, gem);
  assert.equal(H.accountAlone("antigravity"), false);
  // The Gemini one and the OpenAI-compatible one (the hub's `wires` for it), never an Anthropic one.
  assert.deepEqual(H.apiProvidersFor("antigravity", accounts), [gem, router], "Gemini and OpenAI-compatible to pick");
  for (const other of ["claude-code", "codex", "opencode", "pi", "muse"]) assert.ok(!H.apiProvidersFor(other, accounts).includes(gem), other);
  assert.ok(H.speaks("antigravity", "gemini") && !H.speaks("antigravity", "anthropic") && !H.speaks("opencode", "gemini") && H.speaks("opencode", "openai_compatible"));
  assert.deepEqual(H.setAuthArgs("antigravity", "api", "Acme Gemini"), { harness: "antigravity", mode: "api", provider: "Acme Gemini" });
  assert.deepEqual(H.setAuthArgs("antigravity", "account"), { harness: "antigravity", mode: "account" });
  // Named a provider of another wire (or an older `gemini: api_only` route with none): off, with its toggle's words.
  const offOn = H.authOf("antigravity", accounts, { harnesses: { antigravity: { mode: "api", provider: "Zen" } } }, null);
  assert.equal(H.offWords("antigravity", "Antigravity", offOn), "Zen can't run Antigravity. Choose another provider or switch to Account.");
  const legacy = H.authOf("antigravity", accounts, { harnesses: { antigravity: { mode: "api" } } }, { antigravity: { mode: "api" } });
  assert.equal(H.offWords("antigravity", "Antigravity", legacy), "No API provider is set. Choose a provider or switch to Account.");
  // On API with none named (a provider removed, or pill-router disconnected): the same true words, by harness.
  const unrouted = { mode: "api", provider: null, name: "", explicit: true };
  assert.equal(H.offWords("codex", "Codex", unrouted), "No API provider is set. Choose a provider or switch to Account.");
  assert.equal(H.offWords("opencode", "OpenCode", unrouted), "No API provider is set. Choose a provider or switch to Account.");
  assert.equal(H.offWords("pi", "Pi", unrouted), "No API provider is set. Choose a provider.");
  // On its account or a provider it can use: nothing said.
  assert.equal(H.offWords("antigravity", "Antigravity", H.authOf("antigravity", [ag, ...accounts], null, null)), "");
  assert.equal(H.offWords("antigravity", "Antigravity", H.effectiveAuth("antigravity", accounts, onApi)), "");
  // A harness with a toggle keeps its own words.
  assert.equal(H.offWords("opencode", "OpenCode", H.effectiveAuth("opencode", accounts, { harnesses: { opencode: { mode: "api", provider: "Gone" } } })), "Gone can't run OpenCode. Choose another provider or switch to Account.");
});

test("a harness on an API provider that is turned off says so, by its label, with what to do by its toggle", () => {
  const openRouterOff = { ...api("openrouter", "openai_compatible", ["codex", "pi"], "OpenRouter"), state: "off" };
  // The route names it: it stays on it, off.
  const codex = H.effectiveAuth("codex", [openRouterOff], { harnesses: { codex: { mode: "api", provider: "openrouter" } } });
  assert.equal(codex.provider, openRouterOff);
  assert.equal(H.offWords("codex", "Codex", codex), "OpenRouter is off, so Codex can't run. Turn it on, or choose another provider or switch to Account.");
  // Pi has no account to switch to; and with no route, the only provider that lists it, off, is still its source.
  const pi = H.effectiveAuth("pi", [openRouterOff], null);
  assert.equal(pi.provider, openRouterOff);
  assert.equal(H.offWords("pi", "Pi", pi), "OpenRouter is off, so Pi can't run. Turn it on, or choose another provider.");
  // Turned on again: nothing said.
  assert.equal(H.offWords("codex", "Codex", { ...codex, provider: { ...openRouterOff, state: "ok" } }), "");
});

test("the off cue names a provider as the picker under it does: `OpenRouter (Acme)` where two share a label", () => {
  const openRouter = api("openrouter", "openai_compatible", ["codex", "pi"], "OpenRouter");
  const acmeOff = { ...api("Acme", "openai_compatible", ["codex", "pi"], "OpenRouter"), state: "off" };
  const accounts = [openRouter, acmeOff];
  const codex = H.effectiveAuth("codex", accounts, { harnesses: { codex: { mode: "api", provider: "Acme" } } });
  assert.equal(codex.provider, acmeOff);
  // The picker's own words for it, and the cue's: one name.
  assert.equal(H.providerNames(H.apiProvidersFor("codex", accounts)).get("Acme"), "OpenRouter (Acme)");
  assert.equal(H.offWords("codex", "Codex", codex, null, undefined, accounts), "OpenRouter (Acme) is off, so Codex can't run. Turn it on, or choose another provider or switch to Account.");
  assert.equal(H.offWords("pi", "Pi", { ...codex }, null, undefined, accounts), "OpenRouter (Acme) is off, so Pi can't run. Turn it on, or choose another provider.");
  // Alone under its label (the other speaks a wire Codex can't, so its picker never lists it): the label alone.
  const other = [{ ...openRouter, api: { ...openRouter.api, wire: "anthropic" } }, acmeOff];
  assert.deepEqual(H.apiProvidersFor("codex", other), [acmeOff]);
  assert.equal(H.providerNames(H.apiProvidersFor("codex", other)).get("Acme"), "OpenRouter");
  assert.equal(H.offWords("codex", "Codex", codex, null, undefined, other), "OpenRouter is off, so Codex can't run. Turn it on, or choose another provider or switch to Account.");
  // Without the accounts (an older caller): its label, as before.
  assert.equal(H.offWords("codex", "Codex", codex), "OpenRouter is off, so Codex can't run. Turn it on, or choose another provider or switch to Account.");
  // Both surfaces hand it the accounts their picker draws from; the picker's names have one home.
  const page = readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8");
  assert.match(page, /offWords\(props\.harness, props\.label, auth\(\), props\.pillRouter, props\.row\?\.settings, props\.accounts\)/);
  assert.match(page, /options=\{apiProvidersFor\(props\.harness, props\.accounts\)\}/);
  const auth = readFileSync(join(SRC, "settings/Auth.tsx"), "utf8");
  assert.ok(!/export function providerNames/.test(auth), "providerNames lives in harnessAuth alone");
  assert.ok(!/export \{[^}]*\bproviderNames\b/.test(auth), "and nothing hands it on");
});

test("a harness's row, its off cue and its picker say one provider name, off and on (#53589 P2)", () => {
  const openRouter = api("openrouter", "openai_compatible", ["codex", "pi"], "OpenRouter");
  const acme = api("Acme", "openai_compatible", ["codex", "pi"], "OpenRouter");
  const onAcme = { harnesses: { codex: { mode: "api", provider: "Acme" } } };
  for (const state of ["off", "ok"]) {
    const accounts = [openRouter, { ...acme, state }];
    const among = { harness: "codex", accounts };
    const codex = H.effectiveAuth("codex", accounts, onAcme);
    const picked = H.providerNames(H.apiProvidersFor("codex", accounts)).get("Acme");
    assert.equal(picked, "OpenRouter (Acme)");
    assert.equal(H.providerNameFor(codex.provider, among), picked);
    // The row: which of the two is off, or runs it. The one named OpenRouter is on, so a bare "OpenRouter: Off" is wrong.
    assert.deepEqual(H.harnessRowWords(codex, null, null, among), state === "off" ? { words: `${picked}: Off`, bad: true } : { words: `API: ${picked}`, bad: false });
    assert.equal(H.authWords(codex, null, null, among).words, `API: ${picked}`);
    if (state === "off") assert.ok(H.offWords("codex", "Codex", codex, null, undefined, accounts).startsWith(`${picked} is off, `));
  }
  // The other speaks a wire Codex can't, so its picker never lists it: the label alone, everywhere.
  const accounts = [{ ...openRouter, api: { ...openRouter.api, wire: "anthropic" } }, { ...acme, state: "off" }];
  const alone = H.effectiveAuth("codex", accounts, onAcme);
  assert.equal(H.harnessRowWords(alone, null, null, { harness: "codex", accounts }).words, "OpenRouter: Off");
  // With no accounts to tell by, or none that hold it: its label.
  assert.equal(H.providerNameFor(acme), "OpenRouter");
  assert.equal(H.providerNameFor(acme, { harness: "codex", accounts: [] }), "OpenRouter");
  // Every place that says it hands over the harness and the accounts.
  const src = (f) => readFileSync(join(SRC, f), "utf8");
  assert.match(src("settings/Harnesses.tsx"), /words: harnessRowWords\(h\.auth, null, null, \{ harness: h\.name, accounts: d\.accounts\(\) \}\)\.words/);
  assert.match(src("settings/PillRouter.tsx"), /harnessRowWords\(h\(\)\.auth, pr\(\), null, \{ harness: h\(\)\.name, accounts: props\.accounts \?\? \[\] \}\)\.words/);
  // The longer name never costs the row its "Off": on the page Models it wraps, never cut with an ellipsis (#53911).
  assert.match(src("design/accounts.css"), /\.u-set-models li\[data-harness\] \.u-set-v,[^{}]*\{\s*white-space: normal;\s*overflow-wrap: anywhere;\s*text-overflow: clip;\s*text-align: end;\s*\}/);
});

test("a harness on a sign-in or API provider that is switched off is not ready: Getting Started and Onboarding never count it (#35823 n2)", () => {
  // The hub refuses its turns (`switched_off`), so `runnable` says no, as `offWords` does.
  const openRouterOff = { ...api("openrouter", "openai_compatible", ["codex", "pi"], "OpenRouter"), state: "off" };
  const codex = H.effectiveAuth("codex", [openRouterOff], { harnesses: { codex: { mode: "api", provider: "openrouter" } } });
  assert.equal(codex.provider, openRouterOff);
  assert.equal(H.runnable(codex), false);
  // With no route, the only provider that lists it, off, is still its source: not ready either.
  assert.equal(H.runnable(H.effectiveAuth("pi", [openRouterOff], null)), false);
  // The hub's own answer naming the provider: the same.
  assert.equal(H.runnable(H.authOf("codex", [openRouterOff], null, { codex: { mode: "api", provider: "openrouter" } })), false);
  // Turned on again (or never off): ready.
  assert.equal(H.runnable({ ...codex, provider: { ...openRouterOff, state: "ok" } }), true);
  assert.equal(H.runnable(H.effectiveAuth("pi", [{ ...openRouterOff, state: undefined }], null)), true);
  // One off and one on: the hub runs it on the one on, so it is ready.
  assert.equal(H.runnable(H.effectiveAuth("pi", [openRouterOff, { ...router, state: "ok" }], null)), true);
  // A sign-in switched off (a leased one, or the harness's own): not ready; on, ready.
  const leased = { name: "pill-router-antigravity", kind: "sign_in", provider: "google-antigravity", state: "off", leased: true, credential: "" };
  assert.equal(H.runnable(H.effectiveAuth("antigravity", [leased], null)), false);
  assert.equal(H.runnable(H.effectiveAuth("antigravity", [{ ...leased, state: "ok" }], null)), true);
  assert.equal(H.runnable(H.effectiveAuth("claude-code", [{ ...claudeMax, state: "off" }], null)), false);
  assert.equal(H.runnable(H.effectiveAuth("claude-code", [claudeMax], null)), true);
});

test("a harness on a switched-off provider hides the provider's stale Connection row and offers its settings (#35823 n1, m-b)", () => {
  const picker = readFileSync(join(SRC, "settings/Auth.tsx"), "utf8");
  // ApiPicker: no "Connection: Works, checked ..." while the chosen provider is off (as pill-router's panel).
  assert.match(picker, /<Show when=\{chosen\(\)\?\.state !== "off" && chosen\(\) && tested\(\)\}>\{\(t\) => <Fact name="Connection"/);
  const page = readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8");
  // The off cue's provider, only while it is there and switched off, opens that provider's own page.
  assert.match(page, /return off\(\) && !stranded\(\) && a\.mode === "api" && a\.provider\?\.state === "off" \? str\(a\.provider\.name\) : "";/);
  assert.match(page, /<Show when=\{manageAccount && offProvider\(\)\}>\s*\{\(name\) => \(\s*<div class="u-set-foot hx-off-act">\s*<Btn onClick=\{\(\) => manageAccount\?\.\(name\(\)\)\}>Open provider settings<\/Btn>/);
  // Right under the cue, before the rest of Source.
  assert.ok(page.indexOf('class="u-set-fail hx-off"') < page.indexOf("hx-off-act"));
});

test("a harness's row says which provider or sign-in is switched off, in Settings and in the guide alike (#35823 P2-1)", () => {
  const openRouterOff = { ...api("openrouter", "openai_compatible", ["codex", "pi"], "OpenRouter"), state: "off" };
  const codex = H.effectiveAuth("codex", [openRouterOff], { harnesses: { codex: { mode: "api", provider: "openrouter" } } });
  assert.deepEqual(H.harnessRowWords(codex, null), { words: "OpenRouter: Off", bad: true });
  const claudeOff = { ...claudeMax, state: "off" };
  assert.deepEqual(H.harnessRowWords(H.effectiveAuth("claude-code", [claudeOff], null), null), { words: `${H.accountLabel(claudeOff)}: Off`, bad: true });
  // On again: its usual words.
  assert.deepEqual(H.harnessRowWords({ ...codex, provider: { ...openRouterOff, state: "ok" } }, null), H.authWords({ ...codex, provider: { ...openRouterOff, state: "ok" } }, null));
  // One source of these words: the page Models re-exports them, the guide imports them from harnessAuth, never the page.
  const page = readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8");
  assert.ok(!/export function harnessRowWords/.test(page));
  assert.match(page, /export \{ harnessRowWords \};/);
  const guide = readFileSync(join(SRC, "onboarding/HarnessesStep.tsx"), "utf8");
  assert.ok(!/from "\.\.\/settings\/Harnesses"/.test(guide), "the guide never imports the Settings page");
  assert.match(guide, /import \{[^}]*\bharnessRowWords\b[^}]*\} from "\.\.\/settings\/harnessAuth";/);
  // The row: added, not waiting on a sign-in, its provider or sign-in there but off: those words, in the fault colour.
  assert.match(guide, /if \(!added\(\) \|\| waiting\(\)\) return false;\s*const a = auth\(\);\s*return \(a\.mode === "api" && a\.provider\?\.state === "off"\) \|\| \(a\.mode === "account" && a\.account\?\.state === "off"\);/);
  assert.match(guide, /if \(switchedOff\(\)\) return harnessRowWords\(auth\(\), s\.pillRouter\(\), null, \{ harness: name\(\), accounts: s\.accounts\(\) \}\)\.words;/);
  assert.match(guide, /<span class=\{switchedOff\(\) \? "st2 onb-fault" : "st2"\}>\{sub\(\)\}<\/span>/);
  // And drawn so: the row's own grey (`.onb .onb-hr .st2`) would outweigh `.onb .onb-fault`.
  assert.match(readFileSync(join(SRC, "onboarding/onboarding.css"), "utf8"), /\.onb \.onb-hr \.st2\.onb-fault\{color:var\(--fault\)\}/);
  // The panel: the off cue, in offWords' words, right over the picker while on API.
  assert.match(guide, /return a\.mode === "api" && a\.provider\?\.state === "off" \? offWords\(name\(\), props\.label, a, s\.pillRouter\(\), s\.rowOf\(props\.harness\)\?\.settings, s\.accounts\(\)\) : "";/);
  assert.match(guide, /<Show when=\{shown\(\) === "api" && providerOff\(\)\}>\s*<p class="onb-prst onb-fault" role="status">\s*\{providerOff\(\)\}\s*<\/p>\s*<\/Show>\s*<div class="stk s10g acx">\s*<ApiSources/);
});

test("a harness's way in: one card and one 16 rhythm on both steps, Settings' forms one column inside it", () => {
  const css = readFileSync(join(SRC, "onboarding/onboarding.css"), "utf8");
  const acc = readFileSync(join(SRC, "design/accounts.css"), "utf8");
  // One grid on both steps, its gap alone between the parts: no part carries a margin of its own that would add to it.
  assert.match(css, /\.onb \.onb-hx>\.onb-real\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:16px;/);
  assert.doesNotMatch(css, /\.onb-real>[^{}]*\{[^}]*margin-top:/);
  // The way-in control hugs its parts, never stretched across the grid.
  assert.match(css, /\.onb \.onb-hx>\.onb-real>:is\(\.onb-seg,\.onb-btn\)\{justify-self:start\}/);
  // The Agent step's panel spans its checklist line on the card the Harnesses step draws, never set in under the words.
  assert.match(css, /\.onb \.onb-ck \.sub\.onb-hx\{grid-column:1\/-1;display:grid;[^}]*padding:12px;[^}]*background:var\(--panel\);--onb-step:var\(--control\);--onb-surf:var\(--panel\);/);
  // Its words wrap: the global `.sub` keeps each child to one line.
  assert.match(css, /\.onb \.onb-ck \.sub\.onb-hx>\.onb-real\{align-items:stretch;white-space:normal\}/);
  // An open row: the same room on every side.
  assert.match(css, /\.onb \.onb-hr\{[^}]*padding:8px 12px;/);
  assert.match(css, /\.onb \.onb-hr\.open\{[^}]*padding-block:12px\}/);
  // The provider picker's and the account's rows: no room of their own over the first or under the last.
  assert.match(css, /\.onb \.onb-hx :is\(\.hx-api,\.acx-acct\)>\.acx-rows>li:first-child>\.u-row\{min-height:var\(--u-tap\);padding-block-start:0\}/);
  assert.match(css, /\.onb \.onb-hx :is\(\.hx-api,\.acx-acct\)>\.acx-rows>li:last-child>\.u-row\{min-height:var\(--u-tap\);padding-block-end:0\}/);
  // A sign-in's and a provider's forms: a field's name over it, the field the whole width; the page to open and the
  // address to paste one under the other. In the guide alone: Settings keeps its own columns.
  assert.match(css, /\.onb \.onb-hx \.stf \.stfr\{grid-template-columns:minmax\(0,1fr\);/);
  assert.match(css, /\.onb \.onb-hx \.acx \.acx-open\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:8px\}/);
  const loose = [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}@]*\.(?:stf[brv]?|acx-open|acx-state|psx)(?![\w-])[^{}]*)\{/g)].map((m) => m[1].trim()).filter((sel) => !sel.split(/,(?![^(]*\))/).every((x) => x.trim().startsWith(".onb ")));
  assert.deepEqual(loose, [], "a form rule outside the guide");
  // What the card holds is seen on it: its fields and quiet buttons a step from its colour, a provider's harnesses shown.
  assert.match(css, /\.onb \.onb-hx \.acx\{--ctl:var\(--control\);--step:var\(--control\);--surf:var\(--panel\)\}/);
  assert.match(css, /\.onb \.onb-hx \.stf \.chips\.pks\{display:flex;/);
  // The prompt's scrollbar on a clear track, and Copy prompt flush with the prompt: never the global `.row`'s height or inset.
  assert.match(css, /\.onb \.onb-prompt pre\{[^}]*scrollbar-color:var\(--line\) transparent;/);
  assert.match(css, /\.onb \.onb-prompt \.row\{display:flex;align-items:center;flex-wrap:wrap;gap:12px;height:auto;margin-top:12px;padding:0;white-space:normal;background:none\}/);
  // pill-router's row: its name and status a plain block, never a finger's 44 that leaves its two lines at its top.
  assert.match(css, /\.onb \.onb-pr>\.onb-hb\{min-height:0\}/);
  // The panels' controls take the card's step on both steps.
  assert.match(acc, /\.onb \.acx \{\s*--u-surf: var\(--u-panel\);\s*--u-step: var\(--u-control\);/);
  assert.doesNotMatch(acc, /\.onb \.onb-ck/);
});

test("the guide's own rows and Add a provider never take a Settings page's or a list row's room (#49748 n2, #49844, #50670 n4)", () => {
  const css = readFileSync(join(SRC, "onboarding/onboarding.css"), "utf8");
  const acc = readFileSync(join(SRC, "design/accounts.css"), "utf8");
  // Connect's row in the pill-router form (Harnesses and Agent steps): never the global `.row`'s 32 high, inset, one
  // line or hover fill, so Connect sits on its fields' edge, its 44 under a finger inside the row, the status wraps on a
  // phone, and no sticky hover paints behind it.
  assert.match(css, /\.onb \.onb-prf \.row\{display:flex;flex-wrap:wrap;align-items:center;gap:8px;height:auto;padding:0;white-space:normal;background:none\}/);
  // Copy prompt's row wraps its refusal; the status beside the button on its line, with none of the block status's room.
  assert.match(css, /\.onb \.onb-prompt \.row\{[^}]*height:auto;[^}]*padding:0;white-space:normal;background:none\}/);
  assert.match(css, /\.onb \.onb-prompt \.row \.onb-status\{min-height:0;margin-top:0;min-width:0\}/);
  // The block status elsewhere (the steps' own) keeps its room.
  assert.match(css, /\.onb \.onb-status\{min-height:20px;margin-top:6px;/);
  // Its column with no page's room and a heading no taller than its words (0,5,1 over the phone's 0,3,2 heading rule),
  // inside the guide only; Settings' own page keeps its room and its action head. Its section has no phone's 28 over it
  // nor 6 between its parts by every Settings column's own phone rule (0,3,1 over unified.css's 0,2,1; #52279), so the
  // guide no longer says it again for itself.
  assert.match(acc, /\.onb \.onb-real \.u-set-col\.acx-add \{\s*padding-block: 0;\s*\}/);
  assert.match(acc, /\nhtml\[data-u-at="phone"\] \.u-set-col > \.u-set-sec \{\s*gap: 0;\s*margin: 0;\s*\}/);
  assert.doesNotMatch(acc, /\.onb \.onb-real \.u-set-col\.acx-add > \.u-set-sec \{/, "no guide-only copy of the column's phone section rule");
  // With no gap there, a sentence that wraps keeps 12 from the heading's hairline by its own room (Model prices, the hub's changed key).
  assert.match(acc, /\nhtml\[data-u-at="phone"\] \.u-set-col > \.u-set-sec > :is\(\.u-set-lead, \.u-set-none\),\nhtml\[data-u-at="phone"\] \.u-set-col \.dcx-kw > \.u-set-lead \{\s*box-sizing: border-box;\s*padding-block: 12px;\s*\}/);
  // What was refused keeps 8 from the control or rows over it and reads as a fault, at every size (#53635 P2, #53695).
  assert.match(acc, /\n\.u-set-col > \.u-set-sec > \.why \{\s*margin-top: 8px;\s*color: var\(--u-fault\);\s*\}/);
  // How a screen reaches its hub ("Automatic") is a section's note as any other is, with no rule of its own (#55215).
  assert.doesNotMatch(readFileSync(join(SRC, "design/connections.css"), "utf8"), /dcx-mode|\.u-set-note/);
  assert.match(acc, /\.onb \.onb-real \.u-set-col\.acx-add > \.u-set-sec > h2 \{\s*min-height: 0;\s*padding-block-end: 10px;\s*\}/);
  assert.match(acc, /\n\.u-set-col \{[^}]*padding-block: 4px 32px;/);
  assert.match(acc, /\n\.u-set-col > \.u-set-sec > h2 \{[^}]*min-height: calc\(var\(--u-tap\) \+ 8px\);/);
  assert.match(acc, /\nhtml\[data-u-at="phone"\] \.u-set-col > \.u-set-sec > h2 \{\s*min-height: 40px;\s*\}/);
  // Every rule this adds for Add a provider is the guide's alone: none reaches Settings' `.u-set-col` or `.acx-add`.
  const loose = [...acc.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/^([^\n{}@/*][^{}]*)\{/gm)].map((m) => m[1].trim()).filter((sel) => /\.acx-add(?![\w-])/.test(sel) && !sel.split(",").every((s) => s.trim().startsWith(".onb ")));
  assert.deepEqual(loose, [], "an Add a provider rule outside the guide");
});

test("a harness stranded on a switched-off provider that runs on its own sign-in alone never offers the provider's settings (#35823 M2)", () => {
  // A harness a member added whose settings never reach the gateway, left on OpenRouter switched off: its cue says to
  // go back to its own sign-in, so the page's cue is up, and Open provider settings must not ride along.
  const openRouterOff = { ...api("openrouter", "openai_compatible", ["hermes"], "OpenRouter"), state: "off" };
  const settings = { OPENAI_BASE_URL: "https://example.invalid/v1" };
  assert.equal(H.ownSignInOnly("hermes", settings), true);
  const stranded = { mode: "api", provider: openRouterOff, name: "openrouter", explicit: true };
  assert.equal(H.offWords("hermes", "Hermes", stranded, null, settings), "Hermes can't run on an API provider or pill-router. Put it back on its own sign-in.");
  const page = readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8");
  assert.match(page, /return off\(\) && !stranded\(\) && a\.mode === "api" && a\.provider\?\.state === "off" \? str\(a\.provider\.name\) : "";/);
});

test("a sign-in's targets take a finger's 44px at every width, not only a phone's (the guide's Agent step on an iPad)", () => {
  const css = readFileSync(join(SRC, "design/accounts.css"), "utf8");
  const coarse = css.match(/@media \(pointer: coarse\) \{\n  \.acx :is\(a, button\)\.btn\.acx-go,[\s\S]*?\n\}/)?.[0] ?? "";
  for (const sel of [".acx :is(a, button).btn.acx-go", ".acx .acx-ask > .btn", ".acx .acx-code-row > .btn.acx-cp", ".acx .acx-open > label.fld", ".acx .psx > summary", ".acx .set.stfa > .btn"]) assert.ok(coarse.includes(sel), sel);
  assert.match(coarse, /height: 44px;/);
  assert.match(coarse, /min-height: 44px;/);
});

test("Antigravity speaks OpenAI-compatible and the Gemini API, as the hub has it, never Anthropic", () => {
  for (const name of ["antigravity", "Antigravity", "agy", "google-antigravity"]) {
    assert.equal(H.speaks(name, "openai_compatible"), true, name);
    assert.equal(H.speaks(name, "gemini"), true, name);
    assert.equal(H.speaks(name, "anthropic"), false, name);
  }
  assert.deepEqual(H.WIRES_FOR.antigravity, ["openai_compatible", "gemini"]);
  const gem = api("Gemini Direct", "gemini", ["antigravity"]);
  const compat = api("Compat", "openai_compatible", []);
  const anthropicOnly = api("Anthropic Only", "anthropic", ["antigravity"]);
  const names = H.apiProvidersFor("antigravity", [anthropicOnly, gem, compat, zen, legacyKey]).map((a) => a.name);
  assert.deepEqual(names, ["Compat", "Gemini Direct"]);
  // On an OpenAI-compatible provider it names: runs, nothing off.
  const onCompat = H.effectiveAuth("antigravity", [compat], { harnesses: { antigravity: { mode: "api", provider: "Compat" } } });
  assert.equal(onCompat.provider, compat);
  assert.equal(H.offWords("antigravity", "Antigravity", onCompat), "");
  // Named an Anthropic one: off, with its toggle's words.
  const onAnthropic = H.effectiveAuth("antigravity", [anthropicOnly], { harnesses: { antigravity: { mode: "api", provider: "Anthropic Only" } } });
  assert.equal(H.offWords("antigravity", "Antigravity", onAnthropic), "Anthropic Only can't run Antigravity. Choose another provider or switch to Account.");
});

test("a leased account's panel says only Via pill-router and its On switch: no caption about where the lease comes from", () => {
  const src = readFileSync(join(SRC, "settings/Auth.tsx"), "utf8");
  // The panel may also be given one account by name (an account's own page, Stage 3 U1-B1, R2-4); it takes no pill-router.
  assert.match(src, /export function AccountPanel\(props: \{\s*harness: string;\s*label: string;\s*accounts: Row\[\];\s*\/\*\*/);
  // Inside the leased block (its On switch is a row of the panel's ledger, Wave C #13007): the switch's refusal alone.
  // Manage account beside it, where the page can open the account's own page (#32222).
  assert.match(src, /<Show when=\{isLeased\(a\(\)\)\}>\s*<Why why=\{onOff\.why\(\)\} \/>\s*\{\/\*[^*]*\*\/\}\s*<Show when=\{props\.onManageAccount\}>\s*<div class="u-set-foot acx-acts">\{manage\(props\.label\)\}<\/div>\s*<\/Show>\s*<\/Show>/);
  assert.ok(!src.includes("acx-lease"), "no lease caption under the leased account");
  assert.ok(!/grant broker|pill-router tab/.test(src.replace(/\/\/.*$|\{\/\*[\s\S]*?\*\/\}/gm, "")), "no internal names in the panel's words");
  const page = readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8");
  assert.match(page, /<AccountPanel harness=\{props\.harness\} label=\{props\.label\} accounts=\{props\.accounts\} onManageAccount=\{manageAccount\} \/>/);
});

test("Antigravity is described as Google's coding agent, beside Anthropic's and OpenAI's", () => {
  const src = readFileSync(join(SRC, "settings/Settings.tsx"), "utf8");
  assert.match(src, /name: "antigravity", label: "Antigravity", desc: "Google's coding agent\."/);
  assert.ok(!src.includes("on an Antigravity plan"));
});

test("signing out says what goes with it: the sign-in and models, and each banked reset", () => {
  assert.equal(H.signOutLead(0), "Its sign-in and models are removed.");
  assert.equal(H.signOutLead(1), "Its sign-in and models are removed. 1 banked reset goes with it.");
  assert.equal(H.signOutLead(3), "Its sign-in and models are removed. 3 banked resets go with it.");
  for (const n of [0, 1, 3]) assert.ok(!/[·—–]/.test(H.signOutLead(n)));
});

test("the hub's answer is read again when what it depends on changes, and not for what it doesn't", () => {
  const k = H.authKey([claudeMax, zen], null);
  assert.equal(H.authKey([zen, { ...claudeMax, windows: [{ used: 0.5 }] }], null), k, "usage and order change nothing");
  assert.notEqual(H.authKey([{ ...claudeMax, state: "sign_in" }, zen], null), k);
  assert.notEqual(H.authKey([claudeMax, { ...zen, api: { ...zen.api, harnesses: ["opencode"] } }], null), k);
  assert.notEqual(H.authKey([claudeMax, zen], { harnesses: { codex: { mode: "account" } } }), k);
});

test("a harness's row says Signed in, Sign in again, API and its provider, or Not set up", () => {
  const words = (auth) => H.authWords(auth).words;
  assert.equal(words(H.effectiveAuth("claude-code", [claudeMax], null)), "Signed in");
  // Signed in once (a credential kept) and lapsed: Sign in again, a fault. Never signed in: not set up, no fault.
  const lapsed = { ...oldClaude, credential: "stored" };
  assert.deepEqual(H.authWords(H.effectiveAuth("claude-code", [lapsed], null)), { words: "Sign in again", bad: true });
  assert.deepEqual(H.authWords(H.effectiveAuth("claude-code", [oldClaude], null)), { words: "Not set up", bad: false });
  assert.deepEqual(H.authWords(H.effectiveAuth("claude-code", [{ ...oldClaude, plan: "Max" }], null)), { words: "Sign in again", bad: true });
  assert.equal(words(H.effectiveAuth("claude-code", [zen], null)), "API: OpenCode Zen");
  assert.equal(words(H.effectiveAuth("antigravity", [], null)), "Not set up");
  assert.equal(words(H.effectiveAuth("codex", [], { harnesses: { codex: { mode: "account" } } })), "Not set up");
  assert.equal(H.runnable(H.effectiveAuth("claude-code", [claudeMax], null)), true);
  assert.equal(H.runnable(H.effectiveAuth("claude-code", [oldClaude], null)), false);
  assert.equal(H.runnable(H.effectiveAuth("pi", [router], null)), true);
  assert.equal(H.runnable({ mode: "none" }), false);
});

test("a leased Antigravity account reads as ready: Via pill-router, never Sign in again, and first over a sign-in held before", () => {
  const leased = { name: "pill-router-antigravity", kind: "sign_in", provider: "google-antigravity", state: "ok", leased: true, credential: "" };
  const stale = { ...ag, state: "sign_in" };
  assert.equal(H.isLeased(leased), true);
  assert.equal(H.isLeased(ag), false);
  assert.equal(H.signInOf("antigravity", [stale, leased]).name, "pill-router-antigravity");
  const auth = H.effectiveAuth("antigravity", [stale, leased], null);
  assert.deepEqual(H.authWords(auth), { words: "Via pill-router", bad: false });
  assert.equal(H.runnable(auth), true);
  assert.deepEqual(H.authWords(H.effectiveAuth("antigravity", [{ ...leased, state: "off" }], null)), { words: "Off", bad: false });
  // The hub's answer names it.
  const fromHub = H.authOf("antigravity", [stale, leased], null, { antigravity: { mode: "account", account: "pill-router-antigravity" } });
  assert.equal(fromHub.account.name, "pill-router-antigravity");
  assert.equal(H.authWords(fromHub).words, "Via pill-router");
  // Switching to an API provider and back is the same command as ever.
  assert.deepEqual(H.setAuthArgs("antigravity", "api", "surplus"), { harness: "antigravity", mode: "api", provider: "surplus" });
  assert.deepEqual(H.setAuthArgs("antigravity", "account"), { harness: "antigravity", mode: "account" });
});

test("a leased row pill-router takes the place of is hidden; one still shown is the Antigravity broker, Via pill-router", () => {
  const leased = { name: "pill-router-antigravity", kind: "sign_in", provider: "google-antigravity", state: "ok", leased: true };
  const leasing = { url: "http://127.0.0.1:8317", enabled: true, status: { ok: true, antigravity_broker: true } };
  const onRouter = { mode: "pill_router", explicit: true };
  const onAccount = { mode: "account", account: leased, explicit: true };
  assert.equal(H.LEASED_PROVIDER_LABEL, "Antigravity broker");
  assert.ok(H.isLeasedSuperseded(leased, leasing, onRouter));
  // Shown: no pill-router, one switched off, one that leases no account (or has not answered yet), Antigravity on its
  // own account, and any row that is not leased.
  assert.ok(!H.isLeasedSuperseded(leased, null, onRouter));
  assert.ok(!H.isLeasedSuperseded(leased, undefined, onRouter));
  assert.ok(!H.isLeasedSuperseded(leased, { ...leasing, enabled: false }, onRouter));
  assert.ok(!H.isLeasedSuperseded(leased, { ...leasing, status: { ok: true, antigravity_broker: false } }, onRouter));
  assert.ok(!H.isLeasedSuperseded(leased, { ...leasing, status: null }, onRouter));
  assert.ok(!H.isLeasedSuperseded(leased, leasing, onAccount));
  assert.ok(!H.isLeasedSuperseded(leased, leasing, { mode: "none" }));
  assert.ok(!H.isLeasedSuperseded(ag, leasing, onRouter));
  assert.ok(!H.isLeasedSuperseded(null, leasing, onRouter));
  // A pill-router with no word on `enabled` is on, as the record reads it.
  const { enabled: _, ...noWord } = leasing;
  assert.ok(H.isLeasedSuperseded(leased, noWord, onRouter));

  const src = readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8");
  // Neither listed in Providers nor counted among Models' faults.
  assert.match(src, /\.filter\(\(a\) => !isLeasedSuperseded\(a, pr\(\), d\.authOf\("antigravity"\)\)\)/);
  assert.match(src, /if \(isLeasedSuperseded\(a, input\.pillRouter, input\.authOf\("antigravity"\)\)\) continue;/);
  // Shown, it is the Antigravity broker in the list and the bar's title alike, and says Via pill-router (or Off).
  assert.match(src, /name=\{isApiProvider\(a\(\)\) \? str\(a\(\)\.name\) : isLeased\(a\(\)\) \? LEASED_PROVIDER_LABEL : providerLabel\(a\(\)\)\}/);
  assert.match(src, /isLeased\(a\) \? LEASED_PROVIDER_LABEL : namedAsProvider/);
  assert.match(src, /if \(isLeased\(a\)\) return \{ value: a\.state === "off" \? "Off" : LEASED_WORDS, fault: false \};/);
});

test("Settings' account panel offers no sign-in, sign-out or model refresh for a leased account, only its On switch", () => {
  const src = readFileSync(join(SRC, "settings/Auth.tsx"), "utf8");
  assert.match(src, /if \(isLeased\(a\)\) return \{ line: a\.state === "off" \? "Off" : LEASED_WORDS \}/);
  assert.match(src, /<Show when=\{!isLeased\(a\(\)\) && hadSignIn\(a\(\)\)\}>\s*<div class="u-set-foot acx-acts">/);
  // A leased account's models are never refreshed: on its own page (its one model list, #32222) as before in the panel.
  assert.match(readFileSync(join(SRC, "settings/Harnesses.tsx"), "utf8"), /discovers=\{accountDiscovers\(acct\(\)\) && !isLeased\(acct\(\)\)\}/);
  // The same On switch an API provider has, sending account.turn_on / account.turn_off.
  assert.match(src, /<Show when=\{account\(\) && isLeased\(account\(\)!\) \? account\(\) : undefined\}>\s*\{\(a\) => <Fact name="On" trail=\{<RowSwitch checked=\{a\(\)\.state !== "off"\} label=\{`\$\{props\.label\} on`\}[^>]*onCheckedChange=\{\(on: boolean\) => switchTo\(on\)\} \/>\} \/>\}/);
  assert.match(src, /onOffArgs\(a, on\)/);
});

test("a leased Antigravity account switched off reads Off and runs nothing; on again, Via pill-router", () => {
  const leased = { name: "pill-router-antigravity", kind: "sign_in", provider: "google-antigravity", state: "ok", leased: true, credential: "" };
  const off = { ...leased, state: "off" };
  assert.deepEqual(H.onOffArgs(leased, false), { name: "account.turn_off", args: { account: "pill-router-antigravity" } });
  assert.deepEqual(H.onOffArgs(off, true), { name: "account.turn_on", args: { account: "pill-router-antigravity" } });
  const offAuth = H.effectiveAuth("antigravity", [off], null);
  assert.equal(offAuth.account.name, "pill-router-antigravity");
  assert.deepEqual(H.authWords(offAuth), { words: "Off", bad: false });
  const onAuth = H.effectiveAuth("antigravity", [leased], null);
  assert.deepEqual(H.authWords(onAuth), { words: "Via pill-router", bad: false });
  // The hub's answer for each reads the same.
  const hub = { antigravity: { mode: "account", account: "pill-router-antigravity" } };
  assert.equal(H.authWords(H.authOf("antigravity", [off], null, hub)).words, "Off");
  assert.equal(H.authWords(H.authOf("antigravity", [leased], null, hub)).words, "Via pill-router");
});

test("the picker offers the providers a harness can run on: Anthropic for Claude Code, OpenAI's Responses for Codex, any for the rest", () => {
  const accounts = [claudeMax, router, zen, legacyKey, api("Both", "anthropic", [])];
  assert.deepEqual(H.apiProvidersFor("claude-code", accounts).map((a) => a.name), ["Both", "Zen"]);
  assert.deepEqual(H.apiProvidersFor("codex", accounts).map((a) => a.name), ["Acme Router"]);
  assert.deepEqual(H.apiProvidersFor("pi", accounts).map((a) => a.name), ["Acme Router", "Both", "Zen"]);
  assert.equal(H.providerLabel(zen), "OpenCode Zen");
  assert.equal(H.accountLabel(oldClaude), "Claude");
  assert.equal(H.accountLabel(ag), "Antigravity");
  assert.equal(H.accountLabel(zen), "OpenCode Zen");
});

test("choosing sends harness.set_auth: an account only where a harness has one, a provider always named", () => {
  assert.deepEqual(H.setAuthArgs("claude-code", "account"), { harness: "claude-code", mode: "account" });
  assert.deepEqual(H.setAuthArgs("codex", "api", "Acme Router"), { harness: "codex", mode: "api", provider: "Acme Router" });
  assert.equal(H.setAuthArgs("codex", "api"), null, "API with no provider sends nothing");
  assert.equal(H.setAuthArgs("pi", "account"), null, "an API-only harness has no account");
  assert.deepEqual(H.setAuthArgs("opencode", "account"), { harness: "opencode", mode: "account" }, "OpenCode has an account of its own");
});

test("Muse Code runs on its own sign-in or an OpenAI-compatible provider, never one of another wire", () => {
  const listing = api("Lists Muse", "openai_compatible", ["muse", "opencode"]);
  const anthropic = api("Anthropic wire", "anthropic", ["muse"]);
  const accounts = [listing, anthropic, zen, router];
  for (const h of ["muse", "Muse Code", "muse@1.2"]) {
    assert.ok(!H.gatewayUnreachable(h) && !H.ownSignInOnly(h) && !H.accountAlone(h), h);
    assert.deepEqual(H.apiProvidersFor(h, accounts), [router, listing], h);
    assert.ok(H.speaks(h, "openai_compatible") && !H.speaks(h, "anthropic") && !H.speaks(h, "gemini"), h);
  }
  for (const h of ["claude-code", "codex", "opencode", "pi", "antigravity", "my-harness"]) assert.ok(!H.gatewayUnreachable(h), h);
  // Listed by an OpenAI-compatible provider, with no sign-in at the hub: on it, as the hub has it.
  assert.deepEqual(H.effectiveAuth("muse", accounts, null), { mode: "api", provider: listing, name: "Lists Muse", explicit: false });
  // Listed by none: the sign-in its nodes keep.
  assert.deepEqual(H.effectiveAuth("muse", [anthropic, zen, router], null), { mode: "none" });
  // Choosing: its own sign-in, or an OpenAI-compatible provider.
  assert.deepEqual(H.setAuthArgs("muse", "account"), { harness: "muse", mode: "account" });
  assert.deepEqual(H.setAuthArgs("muse", "api", "Lists Muse"), { harness: "muse", mode: "api", provider: "Lists Muse" });
  // On a provider of another wire (or one gone): stays on API with none, said as for any harness.
  const stranded = H.effectiveAuth("muse", accounts, { harnesses: { muse: { mode: "api", provider: "Anthropic wire" } } });
  assert.deepEqual(stranded, { mode: "api", provider: null, name: "Anthropic wire", explicit: true });
  assert.equal(H.offWords("muse", "Muse Code", stranded), "Anthropic wire can't run Muse Code. Choose another provider or switch to Account.");
  assert.equal(H.offWords("muse", "Muse Code", H.effectiveAuth("muse", accounts, { harnesses: { muse: { mode: "api" } } })), "No API provider is set. Choose a provider or switch to Account.");
  // Back on its account from an API provider or pill-router: one tap, as for Codex.
  for (const mode of ["api", "pill_router"]) {
    const routing = { harnesses: { muse: mode === "api" ? { mode, provider: "Lists Muse" } : { mode } } };
    assert.notEqual(H.effectiveAuth("muse", accounts, routing).mode, "account", mode);
    assert.deepEqual(H.setAuthArgs("muse", "account"), { harness: "muse", mode: "account" }, mode);
    assert.deepEqual(H.effectiveAuth("muse", accounts, { harnesses: { muse: { mode: "account" } } }), { mode: "account", account: null, explicit: true }, mode);
  }
  assert.equal(H.offWords("muse", "Muse Code", H.effectiveAuth("muse", accounts, { harnesses: { muse: { mode: "api", provider: "Lists Muse" } } })), "");
  assert.equal(H.offWords("muse", "Muse Code", { mode: "none" }), "");
  // A harness a member added may go back to its own sign-in too, over a provider that lists it.
  const mine = api("Mine", "anthropic", ["my-harness"]);
  assert.equal(H.effectiveAuth("my-harness", [mine], null).name, "Mine");
  assert.deepEqual(H.setAuthArgs("my-harness", "account"), { harness: "my-harness", mode: "account" });
  assert.deepEqual(H.effectiveAuth("my-harness", [mine], { harnesses: { "my-harness": { mode: "account" } } }), { mode: "none" });
  // On API providers alone: no sign-in of its own.
  assert.ok(H.apiOnly("pi") && H.setAuthArgs("pi", "account") === null);
  assert.ok(!H.apiOnly("opencode") && H.accountCapable("opencode"), "OpenCode signs in at the hub");
});

test("a harness a member added whose settings never reach the gateway runs on its own sign-in alone, as the hub has it", () => {
  const script = { "env.MY_AGENT_MODE": "local" };
  const gateway = { "env.MODELS_AT": "{address}", "env.MODEL_KEY": "{token}" };
  const tokenOnly = { "env.MODEL_KEY": "{token}" };
  // Settings that never name the gateway: own sign-in only.
  assert.ok(H.settingsUnreachable("my-script", script));
  assert.ok(H.ownSignInOnly("my-script", script));
  // Settings that name it (either part), none at all, or none known: it may run on an API provider.
  for (const settings of [gateway, tokenOnly, {}, undefined, null]) {
    assert.ok(!H.settingsUnreachable("my-script", settings), JSON.stringify(settings));
    assert.ok(!H.ownSignInOnly("my-script", settings), JSON.stringify(settings));
  }
  // Harnesses pill ships are never judged by their settings, Muse Code among them.
  for (const h of ["claude-code", "codex", "antigravity", "opencode", "pi", "muse", "Muse Code"]) assert.ok(!H.settingsUnreachable(h, script) && !H.ownSignInOnly(h, script), h);
  // Stranded on API with none (its provider was removed): the way back, never a provider to pick.
  const back = "My script can't run on an API provider or pill-router. Put it back on its own sign-in.";
  const stranded = H.effectiveAuth("my-script", [], { harnesses: { "my-script": { mode: "api" } } });
  assert.equal(H.offWords("my-script", "My script", stranded, null, script), back);
  assert.equal(H.offWords("my-script", "My script", { mode: "pill_router", explicit: true }, null, script), back);
  assert.deepEqual(H.setAuthArgs("my-script", "account"), { harness: "my-script", mode: "account" });
  // One that reaches the gateway, stranded the same way: choose a provider, as ever.
  assert.equal(H.offWords("my-script", "My script", stranded, null, gateway), "No API provider is set. Choose a provider.");
  // On its own sign-in: nothing to say.
  assert.equal(H.offWords("my-script", "My script", { mode: "none" }, null, script), "");
});

test("one sign-in a provider: signing in again signs the same account in, the first is added under the provider's name", () => {
  const sub = { id: "claude", format: "messages", address: "https://api.anthropic.com" };
  assert.deepEqual(H.signInSteps("claude-code", [oldClaude, zen], sub), [{ name: "account.sign_in", args: { account: "Claude Max" } }]);
  const first = H.signInSteps("claude-code", [zen], sub);
  assert.deepEqual(first.map((s) => s.name), ["account.add", "account.sign_in"]);
  assert.deepEqual(first[0].args, { name: "claude", provider: "claude", kind: "sign_in", format: "messages", address: "https://api.anthropic.com", serves: { kind: "any" }, models: {} });
  assert.deepEqual(first[1].args, { account: "claude" });
  // The provider's name taken by another account: the next free one.
  assert.equal(H.signInSteps("codex", [api("codex", "openai_compatible", [])], { id: "codex", format: "responses", address: "x" })[0].args.name, "codex-2");
  assert.equal(H.signInName("claude", [{ name: "claude" }, { name: "claude-2" }]), "claude-3");
});

/** Every source file of the app, read as text. */
function sources(dir = SRC) {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) return n === "vendor" ? [] : sources(p);
    return /\.(ts|tsx)$/.test(n) ? [[p, readFileSync(p, "utf8")]] : [];
  });
}

test("no removed command is sent from anywhere in the app, and no tab or screen is called Accounts", () => {
  const all = sources();
  for (const name of H.REMOVED_COMMANDS) {
    const hits = all.filter(([p, text]) => !p.endsWith("harnessAuth.ts") && text.includes(`"${name}"`)).map(([p]) => p);
    assert.deepEqual(hits, [], `${name} is still sent`);
  }
  const shown = all.filter(([p, text]) => /openSystem\("Accounts"|"Open Accounts"|Add a provider in Accounts/.test(text) && !p.endsWith("tabs.ts")).map(([p]) => p);
  assert.deepEqual(shown, []);
  assert.ok(!all.some(([p]) => /settings\/Accounts\.tsx$/.test(p)), "Accounts.tsx is gone");
});

test("no mid-dot, em dash or en dash in the words of a harness's auth, its page or its resets", () => {
  const files = ["settings/harnessAuth.ts", "settings/Harnesses.tsx", "settings/Auth.tsx", "settings/Resets.tsx", "settings/tabs.ts", "settings/PillRouter.tsx"];
  for (const f of files) {
    // What is shown: string literals and JSX text, not comments.
    const text = readFileSync(join(SRC, f), "utf8").replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
    const bad = text.split("\n").filter((l) => /[·—–]/.test(l));
    assert.deepEqual(bad, [], f);
  }
  const words = [
    ...["claude-code", "codex", "antigravity", "pi"].map((h) => H.authWords(H.effectiveAuth(h, [claudeMax, oldClaude, zen, router], null)).words),
    H.authWords({ mode: "api", provider: null, name: "x", explicit: true }).words,
    ...[null, { url: "u", enabled: false }, { url: "u", status: { ok: false, data_plane_protected: true } }, { url: "u", status: { ok: false } }].flatMap((pr) => [
      H.authWords({ mode: "pill_router", explicit: true }, pr).words,
      H.offWords("codex", "Codex", { mode: "pill_router", explicit: true }, pr),
      H.offWords("pi", "Pi", { mode: "pill_router", explicit: true }, pr),
      H.pillRouterMeta(pr).words,
    ]),
    H.probeWords({ status: { ok: true, version: "0.2.0", antigravity_broker: true, data_plane_protected: false }, models: [{}, {}] }).words,
    ...["codex", "pi"].map((h) => H.offWords(h, h, { mode: "api", provider: { ...api("OpenRouter", "openai_compatible", [h]), state: "off" }, name: "OpenRouter", explicit: true })),
    H.routerUrlProblem("http://my-server:8317"),
    H.routerRefusal("re-enter pill-router's API key (or set clear_key) when changing its address", ""),
  ];
  for (const w of words) assert.ok(!/[·—–]/.test(w), w);
});

// ------------------------------------------------------------ pill-router

const PR = {
  url: "http://127.0.0.1:8317",
  enabled: true,
  has_key: false,
  status: { ok: true, checked_at: 1, version: "0.2.0", antigravity_broker: true, data_plane_protected: false },
  models: {
    "gpt-6-sol": { id: "gpt-6-sol", wires: ["openai_responses"], enabled: true },
    "claude-opus-5-5": { id: "claude-opus-5-5", wires: ["anthropic", "openai_chat"], enabled: false, available: false },
  },
};
const onRouter = { mode: "pill_router", explicit: true };

test("pill-router is a way in the member chooses: routed, said by the hub, and never fallen back to", () => {
  const routing = { harnesses: { codex: { mode: "pill_router" } } };
  assert.deepEqual(H.routeOf(routing, "Codex"), { mode: "pill_router" });
  assert.deepEqual(H.effectiveAuth("codex", [codexIn], routing), onRouter, "chosen, it wins over a sign-in");
  assert.deepEqual(H.authFromHub("pi", [], null, { pi: { mode: "pill_router" } }), onRouter);
  assert.deepEqual(H.authOf("pi", [], null, { pi: { mode: "pill_router" } }), onRouter);
  // Not chosen: never, whatever pill-router is connected.
  assert.equal(H.effectiveAuth("codex", [codexIn], null).mode, "account");
  assert.deepEqual(H.setAuthArgs("codex", "pill_router"), { harness: "codex", mode: "pill_router" });
  assert.deepEqual(H.setAuthArgs("opencode", "pill_router"), { harness: "opencode", mode: "pill_router" });
  assert.deepEqual(H.setAuthArgs("muse", "pill_router"), { harness: "muse", mode: "pill_router" }, "Muse Code reaches it over OpenAI's Responses API");
});

test("which harnesses may be put on pill-router", () => {
  for (const h of ["claude-code", "Claude Code", "codex", "opencode", "pi", "antigravity", "agy", "muse", "Muse Code"]) assert.ok(H.pillRouterCapable(h), h);
  for (const h of ["my-harness"]) assert.ok(!H.pillRouterCapable(h), h);
});

test("a harness on pill-router runs while it is connected and on, and says so in plain words", () => {
  assert.ok(H.runnable(onRouter, PR));
  assert.ok(!H.runnable(onRouter, null));
  assert.ok(!H.runnable(onRouter, { ...PR, enabled: false }));
  assert.deepEqual(H.authWords(onRouter, PR), { words: "pill-router", bad: false });
  assert.deepEqual(H.authWords(onRouter, null), { words: "pill-router: Not connected", bad: true });
  assert.deepEqual(H.authWords(onRouter, { ...PR, enabled: false }), { words: "pill-router: Off", bad: true });
  assert.deepEqual(H.authWords(onRouter, { ...PR, status: { ok: false, data_plane_protected: true } }), { words: "pill-router: Key needed", bad: true });
  assert.deepEqual(H.authWords(onRouter, { ...PR, status: { ok: false } }), { words: "pill-router: Unreachable", bad: true });
  assert.equal(H.offWords("codex", "Codex", onRouter, PR), "");
  assert.match(H.offWords("codex", "Codex", onRouter, null), /isn't connected.*switch to Account or an API provider/);
  assert.match(H.offWords("pi", "Pi", onRouter, { ...PR, enabled: false }), /is off.*choose an API provider/);
  assert.equal(H.offWords("muse", "Muse Code", onRouter, PR), "", "Muse Code runs on pill-router too");
  assert.match(H.offWords("muse", "Muse Code", onRouter, null), /isn't connected.*switch to Account or an API provider/);
});

test("pill-router's row says how it stands; a look says what answered", () => {
  assert.deepEqual(H.pillRouterMeta(PR), { words: "1 model", bad: false }, "the models left on");
  assert.deepEqual(H.pillRouterMeta({ ...PR, models: {} }), { words: "Connected", bad: false });
  assert.deepEqual(H.pillRouterMeta({ ...PR, enabled: false }), { words: "Off", bad: false });
  assert.deepEqual(H.pillRouterMeta({ url: "u" }), { words: "Checking", bad: false });
  assert.deepEqual(H.pillRouterMeta({ ...PR, status: { ok: false, data_plane_protected: true } }), { words: "Key needed", bad: true });
  assert.deepEqual(H.pillRouterMeta({ ...PR, status: { ok: false } }), { words: "Unreachable", bad: true });
  assert.deepEqual(H.probeWords({ status: PR.status, models: [{}, {}] }), { words: "Reachable, version 0.2.0, 2 models, Antigravity broker, Open", bad: false });
  assert.deepEqual(H.probeWords({ status: { ok: false, cause: "pill-router requires an API key" } }), { words: "pill-router needs an API key", bad: true }, "said as routerRefusal says it");
  assert.deepEqual(H.pillRouterModels(PR).map((m) => m.id), ["claude-opus-5-5", "gpt-6-sol"]);
  assert.deepEqual(H.wireTags(PR.models["claude-opus-5-5"]), ["Anthropic", "Chat"]);
  assert.deepEqual(H.wireTags({ wires: ["openai_responses", "antigravity_grant", "later"] }), ["Responses", "Antigravity"]);
});

test("the hub's auth is read again when pill-router connects, moves, turns on or off or changes key; never for a sync", () => {
  const base = H.authKey([codexIn], null, PR);
  assert.equal(H.authKey([codexIn], null, { ...PR }), base);
  assert.equal(H.authKey([codexIn], null), H.authKey([codexIn], null, null), "none connected: as before");
  for (const changed of [null, { ...PR, enabled: false }, { ...PR, has_key: true }, { ...PR, url: "https://router.example" }]) {
    assert.notEqual(H.authKey([codexIn], null, changed), base, JSON.stringify(changed));
  }
  // The hub's harness_auth reads none of a sync: a five-minute look changes nothing here.
  for (const synced of [
    { ...PR, status: { ...PR.status, checked_at: 2 } },
    { ...PR, status: { ok: false, cause: "pill-router did not answer in time" } },
    { ...PR, models: { ...PR.models, "gpt-6-sol": { ...PR.models["gpt-6-sol"], enabled: false, available: false } } },
  ]) {
    assert.equal(H.authKey([codexIn], null, synced), base, JSON.stringify(synced));
  }
});

test("a pill-router address is checked as the hub checks it (proto api.rs check_pill_router_url)", () => {
  for (const good of [
    "https://router.example.com",
    " https://router.example.com/base/ ",
    "HTTPS://Router.Example:8443/",
    "http://127.0.0.1:8317",
    "http://127.0.0.1:8317/",
    "http://localhost:8317",
    "http://router.localhost",
    "http://[::1]:8317",
    "http://10.0.0.5:8317",
    "http://172.16.4.2",
    "http://192.168.1.2/",
    "http://[fd12:3456::1]:8317",
    "http://100.64.0.1:8317",
    "http://100.127.255.254",
    "http://box.tail1234.ts.net:8317",
    "http://router.tail",
  ]) {
    assert.equal(H.routerUrlProblem(good), "", good);
  }
  for (const bad of [
    "",
    "   ",
    "router.example.com",
    "127.0.0.1:8317",
    "ftp://router.example.com",
    "ws://127.0.0.1:8317",
    "http://router.example.com",
    "http://my-server:8317",
    "http://router.local:8317",
    "http://8.8.8.8",
    "http://100.128.0.1",
    "http://172.32.0.1",
    "http://[2001:db8::1]",
    "https://user:pw@router.example.com",
    "http://token@127.0.0.1:8317",
    "https://router.example.com/?key=v",
    "https://router.example.com#frag",
    "https://router .example.com",
    "https://router.example.com/a\nb",
    "https://router.example.com\t/x",
    "https://",
    "https:///path",
    "https://:8443",
    "https://router.example.com:",
    "https://router.example.com:0",
    "https://router.example.com:65536",
    "https://router.example.com:84a3",
    "https://[::1",
    "https://[not-ipv6]:80",
    "https://[::1]x",
    "https://::1",
    "not a url",
    "https://.",
    "https://-",
    "http://.tail",
    "http://.localhost",
    "https://a..b",
    "https://router.example.",
    "http://router..tail",
    `https://router.example/${"a".repeat(2048)}`,
  ]) {
    assert.notEqual(H.routerUrlProblem(bad), "", JSON.stringify(bad));
  }
  // Said plainly, and never back: a user name, password or key typed in it.
  assert.equal(H.routerUrlProblem("http://my-server:8317"), "Use https://, or http:// only on this machine, your private network or your tailnet");
  assert.equal(H.routerUrlProblem("https://user:s3cr3t@router.example"), "Leave the user name and password out of the address");
  assert.equal(H.routerUrlProblem("https://router.example:0"), "Use a port from 1 to 65535");
  for (const bad of ["https://user:s3cr3t@router.example", "https://router.example.com/?key=sk-s3cr3t", "http://router.example.com/#sk-s3cr3t"]) {
    assert.ok(!/s3cr3t|user:|key=/.test(H.routerUrlProblem(bad)), bad);
  }
});

test("the hub's words about pill-router are said plainly, the same on the connect page and pill-router's page", () => {
  const cases = [
    ["`http://my-server:8317` is not an address pill-router can be reached at: plain http:// is only for this machine, a private network or the tailnet (100.64.0.0/10, *.ts.net, *.tail): use https://", "Use https://, or http:// only on this machine, your private network or your tailnet"],
    ["the address given is not an address pill-router can be reached at: it carries no user name or password", "Leave the user name and password out of the address"],
    ["`https://router.example:0` is not an address pill-router can be reached at: its port is not a port", "Use a port from 1 to 65535"],
    ["re-enter pill-router's API key (or set clear_key) when changing its address", "Paste the key again, or clear it, to move to a new address"],
    ["pill-router rejected the API key", "pill-router turned this key down"],
    ["pill-router requires an API key for /v1/models", "pill-router needs an API key"],
    ["pill-router could not be reached at its address", "Nothing answered at this address"],
    ["pill-router did not answer in time", "pill-router didn't answer in time"],
    ["pill-router answered 302 with a redirect, which the hub never follows: give the address it answers at", "pill-router sent a redirect. Give the address it answers at."],
    ["the server at this address is not pill-router (its /v1/capabilities names another service)", "Something other than pill-router answers at this address"],
    ["pill-router answered /v1/capabilities with JSON the hub cannot read", "pill-router answered in a way the hub can't read"],
    ["pill-router answered 500 at /v1/capabilities", "pill-router answered in a way the hub can't read"],
    // A failed TLS handshake, by its class, as the hub says each (`pill_router::tls_refused`).
    [
      "pill-router's TLS certificate was not trusted (UnknownIssuer): add its CA to the system certificates on the hub's machine and restart the hub, or use http:// on a private network",
      "pill-router's certificate isn't trusted. Add its CA to the system certificates on the hub's machine and restart the hub, or use http:// on a private network.",
    ],
    [
      "pill-router's TLS certificate does not match this address (NotValidForName): use a certificate whose subjectAltName lists this host or IP",
      "pill-router's certificate isn't for this address. Use one whose subjectAltName lists this host or IP.",
    ],
    [
      "pill-router's TLS certificate is a CA certificate, not a server certificate (CaUsedAsEndEntity): serve a leaf certificate (CA:FALSE) signed by that CA",
      "pill-router shows a CA certificate as its own. Serve a server certificate signed by that CA.",
    ],
    ["pill-router's TLS certificate is expired or not yet valid: renew the certificate on pill-router", "pill-router's certificate has expired or isn't valid yet. Renew it on pill-router."],
    [
      "pill-router did not speak TLS at this https:// address: use http:// on this machine, a private network, or your tailnet",
      "Nothing speaks TLS at this https:// address. Use http:// on this machine, your private network or your tailnet.",
    ],
    ["pill-router's TLS handshake failed: invalid peer certificate: BadSignature", "pill-router's TLS handshake failed. Check its certificate, or use http:// on a private network."],
    // The lease's own, with the broker's address before it.
    [
      "pill-router at https://router.example: pill-router's TLS certificate was not trusted (UnknownIssuer): add its CA to the system certificates on the hub's machine and restart the hub, or use http:// on a private network",
      "pill-router's certificate isn't trusted. Add its CA to the system certificates on the hub's machine and restart the hub, or use http:// on a private network.",
    ],
    // The broker's own when nothing answered, or not in time (`grant_broker.rs`), its address taken off.
    ["pill-router at https://pill-router.tail:8443 cannot be reached: client error (Connect)", "Nothing answered at pill-router's address"],
    ["pill-router at https://pill-router.tail:8443 did not answer within 30 s", "pill-router didn't answer in time"],
    // Off, or moved while a lease was asked for (`grants::stale_lease`): all three causes, never only "off".
    ["pill-router is switched off: turn it on in Settings → Harnesses", "pill-router is off"],
    ["pill-router was changed, switched off or disconnected while the lease was asked for", "pill-router was changed, switched off or disconnected"],
  ];
  for (const [hub, plain] of cases) {
    assert.equal(H.routerRefusal(hub, "Fallback"), plain, hub);
    assert.equal(H.probeWords({ status: { ok: false, cause: hub } }).words, plain, hub);
    assert.ok(!/[`{}]|\/v1\/|JSON|clear_key|[·—–]/.test(plain), plain);
  }
  assert.equal(H.routerRefusal("account.add: `x_y` is bad {json}", "Not changed"), "Not changed", "developer words never shown");
  assert.equal(H.routerRefusal("", "Not changed"), "Not changed");
  // routerWords: the same words for the ones it knows, "" for any other (no fallback of plainWords's).
  for (const [hub, plain] of cases) assert.equal(H.routerWords(hub), plain, hub);
  assert.equal(H.routerWords("Second Laptop is offline."), "");
  assert.equal(H.routerWords("the account it was on is switched off"), "", "another thing switched off is not pill-router");
});

// The Desk says a turn a lease from pill-router stopped as these screens say pill-router's words (thread/deskState.ts),
// here too, as desk-band-status.test.mjs (which starts a browser) is not in the browser-free run.
test("the Desk band says a lease pill-router could not be asked for as pill-router's page says it, never Stopped", async () => {
  const D = await load("thread/deskState");
  const failed = (reason) => ({ last_turn: { how: "failed", reason } });
  const at = "https://pill-router.tail:8443";
  const lease = (cause) => `Antigravity's account could not be leased: ${cause} (asked 3 times over 6s)`;
  for (const cause of [
    `pill-router at ${at}: pill-router's TLS certificate was not trusted (UnknownIssuer): add its CA to the system certificates on the hub's machine and restart the hub, or use http:// on a private network`,
    `pill-router at ${at}: pill-router's TLS certificate does not match this address (NotValidForName): use a certificate whose subjectAltName lists this host or IP`,
    `pill-router at ${at}: pill-router's TLS certificate is a CA certificate, not a server certificate (CaUsedAsEndEntity): serve a leaf certificate (CA:FALSE) signed by that CA`,
    `pill-router at ${at} cannot be reached: client error (Connect)`,
    `pill-router at ${at} did not answer within 30 s`,
  ]) {
    const said = D.deskStatus("error", undefined, failed(lease(cause)));
    assert.equal(said, H.routerRefusal(cause, ""), cause);
    assert.notEqual(said, "Stopped", cause);
  }
  assert.equal(D.deskStatus("error", undefined, failed("The model timed out")), "Stopped");
});

test("Change connection sends what changed, and waits for the key again before a move with a key kept", () => {
  const keyed = { url: "http://127.0.0.1:8317", has_key: true };
  const open = { url: "http://127.0.0.1:8317", has_key: false };
  const c = (url, key = "", clear = false) => ({ url, key, clear });
  // The five changes the hub takes, each sent as it is.
  assert.deepEqual(H.changeRouterArgs(open, c("https://router.example")), { url: "https://router.example" }, "address only, no key kept");
  assert.deepEqual(H.changeRouterArgs(keyed, c("http://127.0.0.1:8317", " sk-new ")), { key: "sk-new" }, "key only");
  assert.deepEqual(H.changeRouterArgs(keyed, c("http://127.0.0.1:8317", "", true)), { clear_key: true }, "clear only");
  assert.deepEqual(H.changeRouterArgs(keyed, c(" https://router.example ", "sk-new")), { url: "https://router.example", key: "sk-new" }, "address and key");
  assert.deepEqual(H.changeRouterArgs(keyed, c("https://router.example", "", true)), { url: "https://router.example", clear_key: true }, "address and clear");
  // A key typed wins over Clear key: never both.
  assert.deepEqual(H.changeRouterArgs(keyed, c("http://127.0.0.1:8317", "sk-new", true)), { key: "sk-new" });
  // Moved with a key kept and neither: refused by the hub, so never sent.
  assert.ok(H.changeRouterNeedsKey(keyed, c("https://router.example")));
  assert.equal(H.changeRouterArgs(keyed, c("https://router.example")), null);
  assert.ok(!H.changeRouterNeedsKey(open, c("https://router.example")), "no key kept: moved freely");
  assert.ok(!H.changeRouterNeedsKey(keyed, c("http://127.0.0.1:8317/")), "the same address, written otherwise");
  // Nothing changed: nothing to send. Clear key with no key kept: nothing.
  assert.equal(H.changeRouterArgs(keyed, c("http://127.0.0.1:8317/")), null);
  assert.equal(H.changeRouterArgs(open, c("http://127.0.0.1:8317", "", true)), null);
  assert.ok(H.routerMoved(keyed, "https://router.example") && !H.routerMoved(keyed, "  ") && !H.routerMoved(keyed, "http://127.0.0.1:8317//"));
});

test("a harness signed in on each node says how it stands there, never over a route the member set or an account the hub keeps", () => {
  const nodes = { words: "Signed in", bad: false };
  const bad = { words: "Couldn't check", bad: true };
  assert.deepEqual(H.authWords({ mode: "none" }, null, nodes), nodes);
  assert.deepEqual(H.authWords({ mode: "none" }, null, bad), bad);
  assert.deepEqual(H.authWords({ mode: "none" }, null, null), { words: "Not set up", bad: false });
  assert.deepEqual(H.authWords({ mode: "none" }), { words: "Not set up", bad: false });
  assert.deepEqual(H.authWords({ mode: "account", account: null, explicit: true }, null, nodes), nodes);
  assert.deepEqual(H.authWords({ mode: "account", account: null, explicit: false }, null, { words: "Checking", bad: false }), { words: "Checking", bad: false });
  assert.deepEqual(H.authWords({ mode: "account", account: null, explicit: true }), { words: "Not set up", bad: false });
  // An account the hub keeps is said as it stands.
  assert.deepEqual(H.authWords({ mode: "account", account: { ...oldClaude, credential: "stored" }, explicit: false }, null, nodes), { words: "Sign in again", bad: true });
  assert.deepEqual(H.authWords({ mode: "account", account: claudeMax, explicit: false }, null, bad), { words: "Signed in", bad: false });
  // Stranded on API or pill-router: said as it is, never hidden behind the nodes' sign-in.
  assert.deepEqual(H.authWords({ mode: "api", provider: null, name: "", explicit: true }, null, nodes), { words: "Off", bad: true });
  assert.equal(H.authWords({ mode: "api", provider: zen, name: "Zen", explicit: true }, null, nodes).words, "API: OpenCode Zen");
  const pr = H.authWords({ mode: "pill_router", explicit: true }, null, nodes);
  assert.deepEqual(pr, H.authWords({ mode: "pill_router", explicit: true }, null));
  assert.notDeepEqual(pr, nodes);
  // Muse on its own sign-in, as the hub decides it.
  assert.equal(H.effectiveAuth("muse", [], null).mode, "none");
  assert.deepEqual(H.authWords(H.effectiveAuth("muse", [], null), null, nodes), nodes);
  assert.deepEqual(H.authWords(H.effectiveAuth("muse", [], { harnesses: { muse: { mode: "account" } } }), null, nodes), nodes);
  assert.equal(H.authWords(H.effectiveAuth("muse", [], { harnesses: { muse: { mode: "pill_router" } } }), null, nodes).words.startsWith("pill-router"), true);
});

test("the router presets suggest Claude 5.6 by the ids each router lists, as the hub's own presets do", async () => {
  const A = await load("settings/authModel");
  const models = (id) => A.API_PRESETS.find((p) => p.preset === id).models.map((m) => `${m.wire}:${m.id}`);
  assert.deepEqual(models("anthropic"), ["anthropic:claude-opus-5-6", "anthropic:claude-sonnet-5-6", "anthropic:claude-haiku-5-5"]);
  assert.deepEqual(models("openrouter"), ["anthropic:anthropic/claude-opus-5.6", "anthropic:anthropic/claude-sonnet-5.6", "openai_compatible:openai/gpt-6-sol"]);
  assert.deepEqual(models("opencode"), ["anthropic:claude-sonnet-5-6", "openai_compatible:gpt-6-sol"]);
});
