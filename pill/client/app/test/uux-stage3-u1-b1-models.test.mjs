// Unified UX Stage 3, wave U1-B1, the Models part (UNIFIED_SPEC section 9: Settings 7b and Settings 17; review 2 of
// U5-B, #10315, R2-1 to R2-4), read from the files themselves, with no page and no hub. Models counts each provider's
// fault once and each harness with no provider set or its provider off; an account's page acts on the account it
// names; a Voice model's row is drawn again when it comes to be held; Voice says its model's short name before the area
// is opened; the harness's page is a ledger; "Model prices" is U5-A's part; Back never leads to the page it is on; and
// "Installation" has a row for each paired machine where the hub reads them, with nothing looked up or applied by itself.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);
const H = read("settings/Harnesses.tsx");
const A = read("settings/Auth.tsx");
const V = read("settings/Dictation.tsx");
const CSS = read("design/accounts.css");

/** Exported functions and constants of a file, transpiled and run on their own (with `prelude` for what they call). */
function pick(src, names, prelude = []) {
  const body = names.map((n) => {
    const at = src.search(new RegExp(`export (?:function|const) ${n}\\b`));
    assert.ok(at >= 0, n);
    const end = src.indexOf("\n}\n", at);
    const line = src.indexOf(";\n", at);
    return src.slice(at, src.startsWith("export const", at) && line < end ? line + 2 : end + 2);
  });
  const js = ts.transpileModule([...prelude, ...body, `return { ${names.join(", ")} };`].join("\n").replaceAll("export ", ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  return new Function(js)();
}
const STR = 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));';
const J = JSON.stringify;
const HID = 'const harnessId = (s) => String(s ?? "").toLowerCase().replace(/[^a-z0-9]+/g, "-");';

// ---- R2-2: what waits in Models ----------------------------------------------------------------------------------

const ROUTER_META = 'const pillRouterMeta = (r) => (r.down ? { words: "Unreachable", bad: true } : { words: "Connected", bad: false });';
// A leased row pill-router takes the place of, as `isLeasedSuperseded` (harnessAuth.ts) has it.
const SUPERSEDED = 'const isLeasedSuperseded = (a, pr, auth) => !!a && a.leased === true && !!pr && pr.enabled !== false && pr.status?.antigravity_broker === true && auth.mode === "pill_router";';
const FAULTS = pick(H, ["harnessFault", "modelsFaults"], [
  STR,
  // What a provider's row ends in, as `providerSays` has it: a leased sign-in says Via pill-router (or Off), never a
  // fault; a sign-in to renew and a key turned down are faults; Off is not.
  'const providerSays = (a) => a.kind === "key" ? (a.state === "off" ? { value: "Off", fault: false } : a.refused ? { value: "The provider turned this key down", fault: true } : { value: "Connected", fault: false }) : a.leased ? { value: a.state === "off" ? "Off" : "Via pill-router", fault: false } : a.state === "off" ? { value: "Off", fault: false } : a.signed ? { value: "Signed in", fault: false } : { value: "Sign in again", fault: true };',
  ROUTER_META,
  SUPERSEDED,
]);
// `modelsFaults` with a `providerSays` that faults every sign-in not signed in, leased or not: production's never
// faults a leased row, so only this stub shows that `modelsFaults` skips a superseded leased row before asking it.
const FAULTS_ANY = pick(H, ["harnessFault", "modelsFaults"], [
  STR,
  'const providerSays = (a) => a.state === "off" ? { value: "Off", fault: false } : a.signed ? { value: "Signed in", fault: false } : { value: "Sign in again", fault: true };',
  ROUTER_META,
  SUPERSEDED,
]);
const items = [
  { name: "claude-code", label: "Claude" },
  { name: "codex", label: "ChatGPT" },
  { name: "opencode", label: "OpenCode" },
  { name: "pi", label: "Pi" },
];
const faults = (auths, accounts, { pillRouter = null, defaultModel = { model: "x" }, only } = {}) =>
  FAULTS.modelsFaults({ items, installed: (i) => !only || only.includes(i.name), runName: (i) => i.name, authOf: (h) => auths[h] ?? { mode: "none" }, pillRouter, accounts, defaultModel });

test("R2-2: one expired sign-in is one fault, not two; pill-router down counts once, not once a harness", () => {
  const claude = { name: "claude", kind: "sign_in", signed: false };
  assert.deepEqual(faults({ "claude-code": { mode: "account", account: claude } }, [claude], { only: ["claude-code"] }), ["Sign in again"]);
  const router = { down: true };
  assert.deepEqual(faults({ "claude-code": { mode: "pill_router" }, codex: { mode: "pill_router" } }, [], { pillRouter: router, only: ["claude-code", "codex"] }), ["Unreachable"]);
  // A key the provider turned down is the provider's fault alone.
  const key = { name: "openrouter", kind: "key", api: {}, refused: true };
  assert.deepEqual(faults({ opencode: { mode: "api", provider: key, name: "openrouter" }, pi: { mode: "api", provider: key, name: "openrouter" } }, [key], { only: ["opencode", "pi"] }), ["The provider turned this key down"]);
});

