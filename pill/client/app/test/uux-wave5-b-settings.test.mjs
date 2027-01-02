// Unified UX Wave 5-B (UNIFIED_SPEC section 9: Settings 7 Models, Settings 8 Voice, Settings 12 Devices and Delta 1),
// read from the files themselves, with no page and no hub. Each area is built new as pages of the place Settings
// (section 7.12, the 12:36 text) beside the window, which stays until Settings 1 removes it: `ModelsArea`, `VoiceArea`
// and `DevicesArea` with their `xTitle` and `xIndex` (the contract with U5-A's shell). Nothing is lost: each file keeps
// every command and every control it had, and Devices adds `device.rename`. The pairing link goes through the relay
// first (R13), Tailscale shows in each of its states with the line that turns it on, signing a device out and removing
// a model ask first, and the stylesheets read the unified tokens alone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { appSheets } from "./app-sheets.mjs";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const FILES = ["Harnesses", "Auth", "PillRouter", "Dictation", "ReadAloud", "Devices", "Reach"];
const tsx = Object.fromEntries(FILES.map((f) => [f, read(`settings/${f}.tsx`)]));
const accounts = read("design/accounts.css");
const dictationAll = read("design/dictation.css");
const unified = read("design/unified.css");
const main = read("main.tsx");

const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");

// ---- parity: every command and every control kind each file had at the wave's base -------------------------------

const COMMANDS = {
  Harnesses: ["harness.remove", "harness.set_auth", "harness.versions"],
  Auth: ["account.add", "account.cancel_sign_in", "account.discover_models", "account.finish_sign_in", "account.remove", "account.remove_model", "account.set_model", "account.sign_in", "account.turn_off", "account.turn_on", "api_provider.add", "api_provider.remove", "api_provider.test", "api_provider.update"],
  PillRouter: ["pill_router.connect", "pill_router.disconnect", "pill_router.probe", "pill_router.set_model", "pill_router.sync", "pill_router.update"],
  Dictation: ["dictation.local_model_download", "dictation.local_model_remove", "dictation.set_cleanup", "dictation.set_transcription", "dictation.vocab_add", "dictation.vocab_import_csv", "dictation.vocab_remove"],
  ReadAloud: ["workspace.set_read_aloud"],
  Devices: ["device.approve_pairing", "device.deny_pairing", "device.pair_link", "device.revoke", "places.list", "token.revoke", "workspace.set_connection"],
  Reach: ["reach.set"],
};
const commandsOf = (src) => [...new Set([...src.matchAll(/"((?:device|token|workspace|harness|account|api_provider|pill_router|dictation|reach|places|node|fleet)\.[a-z_]+)"/g)].map((m) => m[1]))].sort();

test("each file still sends every command it sent before; Devices adds device.rename and device.set_node, Models the two that moved from the window (Install, Default model) harness.set_model and harness.set (Behavior)", () => {
  // pill-router's page and its connect page put harnesses on it and take them off (`harness.set_auth`, #39412;
  // `harness.set_sources` for one on several sources).
  const added = { Devices: ["device.rename", "device.set_node"], Harnesses: ["harness.add", "harness.set", "harness.set_model", "workspace.set_default_model"], PillRouter: ["harness.set_auth", "harness.set_sources"] };
  for (const f of FILES) assert.deepEqual(commandsOf(tsx[f]), [...COMMANDS[f], ...(added[f] ?? [])].sort(), f);
});

// Counted as the 11 December parity table counts ("In its markup": a control drawn in a loop counts once).
const KINDS = {
  // A kit button (`Btn`) is a button too: Settings 7b draws the harness's page with the ledger's own (Stage 3, U1-B1).
  button: /<(?:button|Btn)\b/g,
  // The ledger's switch at a row's end (`RowSwitch`, Auth.tsx) is a switch too (Wave C, #13007); the one `<Toggle` in
  // its own body (`class="u-switch" checked={props.checked}`) is that part's, not another control. Any other kit
  // switch drawn as `<Toggle class="u-switch"` (Voice's, Wave B) still counts.
  switch: /<RowSwitch\b|<Toggle\b(?! class="u-switch" checked=\{props\.checked\})/g,
  segmented: /<SegmentedControl\b(?!Item)/g,
  select: /<(?:SelectIn|select|Select)\b/g,
  input: /<input\b/g,
  textarea: /<textarea\b/g,
  confirm: /<Confirm\b/g,
  link: /<a\s/g,
};
const CONTROLS = {
  Harnesses: { button: 4, switch: 0, segmented: 1, select: 1, input: 0, textarea: 0, confirm: 1, link: 0 },
  // Wave C (#13007): the retired window's unreferenced ApiProvidersPart (its Add a provider) is gone, and Add provider's
  // preset tiles are the ledger's rows, each still one button (`Row` with onClick): 19 drawn literally before, 17 now.
  Auth: { button: 17, switch: 4, segmented: 0, select: 2, input: 2, textarea: 0, confirm: 2, link: 3 },
  // Wave C (#13007): the retired window's unreferenced PillRouterCard (its Connect) is gone: 6 before, 5 now.
  PillRouter: { button: 5, switch: 3, segmented: 0, select: 0, input: 0, textarea: 0, confirm: 1, link: 0 },
  Dictation: { button: 12, switch: 1, segmented: 2, select: 2, input: 5, textarea: 2, confirm: 0, link: 0 },
  ReadAloud: { button: 1, switch: 1, segmented: 0, select: 2, input: 0, textarea: 0, confirm: 0, link: 0 },
  Devices: { button: 8, switch: 1, segmented: 1, select: 0, input: 1, textarea: 0, confirm: 0, link: 0 },
  Reach: { button: 1, switch: 0, segmented: 0, select: 2, input: 0, textarea: 0, confirm: 0, link: 0 },
};

test("no control is lost: each file draws at least the controls it had, kind by kind", () => {
  for (const f of FILES) {
    for (const [k, re] of Object.entries(KINDS)) assert.ok((tsx[f].match(re) ?? []).length >= CONTROLS[f][k], `${f}: ${k}`);
  }
});

test("each area keeps the shell's contract: XArea({ path, go }), xTitle(path) and xIndex()", () => {
  for (const [file, area] of [["Harnesses", "models"], ["Dictation", "voice"], ["Devices", "devices"]]) {
    const A = area[0].toUpperCase() + area.slice(1);
    assert.match(tsx[file], new RegExp(`export function ${A}Area\\(props: \\{ path: string\\[\\]; go: `), file);
    assert.match(tsx[file], new RegExp(`export function ${area}Title\\(path: string\\[\\]\\): string`), file);
    assert.match(tsx[file], new RegExp(`export function ${area}Index\\(\\): Array<\\{ words: string; name: string; path: string\\[\\] \\}>`), file);
  }
  // Moving inside Settings goes through `go`, never the router: Stage 3 swaps only the shell.
  for (const f of ["Harnesses", "Dictation", "Devices"]) assert.doesNotMatch(tsx[f], /location\.hash\s*=/, f);
});

test("the pages say what the spec says: Devices, a device, Pair a device", () => {
  const D = tsx.Devices;
  for (const words of ["Waiting to sign in", "Signed in", "Pair a device", "No devices yet", "Connection", "Kept on this device", "Appearance", "Snooze intervals", "Paired by", "Last active", "Pairing link", "Expires in 15 minutes. Works once.", "Couldn't make a pairing link.", "Link expired", "Link replaced", "No address set", "Relay replaced"]) {
    assert.ok(D.includes(words), `Devices: ${words}`);
  }
  // A device's name is the first row of "Device", a text that sends device.rename.
  assert.match(D, /<Sec title="Device"[\s\S]*?name="Name"[\s\S]*?name="System"/);
  assert.match(D, /rename\.act\("device\.rename", \{ device: props\.id, name: v \}\)/);
  // "Sign out" asks first, only on this member's other devices, and says where the device went.
  assert.match(D, /<SignOutConfirm d=\{x\(\)\} open=\{asking\(\)\} now=\{now\(\)\}/);
  assert.match(D, /<SignOutConfirm d=\{asked\(\)\} open=\{!!asking\(\)\} now=\{now\(\)\}/);
  // Which device it is, on a line of its own over what it takes to undo; both describe the confirm. Nothing known of it: the second alone.
  const ask = D.match(/function SignOutConfirm[\s\S]*?\n\}/)[0];
  assert.match(ask, /title=\{`Sign out \$\{str\(props\.d\?\.name\)\}\?`\}\s*lead=""\s*describedBy=\{which\(\) \? `\$\{id\}-which \$\{id\}-undo` : `\$\{id\}-undo`\}\s*ok="Sign out"\s*danger/);
  assert.match(ask, /<Show when=\{which\(\)\}>\s*<p class="u-sheet-d" id=\{`\$\{id\}-which`\}>\s*\{which\(\)\}\s*<\/p>\s*<\/Show>\s*<p class="u-sheet-d" id=\{`\$\{id\}-undo`\}>\s*It has to be paired again to sign in\.\s*<\/p>/);
  assert.match(D, /<Show when=\{own\(\) && !here\(\)\}>/);
  assert.match(D, /toast\(`\$\{n\} signed out`\)/);
  // Only the member who made the link sees Approve; anyone else reads who can.
  assert.match(D, /only \$\{first\(props\.maker\.name\)\} can approve/);
});