const leasedRow = { name: "pill-router-antigravity", kind: "sign_in", leased: true, signed: false };
const leasing = { status: { ok: true, antigravity_broker: true } };
const leasedFaultsOf = (F, pr, mode) => F.modelsFaults({ items, installed: () => false, runName: (i) => i.name, authOf: (h) => (h === "antigravity" ? { mode } : { mode: "none" }), pillRouter: pr, accounts: [leasedRow], defaultModel: { model: "x" } });

test("R2-2: a leased row is never a fault, whether pill-router takes its place or it is still shown", () => {
  assert.deepEqual(leasedFaultsOf(FAULTS, leasing, "pill_router"), [], "superseded");
  assert.deepEqual(leasedFaultsOf(FAULTS, leasing, "account"), [], "shown, Antigravity on its account");
  assert.deepEqual(leasedFaultsOf(FAULTS, { status: { ok: true, antigravity_broker: false } }, "pill_router"), [], "shown, pill-router leases no account");
});

test("R2-2: modelsFaults skips a superseded leased row before asking what it says", () => {
  // With a stub that faults it, the row is counted only where pill-router does not take its place.
  assert.deepEqual(leasedFaultsOf(FAULTS_ANY, leasing, "pill_router"), []);
  assert.deepEqual(leasedFaultsOf(FAULTS_ANY, leasing, "account"), ["Sign in again"]);
  assert.deepEqual(leasedFaultsOf(FAULTS_ANY, { status: { ok: true, antigravity_broker: false } }, "pill_router"), ["Sign in again"]);
});

test("R2-2: a harness with no provider set, or with its provider turned off, is counted; Not set up and its own sign-in are not", () => {
  const offKey = { name: "openrouter", kind: "key", api: {}, state: "off" };
  assert.deepEqual(faults({ opencode: { mode: "api", provider: null, name: "" } }, [], { only: ["opencode"] }), ["OpenCode is off"]);
  assert.deepEqual(faults({ pi: { mode: "api", provider: offKey, name: "openrouter" } }, [offKey], { only: ["pi"] }), ["Pi is off"]);
  const offAccount = { name: "codex", kind: "sign_in", signed: true, state: "off" };
  assert.deepEqual(faults({ codex: { mode: "account", account: offAccount } }, [offAccount], { only: ["codex"] }), ["ChatGPT is off"]);
  // On pill-router while none is connected: nothing to run on.
  assert.deepEqual(faults({ codex: { mode: "pill_router" } }, [], { only: ["codex"] }), ["ChatGPT is off"]);
  assert.deepEqual(faults({ "claude-code": { mode: "account", account: null }, codex: { mode: "none" } }, [], { only: ["claude-code", "codex"] }), []);
  // A harness not installed says nothing; a missing default model does.
  assert.deepEqual(faults({ opencode: { mode: "api", provider: null, name: "" } }, [], { only: ["pi"], defaultModel: null }), ["No default model"]);
});

test("a harness on several sources is off only where each of them is", () => {
  const off = { mode: "api", provider: { name: "openrouter", kind: "key", api: {}, state: "off" }, name: "openrouter" };
  const on = { mode: "api", provider: { name: "lab", kind: "key", api: {}, state: "ok" }, name: "lab" };
  const of = (ways) => FAULTS.modelsFaults({ items, installed: (i) => i.name === "opencode", runName: (i) => i.name, authOf: () => ways[0], pillRouter: null, accounts: [], defaultModel: { model: "x" }, waysOf: () => ways });
  assert.deepEqual(of([off, on]), []);
  assert.deepEqual(of([off, off]), ["OpenCode is off"]);
});

test("R2-2: modelsFaults reads harnessFault, and a harness's row ends in {provider}: Off where its provider is off", () => {
  assert.match(H, /const faults = \(ways\.length > 1 \? ways : \[input\.authOf\(input\.runName\(i\)\)\]\)\.map\(\(a\) => harnessFault\(a, i\.label, input\.pillRouter\)\);\s*if \(faults\.every\(Boolean\)\) out\.push\(faults\[0\]!\);/);
  assert.doesNotMatch(H.slice(H.indexOf("export function modelsFaults"), H.indexOf("export function modelsSaysOf")), /authWords\(/);
  // harnessRowWords lives in harnessAuth.ts (#35823 P2-1: the guide's rows read it too); the page re-exports it.
  assert.match(read("settings/harnessAuth.ts"), /words: `\$\{providerNameFor\(auth\.provider, among\)\}: Off`, bad: true/);
  // Muse Code's node sign-in (main's #9698) is said in place of "Not set up" on the same row.
  assert.match(H, /const h = \(\) => str\(d\.rowOf\(it\(\)\)\?\.name\) \|\| it\(\)\.name;\s*const auth = \(\) => harnessRowWords\(d\.authOf\(h\(\)\), pr\(\), null, \{ harness: h\(\), accounts: d\.accounts\(\) \}\);/);
});

// ---- R2-4: an account's page acts on the account it names -------------------------------------------------------

test("R2-4: AccountPage gives the panel the account row's own name; the panel then signs in, shows and signs out that one", () => {
  const page = H.slice(H.indexOf("export function AccountPage"), H.indexOf("function ProviderOrAccount"));
  assert.match(page, /<AccountPanel harness=\{harness\(\) \?\? ""\} label=\{harness\(\) \? props\.d\.labelOf\(harness\(\)!\) : accountLabel\(acct\(\)\)\}[^>]*account=\{str\(acct\(\)\.name\)\} \/>/);
  // No harness is no longer a page with a label alone.
  assert.doesNotMatch(page, /fallback=\{<p class="u-set-lead">\{providerLabel/);
  const panel = A.slice(A.indexOf("export function AccountPanel"), A.indexOf("// ------------------------------------------------------------ API providers"));
  assert.match(panel, /account\?: string;[\s\S]*?onManageAccount\?: \(accountName: string\) => void;\s*\}\): JSX\.Element/);
  assert.match(panel, /const account = \(\) => \(props\.account !== undefined \? \(named\(\) \?\? undefined\) : signInOf\(props\.harness, props\.accounts\)\);/);
  assert.match(panel, /props\.account !== undefined\s*\? \[\{ name: "account\.sign_in", args: \{ account: props\.account \} \}\]/);
  // Sign out removes the account shown, by its own name.
  assert.match(panel, /act\("account\.remove", \{ account: name\(\) \}\)/);
});

// ---- R2-1 and R2-3: Voice ---------------------------------------------------------------------------------------

test("R2-1: a model's row is drawn again as the other row when it comes to be held, or goes", () => {
  const row = V.slice(V.indexOf("function ModelRow"), V.indexOf("function TranscriptionPage"));
  assert.match(row, /<Show when=\{held\(\)\} keyed fallback=\{<LRow name=\{props\.m\.label\} second=\{second\(\)\} trail=\{trail\(\)\} \/>\}>/);
  assert.match(row, /chevron onClick=\{\(\) => props\.go\("voice", \["transcription", props\.m\.id\]\)\}/);
  assert.doesNotMatch(row, /onClick=\{held\(\) \?/);
});

test("R2-3: Voice reads the hub's catalog once for a model no page has named yet, so the list says its short name", () => {
  const says = V.slice(V.indexOf("let voiceLook"), V.indexOf("/** What \"Transcription\" ends in"));
  assert.match(says, /\.dictationStatus<[^>]+>\(\)\s*\.then\(\(s\) => void setModelNames\(heldNames\(/);
  assert.match(says, /return id && !modelNames\(\)\.some\(\(m\) => m\.id === id\) \? id : "";/);
  assert.doesNotMatch(says, /setInterval/);
  const S = pick(V, ["voiceSaysOf"], [STR]);
  assert.equal(S.voiceSaysOf({ mode: "local", local_model: "parakeet-tdt-0.6b-v3" }, [{ id: "parakeet-tdt-0.6b-v3", label: "Parakeet v3" }]), "Parakeet v3");
  // A sentence starts with a capital, the hub's name unknown.
  assert.match(V, /\$\{cap\(props\.hub\)\} doesn't hold this model any more\./);
});

// ---- Settings 7b ------------------------------------------------------------------------------------------------

test("Settings 7b: the harness's page is a ledger: Source, Usage, Models, Installation, then Remove alone", () => {
  const page = H.slice(H.indexOf("export function HarnessPage"), H.indexOf("// ---- Installation, and a harness on each machine"));
  assert.match(page, /<div class="u-set-col u-set-models u-set-harness acx hx-page">/);
  // Never the ask card's `.hx` (an inline-flex title-line end): the page took it whole and Usage shrank on a phone.
  assert.doesNotMatch(page, /class="[^"]*\bhx\b(?!-)[^"]*"/);
  assert.match(page, /<Sec title="Source"[\s\S]*?<Sec title="Usage"[\s\S]*?\{props\.models\}[\s\S]*?<InstallationSection[\s\S]*?<RemoveSection/);
  // The Models section is the column's own section, so its hairline, its rows and its note are the ledger's.
  // Where its models are picked from a provider's list, the way back to that list stands in the head beside the count.
  assert.match(H, /<Sec title="Models" id=\{sid\} class=\{picks\(\) \? \(listed\(\)\.length \? "u-set-sec ms-models pr-adds" : "u-set-sec ms-models"\) : "u-set-sec"\}>/);
  assert.match(H, /<Show when=\{listed\(\)\.length\}>\s*<span class="u-set-note">/);
  assert.match(CSS, /\.u-set-col > \.u-set-sec > \.u-set-note \{/);
  const rm = H.slice(H.indexOf("function RemoveSection"), H.indexOf("// ================================================================= Settings > Models, the area"));
  assert.match(rm, /<div class="u-set-danger hx-rm">\s*<Btn kind="danger"/);
});

test("Settings 7b: Model prices is U5-A's part, and Back from a provider's page goes to Models, never to itself", () => {
  // A model's own price address opens its editor on it (Usage's "Set prices").
  assert.match(H, /if \(kind === "prices"\) \{\s*if \(b\) priceFor\(b\);\s*return <ModelPricesPart \/>;\s*\}/);
  assert.doesNotMatch(H, /UsageSettingsPart/);
  const U = pick(H, ["modelsUp"]);
  assert.deepEqual(U.modelsUp(["provider"]), []);
  assert.deepEqual(U.modelsUp(["provider", "claude"]), []);
  assert.deepEqual(U.modelsUp(["provider", "router"]), []);
  assert.deepEqual(U.modelsUp(["provider", "add"]), []);
  assert.deepEqual(U.modelsUp(["provider", "add", "router"]), ["provider", "add"]);
  assert.deepEqual(U.modelsUp(["provider", "openrouter", "model", "x"]), ["provider", "openrouter"]);
  assert.deepEqual(U.modelsUp(["naming", "m"]), ["naming"]);
  assert.deepEqual(U.modelsUp(["prices", "m", "2026-12-01"]), ["prices"]);
  assert.deepEqual(U.modelsUp(["claude-code"]), []);
  assert.match(H, /export type ModelsGo = \(area: string, path\?: string\[\], opts\?: \{ replace\?: boolean \}\) => void;/);
  // A page that is gone hands on to Models in its place, never pushed over it for Back to land on again (N1 of #36130).
  assert.match(H, /\(gone\) => void \(gone && props\.go\("models", \[\], \{ replace: true \}\)\),/);
});

// ---- Settings 17: a harness on each machine ---------------------------------------------------------------------

const M = pick(H, ["normalizeLegacyBrand", "shownVersion", "machineEnd", "runningOnMachine", "machinesOf", "unknownRead"], [STR, HID, 'const awaySaid = () => "Offline";']);

test("Settings 17: each state of the wire has its row's end", () => {
  const end = (m) => M.machineEnd({ node: "n", online: true, supported: true, ...m });
  assert.deepEqual(end({ state: "current" }), { kind: "word", words: "Up to date" });
  assert.deepEqual(end({ state: "available", can_apply: true, latest_version: "0.168.0" }), { kind: "apply", version: "0.168.0" });
  assert.deepEqual(end({ state: "available", can_apply: false, latest_version: "0.168.0", manual_command: "brew upgrade codex" }), { kind: "manual", version: "0.168.0", command: "brew upgrade codex" });
  assert.deepEqual(end({ state: "manual", latest_version: "2.1.4", manual_command: "npm i -g x" }), { kind: "manual", version: "2.1.4", command: "npm i -g x" });
  assert.deepEqual(end({ state: "updating" }), { kind: "updating" });
  assert.deepEqual(end({ state: "checking" }), { kind: "word", words: "Checking" });
  assert.deepEqual(end({ state: "unknown" }), { kind: "word", words: "Not checked yet" });
  assert.deepEqual(end({}), { kind: "word", words: "Not checked yet" });
  assert.deepEqual(end({ state: "not_installed" }), { kind: "word", words: "Not installed" });
  assert.deepEqual(end({ installed: false }), { kind: "word", words: "Not installed" });
  assert.deepEqual(end({ state: "offline", online: false }), { kind: "word", words: "Offline" });
  assert.deepEqual(end({ online: false }), { kind: "word", words: "Offline" });
  assert.deepEqual(M.machineEnd({ node: "n", state: "offline", online: false }, "Updating"), { kind: "word", words: "Updating" }, "why it is away, as its State on Places says it");
  assert.deepEqual(end({ state: "unsupported", supported: false }), { kind: "newer" });
  assert.deepEqual(end({ state: "error", error: "npm exited 1" }), { kind: "failed", why: "npm exited 1" });
  assert.equal(M.shownVersion("codex-cli 0.167.1"), "0.167.1");
  assert.equal(M.shownVersion("2.1.3 (Claude Code)"), "2.1.3");
  assert.equal(M.shownVersion(null), "");
  // UX-26: a lone whole number is labelled as a version, never a bare digit under a machine's name.
  assert.equal(M.shownVersion("1"), "v1");
  assert.equal(M.shownVersion(" 12 "), "v12");
  assert.equal(M.shownVersion("v3"), "v3");
  assert.equal(M.shownVersion("0.167"), "0.167");
  assert.equal(M.shownVersion("latest"), "latest");
});

test("Settings 17: the hub's per-machine answer lies over harness.versions' rows; an older hub's machines say Needs a newer Pill", () => {
  const base = [
    { node: "a", name: "Laptop", online: true, installed: true, version: "0.167.1" },
    { node: "b", name: "Tower", online: false, installed: true, version: null },
  ];
  const got = { a: { node: "a", state: "available", can_apply: true, latest_version: "0.168.0", installed_version: "codex-cli 0.167.1" } };
  const rows = M.machinesOf(base, got, {}, false);
  assert.equal(rows[0].state, "available");
  assert.equal(rows[0].name, "Laptop");
  assert.equal(M.machineEnd(rows[1]).words, "Offline");
  // While asked, a machine that answers says Checking until its own answer comes; an offline one stays Offline.
  const waiting = M.machinesOf(base, {}, { a: "checking", b: "checking" }, false);
  assert.equal(M.machineEnd(waiting[0]).words, "Checking");
  assert.equal(M.machineEnd(waiting[1]).words, "Offline");
  const older = M.machinesOf(base, {}, {}, true);
  assert.equal(M.machineEnd(older[0]).kind, "newer");
  assert.equal(M.unknownRead(new Error("unknown get: harness_updates")), true);
  assert.equal(M.unknownRead(new Error("timed out")), false);
  // Review 1 minor: only a refusal of the read itself, never any fault that happens to hold such a word.
  assert.equal(M.unknownRead(new Error("unknown variant `harness_updates`, expected one of `harness_versions`")), true);
  assert.equal(M.unknownRead(new Error("No such file or directory")), false);
  assert.equal(M.unknownRead(new Error("Needs a newer node on studio")), false);
  assert.equal(M.unknownRead(new Error("unknown error")), false);
});

test("Settings 17: Update asks first only while a thread runs on this harness on that machine", () => {
  const threads = [
    { state: "running", node: "a", harness: "codex" },
    { state: "running", node: "b", harness: "codex" },
    { state: "idle", node: "a", harness: "codex" },
    { state: "running", node: "a", harness: "claude-code" },
  ];
  assert.equal(M.runningOnMachine(threads, "codex", "a"), 1);
  assert.equal(M.runningOnMachine(threads, "Codex", "c"), 0);
  assert.match(H, /const update = \(m: MachineUpdate\) => \(runningThere\(m\) > 0 \? setAsking\(m\) : void one\(m\.node, "apply", "updating"\)\);/);
  assert.match(H, /title=\{asking\(\) \? `Update \$\{props\.label\} on \$\{machineName\(asking\(\)!\)\}\?` : ""\}/);
  assert.match(H, /ok="Update"\s*stops=\{\{ groups: asking\(\) \? \[\{ name: "Running threads", n: runningThere\(asking\(\)!\) \}\] : \[\] \}\}/);
});

test("Settings 17: the words, the sheet for a machine its own installer updates, and nothing checked or applied by itself", () => {
  for (const w of ["Installation", "Check for updates", "Up to date", "Update to ${e.version}", "${e.version} available", "Updating", "Cancel", "Checking", "Not checked yet", "Not installed", "Offline", "Needs a newer Pill", "Failed", "Try again", "Check again", "Update ${props.label} on ${machineName(manual()!)}", "This machine updates ${props.label} with its own installer.", " Run this on ${machineName(m())}."]) {
    assert.ok(H.includes(w), w);
  }
  // Track 2A (hive-0md, #11655): a machine updates once its running threads finish, never by stopping them, and why it
  // waits is its second line; "Run this on" only with a command to run; a machine, never a node.
  assert.ok(H.includes('lead="Waits for running threads on it to finish before updating."'));
  assert.ok(!H.includes("stops while it updates"));
  assert.match(H, /if \(e\.kind === "updating"\) return normalizeLegacyBrand\(str\(props\.m\.wait_reason\)\.trim\(\)\)/);
  assert.match(H, /manualSays\(\)\?\.kind === "command" \? `[^`]* Run this on/);
  assert.ok(!H.includes("Every node installs"));
  const sec = H.slice(H.indexOf("function InstallationSection"), H.indexOf("function RemoveSection"));
  // #25848: no "Version" row above the machines, which already say each one's version; the sheet and the drain stay.
  assert.ok(!sec.includes("Every machine installs this version.") && !sec.includes("harness.set_version") && !sec.includes('class="hx-sel"'));
  for (const w of ["<MachineRow", "Check for updates", "<KitSheet", "<Confirm", "No machines yet"]) assert.ok(sec.includes(w), w);
  // Still loading: no empty list; none paired: "No machines yet".
  assert.match(sec, /<Show when=\{machines\(\)\.length\} fallback=\{<Show when=\{base\(\) !== null\}><p class="u-set-none">No machines yet<\/p><\/Show>\}>\s*<ul class="u-list" aria-labelledby=\{id\}>/);
  assert.match(sec, /<Why why=\{failed\(\)\} \/>/);
  // "Check for updates" only where the hub reads each machine and this app's line has the read.
  assert.match(sec, /<Show when=\{base\(\)\?\.length && updatesRead\(\) && !unsupported\(\)\}>\s*<div class="u-set-head-act">\s*<Btn disabled=\{checking\(\)\} onClick=\{\(\) => void checkAll\(\)\}>/);
  // The page reads how each stands (`status`), and only a press checks or applies.
  const auto = [...sec.matchAll(/ask\("(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual([...new Set(auto)].sort(), ["check", "status"]);
  assert.match(sec, /setInterval\(\(\) => void ask\("status"\), 5000\)/);
  assert.match(sec, /const checkAll = async \(\) => \{[\s\S]*?await ask\("check"\);/);
  assert.match(sec, /onNewer=\{\(\) => props\.go\?\.\("updates"\)\}/);
  // Without `nodes` on harness.versions: no rows.
  assert.match(sec, /return Array\.isArray\(n\) \?/);
});

// ---- #25863: the sheet for a machine its own installer updates says what to do, never words dressed as a command ----

const MU = pick(H, ["normalizeLegacyBrand", "classifyManualUpdate", "sentence"], ['const fullStop = () => ".";']);

test("#25863: classifyManualUpdate tells Pill's own update, words for a person and a command apart", () => {
  const c = MU.classifyManualUpdate;
  // Nothing said.
  for (const raw of ["", "   ", null, undefined]) assert.deepEqual(c(raw), { kind: "empty" }, J(raw));
  // Pill's own update brings it (Antigravity's managed ACP server), and an older node's word for it, Zeron, never shows.
  for (const raw of ["Update Pill to install this release", "Update Pill to install this release.", "  update pill to install this release  ", "Update Zeron to install this release", "update zeron to install this release."]) {
    assert.deepEqual(c(raw), { kind: "needs_pill" }, raw);
  }
  // Words for a person: who installed it and with what; any Zeron in them is Pill; their `code` is kept as said.
  assert.deepEqual(c("Installed with mise: update it with `mise upgrade` (or change the version mise pins)"), { kind: "prose", text: "Installed with mise: update it with `mise upgrade` (or change the version mise pins)" });
  assert.deepEqual(c("Installed inside a project's node_modules: update it with that project's package manager"), { kind: "prose", text: "Installed inside a project's node_modules: update it with that project's package manager" });
  const sys = "The system's package manager installed this copy, and only an administrator can update it. Update it with that package manager (apt, dnf, pacman, nix, snap)";
  assert.deepEqual(c(sys), { kind: "prose", text: sys });
  assert.deepEqual(c("Update Codex with its original installer or package manager"), { kind: "prose", text: "Update Codex with its original installer or package manager" });
  assert.deepEqual(c("Update the configured Antigravity ACP server"), { kind: "prose", text: "Update the configured Antigravity ACP server" });
  assert.deepEqual(c("Update Zeron first, then Antigravity"), { kind: "prose", text: "Update Pill first, then Antigravity" });
  assert.deepEqual(c("Restart Zeron's engine and check again."), { kind: "prose", text: "Restart Pill's engine and check again." });
  // Zeron as a path, a package, a file or code is not the name: kept.
  assert.deepEqual(c("Installed with mise: run `zeron upgrade` then restart Zeron"), { kind: "prose", text: "Installed with mise: run `zeron upgrade` then restart Pill" });
  assert.deepEqual(c("Installed with zeron-cli in ~/.zeron/bin and zeron.toml"), { kind: "prose", text: "Installed with zeron-cli in ~/.zeron/bin and zeron.toml" });
  // A command to run, exactly as the machine said it: even one that names zeron.
  for (const cmd of ["brew upgrade codex", "brew upgrade --cask claude-code", "npm i -g @openai/codex", "npm install -g @openai/codex-security", "winget upgrade --id OpenAI.Codex --exact", "choco upgrade codex -y", "scoop update codex", "sudo apt upgrade codex", "claude update", "pi update --self", "curl -fsSL https://fx.sh/setup.sh | bash", "brew upgrade zeron-cli", "zeron update", "/usr/local/bin/zeron self-update", "NPM_CONFIG_PREFIX=~/.npm npm i -g @openai/codex", "Update-Module -Name Codex"]) {
    assert.deepEqual(c(cmd), { kind: "command", command: cmd }, cmd);
  }
  assert.deepEqual(c("  brew upgrade codex \n"), { kind: "command", command: "brew upgrade codex" });
  // Words end as a sentence.
  assert.equal(MU.sentence("Update it with that package manager (apt, dnf)"), "Update it with that package manager (apt, dnf).");
  assert.equal(MU.sentence("Check again."), "Check again.");
  assert.equal(MU.sentence(""), "");
});

test("#25863 review 1 M1/M3: an unpaired backtick is a character; prose may start with code, a quote or a bracket; zeron@ is a package", () => {
  const c = MU.classifyManualUpdate;
  const n = MU.normalizeLegacyBrand;
  // M1: one backtick pairs with nothing, so nothing after it is code: its Zeron is Pill; a package's name stays.
  assert.deepEqual(c("Installed with mise: run `mise upgrade then restart Zeron"), { kind: "prose", text: "Installed with mise: run `mise upgrade then restart Pill" });
  assert.equal(n("Installed with zeron-cli: run `zeron-cli upgrade then restart Zeron"), "Installed with zeron-cli: run `zeron-cli upgrade then restart Pill");
  // Paired backticks still keep their code as said.
  assert.equal(n("Run `zeron update` then restart Zeron"), "Run `zeron update` then restart Pill");
  assert.equal(n("`zeron` and `Zeron`"), "`zeron` and `Zeron`");
  // M3: words that start with code, a quote or a bracket after their first word are words.
  for (const raw of ["Run `brew upgrade codex` on this machine", "Use `mise upgrade`", "Upgrade (as administrator) with choco", 'Run "brew upgrade codex" on this machine', "Run 'brew upgrade codex' on this machine"]) {
    assert.deepEqual(c(raw), { kind: "prose", text: raw }, raw);
  }
  // M3: `@` belongs to a package's name, before or after.
  assert.deepEqual(c("Installed with zeron@latest, restart Zeron"), { kind: "prose", text: "Installed with zeron@latest, restart Pill" });
  assert.equal(n("Installed from @zeron/cli; restart Zeron."), "Installed from @zeron/cli; restart Pill.");
  assert.equal(n("Zeron, zeron, Zeron's and Zeron."), "Pill, Pill, Pill's and Pill.");
  // Commands stay commands, exactly as said.
  for (const cmd of ["Update-Module -Name Codex", "Zeron.app --update", "NPM_CONFIG_PREFIX=~/.npm npm i -g @openai/codex", "zeron update", "npm i -g zeron@latest", "C:\\Tools\\zeron.exe update", "Antigravity.exe --update"]) {
    assert.deepEqual(c(cmd), { kind: "command", command: cmd }, cmd);
  }
});

test("#33029: normalizeLegacyBrand reads Zeron as the node's pill_brand_text does (crates/node/src/brand.rs)", () => {
  const n = MU.normalizeLegacyBrand;
  // the_brand_word_alone_is_said_as_pill
  for (const [said, told] of [
    ["Update Zeron to install this release", "Update Pill to install this release"],
    ["Usage format changed — update zeron", "Usage format changed — update Pill"],
    ["around Zeron's data", "around Pill's data"],
    ["zeron's own loopback", "Pill's own loopback"],
    ["Zeron", "Pill"],
    ["return to Zeron.", "return to Pill."],
    ["Sign in to Zeron:\n\n  https://example.com", "Sign in to Pill:\n\n  https://example.com"],
    ["(the person changes the rest in Zeron)", "(the person changes the rest in Pill)"],
    ["Zeron or zeron, \"Zeron\" and 'zeron'", "Pill or Pill, \"Pill\" and 'Pill'"],
    ["Zeron — host", "Pill — host"],
    ["a Zeron… process", "a Pill… process"],
  ]) {
    assert.equal(n(said), told, said);
  }
  // names_paths_urls_and_code_are_kept, plus a name after a colon and a package's name either side of `@`.
  for (const kept of [
    "~/.zeron/worktrees/app/main",
    "zeron-proto",
    "zeron_harness::acp",
    "ZERON_DATA_DIR",
    "ZERON",
    "Zeronic",
    "the zerons",
    "/opt/zeron/zeron",
    "https://github.com/acme/zeron",
    "https://zeron.dev/docs",
    "zeron.exe",
    "zeron://chat/1",
    "zeron-file:notes.md",
    "C:\\Program Files\\Zeron\\zeron.exe",
    "mail ops@zeron",
    "branch zeron/feature",
    "run `zeron mcp` first",
    "```\nZeron\n```",
    "$zeron",
    "no brand at all",
    "",
    "Zeron:x",
    "zeron@latest",
    "@zeron/cli",
  ]) {
    assert.equal(n(kept), kept, kept);
  }
  // prose_beside_kept_names_is_still_said_as_pill
  assert.equal(n("Zeron can't read ~/.zeron/config.json: run `zeron doctor`, then restart Zeron."), "Pill can't read ~/.zeron/config.json: run `zeron doctor`, then restart Pill.");
  assert.equal(n("Zeron's ZERON_DATA_DIR (zeron-proto) is set"), "Pill's ZERON_DATA_DIR (zeron-proto) is set");
  // M1 stays: an unpaired backtick is a character, so the words after it are read whole (the node reads them as code).
  assert.equal(n("Installed with mise: run `mise upgrade then restart Zeron"), "Installed with mise: run `mise upgrade then restart Pill");
  assert.equal(n("Open zeron://chat/1 or `$zeron, then restart Zeron:"), "Open zeron://chat/1 or `$zeron, then restart Pill:");
});

test("#25863 review 1 N1: a machine's failure and why it waits read Zeron as Pill, never inside a path", () => {
  const end = (m) => M.machineEnd({ node: "n", online: true, supported: true, ...m });
  assert.deepEqual(end({ state: "error", error: "the update ran, but Zeron now finds the CLI at /usr/local/bin/zeron" }), { kind: "failed", why: "the update ran, but Pill now finds the CLI at /usr/local/bin/zeron" });
  assert.deepEqual(end({ state: "error", error: "  " }), { kind: "failed", why: "It didn't say why." });
  assert.equal(M.normalizeLegacyBrand("Waiting for 2 Zeron threads"), "Waiting for 2 Pill threads");
  const row = H.slice(H.indexOf("function MachineRow"), H.indexOf("const name = () =>", H.indexOf("function MachineRow")));
  assert.match(row, /if \(e\.kind === "updating"\) return normalizeLegacyBrand\(str\(props\.m\.wait_reason\)\.trim\(\)\) \|\| "May take a few minutes";/);
});

test("#25863: the sheet for each kind: Pill's own update leads to Updates with nothing to copy; words are words; only a command has its block", () => {
  const sec = H.slice(H.indexOf("function InstallationSection"), H.indexOf("function MachineRow"));
  assert.match(sec, /const manualSays = createMemo\(\(\) => \(manual\(\) \? classifyManualUpdate\(manual\(\)!\.manual_command\) : null\)\);/);
  // Pill's own update: its own lead, Check again quiet, and Open Updates going to Updates (where this page leads).
  assert.ok(sec.includes("Update Pill on {machineName(m())} to install this release of {props.label}."));
  assert.match(sec, /<Btn kind=\{manualSays\(\)\?\.kind === "needs_pill" && props\.go \? "quiet" : ""\} onClick=\{checkAgain\}>\s*Check again\s*<\/Btn>/);
  assert.match(sec, /<Show when=\{manualSays\(\)\?\.kind === "needs_pill" && props\.go\}>\s*<Btn onClick=\{\(\) => \{\s*setManual\(null\);\s*props\.go\?\.\("updates"\);\s*\}\}>\s*Open Updates\s*<\/Btn>/);
  // The installer's lead, with "Run this on" only before a command.
  assert.ok(sec.includes('{manualSays()?.kind === "command" ? `This machine updates ${props.label} with its own installer. Run this on ${machineName(m())}.` : `This machine updates ${props.label} with its own installer.`}'));
  // Words in a paragraph, never the copyable block; the block only for a command, as said.
  assert.match(sec, /<Show when=\{manualProse\(\)\}>\{\(text\) => <p class="u-set-lead hx-manual-say">\{inlineCode\(sentence\(text\(\)\)\)\}<\/p>\}<\/Show>/);
  assert.match(sec, /<Show when=\{manualCommand\(\)\}>\s*\{\(command\) => <Code code=\{command\(\)\} bare label=\{`Update \$\{props\.label\} on \$\{machineName\(m\(\)\)\}`\} copyLabel="Copy the command" \/>\}/);
  assert.equal((sec.match(/<Code /g) ?? []).length, 1, "one copyable block, the command's");
  assert.ok(!/manual_command\)\}? bare/.test(sec), "the raw words never go into the block");
  // No Zeron said anywhere a person reads it.
  assert.ok(!/["`]([^"`]*\bZeron\b)/.test(sec.replace(/\/\/.*$/gm, "")));
  // Words wrap as words (a lead is a flex row), their code in the code face on a control's step.
  assert.match(CSS, /\.hx-manual > \.hx-manual-say \{[^}]*display: block;[^}]*margin-top: 8px;/);
  assert.match(CSS, /\.hx-manual \.hx-code \{[^}]*background: var\(--u-step\);[^}]*font: var\(--u-t-code\);/);
});