test("the pages say what the spec says: Voice, Transcription, a model, and Models", () => {
  const V = tsx.Dictation;
  for (const words of ["Dictation", "Transcription", "Names and terms", "Choose a transcription model to start dictating.", "On this hub", "Cloud", "Turn off", "Details", "Language", "Size", "Runner", "In use. To remove it, choose another model first.", "Runner not installed", "Runner failed", "Custom provider", "Voice notes from channels need ffmpeg on the hub."]) {
    assert.ok(V.includes(words), `Voice: ${words}`);
  }
  // Removing a term asks first, on the window and the page alike.
  assert.match(V, /title=\{`Remove \$\{removing\(\) \?\? ""\}\?`\}\s*lead="Dictation may mishear it again\."\s*ok="Remove"\s*danger/);
  assert.match(V, /toast\(`\$\{term\} removed`\)/);
  // Removing a model asks first and says what it frees.
  assert.match(V, /title=\{`Remove \$\{m\(\)!\.label\}\?`\}\s*lead=\{`Frees \$\{size\(m\(\)!\.bytes\)\} on \$\{props\.hub\}\.`\}\s*ok="Remove"\s*danger/);
  const M = tsx.Harnesses;
  for (const words of ["Harnesses", "Providers", "Add provider", "pill-router", "Not connected", "Defaults", "Default model", "Personal and Home threads, and a new project's roles.", "Naming threads", "Model prices", "Install", "Fallbacks", "Add fallback"]) {
    assert.ok(M.includes(words), `Models: ${words}`);
  }
  // pill-router is the first provider, before every account and API provider.
  assert.ok(M.indexOf('name="pill-router"') < M.indexOf("<For each={providers()}"), "pill-router first");
  // A page the window also draws moves through the area while it is on screen, never through the window's detail.
  assert.match(tsx.Auth, /export function openModels\(key: string, title: string\): void \{\s*const modelsGo = modelsGoOf\(\);\s*if \(modelsGo\) modelsGo\(modelsPathOf\(key\)\);/);
  for (const f of ["Harnesses", "PillRouter"]) assert.doesNotMatch(tsx[f], /openDetail\(|closeDetail\(/, f);
});

test("the words the owner named stay: Devices' ways, its buttons, the relay's own address, a harness's sections", () => {
  for (const words of ["Pair a device", "Pair through", "New link", "Copy pairing link", "Turn on relay", "Turn on Tailscale", "Use pill.link", "Sign out", "Approve", "Deny", "Signed in", "Relay"]) {
    assert.ok(tsx.Devices.includes(words), `Devices: ${words}`);
  }
  for (const words of ["Transcription", "Cleanup", "Vocabulary", "Save prompt", "Reset default", "Turn off"]) assert.ok(tsx.Dictation.includes(words), `Dictation: ${words}`);
  for (const words of ["Read aloud", "Voice", "Pace", "Try", "Listen for an answer"]) assert.ok(tsx.ReadAloud.includes(words), `ReadAloud: ${words}`);
  for (const words of ["Disconnect", "Change connection"]) assert.ok(tsx.PillRouter.includes(words), `PillRouter: ${words}`);
});

test("Access, the first kind: each row holds at once, some asks which first, a loss asks first and then forces", () => {
  const R = tsx.Reach;
  assert.match(R, /export function ReachSection\(props: \{ target: ReachTarget; row: Row; name: string \}\)/);
  for (const words of ['name="Projects"', 'name="Except"', 'name="Which projects"', 'name="Which compartments"', "name={PERSONAL()}", 'name="Which threads"', 'name="Channels"', '"All projects"', '"Some projects"', '"Compartments"', '"All threads"', '"Some threads"', "Done", "No match"]) {
    assert.ok(R.includes(words), `Access: ${words}`);
  }
  // Each change is sent as it is made; refused for what stands on the thing, it asks, and its yes forces.
  assert.match(R, /act\("reach\.set", \{ target: props\.target, reach: tidy\(next\), force: !!force \}\)/);
  assert.match(R, /title=\{`\$\{props\.name\} is in use`\}/);
  // The question's lead and yes come from the shared helpers (MOBILITY-S3), and the yes still names one thread it
  // unbinds, or "them" for more; a change that clears where threads run says so instead.
  assert.match(R, /<AskFirst[\s\S]*?lead=\{askedLead\(held\(\)\)\}\s*ok=\{askedOk\(held\(\)\)\}/);
  const { askedOk } = pick(R, ["askedOk"]);
  assert.equal(askedOk({ next: null, lost: ["Atlas"] }), "Unbind Atlas");
  assert.equal(askedOk({ next: null, lost: ["Atlas", "Nova"] }), "Unbind them");
  assert.equal(askedOk(null), "Unbind them");
  assert.equal(askedOk({ next: null, lost: ["Atlas"], clears: true }), "Clear where it runs");
  assert.equal(askedOk({ next: null, lost: ["Atlas", "Nova"], clears: true }), "Clear where they run");
  // Forcing that keeps some or every one blocked there (N1-b) clears nothing for them: it saves the reach anyway.
  assert.equal(askedOk({ next: null, lost: ["Atlas"], clears: true, keeps: "all" }), "Save anyway");
  assert.equal(askedOk({ next: null, lost: ["Atlas", "Nova"], clears: true, keeps: "some" }), "Save anyway");
  // The yes forces the held change, once until it answers (oncePending; uux-wave5-c-settings pins the guard).
  assert.match(R, /const unbind = oncePending\(\s*\(\) => \{\s*const h = held\(\);\s*return h \? set\(h\.next, h\)/);
  assert.match(R, /onOk=\{\(\) => held\(\) && void unbind\(\)\}/);
  // A choice of some holds only once one is named.
  assert.match(R, /least=\{1\}[\s\S]*?open=\{asking\(\) === "which"\}/);
  // A provider's page in the area draws it in place of the window's sheet.
  assert.match(tsx.Auth, /<Show when=\{inModelsArea\(\)\}>\s*<ReachSection target=\{\{ kind: "account", account: name \}\}/);
});

/** Top-level functions and consts of a source file, by name, transpiled together and run: the pages' own logic. */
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

test("a harness's own switch for each model: gated on the hub's record of settings, defaulting as the hub does (#9980)", () => {
  const H = tsx.Harnesses;
  assert.match(H, /name: "harness\.set_model", args: \{ harness: harnessId\(props\.harness\), source: source\(\), model, enabled \}/);
  // P1-3: shown only where the hub's record of settings lists harness.set_model with `source` in its args, never by a
  // constant or by sending to see.
  assert.doesNotMatch(H, /HARNESS_MODELS_ON/);
  assert.match(H, /const ready = \(\) => harnessModelsTaken\(settings\(\)\);/);
  const G = pick(H, ["schemaNames", "harnessModelsTaken"]);
  const withSource = { type: "object", properties: { harness: {}, source: { type: ["string", "null"] }, model: {}, enabled: {} } };
  assert.equal(G.harnessModelsTaken(null), false);
  assert.equal(G.harnessModelsTaken([{ commands: [{ name: "harness.set_auth", args: withSource }] }]), false);
  assert.equal(G.harnessModelsTaken([{ commands: [{ name: "harness.set_model", args: { type: "object", properties: { harness: {}, model: {} } } }] }]), false);
  assert.equal(G.harnessModelsTaken([{ commands: [{ name: "harness.set_model", args: withSource }] }]), true);
  assert.equal(G.harnessModelsTaken([{ commands: [{ name: "harness.set_model", args: { allOf: [{ $ref: "#/x" }, withSource] } }] }]), true);
  const F = pick(H, ["harnessModelsOf", "harnessModelOn", "sourceModelOn"], ['const harnessId = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-");', 'const pillRouterModelDefaultFor = (pr, h, m) => m.enabled !== false && !(h === "muse" && m.tier_kinds?.join() === "api");']);
  // The source keys as the hub keys them: the page reads `sourceKey` itself (pinned in model-harnesses.test.mjs), so a
  // provider since removed, or Pi not set up, has no source and its page never says "0 of 0 on" (#14045 Minor; R1 M1).
  assert.doesNotMatch(H, /function sourceKeyOf\(/);
  assert.match(H, /const source = \(\) => sourceKey\(props\.harness, props\.auth\);/);
  // Nor "0 of 0 on" with a source but no model it could run, or has its own word on: a provider turned off (whatever
  // its catalog), or pill-router with every model off (#28877).
  assert.match(H, /<Show when=\{showsHarnessModels\(ready\(\), source\(\), listed\(\)\.length, picks\(\)\)\}>/);
  assert.match(H, /<Show when=\{listed\(\)\.length\}>\s*<span class="u-set-note">/, "with none, no count");
  const S = pick(H, ["showsHarnessModels"]);
  assert.equal(S.showsHarnessModels(true, "api:openrouter", 0), false, "a source with no model it could run, or has its own word on");
  assert.equal(S.showsHarnessModels(true, "account", 0), false);
  assert.equal(S.showsHarnessModels(true, null, 3), false, "no source");
  assert.equal(S.showsHarnessModels(false, "api:openrouter", 3), false, "the hub takes no switch");
  assert.equal(S.showsHarnessModels(true, "api:openrouter", 1), true);
  // Where its models are picked in the Add models sheet, the way back to it stays with none on.
  assert.equal(S.showsHarnessModels(true, "api:openrouter", 0, true), true);
  assert.equal(S.showsHarnessModels(true, null, 0, true), false);
  assert.equal(S.showsHarnessModels(false, "api:openrouter", 0, true), false);
  // Auto on Naming and Memory re-reads with each input the hub's pick reads (R1 M2): routing and pill-router's switches.
  assert.match(H, /\|\$\{JSON\.stringify\(m\.workspace\(\)\?\.routing \?\? null\)\}\|\$\{pillRouterSwitches\(m\.workspace\(\)\)\}`/);
  assert.match(read("settings/Memory.tsx"), /\$\{JSON\.stringify\(m\.workspace\(\)\?\.routing \?\? null\)\}\\u0001\$\{pillRouterSwitches\(m\.workspace\(\)\)\}`/);
  // The pill-router panel says "0 on", not "None for X yet", when the harness itself turned each model off (R1 M3).
  // Turned off on pill-router's own page for every harness counts too: every switch is set aside (#29238 m1).
  assert.match(tsx.PillRouter, /const allTurnedOff = \(\) => !served\(\)\.length && pillRouterModels\(props\.pillRouter\)\.some\(\(m\) => pillRouterCouldOffer\(props\.pillRouter, str\(m\.id\), props\.harness\)\);/);
  assert.match(tsx.PillRouter, /allTurnedOff\(\) \? "0 on" : `None for \$\{harnessLabel\(props\.harness\)\} yet`/);
  const routing = { harness_models: { "claude-code": { account: { "opus-5": false } } } };
  assert.deepEqual(F.harnessModelsOf(routing, "claude-code", "account"), { "opus-5": false });
  assert.deepEqual(F.harnessModelsOf(routing, "codex", "account"), {});
  // P2-3 (Hive's ruling): with no word of its own a model follows its source's switch, as the hub has it, on every
  // source; the harness's own word wins either way.
  assert.equal(F.harnessModelOn(undefined, true), true);
  assert.equal(F.harnessModelOn(undefined, false), false);
  assert.equal(F.harnessModelOn(false, true), false);
  assert.equal(F.harnessModelOn(true, false), true);
  const zen = { mode: "api", name: "Zen", provider: { catalog: { models: { "glm-5": { enabled: true }, "kimi-3": { enabled: false } } } } };
  assert.equal(F.sourceModelOn(zen, "glm-5", null, "pi"), true);
  assert.equal(F.sourceModelOn(zen, "kimi-3", null, "pi"), false);
  assert.equal(F.sourceModelOn({ mode: "api", name: "Gone", provider: null }, "glm-5", null, "pi"), false);
  const router = { models: { "opus-5": { enabled: false }, "gpt-6": { enabled: true } } };
  assert.equal(F.sourceModelOn({ mode: "pill_router" }, "opus-5", router, "pi"), false);
  assert.equal(F.sourceModelOn({ mode: "pill_router" }, "gpt-6", router, "pi"), true);
  // On pill-router, what is on for this harness by default (`pillRouterModelDefaultFor`, held in model-harnesses.test.mjs).
  const byKey = { models: { "gpt-6": { enabled: true, tier_kinds: ["api"] } } };
  assert.deepEqual(["muse", "pi"].map((h) => F.sourceModelOn({ mode: "pill_router" }, "gpt-6", byKey, h)), [false, true]);
  // Muse Code's are picked in the Add models sheet on pill-router too, and those off by default are listed to turn on.
  assert.match(H, /const picks = \(\) => picksModels\(\) && \(\(props\.auth\.mode === "api" && !!props\.auth\.provider\) \|\| \(onRouter\(\) && routedTo\(props\.harness, props\.d\.pillRouter\(\)\)\.length > 0\)\) && runnable\(/);
  assert.match(H, /const onRouter = \(\) => props\.auth\.mode === "pill_router" && harnessId\(props\.harness\) === "muse";/);
  // Each says how it is paid for, the switch described by it, only where the listed ones differ.
  assert.match(H, /return new Set\(\[\.\.\.by\.values\(\)\]\.flat\(\)\)\.size > 1 \? by : new Map/);
  assert.match(H, /<span id=\{kinds\}>\s*<EntryMeta e=\{\{ origins: origins\(\), caps: \[\], context: "", available: true \}\} \/>\s*<\/span>\s*<\/Show>\s*<SwitchSays /);
  assert.match(H, /describedBy=\{\[origins\(\)\.length \? kinds : "", switches\.why\(str\(m\(\)\.name\)\) \? said : ""\]/);
  assert.match(H, /\|\| offByDefault\(m, props\.harness, props\.d\.accounts\(\), props\.auth, props\.d\.pillRouter\(\)\) \|\|/);
  assert.equal(F.sourceModelOn({ mode: "account", account: { catalog: { models: { "opus-5": { enabled: false } } } } }, "opus-5", null, "pi"), false);
  assert.equal(F.sourceModelOn({ mode: "account", account: {} }, "sonnet-5", null, "pi"), true);
  // Models stands between where its models come from and Installation, and Remove is last; Skills & MCP servers go.
  assert.match(H, /\{props\.models\}[\s\S]*?<InstallationSection[\s\S]*?<RemoveSection/);
  assert.doesNotMatch(H, /ToolsSection|Skills &amp; MCP servers|>\s*Skills & MCP servers/);
});

test("P1-2: a sign-in account opens the account's own page, never an API provider's, and sends no api_provider.*", () => {
  const H = tsx.Harnesses;
  // The choice is made by the row's kind, once the accounts are read.
  assert.match(H, /const isAccount = \(\) => !!acct\(\) && !isApiProvider\(acct\(\)!\);/);
  assert.match(H, /<Show\s+when=\{isAccount\(\)\}\s+fallback=\{\s*<Show when=\{!arriving\(\)\} fallback=\{<p class="us-none" role="status">\{adding\(\) \? "Adding provider" : "Adding this account…"\}<\/p>\}>\s*<ProviderPage [^>]*\/>\s*<\/Show>\s*\}\s*>\s*<AccountPage name=\{props\.name\} d=\{props\.d\} \/>/);
  // An account on its way (its sign-in link before its row) is neither page: no Remove that would send api_provider.remove.
  assert.match(H, /const arriving = \(\) => !acct\(\) && onItsWay\(props\.name\);/);
  assert.match(H, /function onItsWay\(name: string\): boolean \{\s*const link = links\(\)\[name\];\s*return arrivingOf\(\)\.has\(name\) \|\| \(!!link && !landedLinks\.has\(link\)\);/);
  // Everything the account's page draws: its own body, and the parts it mounts from Auth.tsx and Resets.tsx.
  const body = (src, name) => {
    const at = src.search(new RegExp(`export function ${name}\\b`));
    assert.ok(at >= 0, name);
    return src.slice(at, src.indexOf("\n}\n", at));
  };
  const page = body(H, "AccountPage");
  for (const part of ["AccountPanel", "ModelsPanel", "UsageWindows", "BankedRows"]) assert.ok(page.includes(`<${part}`), `the account page draws ${part}`);
  const drawn = [page, body(tsx.Auth, "AccountPanel"), body(tsx.Auth, "ModelsPanel"), body(tsx.Auth, "UsageWindows"), body(read("settings/Resets.tsx"), "BankedRows")];
  for (const src of drawn) {
    assert.doesNotMatch(src, /"api_provider\.[a-z_]+"/, "no api_provider.* from an account's page");
    assert.doesNotMatch(src, /<ReachSection|<ReachSheet|AccessSection/, "no Access on an account's page (G43)");
  }
  // Signing out of an account still asks first, as the window did: the button opens the confirm, titled by
  // `signOutWords` ("Sign out of {label}?", or the account's name for a sign-in two added harnesses share).
  assert.match(tsx.Auth, /<Btn aria-label=\{outWords\(\)\.name\} onClick=\{\(\) => setAsking\(true\)\}>/);
  assert.match(tsx.Auth, /open=\{asking\(\)\}\s*title=\{outWords\(\)\.title\}/);
  assert.match(read("settings/harnessAuth.ts"), /title: `Sign out of \$\{label\}\?`/);
});

test("each loss asks first: Remove {harness}, Turn off {provider}, Remove {model}", () => {
  const H = tsx.Harnesses;
  assert.match(H, /\/\/ Always asked first[^\n]*\n\s*setAsking\(c\);/);
  assert.doesNotMatch(H, /else void removeNow\(\);/);
  assert.match(H, /lead=\{asking\(\) && clearsAny\(asking\(\)!\) \? "What runs on it is cleared\." : "Nothing else stops\."\}/);
  const A = tsx.Auth;
  assert.match(A, /onCheckedChange=\{\(on: boolean\) => \(on \? void act\("account\.turn_on", \{ account: name \}\) : setTurningOff\(true\)\)\}/);
  assert.match(A, /title=\{`Turn off \$\{name\}\?`\}[\s\S]*?ok="Turn off"/);
  assert.match(A, /onClick=\{\(\) => setRemoving\(\{ model: m\(\)\.name, label: label\(\) \}\)\}/);
  assert.match(A, /title=\{`Remove \$\{removing\(\)\?\.label \?\? ""\}\?`\}/);
  assert.match(A, /toast\(`\$\{r\.label\} removed`\)/);
});

test("behaviour: Back from a provider lands on Models; Pair a device counts only who came; a deny makes a new link; a held model's row holds no button", () => {
  // P2-2: `models/provider` (Back from provider/<id|router|add>) is the page Models, never a blank provider.
  const M = pick(tsx.Harnesses, ["modelsPageOf"]);
  assert.equal(M.modelsPageOf(["provider"]), "models");
  assert.equal(M.modelsPageOf([]), "models");
  assert.equal(M.modelsPageOf(["provider", "Zen"]), "provider");
  assert.equal(M.modelsPageOf(["provider", "router"]), "router");
  assert.equal(M.modelsPageOf(["provider", "add"]), "provider-add");
  assert.equal(M.modelsPageOf(["provider", "add", "router"]), "router-connect");
  assert.equal(M.modelsPageOf(["claude-code"]), "harness");
  assert.equal(M.modelsPageOf(["naming"]), "naming");
  assert.equal(M.modelsPageOf(["prices"]), "prices");
  assert.match(tsx.Harnesses, /if \(!b\) return "Models";/);
  // P2-4: before the rows are read nobody is new; after, only who was not in that first list.
  const D = pick(tsx.Devices, ["pairedSince", "remintsOnDeny"], [STR]);
  const rows = [{ id: "mac" }, { id: "iphone" }, { id: "ipad" }];
  assert.deepEqual(D.pairedSince(null, rows), []);
  assert.deepEqual(D.pairedSince(new Set(["mac", "iphone"]), rows), [{ id: "ipad" }]);
  assert.deepEqual(D.pairedSince(new Set(["mac", "iphone", "ipad"]), rows), []);
  assert.match(tsx.Devices, /createEffect\(\s*\(\) => d\.loaded\(\),\s*\(l\) => void \(l && !before\(\) && setBefore\(/);
  // P2-5: a deny on the link on screen makes a new one; a deny on another link leaves it.
  assert.equal(D.remintsOnDeny("enr_1", "enr_1"), true);
  assert.equal(D.remintsOnDeny("enr_1", "enr_2"), false);
  assert.equal(D.remintsOnDeny("", ""), false);
  assert.match(tsx.Devices, /<WaitingSection onAnswered=\{\(r, yes\) => void \(!yes && setDenied\(str\(r\.enrollment\)\)\)\} \/>/);
  // P2-9: a held model's row is one button to its page with none inside; one the hub lacks keeps its buttons.
  const V = pick(tsx.Dictation, ["rowActions"]);
  assert.deepEqual(V.rowActions(true, [{ act: "cancel_runner" }]), []);
  assert.deepEqual(V.rowActions(false, [{ act: "install" }]), [{ act: "install" }]);
  assert.match(tsx.Dictation, /const setup = \(\) => setupSays\(props\.m, view\(\)\);/, "a runner on its way is said on the held row (setup-wait.test.mjs)");
});

/** `since` and the `ago` it hands over to from a minute on, as the app has them. */
const [{ since, saysDate, lastSince, agoWithin }, { ago }, { ruleUse }, { localeNow, localeReadBy }, { dayWords: dayIn, timeWords }] = await loadMany(["settings/since", "kit/say", "settings/remoteCommands", "i18n/current", "i18n/timeWords"]);

/** What is read while the app speaks `locale`. */
const speaking = (locale, read) => {
  localeReadBy(() => locale);
  try {
    return read();
  } finally {
    localeReadBy(() => "en");
  }
};

/** `deviceState.ts`'s own words of when devices were last active, run as they are over the app's own `ago`. */
const deviceSays = () => {
  const state = read("settings/deviceState.ts");
  const body = `${read("attach/entityMeta.ts").match(/export function fullTime[\s\S]*?\n\}/)[0]}\n${state.slice(state.indexOf("/** What a device runs"))}`;
  const js = ts.transpileModule(`${STR}\n${body.replaceAll("export ", "")}\nreturn { runsOf, mayBeMachine, linkableMachines, deviceActivityOf, deviceLineOf, deviceSaidAsDate, sortDevices };`, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  return new Function("ago", "saysDate", "localeNow", "dayIn", "timeWords", js)(ago, saysDate, localeNow, dayIn, timeWords);
};

test("how long ago in Settings: the seconds of the first minute, then the words every other screen says", () => {
  const [S, MIN, H, D] = [1000, 60_000, 3_600_000, 86_400_000];
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  for (const [gone, text] of [
    [-5 * S, "0 s ago"],
    [0, "0 s ago"],
    [999, "0 s ago"],
    [2 * S, "2 s ago"],
    [59.5 * S, "59 s ago"],
    [MIN - 1, "59 s ago"],
    [MIN, "1 min ago"],
    [2 * MIN - 1, "1 min ago"],
    [14.9 * MIN, "14 min ago"],
    [H - 1, "59 min ago"],
    [H, "1 h ago"],
    [90 * MIN, "1 h ago"],
    [D - 1, "23 h ago"],
    [D, "1 d ago"],
    [36 * H, "1 d ago"],
    [7 * D - 1, "6 d ago"],
    [7 * D, "20 Dec"],
    [14 * D, "13 Dec"],
    [361 * D, "31 Dec 2025"],
  ]) assert.equal(since(now - gone, now), text, `${gone / S} s`);
  // Every second of eight days: the seconds count up one by one, and from a minute on it is `ago`'s own word.
  for (let s = 0; s <= 8 * 86_400; s += 1) assert.equal(since(now - s * S, now), s < 60 ? `${s} s ago` : ago(now - s * S, now), `${s} s`);
  // A time that is not known, or is no moment.
  for (const at of [undefined, null, 0, -1, Number.NaN, Infinity, "soon", String(now)]) assert.equal(since(at, now), "", String(at));
});

test("a time said as a date is told from how long ago it was by the time itself, in every language", () => {
  const [S, MIN, H, D] = [1000, 60_000, 3_600_000, 86_400_000];
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  for (const gone of [-5 * S, 0, 59 * S, MIN, 3 * H, 6 * D, 7 * D - 1]) assert.equal(saysDate(now - gone, now), false, `${gone / S} s`);
  for (const gone of [7 * D, 14 * D, 379 * D]) assert.equal(saysDate(now - gone, now), true, `${gone / S} s`);
  for (const at of [undefined, null, 0, -1, Number.NaN, Infinity, "soon", String(now - 14 * D)]) assert.equal(saysDate(at, now), false, String(at));
  // It turns when `ago`'s and `since`'s words do, to the millisecond and at every minute of eight days.
  const dated = { en: /^\d+ [A-Z][a-z]{2}( \d{4})?$/, "zh-CN": /^(\d{4}年)?\d+月\d+日$/, "zh-TW": /^(\d{4}年)?\d+月\d+日$/ };
  for (const [locale, date] of Object.entries(dated)) {
    const same = (gone) => {
      for (const say of [ago, since]) assert.equal(date.test(say(now - gone, now, locale)), saysDate(now - gone, now), `${locale} ${say(now - gone, now, locale)}`);
    };
    for (const gone of [7 * D - 1, 7 * D, 7 * D + 1, 379 * D]) same(gone);
    for (let gone = 0; gone <= 8 * D; gone += MIN) same(gone);
  }
});

test("Settings' times in Chinese: the first minute's seconds, and a date beside a count said as the last", () => {
  const [S, MIN, H, D] = [1000, 60_000, 3_600_000, 86_400_000];
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  for (const [gone, en, cn, tw] of [
    [0, "0 s ago", "0 秒前", "0 秒前"],
    [5 * S, "5 s ago", "5 秒前", "5 秒前"],
    [MIN - 1, "59 s ago", "59 秒前", "59 秒前"],
    [5 * MIN, "5 min ago", "5 分钟前", "5 分鐘前"],
    [3 * H, "3 h ago", "3 小时前", "3 小時前"],
    [7 * D - 1, "6 d ago", "6 天前", "6 天前"],
    [7 * D, "last 20 Dec", "上次 12月20日", "上次 12月20日"],
    [379 * D, "last 13 Dec 2025", "上次 2025年12月13日", "上次 2025年12月13日"],
  ])
    for (const [locale, said] of [["en", en], ["zh-CN", cn], ["zh-TW", tw]]) {
      assert.equal(lastSince(now - gone, now, locale), said);
      assert.equal(since(now - gone, now, locale), said.replace(/^(last|上次) /, ""));
      // The language the app speaks now, with none given: a standing approval's use.
      speaking(locale, () => assert.equal(ruleUse(3, now - gone, now).ago, said));
    }
  for (const locale of ["en", "zh-CN", "zh-TW"]) assert.equal(lastSince(0, now, locale), "", "not known");
});

/** `Devices.tsx`'s own name for a device's More, run as it is. */
const moreLabel = () => {
  const { runsOf, deviceActivityOf } = deviceSays();
  const js = ts.transpileModule(tsx.Devices.match(/export function deviceMoreLabel[\s\S]*?\n\}/)[0].replace("export ", ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  return new Function("runsOf", "deviceActivityOf", "agoWithin", `${STR}\n${js}\nreturn deviceMoreLabel;`)(runsOf, deviceActivityOf, agoWithin);
};

test("a device's More is called by its name and what it runs, so two of one name are told apart", () => {
  const label = moreLabel();
  const name = "MacBook Air";
  assert.equal(label({ name, os: "macOS 26", client: "Safari" }), "More for MacBook Air (macOS 26, Safari)");
  assert.equal(label({ name, os: "macOS 15", client: "Chrome" }), "More for MacBook Air (macOS 15, Chrome)");
  assert.equal(label({ name, os: "macOS 26" }), "More for MacBook Air (macOS 26)");
  assert.equal(label({ name, client: "Safari" }), "More for MacBook Air (Safari)");
  for (const none of [{}, { os: "", client: "" }, { os: null, client: null }]) assert.equal(label({ name, ...none }), "More for MacBook Air");
  for (const blank of ["", "  ", null, undefined]) {
    assert.equal(label({ name: blank, os: "iOS 26", client: "pill.dev app" }), "More for device (iOS 26, pill.dev app)");
    assert.equal(label({ name: blank }), "More for device");
  }
  assert.match(tsx.Devices, /get label\(\) \{\s*return deviceMoreLabel\(x, d\.shown\(\)\.filter\(signsOut\), now\(\), activityKept\(\)\);\s*\},\s*items: \[\{ value: "out", label: "Sign out", danger: true \}\]/);
});

test("two devices with a More that would be called the same: when each was last active is said too, and of no other", () => {
  const label = moreLabel();
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const air = { id: "a", name: "MacBook Air", os: "macOS 26", client: "Safari", last_seen: now - 14 * 60_000 };
  const twin = { ...air, id: "b", last_seen: now - 14 * 86_400_000 };
  const says = (d, peers, kept = true) => label(d, peers, now, kept);
  assert.equal(says(air, [air, twin]), "More for MacBook Air (macOS 26, Safari, last active 14 min ago)");
  assert.equal(says(twin, [air, twin]), "More for MacBook Air (macOS 26, Safari, last active 13 Dec)");
  assert.equal(says({ ...air, connected: true }, [air, twin]), "More for MacBook Air (macOS 26, Safari, active now)");
  assert.equal(says({ ...air, last_seen: now - 5_000 }, [air, twin]), "More for MacBook Air (macOS 26, Safari, last active just now)");
  assert.equal(says({ ...air, last_seen: undefined }, [air, twin]), "More for MacBook Air (macOS 26, Safari)", "never seen: nothing is said of it");
  // Nothing said of what they run; and a blank name, which is the same as another's.
  assert.equal(says({ id: "c", name: "Phone", last_seen: twin.last_seen }, [{ id: "d", name: "Phone" }]), "More for Phone (last active 13 Dec)");
  assert.equal(says({ id: "c", name: "Phone" }, [{ id: "d", name: "Phone" }]), "More for Phone");
  assert.equal(says({ id: "c", name: " ", last_seen: twin.last_seen }, [{ id: "d" }]), "More for device (last active 13 Dec)");
  // One of its own name, system or client is called as before, whenever it was active; so is one beside itself alone.
  const own = "More for MacBook Air (macOS 26, Safari)";
  for (const other of [{ ...twin, name: "MacBook Pro" }, { ...twin, os: "macOS 15" }, { ...twin, client: "Chrome" }]) assert.equal(says(air, [air, other]), own);
  assert.equal(says(air, [air]), own);
  assert.equal(says(air, [{ ...air }]), own, "its own row read again is no other device");
  assert.equal(says(air, []), own);
  assert.equal(label(air), own);
  // A hub that does not keep it: what this screen still holds of it is not read.
  assert.equal(says({ ...air, connected: true }, [air, twin], false), own);
});

test("a device's own page: how long ago over the moment in full, and from a week on that moment alone", () => {
  const { deviceActivityOf, deviceSaidAsDate } = deviceSays();
  const js = ts.transpileModule(tsx.Devices.match(/export function devicePageLastActive[\s\S]*?\n\}/)[0].replace("export ", ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const page = new Function("deviceActivityOf", "deviceSaidAsDate", `${js}\nreturn devicePageLastActive;`)(deviceActivityOf, deviceSaidAsDate);
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const [MIN, D] = [60_000, 86_400_000];
  const gone = (ms) => page({ id: "a", last_seen: now - ms }, false, now, true);
  for (const [ms, text, full] of [[5_000, "Just now", "27 Dec 2026, 11:33"], [14 * MIN, "14 min ago", "27 Dec 2026, 11:20"], [3 * 60 * MIN, "3 h ago", "27 Dec 2026, 08:34"], [7 * D - MIN, "6 d ago", "20 Dec 2026, 11:35"]])
    assert.deepEqual(gone(ms), { active: false, text, title: full, second: full }, text);
  for (const [ms, text] of [[7 * D, "20 Dec 2026, 11:34"], [14 * D, "13 Dec 2026, 11:34"], [361 * D, "31 Dec 2025, 11:34"]]) assert.deepEqual(gone(ms), { active: false, text }, "no second line and no tooltip that say the day again");
  // In Chinese too: how long ago is never taken for the date.
  for (const [locale, min, days] of [["zh-CN", "14 分钟前", "6 天前"], ["zh-TW", "14 分鐘前", "6 天前"]])
    speaking(locale, () => {
      for (const [ms, text, full] of [[14 * MIN, min, "2026年12月27日 11:20"], [7 * D - MIN, days, "2026年12月20日 11:35"]]) assert.deepEqual(gone(ms), { active: false, text, title: full, second: full }, text);
      assert.deepEqual(gone(14 * D), { active: false, text: "2026年12月13日 11:34" });
    });
  assert.deepEqual(page({ id: "a", last_seen: now }, true, now, true), { active: true, text: "Active now" });
  assert.deepEqual(page({ id: "a", connected: true, last_seen: now - 14 * D }, false, now, true), { active: true, text: "Active now" });
  assert.deepEqual(page({ id: "a" }, false, now, true), { active: false, text: "" }, "never seen: the row's dash");
  assert.deepEqual(page({ id: "a", last_seen: now - 14 * D }, false, now, false), { active: false, text: "" }, "a hub that does not keep it");
});

test("signing out another device: the confirm says what it runs and when it was last active, so two of one name are told apart", () => {
  const says = deviceSays();
  const js = ts.transpileModule(tsx.Devices.match(/export function signOutWhich[\s\S]*?\n\}/)[0].replace("export ", ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const which = new Function("runsOf", "deviceLineOf", `${js}\nreturn signOutWhich;`)(says.runsOf, says.deviceLineOf);
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const air = { id: "a", name: "MacBook Air", os: "macOS 26", client: "Safari", last_seen: now - 14 * 60_000 };
  assert.equal(which(air, now, true), "macOS 26, Safari, last active 14 min ago");
  assert.equal(which({ ...air, id: "b", os: "macOS 15", client: "Chrome", last_seen: now - 3 * 86_400_000 }, now, true), "macOS 15, Chrome, last active 3 d ago");
  assert.equal(which({ ...air, os: "macOS 15", client: "Chrome", last_seen: now - 14 * 86_400_000 }, now, true), "macOS 15, Chrome, last active 13 Dec", "from a week on, the date");
  assert.equal(which({ ...air, connected: true }, now, true), "macOS 26, Safari, active now");
  assert.equal(which({ ...air, last_seen: undefined }, now, true), "macOS 26, Safari", "never seen: nothing is said of it");
  assert.equal(which({ id: "c", name: "Phone", last_seen: now - 14 * 60_000 }, now, true), "Last active 14 min ago");
  assert.equal(which({ id: "c", name: "Phone" }, now, true), "");
  // A hub that does not keep it: what this screen still holds of it is not read, what the device runs is.
  assert.equal(which({ ...air, connected: true }, now, false), "macOS 26, Safari");
  assert.equal(which({ id: "c", name: "Phone", connected: true }, now, false), "");
});

test("a sheet drawn in the page's column stands over the window: none of the column's room over it, on the desk or the phone", () => {
  const css = read("design/settings-surfaces.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const none = css.indexOf('html[data-u-at] .us-page .u-set-col > :is(.u-scrim, .u-sheet) {\n  margin-top: 0;\n}');
  // It ties with the phone's 32px over every part: the later one holds.
  const room = css.indexOf('html[data-u-at="phone"] .us-page .u-set-col > :not(:first-child) {');
  assert.ok(room > 0 && none > room, `${room} ${none}`);
});

test("when a device was last active: this one and any connected now, else how long ago with the moment in full, else nothing", () => {
  const { deviceActivityOf, sortDevices } = deviceSays();
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const MIN = 60_000;
  const active = { active: true, text: "Active now", title: "" };
  assert.deepEqual(deviceActivityOf({ id: "a" }, true, now, true), active, "this device, whatever its row says");
  assert.deepEqual(deviceActivityOf({ id: "a", connected: true, last_seen: now - 60 * MIN }, false, now, true), active);
  assert.deepEqual(deviceActivityOf({ id: "a", last_seen: now - 14 * MIN }, false, now, true), { active: false, text: "14 min ago", title: "27 Dec 2026, 11:20" });
  assert.equal(deviceActivityOf({ id: "a", connected: false, last_seen: now - 3 * 24 * 60 * MIN }, false, now, true).text, "3 d ago");
  assert.deepEqual(deviceActivityOf({ id: "a", last_seen: now - 14 * 24 * 60 * MIN }, false, now, true), { active: false, text: "13 Dec", title: "13 Dec 2026, 11:34" });
  assert.equal(deviceActivityOf({ id: "a", last_seen: now - 361 * 24 * 60 * MIN }, false, now, true).text, "31 Dec 2025");
  // Within a minute it does not count the seconds; a hub's clock may be a little ahead.
  for (const [ago, text] of [[-5_000, "Just now"], [0, "Just now"], [59_999, "Just now"], [MIN, "1 min ago"]]) assert.equal(deviceActivityOf({ id: "a", last_seen: now - ago }, false, now, true).text, text, String(ago));
  assert.equal(deviceActivityOf({ id: "a", last_seen: now }, false, now, true).title, "27 Dec 2026, 11:34");
  // One from before the hub kept it, or a value that is no moment.
  for (const last_seen of [undefined, null, 0, -1, Number.NaN, "soon", true, "1798378415356"]) assert.deepEqual(deviceActivityOf({ id: "a", last_seen }, false, now, true), { active: false, text: "", title: "" }, String(last_seen));

  // This device, the others active now by name, the last active first, then those never seen, by name.
  const list = [
    { id: "old", name: "Old phone" },
    { id: "days", name: "A tablet", last_seen: now - 4000 * MIN },
    { id: "ipad", name: "iPad", connected: true, last_seen: now - 90 * MIN },
    { id: "attic", name: "Attic Mac" },
    { id: "self", name: "This Mac", connected: true, last_seen: now },
    { id: "desk", name: "Desk", connected: true, last_seen: now - 100 * MIN },
    { id: "mins", name: "Pixel", last_seen: now - 14 * MIN },
  ];
  const before = list.map((d) => d.id);
  assert.deepEqual(sortDevices(list, "self", true).map((d) => d.id), ["self", "desk", "ipad", "mins", "days", "attic", "old"]);
  assert.deepEqual(list.map((d) => d.id), before, "the list given is left as it is");

  // Every list of devices says it by these, and a device's page has its row whatever is known.
  const D = tsx.Devices;
  assert.match(D, /sortDevices\(devices\(\)\.filter\(\(d\) => !d\.revoked\), self\(\), activityKept\(\)\)/);
  assert.match(D, /<li>\s*<LRow name="Last active" second=\{lastAt\(\)\} trail=\{<LastActive page d=\{x\(\)!\} here=\{here\(\)\} now=\{now\(\)\} \/>\} \/>\s*<\/li>/);
  // One never seen is a dash in the list as on its page, and said in words to a screen reader.
  assert.match(D, /<span aria-hidden="true">—<\/span>\s*<span class="sr">Not recorded<\/span>/);
});

test("Notifications' devices: in Devices' order, each told by what it runs and when it was last active, and kept by its id", () => {
  const { deviceLineOf } = deviceSays();
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const line = (d, here = false) => deviceLineOf({ id: "a", name: "MacBook Air", ...d }, here, now, true);
  assert.equal(line({ os: "macOS 26", client: "Chrome", connected: true }, true), "macOS 26, Chrome, this device");
  assert.equal(line({ os: "iOS 26", client: "pill.dev app", connected: true }), "iOS 26, pill.dev app, active now");
  assert.equal(line({ os: "macOS 26", client: "Safari", last_seen: now - 14 * 60_000 }), "macOS 26, Safari, last active 14 min ago");
  assert.equal(line({ os: "macOS 26", client: "Safari", last_seen: now - 5_000 }), "macOS 26, Safari, last active just now");
  assert.equal(line({ os: "macOS 15", client: "Chrome", last_seen: now - 14 * 86_400_000 }), "macOS 15, Chrome, last active 13 Dec");
  assert.equal(line({ os: "macOS 14", client: "Firefox" }), "macOS 14, Firefox", "never seen: no dash");
  // With nothing said of what it runs, its first word is a sentence's.
  assert.equal(line({}, true), "This device");
  assert.equal(line({ connected: true }), "Active now");
  assert.equal(line({ last_seen: now - 14 * 60_000 }), "Last active 14 min ago");
  assert.equal(line({ last_seen: now - 14 * 86_400_000 }), "Last active 13 Dec");
  assert.equal(line({}), "");

  const N = read("settings/Notifications.tsx");
  assert.match(N, /sortDevices\(ownDevices\(devices\(\)\), self\(\), activityKept\(\)\)/);
  assert.match(N, /<For each=\{shownDevices\(\)\} keyed=\{\(d\) => str\(d\.id\)\}>/, "a row keeps the keyboard as its device comes and goes");
});

test("a hub that does not say it keeps when devices were last active: what this device still holds of it is not read", () => {
  const { deviceActivityOf, deviceLineOf, sortDevices } = deviceSays();
  const now = Date.now();
  // Held from a newer hub this one replaced: connected then, and never taken back.
  const held = { id: "phone", name: "Phone", os: "iOS 26", client: "Safari", connected: true, last_seen: now - 60_000 };
  assert.deepEqual(deviceActivityOf(held, false, now, false), { active: false, text: "", title: "" });
  assert.equal(deviceLineOf(held, false, now, false), "");
  // This device, as it was said before.
  assert.deepEqual(deviceActivityOf({ ...held, id: "self" }, true, now, false), { active: false, text: "Now", title: "" });
  assert.equal(deviceLineOf({ ...held, id: "self" }, true, now, false), "This device");
  assert.deepEqual(sortDevices([held, { id: "b", name: "Attic" }, { id: "self", name: "Zed" }], "self", false).map((d) => d.id), ["self", "b", "phone"], "by name, connected or not");

  // Every place asks the hub's own word for it, and a device's page has no row of it.
  const D = tsx.Devices;
  assert.match(D, /const activityKept = \(\): boolean => hasFeature\("device_last_active"\);/);
  assert.match(read("settings/Notifications.tsx"), /const activityKept = \(\) => hasFeature\("device_last_active"\);/);
  assert.match(D, /<Show when=\{activityKept\(\)\}>\s*<li>\s*<LRow name="Last active"/);
  assert.match(D, /activityKept\(\) \? "Last active" : "Last seen"/);
  for (const f of ["Devices.tsx", "Notifications.tsx"]) assert.doesNotMatch(read(`settings/${f}`), /\.(last_seen|connected)\b/, `${f} reads neither by itself`);
});

test("a device's Machine: which may be chosen, by whom, and only on a hub that keeps it", () => {
  const { linkableMachines, mayBeMachine } = deviceSays();
  const nodes = [
    { id: "mini", name: "Mac mini" },
    { id: "air", name: "Air" },
    { id: "gone", name: "Old Mac", revoked: true },
    { id: "boat", name: "bt-1f2e", sandbox: "sbx_1" },
    { id: "srv", name: "Server", agent_managed: { integration_id: "aws" } },
  ];
  assert.deepEqual(linkableMachines(nodes, "").map((n) => n.id), ["air", "mini"], "paired machines alone, by name");
  assert.deepEqual(linkableMachines(nodes, "mini").map((n) => n.id), ["air", "mini"]);
  assert.deepEqual(linkableMachines(nodes, "srv").map((n) => n.id), ["air", "mini", "srv"], "the one it is linked to stays listed");
  const row = tsx.Devices.match(/function MachineRow[\s\S]*?\n\}/)[0];
  // A phone or a tablet is no machine: its row is there only while it is linked, to be taken away.
  assert.match(row, /<Show when=\{deviceNodeOffered\(\) && \(!!linked\(\) \|\| \(mayBeMachine\(props\.d\) && machines\(\)\.length > 0\)\)\}>/);
  for (const os of ["iOS 26", "iPadOS 26.1", "Android 16", "iOS"]) assert.equal(mayBeMachine({ os }), false, os);
  for (const os of ["macOS 26", "Ubuntu 24.04", "Windows 11", "", undefined, "iOSish"]) assert.equal(mayBeMachine({ os }), true, String(os));
  assert.match(row, /const mayChoose = \(\) => props\.mine \|\| me\(\)\?\.role === "owner";/);
  assert.match(row, /run\("device\.set_node", \{ device: str\(props\.d\.id\), node: node \|\| null \}\)/);
  // The sheet closes on the press, the row says the pick at once, and a refusal is a toast: nothing waits in the sheet.
  assert.match(row, /if \(busy\(\)\) return;\s*setOpen\(false\);\s*if \(node === linked\(\)\) return;\s*setChosen\(\{ node, rev: Infinity \}\);/);
  assert.match(row, /setChosen\(a\.ok \? \{ node, rev: a\.rev \} : null\);\s*if \(!a\.ok\) toast\(\{ text: a\.why, tone: "fault" \}\);/);
  assert.doesNotMatch(row, /<Why\b/);
  // The machines are read with the devices, by the page: none is named "A machine" while they are on their way.
  assert.match(row, /\(props\.loaded \? "A machine" : ""\)/);
  assert.doesNotMatch(row, /useRows/);
  assert.match(tsx.Devices.match(/function DevicePage[\s\S]*?\n\}/)[0], /const d = useDevicesData\(\);\s*const nodes = useRowsLoaded\("node", /);
  assert.match(tsx.Devices, /<MachineRow d=\{x\(\)!\} mine=\{own\(\)\} nodes=\{nodes\.rows\(\)\} loaded=\{nodes\.loaded\(\)\} \/>\s*<Show when=\{activityKept\(\)\}>\s*<li>\s*<LRow name="Last active"/, "above Last active");
  assert.doesNotMatch(row, /[>"`](Node|Nodes)\b/, "a machine, never a node");
  // Offered only where the hub said both: it knows the command, and shows when devices were last active.
  assert.match(read("features.ts"), /export const deviceNodeOffered = \(\): boolean => hasFeature\("device_last_active"\) && status\(\)\?\.features\?\.includes\(DEVICE_NODE_LINK_FEATURE\) === true;/);
  const wire = readFileSync(resolve(SRC, "../../../crates/proto/src/client.rs"), "utf8");
  const word = wire.match(/DEVICE_NODE_LINK_FEATURE: &str = "([^"]+)"/)[1];
  assert.equal(read("features.ts").match(/DEVICE_NODE_LINK_FEATURE = "([^"]+)"/)[1], word, "the hub's own word");
  // The hub answers with the frames' features both sides named: one this client never says is never said to it.
  const frames = readFileSync(resolve(SRC, "../../sync/src/frames.ts"), "utf8");
  assert.equal(frames.match(/DEVICE_NODE_LINK = "([^"]+)"/)[1], word);
  assert.match(frames, /export const FEATURES: readonly string\[\] = \[[^\]]*\bDEVICE_NODE_LINK\b[^\]]*\];/, "said in the hello");
});

test("the desktop app's screen is linked to its machine once, and never again after it was", () => {
  const src = read("shell/deviceNode.ts");
  const linkStep = new Function(ts.transpileModule(`${STR}\n${src.match(/export function linkStep[\s\S]*?\n\}/)[0].replace("export ", "")}\nreturn linkStep;`, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText)();
  const [device, node] = [{ id: "dev" }, { id: "nod" }];
  assert.equal(linkStep(device, node, false), "link");
  assert.equal(linkStep(device, node, true), "", "tried before, or its member took it away");
  assert.equal(linkStep({ ...device, node: "nod" }, node, false), "keep", "linked as it was paired: known, so taken away it stays away");
  assert.equal(linkStep({ ...device, node: "other" }, node, false), "keep", "its member's own choice");
  for (const [d, n] of [[undefined, node], [null, node], [{ ...device, revoked: true }, node], [device, undefined], [device, null], [device, { ...node, revoked: true }], [device, { ...node, sandbox: "sbx" }]]) assert.equal(linkStep(d, n, false), "");
  assert.match(src, /desktopMode\(\) !== "local"/, "never connected to another device's Pill");
  assert.match(read("App.tsx"), /"__pillHere" in globalThis && import\("\.\/shell\/deviceNode"\)/, "fetched by the desktop app alone");
});

/** `linkThisDevice` as the desktop app starts it, over a stand-in of the sync: what it sends, and what it keeps. */
async function desktopApp({ caughtUp = false, device = { id: "dev" }, node = { id: "nod" }, answer = { ok: true }, kept = {} } = {}) {
  const at = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
  const solid = await import(at);
  const held = new Map(Object.entries(kept));
  const [status, setStatus] = solid.createSignal({ caughtUp, device: "dev" }, { ownedWrite: true });
  const [rows, setRows] = solid.createSignal({ device, node }, { ownedWrite: true });
  const sent = [];
  globalThis.__deviceNode = { status, useRow: (kind, id) => () => (id() ? rows()[kind] : undefined), send: (name, args) => (sent.push([name, args]), { answer: Promise.resolve().then(() => (typeof answer === "function" ? answer() : answer)) }) };
  globalThis.localStorage = { getItem: (k) => held.get(k) ?? null, setItem: (k, v) => void held.set(k, v) };
  const [{ linkThisDevice }] = await loadMany(["shell/deviceNode"], {
    "solid-js": `import { createEffect, createRoot, runWithOwner } from "${at}";`,
    "../features": "const deviceNodeOffered = () => true;",
    "../settings/integrations/api": "const hereMachine = () => 'nod';",
    "../settings/deviceState": "const selfDevice = () => globalThis.__deviceNode.status().device;",
    "../sync": "const { send, status, useRow } = globalThis.__deviceNode;",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : '');",
    "./workspace": "const desktopMode = () => 'local';",
  });
  const settle = async () => {
    for (let i = 0; i < 5; i++) solid.flush(), await new Promise((r) => setTimeout(r, 0));
  };
  linkThisDevice();
  await settle();
  return { sent, held, settle, setStatus, setRows };
}
const LINK = [["device.set_node", { device: "dev", node: "nod" }]];
const TRIED = "pill.device-node.dev.nod";

test("the desktop app links its screen only once caught up: a copy kept from before never undoes what its member chose since", async () => {
  const storage = globalThis.localStorage;
  try {
    // The copy still says no machine: another screen linked it to one, or this machine lost its access, meanwhile.
    for (const now of [{ device: { id: "dev", node: "other" }, node: { id: "nod" } }, { device: { id: "dev" }, node: { id: "nod", revoked: true } }]) {
      const app = await desktopApp();
      assert.deepEqual(app.sent, [], "nothing is sent by a copy that is behind");
      app.setRows(now);
      app.setStatus({ caughtUp: true, device: "dev" });
      await app.settle();
      assert.deepEqual(app.sent, [], "nor once it has the choice");
      assert.equal(app.held.has(TRIED), !!now.device.node, "which stands, taken away again too");
    }
    const app = await desktopApp();
    app.setStatus({ caughtUp: true, device: "dev" });
    await app.settle();
    assert.deepEqual(app.sent, LINK, "caught up and still on none, it is linked");
    // The line drops and catches up again: once a start.
    app.setStatus({ caughtUp: false, device: "dev" });
    await app.settle();
    app.setStatus({ caughtUp: true, device: "dev" });
    await app.settle();
    assert.deepEqual(app.sent, LINK);
  } finally {
    globalThis.localStorage = storage;
    delete globalThis.__deviceNode;
  }
});

test("a link the hub could not make just then is asked for again at the next start; one made, or refused for good, never", async () => {
  const storage = globalThis.localStorage;
  const refused = (why) => ({ ok: false, rejected: { why }, reason: why });
  try {
    for (const [what, answer, settled] of [
      ["ok", { ok: true }, true],
      ["not_allowed", refused("not_allowed"), true],
      ["invalid", refused("invalid"), true],
      ["not_found", refused("not_found"), true],
      ["failed (its disk is full)", refused("failed"), false],
      ["full", refused("full"), false],
      ["conflict (frozen for its move)", refused("conflict"), false],
      ["a refusal with no reason", { ok: false }, false],
      ["an answer that was lost", () => Promise.reject(new Error("the line closed")), false],
    ]) {
      const first = await desktopApp({ caughtUp: true, answer });
      assert.deepEqual([first.sent, first.held.has(TRIED)], [LINK, settled], what);
      // The next start, with what the last one kept.
      const next = await desktopApp({ caughtUp: true, kept: Object.fromEntries(first.held) });
      assert.deepEqual(next.sent, settled ? [] : LINK, `${what}: the next start`);
    }
  } finally {
    globalThis.localStorage = storage;
    delete globalThis.__deviceNode;
  }
});

test("Settings' search finds a device by its name and what it runs: \"mac\" is no iPhone, though it may be linked to a machine", async () => {
  const [{ wordsFound }] = await loadMany(["settings/find"]);
  const { runsOf } = deviceSays();
  const js = ts.transpileModule(tsx.Devices.match(/export function devicesIndex[\s\S]*?\n\}/)[0].replace("export ", ""), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const devices = [{ name: "iPhone", os: "iOS 26", client: "pill.dev app" }, { name: "Studio screen", os: "Ubuntu 24.04", client: "Firefox" }, { name: "MacBook Air", os: "macOS 26", client: "Safari" }];
  const index = new Function("deviceNames", "activityKept", "deviceNodeOffered", "lowBandwidthOffered", `${js}\nreturn devicesIndex;`)(() => devices.map((d) => ({ id: d.name, name: d.name, runs: runsOf(d) })), () => true, () => true, () => true)();
  const found = (typed) => index.filter((e) => wordsFound(`${e.name} ${e.words}`, typed)).map((e) => e.name);
  assert.deepEqual(found("mac"), ["MacBook Air"]);
  assert.deepEqual(found("ios"), ["iPhone"]);
  assert.deepEqual(found("machine"), []);
});

test("the list of areas: what Models, Voice and Devices say of themselves, and what waits there", () => {
  for (const [f, names] of [["Harnesses", ["modelsSays", "modelsWaits"]], ["Dictation", ["voiceSays"]], ["Devices", ["devicesSays", "devicesWaits"]]]) {
    for (const n of names) assert.match(tsx[f], new RegExp(`export const ${n} = \\(\\): (string|number) =>`), `${f}: ${n}`);
  }
  const M = pick(tsx.Harnesses, ["modelsSaysOf"]);
  assert.equal(M.modelsSaysOf([], 3), "3 harnesses");
  assert.equal(M.modelsSaysOf([], 1), "1 harness");
  assert.equal(M.modelsSaysOf(["Sign in again"], 3), "Sign in again");
  assert.equal(M.modelsSaysOf(["Sign in again", "No default model"], 3), "2 need attention");
  const V = pick(tsx.Dictation, ["voiceSaysOf"], [STR]);
  assert.equal(V.voiceSaysOf({ mode: "off" }, []), "Off");
  assert.equal(V.voiceSaysOf({ mode: "api" }, []), "Cloud");
  assert.equal(V.voiceSaysOf({ mode: "local", local_model: "parakeet" }, [{ id: "parakeet", label: "Parakeet v3" }]), "Parakeet v3");
  const D = pick(tsx.Devices, ["devicesSaysOf"]);
  assert.equal(D.devicesSaysOf(3, 1), "Approve sign-in");
  assert.equal(D.devicesSaysOf(3, 0), "3 devices");
  assert.equal(D.devicesSaysOf(1, 0), "1 device");
  assert.equal(D.devicesSaysOf(0, 0), "No devices yet");
  // Voice's "Open API providers" opens Models inside Settings, never the retired window, while the area is on screen.
  assert.match(tsx.Dictation, /onClick=\{\(\) => \(voiceGo\(\) \? voiceGo\(\)!\("models"\) : openProviders\(\)\)\}/);
  // "Naming threads" reads the naming role itself, so the row is right before its page was ever opened.
  assert.match(tsx.Harnesses, /trail=\{<span class="u-set-v">\{namingWords\(roles\(\)\)\}<\/span>\}/);
  // The hub's own name in Voice's words.
  assert.match(tsx.Dictation, /title=\{`Models on \$\{props\.hub\}`\}/);
  assert.match(tsx.Dictation, /lead=\{`Frees \$\{size\(m\(\)!\.bytes\)\} on \$\{props\.hub\}\.`\}/);
});

// ---- Delta 1: Tailscale in each of its states; pill.link by default ------------------------------------------------

/** The named top-level functions and consts of Devices.tsx, compiled alone with `str` from ui.ts. */
function devicesLogic() {
  const src = `${asEnglish(readFileSync(resolve(SRC, "settings/deviceState.ts"), "utf8"))}\n${tsx.Devices}`;
  const cut = (head) => {
    const at = src.indexOf(head);
    assert.ok(at >= 0, head);
    const end = src.indexOf("\n}", at);
    const close = src[end + 2] === ";" ? end + 3 : end + 2;
    return src.slice(at, close);
  };
  const body = [
    'const str = (v: unknown): string => (typeof v === "string" ? v : v == null ? "" : String(v));',
    'type Row = Record<string, unknown>;',
    'type Via = "relay" | "tailscale" | "custom" | "local";',
    cut("export const DEFAULT_RELAY_HOST").split("\n")[0],
    cut("const hostOf ="),
    cut("export function connectionOf"),
    cut("const VIA_NAME").split("\n")[0],
    cut("export function defaultVia"),
    cut("export function wayName"),
    cut("export function wayLacks"),
    cut("export function waysInUse"),
    "return { DEFAULT_RELAY_HOST, hostOf, connectionOf, VIA_NAME, defaultVia, wayName, wayLacks, waysInUse };",
  ].join("\n").replaceAll("export ", "");
  const js = ts.transpileModule(body, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  return new Function(js)();
}

test("pill.link is the relay by default, and a link goes through it when nothing nearer is set", () => {
  const D = devicesLogic();
  assert.equal(D.DEFAULT_RELAY_HOST, "pill.link");
  assert.equal(D.hostOf(""), "pill.link");
  assert.equal(D.hostOf("https://relay.example.com"), "relay.example.com");
  assert.equal(D.VIA_NAME.relay, "pill.link");
  const relay = { on: true, available: true, hub_id: "h", hub_key: "k" };
  assert.equal(D.defaultVia(D.connectionOf({ connection: { relay } })), "relay");
  assert.equal(D.defaultVia(D.connectionOf({ connection: {} })), "local");
  // R13: the relay first when it is ready, then the tailnet and the owner's address as prefer_tailnet orders them.
  assert.equal(D.defaultVia(D.connectionOf({ connection: { relay, tailscale: { found: "hub.tail" }, custom: "https://hub.example" } })), "relay");
  assert.equal(D.defaultVia(D.connectionOf({ connection: { tailscale: { found: "hub.tail" }, custom: "https://hub.example" } })), "tailscale");
  assert.equal(D.defaultVia(D.connectionOf({ connection: { tailscale: { found: "hub.tail" }, custom: "https://hub.example", prefer_tailnet: false } })), "custom");
  assert.equal(D.defaultVia(D.connectionOf({ connection: { relay: { ...relay, hub_key: "" }, tailscale: { found: "hub.tail" } } })), "tailscale");
  // The ways' names, Places' words: the hub's own relay is "Your relay".
  const c0 = D.connectionOf({ connection: {} });
  assert.deepEqual(["relay", "tailscale", "custom", "local"].map((v) => D.wayName(c0, v)), ["pill.link", "Tailscale", "Your address", "Local network"]);
  assert.equal(D.wayName(D.connectionOf({ connection: { relay: { url: "https://relay.example.com" } } }), "relay"), "Your relay");
  // Places' words (P2-7): the local network always counts.
  assert.equal(D.waysInUse(c0), "Local network only");
  assert.equal(D.waysInUse(D.connectionOf({ connection: { relay } })), "pill.link and local network");
  assert.equal(D.waysInUse(D.connectionOf({ connection: { relay: { ...relay, url: "https://relay.example.com" } } })), "Your relay and local network");
  assert.equal(D.waysInUse(D.connectionOf({ connection: { relay, tailscale: { found: "hub.tail" } } })), "3 ways");
  assert.equal(D.waysInUse(D.connectionOf({ connection: { relay, tailscale: { found: "hub.tail" }, custom: "https://hub.example" } })), "4 ways");
  // The way picker lists pill.link first, then Tailscale, then the owner's address, then the local network.
  assert.match(tsx.Devices, /\["relay", "tailscale", "custom", "local"\] as Via\[\]/);
});

test("Tailscale shows in each of its states, with the line that turns it on", () => {
  const D = devicesLogic();
  // Running, sharing nothing yet: the hub says the line that serves it.
  const setup = D.connectionOf({ connection: { tailscale: { setup: "tailscale serve --bg 7878" } } });
  assert.equal(setup.tsOn, true);
  assert.equal(setup.tsFound, "");
  assert.equal(setup.tsSetup, "tailscale serve --bg 7878");
  assert.equal(D.connectionOf({ connection: { tailscale: { on: false, found: "hub.tail" } } }).tsOn, false);
  // What each way lacks, said beside its name in "Pair through": it can still be picked.
  assert.equal(D.wayLacks(setup, "tailscale"), "Not sharing the hub yet");
  assert.equal(D.wayLacks(D.connectionOf({ connection: {} }), "tailscale"), "Not on the hub's computer");
  // P2-6: switched off with the hub's line to share it: Tailscale is on the computer, and is "Off" (Turn on Tailscale).
  assert.equal(D.wayLacks(D.connectionOf({ connection: { tailscale: { on: false, setup: "tailscale serve --bg 7878" } } }), "tailscale"), "Off");
  assert.match(tsx.Devices, /<Show when=\{c\(\)\.tsFound \|\| c\(\)\.tsSetup\} fallback=\{<p class="u-set-none">Tailscale isn't on the hub's computer\.<\/p>\}>/);
  assert.equal(D.wayLacks(D.connectionOf({ connection: { tailscale: { on: false, found: "hub.tail" } } }), "tailscale"), "Off");
  assert.equal(D.wayLacks(D.connectionOf({ connection: { tailscale: { found: "hub.tail" } } }), "tailscale"), "");
  assert.equal(D.wayLacks(D.connectionOf({ connection: {} }), "relay"), "Off");
  assert.equal(D.wayLacks(D.connectionOf({ connection: {} }), "custom"), "Not set");
  assert.equal(D.wayLacks(D.connectionOf({ connection: {} }), "local"), "");
  // TailscaleSetup: the words, and the one line folded under them with its Copy.
  assert.match(tsx.Devices, /export function TailscaleSetup\(props: \{ line: string \}\)/);
  assert.match(tsx.Devices, /Tailscale isn't sharing the hub yet/);
  assert.match(tsx.Devices, /How to turn it on/);
  assert.match(tsx.Devices, /<Cmd lines=\{\[props\.line\]\} label="Copy the line to run on the hub's computer" \/>/);
  // Drawn in both places a way can be not ready: in place of the link, and in "Pair through"'s own line.
  assert.match(tsx.Devices, /fallback=\{<TailscaleSetup line=\{setup\(\)\} \/>\}/);
  assert.match(tsx.Devices, /fallback=\{<TailscaleSetup line=\{c\(\)\.tsSetup\} \/>\}/);
  // And on the page "Pair a device": the sentence over the line to run, as a code line.
  assert.match(tsx.Devices, /Tailscale isn't sharing the hub yet\. Run this on the hub's computer\./);
  assert.match(tsx.Devices, /<Code code=\{c\(\)\.tsSetup\} bare label="The line to run on the hub's computer"/);
  // Turned off, or not on the hub's computer: said, with the button that turns it on when it is there.
  assert.match(tsx.Devices, /Turn on Tailscale to pair through it\./);
  assert.match(tsx.Devices, /Tailscale isn't on the hub's computer\./);
  assert.match(tsx.Devices, /act\("workspace\.set_connection", \{ tailscale: true \}\)/);
  assert.equal((tsx.Devices.match(/Turn on Tailscale/g) ?? []).length >= 4, true, "Turn on Tailscale on the window and on the page");
});

// ---- the stylesheets: unified tokens only -------------------------------------------------------------------------

const LEGACY_USE = /var\(--(?:text|text-2|line|step|ctl|surf|sub|panel|control|control-g|ground|fault|button|on-button|t-[a-z-]+)\s*[,)]/;

test("the pages' ledger rules read colours and type from the unified tokens alone; the retired window is not restyled", () => {
  // The window keeps the base's own rules (#10040: no restyle of the modal window); only the ledger block is this slice's.
  assert.doesNotMatch(accounts + dictationAll, /\.dlw\.sysw|\.dlw\.phw|\.pdr\b|\.pcf\b/, "no rule reaches the retired window");
  const ledger = accounts.slice(accounts.indexOf("/* ==== The pages of Models, Voice and Devices"));
  assert.ok(ledger.length > 1000, "the ledger block is there");
  for (const [name, css] of [["accounts.css (the ledger block)", strip(ledger)]]) {
    assert.doesNotMatch(css, /#[0-9a-fA-F]{3,8}\b/, `${name}: no literal hex colour`);
    assert.doesNotMatch(css, /\b(?:rgb|rgba|hsl|hsla|oklch)\(/, `${name}: no literal colour function`);
    assert.doesNotMatch(css, /orange|--accent|--brand|--warn/i, `${name}: no orange`);
    assert.doesNotMatch(css, LEGACY_USE, `${name}: no shipped colour or type token is read`);
    assert.doesNotMatch(css, /@media[^{]*(?:min|max)-width/, `${name}: no window width query; the phone is html[data-u-at="phone"]`);
    // The kit's column owns the phone's gutter: the ledger adds none of its own (one 16px edge, not 32).
    assert.doesNotMatch(css, /\.u-set-col\s*\{[^}]*padding-inline/, `${name}: no second gutter`);
    // Every --u- token it reads is one unified.css defines.
    const defined = new Set([...unified.matchAll(/(--u-[a-z0-9-]+)\s*:/g)].map((m) => m[1]));
    for (const m of css.matchAll(/var\((--u-[a-z0-9-]+)/g)) assert.ok(defined.has(m[1]), `${name}: ${m[1]} is defined`);
  }
});

test("Voice is a ledger: no boxed card, no legacy list or sheet, and its own rules read the unified tokens alone", () => {
  for (const f of ["Dictation", "ReadAloud"]) {
    const src = tsx[f];
    assert.doesNotMatch(src, /\bsec sys\b|\bsys dk\b|class="[^"]*\bdk[a-z]*\b/, `${f}: a boxed .sec.sys.dk card`);
    assert.doesNotMatch(src, /class="[^"]*\bjl\b|class="[^"]*\b(?:stf|stfa|fld|ton|lk)\b|class="btn\b/, `${f}: a legacy list, sheet, field or button`);
    assert.doesNotMatch(src, /<(?:Sheet|FormRow|TextIn|Titled)\b/, `${f}: a legacy form part`);
    assert.ok(!src.includes("\u00b7"), `${f}: a mid-dot`);
  }
  // Every section of the area is the ledger's own: Cleanup, Terms, Read aloud and Cloud.
  assert.match(tsx.Dictation, /<Sec title="Cleanup" id=\{props\.id\} class="u-set-sec">/);
  assert.match(tsx.Dictation, /<Sec title="Terms" id=\{props\.id\} class="u-set-sec">/);
  assert.match(tsx.Dictation, /<Sec title="Cloud" id=\{uid\("vk"\)\} class="u-set-sec">/);
  assert.match(tsx.ReadAloud, /<Sec title="Read aloud" id=\{ids\.t\} class="u-set-sec">/);
  for (const name of ["Voice", "Pace", "Listen for an answer"]) assert.ok(tsx.ReadAloud.includes(name), `Read aloud: ${name}`);
  // Its rules: the Voice block of dictation.css, unified tokens only, no colour of its own, the phone by data-u-at.
  const block = strip(dictationAll.slice(dictationAll.indexOf("/* Settings > Voice, a ledger"), dictationAll.indexOf("/* ------------------------------------------------------------ citations */")));
  assert.ok(block.length > 500, "the Voice block is there");
  assert.doesNotMatch(block, /#[0-9a-fA-F]{3,8}\b|\b(?:rgb|rgba|hsl|hsla|oklch)\(/, "no literal colour");
  assert.doesNotMatch(block, /orange|--accent|--brand|--warn/i, "no orange");
  assert.doesNotMatch(block, LEGACY_USE, "no shipped colour or type token is read");
  assert.doesNotMatch(block, /@media[^{]*(?:min|max)-width/, "no window width query");
  assert.doesNotMatch(block, /margin-(?:left|inline-start)\s*:\s*-/, "no negative start overhang");
  const defined = new Set([...unified.matchAll(/(--u-[a-z0-9-]+)\s*:/g)].map((m) => m[1]));
  for (const m of block.matchAll(/var\((--u-[a-z0-9-]+)/g)) assert.ok(defined.has(m[1]), `${m[1]} is defined`);
  // The retired cards' rules are gone with them.
  assert.doesNotMatch(dictationAll + read("design/r5a-settings.css"), /\.dk(?:h|m|t|l|p|a|q|s|v|i|e|mr)\b/, "a rule of a retired Voice card");
});

test("the stylesheets load where they did, and unified.css before accounts.css", () => {
  const at = (s) => main.indexOf(s);
  assert.ok(at('import "./design/unified.css"') >= 0);
  assert.ok(at('import "./design/dictation.css"') >= 0);
  // Off the first load, in its place among the app's sheets.
  const sheets = appSheets();
  assert.ok(sheets.indexOf("design/unified.css") < sheets.indexOf("design/accounts.css"));
  assert.match(tsx.Auth, /import "\.\.\/design\/accounts\.css";/);
});

// ---- Wave C (#13007): Models' detail pages and Model prices ------------------------------------------------------

test("Wave C: Models' detail pages, Add provider and Model prices are a ledger, with none of the boxed cards left", () => {
  const files = {
    Harnesses: tsx.Harnesses,
    Auth: tsx.Auth,
    PillRouter: tsx.PillRouter,
    NodeSignIn: read("settings/NodeSignIn.tsx"),
    UsageSettings: read("usage/UsageSettings.tsx"),
  };
  // The pre-redesign parts: a boxed card, its key-value rows, a bare link, the preset tiles.
  const LEGACY = /sec sdp|sec sys|<Item\b|<Kv\b|stk s10g|kv ntk|ad lv sdb|class="jl\b|class="lk\b|pl-opt|pl-grid/;
  for (const [f, src] of Object.entries(files)) assert.doesNotMatch(src.replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, ""), LEGACY, f);
  // The retired window's parts are gone, not kept unreferenced.
  assert.doesNotMatch(tsx.Auth, /export function ApiProvidersPart\b/);
  assert.doesNotMatch(tsx.PillRouter, /export function PillRouterCard\b/);
  // Each page is the ledger's column; what removes the page's thing is last, alone.
  assert.match(tsx.Auth, /<div class="u-set-col u-set-models acx">\s*<Show\s+when=\{panel\(\) === ""\}/);
  assert.match(tsx.PillRouter, /<div class="u-set-col u-set-models acx pr">\s*<Show when=\{panel\(\) === ""\}/);
  assert.match(tsx.Harnesses, /export function AccountPage[\s\S]*?<div class="u-set-col u-set-models acx">\s*<Sec title="Account"/);
  assert.match(read("usage/UsageSettings.tsx"), /<div class="u-set-col u-set-prices">/);
  const danger = /<div class="u-set-danger acx-danger">\s*<Btn kind="danger" disabled=\{busy\(\)\} onClick=\{\(\) => setAsking\(true\)\}>/;
  for (const f of ["Auth", "PillRouter"]) assert.match(tsx[f], danger, f);
  // The State row says nothing a row below already says.
  assert.match(tsx.Auth, /<Show when=\{line\(\)\.line && a\(\)\.state !== "off" && !\(tested\(\)\?\.bad && line\(\)\.line === tested\(\)\?\.words\)\}>/);
  assert.match(tsx.PillRouter, /<Show when=\{line\(\)\.words && state\(\) !== "off"\}>/);
  // A fixed version ("Latest", r5c's `[data-fixed]`) is a value: the provider pick's disabled dim never reaches it.
  assert.match(strip(accounts), /\.acx \.sel\.pd-sel\.pd-sel\.hx-sel:not\(\[data-fixed\]\) > select:disabled \{/);
  assert.doesNotMatch(strip(accounts), /\.hx-sel > select:disabled/);
  // A section's head is as high as its action and 8 more; a row has 8 above and below what it ends with.
  assert.match(strip(accounts), /\.u-set-col > \.u-set-sec > h2 \{[^}]*min-height: calc\(var\(--u-tap\) \+ 8px\)/);
  assert.match(strip(accounts), /\.acx \.acx-rows \.u-row \{[^}]*padding-block: 8px/);
  // A section's form clears its heading's hairline; Used by wraps whole; the phone's note sits on its 40px heading's centre.
  assert.match(strip(accounts), /\.u-set-col > \.u-set-sec > \.stf \{[^}]*padding-top: 12px/);
  assert.match(strip(accounts), /\.acx \.acx-used \.u-row-e \.u-set-v \{[^}]*white-space: normal/);
  assert.match(strip(accounts), /html\[data-u-at="phone"\] \.u-set-col > \.u-set-sec > \.u-set-note \{[^}]*top: 12px/);
});

test("Pair a device (#17330, #17345, #17374): the pairing link and the line to run copy from their bare blocks; the code to scan has an edge in Paper", () => {
  // The bare blocks name their Copy, which kit/Code.tsx draws on a bare block (kit-fixes B1).
  assert.match(tsx.Devices, /<Code code=\{p\.url\(\)\} bare wrap label="Pairing link" copyLabel="Copy pairing link" compact \/>/);
  assert.match(tsx.Devices, /<Code code=\{c\(\)\.tsSetup\} bare label="The line to run on the hub's computer" copyLabel="Copy the line to run on the hub's computer" compact \/>/);
  // A machine's own command only (#25863: never its words, nor Pill's own update, dressed as one).
  assert.match(tsx.Harnesses, /\{\(command\) => <Code code=\{command\(\)\} bare label=\{`Update \$\{props\.label\} on \$\{machineName\(m\(\)\)\}`\} copyLabel="Copy the command" \/>\}/);
  // In Paper the code's paper is the ground: a hairline ring outside its box, its 168 box and 12px quiet zone kept.
  const a = strip(accounts);
  assert.match(a, /html\[data-mode="paper"\] \.u-set-qr \{\s*box-shadow: 0 0 0 1px var\(--u-line\);\s*\}/);
  assert.match(a, /\.u-set-qr \{[^}]*width: 168px;[^}]*height: 168px;[^}]*padding: 12px;[^}]*background: var\(--u-paper\);[^}]*color: var\(--u-ink\);/);
  assert.doesNotMatch(a, /\.u-set-qr \{[^}]*border:/, "no border eats into the quiet zone");
  // Ink keeps no ring: paper on ink is its own edge.
  assert.doesNotMatch(a, /html\[data-mode="ink"\] \.u-set-qr|html:not\(\[data-mode="paper"\]\) \.u-set-qr/);
  // Paper's hairline is a token, not a colour of this file's.
  assert.match(unified, /html\[data-mode="paper"\],\s*\.pd\[data-mode="paper"\] \{[^}]*--u-line: #d6d6d0;/);
});

test("settings2.css says what its finger rules reach: a primary coarse pointer, not a touch laptop's mouse", () => {
  const s2 = read("design/settings2.css");
  assert.doesNotMatch(s2, /an iPad, a touch laptop/);
  assert.match(s2, /under a finger \(spec 3\.4: a primary pointer that is coarse, as on an iPad; a touch laptop's mouse stays its\s*primary pointer/);
  assert.match(unified, /@media \(pointer: coarse\) \{\s*html\[data-u-at="desk"\] \{\s*--u-tap: 44px;/);
});

test("no finger rule's comment says it reaches a touch laptop: a primary coarse pointer does, a touch laptop's mouse not", () => {
  // Each of these sheets' rules is `(pointer:coarse)` or `(any-hover:none),(pointer:coarse)`, which a touch laptop's
  // mouse (a fine, hovering primary pointer) fails; their comments say so, as settings2.css's and `--u-tap`'s do.
  const SWEPT = ["design/tablet-touch.css", "design/sidebar-ux.css", "design/r5c-polish.css", "main.tsx", "design/asks-focus.css"];
  for (const rel of SWEPT) {
    // Read as running words: a comment's line breaks (and a `//` line's own marks) are one space.
    const text = read(rel).replace(/\s*\n\s*(\/\/\s*)?/g, " ");
    assert.doesNotMatch(text, /\w, a touch laptop[;:),]/, `${rel} lists a touch laptop as reached`);
    assert.match(text, /a touch laptop's mouse keeps the desktop measure/, `${rel} says a touch laptop's mouse keeps the desktop measure`);
  }
  const asks = read("design/asks-focus.css").replace(/\s*\n\s*/g, " ");
  assert.equal((asks.match(/a touch laptop's mouse keeps the desktop measure/g) ?? []).length, 2, "both of asks-focus.css's");
  // The two comments reflowed with them stay inside the 120 columns: Code.tsx's head and settings2.css's finger block.
  const head = read("kit/Code.tsx").match(/^(\/\/.*\n)+/)[0];
  const finger = read("design/settings2.css").match(/\/\* ---- under a finger[\s\S]*?\*\//)[0];
  for (const [what, block] of [["kit/Code.tsx's head", head], ["settings2.css's finger block", finger]]) {
    assert.deepEqual(block.split("\n").filter((line) => line.length > 120), [], `${what}: a line past 120 columns`);
  }
});
